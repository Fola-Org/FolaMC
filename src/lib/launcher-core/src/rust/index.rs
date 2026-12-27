//! Horizon's mod index: fetching, caching and searching it.
//!
//! The index is one JSON file listing every reviewed project with its
//! versions, and the files that were taken down. [`load_index_blocking`]
//! gives an [`Index`]; browsing it, picking versions and installing from it
//! need no further index requests.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::java::catalog::CatalogKind;

mod fetch;
pub(crate) mod names;
mod parse;
mod resolve;
mod search;
pub(crate) mod semver;

pub(crate) use fetch::{download_file, sha256_hex, write_atomic};
pub use fetch::{
    cached_index_blocking, load_index_blocking, load_index_from, Endpoints, IndexOrigin,
    LoadedIndex,
};
pub(crate) use parse::check_requirement;
pub use resolve::Pick;
pub use search::{HorizonItem, SearchPage, SearchQuery, SortBy};

/// The index format this launcher reads.
pub const SCHEMA: u32 = 1;
/// The biggest file the index may list.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// The content mod API and the shader API that Horizon serves.
pub const MOD_API: &str = "0.2";
pub const SHADER_API: &str = "0.2";
/// What every Sunrise action answers in this version.
pub const SUNRISE_NOT_YET: &str = "Sunrise is coming in 0.1.3.";
/// (made for, plays on): packages of these games are also offered on the
/// next one. Never inferred from version numbers.
pub const PREVIOUS_GAMES: [(&str, &str); 2] = [("26.4", "26.4.1"), ("26.3", "26.4.1")];

/// Where mods, shaders and modpacks for the Rust engine come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Horizon,
    Sunrise,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::Horizon, Provider::Sunrise];

    pub fn label(self) -> &'static str {
        match self {
            Provider::Horizon => "Horizon",
            Provider::Sunrise => "Sunrise",
        }
    }

    pub fn is_available(self) -> bool {
        self == Provider::Horizon
    }

    /// Fails with [`SUNRISE_NOT_YET`] for a provider without an index yet.
    pub fn ensure_available(self) -> Result<()> {
        if !self.is_available() {
            bail!(SUNRISE_NOT_YET);
        }
        Ok(())
    }
}

/// What a project is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContentKind {
    /// Content or WebAssembly; the game runs it in a sandbox.
    #[serde(rename = "mod")]
    Mod,
    /// Rust source that is built into the game: full access to the computer.
    #[serde(rename = "native-mod")]
    NativeMod,
    #[serde(rename = "modpack")]
    Modpack,
    #[serde(rename = "resourcepack")]
    ResourcePack,
    /// Horizon's own shader format (`.hshader`).
    #[serde(rename = "shader")]
    Shader,
    /// A `shaders/` folder zip.
    #[serde(rename = "shaderpack")]
    ShaderPack,
    #[serde(rename = "datapack")]
    DataPack,
}

impl ContentKind {
    fn from_name(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::from(name)).ok()
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentKind::Mod => "Mod",
            ContentKind::NativeMod => "Native mod",
            ContentKind::Modpack => "Modpack",
            ContentKind::ResourcePack => "Resource pack",
            ContentKind::Shader | ContentKind::ShaderPack => "Shader pack",
            ContentKind::DataPack => "Data pack",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ContentKind::Mod | ContentKind::NativeMod => "hmod",
            ContentKind::Modpack => "hpack",
            ContentKind::Shader => "hshader",
            ContentKind::ResourcePack | ContentKind::ShaderPack | ContentKind::DataPack => "zip",
        }
    }

    /// The browser tab this kind is listed under.
    pub fn catalog_kind(self) -> CatalogKind {
        match self {
            ContentKind::Mod | ContentKind::NativeMod => CatalogKind::Mod,
            ContentKind::Modpack => CatalogKind::Modpack,
            ContentKind::ResourcePack => CatalogKind::ResourcePack,
            ContentKind::Shader | ContentKind::ShaderPack => CatalogKind::Shader,
            ContentKind::DataPack => CatalogKind::DataPack,
        }
    }

    pub fn is_mod(self) -> bool {
        matches!(self, ContentKind::Mod | ContentKind::NativeMod)
    }
}

/// One project page of the index.
#[derive(Clone, Debug, Deserialize)]
pub struct Project {
    pub id: String,
    pub kind: ContentKind,
    pub name: String,
    pub summary: String,
    /// Markdown.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub license: String,
    pub source: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub screenshots: Vec<String>,
    /// The author's minisign key. None: the files are unsigned.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub stars: u64,
    /// `YYYY-MM-DD` of the newest version; empty when unknown.
    #[serde(default)]
    pub updated: String,
    /// Newest first, never empty.
    #[serde(skip)]
    pub versions: Vec<Version>,
}

impl Project {
    pub fn version(&self, version: &str) -> Option<&Version> {
        self.versions.iter().find(|v| v.version == version)
    }

    pub fn is_native(&self) -> bool {
        self.kind == ContentKind::NativeMod
    }

    pub fn is_signed(&self) -> bool {
        self.key.is_some()
    }
}

/// One published version of a project.
#[derive(Clone, Debug, Deserialize)]
pub struct Version {
    pub version: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub changelog: String,
    /// A mod's or shader's API line, a native mod's pins, a pack's format.
    pub api: String,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// The Minecraft version it was made for.
    pub game: String,
    #[serde(default)]
    pub(crate) requires: Vec<Requirement>,
    #[serde(default)]
    pub(crate) dependencies: Vec<Requirement>,
    #[serde(default)]
    pub(crate) wasm: Option<Wasm>,
    pub file: RemoteFile,
}

impl Version {
    /// Required projects: a modpack's pinned mods, a mod's dependencies.
    pub fn requirements(&self) -> &[Requirement] {
        if self.dependencies.is_empty() {
            &self.requires
        } else {
            &self.dependencies
        }
    }
}

/// A project another one needs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Requirement {
    pub id: String,
    /// The exact version when `sha256` is set, else a version range
    /// (empty: any version).
    pub version: String,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Wasm {
    #[serde(default)]
    denied_calls: Vec<String>,
    #[serde(default)]
    unused_denied_calls: Vec<String>,
    #[serde(default)]
    legacy_transport: bool,
}

impl Wasm {
    fn loads(&self) -> bool {
        !self.legacy_transport
            && self
                .denied_calls
                .iter()
                .all(|call| self.unused_denied_calls.contains(call))
    }
}

/// A downloadable file, pinned by size and hash.
#[derive(Clone, Debug, Deserialize)]
pub struct RemoteFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
    /// The `.minisig` text.
    #[serde(default)]
    pub signature: Option<String>,
}

/// A file taken down, or every version of `id` when `sha256` is None.
#[derive(Clone, Debug, Deserialize)]
pub struct Revoked {
    pub id: String,
    #[serde(default)]
    pub sha256: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub date: String,
}

/// An entry that breaks the index's rules and was left out.
#[derive(Clone, Debug)]
pub struct Skipped {
    pub id: String,
    /// None: the whole project or takedown.
    pub version: Option<String>,
    pub reason: String,
}

/// A checked index.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub generated: String,
    pub projects: Vec<Project>,
    pub revoked: Vec<Revoked>,
    pub skipped: Vec<Skipped>,
    pub(crate) endpoints: Endpoints,
}

impl Index {
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// Why this file was taken down, if it was.
    pub fn revoked_reason(&self, id: &str, sha256: &str) -> Option<&str> {
        self.revoked
            .iter()
            .find(|r| {
                r.id == id
                    && r.sha256
                        .as_ref()
                        .map_or(true, |hash| hash.eq_ignore_ascii_case(sha256))
            })
            .map(|r| r.reason.as_str())
    }
}
