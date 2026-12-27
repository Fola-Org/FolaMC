//! What the Horizon engine tests share: a scratch data folder, a local file
//! server and archives like Horizon's.
#![allow(dead_code)]

use launcher_core::data;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};

static HOME: Once = Once::new();

pub fn pin_home() {
    HOME.call_once(|| {
        let home = std::env::temp_dir().join(format!("folamc-horizon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        data::set_base_dir(home);
    });
}

pub fn sha1(bytes: &[u8]) -> String {
    let mut hash = sha1_smol::Sha1::new();
    hash.update(bytes);
    hash.digest().to_string()
}

pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A local HTTP server; unknown paths answer 404.
#[derive(Clone)]
pub struct Server {
    pub base: String,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    files: HashMap<String, Vec<u8>>,
    /// Paths whose connection drops after half the body.
    broken: Vec<String>,
    /// Paths that send their head and then nothing.
    stalled: Vec<String>,
    /// Paths that answer 404 once.
    failing_once: Vec<String>,
    /// Paths that answer a second late.
    slow: Vec<String>,
    requests: Vec<String>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            base: format!("http://{}", listener.local_addr().unwrap()),
            state: Default::default(),
        };
        let state = Arc::clone(&server.state);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = Arc::clone(&state);
                std::thread::spawn(move || answer(stream, &state));
            }
        });
        server
    }

    pub fn put(&self, path: &str, body: impl Into<Vec<u8>>) -> String {
        let mut state = self.state.lock().unwrap();
        state.files.insert(path.to_string(), body.into());
        format!("{}{path}", self.base)
    }

    pub fn remove(&self, path: &str) {
        self.state.lock().unwrap().files.remove(path);
    }

    pub fn break_off(&self, path: &str) {
        self.state.lock().unwrap().broken.push(path.to_string());
    }

    pub fn stall(&self, path: &str) {
        self.state.lock().unwrap().stalled.push(path.to_string());
    }

    pub fn fail_once(&self, path: &str) {
        self.state.lock().unwrap().failing_once.push(path.to_string());
    }

    pub fn slow_down(&self, path: &str) {
        self.state.lock().unwrap().slow.push(path.to_string());
    }

    pub fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }
}

fn answer(mut stream: TcpStream, state: &Mutex<State>) {
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).to_string();
    let path = request.split(' ').nth(1).unwrap_or("/").to_string();
    let (body, broken, stalled, slow) = {
        let mut state = state.lock().unwrap();
        state.requests.push(path.clone());
        let failing = state.failing_once.iter().position(|p| *p == path);
        if let Some(at) = failing {
            state.failing_once.remove(at);
        }
        (
            state.files.get(&path).cloned().filter(|_| failing.is_none()),
            state.broken.contains(&path),
            state.stalled.contains(&path),
            state.slow.contains(&path),
        )
    };
    if slow {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let Some(body) = body else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if stalled {
        std::thread::sleep(std::time::Duration::from_secs(20));
        return;
    }
    let end = if broken { body.len() / 2 } else { body.len() };
    let _ = stream.write_all(&body[..end]);
}

/// This platform's Horizon archive name.
pub fn archive_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "horizon-windows-x64.zip",
        ("windows", _) => "horizon-windows-arm64.zip",
        ("macos", "x86_64") => "horizon-macos-x64.zip",
        ("macos", _) => "horizon-macos-arm64.zip",
        _ => "horizon-linux-x86_64.tar.gz",
    }
}

pub fn program(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// An archive for this platform with `files` in one top folder.
pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let files: Vec<(String, &[u8])> = files
        .iter()
        .map(|(name, body)| (format!("horizon-build/{name}"), *body))
        .collect();
    pack(&files)
}

/// An archive for this platform with `files` as they are named.
pub fn pack(files: &[(String, &[u8])]) -> Vec<u8> {
    if archive_name().ends_with(".zip") {
        zip(files)
    } else {
        tar_gz(files)
    }
}

/// An archive that holds every program a build needs.
pub fn whole_archive() -> Vec<u8> {
    archive(&[
        (&program("horizon-client"), b"client"),
        (&program("horizon-prepare"), b"prepare"),
        ("research-lock.json", b"{}"),
        ("exporters/manifest.json", b"{}"),
    ])
}

fn zip(files: &[(String, &[u8])]) -> Vec<u8> {
    let (mut data, mut central) = (Vec::new(), Vec::new());
    for (name, body) in files {
        let mut crc = flate2::Crc::new();
        crc.update(body);
        let mut fields = Vec::new();
        for half in [20u16, 0, 0, 0, 0] {
            fields.extend(half.to_le_bytes());
        }
        for word in [crc.sum(), body.len() as u32, body.len() as u32] {
            fields.extend(word.to_le_bytes());
        }
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend(0u16.to_le_bytes());
        let offset = data.len() as u32;
        data.extend(b"PK\x03\x04");
        data.extend(&fields);
        data.extend(name.as_bytes());
        data.extend(*body);
        central.extend(b"PK\x01\x02\x14\x00");
        central.extend(&fields);
        central.extend([0u8; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = data.len() as u32;
    let count = (files.len() as u16).to_le_bytes();
    data.extend(&central);
    data.extend(b"PK\x05\x06\0\0\0\0");
    data.extend(count);
    data.extend(count);
    data.extend((central.len() as u32).to_le_bytes());
    data.extend(start.to_le_bytes());
    data.extend(0u16.to_le_bytes());
    data
}

fn tar_gz(files: &[(String, &[u8])]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for (name, body) in files {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
        header[156] = b'0';
        out.write_all(&header).unwrap();
        out.write_all(body).unwrap();
        out.write_all(&vec![0u8; (512 - body.len() % 512) % 512]).unwrap();
    }
    out.write_all(&[0u8; 1024]).unwrap();
    out.finish().unwrap()
}

/// The names in `dir`, hidden ones too.
pub fn names_in(dir: &PathBuf) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The compiled `fake.rs`, once per test process.
fn fake_program() -> &'static PathBuf {
    static FAKE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FAKE.get_or_init(|| {
        pin_home();
        let dir = data::data_dir().unwrap().join("fake");
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(program("fake"));
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let source =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/horizon_engine_support/fake.rs");
        let built = std::process::Command::new(rustc)
            .args(["--edition", "2021", "-o"])
            .arg(&program)
            .arg(source)
            .status()
            .expect("rustc runs");
        assert!(built.success(), "fake.rs compiles");
        program
    })
}

pub const PREPARE_OPTIONS: [&str; 12] = [
    "--minecraft-dir",
    "--prepare",
    "--server-jar",
    "--version-json",
    "--client-jar",
    "--libraries-dir",
    "--assets-dir",
    "--java-home",
    "--output",
    "--check",
    "--complete",
    "--progress",
];

pub fn api_reply(minecraft: &str, output_version: u32, options: &[&str]) -> String {
    let options: Vec<_> = options
        .iter()
        .map(|name| serde_json::json!({"name": name, "value": null}))
        .collect();
    serde_json::json!({
        "launch_api": "0.1.1",
        "horizon": "test",
        "minecraft": minecraft,
        "java_major": 25,
        "schema": 7,
        "output_version": output_version,
        "options": options,
    })
    .to_string()
}

/// Install a build whose two programs are the fake.
pub fn fake_engine(version: &str) -> launcher_core::rust::release::Engine {
    pin_home();
    let dir = launcher_core::config::horizon_download_dir().unwrap().join(version);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["horizon-client", "horizon-prepare"] {
        std::fs::copy(fake_program(), dir.join(program(name))).unwrap();
    }
    std::fs::write(dir.join("research-lock.json"), "{}").unwrap();
    launcher_core::rust::release::installed_engine(version)
        .unwrap()
        .unwrap()
}

pub fn account(user_type: &'static str) -> launcher_core::java::launch::LaunchAccount {
    launcher_core::java::launch::LaunchAccount {
        username: "Alex".into(),
        uuid: "069a79f444e94726a5befca90e38aaf5".into(),
        access_token: "secret-token".into(),
        user_type,
        offline: false,
    }
}
