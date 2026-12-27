//! Files of the player's own, packs from other sites, and what an install
//! or a removal affects.

mod horizon_index_support;

use horizon_index_support::*;
use launcher_core::java::catalog::CatalogKind;
use launcher_core::java::modinstall::{load_origins_blocking, InstalledOrigin, ModFile};
use launcher_core::rust::content::*;
use launcher_core::rust::release::Cancelled;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch("local").join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn add(rel: &str, name: &str, kind: CatalogKind, bytes: &[u8]) -> anyhow::Result<InstalledContent> {
    add_file_blocking(rel, &file(name, bytes), kind, None)
}

fn write(rel: &str, file: &str, content: &[u8]) {
    let path = game_dir(rel).unwrap().join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[test]
fn a_mod_file_is_added_once_under_its_id() {
    let rel = instance("add-mod");
    let added = add(&rel, "download (3).hmod", CatalogKind::Mod, &content_mod("hud", "1.0.0")).unwrap();
    assert_eq!((added.file.as_str(), added.enabled), ("horizon-mods/hud.hmod", Some(true)));
    let again = add(&rel, "hud.hmod", CatalogKind::Mod, &content_mod("hud", "2.0.0")).unwrap_err();
    assert!(again.to_string().contains("already"), "{again}");
    assert!(add(&rel, "sodium.jar", CatalogKind::Mod, b"PK").is_err());
    assert!(add(&rel, "broken.hmod", CatalogKind::Mod, b"nothing").is_err());
}

#[test]
fn a_native_mod_file_never_starts_switched_on() {
    let rel = instance("add-native");
    write(&rel, "horizon-mods.txt", b"mod.zoom:true\n");
    let added = add(&rel, "zoom.hmod", CatalogKind::Mod, &native_mod("zoom", "1.0.0")).unwrap();
    assert_eq!(added.file, "horizon-native-mods/zoom.hmod");
    assert!(added.native);
    assert_eq!(added.enabled, Some(false));
}

#[test]
fn pack_files_must_be_what_the_tab_holds() {
    let rel = instance("add-packs");
    let pack = resource_pack("a");
    assert_eq!(add(&rel, "Look.zip", CatalogKind::ResourcePack, &pack).unwrap().enabled, Some(false));
    assert!(add(&rel, "Look.zip", CatalogKind::ResourcePack, &pack).is_err());
    assert!(add(&rel, "Look 2.zip", CatalogKind::Shader, &pack).is_err());
    let shader = zip(&[("horizon-shaders.toml", b"id = \"glow\"\n")]);
    let glow = add(&rel, "glow.hshader", CatalogKind::Shader, &shader).unwrap();
    // The game writes a picked shader pack by its id.
    write(&rel, "horizon-graphics.txt", b"pickedShaderPack:horizon:glow\n");
    let is_on = |rel: &str| {
        list_installed_blocking(rel).unwrap().into_iter().find(|i| i.file == glow.file).unwrap().enabled
    };
    assert_eq!(is_on(&rel), Some(true));
    set_enabled_blocking(&rel, &glow.file, false).unwrap();
    assert_eq!(is_on(&rel), Some(false));

    let data = zip(&[("pack.mcmeta", b"{}"), ("data/x/y.json", b"{}")]);
    let path = file("rules.zip", &data);
    assert!(add_file_blocking(&rel, &path, CatalogKind::DataPack, Some("Nowhere")).is_err());
    write(&rel, "saves/Home/level.dat", b"");
    let rules = add_file_blocking(&rel, &path, CatalogKind::DataPack, Some("Home")).unwrap();
    assert_eq!(rules.file, "saves/Home/datapacks/rules.zip");
}

#[test]
fn an_install_names_the_native_mods_it_brings_and_a_removal_who_needs_it() {
    let rel = instance("needs");
    let server = FakeServer::start();
    let manifest = format!("{}[dependencies]\nlib = \"1\"\n", mod_manifest("app", "1.0.0"));
    let app = zip(&[("horizon-mod.toml", manifest.as_bytes())]);
    let lib = native_mod("lib", "1.0.0");
    let mut app_entry = version("app", "1.0.0", "mod", &app);
    app_entry["dependencies"] = json!([{"id": "lib", "version": "1", "sha256": ""}]);
    let lib_entry = version("lib", "1.0.0", "native-mod", &lib);
    server.put_file(&app_entry, &app);
    server.put_file(&lib_entry, &lib);
    let index = server.load(&index(vec![
        project("app", "mod", vec![app_entry]),
        project("lib", "native-mod", vec![lib_entry]),
    ]));
    let request = InstallRequest { id: "app", ..Default::default() };
    let plan = plan_blocking(&index, &rel, &request).unwrap();
    let native: Vec<_> = plan.iter().map(|item| (item.id.as_str(), item.native)).collect();
    assert_eq!(native, [("lib", true), ("app", false)]);

    // Cancelled before anything arrives: nothing is there.
    let cancel = AtomicBool::new(true);
    let stopped = InstallRequest { cancel: Some(&cancel), ..request };
    let error = install_blocking(&index, &rel, &stopped, &|_, _, _| {}).unwrap_err();
    assert!(error.is::<Cancelled>(), "{error:#}");
    assert!(tree(&game_dir(&rel).unwrap()).is_empty());

    install_blocking(&index, &rel, &request, &|_, _, _| {}).unwrap();
    assert_eq!(dependents_blocking(&rel, "horizon-native-mods/lib.hmod").unwrap(), ["APP"]);
    assert!(dependents_blocking(&rel, "horizon-mods/app.hmod").unwrap().is_empty());
}

fn remote(server: &FakeServer, name: &str, label: &str, bytes: &[u8]) -> ModFile {
    server.put(name, bytes);
    ModFile {
        label: label.into(),
        filename: name.into(),
        url: format!("{}{name}", server.endpoints().files_url),
        size: bytes.len() as u64,
        game_versions: vec![GAME.into()],
        loaders: Vec::new(),
        date_published: String::new(),
        downloads: 0,
    }
}

#[test]
fn a_pack_from_another_site_is_installed_updated_and_forgotten() {
    let rel = instance("catalog");
    let folder = launcher_core::config::rust_instances_dir().unwrap().join(&rel);
    let server = FakeServer::start();
    let origin = InstalledOrigin {
        source: "modrinth".into(),
        project_id: "abc".into(),
        label: "1".into(),
        game_version: GAME.into(),
        loader: "Any".into(),
    };
    let go = |file: &ModFile, cancel: bool| {
        let cancel = AtomicBool::new(cancel);
        install_catalog_pack_blocking(&rel, CatalogKind::ResourcePack, None, file, &origin, &cancel)
    };
    let wrong = remote(&server, "wrong.zip", "1", &zip(&[("readme.txt", b"hello")]));
    assert!(go(&wrong, false).is_err());
    let first = remote(&server, "look-1.zip", "1", &resource_pack("one"));
    assert!(go(&first, true).unwrap_err().is::<Cancelled>());
    assert!(tree(&folder).iter().all(|file| file == "instance.json"), "{:?}", tree(&folder));

    let old = go(&first, false).unwrap();
    assert_eq!((old.file.as_str(), old.enabled), ("resourcepacks/look-1.zip", Some(false)));
    set_enabled_blocking(&rel, &old.file, true).unwrap();
    let update = CatalogUpdate {
        file: old.file,
        name: "look-1.zip".into(),
        origin: origin.clone(),
        newest: remote(&server, "look-2.zip", "2", &resource_pack("two")),
    };
    let new = update_catalog_pack_blocking(&rel, &update, &AtomicBool::new(false)).unwrap();
    assert_eq!((new.file.as_str(), new.enabled), ("resourcepacks/look-2.zip", Some(true)));
    let known = load_origins_blocking(&folder);
    assert_eq!(known.len(), 1);
    assert_eq!((known[0].0.as_str(), known[0].1.label.as_str()), ("look-2.zip", "2"));
    remove_blocking(&rel, &new.file).unwrap();
    assert!(load_origins_blocking(&folder).is_empty());
    assert_eq!(list_installed_blocking(&rel).unwrap(), []);
}

#[test]
fn packs_of_the_previous_game_suit_the_next_one() {
    assert_eq!(pack_games("26.4.1"), ["26.4.1", "26.3", "26.4"]);
    assert_eq!(pack_games("1.21"), ["1.21"]);
}
