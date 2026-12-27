//! Rust instances on disk, beside the Java ones.

use launcher_core::java::instances::{
    create_java_instance_in_group, load_java_instances, InstanceConfig,
};
use launcher_core::java::layout;
use launcher_core::rust::instances;
use launcher_core::rust::release::Engine;
use launcher_core::{config, data};
use std::sync::Once;

const ENGINE_VERSION: &str = "nightly-2026-12-25-0342a42";

static HOME: Once = Once::new();

fn pin_home() {
    HOME.call_once(|| {
        let name = format!("folamc-rust-instances-{}", uuid::Uuid::new_v4());
        let home = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&home).unwrap();
        data::set_base_dir(home);
    });
}

fn config_of(name: &str) -> InstanceConfig {
    instances::new_config(name, "26.4.1", ENGINE_VERSION, 7)
}

fn rels() -> Vec<String> {
    instances::load_entries().into_iter().map(|e| e.slug).collect()
}

#[test]
fn an_instance_is_created_listed_and_edited_in_its_group() {
    pin_home();
    let rel = instances::create_in_group(&config_of("My World"), Some("Edit group")).unwrap();
    assert_eq!(rel, "Edit group/my-world");

    instances::update(&rel, |cfg| cfg.name = "Renamed".into()).unwrap();

    let entries = instances::load_entries();
    let entry = entries.iter().find(|e| e.slug == rel).unwrap();
    assert_eq!(entry.cfg.name, "Renamed");
    assert_eq!((entry.cfg.engine.as_str(), entry.cfg.loader.as_str()), ("rust", "Horizon"));
    assert_eq!(entry.cfg.loader_version, ENGINE_VERSION);
    assert!(instances::dir_of(&rel).unwrap().join("minecraft").is_dir());
}

#[test]
fn a_taken_name_gets_a_free_folder() {
    pin_home();
    let first = instances::create_in_group(&config_of("Twice"), None).unwrap();
    let second = instances::create_in_group(&config_of("Twice"), None).unwrap();
    assert_eq!((first.as_str(), second.as_str()), ("twice", "twice-2"));
}

#[test]
fn the_engines_do_not_see_each_others_instances() {
    pin_home();
    let java = InstanceConfig::new_java("Java only", "Vanilla", "1.21.4", "Stable", 0);
    let java_rel = create_java_instance_in_group(&java, None).unwrap();
    let rust_rel = instances::create_in_group(&config_of("Rust only"), None).unwrap();

    assert!(!rels().contains(&java_rel));
    assert!(rels().contains(&rust_rel));
    assert!(load_java_instances().iter().all(|cfg| cfg.name != "Rust only"));
}

#[test]
fn paths_outside_the_folder_are_refused() {
    pin_home();
    for rel in ["", "..", "../java/instances/x", "a/../../b", "C:/x", "/x", "a\\b"] {
        assert!(instances::dir_of(rel).is_err(), "{rel:?}");
        assert!(instances::update(rel, |_| ()).is_err(), "{rel:?}");
    }
    assert!(instances::create_in_group(&config_of("x"), Some("../out")).is_err());
    assert!(instances::create_in_group(&config_of("x"), Some("con")).is_err());
}

#[test]
fn an_instance_is_no_group() {
    pin_home();
    let rel = instances::create_in_group(&config_of("Not a group"), None).unwrap();
    assert!(instances::create_in_group(&config_of("x"), Some(&rel)).is_err());
}

#[test]
fn rust_groups_have_their_own_layout_file() {
    pin_home();
    let mut groups = layout::InstanceLayout::default();
    layout::add_group_named(&mut groups, "Rust group");

    instances::save_layout(&groups).unwrap();

    assert_eq!(instances::load_layout(), groups);
    assert!(layout::load().groups.is_empty());
    assert_ne!(
        config::rust_instances_layout_path().unwrap(),
        config::instances_layout_path().unwrap()
    );
}

#[test]
fn an_installed_build_knows_its_minecraft_version() {
    pin_home();
    let dir = config::horizon_download_dir().unwrap().join("nightly-test");
    std::fs::create_dir_all(&dir).unwrap();
    let engine = Engine { version: "nightly-test".into(), dir: dir.clone() };
    assert!(engine.minecraft_version().is_err());

    let write = |lock: &str| std::fs::write(dir.join("research-lock.json"), lock).unwrap();
    write(r#"{"minecraft": {"version": "26.4.1", "java_major": 25}}"#);
    assert_eq!(engine.minecraft_version().unwrap(), "26.4.1");
    for bad in ["{}", "no json", r#"{"minecraft": {"version": "../x"}}"#] {
        write(bad);
        assert!(engine.minecraft_version().is_err(), "{bad}");
    }
}

#[test]
fn a_name_windows_reserves_still_gives_a_usable_folder() {
    pin_home();

    let rel = instances::create_in_group(&config_of("Con"), None).unwrap();

    assert_eq!(rel, "con-instance");
    instances::update(&rel, |cfg| cfg.name = "Still works".into()).unwrap();
}
