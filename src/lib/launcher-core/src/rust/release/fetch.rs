//! Checked, cancellable downloads for the Horizon engine and its game files.

use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use sha2::Digest;
use std::future::Future;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::Cancelled;
use crate::java::catalog;
use crate::java::javamanager::ProgressFn;

const ATTEMPTS: u32 = 3;
const CANCEL_POLL: Duration = Duration::from_millis(100);
const RETRY_PAUSE: Duration = Duration::from_millis(400);

/// What a downloaded file must hash to, in hex.
#[derive(Clone, Copy)]
pub(crate) enum Checksum<'a> {
    Sha1(&'a str),
    Sha256(&'a str),
}

enum Hasher {
    Sha1(sha1_smol::Sha1),
    Sha256(sha2::Sha256),
}

impl Hasher {
    fn new(checksum: Checksum<'_>) -> Self {
        match checksum {
            Checksum::Sha1(_) => Self::Sha1(sha1_smol::Sha1::new()),
            Checksum::Sha256(_) => Self::Sha256(sha2::Sha256::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(hash) => hash.update(bytes),
            Self::Sha256(hash) => hash.update(bytes),
        }
    }

    fn matches(self, checksum: Checksum<'_>) -> bool {
        let (actual, expected) = match (self, checksum) {
            (Self::Sha1(hash), Checksum::Sha1(hex)) => (hash.digest().to_string(), hex),
            (Self::Sha256(hash), Checksum::Sha256(hex)) => {
                let digest = hash.finalize();
                (digest.iter().map(|b| format!("{b:02x}")).collect(), hex)
            }
            _ => return false,
        };
        actual.eq_ignore_ascii_case(expected)
    }
}

/// Why one attempt failed, and whether another one can help.
enum Failure {
    Retry(anyhow::Error),
    Final(anyhow::Error),
}

pub(crate) fn check_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(Cancelled.into());
    }
    Ok(())
}

/// Wait for `work`, giving up soon after `cancel` is set.
pub(crate) async fn unless_cancelled<F: Future>(work: F, cancel: &AtomicBool) -> Result<F::Output> {
    let mut work = std::pin::pin!(work);
    loop {
        check_cancelled(cancel)?;
        if let Ok(done) = tokio::time::timeout(CANCEL_POLL, work.as_mut()).await {
            return Ok(done);
        }
    }
}

async fn open(url: &str, cancel: &AtomicBool) -> Result<reqwest::Response, Failure> {
    let client = catalog::http_download_client().map_err(Failure::Final)?;
    let response = unless_cancelled(client.get(url).send(), cancel)
        .await
        .map_err(Failure::Final)?
        .map_err(|e| Failure::Retry(anyhow!("no answer from the server ({e})")))?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let error = match status.as_u16() {
        403 | 429 => anyhow!("the server refuses more requests for now, try again later"),
        404 => anyhow!("the file is no longer there"),
        code => anyhow!("the server answered with error {code}"),
    };
    Err(match status.is_server_error() {
        true => Failure::Retry(error),
        false => Failure::Final(error),
    })
}

/// Stream `url` into `sink`; stops as soon as more than `limit` bytes arrive.
async fn stream(
    url: &str,
    limit: u64,
    cancel: &AtomicBool,
    sink: &mut (dyn FnMut(&[u8]) -> Result<()> + Send),
) -> Result<u64, Failure> {
    let mut body = open(url, cancel).await?.bytes_stream();
    let mut received = 0u64;
    while let Some(chunk) = unless_cancelled(body.next(), cancel)
        .await
        .map_err(Failure::Final)?
    {
        let chunk =
            chunk.map_err(|e| Failure::Retry(anyhow!("the connection was lost ({e})")))?;
        received += chunk.len() as u64;
        if received > limit {
            return Err(Failure::Final(anyhow!("the file is larger than expected")));
        }
        sink(&chunk).map_err(Failure::Final)?;
    }
    Ok(received)
}

fn with_retries<T>(
    cancel: &AtomicBool,
    mut attempt: impl FnMut(&tokio::runtime::Runtime) -> Result<T, Failure>,
) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the download runtime")?;
    let mut tries = 0;
    loop {
        tries += 1;
        match attempt(&runtime) {
            Ok(value) => return Ok(value),
            Err(Failure::Retry(e)) if tries < ATTEMPTS => {
                tracing::warn!("download failed (attempt {tries}/{ATTEMPTS}): {e}");
                check_cancelled(cancel)?;
                std::thread::sleep(RETRY_PAUSE * tries);
            }
            Err(Failure::Retry(e) | Failure::Final(e)) => return Err(e),
        }
    }
}

/// The body of `url`, at most `limit` bytes.
pub(crate) fn to_memory(url: &str, limit: u64, cancel: &AtomicBool) -> Result<Vec<u8>> {
    with_retries(cancel, |runtime| {
        let mut body = Vec::new();
        runtime.block_on(stream(url, limit, cancel, &mut |chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        }))?;
        Ok(body)
    })
}

/// Download `url` to `dest`, which appears only once its size and checksum
/// are right.
pub(crate) fn to_file(
    url: &str,
    dest: &Path,
    size: u64,
    checksum: Checksum<'_>,
    progress: ProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension(format!("{}.part", uuid::Uuid::new_v4().simple()));
    let result = with_retries(cancel, |runtime| {
        let write_error = |e: std::io::Error| anyhow!("writing {}: {e}", part.display());
        let mut file =
            std::fs::File::create(&part).map_err(|e| Failure::Final(write_error(e)))?;
        let mut hasher = Hasher::new(checksum);
        let mut done = 0u64;
        progress(0, size);
        let received = runtime.block_on(stream(url, size, cancel, &mut |chunk| {
            file.write_all(chunk).map_err(write_error)?;
            hasher.update(chunk);
            done += chunk.len() as u64;
            progress(done, size);
            Ok(())
        }))?;
        if received < size {
            return Err(Failure::Retry(anyhow!("the download stopped early")));
        }
        if !hasher.matches(checksum) {
            return Err(Failure::Final(anyhow!(
                "the file does not match its checksum"
            )));
        }
        Ok(())
    })
    .and_then(|()| super::rename(&part, dest));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Does `path` hold `size` bytes with this checksum?
pub(crate) fn file_matches(path: &Path, size: u64, checksum: Checksum<'_>) -> Result<bool> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() == size => {}
        _ => return Ok(false),
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Hasher::new(checksum);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(hasher.matches(checksum)),
            n => hasher.update(&buffer[..n]),
        }
    }
}

/// Refuse anything but a plain hex checksum before it is used in a path.
pub(crate) fn hex_checksum(text: &str, length: usize) -> Result<&str> {
    if text.len() != length || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{text:?} is not a checksum");
    }
    Ok(text)
}
