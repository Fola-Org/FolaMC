//! `.hpack`, Horizon's modpack: a zip with `horizon-modpack.toml`, which pins
//! mods of the index by version and SHA-256, and optional `overrides/`.

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use crate::rust::content::package::Archive;
use crate::rust::index::{names, Requirement};

pub(crate) const MANIFEST: &str = "horizon-modpack.toml";
pub(crate) const FORMAT: u32 = 1;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    format: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "authors")]
    _authors: Vec<String>,
    /// The Minecraft version it is for.
    pub game: String,
    #[serde(default)]
    pub mods: Vec<PackMod>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackMod {
    pub id: String,
    pub version: String,
    pub sha256: String,
    #[serde(default = "on")]
    pub on: bool,
}

fn on() -> bool {
    true
}

impl Manifest {
    pub(crate) fn read(archive: &Archive) -> Result<Self> {
        let text = String::from_utf8(archive.read(MANIFEST, 1 << 20)?)
            .with_context(|| format!("{MANIFEST} is not text"))?;
        Self::parse(&text)
    }

    fn parse(text: &str) -> Result<Self> {
        let manifest: Manifest =
            toml::from_str(text).with_context(|| format!("{MANIFEST} could not be read"))?;
        ensure!(
            manifest.format == FORMAT,
            "the modpack uses format {}, which this FolaMC can't read. Update FolaMC.",
            manifest.format
        );
        ensure!(names::is_id(&manifest.id), "the modpack has no valid id");
        for entry in &manifest.mods {
            ensure!(
                names::is_id(&entry.id) && names::is_sha256(&entry.sha256) && !entry.version.is_empty(),
                "the modpack doesn't pin {:?} by version and SHA-256",
                entry.id
            );
        }
        names::ensure_distinct(manifest.mods.iter().map(|entry| entry.id.as_str()))?;
        Ok(manifest)
    }

    /// Its mods as the index lists them.
    pub(crate) fn requirements(&self) -> Vec<Requirement> {
        self.mods
            .iter()
            .map(|entry| Requirement {
                id: entry.id.clone(),
                version: entry.version.clone(),
                sha256: entry.sha256.clone(),
            })
            .collect()
    }
}
