//! An FTB version installs through the modpack door: a `.ftbpack` pointer
//! (the version manifest's own JSON) is inspected like an mrpack and its
//! client files are fetched into `<instance>/minecraft`. The files come
//! from a local stand-in for the file host, so nothing touches the network.

use launcher_core::java::modpack::{
    inspect_modpack_blocking, install_modpack_blocking, ModpackFormat, ModpackInfo,
};
use serde_json::{json, Value};
use sha1_smol::Sha1;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Path under the game folder → what the host serves for it.
const FILES: [(&str, &[u8]); 3] = [
    ("mods/example-1.0.0.jar", b"the bytes of a mod jar"),
    ("config/example.toml", b"[general]\nquiet = true\n"),
    (
        "mods/optional-1.0.0.jar",
        b"the bytes of an optional mod jar",
    ),
];

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "folamc-ftb-install-{tag}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What the host serves: every client file, by request path.
fn served() -> HashMap<String, Vec<u8>> {
    FILES
        .iter()
        .map(|(path, bytes)| (format!("/{path}"), bytes.to_vec()))
        .collect()
}

/// A stand-in for dist.modpacks.ch: serves `files` (request path → body)
/// on 127.0.0.1, one connection at a time (the installer downloads one
/// file at a time), and keeps the request lines.
fn file_host(files: HashMap<String, Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(Mutex::new(files));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (shared, log) = (files.clone(), requests.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(stream, &shared, &log);
        }
    });
    (base, requests)
}

fn answer(
    mut stream: TcpStream,
    files: &Mutex<HashMap<String, Vec<u8>>>,
    log: &Mutex<Vec<String>>,
) {
    // The request head, up to its blank line.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    let path = String::from_utf8_lossy(&head)
        .split(' ')
        .nth(1)
        .unwrap_or_default()
        .to_string();
    log.lock().unwrap().push(path.clone());
    let (status, body) = match files.lock().unwrap().get(&path) {
        Some(body) => ("200 OK", body.clone()),
        None => ("404 Not Found", Vec::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

/// A version manifest in modpacks.ch's shape. Every client file points at
/// the stand-in host and carries the sha1 of what it serves; the
/// directory entry and the server-only file are listed too, as the real
/// API lists them.
fn version_manifest(host: &str) -> Value {
    let mut files = Vec::new();
    for (path, bytes) in FILES {
        // The API's shape: `path` is the folder, `name` the file. The last
        // entry keeps the whole path in `path` to show both shapes land.
        let (folder, name) = match path.rsplit_once('/') {
            Some((folder, name)) if !path.contains("optional") => (format!("./{folder}"), name),
            _ => (format!("./{path}"), ""),
        };
        files.push(json!({
            "path": folder,
            "name": name,
            "url": format!("{host}/{path}"),
            "sha1": Sha1::from(bytes).digest().to_string(),
            "size": bytes.len(),
            "optional": path.contains("optional"),
            "clientonly": false,
            "serveronly": false,
        }));
    }
    files.push(json!({ "path": "./config/", "name": "", "url": "", "sha1": "", "size": 0 }));
    files.push(json!({
        "path": "./",
        "name": "server.properties",
        "url": format!("{host}/server.properties"),
        "sha1": "0".repeat(40),
        "size": 120,
        "serveronly": true,
    }));
    json!({
        "status": "success",
        "id": 12482,
        "parent": 126,
        "name": "1.0.0",
        "type": "release",
        "targets": [
            { "name": "neoforge", "version": "21.1.51", "type": "modloader" },
            { "name": "minecraft", "version": "1.21.1", "type": "game" },
        ],
        "specs": { "minimum": 4096, "recommended": 6144 },
        "files": files,
    })
}

/// The manifest written as a `.ftbpack` pointer, then inspected the way
/// the import does.
fn pointer(dir: &Path, manifest: &Value) -> ModpackInfo {
    let path = dir.join("126-1.0.0.ftbpack");
    std::fs::write(&path, manifest.to_string()).unwrap();
    inspect_modpack_blocking(&path).unwrap()
}

fn read(instance: &Path, path: &str) -> Option<Vec<u8>> {
    std::fs::read(instance.join("minecraft").join(path)).ok()
}

/// Every file under `dir`, at any depth.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn the_client_files_land_under_the_instance_with_their_sha1_verified() {
    let dir = scratch("ok");
    let (host, requests) = file_host(served());
    let info = pointer(&dir, &version_manifest(&host));

    assert_eq!(info.format, ModpackFormat::FtbPack);
    assert!(!info.bundles_jars);
    assert!(info.entries.is_empty());
    let manifest = info.manifest.as_ref().unwrap();
    assert_eq!(manifest.name, "FTB 1.0.0");
    assert_eq!(manifest.game_version, "1.21.1");
    assert_eq!(manifest.loader, "NeoForge");
    // The directory entry and the server-only file never reach the list;
    // the optional file does.
    let paths: Vec<&str> = manifest.downloads.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "mods/example-1.0.0.jar",
            "config/example.toml",
            "mods/optional-1.0.0.jar"
        ]
    );

    let instance = dir.join("instance");
    std::fs::create_dir_all(&instance).unwrap();
    let progress = Mutex::new(Vec::new());
    let report = install_modpack_blocking(&instance, &info, &|done, total| {
        progress.lock().unwrap().push((done, total));
    })
    .unwrap();

    assert_eq!(report.extracted, 0);
    assert_eq!(report.downloaded, 3);
    assert_eq!(report.skipped_no_url, 0);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    // One step per file, then the closing (1, 1).
    assert_eq!(*progress.lock().unwrap(), [(0, 3), (1, 3), (2, 3), (1, 1)]);
    for (path, bytes) in FILES {
        assert_eq!(read(&instance, path).as_deref(), Some(bytes), "{path}");
    }
    assert_eq!(read(&instance, "server.properties"), None);
    // Nothing is left half-saved.
    assert!(!walk(&instance).iter().any(|path| path.ends_with(".part")));

    // Each file was asked for once, by its path, and nothing else was.
    let asked = requests.lock().unwrap().clone();
    assert_eq!(
        asked,
        [
            "/mods/example-1.0.0.jar",
            "/config/example.toml",
            "/mods/optional-1.0.0.jar"
        ]
    );

    // A second install over the same instance fetches nothing again: the
    // files are already where they belong.
    let again = install_modpack_blocking(&instance, &info, &|_, _| {}).unwrap();
    assert_eq!(again.downloaded, 3);
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    assert_eq!(*requests.lock().unwrap(), asked);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wrong_sha1_is_a_warning_and_the_install_still_succeeds() {
    let dir = scratch("sha1");
    let (host, _) = file_host(served());
    let mut manifest = version_manifest(&host);
    let wrong = "f".repeat(40);
    manifest["files"][1]["sha1"] = json!(wrong);
    let info = pointer(&dir, &manifest);

    let instance = dir.join("instance");
    let report = install_modpack_blocking(&instance, &info, &|_, _| {}).unwrap();

    assert_eq!(report.downloaded, 3);
    assert_eq!(
        report.warnings,
        [format!(
            "config/example.toml: sha1 mismatch (expected {wrong}, got {})",
            Sha1::from(FILES[1].1).digest()
        )]
    );
    // The file stays where it landed; the warning is the player's to read.
    assert_eq!(
        read(&instance, "config/example.toml").as_deref(),
        Some(FILES[1].1)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_the_host_lacks_is_reported_and_the_rest_still_install() {
    let dir = scratch("missing");
    let mut files = served();
    files.remove("/config/example.toml");
    let (host, _) = file_host(files);
    let info = pointer(&dir, &version_manifest(&host));

    let instance = dir.join("instance");
    let report = install_modpack_blocking(&instance, &info, &|_, _| {}).unwrap();

    assert_eq!(report.downloaded, 2);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    let warning = &report.warnings[0];
    assert!(
        warning.starts_with("config/example.toml: could not download (") && warning.contains("404"),
        "{warning}"
    );
    assert_eq!(read(&instance, "config/example.toml"), None);
    assert_eq!(read(&instance, FILES[0].0).as_deref(), Some(FILES[0].1));
    assert_eq!(read(&instance, FILES[2].0).as_deref(), Some(FILES[2].1));
    let _ = std::fs::remove_dir_all(&dir);
}
