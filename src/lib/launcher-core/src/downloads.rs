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
use std::path::PathBuf;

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
        .ok_or("the manifest entry has no package URL")?;

    let client = catalog::http_client().map_err(|e| e.to_string())?;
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
                .get(package_url)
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
    let detail: Value = detail.ok_or_else(|| format!("fetching the version JSON: {last_err}"))?;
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
    // connection cuts it mid-stream ("error decoding response body" straight
    // from reqwest's decompression layer, one bad chunk killing the whole
    // prepare). Three full attempts with backoff; the progress bar stays
    // monotonic by only reporting bytes beyond what earlier attempts
    // already pushed through.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jar_names_with_path_parts_are_rejected() {
        assert!(delete_client_jar("../escape.jar").is_err());
        assert!(delete_client_jar("a/b.jar").is_err());
        assert!(delete_client_jar("a\\b.jar").is_err());
    }
}
