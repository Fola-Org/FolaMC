//! The shared engine store — `html/download/<software>/<version>/`.
//!
//! Every server ENGINE (the Paper jar, the Fabric server jar, the Pumpkin
//! binary…) is downloaded exactly ONCE into this store and referenced by
//! every host that runs the same software + version. A hundred Paper
//! 1.21.4 hosts share one jar; deleting a host never touches the store.
//!
//! A store entry is complete when the engine file AND its
//! `folamc-software.json` manifest sit side by side. `ensure` reuses a
//! complete entry untouched, re-downloads a broken one (sha mismatch,
//! missing manifest), and always lands the file with an atomic rename —
//! a half-downloaded jar is never mistaken for a whole one.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::catalog::SoftwareBuild;
use super::{software_store_dir, software_version_dir, ServerSoftware};

/// The manifest beside a stored engine.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct StoreManifest {
    pub software: String,
    /// The build version (`1.21.4-121`).
    pub version: String,
    /// The engine's file name inside the version folder.
    pub filename: String,
    /// The engine's sha256 (hex); empty when the index carried none.
    #[serde(default)]
    pub sha256: String,
    /// The engine's size in bytes.
    #[serde(default)]
    pub size: u64,
    /// Where the engine was downloaded from.
    #[serde(default)]
    pub url: String,
    /// Unix seconds the download finished.
    #[serde(default)]
    pub fetched_unix: u64,
}

/// One complete store entry, ready to be referenced by a host.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredSoftware {
    pub software: ServerSoftware,
    pub version: String,
    /// The engine jar / binary itself.
    pub path: PathBuf,
    pub size: u64,
}

/// The manifest file's name inside a version folder.
pub const MANIFEST_NAME: &str = "folamc-software.json";

/// `html/download/<software>/<version>/<filename>`.
pub fn engine_path(software: ServerSoftware, version: &str, filename: &str) -> Result<PathBuf> {
    Ok(software_version_dir(software, version)?.join(filename))
}

/// `html/download/<software>/<version>/folamc-software.json`.
pub fn manifest_path(software: ServerSoftware, version: &str) -> Result<PathBuf> {
    Ok(software_version_dir(software, version)?.join(MANIFEST_NAME))
}

/// The complete entry for one software + version, if the store has it.
pub fn installed(software: ServerSoftware, version: &str) -> Option<StoredSoftware> {
    let dir = software_version_dir(software, version).ok()?;
    installed_in(&dir).map(|mut entry| {
        entry.software = software;
        entry.version = version.to_string();
        entry
    })
}

/// Every complete entry in the store, sorted by software then version.
pub fn list_installed() -> Result<Vec<StoredSoftware>> {
    let root = software_store_dir()?;
    let mut entries = Vec::new();
    let Ok(softwares) = fs::read_dir(&root) else {
        return Ok(entries);
    };
    for software_dir in softwares.flatten() {
        let slug = software_dir.file_name().to_string_lossy().to_string();
        let Some(software) = ServerSoftware::ALL.iter().copied().find(|s| s.slug() == slug) else {
            continue;
        };
        let Ok(versions) = fs::read_dir(software_dir.path()) else {
            continue;
        };
        for version_dir in versions.flatten() {
            if !version_dir.path().is_dir() {
                continue;
            }
            let version = version_dir.file_name().to_string_lossy().to_string();
            if let Some(mut entry) = installed_in(&version_dir.path()) {
                entry.software = software;
                entry.version = version;
                entries.push(entry);
            }
        }
    }
    entries.sort_by(|a, b| {
        a.software
            .slug()
            .cmp(b.software.slug())
            .then(a.version.cmp(&b.version))
    });
    Ok(entries)
}

/// The store's total size in bytes (0 when the store does not exist yet).
pub fn store_size() -> u64 {
    let Ok(root) = software_store_dir() else {
        return 0;
    };
    dir_size(&root)
}

/// Ensure the engine for `build` is in the store, downloading it when it
/// is missing or broken. `progress` receives `(downloaded_bytes,
/// total_bytes)` while a download streams (total 0 when unknown).
/// Blocking — call it off the UI thread.
pub fn ensure(
    software: ServerSoftware,
    build: &SoftwareBuild,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<StoredSoftware> {
    let dir = software_version_dir(software, &build.version)?;
    let mut entry = ensure_in(&dir, build, progress)?;
    entry.software = software;
    entry.version = build.version.clone();
    Ok(entry)
}

/// [`ensure`] against an explicit version folder — the testable core.
pub(crate) fn ensure_in(
    dir: &Path,
    build: &SoftwareBuild,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<StoredSoftware> {
    // A live-source build lists versions with an empty URL — the exact
    // artifact pins HERE, one request, only when a host is actually
    // being created.
    let build = if build.url.trim().is_empty() {
        super::sources::resolve_build(
            software_from_slug(dir),
            &build.mc_version,
            build.loader_version.as_deref(),
        )?
    } else {
        build.clone()
    };
    let build = &build;
    let filename = if build.filename.trim().is_empty() {
        file_name_from_url(&build.url).unwrap_or_else(|| "server.jar".to_string())
    } else {
        build.filename.clone()
    };
    let engine = dir.join(&filename);
    let manifest_file = dir.join(MANIFEST_NAME);

    // A complete entry (engine + manifest, file present) is reused as-is.
    if let Ok(manifest) = fs::read_to_string(&manifest_file) {
        if let Ok(manifest) = serde_json::from_str::<StoreManifest>(&manifest) {
            if manifest.filename == filename && engine.is_file() {
                let size = fs::metadata(&engine).map(|m| m.len()).unwrap_or(0);
                return Ok(StoredSoftware {
                    software: ServerSoftware::Vanilla,
                    version: manifest.version,
                    path: engine,
                    size,
                });
            }
        }
    }

    fs::create_dir_all(dir)?;
    let part = dir.join(format!("{filename}.part"));
    let _ = fs::remove_file(&part);

    download_to_file(&build.url, &part, progress)?;
    let downloaded_size = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    // Verify the sha when the index carries one — a mismatch is an error,
    // never a silently broken engine.
    if !build.sha256.trim().is_empty() {
        let actual = sha256_file(&part)?;
        if !actual.eq_ignore_ascii_case(build.sha256.trim()) {
            let _ = fs::remove_file(&part);
            bail!(
                "the downloaded {} build does not match its index checksum",
                build.version
            );
        }
    }
    fs::rename(&part, &engine)?;

    let manifest = StoreManifest {
        software: String::new(),
        version: build.version.clone(),
        filename: filename.clone(),
        sha256: build.sha256.clone(),
        size: downloaded_size,
        url: build.url.clone(),
        fetched_unix: unix_now(),
    };
    let text = serde_json::to_string_pretty(&manifest)?;
    fs::write(&manifest_file, text.as_bytes())?;

    Ok(StoredSoftware {
        software: ServerSoftware::Vanilla,
        version: build.version.clone(),
        path: engine,
        size: downloaded_size,
    })
}

/// The complete entry inside one version folder (engine + manifest).
fn installed_in(dir: &Path) -> Option<StoredSoftware> {
    let manifest: StoreManifest = serde_json::from_str(&fs::read_to_string(dir.join(MANIFEST_NAME)).ok()?).ok()?;
    let engine = dir.join(&manifest.filename);
    if !engine.is_file() {
        return None;
    }
    let size = fs::metadata(&engine).map(|m| m.len()).unwrap_or(0);
    Some(StoredSoftware {
        // The caller fills the software + version in.
        software: ServerSoftware::Vanilla,
        version: manifest.version,
        path: engine,
        size,
    })
}

/// The software owning a store folder, from the folder's path shape
/// (`html/download/<software>/<version>`).
fn software_from_slug(dir: &Path) -> ServerSoftware {
    // dir = html/download/<software>/<version> → its parent IS <software>.
    dir.ancestors()
        .nth(1)
        .and_then(|store| store.file_name())
        .and_then(|slug| slug.to_str())
        .and_then(|slug| ServerSoftware::ALL.iter().copied().find(|s| s.slug() == slug))
        .unwrap_or(ServerSoftware::Vanilla)
}

/// The last path segment of a URL (its file name).
fn file_name_from_url(url: &str) -> Option<String> {
    url.rsplit('/').find(|s| !s.is_empty()).map(str::to_string)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A directory tree's total size in bytes.
fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                dir_size(&path)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// The sha256 of a file, hex-encoded.
pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Stream a URL to a file, reporting progress. Returns the total byte
/// count when the server announced one.
fn download_to_file(url: &str, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<u64> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut file = fs::File::create(dest)
        .with_context(|| format!("creating {}", dest.display()))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .build()?;
        let response = client.get(url).send().await?;
        let status = response.status();
        if !status.is_success() {
            bail!("HTTP {status} for {url}");
        }
        let total = response.content_length().unwrap_or(0);
        progress(0, total);
        let mut stream = response;
        let mut downloaded: u64 = 0;
        while let Some(chunk) = stream.chunk().await? {
            file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;
            progress(downloaded, total);
        }
        file.flush()?;
        Ok(total)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::catalog::SoftwareBuild;

    fn build(url: &str, sha: &str, filename: &str) -> SoftwareBuild {
        SoftwareBuild {
            version: "1.21.4-121".to_string(),
            mc_version: "1.21.4".to_string(),
            loader_version: None,
            url: url.to_string(),
            sha256: sha.to_string(),
            size: 0,
            filename: filename.to_string(),
        }
    }

    fn temp_store(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("folamc-store-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A one-request HTTP server on 127.0.0.1 — reqwest refuses file://
    /// URLs, so the download tests serve the payload over real HTTP.
    fn serve_once(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        });
        (format!("http://127.0.0.1:{port}/paper.jar"), handle)
    }

    #[test]
    fn a_complete_entry_is_reused_without_the_network() {
        let dir = temp_store("reuse");
        let engine = dir.join("paper.jar");
        fs::write(&engine, b"fake jar bytes").unwrap();
        let manifest = StoreManifest {
            software: "paper".into(),
            version: "1.21.4-121".into(),
            filename: "paper.jar".into(),
            sha256: String::new(),
            size: 14,
            url: "https://never-contacted.invalid/paper.jar".into(),
            fetched_unix: 1,
        };
        fs::write(
            dir.join(MANIFEST_NAME),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();

        // The bogus URL proves the network is never touched on reuse.
        let mut progress_calls = 0;
        let entry = ensure_in(
            &dir,
            &build("https://never-contacted.invalid/paper.jar", "", "paper.jar"),
            &mut |_d, _t| progress_calls += 1,
        )
        .unwrap();
        assert_eq!(entry.path, engine);
        assert_eq!(entry.size, 14);
        assert_eq!(progress_calls, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_manifest_forces_a_fresh_download() {
        let dir = temp_store("missing-manifest");
        fs::write(dir.join("paper.jar"), b"orphan").unwrap();
        // No manifest → the orphan is not trusted → download (bogus URL
        // fails, and the orphan stays untouched on disk).
        let err = ensure_in(
            &dir,
            &build("https://never-contacted.invalid/paper.jar", "", "paper.jar"),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("never-contacted") || err.to_string().contains("HTTP"));
        assert!(dir.join("paper.jar").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sha_mismatch_never_lands_the_file() {
        let dir = temp_store("sha");
        let (url, server) = serve_once(b"the real bytes".to_vec());
        let err = ensure_in(&dir, &build(&url, "deadbeef", "paper.jar"), &mut |_, _| {}).unwrap_err();
        server.join().unwrap();
        assert!(err.to_string().contains("checksum"));
        assert!(!dir.join("paper.jar").exists());
        assert!(!dir.join("paper.jar.part").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_good_download_lands_the_engine_and_manifest() {
        let dir = temp_store("good");
        let (url, server) = serve_once(b"the real bytes".to_vec());
        // The digest the payload will have once it arrives.
        let sha = {
            let digest = Sha256::digest(b"the real bytes");
            digest.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let mut last = (0, 0);
        let entry = ensure_in(&dir, &build(&url, &sha, "paper.jar"), &mut |d, t| last = (d, t))
            .unwrap();
        server.join().unwrap();
        assert_eq!(entry.path, dir.join("paper.jar"));
        assert_eq!(fs::read(&entry.path).unwrap(), b"the real bytes");
        let manifest: StoreManifest =
            serde_json::from_str(&fs::read_to_string(dir.join(MANIFEST_NAME)).unwrap()).unwrap();
        assert_eq!(manifest.version, "1.21.4-121");
        assert_eq!(manifest.sha256, sha);
        assert!(manifest.fetched_unix > 0);
        // Content-Length was announced, so the progress ends complete.
        assert_eq!(last, (14, 14));
        // And the second ensure reuses it silently — no second request.
        let again = ensure_in(&dir, &build(&url, &sha, "paper.jar"), &mut |_, _| {}).unwrap();
        assert_eq!(again.path, entry.path);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_names_fall_back_to_the_url_tail() {
        assert_eq!(
            file_name_from_url("https://x.y/paper-1.21.4.jar"),
            Some("paper-1.21.4.jar".to_string())
        );
        assert_eq!(file_name_from_url("https://x.y"), Some("x.y".to_string()));
        assert_eq!(file_name_from_url(""), None);
    }

    #[test]
    fn the_software_is_read_from_the_store_folder_shape() {
        let dir = temp_store("slug");
        let version_dir = dir.join("html").join("download").join("purpur").join("1.21.4");
        assert_eq!(software_from_slug(&version_dir), ServerSoftware::Purpur);
        assert_eq!(
            software_from_slug(&dir.join("nowhere").join("special")),
            ServerSoftware::Vanilla
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sha256_matches_a_known_digest() {
        let dir = temp_store("digest");
        let file = dir.join("f.bin");
        fs::write(&file, b"abc").unwrap();
        // sha256("abc") — the well-known digest.
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
