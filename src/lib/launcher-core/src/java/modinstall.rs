//! Installing catalog content (mods — and later shaders) into instances:
//! fetching a project's installable files from its provider (Modrinth or
//! CurseForge through the curse.tools mirror), matching them against
//! instances by loader + game version, and downloading the chosen file
//! into the instance's `minecraft/mods` folder.

use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::java::catalog::{http_download_client, CatalogKind, CatalogSource};
use crate::java::ftb::{
    ftb_pack_url_api, ftb_version_url_api, parse_ftb_versions, FTB_PACK_EXTENSION,
};
use crate::java::instances::InstanceConfig;
use crate::rust::release::fetch::unless_cancelled;
use serde::{Deserialize, Serialize};

/// The instance-side loader labels (match `InstanceConfig::loader`).
pub const INSTANCE_LOADERS: [&str; 5] = ["Vanilla", "Fabric", "Quilt", "NeoForge", "Forge"];

/// One installable file a provider offers for a project.
#[derive(Clone, Debug)]
pub struct ModFile {
    /// Display label (Modrinth `name`, CurseForge `displayName`).
    pub label: String,
    pub filename: String,
    pub url: String,
    pub size: u64,
    pub game_versions: Vec<String>,
    /// Instance-style loader labels ("Fabric", "Quilt", …).
    pub loaders: Vec<String>,
    pub date_published: String,
    pub downloads: u64,
}

/// A project's installable files plus the distinct game versions and
/// loaders they cover (the mod page's pickers).
#[derive(Clone, Debug, Default)]
pub struct ModFiles {
    /// All files, newest first.
    pub files: Vec<ModFile>,
    /// Distinct game versions in encounter (newest-file-first) order.
    pub game_versions: Vec<String>,
    /// Distinct instance-style loader labels.
    pub loaders: Vec<String>,
}

impl ModFiles {
    /// The files matching a game version + loader (the Install flow's
    /// candidate list), newest first. Content with no loader tags at all
    /// (shader packs: their "loaders" are renderer names like iris /
    /// optifine) matches every loader.
    pub fn matching(&self, game_version: &str, loader: &str) -> Vec<&ModFile> {
        self.files
            .iter()
            .filter(|f| {
                f.game_versions.iter().any(|v| v == game_version)
                    && (self.loaders.is_empty()
                        || loader.is_empty()
                        || loader == "Any"
                        || f.loaders.iter().any(|l| l == loader))
            })
            .collect()
    }
}

/// Normalize a provider loader tag to the instance label ("fabric" →
/// "Fabric"); None for non-loaders ("minecraft", "datapack", …).
fn normalize_loader(tag: &str) -> Option<String> {
    let lower = tag.trim().to_ascii_lowercase();
    let label = match lower.as_str() {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "neoforge" => "NeoForge",
        "forge" => "Forge",
        _ => return None,
    };
    Some(label.to_string())
}

async fn get_json(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let response = client.get(url).send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    response
        .json::<Value>()
        .await
        .map_err(|e| format!("invalid JSON: {e}"))
}

/// Fetch a project's installable files from its provider. Blocking —
/// runs on a current-thread runtime (the crate's standard pattern).
pub fn fetch_mod_files_blocking(
    source: CatalogSource,
    project_id: &str,
) -> Result<ModFiles, String> {
    let id = project_id.trim();
    if id.is_empty() {
        return Err("The project has no id.".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        // A mod's file list can be hundreds of KB — the download client,
        // so a slow link cannot trip the 22 s whole-request cap.
        let client = http_download_client().map_err(|e| e.to_string())?;
        match source {
            CatalogSource::Modrinth => {
                let url =
                    format!("https://api.modrinth.com/v2/project/{id}/version");
                Ok(parse_modrinth_versions(&get_json(&client, &url).await?))
            }
            CatalogSource::CurseForge => {
                // The mirror moved: /v1/cf/... now answers with an
                // https→http→https redirect bounce — the canonical /v1/...
                // path responds directly.
                let url = format!("https://api.curse.tools/v1/mods/{id}/files?pageSize=100");
                Ok(parse_curseforge_files(&get_json(&client, &url).await?))
            }
            // An FTB pack's versions ride on its own page (java::ftb), one
            // file per version: the version's manifest, kept as a .ftbpack
            // pointer at the manifest's own URL.
            CatalogSource::Ftb => {
                let pack_id = id
                    .parse::<u64>()
                    .map_err(|_| format!("The FTB pack's id \"{id}\" is not a number."))?;
                let page = get_json(&client, &ftb_pack_url_api(pack_id)).await?;
                Ok(parse_ftb_pack_files(&page, pack_id))
            }
            // An ATLauncher pack's versions ride on its cached pack page
            // (java::atlauncher): one file per version, the version's
            // Configs.json kept as an .atlpack pointer (sealed after the
            // download — the file the page names is the raw document).
            CatalogSource::AtLauncher => {
                let versions = super::atlauncher::cached_pack_versions(id)
                    .ok_or_else(|| {
                        format!("The ATLauncher pack \"{id}\" is not in the pack list.")
                    })?;
                let mut files = ModFiles::default();
                let mut game_versions: Vec<String> = Vec::new();
                for (version, minecraft) in versions {
                    files.files.push(ModFile {
                        label: version.clone(),
                        filename: format!("{id}-{version}.atlpack"),
                        url: super::atlauncher::atl_configs_url(id, &version),
                        size: 0,
                        game_versions: (!minecraft.is_empty())
                            .then(|| vec![minecraft.clone()])
                            .unwrap_or_default(),
                        loaders: Vec::new(),
                        date_published: String::new(),
                        downloads: 0,
                    });
                    if !minecraft.is_empty() && !game_versions.contains(&minecraft) {
                        game_versions.push(minecraft);
                    }
                }
                files.game_versions = game_versions;
                Ok(files)
            }
            // A Technic pack is one zip: the pack's page names it (and the
            // version it is). A Solder pack has no single zip — the page
            // is refused with a reason.
            CatalogSource::Technic => {
                let page = get_json(
                    &client,
                    &format!("https://api.technicpack.net/modpack/{id}?build=402"),
                )
                .await?;
                let mut files = ModFiles::default();
                let Some(item) = super::technic::parse_technic_pack(&page) else {
                    return Err(format!("The Technic pack \"{id}\" could not be read."));
                };
                let Some(url) = super::technic::technic_zip_url(&page) else {
                    return Err(format!(
                        "\"{}\" is a Solder pack — it assembles itself on its own \
                         server and cannot be downloaded as one file.",
                        item.title
                    ));
                };
                let game_version = item.versions.first().cloned().unwrap_or_default();
                let label = format!(
                    "{}",
                    page.get("modpack")
                        .and_then(|m| m.get("version"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("current")
                );
                files.files.push(ModFile {
                    label,
                    filename: format!("{}.zip", item.id),
                    url,
                    size: 0,
                    game_versions: (!game_version.is_empty())
                        .then(|| vec![game_version.clone()])
                        .unwrap_or_default(),
                    loaders: Vec::new(),
                    date_published: String::new(),
                    downloads: item.downloads,
                });
                files.game_versions = (!game_version.is_empty())
                    .then(|| vec![game_version])
                    .unwrap_or_default();
                files.loaders = Vec::new();
                Ok(files)
            }
        }
    })
}

/// Modrinth `GET /v2/project/{id}/version` — newest first already.
fn parse_modrinth_versions(value: &Value) -> ModFiles {
    let mut out = ModFiles::default();
    let Some(list) = value.as_array() else {
        return out;
    };
    for entry in list {
        let files = entry.get("files").and_then(|f| f.as_array());
        let Some(file) = files
            .and_then(|files| {
                files
                    .iter()
                    .find(|f| f.get("primary").and_then(|p| p.as_bool()).unwrap_or(false))
                    .or_else(|| files.first())
            })
            .filter(|f| !f.get("url").and_then(|u| u.as_str()).unwrap_or("").is_empty())
        else {
            continue;
        };
        let loaders: Vec<String> = entry
            .get("loaders")
            .and_then(|l| l.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str())
                    .filter_map(normalize_loader)
                    .collect()
            })
            .unwrap_or_default();
        let label = {
            let name = str_field(entry, "name");
            let number = str_field(entry, "version_number");
            if name.is_empty() {
                number
            } else if number.is_empty() || name == number {
                name
            } else {
                format!("{name} ({number})")
            }
        };
        out.files.push(ModFile {
            label,
            filename: str_field(file, "filename"),
            url: str_field(file, "url"),
            size: u64_field(file, "size"),
            game_versions: string_list(entry.get("game_versions")),
            loaders,
            date_published: str_field(entry, "date_published"),
            downloads: u64_field(entry, "downloads"),
        });
    }
    finish_mod_files(out)
}

/// CurseForge `GET /v1/cf/mods/{id}/files` — loader names ride inside
/// each file's `gameVersions` array; downloadUrl is absent on files the
/// author disallowed distribution for.
fn parse_curseforge_files(value: &Value) -> ModFiles {
    let mut out = ModFiles::default();
    let Some(list) = value.get("data").and_then(|d| d.as_array()) else {
        return out;
    };
    for entry in list {
        let url = str_field(entry, "downloadUrl");
        if url.is_empty() {
            continue;
        }
        let raw_versions = string_list(entry.get("gameVersions"));
        let (game_versions, loaders): (Vec<String>, Vec<String>) = raw_versions
            .into_iter()
            .partition(|tag| normalize_loader(tag).is_none());
        out.files.push(ModFile {
            label: {
                let display = str_field(entry, "displayName");
                if display.is_empty() {
                    str_field(entry, "fileName")
                } else {
                    display
                }
            },
            filename: str_field(entry, "fileName"),
            url,
            size: u64_field(entry, "fileLength"),
            game_versions,
            loaders: loaders
                .into_iter()
                .filter_map(|tag| normalize_loader(&tag))
                .collect(),
            date_published: str_field(entry, "fileDate"),
            downloads: 0,
        });
    }
    // The API honours pageSize but has no explicit sort; keep the
    // provider order (newest first).
    finish_mod_files(out)
}

/// An FTB pack page's `versions` array — newest first already
/// (`parse_ftb_versions`). A version's installable "file" is its manifest,
/// kept as a `.ftbpack` pointer at the manifest's own URL; its targets
/// name the one game version and the one loader it runs on.
fn parse_ftb_pack_files(page: &Value, pack_id: u64) -> ModFiles {
    let mut out = ModFiles::default();
    for version in parse_ftb_versions(page) {
        let targets = &version.targets;
        let game_version = (!targets.game_version.is_empty()).then(|| targets.game_version.clone());
        let loader_label = targets.loader_label();
        let loader = (!loader_label.is_empty()).then(|| loader_label.to_string());
        out.files.push(ModFile {
            label: version.name.clone(),
            filename: format!("{pack_id}-{}.{FTB_PACK_EXTENSION}", version.name),
            url: ftb_version_url_api(pack_id, version.id),
            // The pointer is a few KB; the files it lists are not counted.
            size: 0,
            game_versions: game_version.into_iter().collect(),
            loaders: loader.into_iter().collect(),
            date_published: epoch_seconds_rfc3339(version.updated),
            downloads: 0,
        });
    }
    finish_mod_files(out)
}

/// modpacks.ch writes a version's `updated` in epoch seconds; the pickers
/// read RFC-3339, as the other two sources publish. Zero is the API's
/// "not said", and an empty date is what the picker shows as none.
fn epoch_seconds_rfc3339(seconds: u64) -> String {
    let Ok(seconds) = i64::try_from(seconds) else {
        return String::new();
    };
    if seconds == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

/// Distinct the pickers' option lists off the files.
fn finish_mod_files(mut files: ModFiles) -> ModFiles {
    let mut game_versions = Vec::new();
    let mut loaders = Vec::new();
    for file in &files.files {
        for version in &file.game_versions {
            if !game_versions.contains(version) {
                game_versions.push(version.clone());
            }
        }
        for loader in &file.loaders {
            if !loaders.contains(loader) {
                loaders.push(loader.clone());
            }
        }
    }
    // The loaders pick in instance-label order (Vanilla never applies to
    // provider content; the rest keep the canonical order). Shader packs
    // keep their renderer tags out of the pickers entirely — an empty
    // loader list means "any".
    loaders.sort_by_key(|l| {
        INSTANCE_LOADERS
            .iter()
            .position(|c| c == l)
            .unwrap_or(usize::MAX)
    });
    files.game_versions = game_versions;
    files.loaders = loaders;
    files
}

/// True when an instance can run the picked file: same game version and
/// same loader. A `fabric 1.21` file must not list Vanilla or 1.20
/// instances — and a Vanilla instance never takes a mod.
pub fn instance_supports_file(cfg: &InstanceConfig, game_version: &str, loader: &str) -> bool {
    if loader.is_empty() || game_version.is_empty() {
        return false;
    }
    cfg.loader == loader && cfg.game_version == game_version
}

/// The content-page matcher: mods require the same loader + game
/// version; shader / resource packs only need the game version (any
/// loader can run them).
pub fn instance_supports_content(
    cfg: &InstanceConfig,
    game_version: &str,
    loader: &str,
    require_loader: bool,
) -> bool {
    if game_version.is_empty() {
        return false;
    }
    if cfg.game_version != game_version {
        return false;
    }
    !require_loader || cfg.loader == loader
}

/// Download a mod file into an instance's `minecraft/mods` folder,
/// streaming through a `.part` file so a partial download never
/// masquerades as a usable jar. Blocking — background executor only.
pub fn download_mod_into_instance_blocking(
    instance_dir: &Path,
    kind: CatalogKind,
    file: &ModFile,
) -> Result<PathBuf> {
    let dir = instance_dir.join("minecraft").join(kind.install_folder());
    download_into_folder_blocking(&dir, file, &AtomicBool::new(false))
}

/// [`download_mod_into_instance_blocking`] into any content folder; setting
/// `cancel` stops it.
pub fn download_into_folder_blocking(
    dir: &Path,
    file: &ModFile,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let filename = file
        .filename
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_string();
    anyhow::ensure!(!filename.is_empty(), "the file has no name");
    anyhow::ensure!(!filename.contains(".."), "invalid file name");

    std::fs::create_dir_all(dir)?;
    let dest = dir.join(&filename);
    download_unless_cancelled_blocking(&file.url, &dest, cancel)?;
    Ok(dest)
}

/// Stream `url` to `dest` via a temp sibling, then atomically rename.
pub fn download_to_blocking(url: &str, dest: &Path) -> Result<()> {
    download_unless_cancelled_blocking(url, dest, &AtomicBool::new(false))
}

fn download_unless_cancelled_blocking(url: &str, dest: &Path, cancel: &AtomicBool) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building download runtime")?;
    let download = async {
        // Mod files are multi-MB downloads — the download client (connect
        // + stall timeouts), so a slow link keeps downloading instead of
        // tripping a whole-request cap.
        let client = http_download_client().map_err(|e| anyhow!(e))?;
        let response = client
            .get(url)
            .timeout(std::time::Duration::from_secs(180))
            .send()
            .await
            .with_context(|| format!("requesting {url}"))?;
        let status = response.status();
        anyhow::ensure!(status.is_success(), "download failed: HTTP {status}");
        let bytes = response
            .bytes()
            .await
            .with_context(|| "reading the file body")?;
        let tmp = dest.with_extension("part");
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&tmp, &bytes)
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, dest)
            .with_context(|| format!("saving {}", dest.display()))?;
        Ok(())
    };
    rt.block_on(unless_cancelled(download, cancel))?
}

// ─── The installed-mods origin registry (update checks) ─────────────────────

/// Where an installed content file came from (the update check queries
/// the same provider for a newer file).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InstalledOrigin {
    /// "modrinth" / "curseforge".
    pub source: String,
    pub project_id: String,
    /// The installed version's label (what the provider calls it).
    pub label: String,
    pub game_version: String,
    pub loader: String,
}

fn origins_path(instance_dir: &Path) -> PathBuf {
    instance_dir
        .join("minecraft")
        .join("fola-mods.json")
}

/// Record (or replace) one file's origin after an install.
pub fn record_origin_blocking(
    instance_dir: &Path,
    filename: &str,
    origin: &InstalledOrigin,
) -> Result<()> {
    let path = origins_path(instance_dir);
    let mut map: std::collections::BTreeMap<String, InstalledOrigin> =
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
    map.insert(filename.to_string(), origin.clone());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&map)?)?;
    Ok(())
}

/// Drop one file's origin (a deleted mod cleans itself up).
pub fn remove_origin_blocking(instance_dir: &Path, filename: &str) -> Result<()> {
    let path = origins_path(instance_dir);
    let mut map: std::collections::BTreeMap<String, InstalledOrigin> =
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
    map.remove(filename);
    std::fs::write(&path, serde_json::to_string_pretty(&map)?)?;
    Ok(())
}

/// [`remove_origin_blocking`], leaving an instance without tracked files as
/// it is.
pub(crate) fn forget_origin_blocking(instance_dir: &Path, filename: &str) -> Result<()> {
    match origins_path(instance_dir).is_file() {
        true => remove_origin_blocking(instance_dir, filename),
        false => Ok(()),
    }
}

/// Load every tracked origin (filename → where it came from).
pub fn load_origins_blocking(instance_dir: &Path) -> Vec<(String, InstalledOrigin)> {
    let path = origins_path(instance_dir);
    let map: std::collections::BTreeMap<String, InstalledOrigin> =
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
    map.into_iter().collect()
}

fn str_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn u64_field(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(|v| v.as_u64()).unwrap_or(0)
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modrinth_versions_parse_into_pickers() {
        let raw = serde_json::json!([
            {
                "name": "Sodium 0.6",
                "version_number": "0.6.0",
                "game_versions": ["1.21.4", "1.21.3"],
                "loaders": ["fabric", "quilt", "minecraft"],
                "date_published": "2026-01-02T00:00:00Z",
                "downloads": 10,
                "files": [
                    { "url": "https://x/sodium-0.6.0+mc1.21.4.jar",
                      "filename": "sodium-0.6.0+mc1.21.4.jar",
                      "primary": true, "size": 1234 }
                ]
            },
            {
                "name": "Old",
                "version_number": "0.5.0",
                "game_versions": ["1.20.1"],
                "loaders": ["fabric"],
                "date_published": "2025-01-02T00:00:00Z",
                "downloads": 5,
                "files": [
                    { "url": "https://x/old.jar", "filename": "old.jar",
                      "primary": false, "size": 99 }
                ]
            }
        ]);
        let files = parse_modrinth_versions(&raw);
        assert_eq!(files.files.len(), 2);
        assert_eq!(files.game_versions, vec!["1.21.4", "1.21.3", "1.20.1"]);
        // "minecraft" is not a loader; the rest normalize + sort.
        assert_eq!(files.loaders, vec!["Fabric", "Quilt"]);

        let matched = files.matching("1.21.4", "Fabric");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].filename, "sodium-0.6.0+mc1.21.4.jar");
        assert!(files.matching("1.20.1", "Fabric")[0].filename == "old.jar");
        assert!(files.matching("1.21.4", "Forge").is_empty());
    }

    #[test]
    fn curseforge_files_split_loaders_out_of_game_versions() {
        let raw = serde_json::json!({
            "data": [
                {
                    "displayName": "JEI 19.2 for 1.21.4",
                    "fileName": "jei-1.21.4-19.2.jar",
                    "downloadUrl": "https://x/jei.jar",
                    "fileLength": 1000,
                    "fileDate": "2026-02-03T00:00:00Z",
                    "gameVersions": ["1.21.4", "NeoForge", "Java 21"]
                },
                {
                    "displayName": "No distribution",
                    "fileName": "no.jar",
                    "downloadUrl": "",
                    "gameVersions": ["1.21.4", "Forge"]
                }
            ]
        });
        let files = parse_curseforge_files(&raw);
        // The empty-downloadUrl entry is skipped entirely.
        assert_eq!(files.files.len(), 1);
        assert_eq!(files.game_versions, vec!["1.21.4", "Java 21"]);
        assert_eq!(files.loaders, vec!["NeoForge"]);
        assert_eq!(files.files[0].label, "JEI 19.2 for 1.21.4");
    }

    const FTB_PACK: &str = include_str!("../../tests/fixtures/ftb/pack-126.json");
    const FTB_FORGE_PACK: &str = include_str!("../../tests/fixtures/ftb/pack-forge-122.json");

    #[test]
    fn ftb_versions_become_pointer_files_newest_first() {
        let page: Value = serde_json::from_str(FTB_PACK).unwrap();
        let files = parse_ftb_pack_files(&page, 126);
        assert_eq!(files.files.len(), 8);
        let newest = &files.files[0];
        assert_eq!(newest.label, "1.4.1");
        assert_eq!(newest.filename, "126-1.4.1.ftbpack");
        assert_eq!(
            newest.url,
            "https://api.modpacks.ch/public/modpack/126/12599"
        );
        assert_eq!(newest.size, 0);
        assert_eq!(newest.downloads, 0);
        // The version's targets name the game and the loader.
        assert_eq!(newest.game_versions, ["1.21.1"]);
        assert_eq!(newest.loaders, ["NeoForge"]);
        assert_eq!(newest.date_published, "2024-11-08T22:54:23+00:00");
        // Oldest last, and its URL is its own manifest's.
        let oldest = &files.files[7];
        assert_eq!(oldest.label, "1.0.0");
        assert_eq!(oldest.filename, "126-1.0.0.ftbpack");
        assert_eq!(
            oldest.url,
            "https://api.modpacks.ch/public/modpack/126/12482"
        );
        assert_eq!(oldest.date_published, "2024-09-14T19:53:14+00:00");
        // Every version of this pack is the same game and loader, so the
        // pickers offer one of each.
        assert_eq!(files.game_versions, ["1.21.1"]);
        assert_eq!(files.loaders, ["NeoForge"]);
        assert_eq!(files.matching("1.21.1", "NeoForge").len(), 8);
        assert!(files.matching("1.20.1", "Forge").is_empty());
    }

    #[test]
    fn an_ftb_forge_pack_labels_its_loader_and_a_bare_version_lists_nothing() {
        let page: Value = serde_json::from_str(FTB_FORGE_PACK).unwrap();
        let files = parse_ftb_pack_files(&page, 122);
        assert_eq!(files.files.len(), 3);
        assert_eq!(files.files[0].label, "1.2.0");
        assert_eq!(files.files[0].filename, "122-1.2.0.ftbpack");
        assert_eq!(files.files[0].game_versions, ["1.20.1"]);
        assert_eq!(files.files[0].loaders, ["Forge"]);
        assert_eq!(files.game_versions, ["1.20.1"]);
        assert_eq!(files.loaders, ["Forge"]);

        // No targets and no date: no empty strings reach the pickers.
        let bare = parse_ftb_pack_files(
            &serde_json::json!({ "versions": [{ "id": 7, "name": "0.1" }] }),
            9,
        );
        assert_eq!(bare.files[0].filename, "9-0.1.ftbpack");
        assert_eq!(
            bare.files[0].url,
            "https://api.modpacks.ch/public/modpack/9/7"
        );
        assert!(bare.files[0].game_versions.is_empty());
        assert!(bare.files[0].loaders.is_empty());
        assert_eq!(bare.files[0].date_published, "");
        assert!(bare.game_versions.is_empty());
        assert!(bare.loaders.is_empty());
        // A page with no versions at all is no files, not an error.
        assert!(parse_ftb_pack_files(&serde_json::json!({ "id": 3 }), 3)
            .files
            .is_empty());
    }

    #[test]
    fn shader_files_without_loader_tags_match_any_loader() {
        let raw = serde_json::json!([
            {
                "name": "Complementary r5.5",
                "version_number": "5.5",
                "game_versions": ["1.21.4"],
                "loaders": ["iris", "optifine"],
                "files": [
                    { "url": "https://x/c.zip", "filename": "Complementary.zip",
                      "primary": true, "size": 5 }
                ]
            }
        ]);
        let files = parse_modrinth_versions(&raw);
        // iris / optifine are renderer tags, not instance loaders.
        assert!(files.loaders.is_empty());
        assert_eq!(files.matching("1.21.4", "Any").len(), 1);
        assert_eq!(files.matching("1.21.4", "").len(), 1);
    }

    #[test]
    fn content_matcher_relaxes_the_loader_for_packs() {
        let fabric_121 = InstanceConfig::new_java("F", "Fabric", "1.21", "0.16", 1);
        let vanilla_121 = InstanceConfig::new_java("V", "Vanilla", "1.21", "Stable", 2);
        // Shader / resource packs: any loader on the right version.
        assert!(instance_supports_content(&fabric_121, "1.21", "Fabric", false));
        assert!(instance_supports_content(&vanilla_121, "1.21", "Fabric", false));
        assert!(!instance_supports_content(&vanilla_121, "1.20", "Fabric", false));
        // Mods: loader still required.
        assert!(!instance_supports_content(&vanilla_121, "1.21", "Fabric", true));
    }

    #[test]
    fn instances_match_only_same_version_and_loader() {
        let fabric_121 = InstanceConfig::new_java("F", "Fabric", "1.21", "0.16", 1);
        let vanilla_121 = InstanceConfig::new_java("V", "Vanilla", "1.21", "Stable", 2);
        let fabric_120 = InstanceConfig::new_java("G", "Fabric", "1.20", "0.15", 3);

        assert!(instance_supports_file(&fabric_121, "1.21", "Fabric"));
        // fabric 1.21 must not list Vanilla or other versions.
        assert!(!instance_supports_file(&vanilla_121, "1.21", "Fabric"));
        assert!(!instance_supports_file(&fabric_120, "1.21", "Fabric"));
        assert!(!instance_supports_file(&fabric_121, "1.20", "Fabric"));
        assert!(!instance_supports_file(&fabric_121, "1.21", "Forge"));
    }
}
