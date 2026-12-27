//! Instance metadata + creation/import helpers for the Java and Rust engines.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::config;

/// Persisted `instance.json` stored inside every instance folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstanceConfig {
    #[serde(default = "default_format")]
    pub format_version: u32,
    pub name: String,
    pub engine: String,
    pub loader: String,
    pub game_version: String,
    pub loader_version: String,
    #[serde(default)]
    pub icon_seed: u32,
    #[serde(default)]
    pub icon_bg: Option<String>,
    #[serde(default)]
    pub icon_symbol: Option<String>,
    #[serde(default)]
    pub icon_image: Option<String>,
    #[serde(default)]
    pub modpack_file: Option<String>,
    #[serde(default)]
    pub imported_from: Option<String>,
    #[serde(default)]
    pub created_at: String,
    /// True once the "Preparing …" flow (jar / index / loader parts)
    /// finished for this instance. Old instances and imports default to
    /// true — they were created before the flow existed.
    #[serde(default = "default_true")]
    pub prepared: bool,
    /// Forge / NeoForge: the installer processors are deferred to the
    /// engine's first launch (they need a running JVM).
    #[serde(default)]
    pub processors_pending: bool,
    /// The managed Java this instance runs on (a `java` executable path
    /// inside JavaManager); None = use the launcher's detected runtime.
    #[serde(default)]
    pub java_path: Option<String>,
}

fn default_format() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

impl InstanceConfig {
    pub fn new_java(
        name: impl Into<String>,
        loader: impl Into<String>,
        game_version: impl Into<String>,
        loader_version: impl Into<String>,
        icon_seed: u32,
    ) -> Self {
        Self {
            format_version: 1,
            name: name.into(),
            engine: "java".into(),
            loader: loader.into(),
            game_version: game_version.into(),
            loader_version: loader_version.into(),
            icon_seed,
            icon_bg: None,
            icon_symbol: None,
            icon_image: None,
            modpack_file: None,
            imported_from: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            prepared: false,
            processors_pending: false,
            java_path: None,
        }
    }
}

pub(crate) fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "instance".to_string()
    } else if crate::rust::index::names::is_device_name(&trimmed) {
        // Windows can't use a folder called "con" or "aux".
        format!("{trimmed}-instance")
    } else {
        trimmed
    }
}

pub(crate) fn unique_instance_dir(base: &Path, slug: &str) -> PathBuf {
    let mut candidate = base.join(slug);
    let mut n = 2u32;
    while candidate.exists() {
        candidate = base.join(format!("{slug}-{n}"));
        n += 1;
    }
    candidate
}

fn write_instance(dir: &Path, cfg: &InstanceConfig) -> Result<()> {
    std::fs::create_dir_all(dir.join("minecraft"))?;
    let json = serde_json::to_string_pretty(cfg)?;
    std::fs::write(dir.join("instance.json"), format!("{json}\n"))?;
    Ok(())
}

/// Create a Java instance under `launcher/java/instances/<slug>/`.
pub fn create_java_instance(cfg: &InstanceConfig) -> Result<PathBuf> {
    let base = config::java_instances_dir()?;
    std::fs::create_dir_all(&base)?;
    let dir = unique_instance_dir(&base, &slugify(&cfg.name));
    write_instance(&dir, cfg)?;
    tracing::info!("Created Java instance '{}' at {}", cfg.name, dir.display());
    Ok(dir)
}

/// Load every Java instance under `launcher/java/instances/`, newest first.
/// Missing folders or unreadable `instance.json` files are skipped silently —
/// the Home list is informational, not an integrity check.
pub fn load_java_instances() -> Vec<InstanceConfig> {
    load_java_instance_entries()
        .into_iter()
        .map(|e| e.cfg)
        .collect()
}

/// One instance with its folder slug (the name the Instances tab's layout
/// file keys tiles by).
pub struct InstanceEntry {
    pub slug: String,
    pub cfg: InstanceConfig,
}

/// Load every Java instance as [`InstanceEntry`]s, newest first.
pub fn load_java_instance_entries() -> Vec<InstanceEntry> {
    let Ok(base) = config::java_instances_dir() else {
        return Vec::new();
    };
    let mut out = entries_in(&base);
    out.sort_by(|a, b| b.cfg.created_at.cmp(&a.cfg.created_at));
    out
}

/// The instances directly in `dir`, unsorted.
pub(crate) fn entries_in(dir: &Path) -> Vec<InstanceEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| {
            let slug = entry.file_name().to_string_lossy().to_string();
            (slug, entry.path().join("instance.json"))
        })
        .filter(|(_, path)| path.is_file())
        .filter_map(|(slug, path)| {
            let raw = std::fs::read_to_string(&path).ok()?;
            serde_json::from_str::<InstanceConfig>(&raw)
                .map_err(|e| {
                    tracing::warn!("Skipping malformed instance {}: {e}", path.display());
                    e
                })
                .ok()
                .map(|cfg| InstanceEntry { slug, cfg })
        })
        .collect()
}

/// Update one instance's `instance.json` in place, addressed by its folder
/// slug. The closure edits the parsed config; the file is rewritten
/// pretty-printed (the same format `write_instance` produces).
pub fn update_instance(slug: &str, edit: impl FnOnce(&mut InstanceConfig)) -> Result<()> {
    let path = config::java_instances_dir()?
        .join(slug)
        .join("instance.json");
    anyhow::ensure!(path.is_file(), "instance {slug} has no instance.json");
    let raw = std::fs::read_to_string(&path)?;
    let mut cfg: InstanceConfig = serde_json::from_str(&raw)?;
    edit(&mut cfg);
    let json = serde_json::to_string_pretty(&cfg)?;
    std::fs::write(&path, format!("{json}\n"))?;
    Ok(())
}

/// Collect candidate instance folders from an external launcher path.
fn discover_external_instances(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let instances_dir = path.join("instances");
    let has_instances_dir = instances_dir.is_dir();
    let scan_root = if has_instances_dir {
        instances_dir
    } else {
        path.to_path_buf()
    };
    if let Ok(entries) = std::fs::read_dir(&scan_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let looks_like_instance = p.join("minecraft").is_dir()
                || p.join("mmc-pack.json").is_file()
                || p.join("instance.cfg").is_file()
                || p.join("instance.json").is_file()
                || has_instances_dir;
            if looks_like_instance {
                found.push(p);
            }
        }
    }
    if found.is_empty() {
        found.push(path.to_path_buf());
    }
    found
}

/// Import (register) instances found under the given external launcher paths.
/// Existing launcher data is left untouched; only metadata is written into our
/// `launcher/java/instances/` tree.
pub fn import_launcher_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut imported = Vec::new();
    for root in paths {
        if !root.exists() {
            tracing::warn!("Skipping missing launcher path {}", root.display());
            continue;
        }
        for candidate in discover_external_instances(root) {
            let name = candidate
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Imported instance")
                .to_string();
            let mut cfg = InstanceConfig::new_java(&name, "Vanilla", "Unknown", "Stable", 0);
            cfg.imported_from = Some(candidate.to_string_lossy().to_string());
            let dir = create_java_instance(&cfg)
                .with_context(|| format!("Failed to import {}", candidate.display()))?;
            imported.push(dir);
        }
    }
    Ok(imported)
}

/// The folder of one instance, addressed by its slug.
pub fn instance_dir_of(slug: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        !slug.is_empty() && !slug.contains("..") && !slug.contains('/') && !slug.contains('\\'),
        "invalid instance slug"
    );
    Ok(config::java_instances_dir()?.join(slug))
}

/// Update one instance's `instance.json`, addressed by its folder
/// **relative to `java/instances/`** (`"<group>/<name>"` or `"<name>"`).
pub fn update_instance_by_rel(rel: &str, edit: impl FnOnce(&mut InstanceConfig)) -> Result<()> {
    let rel_path = Path::new(rel);
    anyhow::ensure!(
        !rel_path
            .components()
            .any(|c| c == std::path::Component::ParentDir),
        "invalid instance path {rel:?}"
    );
    update_config(&config::java_instances_dir()?.join(rel_path), edit)
        .with_context(|| format!("updating instance {rel}"))
}

/// Edit the `instance.json` in the instance folder `dir`.
pub(crate) fn update_config(dir: &Path, edit: impl FnOnce(&mut InstanceConfig)) -> Result<()> {
    let path = dir.join("instance.json");
    anyhow::ensure!(path.is_file(), "{} does not exist", path.display());
    let raw = std::fs::read_to_string(&path)?;
    let mut cfg: InstanceConfig = serde_json::from_str(&raw)?;
    edit(&mut cfg);
    let json = serde_json::to_string_pretty(&cfg)?;
    std::fs::write(&path, format!("{json}\n"))?;
    Ok(())
}

/// Create a Java instance inside an optional **group folder**:
/// `launcher/java/instances/[<group>/]<slug>/`. Returns the instance
/// folder's path relative to `java/instances/` (so callers can address it
/// with [`update_instance_by_rel`]) — `"<group>/<slug>"` or `"<slug>"`.
pub fn create_java_instance_in_group(cfg: &InstanceConfig, group: Option<&str>) -> Result<String> {
    create_in_group(&config::java_instances_dir()?, cfg, group)
}

/// [`create_java_instance_in_group`] under another instances folder.
pub(crate) fn create_in_group(
    base: &Path,
    cfg: &InstanceConfig,
    group: Option<&str>,
) -> Result<String> {
    let root = match group.map(str::trim).filter(|g| !g.is_empty()) {
        Some(group) => {
            // A group folder must never collide with an instance folder.
            anyhow::ensure!(
                !group.contains("..") && !group.contains('/') && !group.contains('\\'),
                "invalid group name"
            );
            let dir = base.join(group);
            anyhow::ensure!(
                !dir.join("instance.json").is_file(),
                "{group} is an instance, not a group"
            );
            std::fs::create_dir_all(&dir)?;
            dir
        }
        None => {
            std::fs::create_dir_all(base)?;
            base.to_path_buf()
        }
    };
    let dir = unique_instance_dir(&root, &slugify(&cfg.name));
    write_instance(&dir, cfg)?;
    let rel = dir
        .strip_prefix(base)
        .unwrap_or(&dir)
        .to_string_lossy()
        .replace('\\', "/");
    tracing::info!(
        "Created {} instance '{}' at {} (relative: {rel})",
        cfg.engine,
        cfg.name,
        dir.display()
    );
    Ok(rel)
}
