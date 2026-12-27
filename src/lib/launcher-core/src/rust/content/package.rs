//! What a downloaded file is and whether it is the one the index describes.
//! Everything here is read from bytes in memory; nothing is run.

use anyhow::{bail, ensure, Context, Result};
use flate2::read::DeflateDecoder;
use std::io::Read;

use crate::java::javamanager::{crc32, parse_zip_entries, ZipEntry};
use crate::rust::index::{
    names, sha256_hex, ContentKind, Index, Project, Requirement, Version,
};
use crate::rust::modpack::hpack;

pub(crate) const MOD_MANIFEST: &str = "horizon-mod.toml";
const SHADER_MANIFEST: &str = "horizon-shaders.toml";
const PACK_META: &str = "pack.mcmeta";
const MAX_MANIFEST_BYTES: u64 = 32 << 20;

/// A zip in memory, with entry names that stay inside a folder.
pub(crate) struct Archive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntry>,
}

impl<'a> Archive<'a> {
    pub(crate) fn open(data: &'a [u8]) -> Result<Self> {
        let entries = parse_zip_entries(data).context("the file is not a readable zip")?;
        ensure!(!entries.is_empty(), "the file is an empty zip");
        for entry in &entries {
            let name = &entry.name;
            ensure!(
                !name.starts_with('/')
                    && !name.contains(['\\', ':', '\0'])
                    && !name.split('/').any(|part| part == ".."),
                "the file holds an unsafe path: {name:?}"
            );
        }
        Ok(Self { data, entries })
    }

    /// The paths of its files, folders left out.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str()).filter(|name| !name.ends_with('/'))
    }

    /// Also refuses paths that only some systems could store.
    pub(crate) fn ensure_portable(&self) -> Result<()> {
        for name in self.files() {
            names::relative_path(name)?;
        }
        names::ensure_distinct(self.files())
    }

    fn has_folder(&self, folder: &str) -> bool {
        self.entries.iter().any(|e| e.name.starts_with(folder))
    }

    /// One file's bytes; `limit` bounds what is really unpacked.
    pub(crate) fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.name == name)
            .with_context(|| format!("{name} is missing"))?;
        ensure!(entry.uncompressed_size <= limit, "{name} is too big");
        let raw = usize::try_from(entry.data_offset)
            .ok()
            .zip(usize::try_from(entry.compressed_size).ok())
            .and_then(|(start, size)| self.data.get(start..start.checked_add(size)?))
            .with_context(|| format!("{name} is cut off"))?;
        let bytes = match entry.method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::new();
                DeflateDecoder::new(raw)
                    .take(entry.uncompressed_size + 1)
                    .read_to_end(&mut out)
                    .with_context(|| format!("{name} is damaged"))?;
                out
            }
            method => bail!("{name} uses an unsupported zip method ({method})"),
        };
        ensure!(
            bytes.len() as u64 == entry.uncompressed_size && crc32(&bytes) == entry.crc,
            "{name} is damaged"
        );
        Ok(bytes)
    }

    fn read_toml(&self, name: &str) -> Result<toml::Table> {
        let text = String::from_utf8(self.read(name, MAX_MANIFEST_BYTES)?)
            .with_context(|| format!("{name} is not text"))?;
        parse_toml(name, &text)
    }
}

fn parse_toml(name: &str, text: &str) -> Result<toml::Table> {
    text.parse().with_context(|| format!("{name} could not be read"))
}

/// A mod's own manifest, as far as the launcher needs it.
#[derive(Clone, Debug)]
pub(crate) struct ModInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub native: bool,
    table: toml::Table,
}

impl ModInfo {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let table = parse_toml(MOD_MANIFEST, text)?;
        let id = text_of(&table, "id");
        ensure!(names::is_id(&id), "{MOD_MANIFEST} has no valid id");
        Ok(Self {
            id,
            name: text_of(&table, "name"),
            version: text_of(&table, "version"),
            native: table.contains_key("native"),
            table,
        })
    }

    pub(crate) fn from_package(bytes: &[u8]) -> Result<Self> {
        let archive = Archive::open(bytes)?;
        let text = String::from_utf8(archive.read(MOD_MANIFEST, MAX_MANIFEST_BYTES)?)
            .with_context(|| format!("{MOD_MANIFEST} is not text"))?;
        Self::parse(&text)
    }

    /// The API line, or a native mod's pins, as the index writes them.
    fn api(&self) -> String {
        match self.table.get("native").and_then(toml::Value::as_table) {
            Some(native) => format!(
                "native-1/{}/{}",
                text_of(native, "horizon"),
                text_of(native, "mixins")
            ),
            None => text_of(&self.table, "api"),
        }
    }

    pub(crate) fn required_ids(&self) -> Vec<&str> {
        let table = self.table.get("dependencies").and_then(toml::Value::as_table);
        let mut ids: Vec<&str> = table
            .into_iter()
            .flatten()
            .filter(|(_, dep)| dep.get("optional").and_then(toml::Value::as_bool) != Some(true))
            .map(|(id, _)| id.as_str())
            .collect();
        ids.sort_unstable();
        ids
    }
}

/// The id of a Horizon shader pack, from its file or folder.
pub(crate) fn shader_id(path: &std::path::Path) -> Result<String> {
    let manifest = if path.is_dir() {
        parse_toml(SHADER_MANIFEST, &std::fs::read_to_string(path.join(SHADER_MANIFEST))?)?
    } else {
        Archive::open(&std::fs::read(path)?)?.read_toml(SHADER_MANIFEST)?
    };
    let id = text_of(&manifest, "id");
    ensure!(names::is_id(&id), "{SHADER_MANIFEST} has no valid id");
    Ok(id)
}

/// Checks that a file of the player's is a pack of this kind.
pub(crate) fn check_local_pack(kind: ContentKind, bytes: &[u8]) -> Result<()> {
    let archive = Archive::open(bytes)?;
    let needed: &[&str] = match kind {
        ContentKind::Shader => &[SHADER_MANIFEST],
        ContentKind::ShaderPack => &["shaders/"],
        ContentKind::DataPack => &[PACK_META, "data/"],
        _ => &[PACK_META],
    };
    for name in needed {
        let there = match name.ends_with('/') {
            true => archive.has_folder(name),
            false => archive.files().any(|file| file == *name),
        };
        ensure!(there, "it has no {name}");
    }
    Ok(())
}

fn text_of(table: &toml::Table, key: &str) -> String {
    table.get(key).and_then(toml::Value::as_str).unwrap_or_default().to_owned()
}

/// Every check a file must pass before it reaches an instance: size, hash,
/// takedowns, the author's signature, and what the file says about itself.
pub(crate) fn check(index: &Index, project: &Project, version: &Version, bytes: &[u8]) -> Result<()> {
    let name = &project.name;
    let hash = sha256_hex(bytes);
    ensure!(
        bytes.len() as u64 == version.file.size && hash == version.file.sha256,
        "{name} is not the file the Horizon index lists, so it was not installed."
    );
    if let Some(reason) = index.revoked_reason(&project.id, &hash) {
        bail!("{name} was taken down: {reason}");
    }
    check_signature(project, version, bytes)?;
    let archive = Archive::open(bytes).with_context(|| format!("{name} can't be installed"))?;
    check_contents(project, version, &archive, bytes)
        .with_context(|| format!("{name} doesn't match its page in the Horizon index"))
}

fn check_signature(project: &Project, version: &Version, bytes: &[u8]) -> Result<()> {
    let (key, signature) = match (&project.key, &version.file.signature) {
        (None, None) => return Ok(()),
        (Some(key), Some(signature)) => (key, signature),
        _ => bail!("{}'s signature and key don't belong together.", project.name),
    };
    let valid = minisign_verify::PublicKey::from_base64(key.trim())
        .and_then(|key| {
            let signature = minisign_verify::Signature::decode(signature)?;
            key.verify(bytes, &signature, true)
        })
        .is_ok();
    ensure!(
        valid,
        "{} is not signed by its author, so it was not installed.",
        project.name
    );
    Ok(())
}

fn check_contents(project: &Project, version: &Version, archive: &Archive, bytes: &[u8]) -> Result<()> {
    match project.kind {
        ContentKind::Mod | ContentKind::NativeMod => {
            archive.ensure_portable()?;
            check_mod(project, version, &ModInfo::from_package(bytes)?)
        }
        ContentKind::Modpack => {
            let manifest = hpack::Manifest::read(archive)?;
            let pins: Vec<Requirement> = manifest.requirements();
            let same = same_identity(project, version, &manifest.id, &manifest.version)
                && version.api == hpack::FORMAT.to_string()
                && manifest.game == version.game
                && pins == version.requires;
            ensure!(same, "its {} says something else", hpack::MANIFEST);
            Ok(())
        }
        ContentKind::Shader => {
            let manifest = archive.read_toml(SHADER_MANIFEST)?;
            let same = same_identity(project, version, &text_of(&manifest, "id"), &text_of(&manifest, "version"))
                && text_of(&manifest, "api") == version.api;
            ensure!(same, "its {SHADER_MANIFEST} says something else");
            Ok(())
        }
        ContentKind::ShaderPack => {
            ensure!(archive.has_folder("shaders/"), "it has no shaders folder");
            Ok(())
        }
        ContentKind::ResourcePack => check_pack_format(version, archive),
        ContentKind::DataPack => {
            ensure!(archive.has_folder("data/"), "it has no data folder");
            check_pack_format(version, archive)
        }
    }
}

fn same_identity(project: &Project, version: &Version, id: &str, name: &str) -> bool {
    project.id == id && version.version == name
}

fn check_mod(project: &Project, version: &Version, info: &ModInfo) -> Result<()> {
    ensure!(
        info.native == project.is_native(),
        "one is a native mod and the other is not"
    );
    let mut same = same_identity(project, version, &info.id, &info.version) && info.api() == version.api;
    if info.native {
        let native = info.table.get("native").and_then(toml::Value::as_table);
        same &= native.is_some_and(|native| text_of(native, "game") == version.game);
    } else {
        let side = info.table.get("side").and_then(toml::Value::as_str).unwrap_or("both");
        same &= version.side.as_deref() == Some(side) && capabilities(info) == sorted(&version.capabilities);
        same &= version.wasm.is_none() || info.table.contains_key("wasm");
    }
    if !version.dependencies.is_empty() {
        let mut listed: Vec<&str> = version.dependencies.iter().map(|d| d.id.as_str()).collect();
        listed.sort_unstable();
        same &= listed == info.required_ids();
    }
    ensure!(same, "its {MOD_MANIFEST} says something else");
    Ok(())
}

fn capabilities(info: &ModInfo) -> Vec<String> {
    let listed: Vec<String> = info
        .table
        .get("capabilities")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| c.as_str().unwrap_or_default().to_owned())
        .collect();
    sorted(&listed)
}

fn sorted(list: &[String]) -> Vec<String> {
    let mut list = list.to_vec();
    list.sort_unstable();
    list
}

/// `pack_format`, or `min_format` in newer packs; `[97, 1]` is `97.1`.
fn check_pack_format(version: &Version, archive: &Archive) -> Result<()> {
    let meta: serde_json::Value = serde_json::from_slice(&archive.read(PACK_META, 1 << 20)?)
        .with_context(|| format!("its {PACK_META} could not be read"))?;
    let pack = meta.get("pack").filter(|pack| pack.is_object());
    let pack = pack.with_context(|| format!("its {PACK_META} has no pack"))?;
    let format = ["pack_format", "min_format"]
        .iter()
        .find_map(|key| pack.get(key).filter(|value| !value.is_null()));
    let format = match format {
        Some(serde_json::Value::Array(parts)) => {
            parts.iter().map(ToString::to_string).collect::<Vec<_>>().join(".")
        }
        Some(other) => other.to_string(),
        None => String::new(),
    };
    ensure!(format == version.api, "its pack format is {format:?}");
    Ok(())
}
