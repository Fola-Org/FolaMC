//! The asset index file the launcher keeps must be the one the game opens:
//! `indexes/<--assetIndex>.json`. Runs in its own process, so the data dir
//! can be pinned to a scratch folder.

use launcher_core::java::instances::InstanceConfig;
use launcher_core::java::{assets, launch};
use launcher_core::{config, data};
use serde_json::json;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};

const INDEX: &[u8] = br#"{"objects": {}}"#;
/// Nothing listens on the discard port: any fetch fails at once.
const DEAD_URL: &str = "http://127.0.0.1:9/index.json";

static HOME: Once = Once::new();

fn pin_home() {
    HOME.call_once(|| {
        let home = std::env::temp_dir().join(format!("folamc-asset-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        data::set_base_dir(home);
    });
}

fn cache_version_json(version: &str, id: &str, url: &str) {
    let mut sha1 = sha1_smol::Sha1::new();
    sha1.update(INDEX);
    let detail = json!({
        "mainClass": "net.minecraft.client.main.Main",
        "assetIndex": {
            "id": id,
            "sha1": sha1.digest().to_string(),
            "size": INDEX.len(),
            "url": url,
        },
        "libraries": [],
    });
    let path = config::version_json_path(version).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(&detail).unwrap()).unwrap();
}

fn index_file(name: &str) -> PathBuf {
    let dir = config::assets_indexes_dir().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}.json"))
}

fn launched_index_id(version: &str) -> String {
    let instance = config::java_instances_dir().unwrap().join(version);
    std::fs::create_dir_all(&instance).unwrap();
    let jar = instance.join("client.jar");
    std::fs::write(&jar, b"jar").unwrap();
    let mut cfg = InstanceConfig::new_java("Test", "Vanilla", version, "", 0);
    cfg.java_path = Some(jar.to_string_lossy().to_string());
    let mut profile = launch::default_profile(&instance, &cfg);
    profile.client_jar_file = jar.to_string_lossy().to_string();
    let account = launch::LaunchAccount {
        username: "Tester".into(),
        uuid: "0".into(),
        access_token: "0".into(),
        user_type: "legacy",
        offline: true,
    };
    launch::ensure_launch_dependencies(&cfg, &Default::default());
    let plan =
        launch::build_launch_plan(&instance, &cfg, &profile, &account, &Default::default())
            .unwrap();
    let at = plan.args.iter().position(|a| a == "--assetIndex").unwrap();
    plan.args[at + 1].clone()
}

#[test]
fn a_launch_reuses_an_index_saved_under_the_version_name() {
    pin_home();
    cache_version_json("26.4.1", "36", DEAD_URL);
    std::fs::write(index_file("26.4.1"), INDEX).unwrap();

    let id = launched_index_id("26.4.1");

    assert_eq!(id, "36");
    assert!(index_file(&id).is_file(), "the game opens indexes/{id}.json");
    assert_eq!(std::fs::read(index_file(&id)).unwrap(), INDEX);
    assert!(index_file("26.4.1").is_file(), "the old file stays");
}

#[test]
fn an_old_index_with_the_wrong_sha1_is_not_reused() {
    pin_home();
    cache_version_json("26.4", "35", DEAD_URL);
    std::fs::write(index_file("26.4"), br#"{"objects": {"old": {}}}"#).unwrap();

    launched_index_id("26.4");

    assert!(!index_file("35").exists());
}

#[test]
fn a_fetched_index_replaces_a_stale_one_with_the_same_id() {
    pin_home();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/index.json", server.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        let _ = stream.read(&mut [0u8; 4096]);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            INDEX.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(INDEX).unwrap();
    });
    cache_version_json("26.3", "34", &url);
    std::fs::write(index_file("34"), br#"{"objects": {"old": {}}}"#).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (id, _) = rt.block_on(assets::download_index("26.3")).unwrap();

    assert_eq!(id, "34");
    assert_eq!(std::fs::read(index_file("34")).unwrap(), INDEX);
    assert!(!assets::needs_index("26.3"));
}

#[test]
fn an_index_id_that_leaves_the_folder_is_rejected() {
    pin_home();
    cache_version_json("bad-id", "../escaped", DEAD_URL);
    std::fs::write(index_file("bad-id"), INDEX).unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    assert!(rt.block_on(assets::download_index("bad-id")).is_err());
    assert!(!config::assets_dir().unwrap().join("escaped.json").exists());
    assert_eq!(assets::index_id("bad-id"), "bad-id");
}

#[test]
fn only_an_incomplete_install_warns_before_the_game_starts() {
    pin_home();
    let cfg = |version| InstanceConfig::new_java("Test", "Vanilla", version, "", 0);
    cache_version_json("complete", "complete", DEAD_URL);
    std::fs::write(index_file("complete"), INDEX).unwrap();
    cache_version_json("no-index", "no-index", DEAD_URL);

    let complete = launch::ensure_launch_dependencies(&cfg("complete"), &Default::default());
    let no_index = launch::ensure_launch_dependencies(&cfg("no-index"), &Default::default());

    assert_eq!(complete, None);
    assert!(no_index.unwrap().contains("may be missing"));
}

/// An asset host that answers every request with `response` and counts them.
fn asset_host(response: &'static str) -> (String, Arc<AtomicUsize>) {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            counter.fetch_add(1, Ordering::Relaxed);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (base, requests)
}

#[test]
fn an_unreachable_asset_host_is_given_up_early() {
    pin_home();
    let (base, requests) =
        asset_host("HTTP/1.1 503 Down\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let objects: serde_json::Map<String, serde_json::Value> = (0..500)
        .map(|n| (format!("{n}.ogg"), json!({"hash": format!("ff{n:038}"), "size": 1})))
        .collect();

    let downloaded = assets::download_objects_from(
        &base,
        &json!({ "objects": objects }),
        &Default::default(),
    )
    .unwrap();

    assert_eq!(downloaded, 0);
    assert!(requests.load(Ordering::Relaxed) < 50, "{requests:?} requests");
}

#[test]
fn a_half_written_object_is_repaired() {
    pin_home();
    let (base, _) =
        asset_host("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfull");
    let hash = "ab00000000000000000000000000000000000000";
    let path = config::asset_object_path(hash).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"fu").unwrap();
    let index = json!({"objects": {"a.ogg": {"hash": hash, "size": 4}}});

    let first = assets::download_objects_from(&base, &index, &Default::default()).unwrap();
    let second = assets::download_objects_from(&base, &index, &Default::default()).unwrap();

    assert_eq!((first, second), (1, 0));
    assert_eq!(std::fs::read(&path).unwrap(), b"full");
    let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
    assert_eq!(files, 1, "no temp file stays behind");
}
