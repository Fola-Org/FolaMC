//! The Rust instances: `launcher/rust/instances/[<group>/]<name>/`.
//!
//! The same folders and `instance.json` as the Java ones, under their own
//! root and with their own tile layout. `rel` is an instance's folder
//! relative to that root.

use anyhow::{ensure, Result};
use std::path::PathBuf;

use crate::config;
use crate::java::instances::{self as shared, InstanceConfig, InstanceEntry};
use crate::java::layout::{self, InstanceLayout};
use crate::rust::index::names;

/// `InstanceConfig::engine` of a Rust instance.
pub const ENGINE: &str = "rust";
/// `InstanceConfig::loader` of an instance that plays Horizon.
pub const LOADER: &str = "Horizon";

/// The config of a new instance on the Horizon build `engine_version`.
pub fn new_config(
    name: &str,
    game_version: &str,
    engine_version: &str,
    icon_seed: u32,
) -> InstanceConfig {
    InstanceConfig {
        engine: ENGINE.into(),
        ..InstanceConfig::new_java(name.trim(), LOADER, game_version, engine_version, icon_seed)
    }
}

/// Every instance, also the ones in groups, newest first. `slug` is the
/// instance's `rel`.
pub fn load_entries() -> Vec<InstanceEntry> {
    let Ok(base) = config::rust_instances_dir() else {
        return Vec::new();
    };
    let mut found = shared::entries_in(&base);
    for folder in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        if folder.path().join("instance.json").is_file() {
            continue;
        }
        let group = folder.file_name().to_string_lossy().to_string();
        let members = shared::entries_in(&folder.path());
        found.extend(members.into_iter().map(|entry| InstanceEntry {
            slug: format!("{group}/{}", entry.slug),
            cfg: entry.cfg,
        }));
    }
    found.sort_by(|a, b| b.cfg.created_at.cmp(&a.cfg.created_at));
    found
}

/// The folder of the instance at `rel`, refused when it is outside the
/// instances folder. It does not have to exist.
pub fn dir_of(rel: &str) -> Result<PathBuf> {
    Ok(config::rust_instances_dir()?.join(names::relative_path(rel)?))
}

/// Edit the `instance.json` of the instance at `rel`.
pub fn update(rel: &str, edit: impl FnOnce(&mut InstanceConfig)) -> Result<()> {
    shared::update_config(&dir_of(rel)?, edit)
}

/// Can `name` be the folder of a group or an instance on every system?
pub fn is_folder_name(name: &str) -> bool {
    names::is_segment(name)
}

/// Create an instance, in the folder of `group` if there is one. Returns its
/// `rel`.
pub fn create_in_group(cfg: &InstanceConfig, group: Option<&str>) -> Result<String> {
    let group = group.map(str::trim).filter(|group| !group.is_empty());
    if let Some(group) = group {
        ensure!(is_folder_name(group), "{group:?} can't be used as a group.");
    }
    shared::create_in_group(&config::rust_instances_dir()?, cfg, group)
}

/// The groups and their order.
pub fn load_layout() -> InstanceLayout {
    match config::rust_instances_layout_path() {
        Ok(path) => layout::load_from(&path),
        Err(_) => InstanceLayout::default(),
    }
}

pub fn save_layout(layout: &InstanceLayout) -> Result<()> {
    layout::save_to(&config::rust_instances_layout_path()?, layout)
}
