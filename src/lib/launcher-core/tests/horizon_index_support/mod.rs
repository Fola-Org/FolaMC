//! A local stand-in for the Horizon index and its files. Nothing here
//! touches the network.
#![allow(dead_code)]

use launcher_core::data;
use launcher_core::rust::index::{Endpoints, Index};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};

pub const GAME: &str = "26.4.1";
const RELEASES: &str = "horizon-rust/horizon-mods/releases/download";

static HOME: Once = Once::new();

/// Pins the data dir of this test process to a scratch folder.
pub fn pin_home() {
    HOME.call_once(|| data::set_base_dir(scratch("home")));
}

pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "folamc-horizon-{name}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct Served {
    /// path → body
    files: HashMap<String, Vec<u8>>,
    /// Status answered instead of the file.
    broken: Option<u16>,
    /// Request heads, in order.
    requests: Vec<String>,
}

pub struct FakeServer {
    base: String,
    served: Arc<Mutex<Served>>,
}

impl FakeServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let served = Arc::new(Mutex::new(Served::default()));
        let shared = served.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &shared);
            }
        });
        Self { base, served }
    }

    pub fn endpoints(&self) -> Endpoints {
        Endpoints { index_url: format!("{}index.json", self.base), files_url: self.base.clone() }
    }

    pub fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.served.lock().unwrap().files.insert(format!("/{path}"), body.into());
    }

    pub fn put_index(&self, index: &Value) {
        self.put("index.json", index.to_string());
    }

    /// Serves `bytes` where the index says `entry`'s file is.
    pub fn put_file(&self, entry: &Value, bytes: &[u8]) {
        let url = entry["file"]["url"].as_str().unwrap();
        self.put(url.strip_prefix("https://github.com/").unwrap(), bytes);
    }

    pub fn break_with(&self, status: Option<u16>) {
        self.served.lock().unwrap().broken = status;
    }

    pub fn requests(&self) -> Vec<String> {
        self.served.lock().unwrap().requests.clone()
    }

    pub fn load(&self, index: &Value) -> Index {
        self.put_index(index);
        let dir = scratch("cache");
        launcher_core::rust::index::load_index_from(&self.endpoints(), &dir, true)
            .unwrap()
            .index
    }
}

fn answer(mut stream: TcpStream, served: &Mutex<Served>) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut served = served.lock().unwrap();
    served.requests.push(head.clone());
    let found = served.files.iter().find(|(file, _)| file.to_lowercase() == path);
    let (status, etag, body) = match (served.broken, found) {
        (Some(status), _) => (status, String::new(), Vec::new()),
        (None, None) => (404, String::new(), Vec::new()),
        (None, Some((_, body))) => {
            let etag = format!("\"{}\"", &sha256(body)[..12]);
            let known = head.contains(&format!("if-none-match: {etag}"));
            (if known { 304 } else { 200 }, etag, if known { Vec::new() } else { body.clone() })
        }
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn index(projects: Vec<Value>) -> Value {
    json!({ "schema": 1, "generated": "2026-12-27T00:00:00Z", "projects": projects, "revoked": [] })
}

pub fn project(id: &str, kind: &str, versions: Vec<Value>) -> Value {
    json!({
        "id": id, "kind": kind, "name": id.to_uppercase(), "summary": "One line.",
        "authors": ["Someone"], "owners": ["someone"], "license": "MIT",
        "source": "https://github.com/someone/thing",
        "icon": "https://horizon-rust.github.io/horizon-mods/icons/x.png",
        "categories": ["utility"], "versions": versions,
    })
}

/// A version entry whose file is `bytes`.
pub fn version(id: &str, version: &str, kind: &str, bytes: &[u8]) -> Value {
    let extension = match kind {
        "mod" | "native-mod" => "hmod",
        "modpack" => "hpack",
        "shader" => "hshader",
        _ => "zip",
    };
    let name = format!("{id}-{version}.{extension}");
    let mut entry = json!({
        "version": version, "published": "2026-12-01", "changelog": "", "game": GAME,
        "api": if kind == "modpack" { "1" } else { "0.2" },
        "file": {
            "url": format!("https://github.com/{RELEASES}/{id}-{version}/{name}"),
            "name": name, "size": bytes.len(), "sha256": sha256(bytes),
        },
    });
    if kind == "mod" {
        entry["side"] = json!("both");
        entry["capabilities"] = json!(["registries"]);
    }
    if kind == "native-mod" {
        entry["api"] = json!(format!("native-1/{}/{}", "a".repeat(40), "b".repeat(40)));
    }
    if matches!(kind, "resourcepack" | "datapack") {
        entry["api"] = json!("97");
    }
    if kind == "shaderpack" {
        entry["api"] = json!("");
    }
    entry
}

pub fn with(mut value: Value, key: &str, field: Value) -> Value {
    value[key] = field;
    value
}

pub fn mod_manifest(id: &str, version: &str) -> String {
    format!(
        "id = \"{id}\"\nname = \"{id}\"\nversion = \"{version}\"\napi = \"0.2\"\n\
         capabilities = [\"registries\"]\n"
    )
}

pub fn content_mod(id: &str, version: &str) -> Vec<u8> {
    zip(&[
        ("horizon-mod.toml", mod_manifest(id, version).as_bytes()),
        (&format!("data/{id}/x.json"), b"{}"),
    ])
}

pub fn native_mod(id: &str, version: &str) -> Vec<u8> {
    let manifest = format!(
        "id = \"{id}\"\nname = \"{id}\"\nversion = \"{version}\"\napi = \"0.2\"\n\
         [native]\ngame = \"{GAME}\"\nhorizon = \"{}\"\nmixins = \"{}\"\n",
        "a".repeat(40),
        "b".repeat(40)
    );
    zip(&[
        ("horizon-mod.toml", manifest.as_bytes()),
        ("Cargo.toml", b"[package]"),
        ("src/lib.rs", b"compile_error!(\"never built here\");"),
    ])
}

pub fn resource_pack(note: &str) -> Vec<u8> {
    zip(&[("pack.mcmeta", br#"{"pack":{"pack_format":97}}"#), ("note.txt", note.as_bytes())])
}

/// A plain zip with stored entries; names are written as given.
pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        let offset = out.len() as u32;
        let mut common = Vec::new();
        common.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        common.extend_from_slice(&crc.sum().to_le_bytes());
        common.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        common.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&[0, 0]);
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);
        central.extend_from_slice(b"PK\x01\x02\x14\x00");
        central.extend_from_slice(&common);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

/// Creates a Rust instance and returns its folder name.
pub fn instance(name: &str) -> String {
    pin_home();
    let mut config = launcher_core::java::instances::InstanceConfig::new_java(name, "Horizon", GAME, "0.1.0", 7);
    config.engine = "rust".into();
    let dir = launcher_core::config::rust_instances_dir().unwrap().join(name);
    std::fs::create_dir_all(dir.join("minecraft")).unwrap();
    std::fs::write(dir.join("instance.json"), serde_json::to_string(&config).unwrap()).unwrap();
    name.to_owned()
}

/// Every file under `dir`, `/`-separated and sorted.
pub fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                open.push(entry.path());
            } else {
                let path = entry.path();
                let relative = path.strip_prefix(dir).unwrap().to_string_lossy();
                found.push(relative.replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}
