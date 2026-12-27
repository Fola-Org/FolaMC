//! Getting Horizon's own launcher, the program that builds native mods.

#[path = "horizon_native_support/mod.rs"]
mod support;

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use launcher_core::rust::native::{
    fetch_helper, helper_asset, verify_sums, HelperSource, NativeDirs, NativeError,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use support::{scratch, zip};

/// `launcher@0.2.139`'s own files, as published.
const SUMS: &str = "\
53415f2b5509e4777a2fd7b88652e135832138d4d5639d2df7a0b4e2c1400343  horizon-launcher-linux-x86_64.AppImage
eb8d51dc7eff217121707488177004d5684fa6eb691fd78ad537395cd9865d02  horizon-launcher-linux-x86_64.tar.gz
a7ed17765f4d340f0cd23d2430b64c5e0765f9a7b1460f43258ede2cb51c5cf0  horizon-launcher-macos-arm64.dmg
fe327351e9e1a6280f8d0d26552348993906a0759428e7951b5ae86a7d196d55  horizon-launcher-macos-arm64.zip
5950aba6c26ab56270ad4c2594780c21a9d0cbd1d677a97ee11c096f6d2e6f03  horizon-launcher-macos-x64.dmg
472134a40ca4b36cf2c7a20c5ae944a7db6a636ae6450f8c9ea553da3743a0c1  horizon-launcher-macos-x64.zip
77a1cfc2ab73f23e197f976c921cecad35f0111953d298560afeebfa4977cc0a  horizon-launcher-setup-arm64.exe
1b303698115252353bd1633192d39618edaeff59bb48b8c107e9d5641db1aca8  horizon-launcher-setup.exe
78f3af120ee6367ea18203cdc4086c166fe855f01af23eae80ef4cbb6557e906  horizon-launcher-windows-arm64.zip
aaccd786b2a12bd4568ca8ddb3e586b064c4321dd90599f43aa8a0bd11efbde6  horizon-launcher-windows-x64.zip
";
const SIGNATURE: &str =
    "SfoSkW3omQRFI02eqx/hOU277IP/JhAzDD/qC4GyvqXjudHY0zobtWvEV9/kNq2SvTXszfr76TR04tM+gQY4Cg==\n";

#[test]
fn horizons_own_signature_is_accepted_and_nothing_else() {
    let keys = HelperSource::horizon().keys;
    let sums = verify_sums("launcher@0.2.139", SUMS.as_bytes(), SIGNATURE.as_bytes(), &keys).unwrap();
    assert_eq!(sums.len(), 10);
    assert_eq!(sums["horizon-launcher-windows-x64.zip"][..8], *"aaccd786");

    let changed = SUMS.replacen('5', "6", 1);
    let other_key = SigningKey::from_bytes(&[7; 32]).verifying_key();
    let refused = [
        verify_sums("launcher@0.2.138", SUMS.as_bytes(), SIGNATURE.as_bytes(), &keys),
        verify_sums("launcher@0.2.139", changed.as_bytes(), SIGNATURE.as_bytes(), &keys),
        verify_sums("launcher@0.2.139", SUMS.as_bytes(), SIGNATURE.as_bytes(), &[STANDARD.encode(other_key)]),
        verify_sums("launcher@0.2.139", SUMS.as_bytes(), b"", &keys),
    ];
    assert!(refused.iter().all(Result::is_err));
}

struct Server {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

fn serve(files: HashMap<String, Vec<u8>>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            while lines.next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
            let path = request.split(' ').nth(1).unwrap().to_owned();
            log.lock().unwrap().push(path.clone());
            let (status, body) = match files.get(&path) {
                Some(body) => ("200 OK", body.clone()),
                None => ("404 Not Found", Vec::new()),
            };
            let mut stream = stream;
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Server { url, asked }
}

fn archive() -> Vec<u8> {
    let program = if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" };
    let files: [(&str, &[u8]); 1] = [(program, b"the helper")];
    if !cfg!(target_os = "linux") {
        return zip(&files);
    }
    let mut header = [0u8; 512];
    header[..program.len()].copy_from_slice(program.as_bytes());
    header[100..107].copy_from_slice(b"0000755");
    header[124..135].copy_from_slice(b"00000000012");
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut tar = header.to_vec();
    tar.extend(b"the helper");
    tar.resize(512 * 4, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar).unwrap();
    gz.finish().unwrap()
}

/// Horizon's releases as the server has them, `archive` signed as `signed`.
fn releases(archive: &[u8], signed: &[u8]) -> (HashMap<String, Vec<u8>>, SigningKey) {
    let asset = helper_asset().expect("this computer has a helper");
    let key = SigningKey::from_bytes(&[3; 32]);
    let sums = format!("{:x}  {asset}\n", Sha256::digest(signed));
    let message = format!("horizon release launcher@0.2.10\n{sums}");
    let signature = STANDARD.encode(key.sign(message.as_bytes()).to_bytes());
    let assets: Vec<_> = [asset, "SHA256SUMS", "SHA256SUMS.sig"]
        .iter()
        .map(|name| serde_json::json!({"name": name}))
        .collect();
    let list = serde_json::json!([
        {"tag_name": "nightly", "assets": assets},
        {"tag_name": "launcher@0.2.9", "assets": assets},
        {"tag_name": "launcher@0.2.12", "draft": true, "assets": assets},
        {"tag_name": "launcher@0.2.11", "assets": []},
        {"tag_name": "launcher@0.2.10", "assets": assets},
    ]);
    let base = "/download/launcher%400.2.10";
    let files = HashMap::from([
        ("/releases".to_owned(), list.to_string().into_bytes()),
        (format!("{base}/SHA256SUMS"), sums.into_bytes()),
        (format!("{base}/SHA256SUMS.sig"), signature.into_bytes()),
        (format!("{base}/{asset}"), archive.to_vec()),
    ]);
    (files, key)
}

fn source(server: &Server, key: &SigningKey) -> HelperSource {
    HelperSource {
        releases: format!("{}/releases", server.url),
        downloads: format!("{}/download", server.url),
        keys: vec![STANDARD.encode(key.verifying_key())],
    }
}

fn dirs(name: &str) -> (PathBuf, NativeDirs) {
    let root = scratch(name);
    let dirs = NativeDirs { builds: root.join("native"), tools: root.join("builder") };
    (root, dirs)
}

#[test]
fn the_newest_complete_release_is_checked_installed_and_kept() {
    let (_, dirs) = dirs("helper");
    let archive = archive();
    let (files, key) = releases(&archive, &archive);
    let server = serve(files);
    let never = AtomicBool::new(false);

    let helper = fetch_helper(&source(&server, &key), &dirs, &never, &mut |_| {}).unwrap();

    assert_eq!(helper.version, "0.2.10");
    assert_eq!(std::fs::read(&helper.program).unwrap(), b"the helper");
    let asked = server.asked.lock().unwrap().len();
    let again = fetch_helper(&source(&server, &key), &dirs, &never, &mut |_| {}).unwrap();
    assert_eq!(again, helper);
    assert_eq!(server.asked.lock().unwrap().len(), asked, "kept, not asked for again");
}

#[test]
fn a_changed_or_unsigned_archive_is_not_installed() {
    let archive = archive();
    let never = AtomicBool::new(false);
    let (files, key) = releases(b"something else", &archive);
    let changed = serve(files);
    let (files, _) = releases(&archive, &archive);
    let unsigned = serve(files);
    let stranger = SigningKey::from_bytes(&[9; 32]);
    for (name, server, key) in [("sha", &changed, &key), ("sig", &unsigned, &stranger)] {
        let (_, dirs) = dirs(name);
        assert!(fetch_helper(&source(server, key), &dirs, &never, &mut |_| {}).is_err());
        let left = std::fs::read_dir(dirs.tools.join("launcher")).map_or(0, Iterator::count);
        assert_eq!(left, 0, "{name}");
    }
}

#[test]
fn a_download_can_be_cancelled() {
    let (_, dirs) = dirs("helper-cancel");
    let archive = archive();
    let (files, key) = releases(&archive, &archive);
    let server = serve(files);
    let cancel = AtomicBool::new(false);
    let result = fetch_helper(&source(&server, &key), &dirs, &cancel, &mut |_| {
        cancel.store(true, Ordering::Relaxed);
    });
    assert!(matches!(result, Err(NativeError::Cancelled)), "{result:?}");
}
