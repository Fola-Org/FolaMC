//! Launcher filesystem layout.
//!
//! Data root: `~/.local/share/folamc/` (resolved via `data::data_dir()`).
//!
//! ```text
//! folamc/
//! └── launcher/
//!     ├── java/
//!     │   └── instances/          Java instances (one folder per instance)
//!     ├── rust/
//!     │   ├── instances/          Rust instances
//!     │   ├── html/horizon/       Horizon's mod index
//!     │   │   └── download/<engine version>/
//!     │   └── prepared/
//!     │       ├── engine/<version>/   Game files prepared for the engine
//!     │       └── native/<version name>/  Built native mods
//!     └── assets/
//!         ├── indexes/            Shared Minecraft asset indexes (reused)
//!         ├── objects/            Shared Minecraft asset objects (reused)
//!         ├── versions/           Cached Mojang version package JSONs
//!         ├── natives/            Cached per-OS natives jars (LWJGL, JInput)
//!         │   └── LWJGL/<version>/
//!         └── download/           MultiMC-style Maven jars
//!             ├── LWJGL/<version>/  e.g. LWJGL/3.3.3/lwjgl-3.3.3.jar
//!             └── com/mojang/...  e.g. com/mojang/minecraft/1.21.4/minecraft-1.21.4.jar
//! ```
//!
//! Android keeps the Horizon engine outside this tree, in the launcher's
//! own storage ([`android_engine_dir`]): an app is installed only from there.

use anyhow::Result;
use std::path::PathBuf;

use crate::data;

/// `.../folamc/launcher`
pub fn launcher_root() -> Result<PathBuf> {
    Ok(data::data_dir()?.join("launcher"))
}

/// `.../folamc/launcher/java/instances`
pub fn java_instances_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("java").join("instances"))
}

/// `.../folamc/launcher/rust/instances`
pub fn rust_instances_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("rust").join("instances"))
}

/// `.../folamc/launcher/rust/html/horizon` — Horizon's mod index.
pub fn horizon_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("rust").join("html").join("horizon"))
}

/// `.../folamc/launcher/rust/html/horizon/download` — one folder per
/// downloaded engine version.
pub fn horizon_download_dir() -> Result<PathBuf> {
    Ok(horizon_dir()?.join("download"))
}

/// The launcher's own storage, which no other app can write:
/// `FOLAMC_PRIVATE_HOME` when the host names it (the Android app sets it
/// to its `getFilesDir()`), else the data folder.
fn private_home() -> Result<PathBuf> {
    match std::env::var("FOLAMC_PRIVATE_HOME") {
        Ok(dir) if !dir.is_empty() => Ok(PathBuf::from(dir)),
        _ => data::data_dir(),
    }
}

/// `<private home>/engine/horizon` — the installed Horizon engines on
/// Android, one folder per version. Android installs an app only from the
/// app's own storage, never from the public data folder, so the engine is
/// kept here and not in [`horizon_download_dir`].
pub fn android_engine_root() -> Result<PathBuf> {
    Ok(private_home()?.join("engine").join("horizon"))
}

/// `<private home>/engine/horizon/<version>` — an installed Horizon engine
/// on Android: `horizon-android-arm64.apk` (the engine app, which the
/// launcher installs) and `research-lock.json`. The folder is only named
/// here, never made.
pub fn android_engine_dir(version: &str) -> Result<PathBuf> {
    Ok(android_engine_root()?.join(version))
}

/// `.../folamc/launcher/rust/prepared/engine` — one folder per version,
/// shared by every instance that plays it.
pub fn rust_prepared_engine_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("rust").join("prepared").join("engine"))
}

/// `.../folamc/launcher/rust/prepared/native` — one folder per native mod
/// build.
pub fn rust_prepared_native_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("rust").join("prepared").join("native"))
}

/// `.../folamc/launcher/assets`
pub fn assets_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("assets"))
}

/// `.../folamc/launcher/assets/indexes`
pub fn assets_indexes_dir() -> Result<PathBuf> {
    Ok(assets_dir()?.join("indexes"))
}

/// `.../folamc/launcher/assets/objects`
pub fn assets_objects_dir() -> Result<PathBuf> {
    Ok(assets_dir()?.join("objects"))
}

/// `.../folamc/launcher/assets/download`
pub fn assets_download_dir() -> Result<PathBuf> {
    Ok(assets_dir()?.join("download"))
}

/// `.../folamc/launcher/assets/versions` — one cached Mojang version
/// package JSON per game version (`<version>.json`). Written the first
/// time a version is prepared (or launched by an instance prepared
/// before this cache existed); read at launch time to resolve the real
/// `mainClass`, the `assetIndex` id and the library list — no network
/// on the launch path.
pub fn assets_versions_dir() -> Result<PathBuf> {
    Ok(assets_dir()?.join("versions"))
}

/// `.../folamc/launcher/assets/versions/<version>.json`
pub fn version_json_path(version: &str) -> Result<PathBuf> {
    // Only file names are accepted; `..` can never be influenced here.
    let version = version.replace(['/', '\\'], "_");
    Ok(assets_versions_dir()?.join(format!("{version}.json")))
}

/// `.../folamc/launcher/assets/natives` — the cached natives jars
/// (LWJGL / JInput per-OS classifier jars), kept out of `assets/download`
/// so the classpath scan (which walks the download tree) never picks
/// them up. They are extracted into each instance's own natives folder.
pub fn natives_cache_dir() -> Result<PathBuf> {
    Ok(assets_dir()?.join("natives"))
}

/// `.../folamc/launcher/html` — fetched catalog/version JSON caches.
pub fn html_dir() -> Result<PathBuf> {
    Ok(launcher_root()?.join("html"))
}

/// `.../folamc/launcher/html/icons` — cached remote project icons.
pub fn icons_cache_dir() -> Result<PathBuf> {
    Ok(html_dir()?.join("icons"))
}

/// `.../folamc/JavaManager` — managed Java installations (javamanager.rs).
pub fn java_manager_dir() -> Result<PathBuf> {
    Ok(data::data_dir()?.join("JavaManager"))
}

/// `.../folamc/JavaManager/java` — one extracted JDK/JRE folder per install.
pub fn java_manager_java_dir() -> Result<PathBuf> {
    Ok(java_manager_dir()?.join("java"))
}

/// `.../folamc/JavaManager/downloaded.json` — what is installed.
pub fn java_downloaded_json() -> Result<PathBuf> {
    Ok(java_manager_dir()?.join("downloaded.json"))
}

/// `.../folamc/JavaManager/javasource.json` — what the providers offer.
pub fn java_source_json() -> Result<PathBuf> {
    Ok(java_manager_dir()?.join("javasource.json"))
}

/// `.../folamc/launcher/instances-layout.json` — Instances-tab groups & order.
pub fn instances_layout_path() -> Result<PathBuf> {
    Ok(launcher_root()?.join("instances-layout.json"))
}

/// `.../folamc/launcher/rust/instances-layout.json` — the same for the Rust
/// instances.
pub fn rust_instances_layout_path() -> Result<PathBuf> {
    Ok(launcher_root()?.join("rust").join("instances-layout.json"))
}

/// Create every launcher directory (instances, shared assets, jar download root).
pub fn ensure_layout() -> Result<()> {
    for dir in [
        java_instances_dir()?,
        rust_instances_dir()?,
        horizon_download_dir()?,
        rust_prepared_engine_dir()?,
        rust_prepared_native_dir()?,
        assets_indexes_dir()?,
        assets_objects_dir()?,
        assets_download_dir()?,
        assets_versions_dir()?,
        natives_cache_dir()?,
        html_dir()?,
        java_manager_dir()?,
        java_manager_java_dir()?,
    ] {
        std::fs::create_dir_all(&dir)?;
    }
    Ok(())
}

/// MultiMC/Maven-style jar path under `launcher/assets/download`:
/// `<group path>/<artifact>/<version>/<artifact>-<version>[-classifier].jar`.
///
/// Example: `("com.mojang", "minecraft", "1.21.4", None)` →
/// `.../launcher/assets/download/com/mojang/minecraft/1.21.4/minecraft-1.21.4.jar`.
#[allow(dead_code)]
pub fn maven_jar_path(
    group: &str,
    artifact: &str,
    version: &str,
    classifier: Option<&str>,
) -> Result<PathBuf> {
    let mut path = assets_download_dir()?;
    for part in group.split('.') {
        if !part.is_empty() {
            path.push(part);
        }
    }
    path.push(artifact);
    path.push(version);
    let file = match classifier {
        Some(c) if !c.is_empty() => format!("{artifact}-{version}-{c}.jar"),
        _ => format!("{artifact}-{version}.jar"),
    };
    path.push(file);
    Ok(path)
}

/// Shared asset object path under `launcher/assets/objects/<2-char prefix>/<hash>`.
#[allow(dead_code)]
pub fn asset_object_path(hash: &str) -> Result<PathBuf> {
    let prefix = hash.get(..2).unwrap_or("00");
    Ok(assets_objects_dir()?.join(prefix).join(hash))
}

/// Shared asset index path under `launcher/assets/indexes/<id>.json`.
#[allow(dead_code)]
pub fn asset_index_path(id: &str) -> Result<PathBuf> {
    Ok(assets_indexes_dir()?.join(format!("{id}.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "nightly-2026-12-25-0342a42";

    /// Set `name` back to what it was before the test.
    fn restore(name: &str, before: Option<std::ffi::OsString>) {
        match before {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }

    /// The engine's folder is in the private home the host names, and in
    /// the data folder when it names none; either way it is only named.
    #[test]
    fn the_android_engine_lives_in_the_private_home() {
        let (private_before, data_before) = (
            std::env::var_os("FOLAMC_PRIVATE_HOME"),
            std::env::var_os("FOLAMC_HOME"),
        );
        let scratch = std::env::temp_dir().join(format!("folamc-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        std::env::set_var("FOLAMC_HOME", &scratch);

        std::env::remove_var("FOLAMC_PRIVATE_HOME");
        let in_data = || data::data_dir().unwrap().join("engine").join("horizon").join(VERSION);
        assert_eq!(android_engine_dir(VERSION).unwrap(), in_data());
        assert_eq!(android_engine_root().unwrap(), in_data().parent().unwrap());

        let private = scratch.join("private");
        std::env::set_var("FOLAMC_PRIVATE_HOME", &private);
        let in_private = private.join("engine").join("horizon").join(VERSION);
        assert_eq!(android_engine_dir(VERSION).unwrap(), in_private);
        assert_eq!(android_engine_root().unwrap(), in_private.parent().unwrap());
        assert!(!private.exists(), "the folder is not made here");

        // An empty value names nothing, so the data folder is used again.
        std::env::set_var("FOLAMC_PRIVATE_HOME", "");
        assert_eq!(android_engine_dir(VERSION).unwrap(), in_data());

        restore("FOLAMC_PRIVATE_HOME", private_before);
        restore("FOLAMC_HOME", data_before);
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
