//! Installing a Horizon build: only what Horizon signed, whole or not at all,
//! and never twice.

mod horizon_engine_support;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use horizon_engine_support::*;
use launcher_core::config;
use launcher_core::rust::release::{self, Cancelled, Engine, EngineRelease, ReleaseSource};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// The tests share one download folder.
static TURN: Mutex<()> = Mutex::new(());
static RUNNING: AtomicBool = AtomicBool::new(false);

struct Published {
    server: Server,
    date: &'static str,
    key: SigningKey,
}

fn sign(key: &SigningKey, tag: &str, sums: &str) -> String {
    let message = format!("horizon release {tag}\n{sums}");
    STANDARD.encode(key.sign(message.as_bytes()).to_bytes()) + "\n"
}

/// A server with one nightly of `date`, signed by its own key.
fn publish(date: &'static str, archive: &[u8]) -> Published {
    pin_home();
    let server = Server::start();
    let published = Published {
        server,
        date,
        key: SigningKey::from_bytes(&[3; 32]),
    };
    let sums = format!("{}  {}\n", sha256(archive), archive_name());
    published.server.put("/archive", archive);
    published.server.put("/sums", sums.clone());
    published.sign_channel("nightly", &sums);
    let version = published.version();
    published
        .server
        .put("/v2.sig", sign(&published.key, &version, &sums));
    let files = [
        (archive_name(), "/archive", archive.len()),
        ("SHA256SUMS", "/sums", 100),
        ("SHA256SUMS.sig", "/sig", 89),
        ("SHA256SUMS.v2.sig", "/v2.sig", 89),
    ];
    published.list(&files);
    published
}

impl Published {
    fn version(&self) -> String {
        format!("nightly-{}-0342a42", self.date)
    }

    fn sign_channel(&self, tag: &str, sums: &str) {
        self.server.put("/sig", sign(&self.key, tag, sums));
    }

    fn list(&self, files: &[(&str, &str, usize)]) {
        let assets: Vec<_> = files
            .iter()
            .map(|(name, path, size)| {
                json!({
                    "name": name,
                    "size": size,
                    "browser_download_url": format!("{}{path}", self.server.base),
                })
            })
            .collect();
        let releases = json!([
            {"tag_name": "launcher@0.2.139", "name": "Horizon launcher 0.2.139", "assets": []},
            {
                "tag_name": "nightly",
                "name": format!("Nightly {} · 0342a42", self.date),
                "published_at": format!("{}T08:41:50Z", self.date),
                "assets": assets,
            },
        ]);
        self.server.put(
            "/repos/horizon-rust/horizon/releases?per_page=100&page=1",
            releases.to_string(),
        );
    }

    fn source(&self) -> ReleaseSource {
        let key = STANDARD.encode(self.key.verifying_key().to_bytes());
        ReleaseSource::custom(&self.server.base, &[&key])
    }

    fn release(&self) -> EngineRelease {
        let mut listed = self.source().list(&RUNNING).unwrap();
        assert_eq!(listed.len(), 1);
        listed.remove(0)
    }

    fn install(&self) -> anyhow::Result<Engine> {
        self.source().install(&self.release(), &|_, _| {}, &RUNNING)
    }

    fn assert_nothing_installed(&self) {
        assert!(release::installed_engine(&self.version()).unwrap().is_none());
        let names = names_in(&config::horizon_download_dir().unwrap());
        assert!(!names.contains(&self.version()), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with(".tmp-")), "{names:?}");
    }
}

#[test]
fn a_signed_build_is_installed_under_its_dated_name() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-01", &archive);
    let done = AtomicU64::new(0);

    let engine = published
        .source()
        .install(
            &published.release(),
            &|bytes, total| {
                assert_eq!(total, archive.len() as u64);
                done.store(bytes, Ordering::Relaxed);
            },
            &RUNNING,
        )
        .unwrap();

    assert_eq!(engine.version, "nightly-2026-12-01-0342a42");
    assert_eq!(done.load(Ordering::Relaxed), archive.len() as u64);
    assert_eq!(std::fs::read(engine.client()).unwrap(), b"client");
    assert_eq!(std::fs::read(engine.preparer()).unwrap(), b"prepare");
    assert!(engine.dir.join("exporters/manifest.json").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(engine.client()).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    assert_eq!(
        release::installed_engine(&engine.version).unwrap().as_ref(),
        Some(&engine)
    );
    assert!(release::installed_engines().unwrap().contains(&engine));
}

#[test]
fn an_installed_build_is_not_downloaded_or_changed_again() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-02", &whole_archive());
    let engine = published.install().unwrap();
    std::fs::write(engine.client(), b"kept").unwrap();
    let requests = published.server.requests().len();

    let again = published.install().unwrap();

    assert_eq!(again, engine);
    assert_eq!(std::fs::read(engine.client()).unwrap(), b"kept");
    assert_eq!(published.server.requests().len(), requests + 1, "only the list");
}

#[test]
fn a_build_with_a_missing_program_is_installed_again() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-03", &whole_archive());
    let engine = published.install().unwrap();
    std::fs::remove_file(engine.client()).unwrap();
    assert!(release::installed_engine(&engine.version).unwrap().is_none());

    published.install().unwrap();

    assert!(engine.client().is_file());
}

#[test]
fn a_build_signed_with_another_key_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-04", &whole_archive());

    let error = ReleaseSource::custom(&published.server.base, &[&STANDARD.encode([1u8; 32])])
        .install(&published.release(), &|_, _| {}, &RUNNING)
        .unwrap_err();

    assert!(error.to_string().contains("signature"), "{error}");
    assert!(!published.server.requests().contains(&"/archive".into()));
    published.assert_nothing_installed();
}

#[test]
fn a_list_signed_for_another_tag_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-05", &archive);
    let sums = format!("{}  {}\n", sha256(&archive), archive_name());
    published.sign_channel("nightly-2026-12-05", &sums);

    assert!(published.install().is_err());
    published.assert_nothing_installed();
}

#[test]
fn another_nights_build_under_this_name_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-06", &archive);
    let sums = format!("{}  {}\n", sha256(&archive), archive_name());
    let other = sign(&published.key, "nightly-2026-12-05-0342a42", &sums);
    published.server.put("/v2.sig", other);

    assert!(published.install().is_err());
    published.assert_nothing_installed();
}

#[test]
fn a_changed_checksum_list_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-07", &whole_archive());
    let sums = format!("{}  {}\n", sha256(b"other"), archive_name());
    published.server.put("/sums", sums);

    assert!(published.install().is_err());
    published.assert_nothing_installed();
}

#[test]
fn a_changed_archive_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-08", &archive);
    let mut changed = archive;
    changed[60] ^= 1;
    published.server.put("/archive", changed);

    let error = published.install().unwrap_err();

    assert!(format!("{error:#}").contains("checksum"), "{error:#}");
    published.assert_nothing_installed();
}

#[test]
fn a_build_without_its_signature_files_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-09", &archive);
    let only_archive = (archive_name(), "/archive", archive.len());

    published.list(&[only_archive, ("SHA256SUMS", "/sums", 100)]);
    let unsigned = published.install().unwrap_err().to_string();
    published.list(&[only_archive, ("SHA256SUMS.sig", "/sig", 89)]);
    let no_sums = published.install().unwrap_err().to_string();
    published.list(&[
        only_archive,
        ("SHA256SUMS", "/sums", 100),
        ("SHA256SUMS.v2.sig", "/gone", 89),
    ]);
    let gone = published.install().unwrap_err();

    assert!(unsigned.contains("not signed"), "{unsigned}");
    assert!(no_sums.contains("not signed"), "{no_sums}");
    assert!(format!("{gone:#}").contains("no longer there"), "{gone:#}");
    published.assert_nothing_installed();
}

#[test]
fn only_the_versions_own_signature_is_enough() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let archive = whole_archive();
    let published = publish("2026-12-10", &archive);
    let files = |signature| {
        [(archive_name(), "/archive", archive.len()), ("SHA256SUMS", "/sums", 100), signature]
    };

    published.list(&files(("SHA256SUMS.sig", "/sig", 89)));
    let channel_only = published.install().unwrap_err().to_string();
    assert!(channel_only.contains("not signed"), "{channel_only}");
    published.assert_nothing_installed();

    published.list(&files(("SHA256SUMS.v2.sig", "/v2.sig", 89)));
    published.install().unwrap();
}

#[test]
fn an_interrupted_download_leaves_nothing_behind() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-12", &whole_archive());
    published.server.break_off("/archive");

    assert!(published.install().is_err());

    published.assert_nothing_installed();
    let tries = published.server.requests();
    assert_eq!(tries.iter().filter(|p| *p == "/archive").count(), 3);
}

#[test]
fn a_cancelled_download_stops_and_leaves_nothing_behind() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-13", &whole_archive());
    published.server.stall("/archive");
    let release = published.release();
    let cancel = AtomicBool::new(false);
    let started = std::time::Instant::now();

    let error = published
        .source()
        .install(&release, &|_, _| cancel.store(true, Ordering::Release), &cancel)
        .unwrap_err();

    assert!(error.is::<Cancelled>(), "{error:#}");
    assert!(started.elapsed().as_secs() < 10);
    published.assert_nothing_installed();
}

#[test]
fn an_archive_without_the_programs_is_refused() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-14", &archive(&[("readme.txt", b"hi")]));

    let error = published.install().unwrap_err().to_string();

    assert!(error.contains("lacks programs"), "{error}");
    published.assert_nothing_installed();
}

#[test]
fn an_archive_cannot_write_outside_its_folder() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let published = publish("2026-12-15", &archive(&[("../../../escaped.txt", b"hi")]));

    assert!(published.install().is_err());

    published.assert_nothing_installed();
    assert!(!config::horizon_dir().unwrap().join("escaped.txt").exists());
    assert!(!config::horizon_download_dir().unwrap().join("escaped.txt").exists());
}

#[test]
fn half_unpacked_folders_are_not_installed_builds() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    pin_home();
    let hidden = config::horizon_download_dir().unwrap().join(".tmp-half");
    std::fs::create_dir_all(&hidden).unwrap();
    for name in [&program("horizon-client"), &program("horizon-prepare"), "research-lock.json"] {
        std::fs::write(hidden.join(name), b"x").unwrap();
    }

    let listed = release::installed_engines().unwrap();

    assert!(!listed.iter().any(|e| e.version.starts_with('.')));
    assert!(release::installed_engine(".tmp-half").unwrap().is_none());
    assert!(release::installed_engine("../download").unwrap().is_none());
    std::fs::remove_dir_all(hidden).unwrap();
}

#[test]
fn an_unreachable_list_is_explained() {
    pin_home();
    let server = Server::start();

    let error = ReleaseSource::custom(&server.base, &[])
        .list(&RUNNING)
        .unwrap_err()
        .to_string();

    assert_eq!(error, "Could not read the list of Horizon versions");
}
