//! Minecraft client-jar downloads, in the MultiMC-style maven layout.
//!
//! `launcher/assets/download/com/mojang/minecraft/<version>/minecraft-<version>.jar`
//!
//! The version's package URL comes from the cached Mojang manifest
//! (`launcher::java::catalog` caches the full manifest JSON); the version
//! JSON then points at the client jar. Integrity is verified against the
//! manifest's size (a mismatched file is re-downloaded), and an already
//! complete jar is never downloaded twice.

use anyhow::Result;
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::config;
use crate::java::catalog;

/// One downloaded jar on disk: file name + bytes.
pub type ClientJar = (String, u64);

/// Every client jar under `launcher/assets/download` (recursive, sorted by
/// file name). Jars other launchers dropped into the tree are listed too.
pub fn list_client_jars() -> Vec<ClientJar> {
    let mut out = Vec::new();
    let Some(root) = config::assets_download_dir().ok() else {
        return out;
    };
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) == Some("jar") {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                out.push((name, size));
            }
        }
    }
    out.sort();
    out
}

/// Delete a downloaded jar by file name. Returns whether the file existed.
pub fn delete_client_jar(name: &str) -> Result<bool> {
    // Only exact file names are accepted; the leading path can never be
    // influenced by the caller, and `..` components are rejected outright.
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        anyhow::bail!("invalid jar name");
    }
    let root = config::assets_download_dir()?;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.file_name().map(|n| n == name).unwrap_or(false) {
                std::fs::remove_file(&path)?;
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The maven path a version's client jar downloads to.
pub fn client_jar_dest(version: &str) -> Result<PathBuf> {
    config::maven_jar_path("com.mojang", "minecraft", version, None)
}

/// Blocking driver: resolves and downloads a version's client jar on the
/// current thread (call from a background executor).
pub fn download_client_jar_blocking(version: &str) -> Result<PathBuf, String> {
    download_client_jar_blocking_with(version, None)
}

/// Blocking driver with progress: `progress` (when given) receives the
/// manifest's expected size up front and per-chunk byte counts while the
/// jar streams in — the preparing dialog turns that into a real fraction
/// (the flat-until-10%, wavy-after bar).
pub fn download_client_jar_blocking_with(
    version: &str,
    progress: Option<&crate::java::assets::ProgressHandle>,
) -> Result<PathBuf, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(download_client_jar_progress(version, progress))
}

/// Resolve a version's client jar from the cached Mojang manifest and
/// download it into the maven layout. An already-complete jar (size matches
/// the manifest) is returned as-is — no re-download.
pub async fn download_client_jar(version: &str) -> Result<PathBuf, String> {
    download_client_jar_progress(version, None).await
}

/// [`download_client_jar`] with optional byte-level progress. The body is
/// streamed in chunks so a huge jar shows real movement instead of a bar
/// stuck at zero until the whole file lands.
pub async fn download_client_jar_progress(
    version: &str,
    progress: Option<&crate::java::assets::ProgressHandle>,
) -> Result<PathBuf, String> {
    // The version JSON (cached on disk the first time) points at the jar.
    let detail = ensure_version_json(version).await?;
    let client_dl = detail
        .pointer("/downloads/client")
        .cloned()
        .ok_or("the version JSON has no client download")?;
    let jar_url = client_dl
        .get("url")
        .and_then(|u| u.as_str())
        .ok_or("the client download has no URL")?
        .to_string();
    let expected_size = client_dl.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
    if let Some(p) = progress {
        p.set_jar_total(expected_size);
    }

    let dest = client_jar_dest(version).map_err(|e| e.to_string())?;
    // Already downloaded (and complete)? Keep it.
    if dest.is_file()
        && (expected_size == 0
            || std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) == expected_size)
    {
        tracing::info!(
            "Client jar for {version} already present: {}",
            dest.display()
        );
        if let Some(p) = progress {
            p.set_jar_done();
        }
        return Ok(dest);
    }

    // The jar is the biggest single fetch of the prepare flow and the user's
    // connection can be slower than a whole-request cap tolerates. The
    // download client (connect + stall timeouts, no 22 s whole-request
    // cap) is the one that fits: a body slower than 22 s used to die on
    // every attempt as an opaque "error decoding response body" — the
    // JSON client's total timeout firing mid-stream. Three full attempts
    // with backoff; the progress bar stays monotonic by only reporting
    // bytes beyond what earlier attempts already pushed through.
    let client = catalog::http_download_client().map_err(|e| e.to_string())?;
    let mut bytes: Vec<u8> = Vec::new();
    let mut last_err = String::new();
    let mut notified: u64 = 0;
    for attempt in 0..3u32 {
        bytes.clear();
        let outcome = async {
            let response = client
                .get(&jar_url)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?;
            let mut stream = response.bytes_stream();
            let mut buf: Vec<u8> =
                Vec::with_capacity(expected_size.min(64 * 1024 * 1024) as usize);
            while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
                let chunk = chunk.map_err(|e| e.to_string())?;
                buf.extend_from_slice(&chunk);
                if let Some(p) = progress {
                    // High-water mark: a retry restarts from 0, so only
                    // report what goes beyond the previous attempt's best.
                    if buf.len() as u64 > notified {
                        let delta = buf.len() as u64 - notified;
                        p.note_jar_bytes(delta);
                        notified = buf.len() as u64;
                    }
                }
            }
            if expected_size > 0 && buf.len() as u64 != expected_size {
                return Err(format!(
                    "downloaded {} bytes but the manifest says {expected_size}",
                    buf.len()
                ));
            }
            Ok(buf)
        }
        .await;
        match outcome {
            Ok(buf) => {
                bytes = buf;
                break;
            }
            Err(e) => {
                tracing::warn!("client jar download failed (attempt {}/3): {e}", attempt + 1);
                last_err = e;
                if attempt < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        600 * (attempt as u64 + 1),
                    ))
                    .await;
                }
            }
        }
    }
    if bytes.is_empty() {
        return Err(format!("downloading the client jar: {last_err}"));
    }

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    tracing::info!(
        "Downloaded the {version} client jar to {} ({} bytes)",
        dest.display(),
        bytes.len()
    );
    if let Some(p) = progress {
        p.set_jar_done();
    }
    Ok(dest)
}

// ---------------------------------------------------------------------------
// The version package JSON — fetched once, cached under assets/versions
// ---------------------------------------------------------------------------

/// The version's package JSON, from the on-disk cache when present
/// (written the first time the version is prepared). The manifest lookup
/// + retried fetch runs only on a cache miss — launches after that are
/// network-free for metadata.
pub async fn ensure_version_json(version: &str) -> Result<Value, String> {
    // A cached copy that parses is authoritative — no request.
    if let Ok(cached_path) = config::version_json_path(version) {
        if cached_path.is_file() {
            if let Ok(raw) = std::fs::read(&cached_path) {
                if let Ok(value) = serde_json::from_slice::<Value>(&raw) {
                    return Ok(value);
                }
            }
        }
    }

    let manifest = catalog::cached_manifest_value()
        .ok_or("no cached Mojang manifest — open Discover or press Fetch again first")?;
    let entry = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .ok_or("the cached manifest is malformed")?
        .iter()
        .find(|v| v.get("id").and_then(|i| i.as_str()) == Some(version))
        .ok_or_else(|| format!("version {version} is not in the manifest"))?;
    let package_url = entry
        .get("url")
        .and_then(|u| u.as_str())
        .ok_or("the manifest entry has no package URL")?
        .to_string();

    // The version package JSON can be hundreds of KB — the download
    // client, so a slow link cannot trip the 22 s whole-request cap.
    let client = catalog::http_download_client().map_err(|e| e.to_string())?;
    // Fetch the body as raw bytes and parse locally, with retries. Mojang's
    // CDN occasionally lies about Content-Length or drops the connection
    // mid-body; `.json()` then surfaces as "error decoding response body"
    // and the whole prepare fails. Byte-level reads see short bodies as
    // plain I/O errors, which the retry loop absorbs; parsing a complete
    // body locally can't hit the decoder path at all.
    let mut detail: Option<Value> = None;
    let mut last_err = String::new();
    for attempt in 0..3 {
        let outcome = async {
            let resp = client
                .get(&package_url)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?;
            let body = resp.bytes().await.map_err(|e| e.to_string())?;
            serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string())
        }
        .await;
        match outcome {
            Ok(v) => {
                detail = Some(v);
                break;
            }
            Err(e) => {
                if attempt == 0 {
                    tracing::warn!("version package JSON fetch failed (attempt 1/3): {e}");
                }
                last_err = e;
                if attempt < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        400 * (attempt as u64 + 1),
                    ))
                    .await;
                }
            }
        }
    }
    let detail: Value =
        detail.ok_or_else(|| format!("fetching the version JSON: {last_err}"))?;

    // Cache it — launches read mainClass / assetIndex / libraries from here.
    if let Ok(cached_path) = config::version_json_path(version) {
        if let Some(parent) = cached_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&cached_path, serde_json::to_vec(&detail).unwrap_or_default());
    }
    Ok(detail)
}

/// The cached version JSON off disk, if it exists (no network).
pub fn cached_version_json(version: &str) -> Option<Value> {
    let path = config::version_json_path(version).ok()?;
    let raw = std::fs::read(path).ok()?;
    serde_json::from_slice(&raw).ok()
}

// ---------------------------------------------------------------------------
// The version's libraries — artifacts for the classpath, natives for
// java.library.path
// ---------------------------------------------------------------------------

/// This launcher's OS as the version JSON's rules name it.
pub fn current_os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

/// This launcher's architectures as the rules may name them.
fn current_arch_names() -> [&'static str; 3] {
    if cfg!(target_arch = "aarch64") {
        ["arm64", "aarch64", "arm64-v8a"]
    } else if cfg!(target_arch = "x86_64") {
        ["x86_64", "x64", "amd64"]
    } else if cfg!(target_arch = "arm") {
        ["arm", "armv7", "armeabi-v7a"]
    } else {
        ["unknown-arch", "", "unknown-arch"]
    }
}

/// Does one `{"action", "os": {name, arch}}` rule match this machine?
fn rule_matches(rule: &Value) -> bool {
    let Some(os) = rule.get("os") else {
        // No os filter — matches every machine.
        return true;
    };
    if let Some(name) = os.get("name").and_then(|n| n.as_str()) {
        if name != current_os_name() {
            return false;
        }
    }
    if let Some(arch) = os.get("arch").and_then(|a| a.as_str()) {
        let ours = current_arch_names();
        if !ours.contains(&arch) {
            return false;
        }
    }
    true
}

/// The classic rules dance: absent rules allow everything; present rules
/// default to disallowed and the LAST matching rule wins.
pub(crate) fn library_allowed(lib: &Value) -> bool {
    let Some(rules) = lib.get("rules").and_then(|r| r.as_array()) else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule) {
            allowed = rule.get("action").and_then(|a| a.as_str()) == Some("allow");
        }
    }
    allowed
}

/// One downloadable file of a library entry: url + sha1 + size + where it
/// goes on disk.
pub struct LibraryFile {
    pub url: String,
    pub sha1: String,
    pub size: u64,
    /// The file name under the target root (maven path).
    pub rel_path: String,
}

/// The folder under a library root that holds LWJGL, one folder per version.
const LWJGL_DIR: &str = "LWJGL";

impl LibraryFile {
    /// Where the file goes under `root`: LWJGL into `LWJGL/<version>/`,
    /// everything else at its maven path.
    pub(crate) fn dest(&self, root: &Path) -> PathBuf {
        let parts: Vec<&str> = self.rel_path.split('/').collect();
        match parts.as_slice() {
            ["org", "lwjgl", .., version, file] => root.join(LWJGL_DIR).join(version).join(file),
            _ => root.join(&self.rel_path),
        }
    }

    /// The copy on disk: at `dest`, or at the maven path where launchers up
    /// to 0.1.1 kept LWJGL too.
    fn installed(&self, root: &Path) -> Option<PathBuf> {
        [self.dest(root), root.join(&self.rel_path)]
            .into_iter()
            .find(|path| path.is_file())
    }
}

/// Is `path` an LWJGL file under `root`, in the version folders or at the
/// old maven path?
pub(crate) fn is_lwjgl_path(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .is_ok_and(|rel| rel.starts_with(LWJGL_DIR) || rel.starts_with("org/lwjgl"))
}

/// Is `root` the launcher's own download folder, not one the user picked?
fn is_default_download_dir(root: &Path) -> bool {
    config::assets_download_dir().is_ok_and(|own| {
        own == root
            || matches!((own.canonicalize(), root.canonicalize()), (Ok(a), Ok(b)) if a == b)
    })
}

/// The LWJGL jars `version` runs with under `root`. `None` when the version
/// JSON is not cached, or when a folder the user picked lacks one of them.
pub(crate) fn lwjgl_jars(root: &Path, version: &str) -> Option<Vec<PathBuf>> {
    let detail = cached_version_json(version)?;
    let named: Vec<LibraryFile> = detail
        .get("libraries")?
        .as_array()?
        .iter()
        .filter(|lib| library_allowed(lib))
        .filter_map(artifact_file)
        .filter(|file| file.rel_path.starts_with("org/lwjgl/"))
        .collect();
    let jars: Vec<PathBuf> = named.iter().filter_map(|f| f.installed(root)).collect();
    let usable = jars.len() == named.len() || is_default_download_dir(root);
    (!named.is_empty() && usable).then_some(jars)
}

/// The `downloads.artifact` of a library entry (the classpath jar).
pub(crate) fn artifact_file(lib: &Value) -> Option<LibraryFile> {
    let artifact = lib.pointer("/downloads/artifact")?;
    Some(LibraryFile {
        url: artifact.get("url")?.as_str()?.to_string(),
        sha1: artifact
            .get("sha1")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .to_string(),
        size: artifact.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
        rel_path: artifact.get("path")?.as_str()?.to_string(),
    })
}

/// The natives classifier jar of a library entry for THIS OS, if any —
/// `natives` maps the os name to a classifier (possibly `${arch}`),
/// resolved against `downloads.classifiers`.
pub fn natives_file(lib: &Value) -> Option<LibraryFile> {
    let classifier_name = lib
        .get("natives")?
        .get(current_os_name())?
        .as_str()?
        .replace("${arch}", "64");
    let classifier = lib
        .pointer("/downloads/classifiers")?
        .get(&classifier_name)?;
    Some(LibraryFile {
        url: classifier.get("url")?.as_str()?.to_string(),
        sha1: classifier
            .get("sha1")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .to_string(),
        size: classifier.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
        rel_path: classifier.get("path")?.as_str()?.to_string(),
    })
}

/// A jar that exists and matches its expected sha1 (when given).
fn file_is_complete(path: &Path, sha1: &str, size: u64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || (size > 0 && meta.len() != size) {
        return false;
    }
    if sha1.is_empty() {
        return true;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let mut hasher = sha1_smol::Sha1::new();
    hasher.update(&bytes);
    hasher.digest().to_string() == sha1
}

/// Download one library file unless a complete copy is already there.
pub(crate) async fn fetch_library_file(
    client: &reqwest::Client,
    file: &LibraryFile,
    dest_root: &Path,
) -> Result<(), String> {
    let dest = file.dest(dest_root);
    if file_is_complete(&dest, &file.sha1, file.size) {
        return Ok(());
    }
    let old = dest_root.join(&file.rel_path);
    if old != dest && file_is_complete(&old, &file.sha1, file.size) {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::copy(&old, &dest).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let mut last_err = String::new();
    for attempt in 0..3u32 {
        let outcome = async {
            let resp = client
                .get(&file.url)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?;
            let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
            if file.size > 0 && bytes.len() as u64 != file.size {
                return Err(format!(
                    "downloaded {} bytes but the manifest says {}",
                    bytes.len(),
                    file.size
                ));
            }
            if !file.sha1.is_empty()
                && {
                    let mut hasher = sha1_smol::Sha1::new();
                    hasher.update(&bytes);
                    hasher.digest().to_string() != file.sha1
                }
            {
                return Err("the downloaded jar does not match its manifest sha1".into());
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
            Ok(())
        }
        .await;
        match outcome {
            Ok(()) => return Ok(()),
            Err(e) => {
                tracing::warn!(
                    "library {} download failed (attempt {}/3): {e}",
                    file.rel_path,
                    attempt + 1
                );
                last_err = e.to_string();
                if attempt < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        400 * (attempt as u64 + 1),
                    ))
                    .await;
                }
            }
        }
    }
    Err(format!("{}: {last_err}", file.rel_path))
}

/// What a `download_libraries` run did.
pub struct LibrariesReport {
    /// Classpath jars that are (now) on disk under `assets/download`.
    pub artifacts: usize,
    /// Natives jars that are (now) on disk under `assets/natives`.
    pub natives: usize,
    /// The libraries that could not be resolved (empty = everything landed).
    pub failures: Vec<String>,
}

/// Download the version's libraries: every rule-allowed
/// `downloads.artifact` into the shared maven tree under
/// `assets/download` (so the launch classpath's tree walk picks them up),
/// and the per-OS `natives` classifier jars into `assets/natives`. LWJGL
/// goes into `LWJGL/<version>/` in both.
/// Already-complete files are verified (sha1 + size) and skipped.
pub async fn download_libraries(version: &str) -> Result<LibrariesReport, String> {
    let detail = ensure_version_json(version).await?;
    let mut report = LibrariesReport {
        artifacts: 0,
        natives: 0,
        failures: Vec::new(),
    };
    let Some(libs) = detail.get("libraries").and_then(|l| l.as_array()) else {
        return Ok(report);
    };
    // Library jars are real downloads — the download client, not the
    // 22 s JSON one (a slow link must not trip a whole-request cap).
    let client = catalog::http_download_client().map_err(|e| e.to_string())?;
    let download_root = config::assets_download_dir().map_err(|e| e.to_string())?;
    let natives_root = config::natives_cache_dir().map_err(|e| e.to_string())?;

    for lib in libs {
        if !library_allowed(lib) {
            continue;
        }
        if let Some(artifact) = artifact_file(lib) {
            match fetch_library_file(&client, &artifact, &download_root).await {
                Ok(()) => report.artifacts += 1,
                Err(e) => report.failures.push(e),
            }
        }
        if let Some(native) = natives_file(lib) {
            match fetch_library_file(&client, &native, &natives_root).await {
                Ok(()) => report.natives += 1,
                Err(e) => report.failures.push(e),
            }
        }
    }
    Ok(report)
}

/// Blocking driver for [`download_libraries`] (call from a background
/// executor).
pub fn download_libraries_blocking(version: &str) -> Result<LibrariesReport, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(download_libraries(version))
}

/// Every cached natives jar the version needs on THIS machine (the
/// `assets/natives` tree). Read at launch time to extract into the
/// instance's own natives folder — no network on the launch path.
pub fn cached_natives_jars(version: &str) -> Vec<PathBuf> {
    let Some(detail) = cached_version_json(version) else {
        return Vec::new();
    };
    let Some(libs) = detail.get("libraries").and_then(|l| l.as_array()) else {
        return Vec::new();
    };
    let Ok(natives_root) = config::natives_cache_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for lib in libs {
        if !library_allowed(lib) {
            continue;
        }
        if let Some(native) = natives_file(lib) {
            out.extend(native.installed(&natives_root));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jar_names_with_path_parts_are_rejected() {
        assert!(delete_client_jar("../escape.jar").is_err());
        assert!(delete_client_jar("a/b.jar").is_err());
        assert!(delete_client_jar("a\\b.jar").is_err());
    }

    #[test]
    fn the_real_1_0_library_set_resolves_for_linux() {
        // The actual structure of Mojang's 1.0 package JSON (trimmed to
        // the entries the resolver walks).
        let detail: Value = serde_json::json!({
            "libraries": [
                {"name": "net.minecraft:launchwrapper:1.5",
                 "downloads": {"artifact": {"path": "net/minecraft/launchwrapper/1.5/launchwrapper-1.5.jar",
                     "sha1": "5150b9c2951f0fde987ce9c33496e26add1de224", "size": 27787,
                     "url": "https://libraries.minecraft.net/net/minecraft/launchwrapper/1.5/launchwrapper-1.5.jar"}}},
                {"name": "org.lwjgl.lwjgl:lwjgl:2.9.0",
                 "rules": [{"action": "allow"}, {"action": "disallow", "os": {"name": "osx", "version": "^10\\.5\\.\\d$"}}],
                 "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/lwjgl/2.9.0/lwjgl-2.9.0.jar",
                     "sha1": "5654d06e61a1bba7ae1e7f5233e1106be64c91cd", "size": 994633,
                     "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.0/lwjgl-2.9.0.jar"}}},
                {"name": "org.lwjgl.lwjgl:lwjgl:2.9.1-nightly-20130708-debug3",
                 "rules": [{"action": "allow", "os": {"name": "osx", "version": "^10\\.5\\.\\d$"}}],
                 "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/lwjgl/2.9.1-nightly-20130708-debug3/lwjgl-2.9.1-nightly-20130708-debug3.jar",
                     "sha1": "884511652c756fac16b37236f863f346bd1ea121", "size": 996625,
                     "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.1-nightly-20130708-debug3/lwjgl-2.9.1-nightly-20130708-debug3.jar"}}},
                {"name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.0",
                 "rules": [{"action": "allow"}, {"action": "disallow", "os": {"name": "osx", "version": "^10\\.5\\.\\d$"}}],
                 "natives": {"linux": "natives-linux", "osx": "natives-osx", "windows": "natives-windows"},
                 "extract": {"exclude": ["META-INF/"]},
                 "downloads": {"classifiers": {
                     "natives-linux": {"path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar",
                         "sha1": "2ba5dcb11048147f1a74eff2deb192c001321f77", "size": 569061,
                         "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar"}}}}
            ]
        });
        let libs = detail.get("libraries").and_then(|l| l.as_array()).unwrap();

        // launchwrapper: no rules — always in.
        assert!(library_allowed(&libs[0]));
        assert!(artifact_file(&libs[0]).is_some());
        assert!(natives_file(&libs[0]).is_none());

        // lwjgl 2.9.0: allowed everywhere but one osx version.
        assert!(library_allowed(&libs[1]));

        // The osx-only nightly: never on this machine.
        assert_eq!(library_allowed(&libs[2]), current_os_name() == "osx");

        // lwjgl-platform: the linux classifier resolves on linux.
        let native = natives_file(&libs[3]);
        if current_os_name() == "linux" {
            let native = native.expect("the linux natives jar resolves");
            assert!(native.rel_path.ends_with("lwjgl-platform-2.9.0-natives-linux.jar"));
            assert!(native.url.starts_with("https://libraries.minecraft.net/"));
        }
        assert!(library_allowed(&libs[3]));
    }
}
