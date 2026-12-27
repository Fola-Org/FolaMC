//! The Instances tab's tile layout — groups, tile order and membership —
//! persisted in `folamc/launcher/instances-layout.json` (outside any
//! instance folder, so it survives instance deletion and imports).
//!
//! Model:
//! - `groups` — the display order of groups (each with a name + collapsed).
//! - `order`  — the display order of instance slugs inside the whole grid
//!   (ungrouped tiles trail the grouped ones implicitly by their position
//!   in `order`).
//! - `group_of` — slug → group id; slugs absent from the map are groupless.
//!
//! Slugs are the instance folder names (`unique_instance_dir`'s slug), so
//! the layout stays valid across restarts without re-resolving display
//! names. Layout entries for deleted instances are pruned lazily on save.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::config;

/// One tile group ("Create group" in the tab header).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InstanceGroup {
    /// Stable id (uuid v4 simple) — survives renames.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Right-click → Collapse state.
    #[serde(default)]
    pub collapsed: bool,
}

/// The whole persisted layout.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct InstanceLayout {
    #[serde(default)]
    pub groups: Vec<InstanceGroup>,
    /// Instance slugs in display order.
    #[serde(default)]
    pub order: Vec<String>,
    /// slug → group id (absent = groupless, shown in the bottom section).
    #[serde(default)]
    pub group_of: BTreeMap<String, String>,
}

/// Load `instances-layout.json`; missing/corrupt → default (empty).
pub fn load() -> InstanceLayout {
    match config::instances_layout_path() {
        Ok(path) => load_from(&path),
        Err(_) => InstanceLayout::default(),
    }
}

/// [`load`] from another file.
pub(crate) fn load_from(path: &Path) -> InstanceLayout {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return InstanceLayout::default();
    };
    if raw.trim().is_empty() {
        return InstanceLayout::default();
    }
    serde_json::from_str(&raw).unwrap_or_else(|e| {
        tracing::warn!("{} is malformed ({e}) — starting fresh", path.display());
        InstanceLayout::default()
    })
}

/// Persist the layout (atomic tmp-rename).
pub fn save(layout: &InstanceLayout) -> Result<()> {
    save_to(&config::instances_layout_path()?, layout)
}

/// [`save`] to another file.
pub(crate) fn save_to(path: &Path, layout: &InstanceLayout) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(layout)?;
    std::fs::write(&tmp, format!("{json}\n"))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Drop layout entries for slugs that no longer exist on disk. Groups are
/// kept even when empty (a freshly created group is empty; only the UI's
/// explicit Delete removes one).
pub fn prune(layout: &mut InstanceLayout, live_slugs: &[String]) {
    let live: std::collections::BTreeSet<&String> = live_slugs.iter().collect();
    layout.order.retain(|slug| live.contains(slug));
    layout.group_of.retain(|slug, _| live.contains(slug));
}

/// The groupless slugs, in display order (the bottom "No group" section).
pub fn groupless_slugs(layout: &InstanceLayout) -> Vec<String> {
    layout
        .order
        .iter()
        .filter(|slug| !layout.group_of.contains_key(*slug))
        .cloned()
        .collect()
}

/// The member slugs of one group, in display order.
pub fn group_member_slugs(layout: &InstanceLayout, group_id: &str) -> Vec<String> {
    layout
        .order
        .iter()
        .filter(|slug| {
            layout
                .group_of
                .get(*slug)
                .map(|g| g == group_id)
                .unwrap_or(false)
        })
        .cloned()
        .collect()
}

/// Insert `slug` into `order` at `index` (clamped); out-of-range appends.
pub fn insert_at(layout: &mut InstanceLayout, slug: &str, index: usize) {
    layout.order.retain(|s| s != slug);
    let index = index.min(layout.order.len());
    layout.order.insert(index, slug.to_string());
}

/// Move one slug directly onto another's position (the drop target),
/// shifting the rest — the auto-snap of the tile drag.
pub fn move_before(layout: &mut InstanceLayout, slug: &str, target: &str) {
    if slug == target {
        return;
    }
    layout.order.retain(|s| s != slug);
    match layout.order.iter().position(|s| s == target) {
        Some(at) => {
            layout.order.insert(at, slug.to_string());
        }
        None => layout.order.push(slug.to_string()),
    }
}

/// New group with a fresh id, appended to the display order.
pub fn add_group(layout: &mut InstanceLayout, name: &str) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    layout.groups.push(InstanceGroup {
        id: id.clone(),
        name: name.to_string(),
        collapsed: false,
    });
    id
}

/// Delete a group; its members become groupless (they keep their relative
/// order in `order`, so they land in the bottom section in place).
pub fn delete_group(layout: &mut InstanceLayout, group_id: &str) {
    layout.groups.retain(|g| g.id != group_id);
    layout.group_of.retain(|_, gid| gid != group_id);
}

/// Reorder the groups to exactly `ids` order (Edit Group List drag).
pub fn reorder_groups(layout: &mut InstanceLayout, ids: &[String]) {
    let by_id: BTreeMap<&String, &InstanceGroup> =
        layout.groups.iter().map(|g| (&g.id, g)).collect();
    let mut reordered = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(g) = by_id.get(id) {
            reordered.push((*g).clone());
        }
    }
    // Any group not mentioned keeps its relative order at the end.
    for g in &layout.groups {
        if !ids.contains(&g.id) {
            reordered.push(g.clone());
        }
    }
    layout.groups = reordered;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_with(slugs: &[&str]) -> InstanceLayout {
        InstanceLayout {
            groups: Vec::new(),
            order: slugs.iter().map(|s| s.to_string()).collect(),
            group_of: BTreeMap::new(),
        }
    }

    #[test]
    fn json_round_trip() {
        let mut value = layout_with(&["vanilla-26-4-1", "fabric-test"]);
        let gid = add_group(&mut value, "Packs");
        value.group_of.insert("fabric-test".into(), gid);
        let json = serde_json::to_string_pretty(&value).unwrap();
        let parsed: InstanceLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, value);
    }

    #[test]
    fn groupless_and_members_follow_display_order() {
        let mut value = layout_with(&["a", "b", "c", "d"]);
        let gid = add_group(&mut value, "G");
        value.group_of.insert("b".into(), gid.clone());
        value.group_of.insert("d".into(), gid.clone());
        assert_eq!(
            group_member_slugs(&value, &gid),
            vec!["b".to_string(), "d".to_string()]
        );
        assert_eq!(
            groupless_slugs(&value),
            vec!["a".to_string(), "c".to_string()]
        );
    }

    #[test]
    fn delete_group_lets_members_fall_to_the_bottom_in_order() {
        let mut value = layout_with(&["a", "b", "c"]);
        let gid = add_group(&mut value, "G");
        value.group_of.insert("a".into(), gid.clone());
        value.group_of.insert("c".into(), gid.clone());
        delete_group(&mut value, &gid);
        assert!(value.groups.is_empty());
        assert!(value.group_of.is_empty());
        assert_eq!(
            groupless_slugs(&value),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
    }

    #[test]
    fn move_before_snaps_and_keeps_others() {
        let mut value = layout_with(&["a", "b", "c", "d"]);
        move_before(&mut value, "d", "b");
        assert_eq!(
            value.order,
            vec![
                "a".to_string(),
                "d".to_string(),
                "b".to_string(),
                "c".to_string()
            ]
        );
        move_before(&mut value, "a", "a"); // no-op
        assert_eq!(value.order.first(), Some(&"a".to_string()));
    }

    #[test]
    fn insert_at_clamps() {
        let mut value = layout_with(&["a", "b"]);
        insert_at(&mut value, "x", 99);
        assert_eq!(value.order.last(), Some(&"x".to_string()));
        insert_at(&mut value, "x", 0);
        assert_eq!(value.order.first(), Some(&"x".to_string()));
    }

    #[test]
    fn reorder_groups_follows_the_dragged_banner_order() {
        let mut value = layout_with(&[]);
        let g1 = add_group(&mut value, "One");
        let g2 = add_group(&mut value, "Two");
        let g3 = add_group(&mut value, "Three");
        reorder_groups(&mut value, &[g3.clone(), g1.clone(), g2.clone()]);
        let names: Vec<&str> = value.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Three", "One", "Two"]);
    }

    #[test]
    fn prune_drops_dead_slugs_but_keeps_groups() {
        let mut value = layout_with(&["a", "gone"]);
        let gid = add_group(&mut value, "G");
        value.group_of.insert("a".into(), gid.clone());
        value.group_of.insert("gone".into(), gid.clone());
        prune(&mut value, &["a".to_string()]);
        assert_eq!(value.order, vec!["a".to_string()]);
        assert!(value.group_of.contains_key("a"));
        assert!(!value.group_of.contains_key("gone"));
        assert_eq!(value.groups.len(), 1, "the group keeps living members");
    }
}

// ─── Folder-group helpers (groups are real folders; keyed by name) ─────────

/// Append a group by name (id = name for folder groups).
pub fn add_group_named(layout: &mut InstanceLayout, name: &str) {
    if layout.groups.iter().any(|g| g.name == name) {
        return;
    }
    layout.groups.push(InstanceGroup {
        id: name.to_string(),
        name: name.to_string(),
        collapsed: false,
    });
}

/// Delete a group by its folder name.
pub fn delete_group_by_name(layout: &mut InstanceLayout, name: &str) {
    layout.groups.retain(|g| g.name != name);
    layout.group_of.retain(|_, g| g != name);
}

/// Toggle collapse by folder name (adds the group entry when missing).
pub fn toggle_group_by_name(layout: &mut InstanceLayout, name: &str) {
    if let Some(g) = layout.groups.iter_mut().find(|g| g.name == name) {
        g.collapsed = !g.collapsed;
    } else {
        layout.groups.push(InstanceGroup {
            id: name.to_string(),
            name: name.to_string(),
            collapsed: true,
        });
    }
}

/// Set the display order to exactly `names` (Edit Group List drag).
pub fn set_group_order_by_name(layout: &mut InstanceLayout, names: &[String]) {
    let mut reordered = Vec::with_capacity(names.len());
    for name in names {
        if let Some(g) = layout.groups.iter().find(|g| &g.name == name) {
            reordered.push(g.clone());
        } else {
            reordered.push(InstanceGroup {
                id: name.clone(),
                name: name.clone(),
                collapsed: false,
            });
        }
    }
    layout.groups = reordered;
}
