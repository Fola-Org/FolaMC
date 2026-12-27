//! Turning content on and off, in the settings files the game reads.
//! Only the lines in question change.

use anyhow::{Context, Result};
use std::path::Path;

use crate::rust::index::write_atomic;

pub(crate) const MODS: &str = "horizon-mods.txt";
pub(crate) const OPTIONS: &str = "options.txt";
pub(crate) const GRAPHICS: &str = "horizon-graphics.txt";
const RESOURCE_PACKS: &str = "resourcePacks";
const SHADER_PACK: &str = "pickedShaderPack";

fn read_settings(path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn key_of(line: &str) -> &str {
    line.split(':').next().unwrap_or_default().trim()
}

fn value_of<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter(|line| key_of(line) == key)
        .find_map(|line| Some(line.split_once(':')?.1.trim()))
}

/// `text` with one `key:value` line for `key`, where it already was.
fn with_line(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key}:{value}");
    let mut lines = Vec::new();
    let mut placed = false;
    for old in text.lines() {
        if key_of(old) != key {
            lines.push(old);
        } else if !placed {
            lines.push(&line);
            placed = true;
        }
    }
    if !placed {
        lines.push(&line);
    }
    lines.join("\n") + "\n"
}

fn set_line(path: &Path, key: &str, value: &str) -> Result<()> {
    let text = with_line(&read_settings(path)?, key, value);
    write_atomic(path, text.as_bytes())
}

/// The mods that are on.
pub(crate) struct ModSwitches(String);

impl ModSwitches {
    pub(crate) fn read(game: &Path) -> Result<Self> {
        Ok(Self(read_settings(&game.join(MODS))?))
    }

    pub(crate) fn is_on(&self, id: &str) -> bool {
        value_of(&self.0, &format!("mod.{id}")) == Some("true")
    }
}

/// `false` is written out: it also turns off a native mod already built in.
pub(crate) fn set_mod(game: &Path, id: &str, on: bool) -> Result<()> {
    set_line(&game.join(MODS), &format!("mod.{id}"), &on.to_string())
}

/// `horizon-mods.txt` without its mod switches.
pub(crate) fn without_mods(text: &str) -> String {
    text.lines()
        .filter(|line| !key_of(line).starts_with("mod."))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn resource_packs(text: &str) -> Result<Vec<String>> {
    match value_of(text, RESOURCE_PACKS).filter(|value| !value.is_empty()) {
        None => Ok(vec!["vanilla".to_owned()]),
        Some(value) => serde_json::from_str(value)
            .with_context(|| format!("the resource pack list in {OPTIONS} could not be read")),
    }
}

pub(crate) fn is_resource_pack_on(game: &Path, name: &str) -> Result<bool> {
    let packs = resource_packs(&read_settings(&game.join(OPTIONS))?)?;
    Ok(packs.contains(&format!("file/{name}")))
}

pub(crate) fn set_resource_pack(game: &Path, name: &str, on: bool) -> Result<()> {
    let path = game.join(OPTIONS);
    let entry = format!("file/{name}");
    let mut packs = resource_packs(&read_settings(&path)?)?;
    if packs.contains(&entry) == on {
        return Ok(());
    }
    packs.retain(|pack| *pack != entry);
    packs.extend(on.then_some(entry));
    set_line(&path, RESOURCE_PACKS, &serde_json::to_string(&packs)?)
}

/// The game names a picked `.hshader` by its id once it has loaded it.
pub(crate) fn is_shader_on(game: &Path, name: &str, id: Option<&str>) -> Result<bool> {
    let text = read_settings(&game.join(GRAPHICS))?;
    let picked = value_of(&text, SHADER_PACK).unwrap_or_default();
    Ok(picked == name || id.is_some_and(|id| picked.strip_prefix("horizon:") == Some(id)))
}

/// One shader pack is on at a time.
pub(crate) fn set_shader(game: &Path, name: &str, id: Option<&str>, on: bool) -> Result<()> {
    if is_shader_on(game, name, id)? == on {
        return Ok(());
    }
    set_line(&game.join(GRAPHICS), SHADER_PACK, if on { name } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_named_line_changes() {
        let text = "wasm.memory_cap_mib:64\nmod.a:true\nkey.a.open:key.keyboard.x\nmod.ab:true\nmod.a:true\n";
        assert_eq!(
            with_line(text, "mod.a", "false"),
            "wasm.memory_cap_mib:64\nmod.a:false\nkey.a.open:key.keyboard.x\nmod.ab:true\n"
        );
        assert_eq!(with_line("", "mod.a", "true"), "mod.a:true\n");
        assert_eq!(without_mods(" mod.a : true\nkey.a.open:x\n"), "key.a.open:x\n");
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_overwritten() {
        assert_eq!(resource_packs("version:1\n").unwrap(), ["vanilla"]);
        assert!(resource_packs("resourcePacks:[\"vanilla\"\n").is_err());
    }
}
