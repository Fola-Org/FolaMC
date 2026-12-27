//! Horizon's own launcher, downloaded from its signed releases to build
//! native mods.

use super::mods::sha256;
use super::{NativeDirs, NativeError, NativeProgress};
use crate::java::catalog::http_download_client;
use crate::java::javamanager::{extract_tar_stream, extract_zip};
use crate::rust::release::signature::{is_signed, RELEASE_KEYS};
use anyhow::{ensure, Context, Result};
use futures_util::future::{select, Either};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const RELEASES: &str = "https://api.github.com/repos/horizon-rust/horizon/releases?per_page=100";
const DOWNLOADS: &str = "https://github.com/horizon-rust/horizon/releases/download";
const TAG: &str = "launcher@";
const SUMS: &str = "SHA256SUMS";
const SUMS_SIGNATURE: &str = "SHA256SUMS.sig";
const PROGRAM: &str = if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" };

const MAX_LIST: u64 = 32 << 20;
const MAX_SUMS: u64 = 1 << 20;
const MAX_ARCHIVE: u64 = 300 << 20;
/// Horizon releases several a day. An older one is replaced after this long,
/// as it may not know the newest engines.
const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Its time is when the builder was the newest.
const CHECKED: &str = ".checked";
const POLL: Duration = Duration::from_millis(200);

/// An installed builder.
#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub program: PathBuf,
    pub version: String,
}

/// Where the builder comes from and who signs it.
pub struct HelperSource {
    /// The list of releases, as GitHub's API gives it.
    pub releases: String,
    /// Files are at `<downloads>/<tag>/<name>`.
    pub downloads: String,
    pub keys: Vec<String>,
}

impl HelperSource {
    pub fn horizon() -> Self {
        Self { releases: RELEASES.into(), downloads: DOWNLOADS.into(), keys: RELEASE_KEYS.map(String::from).to_vec() }
    }

    fn file(&self, tag: &str, name: &str) -> String {
        format!("{}/{}/{name}", self.downloads, tag.replace('@', "%40"))
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// The builder's archive for this computer. Horizon has no mod SDK for
/// Windows on ARM, so nothing can be built there.
pub fn helper_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("horizon-launcher-windows-x64.zip"),
        ("linux", "x86_64") => Some("horizon-launcher-linux-x86_64.tar.gz"),
        ("macos", "aarch64") => Some("horizon-launcher-macos-arm64.zip"),
        ("macos", "x86_64") => Some("horizon-launcher-macos-x64.zip"),
        _ => None,
    }
}

/// The SHA-256 of each file of the release `tag`, once one of `keys` is found
/// to have signed them for that release.
pub fn verify_sums(
    tag: &str,
    sums: &[u8],
    signatures: &[u8],
    keys: &[String],
) -> Result<HashMap<String, String>> {
    ensure!(is_signed(sums, signatures, tag, keys), "{tag} is not signed by Horizon");
    std::str::from_utf8(sums)?
        .lines()
        .map(|line| {
            let (sum, name) = line.split_once(' ').context("its checksums are damaged")?;
            let name = name.trim_start_matches([' ', '*']);
            Ok((name.to_owned(), sum.to_ascii_lowercase()))
        })
        .collect()
}

/// The installed builder, or the newest one, downloaded and checked.
pub fn fetch_helper(
    source: &HelperSource,
    dirs: &NativeDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> Result<Helper, NativeError> {
    let asset = helper_asset()
        .ok_or_else(|| NativeError::Failed("Horizon cannot build native mods on this computer".into()))?;
    let root = dirs.tools.join("launcher");
    let kept = installed(&root);
    if let Some(helper) = kept.as_ref().filter(|helper| is_recent(&root.join(&helper.version))) {
        return Ok(helper.clone());
    }
    match (install_newest(source, asset, &root, cancel, progress), kept) {
        (Err(NativeError::Failed(error)), Some(helper)) => {
            tracing::warn!("Keeping native mod builder {}: {error}", helper.version);
            Ok(helper)
        }
        (result, _) => result,
    }
}

fn install_newest(
    source: &HelperSource,
    asset: &str,
    root: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> Result<Helper, NativeError> {
    let mut quiet = |_: u64, _: u64| {};
    let list = download(&source.releases, MAX_LIST, cancel, &mut quiet)?;
    let tag = newest(&list, asset)?;
    let sums = download(&source.file(&tag, SUMS), MAX_SUMS, cancel, &mut quiet)?;
    let signature = download(&source.file(&tag, SUMS_SIGNATURE), MAX_SUMS, cancel, &mut quiet)?;
    let sums = verify_sums(&tag, &sums, &signature, &source.keys)?;
    let expected = sums.get(asset).with_context(|| format!("{tag} has no checksum for {asset}"))?;
    let archive = download(&source.file(&tag, asset), MAX_ARCHIVE, cancel, &mut |done, total| {
        progress(NativeProgress::Download { done, total });
    })?;
    if sha256(&archive) != *expected {
        return Err(NativeError::Failed(format!("The download of {asset} is damaged: try again")));
    }
    Ok(install(&archive, asset, root, &tag[TAG.len()..])?)
}

/// `1.2.3` as numbers.
fn parse_version(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let parsed = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(parsed)
}

fn newest(list: &[u8], asset: &str) -> Result<String> {
    let releases: Vec<Release> =
        serde_json::from_slice(list).context("Horizon's list of releases is damaged")?;
    releases
        .into_iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter(|release| {
            [asset, SUMS, SUMS_SIGNATURE].iter().all(|name| release.assets.iter().any(|a| a.name == *name))
        })
        .filter_map(|release| {
            Some((parse_version(release.tag_name.strip_prefix(TAG)?)?, release.tag_name))
        })
        .max()
        .map(|(_, tag)| tag)
        .context("Horizon has no native mod builder for this computer right now")
}

fn installed(root: &Path) -> Option<Helper> {
    fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = entry.file_name().into_string().ok()?;
            let program = find_program(&entry.path())?;
            Some((parse_version(&version)?, Helper { program, version }))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, helper)| helper)
}

/// The archives differ in whether the program is in a folder.
fn find_program(dir: &Path) -> Option<PathBuf> {
    let program = dir.join(PROGRAM);
    if program.is_file() {
        return Some(program);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .find_map(|entry| find_program(&entry.path()))
}

fn is_recent(dir: &Path) -> bool {
    let checked = fs::metadata(dir.join(CHECKED)).and_then(|file| file.modified());
    checked.is_ok_and(|time| time.elapsed().is_ok_and(|age| age < KEPT_FOR))
}

fn install(archive: &[u8], asset: &str, root: &Path, version: &str) -> Result<Helper> {
    let work = root.with_file_name("launcher-download");
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    let installed = unpack(archive, asset, &work).and_then(|()| {
        // Older ones, or this one again.
        if root.exists() {
            fs::remove_dir_all(root).context("Could not replace the native mod builder")?;
        }
        fs::create_dir_all(root)?;
        fs::rename(work.join("files"), root.join(version))?;
        Ok(())
    });
    let _ = fs::remove_dir_all(&work);
    installed?;
    let program = find_program(&root.join(version)).context("The native mod builder is missing")?;
    Ok(Helper { program, version: version.to_owned() })
}

fn unpack(archive: &[u8], asset: &str, work: &Path) -> Result<()> {
    let files = work.join("files");
    fs::create_dir_all(&files)?;
    if asset.ends_with(".zip") {
        let path = work.join(asset);
        fs::write(&path, archive)?;
        extract_zip(&path, &files)?;
    } else {
        extract_tar_stream(&mut flate2::read::GzDecoder::new(archive), &files)?;
    }
    let program = find_program(&files).with_context(|| format!("{asset} has no {PROGRAM}"))?;
    make_executable(&program)?;
    fs::write(files.join(CHECKED), "")?;
    Ok(())
}

#[cfg(unix)]
fn make_executable(program: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::set_permissions(program, fs::Permissions::from_mode(0o755))?)
}

#[cfg(not(unix))]
fn make_executable(_program: &Path) -> Result<()> {
    Ok(())
}

fn download(
    url: &str,
    limit: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<u8>, NativeError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Could not start the download")?;
    runtime.block_on(async {
        let body = Box::pin(read_body(url, limit, cancel, progress));
        match select(Box::pin(cancelled(cancel)), body).await {
            Either::Left(_) => Err(NativeError::Cancelled),
            Either::Right((body, _)) => body,
        }
    })
}

async fn cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(POLL).await;
    }
}

async fn read_body(
    url: &str,
    limit: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<u8>, NativeError> {
    let failed = || format!("Could not download {url}");
    let response = http_download_client()?.get(url).send().await;
    let mut response = response.and_then(|r| r.error_for_status()).with_context(failed)?;
    let total = response.content_length().unwrap_or(0);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.with_context(failed)? {
        body.extend_from_slice(&chunk);
        if body.len() as u64 > limit {
            return Err(NativeError::Failed(format!("{url} is larger than expected")));
        }
        progress(body.len() as u64, total);
        if cancel.load(Ordering::Relaxed) {
            return Err(NativeError::Cancelled);
        }
    }
    Ok(body)
}
