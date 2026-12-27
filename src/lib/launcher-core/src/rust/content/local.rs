//! Adding mods and packs from files on the player's computer.

use anyhow::{ensure, Context, Result};
use std::path::Path;

use super::package::{self, Archive, ModInfo};
use super::{find_installed, installed, instance_dir, lock, InstalledContent};
use crate::java::catalog::CatalogKind;
use crate::rust::index::{names, write_atomic, ContentKind, MAX_FILE_BYTES};

/// Resource packs of other sites are bigger than what the index may list.
const MAX_PACK_BYTES: u64 = 1 << 30;

/// Copies a mod or pack into the instance. A sandboxed mod is turned on; a
/// native one and packs stay off until `set_enabled_blocking`. `world` is
/// the folder of the world a data pack goes into.
pub fn add_file_blocking(
    rel: &str,
    path: &Path,
    kind: CatalogKind,
    world: Option<&str>,
) -> Result<InstalledContent> {
    let instance = instance_dir(rel)?;
    let game = instance.join("minecraft");
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    ensure!(names::is_segment(name) && !name.starts_with('.'), "{name:?} is not a usable file name.");
    let limit = if kind == CatalogKind::Mod { MAX_FILE_BYTES } else { MAX_PACK_BYTES };
    let size = std::fs::metadata(path).with_context(|| format!("reading {name}"))?.len();
    ensure!(size <= limit, "{name} is too big.");
    let bytes = std::fs::read(path).with_context(|| format!("reading {name}"))?;

    let _changes = lock();
    let file = match kind {
        CatalogKind::Mod => return add_mod(&instance, name, &bytes),
        CatalogKind::Shader => {
            let horizon = name.to_ascii_lowercase().ends_with(".hshader");
            let kind = if horizon { ContentKind::Shader } else { ContentKind::ShaderPack };
            ensure_pack(kind, name, &bytes)?;
            format!("{}/{name}", installed::SHADERS_DIR)
        }
        CatalogKind::ResourcePack => {
            ensure_pack(ContentKind::ResourcePack, name, &bytes)?;
            format!("{}/{name}", installed::RESOURCE_PACKS_DIR)
        }
        CatalogKind::DataPack => {
            ensure_pack(ContentKind::DataPack, name, &bytes)?;
            let world = world.context("Pick the world this data pack goes into.")?;
            let there = names::is_segment(world) && game.join("saves").join(world).is_dir();
            ensure!(there, "The world {world:?} is not in this instance.");
            format!("{}/{name}", installed::data_pack_dir(world))
        }
        CatalogKind::Modpack => {
            anyhow::bail!("A modpack is installed as an instance of its own.")
        }
    };
    ensure!(
        std::fs::symlink_metadata(game.join(&file)).is_err(),
        "{name} is already in this instance."
    );
    write_atomic(&game.join(&file), &bytes)?;
    find_installed(&instance, &file)
}

fn ensure_pack(kind: ContentKind, name: &str, bytes: &[u8]) -> Result<()> {
    let extension = format!(".{}", kind.extension());
    ensure!(name.to_ascii_lowercase().ends_with(&extension), "{name} is not a {extension} file.");
    package::check_local_pack(kind, bytes)
        .with_context(|| format!("{name} is not a {}", kind.label().to_lowercase()))
}

fn add_mod(instance: &Path, name: &str, bytes: &[u8]) -> Result<InstalledContent> {
    let game = instance.join("minecraft");
    let is_mod = name.to_ascii_lowercase().ends_with(".hmod");
    ensure!(is_mod, "{name} is not a Horizon mod. Horizon mods are .hmod files.");
    let info = Archive::open(bytes)
        .and_then(|archive| archive.ensure_portable())
        .and_then(|()| ModInfo::from_package(bytes))
        .with_context(|| format!("{name} is not a Horizon mod"))?;
    let twin = installed::list(instance)?
        .into_iter()
        .find(|item| item.kind.is_mod() && item.id.as_ref() == Some(&info.id));
    if let Some(twin) = twin {
        anyhow::bail!("{} is already in this instance. Remove it first.", twin.name);
    }
    let (dir, kind) = match info.native {
        true => (installed::NATIVE_DIR, ContentKind::NativeMod),
        false => (installed::MODS_DIR, ContentKind::Mod),
    };
    let file = format!("{dir}/{}.hmod", info.id);
    ensure!(
        std::fs::symlink_metadata(game.join(&file)).is_err(),
        "{file} already exists. Remove or rename it first."
    );
    // Off first: a switch left from an earlier mod must not turn this one on.
    installed::switch(&game, kind, Some(&info.id), &file, false)?;
    write_atomic(&game.join(&file), bytes)?;
    if !info.native {
        installed::switch(&game, kind, Some(&info.id), &file, true)?;
    }
    find_installed(instance, &file)
}
