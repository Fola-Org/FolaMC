//! Minecraft version + Modrinth/CurseForge catalog fetching.
//!
//! Raw API responses are cached under `~/.local/share/folamc/launcher/html/`:
//! - `minecraft_versions.json`  (Mojang version manifest v2)
//! - `modrinth_mod.json`        (Modrinth mod search)
//! - `modrinth_modpacks.json`   (Modrinth modpack search)
//! - `curseforge_mod.json`      (CurseForge mod search via curse.tools mirror)
//! - `curseforge_modpack.json`  (CurseForge modpack search via curse.tools mirror)
//! - `ftb_modpacks.json`        (every FTB pack page — the index the local search reads)

use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Once;
use std::time::Duration;

use crate::config;

pub const MINECRAFT_FILE: &str = "minecraft_versions.json";
pub const MODRINTH_MOD_FILE: &str = "modrinth_mod.json";
pub const MODRINTH_MODPACKS_FILE: &str = "modrinth_modpacks.json";
pub const CURSEFORGE_MOD_FILE: &str = "curseforge_mod.json";
pub const CURSEFORGE_MODPACK_FILE: &str = "curseforge_modpack.json";
// Shader packs + resource packs (the same Discover system as mods).
pub const MODRINTH_SHADERS_FILE: &str = "modrinth_shaders.json";
pub const MODRINTH_RESOURCE_PACKS_FILE: &str = "modrinth_resource_packs.json";
pub const CURSEFORGE_SHADERS_FILE: &str = "curseforge_shaders.json";
pub const CURSEFORGE_RESOURCE_PACKS_FILE: &str = "curseforge_resource_packs.json";
/// Modrinth's `datapack` project type, top-100 by downloads.
pub const MODRINTH_DATA_PACKS_FILE: &str = "modrinth_data_packs.json";
/// CurseForge's Data Packs class (6945), top-50 by downloads.
pub const CURSEFORGE_DATA_PACKS_FILE: &str = "curseforge_data_packs.json";
/// FTB's index: every pack page, fetched once and searched locally (the
/// API has no search endpoint). Its shape is
/// `{"indexed_at": <epoch ms>, "packs": [<pack pages>]}` — see `java::ftb`.
pub const FTB_MODPACKS_FILE: &str = "ftb_modpacks.json";
/// ATLauncher's pack list (one request, every pack's every version).
pub const ATL_MODPACKS_FILE: &str = "atlauncher_modpacks.json";
/// Technic's featured list (the official Solder's answer).
pub const TECHNIC_MODPACKS_FILE: &str = "technic_modpacks.json";
/// How long the FTB index stays fresh; a search made after this fetches it
/// again (and keeps searching the stale copy if that fetch fails).
pub const FTB_INDEX_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// ATLauncher's and Technic's cached lists live the same day as FTB's.
pub const ATL_INDEX_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub const TECHNIC_INDEX_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub const FABRIC_LOADER_FILE: &str = "fabric_loader.json";
pub const QUILT_LOADER_FILE: &str = "quilt_loader.json";
pub const NEOFORGE_FILE: &str = "neoforge_versions.json";
pub const FORGE_METADATA_FILE: &str = "forge_metadata.json";

#[derive(Clone, Debug)]
#[allow(dead_code)] // url/release_time are part of the manifest model
pub struct MinecraftVersion {
    pub id: String,
    pub kind: String,
    pub url: String,
    pub release_time: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogSource {
    Modrinth,
    CurseForge,
    /// FTB's modpacks, through modpacks.ch's public API (`java::ftb`).
    /// FTB publishes modpacks only — `supports` says so.
    Ftb,
    /// ATLauncher's packs, through its public v1 API (`java::atlauncher`).
    /// Packs only, like FTB.
    AtLauncher,
    /// Technic Platform packs (`java::technic`): a search-driven source
    /// whose featured list comes off the official Solder.
    Technic,
}

impl CatalogSource {
    /// Every source, in the order Discover's strip shows them.
    pub const ALL: [CatalogSource; 5] = [
        CatalogSource::Modrinth,
        CatalogSource::CurseForge,
        CatalogSource::Ftb,
        CatalogSource::AtLauncher,
        CatalogSource::Technic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CatalogSource::Modrinth => "Modrinth",
            CatalogSource::CurseForge => "CurseForge",
            CatalogSource::Ftb => "FTB",
            CatalogSource::AtLauncher => "ATLauncher",
            CatalogSource::Technic => "Technic",
        }
    }

    /// Whether this source publishes projects of this kind.
    pub fn supports(self, kind: CatalogKind) -> bool {
        match self {
            CatalogSource::Modrinth | CatalogSource::CurseForge => true,
            CatalogSource::Ftb | CatalogSource::AtLauncher | CatalogSource::Technic => {
                kind == CatalogKind::Modpack
            }
        }
    }

    /// The most hits one search request may ask this source for; 0 for a
    /// source whose search is local (FTB's index is searched in memory).
    /// CurseForge's API answers a page over fifty with a 400.
    pub fn page_size_cap(self) -> usize {
        match self {
            CatalogSource::Modrinth => 100,
            CatalogSource::CurseForge => 50,
            // ATLauncher and Technic search their own cached lists (and
            // Technic's live search asks for its own limit).
            CatalogSource::Ftb | CatalogSource::AtLauncher | CatalogSource::Technic => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogKind {
    Modpack,
    Mod,
    /// Shader packs (Iris / OptiFine shape) — the same install system as
    /// mods, landing in `minecraft/shaderpacks`.
    Shader,
    /// Resource packs — the same install system, landing in
    /// `minecraft/resourcepacks`.
    ResourcePack,
    /// Data packs — installed into the instance's `minecraft/datapacks`
    /// folder (matching Modrinth's `datapack` project type and
    /// CurseForge's classId 6945), same install system, matched on game
    /// version only (a data pack has no loader).
    DataPack,
}

impl CatalogKind {
    pub fn label(self) -> &'static str {
        match self {
            CatalogKind::Modpack => "Modpack",
            CatalogKind::Mod => "Mod",
            CatalogKind::Shader => "Shader pack",
            CatalogKind::ResourcePack => "Resource pack",
            CatalogKind::DataPack => "Data pack",
        }
    }
    pub fn storage_label(self) -> &'static str {
        match self {
            CatalogKind::Modpack => "modpack",
            CatalogKind::Mod => "mod",
            CatalogKind::Shader => "shader",
            CatalogKind::ResourcePack => "resourcepack",
            CatalogKind::DataPack => "datapack",
        }
    }
    /// The Minecraft content folder installs of this kind land in.
    pub fn install_folder(self) -> &'static str {
        match self {
            CatalogKind::Modpack => "mods",
            CatalogKind::Mod => "mods",
            CatalogKind::Shader => "shaderpacks",
            CatalogKind::ResourcePack => "resourcepacks",
            CatalogKind::DataPack => "datapacks",
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // url is part of the project model
pub struct CatalogItem {
    pub id: String,
    pub source: CatalogSource,
    pub kind: CatalogKind,
    pub title: String,
    pub author: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub versions: Vec<String>,
    pub url: String,
    /// RFC-3339 project creation date (empty when the source has none).
    pub created_at: String,
    /// RFC-3339 last-update date (empty when the source has none).
    pub updated_at: String,
    pub accent: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct CatalogCache {
    pub versions: Vec<MinecraftVersion>,
    pub modrinth_mods: Vec<CatalogItem>,
    pub modrinth_modpacks: Vec<CatalogItem>,
    pub curseforge_mods: Vec<CatalogItem>,
    pub curseforge_modpacks: Vec<CatalogItem>,
    pub modrinth_shaders: Vec<CatalogItem>,
    pub curseforge_shaders: Vec<CatalogItem>,
    pub modrinth_resource_packs: Vec<CatalogItem>,
    pub curseforge_resource_packs: Vec<CatalogItem>,
    pub modrinth_data_packs: Vec<CatalogItem>,
    pub curseforge_data_packs: Vec<CatalogItem>,
    /// FTB's packs, parsed out of the index (`FTB_MODPACKS_FILE`).
    pub ftb_modpacks: Vec<CatalogItem>,
    /// ATLauncher's packs (`ATL_MODPACKS_FILE`).
    pub atlauncher_modpacks: Vec<CatalogItem>,
    /// Technic's featured packs (`TECHNIC_MODPACKS_FILE`).
    pub technic_modpacks: Vec<CatalogItem>,
    /// Modloader versions (Fabric / Quilt / NeoForge / Forge), cached from
    /// each loader's metadata API.
    pub loader_versions: LoaderVersions,
}

/// Modloader versions by loader. Fabric and Quilt loaders work with any
/// game version; NeoForge and Forge builds are filtered by game version.
#[derive(Clone, Debug, Default)]
pub struct LoaderVersions {
    /// Fabric loader versions, newest first.
    pub fabric: Vec<String>,
    /// Quilt loader versions, newest first.
    pub quilt: Vec<String>,
    /// NeoForge builds, newest first (any game version).
    pub neoforge: Vec<String>,
    /// Forge builds keyed by game version, newest first.
    pub forge: std::collections::BTreeMap<String, Vec<String>>,
}

impl LoaderVersions {
    pub fn is_empty(&self) -> bool {
        self.fabric.is_empty()
            && self.quilt.is_empty()
            && self.neoforge.is_empty()
            && self.forge.is_empty()
    }

    /// Loader builds for `loader` (its display name) usable with
    /// `game_version`, newest first. Vanilla yields nothing.
    pub fn for_loader(&self, loader: &str, game_version: &str) -> Vec<String> {
        match loader {
            "Fabric" => self.fabric.clone(),
            "Quilt" => self.quilt.clone(),
            // NeoForge builds for MC "1.21.4" are "21.4.x", for "26.4" they
            // are "26.4.x": strip the leading "1." from the game version.
            "NeoForge" => {
                let prefix = strip_leading_one(game_version);
                self.neoforge
                    .iter()
                    .filter(|v| v.starts_with(&format!("{prefix}.")))
                    .cloned()
                    .collect()
            }
            "Forge" => self.forge.get(game_version).cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

/// "1.21.4" -> "21.4"; "26.4" stays "26.4".
fn strip_leading_one(game_version: &str) -> &str {
    game_version.strip_prefix("1.").unwrap_or(game_version)
}

impl CatalogCache {
    pub fn items(&self, source: CatalogSource, kind: CatalogKind) -> &[CatalogItem] {
        match (source, kind) {
            (CatalogSource::Modrinth, CatalogKind::Modpack) => &self.modrinth_modpacks,
            (CatalogSource::Modrinth, CatalogKind::Mod) => &self.modrinth_mods,
            (CatalogSource::Modrinth, CatalogKind::Shader) => &self.modrinth_shaders,
            (CatalogSource::Modrinth, CatalogKind::ResourcePack) => {
                &self.modrinth_resource_packs
            }
            (CatalogSource::CurseForge, CatalogKind::Modpack) => &self.curseforge_modpacks,
            (CatalogSource::CurseForge, CatalogKind::Mod) => &self.curseforge_mods,
            (CatalogSource::CurseForge, CatalogKind::Shader) => &self.curseforge_shaders,
            (CatalogSource::CurseForge, CatalogKind::ResourcePack) => {
                &self.curseforge_resource_packs
            }
            (CatalogSource::Modrinth, CatalogKind::DataPack) => &self.modrinth_data_packs,
            (CatalogSource::CurseForge, CatalogKind::DataPack) => &self.curseforge_data_packs,
            (CatalogSource::Ftb, CatalogKind::Modpack) => &self.ftb_modpacks,
            (CatalogSource::AtLauncher, CatalogKind::Modpack) => &self.atlauncher_modpacks,
            (CatalogSource::Technic, CatalogKind::Modpack) => &self.technic_modpacks,
            // FTB, ATLauncher and Technic publish modpacks only: their
            // other tabs have nothing cached.
            (CatalogSource::Ftb, _) => &[],
            (CatalogSource::AtLauncher, _) => &[],
            (CatalogSource::Technic, _) => &[],
        }
    }

    pub fn all_projects(&self) -> impl Iterator<Item = &CatalogItem> {
        self.modrinth_modpacks
            .iter()
            .chain(self.modrinth_mods.iter())
            .chain(self.curseforge_modpacks.iter())
            .chain(self.curseforge_mods.iter())
            .chain(self.modrinth_shaders.iter())
            .chain(self.curseforge_shaders.iter())
            .chain(self.modrinth_resource_packs.iter())
            .chain(self.curseforge_resource_packs.iter())
            .chain(self.modrinth_data_packs.iter())
            .chain(self.curseforge_data_packs.iter())
            .chain(self.ftb_modpacks.iter())
            .chain(self.atlauncher_modpacks.iter())
            .chain(self.technic_modpacks.iter())
    }

    /// Search across every cached project. Returns `(top_matches, total)`.
    /// perf/2: filter and sort on references, then clone only the top 16
    /// instead of cloning every matching item (full structs).
    pub fn search_all(&self, query: &str) -> (Vec<CatalogItem>, usize) {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return (Vec::new(), 0);
        }
        let mut refs: Vec<&CatalogItem> = self
            .all_projects()
            .filter(|item| item.matches(&needle))
            .collect();
        let total = refs.len();
        refs.sort_by(|a, b| {
            b.downloads
                .cmp(&a.downloads)
                .then_with(|| a.title.cmp(&b.title))
        });
        let out = refs.into_iter().take(16).cloned().collect();
        (out, total)
    }
}

impl CatalogItem {
    pub fn matches(&self, needle_lower: &str) -> bool {
        self.title.to_lowercase().contains(needle_lower)
            || self.author.to_lowercase().contains(needle_lower)
            || self.description.to_lowercase().contains(needle_lower)
            || self
                .categories
                .iter()
                .any(|c| c.to_lowercase().contains(needle_lower))
            || self
                .versions
                .iter()
                .any(|v| v.to_lowercase().contains(needle_lower))
    }

    pub fn primary_loader(&self) -> &'static str {
        let has = |name: &str| {
            self.categories.iter().any(|c| c.eq_ignore_ascii_case(name))
                || self.versions.iter().any(|v| v.eq_ignore_ascii_case(name))
        };
        if has("neoforge") {
            "NeoForge"
        } else if has("fabric") {
            "Fabric"
        } else if has("quilt") {
            "Quilt"
        } else if has("forge") {
            "Forge"
        } else {
            "Vanilla"
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchJob {
    Minecraft,
    ModrinthMods,
    ModrinthModpacks,
    CurseForgeMods,
    CurseForgeModpacks,
    ModrinthShaders,
    CurseForgeShaders,
    ModrinthResourcePacks,
    CurseForgeResourcePacks,
    ModrinthDataPacks,
    CurseForgeDataPacks,
    /// All four loader version lists (Fabric / Quilt / NeoForge / Forge).
    LoaderVersions,
    /// FTB's whole index: every pack page, fetched once and cached
    /// (`java::ftb`). One job for the source — the API has no search.
    FtbModpacks,
    /// ATLauncher's pack list (`java::atlauncher`) — one request, the
    /// whole source.
    AtlModpacks,
    /// Technic's featured list off the official Solder
    /// (`java::technic`). Best effort: a Solder that does not answer
    /// leaves the tab to its search.
    TechnicModpacks,
}

impl FetchJob {
    pub const ALL: [FetchJob; 15] = [
        FetchJob::Minecraft,
        FetchJob::ModrinthMods,
        FetchJob::ModrinthModpacks,
        FetchJob::CurseForgeMods,
        FetchJob::CurseForgeModpacks,
        FetchJob::ModrinthShaders,
        FetchJob::CurseForgeShaders,
        FetchJob::ModrinthResourcePacks,
        FetchJob::CurseForgeResourcePacks,
        FetchJob::ModrinthDataPacks,
        FetchJob::CurseForgeDataPacks,
        FetchJob::LoaderVersions,
        FetchJob::FtbModpacks,
        FetchJob::AtlModpacks,
        FetchJob::TechnicModpacks,
    ];
}

#[derive(Debug)]
pub enum FetchOutcome {
    Minecraft(Vec<MinecraftVersion>),
    ModrinthMods(Vec<CatalogItem>),
    ModrinthModpacks(Vec<CatalogItem>),
    CurseForgeMods(Vec<CatalogItem>),
    CurseForgeModpacks(Vec<CatalogItem>),
    ModrinthShaders(Vec<CatalogItem>),
    CurseForgeShaders(Vec<CatalogItem>),
    ModrinthResourcePacks(Vec<CatalogItem>),
    CurseForgeResourcePacks(Vec<CatalogItem>),
    ModrinthDataPacks(Vec<CatalogItem>),
    CurseForgeDataPacks(Vec<CatalogItem>),
    LoaderVersions(LoaderVersions),
    FtbModpacks(Vec<CatalogItem>),
    AtlModpacks(Vec<CatalogItem>),
    TechnicModpacks(Vec<CatalogItem>),
}

pub(crate) fn html_file(name: &str) -> Result<std::path::PathBuf> {
    let dir = config::html_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(name))
}

/// A cached catalog document by file name; `None` when it is missing or
/// not JSON. The FTB index reads through here too (`java::ftb`).
pub(crate) fn read_json(name: &str) -> Option<Value> {
    let path = html_file(name).ok()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub(crate) fn read_text(name: &str) -> Option<String> {
    let path = html_file(name).ok()?;
    std::fs::read_to_string(path).ok()
}

/// Write a cached catalog document by file name (pretty, newline-terminated).
/// The FTB index is written through here too (`java::ftb`).
pub(crate) fn write_json(name: &str, value: &Value) -> Result<()> {
    let path = html_file(name)?;
    let pretty = serde_json::to_string_pretty(value)?;
    std::fs::write(&path, format!("{pretty}\n"))
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

// ─── Parsing ──────────────────────────────────────────────────────────────

fn as_u64(value: Option<&Value>) -> u64 {
    value
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|n| n as u64)))
        .unwrap_or(0)
}

fn str_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// CurseForge reports dates as epoch milliseconds; Modrinth as RFC-3339
/// strings. Convert epoch-ms values to RFC-3339 so both sources sort and
/// display through the same `updated_at` / `created_at` fields.
fn epoch_ms_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

/// Parse a Fabric/Quilt loader list (`[{ "version": "..", .. }]`),
/// keeping the API order (newest first).
pub fn parse_loader_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|entry| {
                    let v = str_field(entry, "version");
                    (!v.is_empty()).then_some(v)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parse NeoForge's maven version list (`{ "versions": [..] }`). The API
/// returns ascending chronological order; we return newest first with
/// stable builds ahead of pre-releases.
pub fn parse_neoforge(value: &Value) -> Vec<String> {
    let mut versions: Vec<String> = value
        .get("versions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    versions.reverse();
    versions.sort_by_key(|v| {
        let prerelease = v.contains("alpha") || v.contains("beta");
        std::cmp::Reverse((!prerelease,))
    });
    // `sort_by_key` is stable, so newest-first order is kept within each
    // group (stable builds first, then pre-releases).
    versions
}

/// Parse Forge's `maven-metadata.xml` text into game-version -> builds,
/// newest first (the document lists newest first).
pub fn parse_forge_metadata(xml: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut out: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after = &rest[start + "<version>".len()..];
        let Some(end) = after.find("</version>") else {
            break;
        };
        let entry = &after[..end];
        if let Some((mc, build)) = entry.split_once('-') {
            if !mc.is_empty() && !build.is_empty() {
                out.entry(mc.to_string())
                    .or_default()
                    .push(build.to_string());
            }
        }
        rest = &after[end + "</version>".len()..];
    }
    out
}

pub fn parse_minecraft(value: &Value) -> Vec<MinecraftVersion> {
    let mut all = Vec::new();
    if let Some(versions) = value.get("versions").and_then(|v| v.as_array()) {
        for entry in versions {
            let id = str_field(entry, "id");
            if id.is_empty() {
                continue;
            }
            let kind = str_field(entry, "type");
            all.push(MinecraftVersion {
                id,
                kind,
                url: str_field(entry, "url"),
                release_time: str_field(entry, "releaseTime"),
            });
        }
    }
    all
}

pub fn parse_modrinth(value: &Value, kind: CatalogKind) -> Vec<CatalogItem> {
    let Some(hits) = value.get("hits").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    hits.iter()
        .filter_map(|hit| {
            let title = str_field(hit, "title");
            if title.is_empty() {
                return None;
            }
            let slug = str_field(hit, "slug");
            let project_type = str_field(hit, "project_type");
            let type_path = if project_type.is_empty() {
                kind.storage_label()
            } else {
                project_type.as_str()
            };
            let categories = {
                let display = string_list(hit.get("display_categories"));
                if display.is_empty() {
                    string_list(hit.get("categories"))
                } else {
                    display
                }
            };
            let mut all_categories = string_list(hit.get("categories"));
            for cat in &categories {
                if !all_categories.contains(cat) {
                    all_categories.push(cat.clone());
                }
            }
            let author = {
                let org = str_field(hit, "organization");
                if org.is_empty() {
                    str_field(hit, "author")
                } else {
                    org
                }
            };
            let icon = str_field(hit, "icon_url");
            Some(CatalogItem {
                id: str_field(hit, "project_id"),
                source: CatalogSource::Modrinth,
                kind,
                title,
                author,
                description: str_field(hit, "description"),
                icon_url: (!icon.is_empty()).then_some(icon),
                downloads: as_u64(hit.get("downloads")),
                follows: as_u64(hit.get("follows")),
                categories: all_categories,
                versions: string_list(hit.get("versions")),
                url: format!("https://modrinth.com/{type_path}/{slug}"),
                created_at: str_field(hit, "date_created"),
                updated_at: str_field(hit, "date_modified"),
                accent: hit.get("color").and_then(|v| v.as_u64()).map(|v| v as u32),
            })
        })
        .collect()
}

pub fn parse_curseforge(value: &Value, kind: CatalogKind) -> Vec<CatalogItem> {
    let Some(data) = value.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    data.iter()
        .filter_map(|mod_| {
            let title = str_field(mod_, "name");
            if title.is_empty() {
                return None;
            }
            let icon = mod_
                .get("logo")
                .and_then(|logo| {
                    let thumb = str_field(logo, "thumbnailUrl");
                    if thumb.is_empty() {
                        Some(str_field(logo, "url"))
                    } else {
                        Some(thumb)
                    }
                })
                .filter(|s| !s.is_empty());
            let author = mod_
                .get("authors")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .map(|a| str_field(a, "name"))
                .unwrap_or_default();
            let categories = mod_
                .get("categories")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| {
                            let name = str_field(c, "name");
                            (!name.is_empty()).then_some(name)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut seen = HashSet::new();
            let versions = mod_
                .get("latestFilesIndexes")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|idx| {
                            let version = str_field(idx, "gameVersion");
                            if version.is_empty() || !seen.insert(version.clone()) {
                                None
                            } else {
                                Some(version)
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let website = mod_
                .get("links")
                .map(|l| str_field(l, "websiteUrl"))
                .unwrap_or_default();
            let id = mod_
                .get("id")
                .map(|v| {
                    v.as_u64()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| v.as_str().unwrap_or_default().to_string())
                })
                .unwrap_or_default();
            Some(CatalogItem {
                id,
                source: CatalogSource::CurseForge,
                kind,
                title,
                author,
                description: str_field(mod_, "summary"),
                icon_url: icon,
                downloads: as_u64(mod_.get("downloadCount")),
                follows: as_u64(mod_.get("favoriteCount")),
                categories,
                versions,
                url: website,
                created_at: epoch_ms_field(mod_, "dateCreated"),
                updated_at: epoch_ms_field(mod_, "dateModified"),
                accent: None,
            })
        })
        .collect()
}

// ─── Cache + fetch ────────────────────────────────────────────────────────

pub fn load_cached() -> CatalogCache {
    let mut cache = CatalogCache::default();
    if let Some(v) = read_json(MINECRAFT_FILE) {
        cache.versions = parse_minecraft(&v);
    }
    if let Some(v) = read_json(MODRINTH_MOD_FILE) {
        cache.modrinth_mods = parse_modrinth(&v, CatalogKind::Mod);
    }
    if let Some(v) = read_json(MODRINTH_MODPACKS_FILE) {
        cache.modrinth_modpacks = parse_modrinth(&v, CatalogKind::Modpack);
    }
    if let Some(v) = read_json(CURSEFORGE_MOD_FILE) {
        cache.curseforge_mods = parse_curseforge(&v, CatalogKind::Mod);
    }
    if let Some(v) = read_json(CURSEFORGE_MODPACK_FILE) {
        cache.curseforge_modpacks = parse_curseforge(&v, CatalogKind::Modpack);
    }
    if let Some(v) = read_json(MODRINTH_SHADERS_FILE) {
        cache.modrinth_shaders = parse_modrinth(&v, CatalogKind::Shader);
    }
    if let Some(v) = read_json(CURSEFORGE_SHADERS_FILE) {
        cache.curseforge_shaders = parse_curseforge(&v, CatalogKind::Shader);
    }
    if let Some(v) = read_json(MODRINTH_RESOURCE_PACKS_FILE) {
        cache.modrinth_resource_packs = parse_modrinth(&v, CatalogKind::ResourcePack);
    }
    if let Some(v) = read_json(CURSEFORGE_RESOURCE_PACKS_FILE) {
        cache.curseforge_resource_packs = parse_curseforge(&v, CatalogKind::ResourcePack);
    }
    if let Some(v) = read_json(MODRINTH_DATA_PACKS_FILE) {
        cache.modrinth_data_packs = parse_modrinth(&v, CatalogKind::DataPack);
    }
    if let Some(v) = read_json(CURSEFORGE_DATA_PACKS_FILE) {
        cache.curseforge_data_packs = parse_curseforge(&v, CatalogKind::DataPack);
    }
    // FTB's cache is an index of raw pack pages; each one parses the way
    // the fetch parsed it, and a page that no longer parses is dropped.
    if let Some((pages, _)) = super::ftb::load_ftb_index() {
        cache.ftb_modpacks = super::ftb::parse_ftb_packs(&pages);
    }
    // ATLauncher's and Technic's caches hold their own documents, read
    // the same way their fetches wrote them.
    if let Some(value) = super::atlauncher::fresh_atl_index() {
        cache.atlauncher_modpacks = super::atlauncher::parse_atl_packs(&value);
    }
    if let Some(pages) = super::technic::fresh_technic_index() {
        cache.technic_modpacks = super::technic::parse_technic_packs(&pages);
    }
    if let Some(v) = read_json(FABRIC_LOADER_FILE) {
        cache.loader_versions.fabric = parse_loader_list(&v);
    }
    if let Some(v) = read_json(QUILT_LOADER_FILE) {
        cache.loader_versions.quilt = parse_loader_list(&v);
    }
    if let Some(v) = read_json(NEOFORGE_FILE) {
        cache.loader_versions.neoforge = parse_neoforge(&v);
    }
    if let Some(xml) = read_text(FORGE_METADATA_FILE) {
        cache.loader_versions.forge = parse_forge_metadata(&xml);
    }
    cache
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(22))
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building HTTP client")
}

/// The DOWNLOAD client — no whole-request timeout at all. The 22 s cap
/// on [`client`] is right for small interactive JSON, but reqwest's
/// `.timeout()` also covers the whole BODY read, and a body error
/// through `bytes_stream()`/`.bytes()` surfaces as the opaque "error
/// decoding response body". A client jar or a loader installer (tens of
/// MiB) cannot finish inside 22 s on a link slower than ~28 Mbit/s, so
/// every attempt died the same way ("client jar download failed …
/// error decoding response body", attempts spaced ~23 s apart — the
/// timeout firing). Instead: a connect timeout plus a per-read stall
/// timeout — a slow link keeps downloading, a dead one is abandoned —
/// the same rule the updater's artifact client and the Java runtime
/// downloads already run.
fn download_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45))
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building the download client")
}

/// The cached Mojang version manifest as raw JSON — the full manifest,
/// including every version's package URL — when a fetch or a previous run
/// has provided one. The Minecraft-installation settings page reads it to
/// resolve client-jar downloads (see `launcher::downloads`).
pub fn cached_manifest_value() -> Option<Value> {
    read_json(MINECRAFT_FILE)
}

/// The shared HTTP client (22s timeout, launcher user agent) for modules
/// that download on their own (e.g. `launcher::downloads`).
pub(crate) fn http_client() -> Result<reqwest::Client> {
    client()
}

/// The shared DOWNLOAD client for bodies that can be big or land on slow
/// links — client jars, libraries, loader installers, mods, the
/// manifests, the Forge metadata — see [`download_client`] for why it is
/// not the 22 s JSON client.
pub(crate) fn http_download_client() -> Result<reqwest::Client> {
    download_client()
}

/// perf/3: the icons directory is created once per process instead of on
/// every `icon_cache_path` call (which used to mean a mkdir syscall per icon
/// lookup during the first Discover paint).
static ICONS_DIR_INIT: Once = Once::new();

/// Deterministic cache path for a remote project icon URL. GIF icons are
/// always stored as a static first-frame PNG (see `download_icon_blocking`),
/// so their cache path uses the `.png` extension.
pub fn icon_cache_path(url: &str) -> Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    let hash = hasher.finish();
    let dir = config::icons_cache_dir()?;
    ICONS_DIR_INIT.call_once(|| {
        let _ = std::fs::create_dir_all(&dir);
    });
    let ext = url
        .split('?')
        .next()
        .and_then(|p| p.rsplit('.').next())
        .filter(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
        .unwrap_or("png");
    let ext = if ext.eq_ignore_ascii_case("gif") {
        "png"
    } else {
        ext
    };
    Ok(dir.join(format!("{hash:016x}.{ext}")))
}

/// Return the cached icon path if the file already exists and is non-empty.
pub fn cached_icon_path_if_exists(url: &str) -> Option<PathBuf> {
    let path = icon_cache_path(url).ok()?;
    // perf/3: single stat instead of is_file() + metadata().
    match std::fs::metadata(&path) {
        Ok(m) if m.is_file() && m.len() > 0 => Some(path),
        _ => None,
    }
}

/// Decode only the first frame of an animated image (GIF) and re-encode it
/// as a static PNG, so animated avatars cannot force continuous repaints
/// (SUPER CHECK: element-heavy pages must not render what the user does not
/// need to see).
fn decode_first_frame_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use image::AnimationDecoder;
    use std::io::Cursor;

    let decoder =
        image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut frames = decoder.into_frames();
    let first = frames
        .next()
        .ok_or_else(|| "gif has no frames".to_string())?
        .map_err(|e| e.to_string())?;
    let img = image::DynamicImage::ImageRgba8(first.into_buffer());
    let mut png = Vec::new();
    image::DynamicImage::write_to(&img, Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

/// The live CurseForge avatar/thumbnail CDN host. Caches written by older
/// builds carry the retired `mediafilez.forgecdn.net` / `edge.forgecdn.net`
/// hosts, which now answer `404` for every avatar — those thumbnails fell
/// back to placeholders forever. Rewriting them onto the live host lets
/// the cached catalog's icons load again.
fn modern_icon_url(url: &str) -> String {
    if url.contains("mediafilez.forgecdn.net") || url.contains("edge.forgecdn.net") {
        url.replace("mediafilez.forgecdn.net", "media.forgecdn.net")
            .replace("edge.forgecdn.net", "media.forgecdn.net")
    } else {
        url.to_string()
    }
}

/// Download a remote icon into the local cache (blocking; call from a worker thread).
pub fn download_icon_blocking(url: &str) -> Result<PathBuf, String> {
    if let Some(existing) = cached_icon_path_if_exists(url) {
        return Ok(existing);
    }
    let path = icon_cache_path(url).map_err(|e| e.to_string())?;
    let fetch_url = modern_icon_url(url);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let bytes = rt.block_on(async {
        let client = client().map_err(|e| e.to_string())?;
        let resp = client
            .get(&fetch_url)
            .send()
            .await
            .map_err(|e| format!("icon request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("icon HTTP {}", resp.status()));
        }
        resp.bytes()
            .await
            .map_err(|e| format!("icon body failed: {e}"))
    })?;
    if bytes.is_empty() {
        return Err("empty icon body".into());
    }
    // Animated GIFs are pinned to their first frame; the cache path already
    // says `.png` for gif URLs.
    let is_gif = url
        .split('?')
        .next()
        .and_then(|p| p.rsplit('.').next())
        .map(|e| e.eq_ignore_ascii_case("gif"))
        .unwrap_or(false)
        || (bytes.len() > 3 && &bytes[..3] == b"GIF");
    let bytes: Vec<u8> = if is_gif {
        match decode_first_frame_png(&bytes) {
            Ok(png) => png,
            Err(err) => {
                tracing::debug!("Skipping animated icon {url}: {err}");
                return Err(format!("unsupported animated icon: {err}"));
            }
        }
    } else {
        // Normalize whatever the CDN served into a static PNG when this
        // build can decode it: the cache path's extension comes from the
        // URL, but CurseForge avatars arrive as jpeg/webp or with no
        // extension hint at all — the re-encode guarantees the file on
        // disk always decodes. Undecodable bodies are stored raw as
        // before (the UI's own image stack may still read them).
        match image::load_from_memory(&bytes) {
            Ok(img) => {
                let mut png = Vec::new();
                match image::DynamicImage::write_to(
                    &img,
                    std::io::Cursor::new(&mut png),
                    image::ImageFormat::Png,
                ) {
                    Ok(()) => png,
                    Err(err) => {
                        tracing::debug!("icon re-encode failed for {url}: {err}");
                        bytes.to_vec()
                    }
                }
            }
            Err(err) => {
                tracing::debug!("icon decode failed for {url}: {err}");
                bytes.to_vec()
            }
        }
    };
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The dominant color of a cached project icon, as `0xRRGGBB` — the seed
/// for a Discover card's palette (picture 4: every card painted the same
/// surface grey, so the list read as one long boring block; each card now
/// tints itself from its own logo).
///
/// The icon is decoded at thumbnail scale, then the most common
/// sufficiently-saturated color bucket wins; a washed-out logo (no bucket
/// carrying at least half the colorful pixels) falls back to the plain
/// pixel average, so even a monochrome icon contributes a subtle tint.
/// `None` only when the file cannot be decoded (e.g. a webp the `image`
/// build has no codec for) — the caller keeps its previous accent then.
pub fn dominant_icon_color(path: &std::path::Path) -> Option<u32> {
    let img = image::open(path).ok()?;
    let thumb = img.thumbnail(24, 24).to_rgb8();
    // 4 bits per channel: 16^3 buckets is plenty for a 24px thumb.
    let mut buckets = [0u32; 4096];
    let mut colorful = 0u32;
    let mut sum = (0u64, 0u64, 0u64);
    let mut count = 0u64;
    for px in thumb.pixels() {
        let (r, g, b) = (px[0] as u32, px[1] as u32, px[2] as u32);
        sum.0 += r as u64;
        sum.1 += g as u64;
        sum.2 += b as u64;
        count += 1;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        // Colorful pixels only: enough saturation and not near-black, so
        // white art backgrounds and dark outlines cannot dominate.
        if max - min > 40 && max > 60 {
            let idx = (((r >> 4) as usize) << 8)
                | (((g >> 4) as usize) << 4)
                | ((b >> 4) as usize);
            buckets[idx] += 1;
            colorful += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let mut best = 0usize;
    let mut best_count = 0u32;
    for (i, &c) in buckets.iter().enumerate() {
        if c > best_count {
            best_count = c;
            best = i;
        }
    }
    if colorful > 0 && (best_count as u32) * 2 >= colorful {
        let r = (((best >> 8) & 0xF) as u32) * 17;
        let g = (((best >> 4) & 0xF) as u32) * 17;
        let b = ((best & 0xF) as u32) * 17;
        return Some((r << 16) | (g << 8) | b);
    }
    // Fallback: the average pixel — a muted tint that still follows the
    // logo instead of the flat surface grey.
    let r = (sum.0 / count) as u32;
    let g = (sum.1 / count) as u32;
    let b = (sum.2 / count) as u32;
    Some((r << 16) | (g << 8) | b)
}

/// Whether a failed status is worth another attempt. A 4xx is the
/// server's verdict on the request itself — the CurseForge mirror refused
/// the same oversized page three times over — so it is returned at once;
/// 408 and 429 ask for the request again, and a 5xx is the server's own
/// trouble, which a retry may outlive.
fn retryable_status(status: reqwest::StatusCode) -> bool {
    !status.is_client_error()
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
}

/// The reason a JSON error body carries, for the error line after the
/// status. An `errors` object (field -> messages) names each field —
/// `PageSize: The field PageSize must be between 1 and 50.` — with several
/// fields or messages joined by "; "; otherwise a `title` or `message`
/// string is taken as it is. `None` when the body is not JSON or says
/// nothing of the kind, and the status stands alone.
fn status_reason(body: &[u8]) -> Option<String> {
    let value = serde_json::from_slice::<Value>(body).ok()?;
    let field_errors = value
        .get("errors")
        .and_then(|v| v.as_object())
        .into_iter()
        .flat_map(|fields| fields.iter())
        .flat_map(|(field, messages)| {
            error_messages(messages)
                .into_iter()
                .map(move |message| format!("{field}: {}", message.trim()))
        })
        .collect::<Vec<_>>();
    if !field_errors.is_empty() {
        return Some(field_errors.join("; "));
    }
    ["title", "message"]
        .into_iter()
        .filter_map(|key| value.get(key).and_then(|v| v.as_str()))
        .map(str::trim)
        .find(|text| !text.is_empty())
        .map(str::to_string)
}

/// The messages one `errors` entry carries: the usual array of strings, or
/// a lone string.
fn error_messages(entry: &Value) -> Vec<&str> {
    entry
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_else(|| entry.as_str().into_iter().collect())
}

/// The error line for a refused request: the status, then — where the body
/// carries one — the server's reason after an em dash
/// (`HTTP 400 Bad Request — PageSize: The field PageSize must be between 1 and 50.`).
fn http_error(status: reqwest::StatusCode, body: &[u8]) -> String {
    match status_reason(body) {
        Some(reason) => format!("HTTP {status} — {reason}"),
        None => format!("HTTP {status}"),
    }
}

/// One catalog GET as JSON, retried. Shared by every catalog fetch
/// (including FTB's index — `java::ftb`).
pub(crate) async fn get_json(
    client: &reqwest::Client,
    url: &str,
    query: &[(&str, String)],
) -> Result<Value, String> {
    // Every catalog endpoint flows through here, and the user's network
    // drops connections mid-flight ("error sending request" on all four
    // search endpoints at once, then a clean retry works). Read the body
    // as raw bytes and parse locally — a truncated stream surfaces as a
    // plain read error that the retry loop absorbs instead of reqwest's
    // opaque decoder error — and try 3 times with linear backoff. A 4xx
    // the server will give again is not retried (see retryable_status),
    // and its body's reason stays in the error.
    let mut last_err = String::new();
    for attempt in 0..3u32 {
        // A failed attempt carries the status it stopped at, so the loop
        // can tell a verdict from trouble worth another try.
        let outcome: Result<Value, (String, Option<reqwest::StatusCode>)> = async {
            let response = client
                .get(url)
                .query(query)
                .send()
                .await
                .map_err(|e| (format!("request failed: {e}"), None))?;
            let status = response.status();
            if !status.is_success() {
                // The body names the cause where the API writes one (the
                // mirror says which field it refused); a body that is not
                // JSON, or cannot be read, leaves the status alone.
                let body = response.bytes().await.unwrap_or_default();
                return Err((http_error(status, &body), Some(status)));
            }
            let body = response
                .bytes()
                .await
                .map_err(|e| (format!("reading body: {e}"), None))?;
            serde_json::from_slice::<Value>(&body).map_err(|e| (format!("invalid JSON: {e}"), None))
        }
        .await;
        match outcome {
            Ok(v) => return Ok(v),
            Err((error, status)) => {
                if status.is_some_and(|s| !retryable_status(s)) {
                    return Err(error);
                }
                last_err = error;
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(400 * (attempt as u64 + 1))).await;
                }
            }
        }
    }
    Err(last_err)
}

fn run_minecraft() -> Result<FetchOutcome, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let value = rt.block_on(async {
        // The manifest is ~800 KB — on a slow link that alone outlives the
        // 22 s JSON client, so it rides the download client.
        let client = download_client().map_err(|e| e.to_string())?;
        get_json(
            &client,
            "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json",
            &[],
        )
        .await
    })?;
    write_json(MINECRAFT_FILE, &value).map_err(|e| e.to_string())?;
    Ok(FetchOutcome::Minecraft(parse_minecraft(&value)))
}

/// Live Modrinth/CurseForge search results plus the source's total hit
/// count (when it reports one), used by the Discover search box so typing
/// queries the live project index instead of filtering only the cached
/// top-downloaded page.
#[derive(Clone, Debug)]
pub struct LiveSearchResult {
    pub items: Vec<CatalogItem>,
    pub total: usize,
}

/// Query the live project index for `query`. Modrinth is asked with its
/// relevance index (so the `Relevance` sort keeps the API's ranking) and
/// up to `limit` hits; the UI applies the other sort orders locally.
/// CurseForge's mirror serves fifty hits at most per page, so its hits are
/// asked for page by page (see [`curseforge_search_pages`]).
/// FTB has no search endpoint: its modpacks are searched in the local
/// index (`java::ftb::search_ftb_blocking`) — on the calling worker thread,
/// since that search blocks and may refresh the index on a runtime of its
/// own. FTB's other kinds answer empty.
pub fn search_live_blocking(
    source: CatalogSource,
    kind: CatalogKind,
    query: &str,
    limit: usize,
) -> Result<LiveSearchResult, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(LiveSearchResult {
            items: Vec::new(),
            total: 0,
        });
    }
    let limit = limit.clamp(1, 100);
    // FTB and ATLauncher answer here, before the runtime below is
    // built: their searches are blocking and build their own runtime to
    // refresh the index, which cannot start from inside another.
    // Technic's live search talks to the platform per query, so it runs
    // through its own door as well.
    match source {
        CatalogSource::Ftb => {
            return if kind == CatalogKind::Modpack {
                // The sort only orders an empty query, which returned above.
                super::ftb::search_ftb_blocking(query, limit, super::ftb::FtbSort::Plays)
                    .map_err(|e| e.to_string())
            } else {
                Ok(LiveSearchResult {
                    items: Vec::new(),
                    total: 0,
                })
            };
        }
        CatalogSource::AtLauncher => {
            return if kind == CatalogKind::Modpack {
                super::atlauncher::search_atl_blocking(query, limit)
                    .map_err(|e| e.to_string())
            } else {
                Ok(LiveSearchResult {
                    items: Vec::new(),
                    total: 0,
                })
            };
        }
        CatalogSource::Technic => {
            return if kind == CatalogKind::Modpack {
                super::technic::search_technic_blocking(query, limit)
                    .map_err(|e| e.to_string())
            } else {
                Ok(LiveSearchResult {
                    items: Vec::new(),
                    total: 0,
                })
            };
        }
        _ => {}
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    // Each source's arm parses what it fetched — CurseForge reads its
    // pages one after another — and hands back (items, total).
    let fetched: Result<(Vec<CatalogItem>, usize), String> = rt.block_on(async {
        let client = client().map_err(|e| e.to_string())?;
        match source {
            CatalogSource::Modrinth => {
                let project_type = match kind {
                    CatalogKind::Mod => "mod",
                    CatalogKind::Modpack => "modpack",
                    CatalogKind::Shader => "shader",
                    CatalogKind::ResourcePack => "resourcepack",
                    CatalogKind::DataPack => "datapack",
                };
                let value = get_json(
                    &client,
                    "https://api.modrinth.com/v2/search",
                    &[
                        ("query", query.to_string()),
                        ("limit", limit.to_string()),
                        ("index", "relevance".to_string()),
                        ("facets", format!("[[\"project_type:{project_type}\"]]")),
                    ],
                )
                .await?;
                let items = parse_modrinth(&value, kind);
                let total = live_search_total(&value, items.len());
                Ok((items, total))
            }
            CatalogSource::CurseForge => {
                let class_id = match kind {
                    CatalogKind::Mod => "6",
                    CatalogKind::Modpack => "4471",
                    CatalogKind::Shader => "6552",
                    CatalogKind::ResourcePack => "12",
                    CatalogKind::DataPack => "6945",
                };
                let mut pages = Vec::new();
                let mut fetched = 0usize;
                for (index, page_size) in curseforge_search_pages(limit) {
                    let value = get_json(
                        &client,
                        // The mirror moved: /v1/cf/... now answers with an
                        // https→http→https redirect bounce — the canonical
                        // /v1/... path responds directly.
                        "https://api.curse.tools/v1/mods/search",
                        &[
                            ("gameId", "432".to_string()),
                            ("classId", class_id.to_string()),
                            ("searchFilter", query.to_string()),
                            ("sortField", "2".to_string()),
                            ("sortOrder", "desc".to_string()),
                            ("pageSize", page_size.to_string()),
                            ("index", index.to_string()),
                        ],
                    )
                    .await?;
                    let arrived = value
                        .get("data")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    let reported = live_search_total(&value, 0);
                    pages.push(value);
                    fetched += arrived;
                    // The first page says how many results there are; once
                    // they are all in hand — or the limit is — the pages
                    // that are left are not asked for.
                    if !curseforge_more_pages(limit, reported, fetched, arrived, page_size) {
                        break;
                    }
                }
                Ok(merge_curseforge_pages(&pages, kind, limit))
            }
            // FTB, ATLauncher and Technic answered before the runtime
            // was built; the arm keeps the match exhaustive.
            CatalogSource::Ftb | CatalogSource::AtLauncher | CatalogSource::Technic => {
                Ok((Vec::new(), 0))
            }
        }
    });
    let (items, total) = fetched?;
    Ok(LiveSearchResult {
        total: total.max(items.len()),
        items,
    })
}

/// Total project count for a live search payload: Modrinth reports
/// `total_hits`, CurseForge reports `pagination.totalCount`; fall back to
/// the parsed item count when neither is present.
fn live_search_total(value: &Value, parsed: usize) -> usize {
    value
        .get("total_hits")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            value
                .get("pagination")
                .and_then(|p| p.get("totalCount"))
                .and_then(|v| v.as_u64())
        })
        .map(|n| n as usize)
        .unwrap_or(parsed)
}

/// The largest page CurseForge's mirror serves: it answers a larger
/// `pageSize` with a 400, "The field PageSize must be between 1 and 50.".
const CURSEFORGE_PAGE_SIZE: usize = 50;

/// The pages a CurseForge search for `limit` hits is asked as, in order:
/// `(index, pageSize)` — fifty at a time, the last page only as large as
/// what is left (100 -> 0..50 and 50..100, 37 -> one page of 37, 0 ->
/// none). The mirror's `index` is a 0-based offset into the results.
fn curseforge_search_pages(limit: usize) -> Vec<(usize, usize)> {
    (0..limit)
        .step_by(CURSEFORGE_PAGE_SIZE)
        .map(|index| (index, CURSEFORGE_PAGE_SIZE.min(limit - index)))
        .collect()
}

/// Whether a CurseForge search should ask for the page after the one that
/// just arrived: not once the limit is reached, not when the page came back
/// shorter than it was asked for (the last page), and not when the total
/// the server reports is already in hand — a query with a handful of hits
/// costs one request, not two.
fn curseforge_more_pages(
    limit: usize,
    reported_total: usize,
    fetched: usize,
    last_page_len: usize,
    last_page_size: usize,
) -> bool {
    fetched < limit
        && last_page_len >= last_page_size
        && !(reported_total > 0 && fetched >= reported_total)
}

/// The live answer from CurseForge search pages in the order they were
/// fetched: every page's projects with each id kept once, at most `limit`
/// of them, and the total the first page reports (the parsed count when it
/// reports none).
fn merge_curseforge_pages(
    pages: &[Value],
    kind: CatalogKind,
    limit: usize,
) -> (Vec<CatalogItem>, usize) {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for page in pages {
        for item in parse_curseforge(page, kind) {
            if seen.insert(item.id.clone()) {
                items.push(item);
            }
        }
    }
    items.truncate(limit);
    let total = pages
        .first()
        .map_or(0, |first| live_search_total(first, items.len()));
    (items, total)
}

fn run_modrinth(kind: CatalogKind) -> Result<FetchOutcome, String> {
    let (file, project_type) = match kind {
        CatalogKind::Mod => (MODRINTH_MOD_FILE, "mod"),
        CatalogKind::Modpack => (MODRINTH_MODPACKS_FILE, "modpack"),
        CatalogKind::Shader => (MODRINTH_SHADERS_FILE, "shader"),
        CatalogKind::ResourcePack => (MODRINTH_RESOURCE_PACKS_FILE, "resourcepack"),
        CatalogKind::DataPack => (MODRINTH_DATA_PACKS_FILE, "datapack"),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let value = rt.block_on(async {
        let client = client().map_err(|e| e.to_string())?;
        get_json(
            &client,
            "https://api.modrinth.com/v2/search",
            &[
                ("limit", "100".to_string()),
                ("index", "downloads".to_string()),
                ("facets", format!("[[\"project_type:{project_type}\"]]")),
            ],
        )
        .await
    })?;
    write_json(file, &value).map_err(|e| e.to_string())?;
    let items = parse_modrinth(&value, kind);
    Ok(match kind {
        CatalogKind::Mod => FetchOutcome::ModrinthMods(items),
        CatalogKind::Modpack => FetchOutcome::ModrinthModpacks(items),
        CatalogKind::Shader => FetchOutcome::ModrinthShaders(items),
        CatalogKind::ResourcePack => FetchOutcome::ModrinthResourcePacks(items),
        CatalogKind::DataPack => FetchOutcome::ModrinthDataPacks(items),
    })
}

fn run_curseforge(kind: CatalogKind) -> Result<FetchOutcome, String> {
    let (file, class_id) = match kind {
        CatalogKind::Mod => (CURSEFORGE_MOD_FILE, "6"),
        CatalogKind::Modpack => (CURSEFORGE_MODPACK_FILE, "4471"),
        CatalogKind::Shader => (CURSEFORGE_SHADERS_FILE, "6552"),
        CatalogKind::ResourcePack => (CURSEFORGE_RESOURCE_PACKS_FILE, "12"),
        // CurseForge files Data Packs under classId 6945 (a category the
        // search endpoint also accepts as a classId).
        CatalogKind::DataPack => (CURSEFORGE_DATA_PACKS_FILE, "6945"),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let value = rt.block_on(async {
        let client = client().map_err(|e| e.to_string())?;
        get_json(
            &client,
            // The mirror moved: /v1/cf/... now answers with an
            // https→http→https redirect bounce — the canonical /v1/...
            // path responds directly.
            "https://api.curse.tools/v1/mods/search",
            &[
                ("gameId", "432".to_string()),
                ("classId", class_id.to_string()),
                ("sortField", "2".to_string()),
                ("sortOrder", "desc".to_string()),
                ("pageSize", "50".to_string()),
            ],
        )
        .await
    })?;
    write_json(file, &value).map_err(|e| e.to_string())?;
    let items = parse_curseforge(&value, kind);
    Ok(match kind {
        CatalogKind::Mod => FetchOutcome::CurseForgeMods(items),
        CatalogKind::Modpack => FetchOutcome::CurseForgeModpacks(items),
        CatalogKind::Shader => FetchOutcome::CurseForgeShaders(items),
        CatalogKind::ResourcePack => FetchOutcome::CurseForgeResourcePacks(items),
        CatalogKind::DataPack => FetchOutcome::CurseForgeDataPacks(items),
    })
}

/// Fetch FTB's index — every pack page — and keep it as one cache file.
/// The API has no search, so this one job is the whole source: Discover
/// reads the cache it writes. A pack page that fails is skipped inside the
/// fetch (see `java::ftb::fetch_ftb_index`); a pack list that never
/// arrives, a run that outlives its 90 s, or a cache that cannot be
/// written fails the job.
fn run_ftb_modpacks() -> Result<FetchOutcome, String> {
    // One build at a time: a first search may be building the same index.
    let _build = super::ftb::lock_index_build();
    // A fresh cache is the index. The startup job runs at every launch,
    // and asking modpacks.ch for its ninety pages each time would be a
    // day's worth of requests per start; an explicit "Fetch again" asks
    // anyway.
    if !super::ftb::take_refresh_request() {
        if let Some(pages) = super::ftb::fresh_ftb_index() {
            return Ok(FetchOutcome::FtbModpacks(super::ftb::parse_ftb_packs(&pages)));
        }
    }
    let pages = super::ftb::fetch_ftb_index().map_err(|e| e.to_string())?;
    super::ftb::write_ftb_index(&pages).map_err(|e| e.to_string())?;
    let items = super::ftb::parse_ftb_packs(&pages);
    Ok(FetchOutcome::FtbModpacks(items))
}

/// Fetch ATLauncher's pack list — the one request the source is — and
/// keep it as one cache file, like FTB's index job.
fn run_atl_modpacks() -> Result<FetchOutcome, String> {
    // One build at a time: a first search may be building the same list.
    let _build = super::atlauncher::lock_index_build();
    if !super::atlauncher::take_refresh_request() {
        if let Some(pages) = super::atlauncher::fresh_atl_index() {
            return Ok(FetchOutcome::AtlModpacks(super::atlauncher::parse_atl_packs(&pages)));
        }
    }
    let value = super::atlauncher::fetch_atl_index().map_err(|e| e.to_string())?;
    super::atlauncher::write_atl_index(&value).map_err(|e| e.to_string())?;
    let items = super::atlauncher::parse_atl_packs(&value);
    Ok(FetchOutcome::AtlModpacks(items))
}

/// Fetch Technic's featured list off the official Solder. A Solder that
/// does not answer fails the job (the tab's search still works).
fn run_technic_modpacks() -> Result<FetchOutcome, String> {
    let pages = super::technic::fetch_technic_index().map_err(|e| e.to_string())?;
    super::technic::write_technic_index(&pages).map_err(|e| e.to_string())?;
    let items = super::technic::parse_technic_packs(&pages);
    Ok(FetchOutcome::TechnicModpacks(items))
}

/// Run one fetch job on the calling worker thread and send it to the UI.
pub fn run_job(job: FetchJob) -> Result<FetchOutcome, String> {
    match job {
        FetchJob::Minecraft => run_minecraft(),
        FetchJob::ModrinthMods => run_modrinth(CatalogKind::Mod),
        FetchJob::ModrinthModpacks => run_modrinth(CatalogKind::Modpack),
        FetchJob::CurseForgeMods => run_curseforge(CatalogKind::Mod),
        FetchJob::CurseForgeModpacks => run_curseforge(CatalogKind::Modpack),
        FetchJob::ModrinthShaders => run_modrinth(CatalogKind::Shader),
        FetchJob::CurseForgeShaders => run_curseforge(CatalogKind::Shader),
        FetchJob::ModrinthResourcePacks => run_modrinth(CatalogKind::ResourcePack),
        FetchJob::CurseForgeResourcePacks => run_curseforge(CatalogKind::ResourcePack),
        FetchJob::ModrinthDataPacks => run_modrinth(CatalogKind::DataPack),
        FetchJob::CurseForgeDataPacks => run_curseforge(CatalogKind::DataPack),
        FetchJob::LoaderVersions => run_loader_versions(),
        FetchJob::FtbModpacks => run_ftb_modpacks(),
        FetchJob::AtlModpacks => run_atl_modpacks(),
        FetchJob::TechnicModpacks => run_technic_modpacks(),
    }
}

fn run_loader_versions() -> Result<FetchOutcome, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        // The Forge metadata is a multi-MB XML — the download client, not
        // the 22 s JSON one (see download_client).
        let client = download_client().map_err(|e| e.to_string())?;
        let mut loaders = LoaderVersions::default();
        let mut errors: Vec<String> = Vec::new();

        match get_json(&client, "https://meta.fabricmc.net/v2/versions/loader", &[]).await {
            Ok(v) => {
                let _ = write_json(FABRIC_LOADER_FILE, &v);
                loaders.fabric = parse_loader_list(&v);
            }
            Err(e) => errors.push(format!("Fabric: {e}")),
        }
        match get_json(&client, "https://meta.quiltmc.org/v3/versions/loader", &[]).await {
            Ok(v) => {
                let _ = write_json(QUILT_LOADER_FILE, &v);
                loaders.quilt = parse_loader_list(&v);
            }
            Err(e) => errors.push(format!("Quilt: {e}")),
        }
        match get_json(
            &client,
            "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
            &[],
        )
        .await
        {
            Ok(v) => {
                let _ = write_json(NEOFORGE_FILE, &v);
                loaders.neoforge = parse_neoforge(&v);
            }
            Err(e) => errors.push(format!("NeoForge: {e}")),
        }
        // Forge publishes maven-metadata.xml, not JSON. The body is read as
        // raw bytes with retries: the maven host sometimes cuts the
        // connection mid-body, which `text()` surfaces as "error decoding
        // response body" and dropped the whole Forge loader list.
        let forge_url =
            "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
        let mut forge_xml: Option<String> = None;
        let mut forge_err = String::new();
        for attempt in 0..3 {
            let outcome = async {
                let resp = client
                    .get(forge_url)
                    .send()
                    .await
                    .and_then(|resp| resp.error_for_status())?;
                let body = resp.bytes().await?;
                Ok::<_, reqwest::Error>(String::from_utf8_lossy(&body).into_owned())
            }
            .await;
            match outcome {
                Ok(xml) => {
                    forge_xml = Some(xml);
                    break;
                }
                Err(e) => {
                    tracing::warn!("Forge metadata fetch failed (attempt {}): {e}", attempt + 1);
                    forge_err = e.to_string();
                    if attempt < 2 {
                        tokio::time::sleep(Duration::from_millis(400 * (attempt as u64 + 1))).await;
                    }
                }
            }
        }
        match forge_xml {
            Some(xml) => {
                if let Ok(path) = html_file(FORGE_METADATA_FILE) {
                    let _ = std::fs::write(&path, &xml);
                }
                loaders.forge = parse_forge_metadata(&xml);
            }
            None => errors.push(format!("Forge: {forge_err}")),
        }

        if loaders.is_empty() {
            return Err(errors.join("; "));
        }
        if !errors.is_empty() {
            tracing::warn!(
                "Loader version fetch partial failure: {}",
                errors.join("; ")
            );
        }
        Ok(FetchOutcome::LoaderVersions(loaders))
    })
}

/// Start every catalog fetch on background threads. Results arrive on `tx`.
pub fn spawn_all(tx: Sender<(FetchJob, Result<FetchOutcome, String>)>) {
    for job in FetchJob::ALL {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let result = run_job(job);
            if let Err(ref err) = result {
                tracing::warn!("Catalog fetch {:?} failed: {}", job, err);
            } else {
                tracing::info!("Catalog fetch {:?} completed", job);
            }
            let _ = tx.send((job, result));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn modrinth_live_search_hits_parse_into_catalog_items() {
        let value = json!({
            "hits": [{
                "project_id": "AANobbMI",
                "slug": "sodium",
                "title": "Sodium",
                "description": "Modern rendering engine",
                "author": "jellysquid3",
                "downloads": 120000000u64,
                "follows": 50000u64,
                "date_created": "2020-12-01T00:00:00Z",
                "date_modified": "2026-01-01T00:00:00Z",
                "icon_url": "https://cdn.modrinth.com/sodium.png",
                "categories": ["optimization"],
                "display_categories": ["Optimization"],
                "versions": ["1.21.1"],
                "project_type": "mod"
            }],
            "total_hits": 4321
        });
        let items = parse_modrinth(&value, CatalogKind::Mod);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.id, "AANobbMI");
        assert_eq!(item.title, "Sodium");
        assert_eq!(item.source, CatalogSource::Modrinth);
        assert_eq!(item.url, "https://modrinth.com/mod/sodium");
        assert_eq!(item.downloads, 120000000);
        assert_eq!(item.follows, 50000);
        assert_eq!(
            item.icon_url.as_deref(),
            Some("https://cdn.modrinth.com/sodium.png")
        );
        assert_eq!(live_search_total(&value, items.len()), 4321);
    }

    #[test]
    fn curseforge_live_search_payload_parses_and_reports_total() {
        let value = json!({
            "data": [{
                "id": 238222,
                "name": "Just Enough Items",
                "summary": "View Items and Recipes",
                "downloadCount": 9000000u64,
                "authors": [{ "name": "mezz" }],
                "categories": [{ "name": "Map and Information" }],
                "latestFilesIndexes": [{ "gameVersion": "1.20.1" }],
                "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/jei" },
                "logo": { "thumbnailUrl": "https://cdn/jei.png" }
            }],
            "pagination": { "totalCount": 987 }
        });
        let items = parse_curseforge(&value, CatalogKind::Mod);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "238222");
        assert_eq!(items[0].title, "Just Enough Items");
        assert_eq!(items[0].author, "mezz");
        assert_eq!(items[0].source, CatalogSource::CurseForge);
        assert_eq!(live_search_total(&value, items.len()), 987);
        // One page on its own is already the live search's answer.
        let (merged, total) =
            merge_curseforge_pages(std::slice::from_ref(&value), CatalogKind::Mod, 100);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "238222");
        assert_eq!(total, 987);
    }

    #[test]
    fn live_search_total_falls_back_to_parsed_count_and_never_drops_below_items() {
        assert_eq!(live_search_total(&json!({}), 7), 7);
        let modrinth = json!({ "hits": [], "total_hits": 2 });
        assert_eq!(live_search_total(&modrinth, 5).max(5), 5);
    }

    #[test]
    fn curseforge_search_pages_cover_the_limit_in_fifties() {
        assert_eq!(curseforge_search_pages(100), vec![(0, 50), (50, 50)]);
        assert_eq!(
            curseforge_search_pages(120),
            vec![(0, 50), (50, 50), (100, 20)]
        );
        assert_eq!(curseforge_search_pages(37), vec![(0, 37)]);
        assert_eq!(curseforge_search_pages(50), vec![(0, 50)]);
        assert_eq!(curseforge_search_pages(51), vec![(0, 50), (50, 1)]);
        assert!(curseforge_search_pages(0).is_empty());
        // Every page stays within what the mirror serves, and together
        // they cover exactly the limit, in order from the first result.
        for limit in [1, 49, 50, 51, 100, 120, 1000] {
            let pages = curseforge_search_pages(limit);
            assert!(
                pages.iter().all(|&(_, size)| size >= 1 && size <= 50),
                "{limit}"
            );
            assert_eq!(
                pages.iter().map(|&(_, size)| size).sum::<usize>(),
                limit,
                "{limit}"
            );
            assert_eq!(pages.first().map(|&(index, _)| index), Some(0), "{limit}");
            assert!(
                pages.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "{limit}"
            );
        }
    }

    #[test]
    fn a_curseforge_search_stops_at_the_page_it_needs() {
        // A full page under the limit: ask for the next one.
        assert!(curseforge_more_pages(100, 646, 50, 50, 50));
        // The limit is reached.
        assert!(!curseforge_more_pages(100, 646, 100, 50, 50));
        // The total the server reported is already in hand.
        assert!(!curseforge_more_pages(100, 40, 40, 40, 50));
        // The page came back short: there is no next page.
        assert!(!curseforge_more_pages(100, 0, 12, 12, 50));
        // A server that reports no total still stops on a short page.
        assert!(!curseforge_more_pages(100, 0, 0, 0, 50));
    }

    #[test]
    fn curseforge_pages_merge_in_order_with_each_id_once_and_the_first_pages_total() {
        let page = |ids: &[u64], total: u64| {
            json!({
                "data": ids
                    .iter()
                    .map(|id| json!({ "id": id, "name": format!("Project {id}") }))
                    .collect::<Vec<_>>(),
                "pagination": {
                    "index": 0, "pageSize": 50, "resultCount": ids.len(), "totalCount": total
                }
            })
        };
        // The second page repeats one project of the first: the order of
        // the pages is kept and the repeat is dropped.
        let first = page(&[1, 2, 3], 646);
        let second = page(&[3, 4, 5], 646);
        let (items, total) = merge_curseforge_pages(&[first, second], CatalogKind::Shader, 100);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3", "4", "5"]);
        assert_eq!(total, 646);
        assert!(items.iter().all(
            |item| item.source == CatalogSource::CurseForge && item.kind == CatalogKind::Shader
        ));
        // At most `limit` of them.
        let (items, _) = merge_curseforge_pages(
            &[page(&[1, 2, 3], 5), page(&[4, 5], 5)],
            CatalogKind::Mod,
            4,
        );
        assert_eq!(items.len(), 4);
        // A first page that reports no total falls back to the parsed count.
        let bare = json!({ "data": [{ "id": 1, "name": "A" }, { "id": 2, "name": "B" }] });
        let (items, total) = merge_curseforge_pages(&[bare, page(&[3], 9)], CatalogKind::Mod, 100);
        assert_eq!((items.len(), total), (3, 3));
        // No page asked for, nothing reported.
        let (items, total) = merge_curseforge_pages(&[], CatalogKind::Mod, 100);
        assert!(items.is_empty());
        assert_eq!(total, 0);
    }

    #[test]
    fn status_reason_keeps_the_mirrors_reason_for_its_400() {
        // The body the mirror answers a page of a hundred with — it also
        // carries a generic title, which the field's own reason replaces.
        let body = concat!(
            r#"{"errors":{"PageSize":["The field PageSize must be between 1 and 50."]},"#,
            r#""type":"https://tools.ietf.org/html/rfc9110#section-15.5.1","#,
            r#""title":"One or more validation errors occurred.","status":400,"traceId":"00-8"}"#
        );
        assert_eq!(
            status_reason(body.as_bytes()).as_deref(),
            Some("PageSize: The field PageSize must be between 1 and 50.")
        );
        // The whole error line, as get_json reports it — and the bare
        // status when the body says nothing (an HTML interstitial here).
        assert_eq!(
            http_error(reqwest::StatusCode::BAD_REQUEST, body.as_bytes()),
            "HTTP 400 Bad Request — PageSize: The field PageSize must be between 1 and 50."
        );
        assert_eq!(
            http_error(reqwest::StatusCode::NOT_FOUND, b"<html>Not Found</html>"),
            "HTTP 404 Not Found"
        );
    }

    #[test]
    fn status_reason_joins_several_fields_and_falls_back_to_title_or_message() {
        let several = concat!(
            r#"{"errors":{"PageSize":["The field PageSize must be between 1 and 50."],"#,
            r#""index":["The value must be 0 or more.","The value must be 10000 or less."]}}"#
        );
        assert_eq!(
            status_reason(several.as_bytes()).as_deref(),
            Some(
                "PageSize: The field PageSize must be between 1 and 50.; \
                 index: The value must be 0 or more.; index: The value must be 10000 or less."
            )
        );
        assert_eq!(
            status_reason(br#"{"title":"Not Found"}"#).as_deref(),
            Some("Not Found")
        );
        assert_eq!(
            status_reason(br#"{"message":"Too many requests"}"#).as_deref(),
            Some("Too many requests")
        );
        // Both present: the title names the document, the errors name the cause.
        assert_eq!(
            status_reason(
                br#"{"title":"One or more validation errors occurred.","errors":{"a":["b"]}}"#
            )
            .as_deref(),
            Some("a: b")
        );
    }

    #[test]
    fn status_reason_is_none_without_a_readable_body() {
        // A Cloudflare interstitial, an empty body, JSON without a reason,
        // and an errors object whose messages are not strings.
        assert_eq!(
            status_reason(b"<html><title>Just a moment...</title></html>"),
            None
        );
        assert_eq!(status_reason(b""), None);
        assert_eq!(status_reason(br#"{"status":400}"#), None);
        assert_eq!(
            status_reason(br#"{"errors":{"PageSize":[7]},"title":" "}"#),
            None
        );
        assert_eq!(status_reason(br#"{"errors":"nope"}"#), None);
        assert_eq!(status_reason(br#"[1,2,3]"#), None);
    }

    #[test]
    fn a_4xx_is_final_unless_it_asks_again() {
        use reqwest::StatusCode;
        // Verdicts on the request: returned at once, not asked three times.
        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
            StatusCode::CONFLICT,
            StatusCode::UNPROCESSABLE_ENTITY,
        ] {
            assert!(!retryable_status(status), "{status}");
        }
        // "Ask again" and the server's own trouble keep the retries.
        for status in [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
            StatusCode::HTTP_VERSION_NOT_SUPPORTED,
        ] {
            assert!(retryable_status(status), "{status}");
        }
    }
}

/// The Java major a game version wants, from the cached manifest entry's
/// `javaVersion.majorVersion` (the manifest's versions list carries it
/// when the package has been fetched; without a cached package the
/// heuristic below applies: 26.x → 25, 1.20.5+ → 21, 1.18–1.20.4 → 17,
/// 1.17 → 16, older → 8).
pub fn java_major_for_version(version: &str) -> Option<u32> {
    // Heuristic from the version id first (works without network).
    let parts: Vec<&str> = version.split('.').collect();
    if let (Some(major), Some(minor)) = (parts.first(), parts.get(1)) {
        if let (Ok(major), Ok(minor)) = (major.parse::<u32>(), minor.parse::<u32>()) {
            if major == 1 {
                let patch = parts
                    .get(2)
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0);
                // 1.20.5+ (and every 1.21+ release) requires Java 21.
                if minor > 20 || (minor == 20 && patch >= 5) {
                    return Some(21);
                }
                if minor >= 18 {
                    return Some(17);
                }
                if minor == 17 {
                    return Some(16);
                }
                return Some(8);
            }
        }
    }
    // "26.4.1"-style ids count years, not Java versions: every 26.x
    // version file asks for Java 25.
    version
        .split('.')
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .map(|year| if year >= 26 { 25 } else { 17 })
}

#[cfg(test)]
mod java_major_tests {
    use super::java_major_for_version;

    #[test]
    fn modern_versions_map_to_their_java_major() {
        assert_eq!(java_major_for_version("1.20.4"), Some(17));
        assert_eq!(java_major_for_version("1.20.5"), Some(21));
        assert_eq!(java_major_for_version("1.20.6"), Some(21));
        assert_eq!(java_major_for_version("1.21"), Some(21));
        assert_eq!(java_major_for_version("1.21.4"), Some(21));
        assert_eq!(java_major_for_version("1.21.0"), Some(21));
        assert_eq!(java_major_for_version("1.18.2"), Some(17));
        assert_eq!(java_major_for_version("1.16.5"), Some(8));
        assert_eq!(java_major_for_version("1.17.1"), Some(16));
        assert_eq!(java_major_for_version("1.8.9"), Some(8));
        // The 26.x numbering is the year, not the Java version: Mojang's
        // version files ask for Java 25.
        for version in ["26.1", "26.4", "26.4.1", "26.4-rc-1", "26.4-snapshot-2"] {
            assert_eq!(java_major_for_version(version), Some(25), "{version}");
        }
    }
}
