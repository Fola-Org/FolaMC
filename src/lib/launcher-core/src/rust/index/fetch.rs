//! Downloading the index, and keeping it for when there is no connection.

use anyhow::{bail, ensure, Context, Result};
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use reqwest::{RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::parse::{NewerSchema, MAX_INDEX_BYTES};
use super::{Index, Provider, RemoteFile, MAX_FILE_BYTES};
use crate::config;
use crate::java::catalog::http_download_client;
use crate::rust::content::NEVER;
use crate::rust::release::fetch::unless_cancelled;
use crate::rust::release::Cancelled;

const INDEX_FILE: &str = "index.json";
const STATE_FILE: &str = "index.state.json";
/// The index is rebuilt hourly; a copy this fresh is used without asking.
const FRESH_SECONDS: i64 = 600;
const GITHUB: &str = "https://github.com/";

/// Where the index and its files are served.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub index_url: String,
    /// Replaces `https://github.com/` in file addresses.
    pub files_url: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            index_url: "https://horizon-rust.github.io/horizon-mods/index.json".into(),
            files_url: GITHUB.into(),
        }
    }
}

/// How the index was obtained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexOrigin {
    /// Fetched, or confirmed unchanged, just now.
    Online,
    /// The saved copy, checked in the last minutes.
    Cached,
    /// The saved copy, because the index couldn't be fetched.
    Offline { reason: String },
}

#[derive(Clone, Debug)]
pub struct LoadedIndex {
    pub index: Index,
    pub origin: IndexOrigin,
    /// RFC 3339: when the index was last checked online.
    pub checked_at: String,
}

impl LoadedIndex {
    /// The line to show when the list may be out of date.
    pub fn offline_notice(&self) -> Option<String> {
        match &self.origin {
            IndexOrigin::Offline { .. } => {
                Some("Offline: showing the list saved from the last visit.".to_owned())
            }
            _ => None,
        }
    }
}

/// What the saved copy was served with.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct CacheState {
    url: String,
    /// Of the saved index: validators for another file are never sent.
    sha256: String,
    etag: Option<String>,
    last_modified: Option<String>,
    checked_at: String,
}

/// The provider's index: from the network, from the saved copy when it is
/// minutes old (unless `refresh`), or from the saved copy when offline.
/// Blocking — background executor only.
pub fn load_index_blocking(provider: Provider, refresh: bool) -> Result<LoadedIndex> {
    provider.ensure_available()?;
    load_index_from(&Endpoints::default(), &config::horizon_dir()?, refresh)
}

/// The saved copy of the provider's index, without touching the network.
pub fn cached_index_blocking(provider: Provider) -> Option<LoadedIndex> {
    if !provider.is_available() {
        return None;
    }
    let endpoints = Endpoints::default();
    let cache = Cache::read(&config::horizon_dir().ok()?, &endpoints)?;
    Some(cache.loaded(&endpoints, IndexOrigin::Cached))
}

/// [`load_index_blocking`] for other addresses and another cache folder.
pub fn load_index_from(endpoints: &Endpoints, dir: &Path, refresh: bool) -> Result<LoadedIndex> {
    let cache = Cache::read(dir, endpoints);
    if let Some(cache) = cache.as_ref().filter(|cache| !refresh && cache.is_fresh()) {
        return Ok(cache.clone().loaded(endpoints, IndexOrigin::Cached));
    }
    let fetched = fetch(endpoints, cache.as_ref().map(|cache| &cache.state));
    let failed = match fetched {
        Ok(Fetched::Unchanged) => {
            let mut cache = cache.context("The Horizon list could not be loaded.")?;
            cache.state.checked_at = now();
            save_state(dir, &cache.state)?;
            return Ok(cache.loaded(endpoints, IndexOrigin::Online));
        }
        // Read before saving: a copy that can't be used never replaces a good one.
        Ok(Fetched::New { text, state }) => match Index::parse(&text) {
            Ok(index) => {
                write_atomic(&dir.join(INDEX_FILE), text.as_bytes())?;
                save_state(dir, &state)?;
                return Ok(Cache { index, state }.loaded(endpoints, IndexOrigin::Online));
            }
            Err(e) if e.is::<NewerSchema>() => return Err(e),
            Err(e) => e,
        },
        Err(e) => e,
    };
    let reason = format!("{failed:#}");
    tracing::warn!("Horizon index: {reason}");
    match cache {
        Some(cache) => Ok(cache.loaded(endpoints, IndexOrigin::Offline { reason })),
        None => Err(failed.context(
            "The Horizon list could not be loaded, and there is no saved copy yet. Check your connection",
        )),
    }
}

#[derive(Clone)]
struct Cache {
    index: Index,
    state: CacheState,
}

impl Cache {
    /// None: no usable copy.
    fn read(dir: &Path, endpoints: &Endpoints) -> Option<Cache> {
        let text = std::fs::read_to_string(dir.join(INDEX_FILE)).ok()?;
        let index = Index::parse(&text)
            .map_err(|e| tracing::warn!("Saved Horizon index ignored: {e:#}"))
            .ok()?;
        let state = std::fs::read(dir.join(STATE_FILE))
            .ok()
            .and_then(|raw| serde_json::from_slice::<CacheState>(&raw).ok())
            .filter(|state| {
                state.url == endpoints.index_url && state.sha256 == sha256_hex(text.as_bytes())
            })
            .unwrap_or_default();
        Some(Cache { index, state })
    }

    fn is_fresh(&self) -> bool {
        chrono::DateTime::parse_from_rfc3339(&self.state.checked_at).is_ok_and(|checked| {
            let age = chrono::Utc::now().signed_duration_since(checked).num_seconds();
            (0..FRESH_SECONDS).contains(&age)
        })
    }

    fn loaded(self, endpoints: &Endpoints, origin: IndexOrigin) -> LoadedIndex {
        LoadedIndex {
            index: Index { endpoints: endpoints.clone(), ..self.index },
            origin,
            checked_at: self.state.checked_at,
        }
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn save_state(dir: &Path, state: &CacheState) -> Result<()> {
    write_atomic(&dir.join(STATE_FILE), &serde_json::to_vec_pretty(state)?)
}

enum Fetched {
    Unchanged,
    New { text: String, state: CacheState },
}

fn fetch(endpoints: &Endpoints, known: Option<&CacheState>) -> Result<Fetched> {
    let conditions: Vec<(reqwest::header::HeaderName, String)> = known
        .map(|state| {
            let etag = state.etag.clone().map(|value| (IF_NONE_MATCH, value));
            let modified = state.last_modified.clone().map(|value| (IF_MODIFIED_SINCE, value));
            etag.into_iter().chain(modified).collect()
        })
        .unwrap_or_default();
    let answer = get(
        &endpoints.index_url,
        MAX_INDEX_BYTES as u64,
        &|request| {
            conditions
                .iter()
                .fold(request, |request, (name, value)| request.header(name, value))
        },
        &|_| {},
        &NEVER,
    )?;
    if answer.status == StatusCode::NOT_MODIFIED && !conditions.is_empty() {
        return Ok(Fetched::Unchanged);
    }
    ensure!(answer.status == StatusCode::OK, "HTTP {}", answer.status);
    let state = CacheState {
        url: endpoints.index_url.clone(),
        sha256: sha256_hex(&answer.body),
        etag: header(&answer.headers, ETAG),
        last_modified: header(&answer.headers, LAST_MODIFIED),
        checked_at: now(),
    };
    let text = String::from_utf8(answer.body).context("the Horizon index is not text")?;
    Ok(Fetched::New { text, state })
}

fn header(headers: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_owned)
}

/// Downloads a listed file into memory and checks its size and hash.
/// `progress` gets the bytes so far.
pub(crate) fn download_file(
    endpoints: &Endpoints,
    file: &RemoteFile,
    progress: &dyn Fn(u64),
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let url = file.url.replacen(GITHUB, &endpoints.files_url, 1);
    let answer = get(&url, file.size.min(MAX_FILE_BYTES), &|request| request, progress, cancel)
        .map_err(|e| match e.is::<Cancelled>() {
            true => e,
            false => e.context(format!("{} could not be downloaded", file.name)),
        })?;
    ensure!(
        answer.status == StatusCode::OK,
        "{} could not be downloaded (HTTP {})",
        file.name,
        answer.status
    );
    ensure!(
        answer.body.len() as u64 == file.size && sha256_hex(&answer.body) == file.sha256,
        "{} is not the file the Horizon index lists, so it was not installed.",
        file.name
    );
    Ok(answer.body)
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

/// One GET that stops as soon as the body passes `limit` bytes.
fn get(
    url: &str,
    limit: u64,
    prepare: &dyn Fn(RequestBuilder) -> RequestBuilder,
    progress: &dyn Fn(u64),
    cancel: &AtomicBool,
) -> Result<Answer> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building download runtime")?;
    let answer = async {
        let response = prepare(http_download_client()?.get(url)).send().await?;
        let plain = response.url().scheme() != "https";
        ensure!(!(url.starts_with("https://") && plain), "the download left https");
        let (status, headers) = (response.status(), response.headers().clone());
        let mut body = Vec::new();
        if status == StatusCode::OK {
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                if (body.len() + chunk.len()) as u64 > limit {
                    bail!("the download is bigger than it should be");
                }
                body.extend_from_slice(&chunk);
                progress(body.len() as u64);
            }
        }
        Ok(Answer { status, headers, body })
    };
    runtime.block_on(unless_cancelled(answer, cancel))?
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Writes beside `dest` and renames, so `dest` is never half written.
pub(crate) fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest.parent().context("the file has no folder")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("creating {}", parent.display()))?;
    let part = parent.join(format!(".{}.part", uuid::Uuid::new_v4()));
    let saved = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, dest));
    if saved.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    saved.with_context(|| format!("saving {}", dest.display()))
}
