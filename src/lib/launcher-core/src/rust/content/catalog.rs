//! Resource and data packs from Modrinth and CurseForge.
//!
//! Horizon loads every pack that is listed in `options.txt`; one made for
//! another Minecraft version is only marked as too old or too new, so such a
//! pack is not refused here. Where a resource pack came from is kept in the
//! same file as for Java instances, for the update check.

use anyhow::{bail, ensure, Context, Result};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::{find_installed, installed, instance_config, instance_dir, lock, package, remove_file};
use super::InstalledContent;
use crate::java::catalog::{CatalogKind, CatalogSource};
use crate::java::modinstall::{self, InstalledOrigin, ModFile, ModFiles};
use crate::rust::index::{names, ContentKind, PREVIOUS_GAMES};

/// A newer file of an installed resource pack.
#[derive(Clone, Debug)]
pub struct CatalogUpdate {
    /// [`InstalledContent::file`].
    pub file: String,
    /// The installed file's name.
    pub name: String,
    pub origin: InstalledOrigin,
    pub newest: ModFile,
}

/// The Minecraft versions whose packs suit an instance, its own first.
pub fn pack_games(game_version: &str) -> Vec<&str> {
    let previous = PREVIOUS_GAMES.iter().rev().filter(|(_, plays_on)| *plays_on == game_version);
    std::iter::once(game_version).chain(previous.map(|(made_for, _)| *made_for)).collect()
}

/// Downloads a pack into the instance. It stays off until it is turned on.
/// `world` is the folder of the world a data pack goes into.
pub fn install_catalog_pack_blocking(
    rel: &str,
    kind: CatalogKind,
    world: Option<&str>,
    file: &ModFile,
    origin: &InstalledOrigin,
    cancel: &AtomicBool,
) -> Result<InstalledContent> {
    let instance = instance_dir(rel)?;
    let game = instance.join("minecraft");
    let (content, dir) = match kind {
        CatalogKind::ResourcePack => (ContentKind::ResourcePack, installed::RESOURCE_PACKS_DIR.to_owned()),
        CatalogKind::DataPack => {
            let world = world.context("Pick the world this data pack goes into.")?;
            let there = names::is_segment(world) && game.join("saves").join(world).is_dir();
            ensure!(there, "The world {world:?} is not in this instance.");
            (ContentKind::DataPack, installed::data_pack_dir(world))
        }
        _ => bail!("Only resource packs and data packs come from Modrinth and CurseForge here."),
    };
    let name = &file.filename;
    let usable = names::is_segment(name) && name.to_ascii_lowercase().ends_with(".zip");
    ensure!(usable, "{name:?} is not a pack Horizon can read.");
    let target = format!("{dir}/{name}");
    let known = modinstall::load_origins_blocking(&instance);
    let is_same = kind == CatalogKind::ResourcePack
        && known.iter().any(|(known, from)| known == name && from.project_id == origin.project_id);
    ensure!(
        is_same || std::fs::symlink_metadata(game.join(&target)).is_err(),
        "{name} is already in this instance."
    );

    // Checked beside the game folder, so a wrong file never replaces a pack.
    let staging = instance.join(format!(".{}.download", uuid::Uuid::new_v4()));
    let placed = place_checked(&staging, content, file, &game.join(&target), cancel);
    let _ = std::fs::remove_dir_all(&staging);
    placed?;
    if kind == CatalogKind::ResourcePack {
        modinstall::record_origin_blocking(&instance, name, origin)?;
    }
    find_installed(&instance, &target)
}

fn place_checked(
    staging: &Path,
    kind: ContentKind,
    file: &ModFile,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let part = modinstall::download_into_folder_blocking(staging, file, cancel)?;
    package::check_local_pack(kind, &std::fs::read(&part)?)
        .with_context(|| format!("{} is not a {}", file.filename, kind.label().to_lowercase()))?;
    let _changes = lock();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&part, dest).with_context(|| format!("saving {}", dest.display()))
}

/// Newer files of the resource packs from Modrinth and CurseForge.
pub fn find_catalog_updates_blocking(rel: &str) -> Result<Vec<CatalogUpdate>> {
    let instance = instance_dir(rel)?;
    let game_version = instance_config(&instance)?.game_version;
    let mut updates = Vec::new();
    for (name, origin) in modinstall::load_origins_blocking(&instance) {
        let file = format!("{}/{name}", installed::RESOURCE_PACKS_DIR);
        if !instance.join("minecraft").join(&file).is_file() {
            continue;
        }
        let source = match origin.source.as_str() {
            "curseforge" => CatalogSource::CurseForge,
            _ => CatalogSource::Modrinth,
        };
        let files = modinstall::fetch_mod_files_blocking(source, &origin.project_id)
            .map_err(|e| anyhow::anyhow!("{name} could not be checked: {e}"))?;
        if let Some(newest) = newest_pack(&files, &game_version) {
            if newest.label != origin.label {
                updates.push(CatalogUpdate { file, name, origin, newest: newest.clone() });
            }
        }
    }
    Ok(updates)
}

/// The newest file for the instance's own Minecraft version, else for one
/// whose packs suit it.
fn newest_pack<'a>(files: &'a ModFiles, game_version: &str) -> Option<&'a ModFile> {
    pack_games(game_version)
        .into_iter()
        .find_map(|game| files.matching(game, "Any").into_iter().next())
}

/// Replaces a resource pack with its newer file, keeping the switch.
pub fn update_catalog_pack_blocking(
    rel: &str,
    update: &CatalogUpdate,
    cancel: &AtomicBool,
) -> Result<InstalledContent> {
    let instance = instance_dir(rel)?;
    let old = find_installed(&instance, &update.file)?;
    let origin = InstalledOrigin { label: update.newest.label.clone(), ..update.origin.clone() };
    let kind = CatalogKind::ResourcePack;
    let new = install_catalog_pack_blocking(rel, kind, None, &update.newest, &origin, cancel)?;
    if new.file == old.file {
        return Ok(new);
    }
    let game = instance.join("minecraft");
    let _changes = lock();
    if old.enabled == Some(true) {
        installed::switch(&game, old.kind, None, &new.file, true)?;
        installed::switch(&game, old.kind, None, &old.file, false)?;
    }
    remove_file(&game.join(&old.file))?;
    modinstall::remove_origin_blocking(&instance, &update.name)?;
    find_installed(&instance, &new.file)
}
