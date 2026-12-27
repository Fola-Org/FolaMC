//! `.hfmc`, FolaMC's modpack for Horizon instances. A zip with
//!
//! - `hfmc.index.json`: the name, versions and icon of the instance, the
//!   index content it uses (by id, version and SHA-256, never bundled) and
//!   the ids of the mods that are on;
//! - `overrides/`: the instance's settings and the files added by hand, by
//!   their path in the game folder ([`super::files`] has the list).

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::java::instances::InstanceConfig;
use crate::rust::content::package::Archive;
use crate::rust::index::{names, ContentKind, SUNRISE_NOT_YET};

pub(crate) const MANIFEST: &str = "hfmc.index.json";
const FORMAT: u32 = 1;
const PROVIDER: &str = "horizon";
const MAX_CONTENT: usize = 2048;
const MAX_TEXT: usize = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub format_version: u32,
    pub provider: String,
    pub name: String,
    pub game_version: String,
    pub engine_version: String,
    #[serde(default)]
    pub icon: Icon,
    #[serde(default)]
    pub content: Vec<Reference>,
    #[serde(default)]
    pub enabled_mods: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Icon {
    pub seed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

/// One version in the index.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Reference {
    pub id: String,
    pub kind: ContentKind,
    pub version: String,
    pub sha256: String,
}

impl Manifest {
    pub(crate) fn of(config: &InstanceConfig, content: Vec<Reference>, enabled_mods: Vec<String>) -> Self {
        Self {
            format_version: FORMAT,
            provider: PROVIDER.to_owned(),
            name: usable_name(&config.name),
            game_version: config.game_version.clone(),
            engine_version: config.loader_version.clone(),
            icon: Icon {
                seed: config.icon_seed,
                background: config.icon_bg.clone(),
                symbol: config.icon_symbol.clone(),
            },
            content,
            enabled_mods,
        }
    }

    pub(crate) fn read(archive: &Archive) -> Result<Self> {
        let raw = archive.read(MANIFEST, 4 << 20)?;
        let head: Head =
            serde_json::from_slice(&raw).with_context(|| format!("{MANIFEST} could not be read"))?;
        ensure!(
            head.format_version <= FORMAT,
            "The modpack was made by a newer FolaMC. Update FolaMC to import it."
        );
        ensure!(head.provider != "sunrise", SUNRISE_NOT_YET);
        ensure!(head.provider == PROVIDER, "The modpack is for an unknown engine.");
        let manifest: Manifest =
            serde_json::from_slice(&raw).with_context(|| format!("{MANIFEST} could not be read"))?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<()> {
        ensure!(is_text(&self.name), "The modpack has no usable name.");
        let versions = names::is_segment(&self.game_version)
            && (self.engine_version.is_empty() || names::is_segment(&self.engine_version));
        ensure!(versions, "The modpack names no usable game version.");
        let icon = self.icon.background.iter().chain(&self.icon.symbol).all(|text| is_text(text));
        ensure!(icon, "The modpack's icon could not be read.");
        ensure!(self.content.len() <= MAX_CONTENT, "The modpack lists too much content.");
        for item in &self.content {
            ensure!(
                names::is_id(&item.id)
                    && names::is_sha256(&item.sha256)
                    && !item.version.is_empty()
                    && !matches!(item.kind, ContentKind::Modpack | ContentKind::DataPack),
                "The modpack lists {:?} in a way that can't be installed.",
                item.id
            );
        }
        names::ensure_distinct(self.content.iter().map(|item| item.id.as_str()))
    }
}

/// Read first: the rest may look different in another format.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    format_version: u32,
    provider: String,
}

/// The name as an import accepts it.
fn usable_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect();
    if is_text(&name) { name } else { "Modpack".to_owned() }
}

fn is_text(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_TEXT && !text.chars().any(char::is_control)
}
