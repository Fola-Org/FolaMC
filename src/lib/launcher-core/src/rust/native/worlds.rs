//! Worlds saved with mods that a reused build does not have. A new build asks
//! about them itself; a finished one may come from another instance.

use super::{LeftOut, NativeError};
use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_LEVEL_DAT: u64 = 64 << 20;

/// Stops when a world of `instance` was saved with a mod in `left_out`, or
/// backs those worlds up first.
pub(super) fn guard(instance: &Path, left_out: &[LeftOut], back_up: bool) -> Result<(), NativeError> {
    let at_stake = saved_with(instance, left_out);
    if at_stake.is_empty() {
        return Ok(());
    }
    if !back_up {
        let worlds: Vec<_> = at_stake
            .iter()
            .map(|(world, ids)| format!("{} ({})", name(world), ids.join(", ")))
            .collect();
        return Err(NativeError::WorldsAtStake(format!(
            "These worlds were saved with mods that are not in this build, and lose their blocks and items when opened: {}",
            worlds.join(", ")
        )));
    }
    for (world, _) in &at_stake {
        copy_world(instance, world).with_context(|| format!("Could not back up {}", name(world)))?;
    }
    Ok(())
}

fn name(world: &Path) -> String {
    world.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn saved_with(instance: &Path, left_out: &[LeftOut]) -> Vec<(PathBuf, Vec<String>)> {
    if left_out.is_empty() {
        return Vec::new();
    }
    let saves = std::fs::read_dir(instance.join("saves")).into_iter().flatten().flatten();
    saves
        .filter_map(|entry| {
            let world = entry.path();
            let levels = ["level.dat", "level.dat_old"].map(|file| read_level(&world.join(file)));
            let ids: Vec<_> = left_out
                .iter()
                .filter(|left| levels.iter().flatten().any(|level| names(level, &left.id)))
                .map(|left| left.id.clone())
                .collect();
            (!ids.is_empty()).then_some((world, ids))
        })
        .collect()
}

fn read_level(path: &Path) -> Option<Vec<u8>> {
    let raw = std::fs::read(path).ok()?;
    if !raw.starts_with(&[0x1f, 0x8b]) {
        return Some(raw);
    }
    let mut level = Vec::new();
    // A cut-off file still tells what it has.
    let _ = GzDecoder::new(raw.as_slice()).take(MAX_LEVEL_DAT).read_to_end(&mut level);
    Some(level)
}

/// Whether the NBT data has `id` as a string.
fn names(level: &[u8], id: &str) -> bool {
    let mut string = (id.len() as u16).to_be_bytes().to_vec();
    string.extend(id.as_bytes());
    level.windows(string.len()).any(|window| window == string)
}

fn copy_world(instance: &Path, world: &Path) -> Result<()> {
    let backups = instance.join("backups");
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S%.3f");
    let to = backups.join(format!("{}_{stamp}", name(world)));
    let partial = backups.join(format!(".{}_{stamp}.partial", name(world)));
    let copied = copy_dir(world, &partial).and_then(|()| Ok(std::fs::rename(&partial, &to)?));
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    copied
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if entry.file_name() != "session.lock" {
            std::fs::copy(entry.path(), &target)
                .with_context(|| entry.path().display().to_string())?;
        }
    }
    Ok(())
}
