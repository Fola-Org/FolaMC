//! What an instance holds: the files the launcher installed, which it keeps
//! a record of, and the ones the player put there.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::package::{self, ModInfo, MOD_MANIFEST};
use super::switches;
use crate::rust::index::{sha256_hex, write_atomic, ContentKind, Provider, MAX_FILE_BYTES};

/// Beside `instance.json`, out of the game's folder.
const RECORD_FILE: &str = "horizon-content.json";
pub(crate) const MODS_DIR: &str = "horizon-mods";
pub(crate) const NATIVE_DIR: &str = "horizon-native-mods";
pub(crate) const RESOURCE_PACKS_DIR: &str = "resourcepacks";
pub(crate) const SHADERS_DIR: &str = "shaderpacks";
const SAVES_DIR: &str = "saves";
const DATA_PACKS_DIR: &str = "datapacks";

/// Where an installed file came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// Relative to the game folder, `/`-separated.
    pub file: String,
    pub provider: Provider,
    pub id: String,
    pub kind: ContentKind,
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub signed: bool,
    /// The modpack that pins it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<String>,
    /// Why it was taken down, once that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked: Option<String>,
}

impl Entry {
    /// Whether the file is still the one that was installed.
    pub(crate) fn is_unchanged(&self, game: &Path) -> bool {
        std::fs::read(game.join(&self.file)).is_ok_and(|bytes| sha256_hex(&bytes) == self.sha256)
    }

    /// The world a data pack is in.
    pub(crate) fn world(&self) -> Option<&str> {
        self.file.strip_prefix("saves/")?.split('/').next()
    }
}

/// `<instance>/horizon-content.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Record {
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl Record {
    pub(crate) fn load(instance: &Path) -> Result<Self> {
        let path = instance.join(RECORD_FILE);
        match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .with_context(|| format!("{} could not be read", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub(crate) fn save(&self, instance: &Path) -> Result<()> {
        write_atomic(&instance.join(RECORD_FILE), &serde_json::to_vec_pretty(self)?)
    }

    pub(crate) fn find(&self, id: &str, world: Option<&str>) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id && e.world() == world)
    }

    pub(crate) fn at(&self, file: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.file == file)
    }

    /// The record with `entry` in place of the older one of the same project.
    pub(crate) fn with(&self, entry: Entry) -> Self {
        let mut entries = self.without(&entry.id, entry.world()).entries;
        entries.push(entry);
        Self { entries }
    }

    pub(crate) fn without(&self, id: &str, world: Option<&str>) -> Self {
        let mut entries = self.entries.clone();
        entries.retain(|e| e.id != id || e.world() != world);
        Self { entries }
    }
}

/// One mod or pack in an instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledContent {
    /// Relative to the game folder; names it in the other calls.
    pub file: String,
    /// A mod's or project's id. None: a pack added by hand that has none, or
    /// a mod file that can't be read.
    pub id: Option<String>,
    pub kind: ContentKind,
    pub name: String,
    /// Empty when unknown.
    pub version: String,
    /// None: it has no switch (data packs are switched in the game).
    pub enabled: Option<bool>,
    /// None: added by hand.
    pub provider: Option<Provider>,
    /// Runs with full access to the computer once it is built in.
    pub native: bool,
    pub signed: bool,
    /// The modpack that pins its version.
    pub pack: Option<String>,
    /// Why it was taken down and turned off.
    pub revoked: Option<String>,
}

/// Everything in the instance, recorded files first.
pub(crate) fn list(instance: &Path) -> Result<Vec<InstalledContent>> {
    let game = instance.join("minecraft");
    let record = Record::load(instance)?;
    let recorded = record
        .entries
        .iter()
        .filter(|entry| game.join(&entry.file).is_file())
        .map(|entry| from_entry(&game, entry));
    let by_hand = local_files(&game)?
        .into_iter()
        .filter(|(file, _)| record.at(file).is_none())
        .map(|(file, kind)| from_local(&game, file, kind));
    recorded.chain(by_hand).collect()
}

pub(crate) fn from_entry(game: &Path, entry: &Entry) -> Result<InstalledContent> {
    Ok(InstalledContent {
        file: entry.file.clone(),
        id: Some(entry.id.clone()),
        kind: entry.kind,
        name: entry.name.clone(),
        version: entry.version.clone(),
        enabled: is_enabled(game, entry.kind, Some(&entry.id), &entry.file)?,
        provider: Some(entry.provider),
        native: entry.kind == ContentKind::NativeMod,
        signed: entry.signed,
        pack: entry.pack.clone(),
        revoked: entry.revoked.clone(),
    })
}

fn from_local(game: &Path, file: String, kind: ContentKind) -> Result<InstalledContent> {
    let info = if kind.is_mod() { read_mod(&game.join(&file)).ok() } else { None };
    let kind = match &info {
        Some(info) if info.native => ContentKind::NativeMod,
        Some(_) => ContentKind::Mod,
        None => kind,
    };
    let id = match kind {
        ContentKind::Shader => package::shader_id(&game.join(&file)).ok(),
        _ => info.as_ref().map(|info| info.id.clone()),
    };
    Ok(InstalledContent {
        enabled: is_enabled(game, kind, id.as_deref(), &file)?,
        name: info
            .as_ref()
            .map(|info| info.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| file_name(&file).to_owned()),
        version: info.map(|info| info.version).unwrap_or_default(),
        native: kind == ContentKind::NativeMod,
        id,
        kind,
        file,
        provider: None,
        signed: false,
        pack: None,
        revoked: None,
    })
}

pub(crate) fn file_name(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

fn is_enabled(game: &Path, kind: ContentKind, id: Option<&str>, file: &str) -> Result<Option<bool>> {
    Ok(match (kind, id) {
        (ContentKind::Mod | ContentKind::NativeMod, Some(id)) => {
            Some(switches::ModSwitches::read(game)?.is_on(id))
        }
        (ContentKind::ResourcePack, _) => {
            Some(switches::is_resource_pack_on(game, file_name(file))?)
        }
        (ContentKind::Shader | ContentKind::ShaderPack, _) => {
            Some(switches::is_shader_on(game, file_name(file), id)?)
        }
        _ => None,
    })
}

/// Turns content on or off. False: this kind has no switch here.
pub(crate) fn switch(
    game: &Path,
    kind: ContentKind,
    id: Option<&str>,
    file: &str,
    on: bool,
) -> Result<bool> {
    match (kind, id) {
        (ContentKind::Mod | ContentKind::NativeMod, Some(id)) => switches::set_mod(game, id, on)?,
        (ContentKind::ResourcePack, _) => switches::set_resource_pack(game, file_name(file), on)?,
        (ContentKind::Shader | ContentKind::ShaderPack, _) => {
            switches::set_shader(game, file_name(file), id, on)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// A mod's manifest, from its file or folder.
pub(crate) fn read_mod(path: &Path) -> Result<ModInfo> {
    if path.is_dir() {
        return ModInfo::parse(&std::fs::read_to_string(path.join(MOD_MANIFEST))?);
    }
    let size = std::fs::metadata(path)?.len();
    anyhow::ensure!(size <= MAX_FILE_BYTES, "the mod is too big");
    ModInfo::from_package(&std::fs::read(path)?)
}

/// The mods and packs the game would find, as (file, kind). The kind of a
/// mod is a guess from its folder until its manifest is read.
pub(crate) fn local_files(game: &Path) -> Result<Vec<(String, ContentKind)>> {
    let mut found = Vec::new();
    for (dir, kind) in [(MODS_DIR, ContentKind::Mod), (NATIVE_DIR, ContentKind::NativeMod)] {
        for name in names_in(&game.join(dir))? {
            let path = game.join(dir).join(&name);
            if has_extension(&name, "hmod") || path.join(MOD_MANIFEST).is_file() {
                found.push((format!("{dir}/{name}"), kind));
            }
        }
    }
    for name in names_in(&game.join(RESOURCE_PACKS_DIR))? {
        if is_pack(&game.join(RESOURCE_PACKS_DIR), &name) {
            found.push((format!("{RESOURCE_PACKS_DIR}/{name}"), ContentKind::ResourcePack));
        }
    }
    for name in names_in(&game.join(SHADERS_DIR))? {
        let path = game.join(SHADERS_DIR).join(&name);
        let horizon = has_extension(&name, "hshader") || path.join("horizon-shaders.toml").is_file();
        if horizon || has_extension(&name, "zip") || path.join("shaders").is_dir() {
            let kind = if horizon { ContentKind::Shader } else { ContentKind::ShaderPack };
            found.push((format!("{SHADERS_DIR}/{name}"), kind));
        }
    }
    for world in names_in(&game.join(SAVES_DIR))? {
        let dir = format!("{SAVES_DIR}/{world}/{DATA_PACKS_DIR}");
        for name in names_in(&game.join(&dir))? {
            if is_pack(&game.join(&dir), &name) {
                found.push((format!("{dir}/{name}"), ContentKind::DataPack));
            }
        }
    }
    Ok(found)
}

pub(crate) fn data_pack_dir(world: &str) -> String {
    format!("{SAVES_DIR}/{world}/{DATA_PACKS_DIR}")
}

fn is_pack(dir: &Path, name: &str) -> bool {
    has_extension(name, "zip") || dir.join(name).join("pack.mcmeta").is_file()
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// Sorted names in a folder, hidden ones left out; none when it is missing.
fn names_in(dir: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) if !dir.is_dir() => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    Ok(names)
}
