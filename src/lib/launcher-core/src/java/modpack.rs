//! Modpack import + export for `.mrpack`, `.zip`, `.fmcpack` and
//! `.fmczip`, and import of `.ftbpack`.
//!
//! | Format     | Layout |
//! | :---      | :--- |
//! | `.mrpack`  | Modrinth's format: `modrinth.index.json` + `overrides/` — the jars are NOT bundled (the manifest's `files[]` lists them with URLs). |
//! | `.fmcpack` | FolaMC's own manifest pack — same layout as mrpack (`modrinth.index.json` + `overrides/`, no jars). |
//! | `.zip`     | A bundled pack: everything (jars included) under `minecraft/` — the instance's own folder layout. Also reads the two shapes other launchers export as `.zip`: a CurseForge export (`manifest.json` + `overrides/`) and a Prism/MultiMC export (`instance.cfg` + `mmc-pack.json` + `.minecraft/`). |
//! | `.fmczip`  | FolaMC's bundled pack — same as zip, plus the `fola.instance.json` marker so import restores the exact instance. |
//! | `.ftbpack` | An FTB version's manifest, kept as the JSON it arrived as (`java::ftb`) — no archive at all; its `files[]` are the downloads, so nothing is bundled. |
//! | `.atlpack` | An ATLauncher version's `Configs.json`, as the download server wrote it plus the `_folamcPack` origin FolaMC seals in (`java::atlauncher`) — the JSON names the loader, the mods and the `Configs.zip` of overrides beside it. |
//!
//! Export writes the first four shapes; import inspects whichever it is
//! given and installs it into an instance folder (game dir =
//! `<instance>/minecraft`). An `.ftbpack` is read as the manifest pack it
//! is — the same download list as an mrpack — so it installs through the
//! same door. A bare `.zip` with no folder it recognises falls back to
//! extracting everything (markers aside) into the game dir.

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde_json::{json, Value};
use sha1_smol::Sha1;
use sha2::{Digest, Sha512};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::java::ftb::{ftb_file_dest, parse_ftb_version, FtbVersionManifest, FTB_PACK_EXTENSION};
use crate::java::instances::InstanceConfig;
use crate::java::javamanager::{crc32, parse_zip_entries, safe_join, ZipEntry};

/// The supported modpack shapes: the four an export writes, and the FTB
/// pointer an install keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModpackFormat {
    Mrpack,
    FmcPack,
    Zip,
    FmcZip,
    /// An FTB version's manifest, kept as its own JSON: the file lists the
    /// downloads and carries none of their bytes.
    FtbPack,
    /// An ATLauncher version's `Configs.json`: the document as the
    /// download server wrote it, plus the `_folamcPack` origin that says
    /// where it came from (`java::atlauncher`).
    AtlPack,
}

impl ModpackFormat {
    /// From a file's extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())?;
        match ext.as_str() {
            "mrpack" => Some(Self::Mrpack),
            "fmcpack" => Some(Self::FmcPack),
            "fmczip" => Some(Self::FmcZip),
            "zip" => Some(Self::Zip),
            FTB_PACK_EXTENSION => Some(Self::FtbPack),
            crate::java::atlauncher::ATL_PACK_EXTENSION => Some(Self::AtlPack),
            _ => None,
        }
    }

    /// True when the jars ride inside the archive (zip / fmczip). A
    /// manifest pack and an FTB pointer both fetch theirs instead.
    pub fn bundles_jars(self) -> bool {
        matches!(self, Self::Zip | Self::FmcZip)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mrpack => "MRPACK",
            Self::FmcPack => "FMCPACK",
            Self::Zip => "ZIP",
            Self::FmcZip => "FMCZIP",
            Self::FtbPack => FTB_PACK_EXTENSION,
            Self::AtlPack => "ATLPACK",
        }
    }
}

/// One `files[]` row of an mrpack-style manifest.
#[derive(Clone, Debug)]
pub struct ModpackDownload {
    /// Destination path relative to the game dir ("mods/sodium.jar").
    pub path: String,
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub size: u64,
    /// A CurseForge manifest's file: resolved to a path + URL from these
    /// two IDs at install time (`mods/files` on the API mirror). None
    /// for every manifest that already carries the URL.
    pub curse: Option<(u32, u32)>,
}

/// A parsed `modrinth.index.json`.
#[derive(Clone, Debug, Default)]
pub struct ModpackManifest {
    pub name: String,
    pub version: String,
    pub game_version: String,
    pub loader: String,
    pub loader_version: String,
    pub downloads: Vec<ModpackDownload>,
}

/// What `inspect` found in an archive.
pub struct ModpackInfo {
    pub format: ModpackFormat,
    /// The archive's path (the import extracts from it).
    pub path: PathBuf,
    /// Present for mrpack/fmcpack and an ftbpack pointer (and for a
    /// bundled export that carried a `fola.instance.json`).
    pub manifest: Option<ModpackManifest>,
    /// True when the archive carries its jars inside.
    pub bundles_jars: bool,
    /// The parsed instance marker (fola.instance.json) when present.
    pub instance_cfg: Option<InstanceConfig>,
    /// Every entry in the archive (paths only — used by install).
    pub entries: Vec<String>,
    /// An ATLauncher pointer's overrides zip, on the download server —
    /// downloaded and extracted by the install (`None` for every other
    /// shape).
    pub overrides_zip_url: Option<String>,
}

/// The export content sections a user can pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportSection {
    Mods,
    Config,
    ResourcePacks,
    ShaderPacks,
    Saves,
    Screenshots,
}

impl ExportSection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mods => "Mods",
            Self::Config => "Config",
            Self::ResourcePacks => "Resource packs",
            Self::ShaderPacks => "Shader packs",
            Self::Saves => "Worlds",
            Self::Screenshots => "Screenshots",
        }
    }

    pub const ALL: [ExportSection; 6] = [
        Self::Mods,
        Self::Config,
        Self::ResourcePacks,
        Self::ShaderPacks,
        Self::Saves,
        Self::Screenshots,
    ];

    /// The `minecraft/` sub folders (Config also covers the loose files).
    fn folders(self) -> &'static [&'static str] {
        match self {
            Self::Mods => &["mods"],
            Self::Config => &["config"],
            Self::ResourcePacks => &["resourcepacks"],
            Self::ShaderPacks => &["shaderpacks"],
            Self::Saves => &["saves"],
            Self::Screenshots => &["screenshots"],
        }
    }
}

// ─── Reading archives ───────────────────────────────────────────────────────

/// Read an entry's bytes out of an already-parsed zip (method 0 stored /
/// 8 deflate), crc-verified.
pub(crate) fn read_zip_entry(data: &[u8], entry: &ZipEntry) -> Result<Vec<u8>> {
    let start = entry.data_offset as usize;
    let end = start + entry.compressed_size as usize;
    anyhow::ensure!(end <= data.len(), "truncated zip entry {}", entry.name);
    let raw = &data[start..end];
    let bytes = match entry.method {
        0 => raw.to_vec(),
        8 => {
            let mut out = Vec::with_capacity(entry.uncompressed_size as usize);
            DeflateDecoder::new(raw).read_to_end(&mut out)?;
            out
        }
        other => bail!("unsupported zip compression method {other}"),
    };
    anyhow::ensure!(
        bytes.len() as u64 == entry.uncompressed_size,
        "zip entry {} has a wrong size",
        entry.name
    );
    anyhow::ensure!(crc32(&bytes) == entry.crc, "zip entry {} failed the crc check", entry.name);
    Ok(bytes)
}

/// Inspect a modpack archive: which format, what manifest, what entries.
pub fn inspect_modpack_blocking(path: &Path) -> Result<ModpackInfo> {
    let format =
        ModpackFormat::from_path(path).ok_or_else(|| anyhow!("not a modpack file"))?;
    // An FTB pointer is the version manifest's own JSON, not an archive:
    // there are no entries to list, only the files it says to fetch.
    if format == ModpackFormat::FtbPack {
        return inspect_ftb_pack(path);
    }
    // An ATLauncher pointer is the same idea: the version's `Configs.json`
    // (sealed with where it came from), read as the manifest pack it is.
    if format == ModpackFormat::AtlPack {
        return inspect_atl_pack(path);
    }
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let parsed = parse_zip_entries(&data)?;
    anyhow::ensure!(!parsed.is_empty(), "the modpack archive is empty");

    let mut info = ModpackInfo {
        format,
        path: path.to_path_buf(),
        manifest: None,
        bundles_jars: format.bundles_jars(),
        instance_cfg: None,
        entries: parsed.iter().map(|e| e.name.clone()).collect(),
        overrides_zip_url: None,
    };

    // The instance marker our own bundled exports carry.
    if let Some(entry) = parsed.iter().find(|e| e.name == "fola.instance.json") {
        if let Ok(raw) = read_zip_entry(&data, entry) {
            if let Ok(cfg) = serde_json::from_slice::<InstanceConfig>(&raw) {
                info.instance_cfg = Some(cfg);
            }
        }
    }

    // Manifest packs: modrinth.index.json (mrpack + fmcpack). FolaMC's own
    // also accepts fmcpack.index.json.
    let manifest_entry = parsed
        .iter()
        .find(|e| e.name == "modrinth.index.json" || e.name == "fmcpack.index.json");
    if let Some(entry) = manifest_entry {
        let raw = read_zip_entry(&data, entry)?;
        let value: Value =
            serde_json::from_slice(&raw).context("parsing the modpack manifest")?;
        info.manifest = Some(parse_manifest(&value));
    } else if let Some(entry) = parsed.iter().find(|e| e.name == "manifest.json") {
        // A CurseForge export: `manifest.json` with its file list and a
        // `modLoaders` line. (Its `overrides/` extract like an mrpack's.)
        let raw = read_zip_entry(&data, entry)?;
        let value: Value =
            serde_json::from_slice(&raw).context("parsing the modpack manifest")?;
        if is_curse_manifest(&value) {
            info.manifest = Some(parse_curse_manifest(&value));
        }
    } else if let Some(entry) = parsed.iter().find(|e| e.name == "mmc-pack.json") {
        // A Prism/MultiMC export: `instance.cfg` + `mmc-pack.json` + the
        // game folder under `.minecraft/`.
        let raw = read_zip_entry(&data, entry)?;
        let value: Value =
            serde_json::from_slice(&raw).context("parsing the modpack manifest")?;
        let cfg_name = parsed
            .iter()
            .find(|e| e.name == "instance.cfg")
            .and_then(|e| read_zip_entry(&data, e).ok())
            .and_then(|raw| mmc_instance_name(&raw));
        info.manifest = Some(parse_mmc_pack(&value, cfg_name));
    } else if !format.bundles_jars() {
        bail!("the {} has no modrinth.index.json manifest", format.label());
    }
    Ok(info)
}

/// A CurseForge export's `manifest.json` carries a `manifestType` of
/// `minecraftModpack`; older ones without the type still pair an
/// `minecraft` object with a `files` array.
fn is_curse_manifest(value: &Value) -> bool {
    if value.get("manifestType").and_then(Value::as_str) == Some("minecraftModpack") {
        return true;
    }
    value.get("minecraft").is_some() && value.get("files").and_then(Value::as_array).is_some()
}

/// The `modLoaders[]` id is `<loader>-<version>` ("fabric-0.16.9").
fn split_curse_loader(id: &str) -> (String, String) {
    let (loader, version) = id
        .split_once('-')
        .map(|(l, v)| (l.to_string(), v.to_string()))
        .unwrap_or_else(|| (id.to_string(), String::new()));
    let loader = match loader.to_ascii_lowercase().as_str() {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "neoforge" => "NeoForge",
        "forge" => "Forge",
        _ => return ("Vanilla".to_string(), String::new()),
    };
    (loader.to_string(), version)
}

/// A CurseForge `manifest.json` into our manifest shape. The files are
/// held by their project + file IDs — their path and URL are resolved
/// (`mods/files` on the mirror) at install time, not here, so inspecting
/// a CurseForge export stays offline.
fn parse_curse_manifest(value: &Value) -> ModpackManifest {
    let (loader, loader_version) = value
        .pointer("/minecraft/modLoaders")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|l| l.get("primary").and_then(Value::as_bool).unwrap_or(false))
                .or_else(|| list.first())
        })
        .and_then(|l| l.get("id"))
        .and_then(Value::as_str)
        .map(split_curse_loader)
        .unwrap_or_else(|| ("Vanilla".to_string(), String::new()));
    let mut downloads = Vec::new();
    if let Some(files) = value.get("files").and_then(Value::as_array) {
        for file in files {
            // Optional files stay out: the export lists them, the pack
            // never needs them.
            if file.get("required").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let (Some(project), Some(file_id)) = (
                file.get("projectID").and_then(Value::as_u64),
                file.get("fileID").and_then(Value::as_u64),
            ) else {
                continue;
            };
            downloads.push(ModpackDownload {
                // Filled when the IDs resolve (the file name is the API's).
                path: String::new(),
                url: None,
                sha1: None,
                size: 0,
                curse: Some((project as u32, file_id as u32)),
            });
        }
    }
    ModpackManifest {
        name: str_field(value, "name"),
        version: str_field(value, "version"),
        game_version: value
            .pointer("/minecraft/version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        loader,
        loader_version,
        downloads,
    }
}

/// A Prism/MultiMC export's `mmc-pack.json`: its `components[]` name the
/// game (`cachedName: Minecraft`) and the loader on it. The instance's
/// own name rides the `instance.cfg` (the zip's name when it is missing).
fn parse_mmc_pack(value: &Value, cfg_name: Option<String>) -> ModpackManifest {
    let mut game_version = String::new();
    let mut loader = "Vanilla".to_string();
    let mut loader_version = String::new();
    if let Some(components) = value.get("components").and_then(Value::as_array) {
        for component in components {
            let name = component
                .get("cachedName")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let version = component
                .get("cachedVersion")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            // "NeoForge" is checked first: it contains "Forge" as a
            // substring, so the order of the checks decides the answer.
            let lower = name.to_ascii_lowercase();
            if lower.contains("minecraft") || component.get("uid").and_then(Value::as_str) == Some("net.minecraft") {
                game_version = version;
            } else if lower.contains("neoforge") {
                loader = "NeoForge".into();
                loader_version = version;
            } else if lower.contains("fabric") {
                loader = "Fabric".into();
                loader_version = version;
            } else if lower.contains("quilt") {
                loader = "Quilt".into();
                loader_version = version;
            } else if lower.contains("forge") {
                loader = "Forge".into();
                loader_version = version;
            }
        }
    }
    ModpackManifest {
        name: cfg_name.unwrap_or_default(),
        version: String::new(),
        game_version,
        loader,
        loader_version,
        downloads: Vec::new(),
    }
}

/// `instance.cfg` is a Windows-line-ended `key=value` file; only its
/// `name` line is needed here.
fn mmc_instance_name(cfg: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(cfg);
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("name=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// A `.ftbpack` is not an archive: it is an FTB version manifest kept as/// the JSON it arrived as. It is read into the `ModpackInfo` an mrpack
/// would have given — the version's client files as the manifest's
/// downloads, nothing bundled, no entries — so the installer fetches them
/// exactly as it fetches every manifest pack's.
fn inspect_ftb_pack(path: &Path) -> Result<ModpackInfo> {
    let raw = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let value: Value = serde_json::from_slice(&raw)
        .with_context(|| format!("{} is not an FTB version manifest", path.display()))?;
    let version = parse_ftb_version(&value)?;
    Ok(ftb_pack_info(path, &version))
}

/// A `.atlpack` is the ATLauncher pointer: the version's `Configs.json`
/// (with its `_folamcPack` origin), read as the manifest pack it is —
/// the same door the FTB pointer walks through.
fn inspect_atl_pack(path: &Path) -> Result<ModpackInfo> {
    let raw = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let value: Value = serde_json::from_slice(&raw)
        .with_context(|| format!("{} is not an ATLauncher pack", path.display()))?;
    let configs = crate::java::atlauncher::parse_atl_configs(&value)?;
    let name = value
        .pointer("/_folamcPack/safeName")
        .and_then(Value::as_str)
        .unwrap_or("ATLauncher pack");
    let version = value
        .pointer("/_folamcPack/version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let manifest = ModpackManifest {
        name: format!("ATLauncher {name}"),
        version: version.to_string(),
        game_version: configs.minecraft.clone(),
        loader: configs.loader.clone(),
        loader_version: configs.loader_version.clone(),
        // The mods and libraries, paths as the game folder wants them.
        // Their integrity rides the download server's TLS, not a hash —
        // the API gives an md5, which the shared download row does not
        // carry.
        downloads: configs
            .files
            .iter()
            .map(|file| {
                let url = if file.server_relative {
                    format!("{}{}", crate::java::atlauncher::ATL_DOWNLOAD_BASE, file.url)
                } else {
                    file.url.clone()
                };
                ModpackDownload {
                    path: file.path.clone(),
                    url: Some(url),
                    sha1: None,
                    size: 0,
                    curse: None,
                }
            })
            .collect(),
    };
    Ok(ModpackInfo {
        format: ModpackFormat::AtlPack,
        path: path.to_path_buf(),
        manifest: Some(manifest),
        bundles_jars: false,
        instance_cfg: None,
        entries: Vec::new(),
        overrides_zip_url: Some(configs.configs_zip.clone()),
    })
}

/// The `ModpackInfo` for a parsed FTB version manifest.
fn ftb_pack_info(path: &Path, version: &FtbVersionManifest) -> ModpackInfo {
    let targets = &version.targets;
    // The manifest names its version, never its pack, so the label can
    // only say whose version it is.
    let name = if version.name.is_empty() {
        "FTB".to_string()
    } else {
        format!("FTB {}", version.name)
    };
    // A pack without a modloader target reads as Vanilla, the way an
    // mrpack without a loader dependency does.
    let loader = match targets.loader_label() {
        "" => "Vanilla",
        label => label,
    };
    ModpackInfo {
        format: ModpackFormat::FtbPack,
        path: path.to_path_buf(),
        manifest: Some(ModpackManifest {
            name,
            version: version.name.clone(),
            game_version: targets.game_version.clone(),
            loader: loader.to_string(),
            loader_version: targets.loader_version.clone(),
            // The client files, paths as the game folder wants them. A file
            // the API lists without a sha1 is fetched unverified.
            downloads: version
                .client_files()
                .into_iter()
                .map(|file| ModpackDownload {
                    path: ftb_file_dest(&file.path, &file.name),
                    url: Some(file.url.clone()),
                    sha1: (!file.sha1.is_empty()).then(|| file.sha1.clone()),
                    size: file.size,
                    curse: None,
                })
                .collect(),
        }),
        bundles_jars: false,
        instance_cfg: None,
        entries: Vec::new(),
        overrides_zip_url: None,
    }
}

/// Parse a modrinth.index.json into our manifest shape.
pub fn parse_manifest(value: &Value) -> ModpackManifest {
    let deps = value.get("dependencies").cloned().unwrap_or_default();
    let dep = |key: &str| {
        deps.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let (loader, loader_version) = if !dep("fabric-loader").is_empty() {
        ("Fabric".to_string(), dep("fabric-loader"))
    } else if !dep("quilt-loader").is_empty() {
        ("Quilt".to_string(), dep("quilt-loader"))
    } else if !dep("neoforge").is_empty() {
        ("NeoForge".to_string(), dep("neoforge"))
    } else if !dep("forge").is_empty() {
        ("Forge".to_string(), dep("forge"))
    } else {
        ("Vanilla".to_string(), String::new())
    };
    let mut downloads = Vec::new();
    if let Some(files) = value.get("files").and_then(|f| f.as_array()) {
        for file in files {
            let Some(path) = file.get("path").and_then(|p| p.as_str()) else {
                continue;
            };
            let url = file
                .get("downloads")
                .and_then(|d| d.as_array())
                .and_then(|list| list.first())
                .and_then(|u| u.as_str())
                .map(str::to_string)
                .filter(|u| !u.is_empty());
            downloads.push(ModpackDownload {
                path: path.to_string(),
                url,
                sha1: file
                    .pointer("/hashes/sha1")
                    .and_then(|h| h.as_str())
                    .map(str::to_string),
                size: file.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                curse: None,
            });
        }
    }
    ModpackManifest {
        name: str_field(value, "name"),
        version: str_field(value, "versionId"),
        game_version: dep("minecraft"),
        loader,
        loader_version,
        downloads,
    }
}

/// What an install did.
#[derive(Clone, Default, Debug)]
pub struct InstallReport {
    pub extracted: usize,
    pub downloaded: usize,
    /// Manifest rows with no URL and no bundled copy (mrpack exports do
    /// not carry jars — these need a manual drop-in).
    pub skipped_no_url: usize,
    pub warnings: Vec<String>,
}

/// Install a modpack into an existing instance folder. The instance's
/// game dir is `<instance>/minecraft` — mrpack `overrides/` map under it
/// and manifest `files[]` paths land under it too. An FTB pointer has no
/// entries to extract (the zip reader finds none in its JSON), so every
/// file it installs comes through its manifest's downloads, sha1-checked.
pub fn install_modpack_blocking(
    instance_dir: &Path,
    info: &ModpackInfo,
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<InstallReport> {
    install_modpack_blocking_with(instance_dir, info, on_progress, &curse_files_blocking)
}

/// Install with a pluggable CurseForge file resolver (the mirror's
/// `mods/files`), so tests resolve without the network.
pub fn install_modpack_blocking_with(
    instance_dir: &Path,
    info: &ModpackInfo,
    on_progress: &(dyn Fn(usize, usize) + Sync),
    curse_lookup: CurseFileLookup<'_>,
) -> Result<InstallReport> {
    let data = std::fs::read(&info.path)
        .with_context(|| format!("reading {}", info.path.display()))?;
    let parsed = parse_zip_entries(&data)?;
    let game_dir = instance_dir.join("minecraft");
    std::fs::create_dir_all(&game_dir)?;
    let mut report = InstallReport::default();

    // 0. An ATLauncher pointer's overrides ride a `Configs.zip` on the
    //    download server: it is downloaded, read as an archive and
    //    extracted whole — every entry in it is game-folder content.
    if let Some(zip_url) = &info.overrides_zip_url {
        let zip_path = instance_dir.join(".folamc-configs.zip");
        download_to_tmp_then_rename(zip_url, &zip_path)
            .with_context(|| "downloading the ATLauncher configs zip")?;
        let zip_data = std::fs::read(&zip_path)
            .with_context(|| "reading the ATLauncher configs zip")?;
        let zip_entries = parse_zip_entries(&zip_data)?;
        for entry in &zip_entries {
            if entry.name.ends_with('/') {
                continue;
            }
            let relative = entry.name.as_str();
            if relative.is_empty() {
                continue;
            }
            let bytes = read_zip_entry(&zip_data, entry)?;
            let dest = safe_join(&game_dir, relative)?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&dest, &bytes)
                .with_context(|| format!("writing {}", dest.display()))?;
            report.extracted += 1;
        }
        let _ = std::fs::remove_file(&zip_path);
    }

    // Does the archive use a layout we know? (A Prism export's
    // `.minecraft/` counts.) A bare zip — no known prefix anywhere —
    // falls back to extracting everything into the game dir. Decided
    // before the loop: a marker sitting earlier in the zip than its
    // layout's first entry must not read as content.
    let known_layout = parsed.iter().any(|e| {
        e.name.starts_with("overrides/")
            || e.name.starts_with("minecraft/")
            || e.name.starts_with(".minecraft/")
    });

    // 1. Extract the bundled content.
    //    - manifest packs: `overrides/<p>` → `minecraft/<p>`
    //    - bundled packs:  `minecraft/<p>` → `minecraft/<p>` (plus the
    //      marker files at the root, which are skipped)
    //    - Prism exports: `.minecraft/<p>` → `minecraft/<p>`
    //    - a bare zip:    `<p>` → `minecraft/<p>` (markers aside)
    for entry in &parsed {
        let name = entry.name.as_str();
        if name.ends_with('/') {
            continue;
        }
        let relative = if let Some(rest) = name.strip_prefix("overrides/") {
            rest.to_string()
        } else if let Some(rest) = name.strip_prefix("minecraft/") {
            rest.to_string()
        } else if let Some(rest) = name.strip_prefix(".minecraft/") {
            rest.to_string()
        } else if known_layout || is_archive_marker(name) {
            // Root files of a laid-out archive: fola.instance.json (already
            // handled by inspect), the manifests, the Prism cfgs — not
            // instance content.
            continue;
        } else {
            // A bare zip with no layout: its content is the game dir.
            name.to_string()
        };
        if relative.is_empty() {
            continue;
        }
        let bytes = read_zip_entry(&data, entry)?;
        let dest = safe_join(&game_dir, &relative)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, &bytes)
            .with_context(|| format!("writing {}", dest.display()))?;
        report.extracted += 1;
    }

    // 2. Manifest packs: fetch the listed files (the jars the archive does
    //    not carry). Rows with no URL are reported, never fatal.
    if let Some(manifest) = &info.manifest {
        // A CurseForge manifest's rows resolve first: their path and URL
        // both come from the mirror's answer. A resolver that fails (or
        // hides a file) never stops the install — the row is reported.
        let mut downloads = manifest.downloads.clone();
        let curse_ids: Vec<u32> = downloads
            .iter()
            .filter_map(|d| d.curse.map(|(_, file)| file))
            .collect();
        if !curse_ids.is_empty() {
            match curse_lookup(&curse_ids) {
                Ok(files) => {
                    apply_curse_resolution(&mut downloads, &files);
                    for file in unresolved_files(&manifest.downloads, &files) {
                        report
                            .warnings
                            .push(format!("CurseForge file {file} could not be resolved"));
                    }
                }
                Err(e) => report
                    .warnings
                    .push(format!("CurseForge's file list could not be read ({e})")),
            }
        }
        let total = downloads.len();
        for (idx, download) in downloads.iter().enumerate() {
            on_progress(idx, total.max(1));
            if download.path.is_empty() {
                if download.url.is_none() {
                    report.skipped_no_url += 1;
                }
                continue;
            }
            let dest = safe_join(&game_dir, &download.path)?;
            if dest.is_file() {
                report.downloaded += 1;
                continue;
            }
            let Some(url) = &download.url else {
                report.skipped_no_url += 1;
                continue;
            };
            match download_to_tmp_then_rename(url, &dest) {
                Ok(()) => {
                    report.downloaded += 1;
                    if let Some(expected) = download.sha1.as_deref().filter(|s| !s.is_empty()) {
                        if let Err(e) = verify_sha1(&dest, expected) {
                            report.warnings.push(format!("{}: {e}", download.path));
                        }
                    }
                }
                Err(e) => report
                    .warnings
                    .push(format!("{}: could not download ({e})", download.path)),
            }
        }
    }
    on_progress(1, 1);
    Ok(report)
}

/// Fill a manifest's CurseForge rows from the mirror's answer: file →
/// (name, URL) turns into `mods/<name>` + the URL. Returns how many rows
/// the answer did not cover.
fn apply_curse_resolution(
    downloads: &mut [ModpackDownload],
    files: &HashMap<u32, (String, String)>,
) -> usize {
    let mut unresolved = 0;
    for download in downloads.iter_mut().filter(|d| d.curse.is_some()) {
        let (_, file) = download.curse.unwrap();
        match files.get(&file) {
            Some((file_name, url)) => {
                download.path = format!("mods/{file_name}");
                download.url = Some(url.clone());
            }
            None => unresolved += 1,
        }
    }
    unresolved
}

/// The CurseForge file IDs the answer did not cover (for the report's
/// warnings — kept out of `apply_curse_resolution` so the borrow of the
/// rows ends before it).
fn unresolved_files(
    downloads: &[ModpackDownload],
    files: &HashMap<u32, (String, String)>,
) -> Vec<u32> {
    downloads
        .iter()
        .filter_map(|d| d.curse.map(|(_, file)| file))
        .filter(|file| !files.contains_key(file))
        .collect()
}

/// The files at an archive's root that are its description, never its
/// content: the manifests and markers of every layout we read.
fn is_archive_marker(name: &str) -> bool {
    !name.contains('/')
        && matches!(
        name,
        "fola.instance.json"
            | "modrinth.index.json"
            | "fmcpack.index.json"
            | "manifest.json"
            | "mmc-pack.json"
            | "instance.cfg"
    )
}

/// Ask the CurseForge mirror (curse.tools) for a batch of file IDs:
/// file ID → (file name, download URL). The launcher's own downloads
/// never call the key-carrying API directly.
type CurseFileLookup<'a> =
    &'a dyn Fn(&[u32]) -> Result<HashMap<u32, (String, String)>>;

fn curse_files_blocking(ids: &[u32]) -> Result<HashMap<u32, (String, String)>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the CurseForge lookup runtime")?;
    rt.block_on(async {
        let response = crate::java::catalog::http_client()?
            .post("https://api.curse.tools/v1/cf/mods/files")
            .json(&json!({ "fileIds": ids }))
            .send()
            .await?
            .error_for_status()?;
        let value: Value = response.json().await?;
        Ok(parse_curse_files(&value))
    })
}

/// The mirror answers `{"data": [{"id", "fileName", "downloadUrl"}]}`.
/// A file the API hides has no URL: it is left out, never fatal.
fn parse_curse_files(value: &Value) -> HashMap<u32, (String, String)> {
    let mut out = HashMap::new();
    let Some(list) = value.get("data").and_then(Value::as_array) else {
        return out;
    };
    for file in list {
        let (Some(id), Some(name), Some(url)) = (
            file.get("id").and_then(Value::as_u64),
            file.get("fileName").and_then(Value::as_str),
            file.get("downloadUrl").and_then(Value::as_str),
        ) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        out.insert(id as u32, (name.to_string(), url.to_string()));
    }
    out
}

fn download_to_tmp_then_rename(url: &str, dest: &Path) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building download runtime")?;
    rt.block_on(async {
        // Modpack payloads are tens of MiB — the download client (connect
        // + stall timeouts), so a slow link keeps downloading instead of
        // tripping a whole-request cap.
        let client = crate::java::catalog::http_download_client().map_err(|e| anyhow!(e))?;
        let response = client
            .get(url)
            .timeout(std::time::Duration::from_secs(300))
            .send()
            .await
            .with_context(|| format!("requesting {url}"))?;
        anyhow::ensure!(
            response.status().is_success(),
            "download failed: HTTP {}",
            response.status()
        );
        let bytes = response.bytes().await.context("reading the file body")?;
        let tmp = dest.with_extension("part");
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, dest)?;
        Ok(())
    })
}

fn verify_sha1(path: &Path, expected: &str) -> Result<()> {
    let raw = std::fs::read(path)?;
    let mut hasher = Sha1::new();
    hasher.update(&raw);
    let actual = hasher.digest().to_string();
    anyhow::ensure!(
        actual.eq_ignore_ascii_case(expected),
        "sha1 mismatch (expected {expected}, got {actual})"
    );
    Ok(())
}

// ─── Writing archives (export) ─────────────────────────────────────────────

/// One in-memory file to archive.
pub(crate) struct OutEntry {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// A hand-rolled zip writer: local headers (deflate) + central directory
/// + EOCD — the same shape `parse_zip_entries` reads back, and standard
/// enough for every other zip tool.
pub(crate) fn write_zip(entries: &[OutEntry], dest: &Path) -> Result<()> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut count = 0u16;

    for entry in entries {
        let name_bytes = entry.name.as_bytes();
        // Deflate when it actually helps, else store.
        let compressed = {
            let mut encoder =
                DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&entry.bytes)?;
            encoder.finish()?
        };
        let (method, payload) = if compressed.len() < entry.bytes.len() {
            (8u16, compressed)
        } else {
            (0u16, entry.bytes.clone())
        };
        let crc = crc32(&entry.bytes);
        let local_offset = out.len() as u32;
        let mut header = Vec::with_capacity(30 + name_bytes.len());
        header.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        header.extend_from_slice(&20u16.to_le_bytes()); // version needed
        header.extend_from_slice(&0u16.to_le_bytes()); // flags
        header.extend_from_slice(&method.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // dos time
        header.extend_from_slice(&0u16.to_le_bytes()); // dos date
        header.extend_from_slice(&crc.to_le_bytes());
        header.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        header.extend_from_slice(&(entry.bytes.len() as u32).to_le_bytes());
        header.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&header);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory record.
        central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // time
        central.extend_from_slice(&0u16.to_le_bytes()); // date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(entry.bytes.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // int attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
        count = count.saturating_add(1);
    }

    let central_offset = out.len() as u32;
    out.extend_from_slice(&central);
    let central_size = out.len() as u32 - central_offset;
    out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // cd disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest, &out).with_context(|| format!("writing {}", dest.display()))
}

/// Every file under `dir` (recursive) as `(relative, absolute)` pairs.
fn walk_files(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_files(&path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
}

/// Collect an instance's selected sections into archive entries under
/// `prefix` ("minecraft/…" for bundled packs, "overrides/…" for manifest
/// packs — mods never go into a manifest pack's overrides).
fn collect_section_files(
    instance_dir: &Path,
    sections: &[ExportSection],
    prefix: &str,
    include_mods: bool,
) -> Result<Vec<OutEntry>> {
    let mut out = Vec::new();
    for section in sections {
        if !include_mods && matches!(section, ExportSection::Mods) {
            continue;
        }
        let game_dir = instance_dir.join("minecraft");
        for folder in section.folders() {
            let dir = game_dir.join(folder);
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            walk_files(&dir, &mut files);
            for (rel, path) in files {
                if let Ok(bytes) = std::fs::read(&path) {
                    out.push(OutEntry {
                        name: format!("{prefix}/{folder}/{rel}"),
                        bytes,
                    });
                }
            }
        }
        // Config also carries the loose game files (options.txt, …).
        if matches!(section, ExportSection::Config) {
            let Ok(entries) = std::fs::read_dir(&game_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.ends_with(".part") {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&path) {
                    out.push(OutEntry {
                        name: format!("{prefix}/{name}"),
                        bytes,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Resolves sha512 hashes to download URLs; unknown hashes are left out.
type ModUrlLookup<'a> = &'a dyn Fn(&[String]) -> Result<HashMap<String, String>>;

/// Ask Modrinth which of `hashes` it hosts.
fn modrinth_urls_blocking(hashes: &[String]) -> Result<HashMap<String, String>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building lookup runtime")?;
    rt.block_on(async {
        let response = crate::java::catalog::http_client()?
            .post("https://api.modrinth.com/v2/version_files")
            .json(&json!({ "hashes": hashes, "algorithm": "sha512" }))
            .send()
            .await?
            .error_for_status()?;
        let versions: Value = response.json().await?;
        Ok(parse_version_files(&versions))
    })
}

/// `version_files` answers hash → version. A version can hold several
/// files, so the URL comes from the file with that exact hash.
fn parse_version_files(versions: &Value) -> HashMap<String, String> {
    let Some(versions) = versions.as_object() else {
        return HashMap::new();
    };
    versions
        .iter()
        .filter_map(|(hash, version)| {
            let file = version.get("files")?.as_array()?.iter().find(|file| {
                file.pointer("/hashes/sha512").and_then(Value::as_str) == Some(hash.as_str())
            })?;
            let url = file.get("url")?.as_str().filter(|url| !url.is_empty())?;
            Some((hash.clone(), url.to_string()))
        })
        .collect()
}

/// One mod of a manifest pack: referenced by hash and URL, never bundled.
struct ManifestMod {
    /// Path under `mods/`.
    name: String,
    sha1: String,
    sha512: String,
    size: usize,
    url: Option<String>,
}

impl ManifestMod {
    fn row(&self) -> Value {
        json!({
            "path": format!("mods/{}", self.name),
            "hashes": { "sha1": self.sha1, "sha512": self.sha512 },
            "env": { "client": "required", "server": "unsupported" },
            "downloads": self.url.iter().collect::<Vec<_>>(),
            "fileSize": self.size,
        })
    }
}

/// Mod archives, disabled ones included. Old Forge and LiteLoader mods
/// also ship as .zip / .litemod.
fn is_mod_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_suffix(".disabled").unwrap_or(&name);
    [".jar", ".zip", ".litemod"].iter().any(|ext| name.ends_with(ext))
}

/// Hash every mod and link the hosted ones.
fn manifest_mods(mods_dir: &Path, lookup: ModUrlLookup) -> Result<Vec<ManifestMod>> {
    let mut files = Vec::new();
    walk_files(mods_dir, &mut files);
    files.retain(|(name, _)| is_mod_file(name));
    files.sort();

    let unlinked = files
        .into_iter()
        .map(|(name, path)| {
            let bytes =
                std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            Ok(ManifestMod {
                name,
                sha1: Sha1::from(&bytes).digest().to_string(),
                sha512: format!("{:x}", Sha512::digest(&bytes)),
                size: bytes.len(),
                url: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if unlinked.is_empty() {
        return Ok(unlinked);
    }

    let hashes: Vec<String> = unlinked.iter().map(|m| m.sha512.clone()).collect();
    let urls = lookup(&hashes).context(
        "could not look the mods up on Modrinth — check the connection, or export a ZIP / FMCZIP",
    )?;
    Ok(unlinked
        .into_iter()
        .map(|m| ManifestMod {
            url: urls.get(&m.sha512).cloned(),
            ..m
        })
        .collect())
}

/// The mrpack-style manifest for an export (`files` are its mod rows).
fn build_manifest(cfg: &InstanceConfig, files: Vec<Value>) -> Value {
    let mut dependencies = json!({ "minecraft": cfg.game_version });
    match cfg.loader.as_str() {
        "Fabric" => {
            dependencies["fabric-loader"] = json!(cfg.loader_version);
        }
        "Quilt" => {
            dependencies["quilt-loader"] = json!(cfg.loader_version);
        }
        "NeoForge" => {
            dependencies["neoforge"] = json!(cfg.loader_version);
        }
        "Forge" => {
            dependencies["forge"] = json!(cfg.loader_version);
        }
        _ => {}
    }
    json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": cfg.game_version.clone(),
        "name": cfg.name.clone(),
        "summary": format!("Exported from FolaMC — {} {}", cfg.loader, cfg.game_version),
        "files": files,
        "dependencies": dependencies,
    })
}

/// What an export wrote.
#[derive(Clone, Debug)]
pub struct ExportReport {
    pub path: PathBuf,
    /// Mods of a manifest pack with no Modrinth download: whoever imports
    /// the pack has to add these by hand.
    pub unlinked_mods: Vec<String>,
}

impl ExportReport {
    /// The warning for mods the pack could not link, if there are any.
    pub fn unlinked_warning(&self) -> Option<String> {
        const MAX_LISTED: usize = 5;
        if self.unlinked_mods.is_empty() {
            return None;
        }
        let listed = self.unlinked_mods[..self.unlinked_mods.len().min(MAX_LISTED)].join(", ");
        let more = match self.unlinked_mods.len().saturating_sub(MAX_LISTED) {
            0 => String::new(),
            hidden => format!(" +{hidden} more"),
        };
        Some(format!(
            "Not on Modrinth, so not in the pack: {listed}{more}. Share these jars separately or export a FMCZIP."
        ))
    }
}

/// Export an instance as one of the four modpack formats. Manifest packs
/// (mrpack / fmcpack) look their mods up on Modrinth, so they need a
/// connection; the bundled formats stay offline.
pub fn export_modpack_blocking(
    instance_dir: &Path,
    cfg: &InstanceConfig,
    dest: &Path,
    format: ModpackFormat,
    sections: &[ExportSection],
) -> Result<ExportReport> {
    export_with_lookup(instance_dir, cfg, dest, format, sections, &modrinth_urls_blocking)
}

fn export_with_lookup(
    instance_dir: &Path,
    cfg: &InstanceConfig,
    dest: &Path,
    format: ModpackFormat,
    sections: &[ExportSection],
    lookup: ModUrlLookup,
) -> Result<ExportReport> {
    // An ftbpack is a fetched FTB manifest, not a shape an instance
    // exports; without this it would write an mrpack under that name.
    anyhow::ensure!(
        format != ModpackFormat::FtbPack,
        "an FTB pack cannot be exported"
    );
    let game_dir = instance_dir.join("minecraft");
    let mut entries: Vec<OutEntry> = Vec::new();
    let mut unlinked_mods: Vec<String> = Vec::new();

    if format.bundles_jars() {
        // ZIP / FMCZIP: the instance's own layout, jars included, plus
        // (fmczip) the instance marker for a 1:1 re-import.
        entries.extend(collect_section_files(
            instance_dir,
            sections,
            "minecraft",
            true,
        )?);
        if format == ModpackFormat::FmcZip {
            let cfg_bytes = serde_json::to_vec_pretty(cfg)?;
            entries.push(OutEntry {
                name: "fola.instance.json".into(),
                bytes: cfg_bytes,
            });
        }
    } else {
        // MRPACK / FMCPACK: the manifest + overrides WITHOUT the mod jars
        // (mrpack semantics: the manifest references them).
        let mods = if sections.contains(&ExportSection::Mods) {
            manifest_mods(&game_dir.join("mods"), lookup)?
        } else {
            Vec::new()
        };
        unlinked_mods = mods
            .iter()
            .filter(|m| m.url.is_none())
            .map(|m| m.name.clone())
            .collect();
        // Other launchers reject a row with no download. FolaMC's importer
        // reports such rows as missing, so fmcpack keeps them.
        let rows = mods
            .iter()
            .filter(|m| m.url.is_some() || format == ModpackFormat::FmcPack)
            .map(ManifestMod::row)
            .collect();
        let manifest = build_manifest(cfg, rows);
        entries.push(OutEntry {
            name: "modrinth.index.json".into(),
            bytes: serde_json::to_vec_pretty(&manifest)?,
        });
        entries.extend(collect_section_files(
            instance_dir,
            sections,
            "overrides",
            false,
        )?);
        // The mrpack shape carries no instance marker; fmcpack may.
        if format == ModpackFormat::FmcPack {
            let cfg_bytes = serde_json::to_vec_pretty(cfg)?;
            entries.push(OutEntry {
                name: "fola.instance.json".into(),
                bytes: cfg_bytes,
            });
        }
    }

    anyhow::ensure!(!entries.is_empty(), "nothing to export — pick some content");
    write_zip(&entries, dest)?;
    Ok(ExportReport {
        path: dest.to_path_buf(),
        unlinked_mods,
    })
}

fn str_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "folamc-modpack-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn formats_map_from_extensions() {
        assert_eq!(
            ModpackFormat::from_path(Path::new("pack.mrpack")),
            Some(ModpackFormat::Mrpack)
        );
        assert_eq!(
            ModpackFormat::from_path(Path::new("pack.fmcpack")),
            Some(ModpackFormat::FmcPack)
        );
        assert_eq!(
            ModpackFormat::from_path(Path::new("pack.fmczip")),
            Some(ModpackFormat::FmcZip)
        );
        assert_eq!(
            ModpackFormat::from_path(Path::new("pack.zip")),
            Some(ModpackFormat::Zip)
        );
        assert_eq!(ModpackFormat::from_path(Path::new("pack.rar")), None);
        assert_eq!(
            ModpackFormat::from_path(Path::new("126-1.4.1.FTBPACK")),
            Some(ModpackFormat::FtbPack)
        );
        assert_eq!(ModpackFormat::FtbPack.label(), "ftbpack");
        assert!(ModpackFormat::Mrpack.bundles_jars() == false);
        assert!(ModpackFormat::FmcPack.bundles_jars() == false);
        assert!(ModpackFormat::Zip.bundles_jars());
        assert!(ModpackFormat::FmcZip.bundles_jars());
        assert!(ModpackFormat::FtbPack.bundles_jars() == false);
    }

    const FTB_VERSION: &str = include_str!("../../tests/fixtures/ftb/version-126-12482.json");

    #[test]
    fn an_ftb_pointer_inspects_into_a_manifest_pack() {
        let dir = temp_dir("ftb");
        let path = dir.join("x.ftbpack");
        std::fs::write(&path, FTB_VERSION).unwrap();

        let info = inspect_modpack_blocking(&path).unwrap();
        assert_eq!(info.format, ModpackFormat::FtbPack);
        assert!(!info.bundles_jars);
        assert!(info.entries.is_empty());
        assert!(info.instance_cfg.is_none());
        assert_eq!(info.path, path);

        let manifest = info.manifest.as_ref().unwrap();
        // The manifest names its version, never its pack.
        assert_eq!(manifest.name, "FTB 1.0.0");
        assert_eq!(manifest.version, "1.0.0");
        // The targets name the game and the loader, as an mrpack's
        // dependencies would.
        assert_eq!(manifest.game_version, "1.21.1");
        assert_eq!(manifest.loader, "NeoForge");
        assert_eq!(manifest.loader_version, "21.1.51");

        // The four client files, paths as the game folder wants them: the
        // directory entry and the server-only file are out, the optional
        // file stays in.
        let downloads = &manifest.downloads;
        assert_eq!(downloads.len(), 4);
        let paths: Vec<&str> = downloads.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "config/CoroUtil/General.toml",
                "config/Mekanism/generators.toml",
                "config/Mekanism/machine-storage.toml",
                "mods/optional-thing-1.0.0.jar"
            ]
        );
        assert_eq!(
            downloads[0].url.as_deref(),
            Some("https://dist.modpacks.ch/modpacks/0/FTB%20Flagship-1.0.0-alpha.4/config/CoroUtil/3bd7d98616d2c4ff4ee7c8e12257bf7e5891d955")
        );
        assert_eq!(
            downloads[0].sha1.as_deref(),
            Some("3bd7d98616d2c4ff4ee7c8e12257bf7e5891d955")
        );
        assert_eq!(downloads[0].size, 121);
        assert_eq!(
            downloads[1].sha1.as_deref(),
            Some("1c9af754d1d7562b8852ce4c27cc407e72a1e8f1")
        );
        assert_eq!(downloads[1].size, 7819);
        assert_eq!(
            downloads[3].url.as_deref(),
            Some("https://dist.modpacks.ch/modpacks/0/pack/mods/optional-thing-1.0.0.jar")
        );
        assert_eq!(
            downloads[3].sha1.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(downloads[3].size, 2048);
        assert!(!paths.contains(&"server.properties"));
        assert!(downloads.iter().all(|d| !d.path.starts_with("./")));
        assert!(downloads
            .iter()
            .all(|d| d.url.as_deref().is_some_and(|url| !url.is_empty())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ftb_pointer_that_is_not_a_manifest_is_refused() {
        let dir = temp_dir("ftb-refused");
        let inspect = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            match inspect_modpack_blocking(&path) {
                Err(e) => e.to_string(),
                Ok(_) => panic!("{name} is not a manifest and must not inspect"),
            }
        };
        let error = inspect(
            "error.ftbpack",
            r#"{"status":"error","message":"Modpack id not valid."}"#,
        );
        assert!(error.contains("Modpack id not valid."), "{error}");
        let no_id = inspect("no-id.ftbpack", r#"{"name":"1.0.0"}"#);
        assert!(no_id.contains("no id"), "{no_id}");
        let not_json = inspect("bytes.ftbpack", "PK\x03\x04 not a manifest at all");
        assert!(
            not_json.contains("is not an FTB version manifest"),
            "{not_json}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ftb_file_without_a_sha1_is_listed_unverified_and_targets_may_be_absent() {
        let dir = temp_dir("ftb-nosha");
        let path = dir.join("x.ftbpack");
        let manifest = |doc: Value| {
            std::fs::write(&path, doc.to_string()).unwrap();
            inspect_modpack_blocking(&path).unwrap().manifest.unwrap()
        };
        let parsed = manifest(json!({
            "id": 5, "parent": 9, "name": "0.2", "targets": [],
            "files": [
                { "path": "./mods/a.jar", "url": "https://x/a.jar", "sha1": "", "size": 5 },
                { "path": "/mods//b.jar", "url": "https://x/b.jar", "sha1": "abc", "size": 6 },
                { "path": "./mods/", "url": "", "sha1": "", "size": 0 }
            ]
        }));
        assert_eq!(parsed.name, "FTB 0.2");
        // No targets: no game version and no loader version, and the
        // loader reads Vanilla as an mrpack's would.
        assert_eq!(parsed.game_version, "");
        assert_eq!(parsed.loader, "Vanilla");
        assert_eq!(parsed.loader_version, "");
        assert_eq!(parsed.downloads.len(), 2);
        assert_eq!(parsed.downloads[0].path, "mods/a.jar");
        assert_eq!(parsed.downloads[0].sha1, None);
        assert_eq!(parsed.downloads[0].size, 5);
        assert_eq!(parsed.downloads[1].path, "mods/b.jar");
        assert_eq!(parsed.downloads[1].sha1.as_deref(), Some("abc"));
        // A version with no name still gets a label.
        assert_eq!(manifest(json!({"id": 6, "name": ""})).name, "FTB");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ftb_pointer_is_not_an_export_shape() {
        let dir = temp_dir("ftb-export");
        let (instance, cfg) = sample_instance(&dir);
        let dest = dir.join("pack.ftbpack");
        let err = export_modpack_blocking(
            &instance,
            &cfg,
            &dest,
            ModpackFormat::FtbPack,
            &MODS_AND_CONFIG,
        )
        .expect_err("an FTB pointer is not exported");
        assert!(err.to_string().contains("cannot be exported"), "{err}");
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_parses_dependencies_into_loader_labels() {
        let value = json!({
            "name": "My Pack", "versionId": "1.0.0",
            "dependencies": {
                "minecraft": "1.21.4",
                "fabric-loader": "0.16.9"
            },
            "files": [
                { "path": "mods/sodium.jar",
                  "hashes": { "sha1": "abc" },
                  "downloads": ["https://cdn/mods/sodium.jar"],
                  "fileSize": 10 }
            ]
        });
        let manifest = parse_manifest(&value);
        assert_eq!(manifest.name, "My Pack");
        assert_eq!(manifest.game_version, "1.21.4");
        assert_eq!(manifest.loader, "Fabric");
        assert_eq!(manifest.loader_version, "0.16.9");
        assert_eq!(manifest.downloads.len(), 1);
        assert_eq!(
            manifest.downloads[0].url.as_deref(),
            Some("https://cdn/mods/sodium.jar")
        );
    }

    #[test]
    fn zip_writer_round_trips_with_the_reader() {
        let dir = temp_dir("rt");
        let dest = dir.join("pack.fmczip");
        let entries = vec![
            OutEntry {
                name: "minecraft/mods/mod.jar".into(),
                bytes: b"JARJARJARJARJARJARJAR".to_vec(),
            },
            OutEntry {
                name: "minecraft/config/settings.toml".into(),
                bytes: b"[render]\ndistance = 12\n".to_vec(),
            },
            OutEntry {
                name: "fola.instance.json".into(),
                bytes: b"{}".to_vec(),
            },
        ];
        write_zip(&entries, &dest).unwrap();

        let data = std::fs::read(&dest).unwrap();
        let parsed = parse_zip_entries(&data).unwrap();
        let names: Vec<&str> = parsed.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"minecraft/mods/mod.jar"));
        assert!(names.contains(&"fola.instance.json"));

        let jar = parsed.iter().find(|e| e.name == "minecraft/mods/mod.jar").unwrap();
        let bytes = read_zip_entry(&data, jar).unwrap();
        assert_eq!(bytes, b"JARJARJARJARJARJARJAR".to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_then_import_round_trips_an_fmczip() {
        let dir = temp_dir("full");
        let instance = dir.join("my-pack");
        let game = instance.join("minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("mods/sodium.jar"), b"fake jar bytes").unwrap();
        std::fs::write(game.join("config/toml.json"), b"{\"a\":1}").unwrap();

        let cfg = InstanceConfig::new_java("My Pack", "Fabric", "1.21.4", "0.16.9", 3);
        let dest = dir.join("pack.fmczip");
        export_modpack_blocking(
            &instance,
            &cfg,
            &dest,
            ModpackFormat::FmcZip,
            &[ExportSection::Mods, ExportSection::Config],
        )
        .unwrap();

        // Import into a fresh instance folder.
        let info = inspect_modpack_blocking(&dest).unwrap();
        assert_eq!(info.format, ModpackFormat::FmcZip);
        assert!(info.bundles_jars);
        assert_eq!(info.instance_cfg.as_ref().unwrap().name, "My Pack");

        let target = dir.join("imported");
        std::fs::create_dir_all(&target).unwrap();
        let report =
            install_modpack_blocking(&target, &info, &|_, _| {}).unwrap();
        // The mod jar + the config file extract; fola.instance.json is a
        // root marker the importer reads, not content it extracts.
        assert_eq!(report.extracted, 2);
        assert_eq!(report.downloaded, 0);
        let jar = std::fs::read(target.join("minecraft/mods/sodium.jar")).unwrap();
        assert_eq!(jar, b"fake jar bytes");
        let cfg_file = std::fs::read(target.join("minecraft/config/toml.json")).unwrap();
        assert_eq!(cfg_file, b"{\"a\":1}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    const LINKED_JAR: &[u8] = b"jar hosted on modrinth";
    const LOCAL_JAR: &[u8] = b"jar nobody hosts";
    const LINKED_URL: &str = "https://cdn.modrinth.com/data/a/versions/b/sodium.jar";

    fn sha512_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha512::digest(bytes))
    }

    /// Knows LINKED_JAR only.
    fn fake_lookup(hashes: &[String]) -> Result<HashMap<String, String>> {
        let linked = sha512_hex(LINKED_JAR);
        Ok(hashes
            .iter()
            .filter(|hash| **hash == linked)
            .map(|hash| (hash.clone(), LINKED_URL.to_string()))
            .collect())
    }

    fn failing_lookup(_: &[String]) -> Result<HashMap<String, String>> {
        bail!("offline")
    }

    /// An instance with one hosted mod, one unhosted mod and a config file.
    fn sample_instance(dir: &Path) -> (PathBuf, InstanceConfig) {
        let instance = dir.join("pack");
        let game = instance.join("minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("mods/sodium.jar"), LINKED_JAR).unwrap();
        std::fs::write(game.join("mods/local.jar"), LOCAL_JAR).unwrap();
        std::fs::write(game.join("config/a.cfg"), b"a=1").unwrap();
        let cfg = InstanceConfig::new_java("Pack", "Fabric", "1.21.4", "0.16.9", 1);
        (instance, cfg)
    }

    fn manifest_rows(pack: &Path) -> Vec<Value> {
        let data = std::fs::read(pack).unwrap();
        let parsed = parse_zip_entries(&data).unwrap();
        let entry = parsed.iter().find(|e| e.name == "modrinth.index.json").unwrap();
        let manifest: Value =
            serde_json::from_slice(&read_zip_entry(&data, entry).unwrap()).unwrap();
        manifest["files"].as_array().unwrap().clone()
    }

    const MODS_AND_CONFIG: [ExportSection; 2] = [ExportSection::Mods, ExportSection::Config];

    #[test]
    fn manifest_export_links_hosted_mods_under_the_mods_folder() {
        let dir = temp_dir("linked");
        let (instance, cfg) = sample_instance(&dir);
        for (format, name) in [
            (ModpackFormat::Mrpack, "pack.mrpack"),
            (ModpackFormat::FmcPack, "pack.fmcpack"),
        ] {
            let dest = dir.join(name);
            export_with_lookup(&instance, &cfg, &dest, format, &MODS_AND_CONFIG, &fake_lookup)
                .unwrap();
            let rows = manifest_rows(&dest);
            let row = rows
                .iter()
                .find(|row| row["hashes"]["sha1"] == json!(Sha1::from(LINKED_JAR).digest().to_string()))
                .unwrap();
            assert_eq!(row["path"], "mods/sodium.jar");
            assert_eq!(row["downloads"], json!([LINKED_URL]));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_export_writes_sha512_hashes() {
        let dir = temp_dir("sha512");
        let (instance, cfg) = sample_instance(&dir);
        let dest = dir.join("pack.mrpack");
        export_with_lookup(
            &instance, &cfg, &dest, ModpackFormat::Mrpack, &MODS_AND_CONFIG, &fake_lookup,
        )
        .unwrap();
        assert_eq!(manifest_rows(&dest)[0]["hashes"]["sha512"], json!(sha512_hex(LINKED_JAR)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_export_without_the_mods_section_lists_no_mods() {
        let dir = temp_dir("nomods");
        let (instance, cfg) = sample_instance(&dir);
        let dest = dir.join("pack.fmcpack");
        let report = export_with_lookup(
            &instance, &cfg, &dest, ModpackFormat::FmcPack, &[ExportSection::Config],
            &failing_lookup,
        )
        .unwrap();
        assert!(manifest_rows(&dest).is_empty());
        assert!(report.unlinked_mods.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unhosted_mods_are_reported_and_never_bundled() {
        let dir = temp_dir("unlinked");
        let (instance, cfg) = sample_instance(&dir);
        // Other launchers reject a row with no download, so mrpack drops
        // it; fmcpack keeps it for our importer to report.
        for (format, name, rows) in [
            (ModpackFormat::Mrpack, "pack.mrpack", 1),
            (ModpackFormat::FmcPack, "pack.fmcpack", 2),
        ] {
            let dest = dir.join(name);
            let report =
                export_with_lookup(&instance, &cfg, &dest, format, &MODS_AND_CONFIG, &fake_lookup)
                    .unwrap();
            assert_eq!(report.unlinked_mods, ["local.jar"]);
            assert_eq!(manifest_rows(&dest).len(), rows);
            let info = inspect_modpack_blocking(&dest).unwrap();
            assert!(info.entries.iter().all(|e| !e.ends_with(".jar")));
            assert!(info.entries.iter().any(|e| e == "overrides/config/a.cfg"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_lookup_fails_a_manifest_export_but_not_a_bundled_one() {
        let dir = temp_dir("offline");
        let (instance, cfg) = sample_instance(&dir);
        let manifest_dest = dir.join("pack.fmcpack");
        assert!(export_with_lookup(
            &instance, &cfg, &manifest_dest, ModpackFormat::FmcPack, &MODS_AND_CONFIG,
            &failing_lookup,
        )
        .is_err());
        assert!(!manifest_dest.exists());
        for (format, name) in [
            (ModpackFormat::Zip, "pack.zip"),
            (ModpackFormat::FmcZip, "pack.fmczip"),
        ] {
            export_with_lookup(
                &instance, &cfg, &dir.join(name), format, &MODS_AND_CONFIG, &failing_lookup,
            )
            .unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mod_files_match_by_extension_in_any_case() {
        for name in ["a.jar", "A.JAR", "a.jar.disabled", "old.zip", "old.litemod"] {
            assert!(is_mod_file(name), "{name}");
        }
        for name in ["a.jar.part", "notes.txt", "sub/config.json"] {
            assert!(!is_mod_file(name), "{name}");
        }
    }

    #[test]
    fn unlinked_warning_shortens_long_lists() {
        let report = |count: usize| ExportReport {
            path: PathBuf::new(),
            unlinked_mods: (0..count).map(|i| format!("{i}.jar")).collect(),
        };
        assert_eq!(report(0).unlinked_warning(), None);
        assert!(report(5).unlinked_warning().unwrap().contains("4.jar. Share"));
        assert!(report(7).unlinked_warning().unwrap().contains("4.jar +2 more. Share"));
    }

    #[test]
    fn version_files_picks_the_file_with_the_matching_hash() {
        let urls = parse_version_files(&json!({
            "bbb": { "files": [
                { "hashes": { "sha512": "aaa" }, "url": "https://cdn/primary.jar" },
                { "hashes": { "sha512": "bbb" }, "url": "https://cdn/wanted.jar" }
            ] }
        }));
        assert_eq!(urls.get("bbb").map(String::as_str), Some("https://cdn/wanted.jar"));
    }

    /// Exports a real mod and installs the pack again. Needs a network:
    /// `cargo test -p launcher-core -- --ignored modrinth_round_trip`.
    #[test]
    #[ignore = "downloads from Modrinth"]
    fn modrinth_round_trip_restores_the_mod() {
        const MOD_URL: &str = "https://cdn.modrinth.com/data/AANobbMI/versions/Q5eO2uNw/sodium-fabric-0.9.4%2Bmc26.4.jar";
        let dir = temp_dir("live");
        let instance = dir.join("pack");
        let jar = instance.join("minecraft/mods/sodium.jar");
        download_to_tmp_then_rename(MOD_URL, &jar).unwrap();
        let cfg = InstanceConfig::new_java("Pack", "Fabric", "26.4", "0.16.9", 1);
        for (format, name) in [
            (ModpackFormat::Mrpack, "pack.mrpack"),
            (ModpackFormat::FmcPack, "pack.fmcpack"),
        ] {
            let dest = dir.join(name);
            let exported =
                export_modpack_blocking(&instance, &cfg, &dest, format, &[ExportSection::Mods])
                    .unwrap();
            assert!(exported.unlinked_mods.is_empty());

            let target = dir.join(format!("imported-{name}"));
            let info = inspect_modpack_blocking(&dest).unwrap();
            let report = install_modpack_blocking(&target, &info, &|_, _| {}).unwrap();
            assert_eq!(report.downloaded, 1);
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            let restored = std::fs::read(target.join("minecraft/mods/sodium.jar")).unwrap();
            assert!(restored == std::fs::read(&jar).unwrap());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── CurseForge exports ────────────────────────────────────────────────

    #[test]
    fn a_curse_manifest_is_parsed_with_its_optional_files_out() {
        let raw = json!({
            "manifestType": "minecraftModpack",
            "version": "1.0.0",
            "name": "Fabulously Painted",
            "minecraft": {
                "version": "1.20.1",
                "modLoaders": [
                    { "id": "fabric-0.15.11", "primary": true },
                    { "id": "forge-47.2.0", "primary": false }
                ]
            },
            "files": [
                { "projectID": 306612, "fileID": 5250023, "required": true },
                { "projectID": 306612, "fileID": 5250024, "required": false },
                { "projectID": 411745, "fileID": 5250025 }
            ]
        });
        let manifest = parse_curse_manifest(&raw);
        assert_eq!(manifest.name, "Fabulously Painted");
        assert_eq!(manifest.version, "1.0.0");
        assert_eq!(manifest.game_version, "1.20.1");
        assert_eq!(manifest.loader, "Fabric");
        assert_eq!(manifest.loader_version, "0.15.11");
        // The optional file is out; the two required stay, held by IDs.
        assert_eq!(manifest.downloads.len(), 2);
        assert_eq!(manifest.downloads[0].curse, Some((306612, 5250023)));
        assert_eq!(manifest.downloads[1].curse, Some((411745, 5250025)));
        assert!(manifest.downloads.iter().all(|d| d.url.is_none()));
    }

    #[test]
    fn a_curse_export_installs_its_files_through_the_resolver() {
        let dir = temp_dir("curse-install");
        let manifest = json!({
            "manifestType": "minecraftModpack",
            "version": "1.0.0",
            "name": "Fabulously Painted",
            "minecraft": { "version": "1.20.1",
                "modLoaders": [ { "id": "fabric-0.15.11", "primary": true } ] },
            "files": [ { "projectID": 306612, "fileID": 5250023, "required": true } ]
        });
        let entries = vec![
            OutEntry {
                name: "manifest.json".into(),
                bytes: serde_json::to_vec(&manifest).unwrap(),
            },
            OutEntry {
                name: "overrides/config/example.toml".into(),
                bytes: b"title = \"Fabulous\"".to_vec(),
            },
        ];
        let dest = dir.join("curse.zip");
        write_zip(&entries, &dest).unwrap();

        let info = inspect_modpack_blocking(&dest).unwrap();
        assert_eq!(info.manifest.as_ref().unwrap().loader, "Fabric");

        // The resolver answers as the mirror would: file → name + URL. It
        // resolves without touching the network (the rows' download is
        // the shared path every manifest uses, covered elsewhere).
        let resolver = |ids: &[u32]| -> Result<HashMap<u32, (String, String)>> {
            assert_eq!(ids, &[5250023]);
            let mut out = HashMap::new();
            out.insert(
                5250023,
                ("fabulous-1.2.3.jar".into(), "https://example.com/f.jar".into()),
            );
            Ok(out)
        };
        let mut resolved = info.manifest.clone().unwrap().downloads;
        let files = resolver(&[5250023]).unwrap();
        let unresolved = apply_curse_resolution(&mut resolved, &files);
        assert_eq!(unresolved, 0);
        assert_eq!(resolved[0].path, "mods/fabulous-1.2.3.jar");
        assert_eq!(resolved[0].url.as_deref(), Some("https://example.com/f.jar"));

        // And the archive side installs: the override lands, the resolved
        // rows stay out of the extraction (they are downloads, not
        // entries).
        let instance = dir.join("instance");
        let report =
            install_modpack_blocking_with(&instance, &info, &|_, _| {}, &|_| Ok(HashMap::new()))
                .unwrap();
        assert_eq!(report.extracted, 1);
        // The offline resolver above answered nothing for this call, so
        // the file is reported — never fatal.
        assert_eq!(report.skipped_no_url, 1);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("5250023"));
        assert_eq!(
            std::fs::read_to_string(instance.join("minecraft/config/example.toml")).unwrap(),
            "title = \"Fabulous\""
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── Prism exports ────────────────────────────────────────────────────

    #[test]
    fn a_prism_export_inspects_and_installs() {
        let dir = temp_dir("prism");
        let entries = vec![
            OutEntry {
                name: "instance.cfg".into(),
                bytes: b"InstanceType=OneSix\r\nname=All the Mods\r\niconKey=default\r\n".to_vec(),
            },
            OutEntry {
                name: "mmc-pack.json".into(),
                bytes: br#"{"components": [
                    {"cachedName": "Minecraft", "cachedVersion": "1.20.1", "uid": "net.minecraft"},
                    {"cachedName": "Fabric Loader", "cachedVersion": "0.15.11", "uid": "net.fabricmc.fabric-loader"},
                    {"cachedName": "LWJGL 3", "cachedVersion": "3.3.2", "uid": "org.lwjgl3"}
                ]}"#.to_vec(),
            },
            OutEntry {
                name: ".minecraft/mods/sodium.jar".into(),
                bytes: b"jar".to_vec(),
            },
            OutEntry {
                name: ".minecraft/config/sodium-options.json".into(),
                bytes: b"{}".to_vec(),
            },
        ];
        let dest = dir.join("prism.zip");
        write_zip(&entries, &dest).unwrap();

        let info = inspect_modpack_blocking(&dest).unwrap();
        let manifest = info.manifest.as_ref().unwrap();
        assert_eq!(manifest.name, "All the Mods");
        assert_eq!(manifest.game_version, "1.20.1");
        assert_eq!(manifest.loader, "Fabric");
        assert_eq!(manifest.loader_version, "0.15.11");

        let instance = dir.join("instance");
        let report =
            install_modpack_blocking_with(&instance, &info, &|_, _| {}, &|_| Ok(HashMap::new()))
                .unwrap();
        assert_eq!(report.extracted, 2);
        assert_eq!(
            std::fs::read(instance.join("minecraft/mods/sodium.jar")).unwrap(),
            b"jar"
        );
        assert!(instance.join("minecraft/config/sodium-options.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── Bare zips ─────────────────────────────────────────────────────────

    #[test]
    fn a_bare_zip_falls_back_to_extracting_everything() {
        let dir = temp_dir("bare");
        let entries = vec![
            OutEntry {
                name: "mods/one.jar".into(),
                bytes: b"one".to_vec(),
            },
            OutEntry {
                name: "config/two.toml".into(),
                bytes: b"two".to_vec(),
            },
        ];
        let dest = dir.join("bare.zip");
        write_zip(&entries, &dest).unwrap();

        let info = inspect_modpack_blocking(&dest).unwrap();
        assert_eq!(info.format, ModpackFormat::Zip);
        assert!(info.manifest.is_none());

        let instance = dir.join("instance");
        let report =
            install_modpack_blocking_with(&instance, &info, &|_, _| {}, &|_| Ok(HashMap::new()))
                .unwrap();
        assert_eq!(report.extracted, 2);
        assert_eq!(
            std::fs::read(instance.join("minecraft/mods/one.jar")).unwrap(),
            b"one"
        );
        assert_eq!(
            std::fs::read_to_string(instance.join("minecraft/config/two.toml")).unwrap(),
            "two"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_curse_file_answer_is_parsed_and_the_unresolved_left_out() {
        let answer = json!({
            "data": [
                { "id": 5250023, "fileName": "fabulous-1.2.3.jar",
                  "downloadUrl": "https://example.com/f.jar" },
                { "id": 5250024, "fileName": "hidden.jar", "downloadUrl": "" },
                { "id": 5250025, "fileName": "gone.jar", "downloadUrl": null }
            ]
        });
        let files = parse_curse_files(&answer);
        assert_eq!(files.len(), 1);
        assert_eq!(
            files.get(&5250023).unwrap(),
            &("fabulous-1.2.3.jar".to_string(), "https://example.com/f.jar".to_string())
        );
    }
}
