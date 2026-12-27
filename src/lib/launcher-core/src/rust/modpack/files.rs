//! Which of an instance's own files a modpack may carry.
//!
//! A fixed list, held to on export and on import: settings, packs and mods.
//! Logs, crash reports, screenshots, caches, worlds, the server list and
//! anything about the player's account are not on it.

use anyhow::{ensure, Context, Result};
use std::path::Path;

use crate::java::modpack::OutEntry;
use crate::rust::content::installed::{MODS_DIR, NATIVE_DIR, RESOURCE_PACKS_DIR, SHADERS_DIR};
use crate::rust::content::package::Archive;
use crate::rust::content::switches;
use crate::rust::index::{names, write_atomic};

pub(crate) const OVERRIDES: &str = "overrides/";
/// Where mods keep what the player set in them.
const MOD_DATA_DIR: &str = ".horizon-mod-data";
const CONFIG_DIR: &str = "config";
const SHADER_OPTIONS_DIR: &str = ".horizon-options";
const MOD_RULES_FILE: &str = "dependency-overrides.toml";
const SETTINGS: [&str; 5] = [
    switches::OPTIONS,
    switches::GRAPHICS,
    switches::MODS,
    "horizon-extras.txt",
    "horizon-controller.txt",
];
/// Nothing in a pack is a program.
const PROGRAMS: [&str; 14] = [
    "exe", "dll", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "lnk", "url", "sh", "so", "dylib",
];

/// Biggest single file, all of them together, and how many.
pub(crate) const MAX_FILE: u64 = 256 << 20;
pub(crate) const MAX_TOTAL: u64 = 512 << 20;
pub(crate) const MAX_FILES: usize = 20_000;

/// What a file in the game folder is to a modpack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Settings,
    /// Written by mods: may hold what the player typed into one.
    ModData,
    Content,
}

/// None: the file doesn't belong in a modpack.
pub(crate) fn role(path: &str) -> Option<Role> {
    let parts: Vec<&str> = path.split('/').collect();
    let extension = parts.last()?.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if extension.is_some_and(|e| PROGRAMS.contains(&e.as_str())) {
        return None;
    }
    let hidden = |parts: &[&str]| parts.iter().any(|part| part.starts_with('.'));
    match parts.as_slice() {
        [file] if SETTINGS.contains(file) => Some(Role::Settings),
        [MODS_DIR, MOD_RULES_FILE] => Some(Role::Settings),
        [MODS_DIR, MOD_DATA_DIR, id, rest @ ..] if names::is_id(id) && !rest.is_empty() => {
            Some(Role::ModData)
        }
        [CONFIG_DIR, rest @ ..] if !hidden(rest) => Some(Role::ModData),
        [SHADERS_DIR, SHADER_OPTIONS_DIR, _] => Some(Role::Settings),
        [SHADERS_DIR, options] if options.ends_with(".txt") && !hidden(&[options]) => {
            Some(Role::Settings)
        }
        // A folder mod's build output is not part of the mod.
        [NATIVE_DIR | MODS_DIR, _, "target", ..] => None,
        [NATIVE_DIR | MODS_DIR, file] if !file.to_ascii_lowercase().ends_with(".hmod") => None,
        [MODS_DIR | NATIVE_DIR | RESOURCE_PACKS_DIR | SHADERS_DIR, rest @ ..]
            if !rest.is_empty() && !hidden(rest) =>
        {
            Some(Role::Content)
        }
        _ => None,
    }
}

/// A settings file without what is only about this player: the last server
/// they typed in, and which mods are on (the pack lists those itself).
fn shareable(path: &str, bytes: Vec<u8>) -> Vec<u8> {
    let text = match (path, String::from_utf8(bytes)) {
        (_, Err(e)) => return e.into_bytes(),
        // The game may end lines at a lone carriage return too.
        (switches::OPTIONS | switches::MODS, Ok(text)) => {
            text.replace("\r\n", "\n").replace('\r', "\n")
        }
        (_, Ok(text)) => text,
    };
    match path {
        switches::OPTIONS => text
            .lines()
            .filter(|line| line.split(':').next().map(str::trim) != Some("lastServer"))
            .map(|line| format!("{line}\n"))
            .collect::<String>()
            .into_bytes(),
        switches::MODS => switches::without_mods(&text).into_bytes(),
        _ => text.into_bytes(),
    }
}

/// The instance's own files as `overrides/` entries.
pub(crate) struct Collected {
    pub entries: Vec<OutEntry>,
    /// Files with a place in a pack that could not go in.
    pub left_out: Vec<String>,
}

/// Reads the files of the game folder that `wanted` picks. Links are not
/// followed: what they point to is not part of the instance.
pub(crate) fn collect(game: &Path, wanted: &dyn Fn(&str, Role) -> bool) -> Result<Collected> {
    let mut found = Vec::new();
    // A new instance has no game folder until it is first played.
    if game.is_dir() {
        walk(game, "", &mut found)?;
    }
    found.sort();
    let mut collected = Collected { entries: Vec::new(), left_out: Vec::new() };
    let mut total = 0;
    for path in found {
        if !role(&path).is_some_and(|role| wanted(&path, role)) {
            continue;
        }
        let file = game.join(&path);
        let size = std::fs::metadata(&file)?.len();
        if names::relative_path(&path).is_err() || size > MAX_FILE {
            collected.left_out.push(path);
            continue;
        }
        total += size;
        ensure!(
            total <= MAX_TOTAL && collected.entries.len() < MAX_FILES,
            "This instance holds too much to put in a modpack (the limit is {} MiB).",
            MAX_TOTAL >> 20
        );
        let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        collected.entries.push(OutEntry {
            name: format!("{OVERRIDES}{path}"),
            bytes: shareable(&path, bytes),
        });
    }
    Ok(collected)
}

/// Every file under the folders a pack can take from.
fn walk(game: &Path, folder: &str, found: &mut Vec<String>) -> Result<()> {
    let dir = game.join(folder);
    let entries = std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
        let kind = entry.file_type()?;
        if kind.is_file() {
            found.push(path);
        } else if kind.is_dir() && may_hold_files(&path) {
            walk(game, &path, found)?;
        }
    }
    Ok(())
}

/// Skips folders such as `saves` and `logs` without reading them.
fn may_hold_files(folder: &str) -> bool {
    let top = folder.split('/').next().unwrap_or_default();
    let known = [MODS_DIR, NATIVE_DIR, RESOURCE_PACKS_DIR, SHADERS_DIR, CONFIG_DIR].contains(&top);
    known && !folder.ends_with("/.git") && !folder.ends_with("/target")
}

/// The files under `overrides/`, each checked against the list above.
pub(crate) fn overrides<'a>(archive: &'a Archive, manifest: &str) -> Result<Vec<&'a str>> {
    archive.ensure_portable()?;
    let mut found = Vec::new();
    for name in archive.files().filter(|name| *name != manifest) {
        let path = name.strip_prefix(OVERRIDES);
        let path = path.filter(|path| role(path).is_some());
        found.push(path.with_context(|| format!("The modpack holds {name:?}, which a modpack may not contain."))?);
    }
    ensure!(found.len() <= MAX_FILES, "The modpack holds too many files.");
    Ok(found)
}

/// Unpacks `overrides/` into a new game folder. Sizes are counted on what
/// is really unpacked.
pub(crate) fn unpack(archive: &Archive, paths: &[&str], game: &Path, max_file: u64, max_total: u64) -> Result<()> {
    let mut total = 0;
    for path in paths {
        let bytes = archive.read(&format!("{OVERRIDES}{path}"), max_file.min(max_total - total))?;
        total += bytes.len() as u64;
        write_atomic(&game.join(names::relative_path(path)?), &shareable(path, bytes))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_settings_and_content_belong_in_a_pack() {
        for (path, wanted) in [
            ("options.txt", Role::Settings),
            ("shaderpacks/glow.hshader.txt", Role::Settings),
            ("shaderpacks/.horizon-options/glow.txt", Role::Settings),
            ("horizon-mods/.horizon-mod-data/hud/corner.txt", Role::ModData),
            ("config/chat.toml", Role::ModData),
            ("horizon-mods/hud.hmod", Role::Content),
            ("horizon-native-mods/mine/src/lib.rs", Role::Content),
            ("resourcepacks/My Pack.zip", Role::Content),
        ] {
            assert_eq!(role(path), Some(wanted), "{path}");
        }
        for path in [
            "servers.dat", "session.json", "accounts.json", "logs/latest.log",
            "crash-reports/x.txt", "screenshots/1.png", "saves/w/level.dat", "usercache.json",
            "horizon-content.json", "horizon-mods/debug.log",
            "horizon-native-mods/session.json", "resourcepacks", "resourcepacks/run.EXE", "config/.token",
            "horizon-native-mods/mine/target/debug/x", "horizon-mods/.cache/x",
        ] {
            assert_eq!(role(path), None, "{path}");
        }
    }

    #[test]
    fn what_is_about_the_player_is_stripped() {
        let options = b"lang:fr\nlastServer:203.0.113.5\nfov:0.5\n".to_vec();
        assert_eq!(shareable("options.txt", options), b"lang:fr\nfov:0.5\n");
        let mods = b"mod.a:true\r\nkey.a.open:x\rmod.b:true\n".to_vec();
        assert_eq!(shareable("horizon-mods.txt", mods), b"key.a.open:x\n");
    }
}
