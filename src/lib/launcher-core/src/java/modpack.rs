//! Modpack import + export for `.mrpack`, `.zip`, `.fmcpack` and
//! `.fmczip`.
//!
//! | Format     | Layout |
//! | :---      | :--- |
//! | `.mrpack`  | Modrinth's format: `modrinth.index.json` + `overrides/` — the jars are NOT bundled (the manifest's `files[]` lists them with URLs). |
//! | `.fmcpack` | FolaMC's own manifest pack — same layout as mrpack (`modrinth.index.json` + `overrides/`, no jars). |
//! | `.zip`     | A bundled pack: everything (jars included) under `minecraft/` — the instance's own folder layout. |
//! | `.fmczip`  | FolaMC's bundled pack — same as zip, plus the `fola.instance.json` marker so import restores the exact instance. |
//!
//! Export writes the same four shapes; import inspects whichever it is
//! given and installs it into an instance folder (game dir =
//! `<instance>/minecraft`).

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde_json::{json, Value};
use sha1_smol::Sha1;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::java::instances::InstanceConfig;
use crate::java::javamanager::{crc32, parse_zip_entries, safe_join, ZipEntry};

/// The four supported modpack shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModpackFormat {
    Mrpack,
    FmcPack,
    Zip,
    FmcZip,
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
            _ => None,
        }
    }

    /// True when the jars ride inside the archive (zip / fmczip).
    pub fn bundles_jars(self) -> bool {
        matches!(self, Self::Zip | Self::FmcZip)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mrpack => "MRPACK",
            Self::FmcPack => "FMCPACK",
            Self::Zip => "ZIP",
            Self::FmcZip => "FMCZIP",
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
    /// Present for mrpack/fmcpack (and for a bundled export that carried
    /// a `fola.instance.json`).
    pub manifest: Option<ModpackManifest>,
    /// True when the archive carries its jars inside.
    pub bundles_jars: bool,
    /// The parsed instance marker (fola.instance.json) when present.
    pub instance_cfg: Option<InstanceConfig>,
    /// Every entry in the archive (paths only — used by install).
    pub entries: Vec<String>,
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
fn read_zip_entry(data: &[u8], entry: &ZipEntry) -> Result<Vec<u8>> {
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
    } else if !format.bundles_jars() {
        bail!("the {} has no modrinth.index.json manifest", format.label());
    }
    Ok(info)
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
/// and manifest `files[]` paths land under it too.
pub fn install_modpack_blocking(
    instance_dir: &Path,
    info: &ModpackInfo,
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<InstallReport> {
    let data = std::fs::read(&info.path)
        .with_context(|| format!("reading {}", info.path.display()))?;
    let parsed = parse_zip_entries(&data)?;
    let game_dir = instance_dir.join("minecraft");
    std::fs::create_dir_all(&game_dir)?;
    let mut report = InstallReport::default();

    // 1. Extract the bundled content.
    //    - manifest packs: `overrides/<p>` → `minecraft/<p>`
    //    - bundled packs:  `minecraft/<p>` → `minecraft/<p>` (plus the
    //      marker files at the root, which are skipped).
    for entry in &parsed {
        let name = entry.name.as_str();
        if name.ends_with('/') {
            continue;
        }
        let relative = if let Some(rest) = name.strip_prefix("overrides/") {
            rest.to_string()
        } else if let Some(rest) = name.strip_prefix("minecraft/") {
            rest.to_string()
        } else {
            // Root files of the archive: fola.instance.json (already
            // handled by inspect) or stray files — not instance content.
            continue;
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
        let total = manifest.downloads.len();
        for (idx, download) in manifest.downloads.iter().enumerate() {
            on_progress(idx, total.max(1));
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
struct OutEntry {
    name: String,
    bytes: Vec<u8>,
}

/// A hand-rolled zip writer: local headers (deflate) + central directory
/// + EOCD — the same shape `parse_zip_entries` reads back, and standard
/// enough for every other zip tool.
fn write_zip(entries: &[OutEntry], dest: &Path) -> Result<()> {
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

/// The mrpack-style manifest for an export: one `files[]` row per
/// included mod (sha1 + size; `downloads` stays empty — the jars are
/// referenced, not bundled).
fn build_manifest(cfg: &InstanceConfig, mods: &[(String, Vec<u8>)]) -> Value {
    let files: Vec<Value> = mods
        .iter()
        .map(|(path, bytes)| {
            let mut hasher = Sha1::new();
            hasher.update(bytes);
            json!({
                "path": path,
                "hashes": { "sha1": hasher.digest().to_string() },
                "env": { "client": "required", "server": "unsupported" },
                "downloads": [],
                "fileSize": bytes.len(),
            })
        })
        .collect();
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

/// Export an instance as one of the four modpack formats.
pub fn export_modpack_blocking(
    instance_dir: &Path,
    cfg: &InstanceConfig,
    dest: &Path,
    format: ModpackFormat,
    sections: &[ExportSection],
) -> Result<PathBuf> {
    let game_dir = instance_dir.join("minecraft");
    let mods_dir = game_dir.join("mods");
    let mut mods = Vec::new();
    walk_files(&mods_dir, &mut mods);
    let mods: Vec<(String, Vec<u8>)> = mods
        .into_iter()
        .filter_map(|(rel, path)| std::fs::read(&path).ok().map(|b| (rel, b)))
        .collect();

    let mut entries: Vec<OutEntry> = Vec::new();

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
        let manifest = build_manifest(cfg, &mods);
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
    Ok(dest.to_path_buf())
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
        assert!(ModpackFormat::Mrpack.bundles_jars() == false);
        assert!(ModpackFormat::FmcPack.bundles_jars() == false);
        assert!(ModpackFormat::Zip.bundles_jars());
        assert!(ModpackFormat::FmcZip.bundles_jars());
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

    #[test]
    fn mrpack_export_carries_a_manifest_without_the_jars() {
        let dir = temp_dir("mr");
        let instance = dir.join("pack");
        let game = instance.join("minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("mods/sodium.jar"), b"fake jar bytes").unwrap();
        std::fs::write(game.join("config/a.cfg"), b"a=1").unwrap();

        let cfg = InstanceConfig::new_java("Pack", "Fabric", "1.21.4", "0.16.9", 1);
        let dest = dir.join("pack.mrpack");
        export_modpack_blocking(
            &instance,
            &cfg,
            &dest,
            ModpackFormat::Mrpack,
            &[ExportSection::Mods, ExportSection::Config],
        )
        .unwrap();

        let info = inspect_modpack_blocking(&dest).unwrap();
        assert_eq!(info.format, ModpackFormat::Mrpack);
        assert!(!info.bundles_jars);
        let manifest = info.manifest.as_ref().unwrap();
        assert_eq!(manifest.loader, "Fabric");
        assert_eq!(manifest.game_version, "1.21.4");
        assert_eq!(manifest.downloads.len(), 1);
        // The jar itself is referenced, not bundled.
        assert!(info.entries.iter().all(|e| e != "overrides/mods/sodium.jar"));
        // Overrides carry the config.
        assert!(info.entries.iter().any(|e| e == "overrides/config/a.cfg"));

        let target = dir.join("imported");
        std::fs::create_dir_all(&target).unwrap();
        let report = install_modpack_blocking(&target, &info, &|_, _| {}).unwrap();
        assert!(report.downloaded == 0);
        assert_eq!(report.skipped_no_url, 1);
        assert!(target.join("minecraft/config/a.cfg").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
