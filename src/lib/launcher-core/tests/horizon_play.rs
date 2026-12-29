//! Setting a Rust instance up and what is checked before it starts.

mod horizon_engine_support;
#[path = "horizon_native_support/mod.rs"]
mod native_support;

use horizon_engine_support::*;
use launcher_core::config;
use launcher_core::rust::instances;
use launcher_core::rust::native::{NativeConsent, NativeDirs, NativeError};
use launcher_core::rust::play::{
    allowed_before, build_native, enabled_native_mods, set_up, turn_off_taken_down, SetupProgress,
    SetupStep,
};
use launcher_core::rust::release::Engine;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

static RUNNING: AtomicBool = AtomicBool::new(false);

/// An instance on a fake engine whose game files are prepared already.
fn ready_instance(minecraft: &str, version: &str) -> (String, Engine) {
    let engine = fake_engine(version);
    let steer = |name: &str, text: &str| std::fs::write(engine.dir.join(name), text).unwrap();
    steer(
        "research-lock.json",
        &format!(r#"{{"minecraft": {{"version": "{minecraft}"}}}}"#),
    );
    steer("horizon-prepare.api", &api_reply(minecraft, 31, &PREPARE_OPTIONS));
    steer("wants", "layout 31");
    let resources = config::rust_prepared_engine_dir()
        .unwrap()
        .join(format!("{minecraft}-s7-o31"));
    std::fs::create_dir_all(&resources).unwrap();
    std::fs::write(resources.join("stamp"), "layout 31").unwrap();
    let cfg = instances::new_config(version, "Unknown", version, 0);
    (instances::create_in_group(&cfg, None).unwrap(), engine)
}

fn config_of(rel: &str) -> launcher_core::java::instances::InstanceConfig {
    let raw = std::fs::read(instances::dir_of(rel).unwrap().join("instance.json")).unwrap();
    serde_json::from_slice(&raw).unwrap()
}

#[test]
fn what_is_there_already_is_used_and_noted() {
    let (rel, engine) = ready_instance("26.4.1", "play-ready");
    assert!(!config_of(&rel).prepared);
    let seen: Mutex<Vec<SetupStep>> = Mutex::default();
    let progress = |update: SetupProgress| seen.lock().unwrap().push(update.step);

    let ready = set_up(&rel, &account("msa"), &progress, &RUNNING).unwrap();

    assert_eq!(ready.engine, engine);
    assert!(ready.resources.ends_with("26.4.1-s7-o31"));
    let cfg = config_of(&rel);
    assert!(cfg.prepared);
    assert_eq!(cfg.game_version, "26.4.1");
    assert_eq!(
        *seen.lock().unwrap(),
        [SetupStep::Account, SetupStep::Engine, SetupStep::GameFiles]
    );
}

#[test]
fn nobody_stops_before_anything_else_and_any_account_plays() {
    let (rel, engine) = ready_instance("26.4.2", "play-legacy");
    let nobody = launcher_core::java::launch::LaunchAccount {
        username: String::new(),
        ..account("msa")
    };

    let error = set_up(&rel, &nobody, &|_| (), &RUNNING).unwrap_err();

    assert!(error.to_string().contains("Sign in"), "{error}");
    assert!(!config_of(&rel).prepared);
    assert!(!engine.dir.join("horizon-prepare.calls").exists());

    // An Ely.By or offline account is an account: it prepares the instance.
    let (rel, engine) = ready_instance("26.4.2", "play-elyby");
    set_up(&rel, &account("legacy"), &|_| (), &RUNNING).unwrap();
    assert!(config_of(&rel).prepared);
    assert!(engine.dir.join("horizon-prepare.calls").exists());
}

#[test]
fn native_mods_need_consent_for_exactly_themselves() {
    let (rel, _) = ready_instance("26.4.3", "play-native");
    let ready = set_up(&rel, &account("msa"), &|_| (), &RUNNING).unwrap();
    let game = instances::dir_of(&rel).unwrap().join("minecraft");
    let folder = game.join("horizon-native-mods");
    native_support::native_mod(&folder, "wings", "1.0.0");
    native_support::native_mod(&folder, "hats", "1.0.0");
    assert!(enabled_native_mods(&rel).unwrap().is_empty(), "off until turned on");

    std::fs::write(game.join("horizon-mods.txt"), "mod.wings:true\n").unwrap();
    let mods = enabled_native_mods(&rel).unwrap();

    let ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["wings"]);
    let dirs = NativeDirs::of_launcher().unwrap();
    assert!(!allowed_before(&dirs, &ready.engine.version, &mods));
    assert!(!allowed_before(&dirs, &ready.engine.version, &[]));
    let nothing = NativeConsent::for_mods(&[]);
    let refused = build_native(&ready, &rel, &mods, &nothing, false, &RUNNING, &mut |_| ());
    assert!(matches!(refused, Err(NativeError::ConsentNeeded(_))));
}

#[test]
fn a_start_offline_works_without_a_saved_index() {
    let (rel, _) = ready_instance("26.4.4", "play-offline");

    assert!(turn_off_taken_down(&rel, false).unwrap().is_empty());
}
