//! Installing content from the index into instances.

mod horizon_index_support;

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use horizon_index_support::*;
use launcher_core::rust::content::{
    find_updates_blocking, game_dir, install_blocking, list_installed_blocking, remove_blocking,
    set_enabled_blocking, turn_off_revoked_blocking, update_blocking, InstallRequest,
    InstalledContent,
};
use launcher_core::rust::index::Index;
use serde_json::{json, Value};

const PREHASHED_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";

fn ask(id: &str) -> InstallRequest<'_> {
    InstallRequest { id, ..Default::default() }
}

fn install(index: &Index, rel: &str, request: &InstallRequest) -> anyhow::Result<Vec<InstalledContent>> {
    install_blocking(index, rel, request, &|_, _, _| {})
}

fn read(rel: &str, file: &str) -> String {
    std::fs::read_to_string(game_dir(rel).unwrap().join(file)).unwrap_or_default()
}

fn write(rel: &str, file: &str, content: &[u8]) {
    let path = game_dir(rel).unwrap().join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// A server with one project whose file is `bytes`.
fn single(id: &str, kind: &str, bytes: &[u8]) -> (FakeServer, Value) {
    let server = FakeServer::start();
    let entry = version(id, "1.0.0", kind, bytes);
    server.put_file(&entry, bytes);
    (server, project(id, kind, vec![entry]))
}

fn refusal(rel: &str, project: Value, server: &FakeServer) -> String {
    let id = project["id"].as_str().unwrap().to_owned();
    let index = server.load(&index(vec![project]));
    let error = install(&index, rel, &ask(&id)).unwrap_err();
    assert_eq!(tree(&game_dir(rel).unwrap()), Vec::<String>::new(), "nothing may be left behind");
    format!("{error:#}")
}

#[test]
fn a_mod_is_installed_switched_and_removed() {
    let rel = instance("plain-mod");
    write(&rel, "horizon-mods.txt", b"key.x.open:key.keyboard.k\n");
    let (server, hud) = single("coords_hud", "mod", &content_mod("coords_hud", "1.0.0"));
    let index = server.load(&index(vec![hud]));
    let done = install(&index, &rel, &ask("coords_hud")).unwrap();
    assert_eq!(done[0].file, "horizon-mods/coords_hud.hmod");
    assert_eq!(list_installed_blocking(&rel).unwrap(), done);
    assert_eq!(read(&rel, "horizon-mods.txt"), "key.x.open:key.keyboard.k\nmod.coords_hud:true\n");

    set_enabled_blocking(&rel, &done[0].file, false).unwrap();
    assert_eq!(list_installed_blocking(&rel).unwrap()[0].enabled, Some(false));
    set_enabled_blocking(&rel, &done[0].file, true).unwrap();
    remove_blocking(&rel, &done[0].file).unwrap();
    assert!(list_installed_blocking(&rel).unwrap().is_empty());
    assert_eq!(tree(&game_dir(&rel).unwrap()), ["horizon-mods.txt"]);
    assert!(!read(&rel, "horizon-mods.txt").contains("mod.coords_hud:true"));
}

#[test]
fn a_native_mod_stays_off_until_it_is_allowed() {
    let rel = instance("native-mod");
    let (server, zoom) = single("zoom", "native-mod", &native_mod("zoom", "1.0.0"));
    let index = server.load(&index(vec![zoom]));
    let done = install(&index, &rel, &ask("zoom")).unwrap();
    assert_eq!(done[0].file, "horizon-native-mods/zoom.hmod");
    assert_eq!((done[0].native, done[0].enabled), (true, Some(false)));
    let allowed = InstallRequest { allow_native: true, ..ask("zoom") };
    // It was installed off, and installing it again keeps the switch.
    assert_eq!(install(&index, &rel, &allowed).unwrap()[0].enabled, Some(false));
    set_enabled_blocking(&rel, &done[0].file, true).unwrap();
    assert_eq!(install(&index, &rel, &allowed).unwrap()[0].enabled, Some(true));
    assert_eq!(install(&index, &rel, &ask("zoom")).unwrap()[0].enabled, Some(false));
}

#[test]
fn packs_go_where_the_game_reads_them() {
    let rel = instance("packs");
    let shader = zip(&[("horizon-shaders.toml", b"schema = 1\nid = \"glow\"\nversion = \"1.0.0\"\napi = \"0.2\"\n")]);
    let folder = zip(&[("shaders/final.fsh", b"void main() {}")]);
    let data = zip(&[("pack.mcmeta", br#"{"pack":{"min_format":[97],"max_format":99}}"#), ("data/x/y.json", b"{}")]);
    let server = FakeServer::start();
    let mut projects = Vec::new();
    for (id, kind, bytes) in [
        ("glow", "shader", &shader),
        ("folder", "shaderpack", &folder),
        ("look", "resourcepack", &resource_pack("a")),
        ("rules", "datapack", &data),
    ] {
        let entry = version(id, "1.0.0", kind, bytes);
        server.put_file(&entry, bytes);
        projects.push(project(id, kind, vec![entry]));
    }
    let index = server.load(&index(projects));
    let file = |id: &str| install(&index, &rel, &ask(id)).unwrap()[0].clone();

    let glow = file("glow");
    assert_eq!((glow.file.as_str(), glow.enabled), ("shaderpacks/glow-1.0.0.hshader", Some(false)));
    let other = file("folder");
    set_enabled_blocking(&rel, &glow.file, true).unwrap();
    set_enabled_blocking(&rel, &other.file, true).unwrap();
    assert_eq!(read(&rel, "horizon-graphics.txt"), "pickedShaderPack:folder-1.0.0.zip\n");

    write(&rel, "options.txt", b"version:4786\nresourcePacks:[\"vanilla\"]\nlang:fr_fr\n");
    let look = file("look");
    set_enabled_blocking(&rel, &look.file, true).unwrap();
    let options = "version:4786\nresourcePacks:[\"vanilla\",\"file/look-1.0.0.zip\"]\nlang:fr_fr\n";
    assert_eq!(read(&rel, "options.txt"), options);

    assert!(install(&index, &rel, &ask("rules")).unwrap_err().to_string().contains("world"));
    for world in ["../../elsewhere", "missing", "C:"] {
        assert!(install(&index, &rel, &InstallRequest { world: Some(world), ..ask("rules") }).is_err());
    }
    write(&rel, "saves/My World/level.dat", b"");
    let rules = install(&index, &rel, &InstallRequest { world: Some("My World"), ..ask("rules") }).unwrap();
    assert_eq!(rules[0].file, "saves/My World/datapacks/rules-1.0.0.zip");
    assert!(set_enabled_blocking(&rel, &rules[0].file, false).is_err());
}

#[test]
fn a_file_that_is_not_the_listed_one_is_refused() {
    let rel = instance("tampered");
    let good = content_mod("hud", "1.0.0");
    let (server, hud) = single("hud", "mod", &good);
    let mut same_size = good.clone();
    *same_size.last_mut().unwrap() ^= 1;
    server.put_file(&hud["versions"][0], &same_size);
    assert!(refusal(&rel, hud.clone(), &server).contains("not the file"));
    server.put_file(&hud["versions"][0], &good[..good.len() - 1]);
    assert!(refusal(&rel, hud.clone(), &server).contains("not the file"));
    server.put_file(&hud["versions"][0], &[good, vec![0; 4096]].concat());
    assert!(refusal(&rel, hud, &server).contains("bigger"));
}

#[test]
fn a_package_must_match_its_entry() {
    let rel = instance("mismatch");
    let wrong = [
        ("hud", "mod", content_mod("other", "1.0.0")),
        ("hud", "mod", content_mod("hud", "1.0.1")),
        ("hud", "mod", native_mod("hud", "1.0.0")),
        ("hud", "native-mod", content_mod("hud", "1.0.0")),
        ("hud", "mod", b"no zip at all".to_vec()),
        ("hud", "mod", zip(&[("other.txt", b"x")])),
        ("hud", "resourcepack", zip(&[("pack.mcmeta", br#"{"pack":{"pack_format":3}}"#)])),
        ("hud", "shaderpack", zip(&[("readme.txt", b"x")])),
    ];
    for (id, kind, bytes) in wrong {
        let (server, project) = single(id, kind, &bytes);
        refusal(&rel, project, &server);
    }
    let manifest = mod_manifest("hud", "1.0.0");
    for path in ["../evil.txt", "/evil.txt", "C:/evil.txt", "a\\..\\evil.txt", "data/C:/x", "HORIZON-MOD.toml"] {
        let bytes = zip(&[("horizon-mod.toml", manifest.as_bytes()), (path, b"x")]);
        let (server, project) = single("hud", "mod", &bytes);
        refusal(&rel, project, &server);
    }
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A minisign key and its (legacy) signature of `bytes`.
fn sign(secret: u8, bytes: &[u8]) -> (String, String) {
    let key = SigningKey::from_bytes(&[secret; 32]);
    let id = [secret; 8];
    let signature = key.sign(bytes).to_bytes();
    let comment = "timestamp:1";
    let global = key.sign(&[&signature[..], comment.as_bytes()].concat()).to_bytes();
    let public = base64(&[b"Ed", &id[..], key.verifying_key().as_bytes()].concat());
    let text = format!(
        "untrusted comment: test\r\n{}\r\ntrusted comment: {comment}\r\n{}\r\n",
        base64(&[b"Ed", &id[..], &signature[..]].concat()),
        base64(&global)
    );
    (public, text)
}

#[test]
fn a_signed_project_needs_its_authors_signature() {
    let rel = instance("signed");
    let bytes = content_mod("hud", "1.0.0");
    let signed = |key: &str, signature: &str| {
        let (server, mut project) = single("hud", "mod", &bytes);
        project["key"] = json!(key);
        project["versions"][0]["file"]["signature"] = json!(signature);
        (server, project)
    };
    let (key, signature) = sign(1, &bytes);
    let (_, of_other_bytes) = sign(1, b"other");
    let (_, by_other_key) = sign(2, &bytes);
    for bad in [&of_other_bytes, &by_other_key] {
        let (server, project) = signed(&key, bad);
        assert!(refusal(&rel, project, &server).contains("not signed by its author"));
    }
    let (server, project) = signed(PREHASHED_KEY, &signature);
    assert!(refusal(&rel, project, &server).contains("not signed by its author"));

    let (server, project) = signed(&key, &signature);
    let index = server.load(&index(vec![project]));
    assert!(install(&index, &rel, &ask("hud")).unwrap()[0].signed);
}

#[test]
fn files_put_there_by_hand_are_left_alone() {
    let rel = instance("by-hand");
    let (server, look) = single("look", "resourcepack", &resource_pack("index"));
    let bytes = content_mod("hud", "1.0.0");
    let entry = version("hud", "1.0.0", "mod", &bytes);
    server.put_file(&entry, &bytes);
    let index = server.load(&index(vec![look, project("hud", "mod", vec![entry])]));

    write(&rel, "resourcepacks/look-1.0.0.zip", b"mine");
    assert!(install(&index, &rel, &ask("look")).unwrap_err().to_string().contains("already exists"));
    assert_eq!(read(&rel, "resourcepacks/look-1.0.0.zip"), "mine");

    write(&rel, "horizon-mods/My Hud.hmod", &content_mod("hud", "0.1.0"));
    write(&rel, "horizon-mods/broken.hmod", b"?");
    assert!(install(&index, &rel, &ask("hud")).unwrap_err().to_string().contains("My Hud.hmod"));
    let listed = list_installed_blocking(&rel).unwrap();
    let hud = listed.iter().find(|i| i.id.as_deref() == Some("hud")).unwrap();
    assert_eq!((hud.provider, hud.version.as_str(), hud.enabled), (None, "0.1.0", Some(false)));
    set_enabled_blocking(&rel, &hud.file, true).unwrap();
    assert!(read(&rel, "horizon-mods.txt").contains("mod.hud:true"));
    let broken = listed.iter().find(|i| i.name == "broken.hmod").unwrap();
    assert_eq!((broken.id.as_ref(), broken.enabled), (None, None));
    assert!(remove_blocking(&rel, "../instance.json").is_err());
    assert!(install(&index, "../by-hand", &ask("hud")).is_err());
}

#[test]
fn an_installed_mod_changed_by_hand_is_not_replaced() {
    let rel = instance("changed-by-hand");
    let (server, hud) = single("hud", "mod", &content_mod("hud", "1.0.0"));
    let index = server.load(&index(vec![hud]));
    let file = install(&index, &rel, &ask("hud")).unwrap()[0].file.clone();
    write(&rel, &file, b"mine");

    let error = install(&index, &rel, &ask("hud")).unwrap_err().to_string();

    assert!(error.contains("changed by hand"), "{error}");
    assert_eq!(read(&rel, &file), "mine");
    std::fs::remove_file(game_dir(&rel).unwrap().join(&file)).unwrap();
    install(&index, &rel, &ask("hud")).unwrap();
}

#[test]
fn needed_mods_come_along() {
    let rel = instance("dependencies");
    let server = FakeServer::start();
    let manifest = format!("{}[dependencies]\nlib = \"^1\"\nextra = {{ version = \"*\", optional = true }}\n", mod_manifest("app", "1.0.0"));
    let app = zip(&[("horizon-mod.toml", manifest.as_bytes())]);
    let mut app_entry = version("app", "1.0.0", "mod", &app);
    app_entry["dependencies"] = json!([{"id": "lib", "version": "^1", "sha256": ""}]);
    server.put_file(&app_entry, &app);
    let mut libs = Vec::new();
    for number in ["2.0.0", "1.5.0", "1.0.0"] {
        let bytes = content_mod("lib", number);
        let entry = version("lib", number, "mod", &bytes);
        server.put_file(&entry, &bytes);
        libs.push(entry);
    }
    let index = server.load(&index(vec![project("app", "mod", vec![app_entry]), project("lib", "mod", libs)]));
    let placed = |done: Vec<InstalledContent>| -> Vec<String> {
        done.into_iter().map(|i| format!("{} {}", i.id.unwrap(), i.version)).collect()
    };
    assert_eq!(placed(install(&index, &rel, &ask("app")).unwrap()), ["lib 1.5.0", "app 1.0.0"]);
    // Good enough: it stays.
    install(&index, &rel, &InstallRequest { version: Some("1.0.0"), ..ask("lib") }).unwrap();
    assert_eq!(placed(install(&index, &rel, &ask("app")).unwrap()), ["app 1.0.0"]);
    // Newer than allowed: stepping back is the player's decision.
    install(&index, &rel, &ask("lib")).unwrap();
    assert!(install(&index, &rel, &ask("app")).unwrap_err().to_string().contains("newer"));
}

#[test]
fn a_blocked_install_changes_nothing() {
    let rel = instance("blocked");
    let server = FakeServer::start();
    let manifest = format!("{}[dependencies]\nfirst = \"1\"\nsecond = \"1\"\n", mod_manifest("app", "1.0.0"));
    let app = zip(&[("horizon-mod.toml", manifest.as_bytes())]);
    let mut projects = Vec::new();
    for (id, bytes) in [("first", content_mod("first", "1.0.0")), ("second", content_mod("second", "1.0.0")), ("app", app)] {
        let mut entry = version(id, "1.0.0", "mod", &bytes);
        if id == "app" {
            entry["dependencies"] = json!([{"id": "first", "version": "1", "sha256": ""}, {"id": "second", "version": "1", "sha256": ""}]);
        }
        server.put_file(&entry, &bytes);
        projects.push(project(id, "mod", vec![entry]));
    }
    let index = server.load(&index(projects));
    write(&rel, "horizon-mods/by hand.hmod", &content_mod("second", "0.9.0"));
    let error = install(&index, &rel, &ask("app")).unwrap_err();
    assert!(error.to_string().contains("by hand.hmod"), "{error}");
    assert_eq!(tree(&game_dir(&rel).unwrap()), ["horizon-mods/by hand.hmod"]);

    // The instance stays usable during the download, and what happens to it
    // then is not written over.
    std::fs::remove_file(game_dir(&rel).unwrap().join("horizon-mods/by hand.hmod")).unwrap();
    let meddle = |_: &str, _: u64, _: u64| write(&rel, "horizon-mods/second.hmod", b"mine");
    assert!(install_blocking(&index, &rel, &ask("app"), &meddle).is_err());
    assert_eq!(tree(&game_dir(&rel).unwrap()), ["horizon-mods/second.hmod"]);
}

#[test]
fn updates_keep_the_switch_and_replace_the_file() {
    let rel = instance("updates");
    let server = FakeServer::start();
    let mut entries = Vec::new();
    for number in ["1.10.0", "1.9.0"] {
        let bytes = resource_pack(number);
        let entry = version("look", number, "resourcepack", &bytes);
        server.put_file(&entry, &bytes);
        entries.push(entry);
    }
    let index = server.load(&index(vec![project("look", "resourcepack", entries)]));
    let old = InstallRequest { version: Some("1.9.0"), ..ask("look") };
    let file = install(&index, &rel, &old).unwrap()[0].file.clone();
    set_enabled_blocking(&rel, &file, true).unwrap();

    let updates = find_updates_blocking(&index, &rel).unwrap();
    assert_eq!((updates[0].installed.as_str(), updates[0].newest.as_str()), ("1.9.0", "1.10.0"));
    let done = update_blocking(&index, &rel, &updates[0], false, &|_, _, _| {}, None).unwrap();
    assert_eq!(done[0].enabled, Some(true));
    assert_eq!(tree(&game_dir(&rel).unwrap()), ["options.txt", "resourcepacks/look-1.10.0.zip"]);
    assert_eq!(read(&rel, "options.txt"), "resourcePacks:[\"vanilla\",\"file/look-1.10.0.zip\"]\n");
    assert!(find_updates_blocking(&index, &rel).unwrap().is_empty());

    install(&index, &rel, &old).unwrap();
    write(&rel, &file, b"edited");
    assert!(find_updates_blocking(&index, &rel).unwrap().is_empty());
}

#[test]
fn a_taken_down_mod_is_refused_and_turned_off() {
    let rel = instance("revoked");
    let (server, hud) = single("hud", "mod", &content_mod("hud", "1.0.0"));
    let mut listing = index(vec![hud]);
    let file = install(&server.load(&listing), &rel, &ask("hud")).unwrap()[0].file.clone();

    listing["revoked"] = json!([{"id": "hud", "reason": "Sent messages."}]);
    let revoked = server.load(&listing);
    let named = turn_off_revoked_blocking(&revoked, &rel).unwrap();
    assert_eq!((named[0].enabled, named[0].revoked.as_deref()), (Some(false), Some("Sent messages.")));
    assert!(set_enabled_blocking(&rel, &file, true).unwrap_err().to_string().contains("Sent messages."));
    let again = instance("revoked-fresh");
    for request in [ask("hud"), InstallRequest { version: Some("1.0.0"), ..ask("hud") }] {
        assert!(install(&revoked, &again, &request).unwrap_err().to_string().contains("taken down"));
    }
    // The takedown was lifted.
    listing["revoked"] = json!([]);
    assert!(turn_off_revoked_blocking(&server.load(&listing), &rel).unwrap().is_empty());
    set_enabled_blocking(&rel, &file, true).unwrap();
}
