//! The per-software version index — `html/<software>/index.json`.
//!
//! Every server software has one index file on the running channel's asset
//! repo (`Fola-Org/FolaAssets` on Release, `Fola-Org/FolaAssets-BETA` on
//! Beta), at `server/<software>/index.json`. The launcher caches it under
//! `folamc/launcher/server/html/<software>/index.json` for a day; a stale
//! cache still lists versions (the wizard never goes blank just because
//! the network hiccuped), and a refresh pulls the fresh file.
//!
//! The file is plain JSON:
//!
//! ```json
//! {
//!   "software": "paper",
//!   "updated_unix": 1790000000,
//!   "builds": [
//!     {
//!       "version": "1.21.4-121",
//!       "mc_version": "1.21.4",
//!       "url": "https://…/paper-1.21.4-121.jar",
//!       "sha256": "…",
//!       "size": 61234567,
//!       "filename": "paper-1.21.4-121.jar"
//!     }
//!   ]
//! }
//! ```
//!
//! Modded and Hybrid indexes carry `loader_version` on each build — the
//! wizard pairs it with the Minecraft version to pin one exact artifact.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{software_index_path, ServerSoftware};
use crate::update::UpdateChannel;

/// How long a cached index stays fresh before a refresh is attempted.
pub const INDEX_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// One downloadable engine build.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SoftwareBuild {
    /// The software's own build version (Paper's `1.21.4-121`).
    pub version: String,
    /// The Minecraft version this build serves.
    pub mc_version: String,
    /// The modloader build version — Modded/Hybrid indexes only.
    #[serde(default)]
    pub loader_version: Option<String>,
    /// The download URL of the engine jar / binary.
    pub url: String,
    /// The artifact's sha256 (hex); empty when the index omits it.
    #[serde(default)]
    pub sha256: String,
    /// The artifact's size in bytes; 0 when the index omits it.
    #[serde(default)]
    pub size: u64,
    /// The file name the shared store saves (`paper-1.21.4-121.jar`).
    #[serde(default)]
    pub filename: String,
}

/// The parsed `index.json` of one software.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SoftwareIndex {
    /// The software slug this index belongs to — cross-checked against
    /// the requested software so a Paper index can never be cached as
    /// Purpur's.
    pub software: String,
    /// Unix seconds the index was published.
    #[serde(default)]
    pub updated_unix: u64,
    /// Every build the index serves.
    #[serde(default)]
    pub builds: Vec<SoftwareBuild>,
    /// Loader versions that pair with ANY game version (Fabric's loaders
    /// are software-wide). Empty for software whose loaders are per-build.
    #[serde(default)]
    pub loader_versions: Vec<String>,
}

impl SoftwareIndex {
    /// The unique Minecraft versions the index serves, newest first
    /// (by the [`version_desc`] ordering).
    pub fn mc_versions(&self) -> Vec<String> {
        let mut versions: Vec<String> = self.builds.iter().map(|b| b.mc_version.clone()).collect();
        versions.sort_by(|a, b| version_desc(a, b));
        versions.dedup();
        versions
    }

    /// The loader build versions for one Minecraft version, newest first
    /// (Modded/Hybrid indexes). Empty for loader-less software.
    pub fn loader_versions(&self, mc_version: &str) -> Vec<String> {
        let mut versions: Vec<String> = self
            .builds
            .iter()
            .filter(|b| b.mc_version == mc_version)
            .filter_map(|b| b.loader_version.clone())
            .collect();
        versions.sort_by(|a, b| version_desc(a, b));
        versions.dedup();
        versions
    }

    /// The wizard's loader picker list: the software-wide loaders when the
    /// index carries them (Fabric), else the per-build ones.
    pub fn loader_versions_for_picker(&self, _mc_version: &str) -> Vec<String> {
        if !self.loader_versions.is_empty() {
            return self.loader_versions.clone();
        }
        self.loader_versions(_mc_version)
    }

    /// The exact build for a Minecraft version (+ loader version for
    /// Modded/Hybrid software). A build with no loader of its own matches
    /// any loader the index carries software-wide (Fabric).
    pub fn find(&self, mc_version: &str, loader_version: Option<&str>) -> Option<&SoftwareBuild> {
        let software_wide = !self.loader_versions.is_empty();
        self.builds.iter().find(|b| {
            b.mc_version == mc_version
                && match loader_version {
                    Some(loader) => {
                        b.loader_version.as_deref() == Some(loader)
                            || (software_wide
                                && b.loader_version.is_none()
                                && self.loader_versions.iter().any(|l| l == loader))
                    }
                    None => b.loader_version.is_none(),
                }
        })
    }
}

/// Order two version strings newest-first, number by number; a release
/// comes before its own betas.
fn version_desc(a: &str, b: &str) -> std::cmp::Ordering {
    version_numbers(b)
        .cmp(&version_numbers(a))
        .then_with(|| a.contains('-').cmp(&b.contains('-')))
        .then_with(|| b.cmp(a))
}

/// The numbers before the first `-` suffix: `21.4.156-beta` → 21, 4, 156.
/// A prefix like Arclight's `neoforge-1.0.1` is skipped.
fn version_numbers(version: &str) -> Vec<u64> {
    version
        .split('-')
        .find(|part| part.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_default()
        .split('.')
        .filter_map(|number| number.parse().ok())
        .collect()
}

/// The remote index URL on the channel's asset repo.
pub fn index_url(software: ServerSoftware, channel: UpdateChannel) -> String {
    format!(
        "{}server/{}/index.json",
        channel.assets_base_url(),
        software.slug()
    )
}

/// Read the cached index without touching the network.
pub fn cached_index(software: ServerSoftware) -> Option<SoftwareIndex> {
    let path = software_index_path(software).ok()?;
    read_index_at(&path).ok()
}

/// Whether the cached index is missing or older than [`INDEX_TTL`].
pub fn index_stale(software: ServerSoftware) -> bool {
    let Ok(path) = software_index_path(software) else {
        return true;
    };
    let Ok(meta) = fs::metadata(&path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age > INDEX_TTL)
        .unwrap_or(true)
}

/// Fetch the fresh index from the channel's asset repo and cache it.
/// Blocking — call it off the UI thread.
pub fn fetch_index(software: ServerSoftware, channel: UpdateChannel) -> Result<SoftwareIndex> {
    let url = index_url(software, channel);
    let body = super::sources::http_get_text(&url)
        .with_context(|| format!("downloading the {} index from {url}", software.label()))?;
    let index: SoftwareIndex = serde_json::from_str(&body)
        .with_context(|| format!("parsing the {} index", software.label()))?;
    if index.software != software.slug() {
        bail!(
            "the {} index names itself '{}'",
            software.label(),
            index.software
        );
    }
    let path = software_index_path(software)?;
    save_index_at(&path, &index)?;
    Ok(index)
}

/// The index a wizard should show: a fresh cache, then the software's OWN
/// live API, then the channel's asset repo, then the stale cache — a
/// network failure with a usable cache still returns the cache.
pub fn load_index(software: ServerSoftware, channel: UpdateChannel) -> Result<SoftwareIndex> {
    if let Some(reason) = software.unavailable_reason() {
        bail!("{} is not available yet: {reason}", software.label());
    }
    if !index_stale(software) {
        if let Some(cached) = cached_index(software) {
            return Ok(cached);
        }
    }
    if super::sources::has_live(software) {
        match super::sources::live_index(software) {
            Ok(index) => {
                let _ = software_index_path(software)
                    .ok()
                    .and_then(|path| save_index_at(&path, &index).ok());
                return Ok(index);
            }
            Err(err) => tracing::warn!("the live {} index failed: {err}", software.label()),
        }
    }
    match fetch_index(software, channel) {
        Ok(fresh) => Ok(fresh),
        Err(err) => match cached_index(software) {
            Some(cached) => Ok(cached),
            None => Err(err),
        },
    }
}

/// Parse an index file.
fn read_index_at(path: &Path) -> Result<SoftwareIndex> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(serde_json::from_str(&text)?)
}

/// Write an index file atomically (temp file + rename), creating the
/// parent folders.
fn save_index_at(path: &Path, index: &SoftwareIndex) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(index)?;
    let tmp: PathBuf = path.with_extension("json.tmp");
    fs::write(&tmp, text.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper_index() -> SoftwareIndex {
        serde_json::from_str(
            r#"{
              "software": "paper",
              "updated_unix": 1790000000,
              "builds": [
                {"version": "1.21.4-121", "mc_version": "1.21.4", "url": "https://x/p1.jar", "sha256": "aa", "size": 10, "filename": "paper-1.21.4-121.jar"},
                {"version": "1.21.1-130", "mc_version": "1.21.1", "url": "https://x/p2.jar", "sha256": "bb", "size": 20, "filename": "paper-1.21.1-130.jar"},
                {"version": "1.21.4-118", "mc_version": "1.21.4", "url": "https://x/p3.jar", "sha256": "cc", "size": 30, "filename": "paper-1.21.4-118.jar"}
              ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn the_index_parses_and_lists_versions_newest_first() {
        let index = paper_index();
        assert_eq!(index.software, "paper");
        assert_eq!(index.builds.len(), 3);
        assert_eq!(index.mc_versions(), vec!["1.21.4".to_string(), "1.21.1".to_string()]);
        // The newest build of a version wins the lookup.
        let build = index.find("1.21.4", None).unwrap();
        assert_eq!(build.version, "1.21.4-121");
        assert!(index.find("1.20.4", None).is_none());
    }

    #[test]
    fn modded_indexes_pair_loader_versions() {
        let index: SoftwareIndex = serde_json::from_str(
            r#"{
              "software": "fabric",
              "builds": [
                {"version": "0.16.9", "mc_version": "1.21.4", "loader_version": "0.16.9", "url": "https://x/f1.jar", "filename": "fabric.jar"},
                {"version": "0.16.10", "mc_version": "1.21.4", "loader_version": "0.16.10", "url": "https://x/f2.jar", "filename": "fabric.jar"}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            index.loader_versions("1.21.4"),
            vec!["0.16.10".to_string(), "0.16.9".to_string()]
        );
        assert_eq!(
            index.find("1.21.4", Some("0.16.9")).unwrap().url,
            "https://x/f1.jar"
        );
        // A loader-less lookup never matches a loader build.
        assert!(index.find("1.21.4", None).is_none());
    }

    /// Bedrock numbers its versions like `1.21.80`: two digits after the
    /// second dot, where Java has one. They sort by their numbers, so the
    /// newer `1.21.80` comes after `1.21.7`, and a preview (its own
    /// suffix) stays under the release with its numbers.
    #[test]
    fn bedrock_versions_sort_by_their_numbers() {
        let mut versions = vec!["1.21.7", "1.21.80", "1.21.0", "1.21.80-preview", "1.22.0.2"];
        versions.sort_by(|a, b| version_desc(a, b));
        assert_eq!(versions, ["1.22.0.2", "1.21.80", "1.21.80-preview", "1.21.7", "1.21.0"]);
    }

    #[test]
    fn versions_sort_by_number_and_put_releases_before_betas() {
        let mut versions = vec![
            "21.4.99-beta",
            "21.4.156",
            "21.4.156-beta",
            "neoforge-1.0.1-8ec9529",
            "forge-1.0.10",
            "1060",
        ];
        versions.sort_by(|a, b| version_desc(a, b));
        assert_eq!(
            versions,
            [
                "1060",
                "21.4.156",
                "21.4.156-beta",
                "21.4.99-beta",
                "forge-1.0.10",
                "neoforge-1.0.1-8ec9529",
            ]
        );
    }

    #[test]
    fn optional_fields_default() {
        let index: SoftwareIndex = serde_json::from_str(
            r#"{"software": "leaf", "builds": [{"version": "1.21.4", "mc_version": "1.21.4", "url": "https://x/l.jar"}]}"#,
        )
        .unwrap();
        let build = &index.builds[0];
        assert_eq!(build.sha256, "");
        assert_eq!(build.size, 0);
        assert_eq!(build.filename, "");
        assert!(build.loader_version.is_none());
        assert_eq!(index.updated_unix, 0);
    }

    #[test]
    fn the_cache_round_trips_through_a_file() {
        let dir = std::env::temp_dir().join(format!("folamc-index-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("html").join("paper").join("index.json");
        let index = paper_index();
        save_index_at(&path, &index).unwrap();
        let back = read_index_at(&path).unwrap();
        assert_eq!(back, index);
        // The temp file is gone — only the index remains.
        assert!(!path.with_extension("json.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_index_url_follows_the_channel() {
        assert_eq!(
            index_url(ServerSoftware::Paper, UpdateChannel::Release),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/server/paper/index.json"
        );
        assert_eq!(
            index_url(ServerSoftware::Steel, UpdateChannel::Beta),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets-BETA/main/server/steelmc/index.json"
        );
    }
}
