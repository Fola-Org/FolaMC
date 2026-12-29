//! Preparing the resources: the Java side's files go in, one shared folder
//! per layout comes out, and it is complete or not there.

mod horizon_engine_support;

use horizon_engine_support::*;
use launcher_core::java::javamanager;
use launcher_core::rust::prepare::{
    prepare_engine_from, prepared_resources, GameHosts, PrepareProgress, PrepareStep,
};
use launcher_core::rust::release::{Cancelled, Engine};
use launcher_core::{config, downloads};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};
use std::time::Duration;

static RUNNING: AtomicBool = AtomicBool::new(false);
static JAVA: Once = Once::new();

const LWJGL: &str = "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar";
const GSON: &str = "com/google/code/gson/gson/2.15.0/gson-2.15.0.jar";
const CLIENT: &[u8] = b"the client jar";
const SERVER: &[u8] = b"the server jar";
const SOUND: &[u8] = b"a sound";

/// A managed Java 25, as an earlier install left it.
fn install_java() -> PathBuf {
    let home = javamanager::manager_root().unwrap().join("java/mojang-java-25.0.1");
    JAVA.call_once(|| {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin").join(program("java")), b"java").unwrap();
        let mut downloaded = javamanager::DownloadedJavas::default();
        downloaded.java.installed.entry("mojang".into()).or_default().insert(
            "25.0.1".into(),
            javamanager::JavaEntry {
                location: "java/mojang-java-25.0.1".into(),
                version: "25.0.1".into(),
                size: 1,
            },
        );
        javamanager::save_downloaded(&downloaded).unwrap();
    });
    home
}

struct Game {
    server: Server,
    minecraft: String,
    engine: Engine,
    messages: Mutex<Vec<PrepareProgress>>,
}

fn file(server: &Server, path: &str, body: &[u8]) -> Value {
    let url = server.put(&format!("/{path}"), body);
    json!({"path": path, "url": url, "sha1": sha1(body), "size": body.len()})
}

/// An engine for `minecraft` whose files a local server has.
fn game(minecraft: &str, engine: &str) -> Game {
    let game = Game {
        server: Server::start(),
        minecraft: minecraft.into(),
        engine: fake_engine(engine),
        messages: Mutex::default(),
    };
    install_java();
    let server = &game.server;
    let hash = sha1(SOUND);
    server.put(&format!("/{}/{hash}", &hash[..2]), SOUND);
    let index = json!({"objects": {"a.ogg": {"hash": hash, "size": SOUND.len()}}}).to_string();
    let index_url = server.put("/index.json", index.clone());
    let library = |path: &str| json!({"name": path, "downloads": {"artifact": file(server, path, path.as_bytes())}});
    let detail = json!({
        "id": minecraft,
        "assetIndex": {
            "id": format!("index-{minecraft}"),
            "url": index_url,
            "sha1": sha1(index.as_bytes()),
            "size": index.len(),
        },
        "downloads": {
            "client": file(server, "client.jar", CLIENT),
            "server": file(server, "server.jar", SERVER),
        },
        "libraries": [
            library(LWJGL),
            library(GSON),
            {
                "name": "other-system",
                "rules": [{"action": "allow", "os": {"name": "none"}}],
                "downloads": {"artifact": {"path": "no.jar", "url": "x", "sha1": "", "size": 1}},
            },
        ],
    })
    .to_string();
    let pin = sha1(detail.as_bytes());
    server.put(&format!("/v1/packages/{pin}/{minecraft}.json"), detail);
    game.steer(
        "research-lock.json",
        &json!({"minecraft": {"version": minecraft, "manifest_sha1": pin}}).to_string(),
    );
    game.steer("horizon-prepare.api", &api_reply(minecraft, 31, &PREPARE_OPTIONS));
    game.steer("wants", "layout 31");
    game
}

impl Game {
    fn steer(&self, name: &str, text: &str) {
        std::fs::write(self.engine.dir.join(name), text).unwrap();
    }

    fn recorded(&self, name: &str) -> String {
        std::fs::read_to_string(self.engine.dir.join(name)).unwrap_or_default()
    }

    fn calls(&self, kind: &str) -> Vec<String> {
        self.recorded("horizon-prepare.calls")
            .lines()
            .filter(|call| call.starts_with(kind))
            .map(str::to_string)
            .collect()
    }

    fn prepare_until(&self, cancel: &AtomicBool, stop_at: &str) -> anyhow::Result<PathBuf> {
        let hosts = GameHosts {
            packages: self.server.base.clone(),
            objects: self.server.base.clone(),
        };
        let progress = |update: PrepareProgress| {
            if update.message == stop_at {
                std::thread::sleep(Duration::from_millis(300));
                cancel.store(true, Ordering::Release);
            }
            self.messages.lock().unwrap().push(update);
        };
        prepare_engine_from(&hosts, &self.engine, &account("msa"), &progress, cancel)
    }

    fn prepare(&self) -> anyhow::Result<PathBuf> {
        self.prepare_until(&RUNNING, "never")
    }

    fn folder(&self, name: &str) -> PathBuf {
        prepared_root().join(format!("{}{name}", self.minecraft))
    }

    fn visible_folders(&self) -> Vec<String> {
        names_in(&prepared_root())
            .into_iter()
            .filter(|name| name.starts_with(&self.minecraft))
            .collect()
    }
}

fn prepared_root() -> PathBuf {
    config::rust_prepared_engine_dir().unwrap()
}

#[test]
fn the_java_sides_files_are_prepared_into_the_shared_folder() {
    let game = game("1.1", "prepare-whole");

    let ready = game.prepare().unwrap();

    assert_eq!(ready, game.folder("-s7-o31"));
    assert!(ready.join("stamp").is_file());
    assert_eq!(
        prepared_resources(&game.engine, &RUNNING).unwrap(),
        Some(ready)
    );
    // Java launches put every jar of their folder on the classpath.
    let store = config::assets_download_dir().unwrap();
    assert!(!store.join("LWJGL/3.4.3/lwjgl-3.4.3.jar").exists());
    assert!(!store.join(GSON).exists());
    assert!(!downloads::client_jar_dest("1.1").unwrap().exists());
    assert_eq!(
        game.recorded("libraries"),
        format!("{GSON}={GSON}\n{LWJGL}={LWJGL}")
    );
    let object = config::asset_object_path(&sha1(SOUND)).unwrap();
    assert_eq!(std::fs::read(object).unwrap(), SOUND);
    let jars: Vec<_> = launcher_core::java::launch::library_classpath(&store, "1.1");
    assert!(!jars.iter().any(|jar| jar.to_string_lossy().contains("server")));
}

#[test]
fn the_command_line_names_every_file() {
    let game = game("1.2", "prepare-args");

    game.prepare().unwrap();

    let calls = game.calls("--prepare");
    assert_eq!(calls.len(), 1);
    let args: Vec<&str> = calls[0].split('|').collect();
    let options: Vec<&str> = args.iter().copied().filter(|a| a.starts_with("--")).collect();
    assert_eq!(
        options,
        [
            "--prepare", "--version-json", "--client-jar", "--server-jar", "--libraries-dir",
            "--assets-dir", "--output", "--java-home", "--minecraft-dir", "--complete",
            "--progress",
        ]
    );
    let value = |option: &str| {
        let at = args.iter().position(|a| *a == option).unwrap();
        PathBuf::from(args[at + 1])
    };
    assert_eq!(value("--progress"), Path::new("json"));
    assert_eq!(value("--java-home"), install_java());
    assert_eq!(game.recorded("java-home"), install_java().to_string_lossy());
    assert_eq!(value("--assets-dir"), config::assets_dir().unwrap());
    assert_eq!(std::fs::read(value("--server-jar")).unwrap(), SERVER);
    assert_eq!(value("--libraries-dir").parent(), Some(value("--minecraft-dir").as_path()));
    let json = std::fs::read(value("--version-json")).unwrap();
    assert!(game.recorded("research-lock.json").contains(&sha1(&json)));
    assert!(!value("--libraries-dir").exists(), "the links are gone again");
}

#[test]
fn options_the_build_does_not_list_are_left_out() {
    let game = game("1.3", "prepare-old");
    let options: Vec<&str> = PREPARE_OPTIONS
        .into_iter()
        .filter(|o| !["--java-home", "--minecraft-dir", "--progress"].contains(o))
        .collect();
    game.steer("horizon-prepare.api", &api_reply("1.3", 31, &options));

    game.prepare().unwrap();

    let call = &game.calls("--prepare")[0];
    for option in ["--java-home", "--minecraft-dir", "--progress"] {
        assert!(!call.contains(option), "{call}");
    }
}

#[test]
fn a_build_that_lacks_a_needed_option_is_refused() {
    let game = game("1.4", "prepare-too-old");
    game.steer("horizon-prepare.api", &api_reply("1.4", 31, &["--prepare"]));

    let error = game.prepare().unwrap_err().to_string();

    assert!(error.contains("cannot be used with FolaMC"), "{error}");
}

#[test]
fn progress_only_moves_forward() {
    let game = game("1.5", "prepare-progress");

    game.prepare().unwrap();

    let updates = game.messages.lock().unwrap();
    for step in [PrepareStep::GameFiles, PrepareStep::Java, PrepareStep::Resources] {
        let fractions: Vec<f32> = updates
            .iter()
            .filter(|u| u.step == step)
            .map(|u| u.fraction)
            .collect();
        assert!(!fractions.is_empty(), "{step:?}");
        assert!(fractions.windows(2).all(|w| w[0] <= w[1]), "{step:?} {fractions:?}");
    }
    assert!(updates.iter().any(|u| u.message == "Exporting blocks"));
    assert_eq!(updates.last().unwrap().fraction, 1.0);
}

#[test]
fn a_complete_folder_is_used_and_never_touched() {
    let game = game("1.6", "prepare-again");
    let ready = game.prepare().unwrap();
    std::fs::write(ready.join("mine"), "kept").unwrap();
    let requests = game.server.requests().len();

    assert_eq!(game.prepare().unwrap(), ready);

    assert_eq!(std::fs::read(ready.join("mine")).unwrap(), b"kept");
    assert_eq!(game.calls("--prepare").len(), 1);
    assert_eq!(game.server.requests().len(), requests, "nothing is fetched");
}

#[test]
fn builds_share_a_layout_and_never_overwrite_another() {
    let first = game("1.7", "share-first");
    let shared = first.prepare().unwrap();

    let same = game("1.7", "share-same");
    assert_eq!(same.prepare().unwrap(), shared);
    assert!(same.calls("--prepare").is_empty());

    let newer = game("1.7", "share-newer");
    newer.steer("horizon-prepare.api", &api_reply("1.7", 32, &PREPARE_OPTIONS));
    newer.steer("wants", "layout 32");
    assert_eq!(newer.prepare().unwrap(), newer.folder("-s7-o32"));

    // Same numbers, but this build finds the shared folder incomplete.
    let stricter = game("1.7", "share-stricter");
    stricter.steer("wants", "layout 31 and more");
    assert_eq!(
        stricter.prepare().unwrap(),
        stricter.folder("-s7-o31-share-stricter")
    );

    for engine in [&first, &same] {
        assert_eq!(
            prepared_resources(&engine.engine, &RUNNING).unwrap().as_ref(),
            Some(&shared)
        );
    }
}

#[test]
fn a_failed_preparation_shows_why_and_leaves_no_folder() {
    let game = game("1.8", "prepare-fails");
    for (mode, reason) in [
        ("fail", "no space left"),
        ("refuse", "unrecognized argument"),
        ("incomplete", "not complete"),
    ] {
        game.steer("mode", mode);

        let error = game.prepare().unwrap_err().to_string();

        assert!(error.contains(reason), "{mode}: {error}");
        assert!(game.visible_folders().is_empty(), "{mode}");
        assert_eq!(prepared_resources(&game.engine, &RUNNING).unwrap(), None);
    }

    game.steer("mode", "");
    assert_eq!(game.prepare().unwrap(), game.folder("-s7-o31"));
}

#[test]
fn a_cancel_ends_every_process_and_leaves_no_folder() {
    let game = game("1.9", "prepare-cancel");
    game.steer("mode", "hang");
    let started = std::time::Instant::now();

    let error = game
        .prepare_until(&AtomicBool::new(false), "hanging")
        .unwrap_err();

    assert!(error.is::<Cancelled>(), "{error:#}");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(game.visible_folders().is_empty());
    let beats = game.recorded("heartbeat").len();
    assert!(beats > 0, "the preparer's own child ran");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(game.recorded("heartbeat").len(), beats, "and is gone");
}

#[test]
fn a_finished_preparation_the_launcher_did_not_name_yet_is_kept() {
    let game = game("1.10", "prepare-resume");
    let partial = prepared_root().join(".1.10-s7-o31.partial");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("stamp"), "layout 31").unwrap();

    assert_eq!(game.prepare().unwrap(), game.folder("-s7-o31"));

    assert!(game.calls("--prepare").is_empty());
    assert!(!partial.exists());
}

/// Any signed-in account may prepare an engine — Microsoft, Ely.By or
/// offline; nobody at all is refused before anything is asked of the game.
#[test]
fn only_nobody_is_refused_a_preparation() {
    let game = game("1.11", "prepare-owner");
    let nobody = launcher_core::java::launch::LaunchAccount {
        username: String::new(),
        ..account("msa")
    };

    let error = prepare_engine_from(
        &GameHosts::default(),
        &game.engine,
        &nobody,
        &|_| {},
        &RUNNING,
    )
    .unwrap_err()
    .to_string();

    assert!(error.contains("Sign in"), "{error}");
    assert!(game.server.requests().is_empty());
    assert!(game.calls("--").is_empty());
}

#[test]
fn damaged_downloads_are_refused() {
    let game = game("1.12", "prepare-damaged");
    game.server.put("/server.jar", b"the zerver jar".as_slice());

    let error = format!("{:#}", game.prepare().unwrap_err());

    assert!(error.contains("Minecraft server"), "{error}");
    assert!(error.contains("checksum"), "{error}");
    assert!(game.calls("--prepare").is_empty());

    let pinned = game.recorded("research-lock.json");
    let pin = pinned.split('"').find(|part| part.len() == 40).unwrap();
    std::fs::remove_dir_all(prepared_root().join(".game/1.12")).unwrap();
    game.server.put(&format!("/v1/packages/{pin}/1.12.json"), "{}");
    let error = game.prepare().unwrap_err().to_string();
    assert!(error.contains("version file does not match"), "{error}");
}

#[test]
fn a_changed_client_jar_is_left_alone() {
    let game = game("1.13", "prepare-modded");
    let shared = downloads::client_jar_dest("1.13").unwrap();
    std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
    std::fs::write(&shared, b"modded").unwrap();

    game.prepare().unwrap();

    assert_eq!(std::fs::read(&shared).unwrap(), b"modded");
    let call = &game.calls("--prepare")[0];
    assert!(call.contains(&format!("client-{}.jar", sha1(CLIENT))), "{call}");
}

#[test]
fn a_missing_sound_stops_the_preparation() {
    let game = game("1.14", "prepare-silent");
    let index = json!({"objects": {"b.ogg": {"hash": "ee".repeat(20), "size": 3}}});
    let path = config::asset_index_path("index-1.14").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, index.to_string()).unwrap();

    let error = game.prepare().unwrap_err().to_string();

    assert!(error.contains("sounds and textures"), "{error}");
    assert!(game.calls("--prepare").is_empty());
}

#[test]
fn a_lost_connection_does_not_end_the_preparation() {
    let game = game("1.15", "prepare-flaky");
    let sound = b"a flaky sound";
    let hash = sha1(sound);
    let path = format!("/{}/{hash}", &hash[..2]);
    game.server.put(&path, sound.as_slice());
    game.server.fail_once(&path);
    let index = json!({"objects": {"c.ogg": {"hash": hash, "size": sound.len()}}});
    let index_path = config::asset_index_path("index-1.15").unwrap();
    std::fs::create_dir_all(index_path.parent().unwrap()).unwrap();
    std::fs::write(index_path, index.to_string()).unwrap();

    game.prepare().unwrap();

    let tries = game.server.requests().iter().filter(|r| **r == path).count();
    assert_eq!(tries, 2);
}

#[test]
fn trying_again_after_a_cancel_waits_for_the_java_that_is_still_installing() {
    let game = game("1.16", "prepare-java");
    let reply = api_reply("1.16", 31, &PREPARE_OPTIONS);
    game.steer(
        "horizon-prepare.api",
        &reply.replace("\"java_major\":25", "\"java_major\":24"),
    );
    let java = format!("bin/{}", program("java"));
    let path = format!("/{}", archive_name());
    let url = game.server.put(&path, pack(&[(java, b"java")]));
    game.server.slow_down(&path);
    let mut sources = javamanager::JavaSources::default();
    sources.java.source.entry("azul".into()).or_default().insert(
        "24.0.1".into(),
        javamanager::JavaSourceEntry {
            download_link: url,
            version: "24.0.1".into(),
            size: 0,
        },
    );
    javamanager::save_sources(&sources).unwrap();
    let cancel = AtomicBool::new(false);
    let error = std::thread::scope(|scope| {
        let first = scope.spawn(|| game.prepare_until(&cancel, "never"));
        while !game.server.requests().contains(&path) {
            std::thread::sleep(Duration::from_millis(10));
        }
        cancel.store(true, Ordering::Release);
        first.join().unwrap().unwrap_err()
    });
    assert!(error.is::<Cancelled>(), "{error:#}");

    game.prepare().unwrap();

    let downloads = game.server.requests().iter().filter(|r| **r == path).count();
    assert_eq!(downloads, 1);
    assert!(game.recorded("java-home").contains("24.0.1"));
}
