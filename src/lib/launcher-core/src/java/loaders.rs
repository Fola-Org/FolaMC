//! Mod-loader installation — the Prism-style Maven mapping under
//! `launcher/assets/download/` (`libraries/` in Prism terms).
//!
//! | Loader | Primary loader jar |
//! | :--- | :--- |
//! | Fabric | `net/fabricmc/fabric-loader/<v>/fabric-loader-<v>.jar` |
//! | Forge | `net/minecraftforge/forge/<mc>-<v>/forge-<mc>-<v>-universal.jar` |
//! | NeoForge | `net/neoforged/neoforge/<v>/neoforge-<v>-universal.jar` |
//! | Quilt | `org/quiltmc/quilt-loader/<v>/quilt-loader-<v>.jar` |
//!
//! The primary jar's profile lists the companion libraries (mappings,
//! core libs); each has Maven coordinates + a repo URL + a sha1, and is
//! downloaded to its own Maven-coordinate path (skip-if-present,
//! sha1-verified). Forge/NeoForge installer *processors* need a running
//! JVM — they are deferred to the engine's first launch (the instance
//! records `processors_pending: true`).

use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use sha1_smol::Sha1;
use std::path::PathBuf;
use std::sync::Arc;

use crate::config;
use crate::java::catalog;

/// The loader a prepared instance uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    NeoForge,
    Forge,
    Quilt,
}

impl LoaderKind {
    /// The label the instance dialog / `instance.json` use.
    pub fn label(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "Vanilla",
            LoaderKind::Fabric => "Fabric",
            LoaderKind::NeoForge => "NeoForge",
            LoaderKind::Forge => "Forge",
            LoaderKind::Quilt => "Quilt",
        }
    }

    pub fn from_label(label: &str) -> Self {
        match label {
            "Fabric" => LoaderKind::Fabric,
            "NeoForge" => LoaderKind::NeoForge,
            "Forge" => LoaderKind::Forge,
            "Quilt" => LoaderKind::Quilt,
            _ => LoaderKind::Vanilla,
        }
    }

    /// True for loaders whose installer processors need the engine.
    pub fn defers_processors(self) -> bool {
        matches!(self, LoaderKind::Forge | LoaderKind::NeoForge)
    }
}

/// Progress callback: `(step_fraction, done_libraries, total_libraries)`.
pub type LoaderProgressCb<'a> = &'a (dyn Fn(f32, u64, u64) + Send + Sync + 'a);

/// Polled progress handle for the loader install (the UI reads it from its
/// tick loop while the background executor runs the install).
#[derive(Clone)]
pub struct LoaderProgress {
    done: Arc<std::sync::atomic::AtomicU64>,
    total: Arc<std::sync::atomic::AtomicU64>,
}

impl Default for LoaderProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl LoaderProgress {
    pub fn new() -> Self {
        use std::sync::atomic::AtomicU64;
        Self {
            done: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(0)),
        }
    }

    fn set(&self, done: u64, total: u64) {
        use std::sync::atomic::Ordering;
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    /// `(done, total)` of jars downloaded this run.
    pub fn snapshot(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering;
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// 0..1 over the loader's downloads.
    pub fn fraction(&self) -> f32 {
        let (done, total) = self.snapshot();
        if total == 0 {
            0.0
        } else {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        }
    }
}

/// One companion library resolved from a loader profile.
#[derive(Clone, Debug)]
pub struct LoaderLibrary {
    /// Maven coordinates, e.g. `org.ow2.asm:asm:9.6`.
    pub name: String,
    /// Base repo URL (Maven Central when the profile omits it).
    pub url: String,
    /// sha1 of the jar (empty = unverified).
    pub sha1: String,
}

/// Maven `group:artifact:version[:classifier]` → the download path under
/// `launcher/assets/download/` (`group/path/artifact/version/file.jar`).
pub fn maven_lib_path(coordinates: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = coordinates.split(':').collect();
    let (group, artifact, version, classifier) = match parts.as_slice() {
        [g, a, v] => (*g, *a, *v, None),
        [g, a, v, c] => (*g, *a, *v, Some(*c)),
        _ => bail!("bad Maven coordinates {coordinates:?}"),
    };
    config::maven_jar_path(group, artifact, version, classifier)
}

/// The primary loader jar's destination path (the §table above).
pub fn loader_jar_dest(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
) -> Result<PathBuf> {
    match loader {
        LoaderKind::Vanilla => crate::downloads::client_jar_dest(mc_version),
        LoaderKind::Fabric => {
            config::maven_jar_path("net.fabricmc", "fabric-loader", loader_version, None)
        }
        LoaderKind::Quilt => {
            config::maven_jar_path("org.quiltmc", "quilt-loader", loader_version, None)
        }
        LoaderKind::NeoForge => {
            // `neoforge-<v>-universal.jar`
            config::maven_jar_path(
                "net.neoforged",
                "neoforge",
                loader_version,
                Some("universal"),
            )
        }
        LoaderKind::Forge => {
            // `forge-<mc>-<forge>-universal.jar` under `<mc>-<forge>/`
            let dir_version = format!("{mc_version}-{loader_version}");
            config::maven_jar_path(
                "net.minecraftforge",
                "forge",
                &dir_version,
                Some("universal"),
            )
        }
    }
}

/// The installer jar's destination (`forge-<mc>-<v>-installer.jar`,
/// `neoforge-<v>-installer.jar`) — downloaded for the deferred processors.
pub fn installer_jar_dest(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
) -> Result<PathBuf> {
    match loader {
        LoaderKind::Forge => config::maven_jar_path(
            "net.minecraftforge",
            "forge",
            &format!("{mc_version}-{loader_version}"),
            Some("installer"),
        ),
        LoaderKind::NeoForge => config::maven_jar_path(
            "net.neoforged",
            "neoforge",
            loader_version,
            Some("installer"),
        ),
        _ => bail!("{} has no installer jar", loader.label()),
    }
}

/// The download URL of the primary loader jar.
fn loader_jar_url(loader: LoaderKind, loader_version: &str, mc_version: &str) -> String {
    match loader {
        LoaderKind::Fabric => format!(
            "https://maven.fabricmc.net/net/fabricmc/fabric-loader/{loader_version}/fabric-loader-{loader_version}.jar"
        ),
        LoaderKind::Quilt => format!(
            "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-loader/{loader_version}/quilt-loader-{loader_version}.jar"
        ),
        LoaderKind::NeoForge => format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader_version}/neoforge-{loader_version}-universal.jar"
        ),
        LoaderKind::Forge => format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{v}/forge-{mc}-{v}-universal.jar",
            mc = mc_version,
            v = loader_version
        ),
        LoaderKind::Vanilla => String::new(),
    }
}

/// The installer jar's download URL (Forge / NeoForge only).
fn installer_jar_url(loader: LoaderKind, loader_version: &str, mc_version: &str) -> Option<String> {
    match loader {
        LoaderKind::Forge => Some(format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{v}/forge-{mc}-{v}-installer.jar",
            mc = mc_version,
            v = loader_version
        )),
        LoaderKind::NeoForge => Some(format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar",
            v = loader_version
        )),
        _ => None,
    }
}

/// Fetch the loader's companion-library list. Fabric/Quilt expose a JSON
/// `libraries` array in their loader metadata; Forge/NeoForge keep theirs
/// inside the installer jar's `install_profile.json` — for those we return
/// just the installer jar (its libraries install with the processors).
async fn loader_libraries(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
) -> Result<Vec<LoaderLibrary>> {
    // Loader profiles can be hundreds of KB — the download client, so a
    // slow link cannot trip the 22 s whole-request cap.
    let client = catalog::http_download_client().map_err(|e| anyhow!(e))?;
    let (url, wrap) = match loader {
        LoaderKind::Fabric => (
            format!("https://meta.fabricmc.net/v2/versions/loader/{mc_version}/{loader_version}/profile/json"),
            false,
        ),
        LoaderKind::Quilt => (
            format!("https://meta.quiltmc.org/v3/versions/loader/{mc_version}/{loader_version}/profile/json"),
            false,
        ),
        _ => return Ok(Vec::new()),
    };
    let value: Value = client
        .get(&url)
        .send()
        .await
        .map_err(|e| anyhow!("fetching the {} profile: {e}", loader.label()))?
        .error_for_status()
        .map_err(|e| anyhow!("fetching the {} profile: {e}", loader.label()))?
        .json()
        .await
        .map_err(|e| anyhow!("parsing the {} profile: {e}", loader.label()))?;
    let _ = wrap;
    let mut out = Vec::new();
    if let Some(libs) = value.get("libraries").and_then(|l| l.as_array()) {
        for lib in libs {
            let name = lib.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let url = lib
                .get("url")
                .and_then(|u| u.as_str())
                .unwrap_or("https://libraries.minecraft.net/")
                .to_string();
            let sha1 = lib
                .get("sha1")
                .or_else(|| {
                    lib.get("checksums")
                        .and_then(|c| c.as_array())
                        .and_then(|a| a.first())
                })
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            out.push(LoaderLibrary {
                name: name.to_string(),
                url: url.trim_end_matches('/').to_string(),
                sha1,
            });
        }
    }
    Ok(out)
}

/// The URL of one library jar from its Maven coordinates + repo base.
fn library_jar_url(lib: &LoaderLibrary) -> Result<String> {
    let parts: Vec<&str> = lib.name.split(':').collect();
    let (group, artifact, version, classifier) = match parts.as_slice() {
        [g, a, v] => (*g, *a, *v, None),
        [g, a, v, c] => (*g, *a, *v, Some(*c)),
        _ => bail!("bad Maven coordinates {:?}", lib.name),
    };
    let group_path = group.replace('.', "/");
    let file = match classifier {
        Some(c) if !c.is_empty() => format!("{artifact}-{version}-{c}.jar"),
        _ => format!("{artifact}-{version}.jar"),
    };
    Ok(format!(
        "{}/{group_path}/{artifact}/{version}/{file}",
        lib.url
    ))
}

/// Download one file (bytes, with sha1 verification when `sha1` is set).
async fn fetch_verified(client: &reqwest::Client, url: &str, sha1: &str) -> Result<Vec<u8>> {
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|e| anyhow!("fetch {url}: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("fetch {url}: {e}"))?;
    let bytes = res
        .bytes()
        .await
        .map_err(|e| anyhow!("read {url}: {e}"))?
        .to_vec();
    if !sha1.is_empty() {
        let mut hasher = Sha1::new();
        hasher.update(&bytes);
        let got = hasher.digest().to_string();
        if got != sha1.to_lowercase() {
            bail!("sha1 mismatch for {url}");
        }
    }
    Ok(bytes)
}

fn write_bytes(dest: &PathBuf, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest, bytes)?;
    Ok(())
}

/// The whole modded prep, minus the vanilla parts (those run through
/// `assets::ensure_vanilla_parts` first): download the primary loader jar,
/// then every companion library, then (Forge/NeoForge) the installer jar
/// for the deferred processors. `on_progress` gets
/// `(fraction, done, total)` over jar + libraries.
/// Kept for API compatibility; the polled [`LoaderProgress`] handle is what
/// the UI uses.
pub async fn install_loader(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
    progress: &LoaderProgress,
) -> Result<()> {
    install_loader_async(loader, loader_version, mc_version, progress).await
}

/// Blocking form — the UI calls this through the background executor with
/// a [`LoaderProgress`] handle it polls.
pub fn install_loader_blocking(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
    progress: &LoaderProgress,
) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| anyhow!(e.to_string()))?;
    rt.block_on(install_loader_async(
        loader,
        loader_version,
        mc_version,
        progress,
    ))
}

async fn install_loader_async(
    loader: LoaderKind,
    loader_version: &str,
    mc_version: &str,
    progress: &LoaderProgress,
) -> Result<()> {
    if loader == LoaderKind::Vanilla {
        bail!("Vanilla has no loader jar — use assets::ensure_vanilla_parts");
    }
    // The installer jar is a multi-MB download — the download client,
    // so a slow link cannot trip the 22 s whole-request cap.
    let client = catalog::http_download_client().map_err(|e| anyhow!(e))?;

    let mut total: u64 = 1;
    let libs = loader_libraries(loader, loader_version, mc_version).await?;
    total += libs.len() as u64;
    if installer_jar_url(loader, loader_version, mc_version).is_some() {
        total += 1;
    }
    let mut done: u64 = 0;
    progress.set(done, total);

    // 1. Primary loader jar.
    let jar_dest = loader_jar_dest(loader, loader_version, mc_version)?;
    if !jar_dest.is_file() {
        let url = loader_jar_url(loader, loader_version, mc_version);
        let bytes = fetch_verified(&client, &url, "").await?;
        write_bytes(&jar_dest, &bytes)?;
    }
    done += 1;
    progress.set(done, total);

    // 2. Companion libraries (skip-if-present, sha1-verified).
    for lib in &libs {
        let dest = maven_lib_path(&lib.name)?;
        if !dest.is_file() {
            let url = library_jar_url(lib)?;
            let bytes = fetch_verified(&client, &url, &lib.sha1).await?;
            write_bytes(&dest, &bytes)?;
        }
        done += 1;
        progress.set(done, total);
    }

    // 3. Installer jar for the deferred Forge/NeoForge processors.
    if let Some(url) = installer_jar_url(loader, loader_version, mc_version) {
        let dest = installer_jar_dest(loader, loader_version, mc_version)?;
        if !dest.is_file() {
            let bytes = fetch_verified(&client, &url, "").await?;
            write_bytes(&dest, &bytes)?;
        }
        done += 1;
        progress.set(done, total);
    }
    progress.set(total, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_paths_match_the_mapping_table() {
        let fabric = maven_lib_path("net.fabricmc:fabric-loader:0.20.1").expect("fabric");
        assert!(fabric
            .to_string_lossy()
            .ends_with("net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar"));

        let forge =
            maven_lib_path("net.minecraftforge:forge:1.20.1-47.2.0:universal").expect("forge");
        assert!(forge
            .to_string_lossy()
            .ends_with("net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-universal.jar"));

        let neoforge =
            maven_lib_path("net.neoforged:neoforge:20.4.237:universal").expect("neoforge");
        assert!(neoforge
            .to_string_lossy()
            .ends_with("net/neoforged/neoforge/20.4.237/neoforge-20.4.237-universal.jar"));

        let quilt = maven_lib_path("org.quiltmc:quilt-loader:0.26.0").expect("quilt");
        assert!(quilt
            .to_string_lossy()
            .ends_with("org/quiltmc/quilt-loader/0.26.0/quilt-loader-0.26.0.jar"));
    }

    #[test]
    fn loader_jar_dest_paths() {
        let fabric = loader_jar_dest(LoaderKind::Fabric, "0.20.1", "26.4.1").expect("fabric");
        assert!(fabric
            .to_string_lossy()
            .ends_with("net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar"));
        let forge = loader_jar_dest(LoaderKind::Forge, "47.2.0", "1.20.1").expect("forge");
        assert!(forge
            .to_string_lossy()
            .ends_with("net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-universal.jar"));
    }

    #[test]
    fn from_label_round_trips() {
        for label in ["Vanilla", "Fabric", "NeoForge", "Forge", "Quilt"] {
            assert_eq!(LoaderKind::from_label(label).label(), label);
        }
        assert_eq!(LoaderKind::from_label("anything"), LoaderKind::Vanilla);
    }

    #[test]
    fn processors_defer_only_for_forge_family() {
        assert!(LoaderKind::Forge.defers_processors());
        assert!(LoaderKind::NeoForge.defers_processors());
        assert!(!LoaderKind::Fabric.defers_processors());
        assert!(!LoaderKind::Quilt.defers_processors());
        assert!(!LoaderKind::Vanilla.defers_processors());
    }
}
