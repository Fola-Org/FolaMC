//! Vanilla Minecraft parts — the "Preparing Minecraft" downloads:
//!
//! 1. the client jar → `launcher/assets/download/com/mojang/minecraft/<v>/minecraft-<v>.jar`
//!    (delegates to `crate::downloads`);
//! 2. the asset index → `launcher/assets/indexes/<id>.json` (sha1-verified);
//! 3. the asset objects → `launcher/assets/objects/<2-char>/<hash>`,
//!    skipped when already present with the right size, downloaded through
//!    8 scoped worker threads.
//!
//! Progress is a **polled handle** (`ProgressHandle`, Arc atomics): the
//! download runs on a background executor while the UI reads the handle
//! from its tick loop — no callback lifetimes across threads. The modded
//! flows reuse [`needs_index`] / [`needs_client_jar`] for their
//! "check, download when missing" steps.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use sha1_smol::Sha1;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::config;
use crate::java::catalog;

// ---------------------------------------------------------------------------
// Progress handle (polled by the UI)
// ---------------------------------------------------------------------------

/// A snapshot of the vanilla-prep progress.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AssetProgress {
    /// The client-jar step finished.
    pub jar_done: bool,
    /// Client-jar bytes downloaded so far this run (streamed chunks).
    pub jar_bytes: u64,
    /// The client jar's expected size from the manifest (0 = unknown).
    pub jar_total: u64,
    /// The libraries step finished (the version's own library jars +
    /// natives — quick when everything is already on disk).
    pub libs_done: bool,
    /// The index step finished.
    pub index_done: bool,
    /// Objects downloaded so far (including ones already on disk).
    pub objects_done: u64,
    /// Objects in the index in total.
    pub objects_total: u64,
    /// Object bytes written this run.
    pub bytes: u64,
}

impl AssetProgress {
    /// 0..1 over the whole four-step flow (objects weighted by count).
    pub fn fraction(&self) -> f32 {
        let mut done = 0.0;
        let mut total = 0.0;
        done += if self.jar_done { 1.0 } else { 0.0 };
        total += 1.0;
        done += if self.libs_done { 1.0 } else { 0.0 };
        total += 1.0;
        done += if self.index_done { 1.0 } else { 0.0 };
        total += 1.0;
        if self.objects_total > 0 {
            done += self.objects_done as f32;
            total += self.objects_total as f32;
        }
        if total == 0.0 {
            0.0
        } else {
            (done / total).clamp(0.0, 1.0)
        }
    }
}

/// Shared progress state for the vanilla prep (and its individual steps).
/// The downloader mutates it on worker threads; the UI polls `snapshot()`.
#[derive(Clone, Default)]
pub struct ProgressHandle {
    inner: Arc<ProgressInner>,
}

#[derive(Default)]
struct ProgressInner {
    jar_done: AtomicBool,
    jar_bytes: AtomicU64,
    jar_total: AtomicU64,
    libs_done: AtomicBool,
    index_done: AtomicBool,
    objects_done: AtomicU64,
    objects_total: AtomicU64,
    bytes: AtomicU64,
}

impl ProgressHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_jar_done(&self) {
        self.inner.jar_done.store(true, Ordering::Relaxed);
    }

    /// The client jar's expected size (from the manifest), so the UI can
    /// show a real fraction while the jar streams in.
    pub fn set_jar_total(&self, total: u64) {
        self.inner.jar_total.store(total, Ordering::Relaxed);
    }

    /// Bytes of the client jar received in the latest streamed chunk.
    pub fn note_jar_bytes(&self, n: u64) {
        self.inner.jar_bytes.fetch_add(n, Ordering::Relaxed);
    }

    pub fn set_libs_done(&self) {
        self.inner.libs_done.store(true, Ordering::Relaxed);
    }

    pub fn set_index_done(&self) {
        self.inner.index_done.store(true, Ordering::Relaxed);
    }

    pub fn set_objects_total(&self, total: u64) {
        self.inner.objects_total.store(total, Ordering::Relaxed);
    }

    pub fn note_object(&self, bytes: u64) {
        self.inner.objects_done.fetch_add(1, Ordering::Relaxed);
        self.inner.bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Pre-count objects that were already on disk (they count as done).
    pub fn note_objects_done(&self, n: u64) {
        self.inner.objects_done.fetch_add(n, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> AssetProgress {
        AssetProgress {
            jar_done: self.inner.jar_done.load(Ordering::Relaxed),
            jar_bytes: self.inner.jar_bytes.load(Ordering::Relaxed),
            jar_total: self.inner.jar_total.load(Ordering::Relaxed),
            libs_done: self.inner.libs_done.load(Ordering::Relaxed),
            index_done: self.inner.index_done.load(Ordering::Relaxed),
            objects_done: self.inner.objects_done.load(Ordering::Relaxed),
            objects_total: self.inner.objects_total.load(Ordering::Relaxed),
            bytes: self.inner.bytes.load(Ordering::Relaxed),
        }
    }

    pub fn fraction(&self) -> f32 {
        self.snapshot().fraction()
    }
}

// ---------------------------------------------------------------------------
// Needs checks
// ---------------------------------------------------------------------------

/// The asset index id of `version` (`36` for 26.4.1) — what `--assetIndex`
/// passes and the game looks up as `indexes/<id>.json`. The version id
/// stands in until the version JSON is cached.
pub fn index_id(version: &str) -> String {
    crate::downloads::cached_version_json(version)
        .and_then(|json| {
            json.pointer("/assetIndex/id")
                .and_then(|i| i.as_str())
                .map(str::to_string)
        })
        .filter(|id| is_file_name(id))
        .unwrap_or_else(|| version.to_string())
}

/// Can `id` be used as a file name without leaving its folder?
pub(crate) fn is_file_name(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\', ':']) && !id.contains("..")
}

/// `launcher/assets/indexes/<id>.json` — the file the index step writes.
pub fn index_path(version: &str) -> Result<PathBuf> {
    config::asset_index_path(&index_id(version))
}

/// True when the client jar for `version` is missing (or empty).
pub fn needs_client_jar(version: &str) -> bool {
    match crate::downloads::client_jar_dest(version) {
        Ok(dest) => match std::fs::metadata(&dest) {
            Ok(m) => m.len() == 0,
            Err(_) => true,
        },
        Err(_) => true,
    }
}

/// True when the version's `indexes/<id>.json` is missing.
pub fn needs_index(version: &str) -> bool {
    match index_path(version) {
        Ok(p) => !p.is_file(),
        Err(_) => true,
    }
}

// ---------------------------------------------------------------------------
// The pre-1.6 resources folder — the legacy sound fix
// ---------------------------------------------------------------------------

/// Rebuild the `resources` folder inside a pre-1.6 game dir — the legacy
/// sound fix.
///
/// Minecraft 1.0–1.5.2 boots its sound system by syncing from the
/// long-dead `http://s3.amazonaws.com/MinecraftResources/` bucket
/// (`java.io.FileNotFoundException` and the SoundSystem silently shuts
/// down — no sound at all). What the game actually reads at runtime is
/// `<game dir>/resources/` — which is exactly what the "legacy" asset
/// index maps to. This materializes every index object the old sound
/// system expects, from the shared asset-objects store:
///
/// 1. the version's asset index (cached at prepare time, fetched on
///    demand);
/// 2. any still-missing object downloads through the normal objects
///    step (the legacy index IS the pre-1.6 sound pack, ~100 MB on the
///    first pre-1.6 launch — the same files the old launcher synced);
/// 3. every object copies to `resources/<index name>` when absent or
///    size-mismatched — a no-op walk after the first launch.
///
/// Blocking — call from a background executor. Returns how many files
/// the sync copied this run.
pub fn sync_legacy_resources_blocking(game_dir: &std::path::Path, version: &str) -> Result<usize> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the legacy resources runtime")?;
    let (index_id, index) = rt.block_on(download_index(version))?;

    // Only the legacy indexes map to a resources folder ("legacy" is the
    // 1.0–1.5.2 id; "pre-1.6" is the modern-era name for the same pack).
    // Modern indexes (1.6+) read from the assets dir instead — nothing to
    // rebuild there.
    if !index_id.contains("legacy") && !index_id.contains("pre-1.6") {
        return Ok(0);
    }
    let objects = index
        .get("objects")
        .and_then(|o| o.as_object())
        .ok_or_else(|| anyhow!("the asset index has no objects map"))?;

    // Any object the store is missing (a pre-1.6 version prepared before
    // the objects step existed) downloads first — same worker pool the
    // vanilla prep uses.
    if !missing_objects(&index)?.is_empty() {
        let progress = ProgressHandle::new();
        progress.set_objects_total(objects.len() as u64);
        download_objects_blocking(&index, &progress)?;
    }

    let resources_dir = game_dir.join("resources");
    std::fs::create_dir_all(&resources_dir)
        .with_context(|| format!("creating {}", resources_dir.display()))?;
    let mut copied = 0usize;
    for (name, obj) in objects {
        let Some(hash) = obj.get("hash").and_then(|h| h.as_str()) else {
            continue;
        };
        let size = obj.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
        let Ok(src) = config::asset_object_path(hash) else {
            continue;
        };
        if !src.is_file() {
            tracing::warn!("legacy resource {name}: object {hash} is missing");
            continue;
        }
        // The index names are the game's own relative paths
        // (`sound3/random/bow.wav`) — never let one escape the folder.
        if name.contains("..") || name.starts_with('/') || name.starts_with('\\') {
            continue;
        }
        let dest = resources_dir.join(name);
        let present_right_size = std::fs::metadata(&dest)
            .map(|meta| size == 0 || meta.len() == size)
            .unwrap_or(false);
        if dest.is_file() && present_right_size {
            continue;
        }
        let Some(parent) = dest.parent() else { continue };
        std::fs::create_dir_all(parent).ok();
        if let Err(e) = std::fs::copy(&src, &dest) {
            tracing::warn!("legacy resource {name}: {e}");
            continue;
        }
        copied += 1;
    }
    if copied > 0 {
        tracing::info!("Legacy resources: {copied} file(s) synced into the game's resources folder");
    }
    Ok(copied)
}

/// The `(hash, size)` of every object of `index` the shared store does not
/// hold at its full size.
pub(crate) fn missing_objects(index: &Value) -> Result<Vec<(String, u64)>> {
    let objects = index
        .get("objects")
        .and_then(|o| o.as_object())
        .ok_or_else(|| anyhow!("the asset index has no objects map"))?;
    let mut missing = Vec::new();
    for (name, obj) in objects {
        let hash = obj
            .get("hash")
            .and_then(|h| h.as_str())
            .ok_or_else(|| anyhow!("object {name} has no hash"))?;
        let size = obj.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
        let complete = std::fs::metadata(config::asset_object_path(hash)?)
            .is_ok_and(|m| m.is_file() && (size == 0 || m.len() == size));
        if !complete {
            missing.push((hash.to_string(), size));
        }
    }
    Ok(missing)
}

/// Write `dest` through a temp file of its own, so nobody ever sees a
/// half-written file and parallel downloads cannot mix.
pub(crate) fn write_file(dest: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    std::fs::write(&tmp, bytes)
        .and_then(|_| std::fs::rename(&tmp, dest))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow!("writing {}: {e}", dest.display())
        })
}

/// Launch-time check: the version's index sits where the game reads it and
/// every object is in the store (the modded prepare leaves the objects to
/// the first launch). Without a connection missing objects stay missing.
/// Returns how many objects are still missing afterwards. Blocking.
pub fn ensure_assets_blocking(version: &str, progress: &ProgressHandle) -> Result<usize> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the assets runtime")?;
    let (_, index) = rt.block_on(download_index(version))?;
    let missing = missing_objects(&index)?.len();
    if missing == 0 || !crate::java::launch::internet_online() {
        return Ok(missing);
    }
    tracing::info!("Fetching {missing} missing asset object(s) for {version}");
    download_objects_blocking(&index, progress)?;
    Ok(missing_objects(&index)?.len())
}

// ---------------------------------------------------------------------------
// Version / index fetching (async — driven by a caller's runtime)
// ---------------------------------------------------------------------------

/// The version JSON (package) for `version` from the cached Mojang
/// manifest — fetched on demand and returned parsed.
pub async fn version_json(version: &str) -> Result<Value> {
    crate::downloads::ensure_version_json(version)
        .await
        .map_err(|e| anyhow!(e))
}

/// Fetch the `assetIndex` of `version`, verify sha1 + size, write
/// `indexes/<id>.json` (skipped when already present and matching), and
/// return `(id, parsed index)` for the objects step. Launchers up to 0.1.1
/// saved it as `indexes/<version>.json`, where the game never looked: a
/// matching copy there is reused.
pub async fn download_index(version: &str) -> Result<(String, Value)> {
    let detail = version_json(version).await?;
    let asset_index = detail
        .pointer("/assetIndex")
        .cloned()
        .ok_or_else(|| anyhow!("the version JSON has no assetIndex"))?;
    let id = asset_index
        .get("id")
        .and_then(|i| i.as_str())
        .ok_or_else(|| anyhow!("the assetIndex has no id"))?
        .to_string();
    if !is_file_name(&id) {
        bail!("the assetIndex id {id:?} is not a file name");
    }
    let url = asset_index
        .get("url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| anyhow!("the assetIndex has no url"))?
        .to_string();
    let expected_sha1 = asset_index
        .get("sha1")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    let expected_size = asset_index
        .get("size")
        .and_then(|s| s.as_u64())
        .unwrap_or(0);

    let dest = config::asset_index_path(&id)?;
    // Already present and matching? Keep it.
    if dest.is_file() {
        if let Ok(raw) = std::fs::read(&dest) {
            if expected_sha1.is_empty() || sha1_hex(&raw) == expected_sha1 {
                let parsed: Value = serde_json::from_slice(&raw)
                    .with_context(|| format!("parsing {}", dest.display()))?;
                return Ok((id, parsed));
            }
        }
    }
    let version_named = config::asset_index_path(version)?;
    if version_named != dest && !expected_sha1.is_empty() {
        if let Ok(raw) = std::fs::read(&version_named) {
            if sha1_hex(&raw) == expected_sha1 {
                write_file(&dest, &raw)?;
                return Ok((id, serde_json::from_slice(&raw)?));
            }
        }
    }

    // The asset index is hundreds of KB — the download client, so a slow
    // link cannot trip the 22 s whole-request cap.
    let client = catalog::http_download_client().map_err(|e| anyhow!(e))?;
    let res = client
        .get(&url)
        .send()
        .await
        .map_err(|e| anyhow!("fetching the asset index: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("fetching the asset index: {e}"))?;
    let bytes = res
        .bytes()
        .await
        .map_err(|e| anyhow!("reading the asset index: {e}"))?
        .to_vec();
    if expected_size > 0 && bytes.len() as u64 != expected_size {
        bail!(
            "asset index is {} bytes but the manifest says {expected_size}",
            bytes.len()
        );
    }
    if !expected_sha1.is_empty() && sha1_hex(&bytes) != expected_sha1 {
        bail!("the asset index failed its sha1 check");
    }

    write_file(&dest, &bytes)?;

    let parsed: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing the asset index for {id}"))?;
    Ok((id, parsed))
}

// ---------------------------------------------------------------------------
// Objects — scoped-thread parallel download
// ---------------------------------------------------------------------------

const OBJECT_WORKERS: usize = 8;
/// This many failures in a row mean the host is unreachable: give up
/// instead of waiting out a timeout for every object.
const MAX_FAILURES_IN_A_ROW: usize = 8;
pub(crate) const OBJECT_BASE: &str = "https://resources.download.minecraft.net";

async fn fetch_object(client: &reqwest::Client, url: &str, size: u64) -> Result<Vec<u8>> {
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|e| anyhow!("fetch: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("fetch: {e}"))?;
    let bytes = res
        .bytes()
        .await
        .map_err(|e| anyhow!("read: {e}"))?
        .to_vec();
    if size > 0 && bytes.len() as u64 != size {
        bail!("object is {} bytes, expected {size}", bytes.len());
    }
    Ok(bytes)
}

/// Fetch one object into the shared store; returns its size.
async fn store_object(client: &reqwest::Client, base: &str, hash: &str, size: u64) -> Result<u64> {
    let dest = config::asset_object_path(hash)?;
    let prefix = &hash[..2.min(hash.len())];
    let bytes = fetch_object(client, &format!("{base}/{prefix}/{hash}"), size).await?;
    write_file(&dest, &bytes)?;
    Ok(bytes.len() as u64)
}

/// Download every object of `index` into `objects/<2-char>/<hash>`.
/// Stops early when the host is unreachable ([`MAX_FAILURES_IN_A_ROW`]).
/// Present-and-right-sized objects are skipped (pre-counted as done in
/// `progress`); the rest download through [`OBJECT_WORKERS`] scoped
/// threads, each with its own current-thread tokio runtime (the crate's
/// reqwest is async-only and the callers run outside any tokio context).
/// Blocking — call from a background executor. Returns the number of
/// objects downloaded this run.
pub fn download_objects_blocking(index: &Value, progress: &ProgressHandle) -> Result<usize> {
    download_objects_from(OBJECT_BASE, index, progress)
}

/// [`download_objects_blocking`] from the asset host at `base`.
pub fn download_objects_from(
    base: &str,
    index: &Value,
    progress: &ProgressHandle,
) -> Result<usize> {
    let pending = missing_objects(index)?;
    let total = index["objects"].as_object().map_or(0, |o| o.len()) as u64;
    progress.set_objects_total(total);
    progress.note_objects_done(total - pending.len() as u64);

    let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(pending)));
    let workers = OBJECT_WORKERS.min(queue.lock().map(|q| q.len().max(1)).unwrap_or(1));
    let downloaded = Arc::new(AtomicU64::new(0));
    let failures_in_a_row = Arc::new(AtomicUsize::new(0));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let queue = Arc::clone(&queue);
            let progress = Arc::clone(&progress.inner);
            let downloaded = Arc::clone(&downloaded);
            let failures_in_a_row = Arc::clone(&failures_in_a_row);
            scope.spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                // Object downloads too — same stall-detection rule.
                let Ok(client) = catalog::http_download_client() else {
                    return;
                };
                rt.block_on(async {
                    while failures_in_a_row.load(Ordering::Relaxed) < MAX_FAILURES_IN_A_ROW {
                        let item = {
                            let Ok(mut q) = queue.lock() else { break };
                            q.pop_front()
                        };
                        let Some((hash, size)) = item else {
                            break;
                        };
                        match store_object(&client, base, &hash, size).await {
                            Ok(bytes) => {
                                failures_in_a_row.store(0, Ordering::Relaxed);
                                downloaded.fetch_add(1, Ordering::Relaxed);
                                ProgressHandle::from_inner(&progress).note_object(bytes);
                            }
                            Err(e) => {
                                failures_in_a_row.fetch_add(1, Ordering::Relaxed);
                                tracing::warn!("asset object {hash}: {e}");
                            }
                        }
                    }
                });
            });
        }
        // The scope joins every worker on exit.
    });

    Ok(downloaded.load(Ordering::Relaxed) as usize)
}

impl ProgressHandle {
    fn from_inner(inner: &Arc<ProgressInner>) -> Self {
        Self {
            inner: Arc::clone(inner),
        }
    }
}

// ---------------------------------------------------------------------------
// The whole vanilla prep — one blocking call for the background executor
// ---------------------------------------------------------------------------

/// What one vanilla-prep run produced.
#[derive(Clone, Debug)]
pub struct VanillaPrepReport {
    pub jar_path: PathBuf,
    pub index_id: String,
    pub index_path: PathBuf,
    pub objects_downloaded: usize,
    /// The version's own library jars + natives that are on disk
    /// (already-complete files count too — the step is a no-op walk
    /// when everything is present).
    pub libraries: usize,
}

/// "Make sure this game version's vanilla parts are present": jar →
/// libraries → index → objects, updating `progress` as steps complete.
/// `with_objects` is false for the modded flows (their objects step runs
/// on first launch). Blocking — call from a background executor.
pub fn prepare_vanilla_blocking(
    version: &str,
    with_objects: bool,
    progress: &ProgressHandle,
) -> Result<VanillaPrepReport> {
    // Step 1 — client jar (never re-downloads when complete). The handle
    // receives the manifest's expected size + streamed byte counts, so the
    // preparing dialog shows a real jar fraction.
    if needs_client_jar(version) {
        crate::downloads::download_client_jar_blocking_with(version, Some(progress))
            .map_err(|e| anyhow!("client jar: {e}"))?;
    }
    progress.set_jar_done();

    // Step 1½ — the version's own libraries (launchwrapper, LWJGL,
    // JInput… into the shared maven tree; per-OS natives into the
    // natives cache). A no-op walk when everything is already on disk —
    // every file is sha1/size-checked, never re-downloaded.
    let libraries = match crate::downloads::download_libraries_blocking(version) {
        Ok(report) => report.artifacts + report.natives,
        Err(e) => {
            // The libraries are launch-critical, but an offline prepare
            // that already has everything cached still succeeds below —
            // the launch self-heal (launch.rs) retries this too.
            tracing::warn!("libraries for {version}: {e}");
            0
        }
    };
    progress.set_libs_done();

    // Step 2 — asset index (sha1-verified; skipped when present+matching).
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building tokio runtime")?;
    let (id, index_value) = rt.block_on(download_index(version))?;
    progress.set_index_done();
    let index_file = index_path(version)?;

    // Step 3 — objects (the modded flows defer this to first launch).
    let mut objects_downloaded = 0usize;
    if with_objects {
        objects_downloaded = download_objects_blocking(&index_value, progress)?;
    }

    Ok(VanillaPrepReport {
        jar_path: crate::downloads::client_jar_dest(version)?,
        index_id: id,
        index_path: index_file,
        objects_downloaded,
        libraries,
    })
}

pub(crate) fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hasher.digest().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_known_vector() {
        // sha1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn progress_fraction_walks_the_four_steps() {
        let handle = ProgressHandle::new();
        assert!((handle.fraction() - 0.0).abs() < 1e-6);

        handle.set_objects_total(4);
        // jar + libraries + index done, 2 of 4 objects → (3 + 2) / (3 + 4).
        handle.set_jar_done();
        handle.set_libs_done();
        handle.set_index_done();
        handle.note_object(10);
        handle.note_object(20);
        assert!((handle.fraction() - 5.0 / 7.0).abs() < 1e-6);

        let snap = handle.snapshot();
        assert!(snap.jar_done && snap.libs_done && snap.index_done);
        assert_eq!(snap.objects_done, 2);
        assert_eq!(snap.objects_total, 4);
        assert_eq!(snap.bytes, 30);
    }

    #[test]
    fn fraction_stays_in_range() {
        let handle = ProgressHandle::new();
        handle.set_jar_done();
        handle.set_libs_done();
        handle.set_index_done();
        handle.set_objects_total(2);
        handle.note_object(1);
        handle.note_object(1);
        handle.note_object(1); // over-count is clamped
        assert!((handle.fraction() - 1.0).abs() < 1e-6);
    }
}
