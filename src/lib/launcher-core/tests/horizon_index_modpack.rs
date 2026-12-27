//! Horizon modpacks: `.hpack` from the index, `.hfmc` out and in again.

mod horizon_index_support;

use horizon_index_support::*;
use launcher_core::config;
use launcher_core::java::instances::InstanceConfig;
use launcher_core::rust::content::{
    game_dir, install_blocking, list_installed_blocking, set_enabled_blocking, InstallRequest,
};
use launcher_core::rust::index::{Index, SUNRISE_NOT_YET};
use launcher_core::rust::modpack::{
    export_pack_blocking, import_pack_blocking, install_pack_blocking, native_mods_of,
    preview_pack_blocking, ExportOptions, PackOptions, PackReport,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Tests here look at the whole instances folder, so one runs at a time.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    pin_home();
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

const OPTIONS: PackOptions =
    PackOptions { name: None, group: None, engine_version: "0.2.0", allow_native: false, cancel: None };

fn import(index: &Index, path: &Path, options: &PackOptions) -> anyhow::Result<PackReport> {
    import_pack_blocking(index, path, options, &|_, _, _| {})
}

fn install_pack(index: &Index, id: &str, options: &PackOptions) -> anyhow::Result<PackReport> {
    install_pack_blocking(index, id, None, GAME, options, &|_, _, _| {})
}

fn instances() -> PathBuf {
    config::rust_instances_dir().unwrap()
}

fn config_of(rel: &str) -> InstanceConfig {
    serde_json::from_slice(&std::fs::read(instances().join(rel).join("instance.json")).unwrap()).unwrap()
}

fn write(rel: &str, file: &str, content: &[u8]) {
    let path = game_dir(rel).unwrap().join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(rel: &str, file: &str) -> String {
    std::fs::read_to_string(game_dir(rel).unwrap().join(file)).unwrap_or_default()
}

/// (file, is it on) of everything in an instance.
fn switches(rel: &str) -> Vec<(String, Option<bool>)> {
    let mut all: Vec<_> =
        list_installed_blocking(rel).unwrap().into_iter().map(|i| (i.file, i.enabled)).collect();
    all.sort();
    all
}

/// Runs `action`, which must fail and leave no trace; returns its message.
fn refused(action: impl FnOnce() -> anyhow::Result<PackReport>) -> String {
    let before = tree(&instances());
    let error = action().unwrap_err();
    assert_eq!(tree(&instances()), before);
    let staging = config::horizon_dir().unwrap().join("staging");
    assert_eq!(std::fs::read_dir(staging).map_or(0, |dir| dir.count()), 0, "staging is left behind");
    format!("{error:#}")
}

struct Shop {
    server: FakeServer,
    listing: Value,
}

impl Shop {
    fn new() -> Self {
        Self { server: FakeServer::start(), listing: index(Vec::new()) }
    }

    fn sell(&mut self, id: &str, kind: &str, bytes: &[u8]) -> Value {
        let entry = version(id, "1.0.0", kind, bytes);
        self.server.put_file(&entry, bytes);
        self.listing["projects"].as_array_mut().unwrap().push(project(id, kind, vec![entry.clone()]));
        entry
    }

    fn sell_pack(&mut self, pins: &[(&Value, &str, bool)], overrides: &[(&str, &[u8])]) -> Vec<u8> {
        let mut manifest = format!(
            "format = 1\nid = \"starter\"\nname = \"Starter\"\nversion = \"1.0.0\"\n\
             authors = [\"Someone\"]\ngame = \"{GAME}\"\n"
        );
        let mut requires = Vec::new();
        for (entry, id, on) in pins {
            let sha = entry["file"]["sha256"].as_str().unwrap();
            manifest += &format!("[[mods]]\nid = \"{id}\"\nversion = \"1.0.0\"\nsha256 = \"{sha}\"\non = {on}\n");
            requires.push(json!({"id": id, "version": "1.0.0", "sha256": sha}));
        }
        let mut files = vec![("horizon-modpack.toml", manifest.as_bytes())];
        files.extend_from_slice(overrides);
        let bytes = zip(&files);
        let entry = with(version("starter", "1.0.0", "modpack", &bytes), "requires", json!(requires));
        self.server.put_file(&entry, &bytes);
        self.listing["projects"].as_array_mut().unwrap().push(project("starter", "modpack", vec![entry]));
        bytes
    }

    fn index(&self) -> Index {
        self.server.load(&self.listing)
    }
}

#[test]
fn an_index_modpack_becomes_its_own_instance() {
    let _alone = alone();
    let mut shop = Shop::new();
    let hud = shop.sell("hud", "mod", &content_mod("hud", "1.0.0"));
    let quiet = shop.sell("quiet", "mod", &content_mod("quiet", "1.0.0"));
    let zoom = shop.sell("zoom", "native-mod", &native_mod("zoom", "1.0.0"));
    shop.sell_pack(
        &[(&hud, "hud", true), (&quiet, "quiet", false), (&zoom, "zoom", true)],
        &[
            ("overrides/options.txt", b"lang:fr_fr\n"),
            ("overrides/horizon-mods/.horizon-mod-data/hud/corner.txt", b"left"),
        ],
    );
    let index = shop.index();
    let starter = index.project("starter").unwrap();
    assert_eq!(native_mods_of(&index, &starter.versions[0]), ["ZOOM"]);

    let first = install_pack(&index, "starter", &OPTIONS).unwrap();
    assert_eq!((first.rel.as_str(), first.name.as_str()), ("starter", "Starter"));
    assert_eq!(first.native_left_off, ["ZOOM"]);
    let config = config_of("starter");
    assert_eq!((config.engine.as_str(), config.loader.as_str()), ("rust", "Horizon"));
    assert_eq!((config.game_version.as_str(), config.loader_version.as_str()), (GAME, "0.2.0"));
    assert_eq!(
        switches("starter"),
        [
            ("horizon-mods/hud.hmod".to_owned(), Some(true)),
            ("horizon-mods/quiet.hmod".to_owned(), Some(false)),
            ("horizon-native-mods/zoom.hmod".to_owned(), Some(false)),
        ]
    );
    assert_eq!(read("starter", "horizon-mods/.horizon-mod-data/hud/corner.txt"), "left");
    assert_eq!(list_installed_blocking("starter").unwrap()[0].pack.as_deref(), Some("starter"));

    // Again, with permission: beside the first one, which stays as it was.
    let allowed = PackOptions { allow_native: true, ..OPTIONS };
    let second = install_pack(&index, "starter", &allowed).unwrap();
    assert_eq!(second.rel, "starter-2");
    assert!(second.native_left_off.is_empty());
    assert_eq!(switches("starter-2")[2].1, Some(true));
}

#[test]
fn an_index_modpack_is_whole_or_not_there() {
    let _alone = alone();
    let mut shop = Shop::new();
    let hud = shop.sell("hud", "mod", &content_mod("hud", "1.0.0"));
    shop.sell_pack(&[(&hud, "hud", true)], &[]);
    shop.listing["revoked"] = json!([{"id": "hud", "reason": "Broke worlds."}]);
    let revoked = shop.index();
    assert!(refused(|| install_pack(&revoked, "starter", &OPTIONS)).contains("Broke worlds."));

    shop.listing["revoked"] = json!([]);
    let index = shop.index();
    shop.server.put_file(&hud, b"something else");
    assert!(refused(|| install_pack(&index, "starter", &OPTIONS)).contains("not the file"));
}

#[test]
fn a_modpack_may_only_hold_what_is_allowed() {
    let _alone = alone();
    for path in [
        "overrides/../../evil.txt",
        "/overrides/options.txt",
        "overrides/C:/evil.txt",
        "overrides\\options.txt",
        "overrides/horizon-mods/evil.hmod",
        "overrides/horizon-mods/.horizon-mod-data/other/x",
        "overrides/resourcepacks/../options.txt",
        "overrides/servers.dat",
        "instance.json",
    ] {
        let mut shop = Shop::new();
        shop.sell_pack(&[], &[(path, b"x")]);
        let index = shop.index();
        refused(|| install_pack(&index, "starter", &OPTIONS));
    }
}

fn hfmc(content: Value, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut manifest = json!({
        "formatVersion": 1, "provider": "horizon", "name": "Shared",
        "gameVersion": GAME, "engineVersion": "0.1.0", "content": [], "enabledMods": [],
    });
    for (key, value) in content.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    let manifest = manifest.to_string();
    let mut all = vec![("hfmc.index.json", manifest.as_bytes())];
    all.extend_from_slice(files);
    zip(&all)
}

fn saved(name: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch("packs").join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The names in a zip's central directory.
fn entry_names(zip: &[u8]) -> Vec<String> {
    let number = |at: usize, size: usize| {
        zip[at..at + size].iter().rev().fold(0, |sum, byte| sum << 8 | usize::from(*byte))
    };
    let end = zip.len() - 22;
    let mut at = number(end + 16, 4);
    let mut names = Vec::new();
    while at < end {
        let length = number(at + 28, 2);
        names.push(String::from_utf8(zip[at + 46..at + 46 + length].to_vec()).unwrap());
        at += 46 + length + number(at + 30, 2) + number(at + 32, 2);
    }
    names
}

#[test]
fn an_instance_survives_export_and_import() {
    let _alone = alone();
    let mut shop = Shop::new();
    shop.sell("hud", "mod", &content_mod("hud", "1.0.0"));
    shop.sell("quiet", "mod", &content_mod("quiet", "1.0.0"));
    shop.sell("zoom", "native-mod", &native_mod("zoom", "1.0.0"));
    shop.sell("look", "resourcepack", &resource_pack("index"));
    let index = shop.index();
    let rel = instance("Travel Kit");
    for id in ["hud", "quiet", "zoom", "look"] {
        let request = InstallRequest { id, allow_native: true, ..Default::default() };
        let done = install_blocking(&index, &rel, &request, &|_, _, _| {}).unwrap();
        set_enabled_blocking(&rel, &done[0].file, id != "quiet").unwrap();
    }
    write(&rel, "options.txt", format!("lastServer:203.0.113.9\n{}lang:fr_fr\n", read(&rel, "options.txt")).as_bytes());
    write(&rel, "horizon-mods/mine.hmod", &content_mod("mine", "0.1.0"));
    write(&rel, "resourcepacks/hand made.zip", b"zip");
    for private in [
        "logs/latest.log", "crash-reports/a.txt", "screenshots/a.png", "saves/World/level.dat",
        "servers.dat", "session.json", "accounts.json", "config/login.toml",
        "horizon-mods/.horizon-mod-data/hud/token", "horizon-native-mods/own/target/debug/own.dll",
    ] {
        write(&rel, private, b"PRIVATE");
    }
    let path = scratch("export").join("kit.hfmc");
    let exported = export_pack_blocking(&rel, &path, &ExportOptions::default()).unwrap();
    assert_eq!((exported.referenced, exported.bundled), (4, 4));
    assert!(exported.left_out.is_empty());
    assert_eq!(
        entry_names(&std::fs::read(&path).unwrap()),
        [
            "hfmc.index.json",
            "overrides/horizon-mods.txt",
            "overrides/horizon-mods/mine.hmod",
            "overrides/options.txt",
            "overrides/resourcepacks/hand made.zip",
        ]
    );

    let preview = preview_pack_blocking(&index, &path).unwrap();
    assert_eq!((preview.name.as_str(), preview.from_index, preview.bundled), ("Travel Kit", 4, 4));
    assert_eq!(preview.native_mods, ["ZOOM"]);

    let report = import(&index, &path, &PackOptions { allow_native: true, ..OPTIONS }).unwrap();
    assert_eq!(report.name, "Travel Kit");
    assert_ne!(report.rel, rel);
    assert!(report.missing.is_empty() && report.native_left_off.is_empty());
    assert_eq!(switches(&report.rel), switches(&rel));
    assert_eq!(read(&report.rel, "resourcepacks/hand made.zip"), "zip");
    let options = read(&report.rel, "options.txt");
    assert!(options.contains("lang:fr_fr") && !options.contains("lastServer"), "{options}");
    let (old, new) = (config_of(&rel), config_of(&report.rel));
    assert_eq!((new.icon_seed, new.loader_version, new.engine), (old.icon_seed, old.loader_version, old.engine));

    // Mod data only on request.
    let everything = ExportOptions { mod_data: true, settings: false, ..ExportOptions::default() };
    let more = export_pack_blocking(&rel, &path, &everything).unwrap();
    assert_eq!(more.bundled, 4);
    assert!(export_pack_blocking(&rel, &path.with_extension("zip"), &everything).is_err());
}

#[test]
fn every_export_can_be_imported() {
    let _alone = alone();
    let index = Shop::new().index();
    let rel = instance("odd");
    let mut config = serde_json::to_value(config_of(&rel)).unwrap();
    config["name"] = json!(format!("Long\n{}", "x".repeat(200)));
    std::fs::write(instances().join(&rel).join("instance.json"), config.to_string()).unwrap();
    write(&rel, "horizon-mods/broken.hmod", b"?");
    write(&rel, "horizon-native-mods/half/horizon-mod.toml", b"no manifest");
    write(&rel, "horizon-native-mods/half/src/lib.rs", b"");
    write(&rel, "horizon-native-mods/halfway.hmod", &native_mod("halfway", "1.0.0"));
    let path = scratch("export").join("odd.hfmc");
    let exported = export_pack_blocking(&rel, &path, &ExportOptions::default()).unwrap();
    assert_eq!(exported.left_out, ["horizon-mods/broken.hmod", "horizon-native-mods/half"]);
    let report = import(&index, &path, &OPTIONS).unwrap();
    assert_eq!(switches(&report.rel), [("horizon-native-mods/halfway.hmod".to_owned(), Some(false))]);

    // Never played: there is no game folder yet.
    let rel = instance("untouched");
    std::fs::remove_dir_all(game_dir(&rel).unwrap()).unwrap();
    export_pack_blocking(&rel, &path, &ExportOptions::default()).unwrap();
    import(&index, &path, &OPTIONS).unwrap();
}

#[test]
fn a_native_mod_in_the_file_waits_for_permission() {
    let _alone = alone();
    let native = native_mod("hidden", "1.0.0");
    let manifest = b"id = \"folder\"\nname = \"Folder\"\nversion = \"1\"\n[native]\n";
    let bytes = hfmc(
        json!({"enabledMods": ["hidden", "folder"], "name": "CON"}),
        &[
            // Where only sandboxed mods belong.
            ("overrides/horizon-mods/nice.hmod", &native),
            ("overrides/horizon-native-mods/folder/horizon-mod.toml", manifest),
            ("overrides/horizon-mods.txt", b"mod.hidden:true\nmod.folder:true\nkey.a:b\n"),
        ],
    );
    let path = saved("native.hfmc", &bytes);
    let index = Shop::new().index();
    assert_eq!(preview_pack_blocking(&index, &path).unwrap().native_mods.len(), 2);
    let report = import(&index, &path, &OPTIONS).unwrap();
    assert_eq!(report.rel, "con-instance");
    assert_eq!(report.native_left_off.len(), 2);
    assert!(switches(&report.rel).iter().all(|(_, on)| *on == Some(false)));
    assert!(!read(&report.rel, "horizon-mods.txt").contains("true"));
    let unreadable = hfmc(json!({}), &[("overrides/horizon-mods/x.hmod", b"?")]);
    refused(|| import(&index, &saved("bad.hfmc", &unreadable), &OPTIONS));
}

#[test]
fn content_that_is_gone_is_named() {
    let _alone = alone();
    let mut shop = Shop::new();
    let hud = shop.sell("hud", "mod", &content_mod("hud", "1.0.0"));
    let bad = shop.sell("bad", "mod", &content_mod("bad", "1.0.0"));
    shop.listing["revoked"] = json!([{"id": "bad", "reason": "Stole things."}]);
    let index = shop.index();
    let item = |id: &str, sha: &Value| json!({"id": id, "kind": "mod", "version": "1.0.0", "sha256": sha});
    let sha = |entry: &Value| entry["file"]["sha256"].clone();
    let content = json!([item("hud", &sha(&hud)), item("bad", &sha(&bad)), item("gone", &sha(&hud))]);
    let path = saved("some.hfmc", &hfmc(json!({"content": content}), &[]));
    let report = import(&index, &path, &PackOptions { group: Some("Friends"), ..OPTIONS }).unwrap();
    assert_eq!(report.rel, "Friends/shared");
    assert_eq!(report.missing.len(), 2);
    assert!(report.missing[0].contains("Stole things."));
    assert_eq!(switches(&report.rel).len(), 1);

    // Another file under the same name is not what the pack asked for.
    let other = json!([item("hud", &json!("0".repeat(64)))]);
    let path = saved("other.hfmc", &hfmc(json!({"content": other}), &[]));
    assert_eq!(import(&index, &path, &OPTIONS).unwrap().missing.len(), 1);
    shop.server.break_with(Some(500));
    let content = json!([item("hud", &sha(&hud))]);
    let path = saved("offline.hfmc", &hfmc(json!({"content": content}), &[]));
    refused(|| import(&index, &path, &OPTIONS));
}

#[test]
fn a_file_with_unsafe_paths_or_values_is_refused() {
    let _alone = alone();
    let index = Shop::new().index();
    let good: &[u8] = b"x";
    for path in [
        "overrides/../../../evil.txt", "overrides//options.txt", "/etc/passwd", "C:\\evil.txt",
        "overrides/config/C:/evil", "overrides/config/..\\..\\evil", "overrides/config/nul.txt",
        "overrides/config/a:stream", "overrides/config/dot.", "overrides/servers.dat",
        "overrides/saves/w/level.dat", "overrides/resourcepacks/run.exe", "extra.txt",
    ] {
        let bytes = hfmc(json!({}), &[(path, good)]);
        refused(|| import(&index, &saved("evil.hfmc", &bytes), &OPTIONS));
    }
    let twice = hfmc(json!({}), &[("overrides/config/a", good), ("overrides/config/A", good)]);
    refused(|| import(&index, &saved("twice.hfmc", &twice), &OPTIONS));
    for bad in [
        json!({"formatVersion": 2}), json!({"provider": "other"}), json!({"name": " "}),
        json!({"gameVersion": "../26"}), json!({"content": [{"id": "../x", "kind": "mod", "version": "1", "sha256": "0".repeat(64)}]}),
    ] {
        refused(|| import(&index, &saved("bad.hfmc", &hfmc(bad.clone(), &[])), &OPTIONS));
    }
    let fine = saved("fine.hfmc", &hfmc(json!({}), &[]));
    for group in ["..", "a/b", "C:"] {
        refused(|| import(&index, &fine, &PackOptions { group: Some(group), ..OPTIONS }));
    }
}

#[test]
fn a_file_that_unpacks_to_more_than_it_says_is_refused() {
    let _alone = alone();
    use std::io::Write;
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&vec![0; 8 << 20]).unwrap();
    let bomb = encoder.finish().unwrap();
    let mut bytes = hfmc(json!({}), &[("overrides/config/bomb", &bomb)]);
    // Mark the entry as deflated; its stated size stays the packed one.
    let name = b"overrides/config/bomb";
    let places: Vec<usize> =
        (0..bytes.len() - name.len()).filter(|&at| bytes[at..].starts_with(name)).collect();
    bytes[places[0] - 30 + 8] = 8;
    bytes[places[1] - 46 + 10] = 8;
    let index = Shop::new().index();
    let message = refused(|| import(&index, &saved("bomb.hfmc", &bytes), &OPTIONS));
    assert!(message.contains("damaged"), "{message}");
}

#[test]
fn sunrise_modpacks_wait_for_0_1_3() {
    let _alone = alone();
    let index = Shop::new().index();
    let path = saved("pack.sfmc", b"anything");
    assert_eq!(refused(|| import(&index, &path, &OPTIONS)), SUNRISE_NOT_YET);
    assert_eq!(preview_pack_blocking(&index, &path).unwrap_err().to_string(), SUNRISE_NOT_YET);
    let rel = instance("sunset");
    let error = export_pack_blocking(&rel, &path, &ExportOptions::default()).unwrap_err();
    assert_eq!(error.to_string(), SUNRISE_NOT_YET);
}

#[test]
fn a_cancelled_import_creates_no_instance() {
    let _alone = alone();
    let path = saved("cancelled.hfmc", &hfmc(json!({}), &[]));
    let index = Shop::new().index();
    let cancel = std::sync::atomic::AtomicBool::new(true);
    let options = PackOptions { cancel: Some(&cancel), ..OPTIONS };

    refused(|| import(&index, &path, &options));
}
