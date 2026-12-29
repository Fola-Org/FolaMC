//! Building native mods, driven by a fake `horizon-launcher` script.

#[path = "horizon_native_support/mod.rs"]
mod support;

use launcher_core::rust::native::{
    build_name, build_with, find_build, read_native_mods, remove_build, BuildRequest, Helper,
    NativeBuild, NativeConsent, NativeDirs, NativeError, NativeMod, NativeProgress,
};
use serde_json::json;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use support::{native_mod, scratch, write, zip};

const ENGINE: &str = "nightly-2026-12-25-0342a42";
const CLIENT: &str = if cfg!(windows) { "horizon-client.exe" } else { "horizon-client" };

/// Only one build runs at a time.
static TURN: Mutex<()> = Mutex::new(());

struct Setup {
    _turn: MutexGuard<'static, ()>,
    root: PathBuf,
    dirs: NativeDirs,
    mods: Vec<NativeMod>,
    helper: Helper,
}

impl Setup {
    /// A prepared engine, an instance, the mods `greeter` and `lights`, and a
    /// helper that builds them.
    fn new(name: &str) -> Self {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = scratch(name);
        write(&root.join("engine").join(CLIENT), "the engine");
        write(&root.join("engine/exporters/data.txt"), "exporter");
        write(
            &root.join("engine/research-lock.json"),
            json!({"minecraft": {"version": "26.4.1"}}).to_string(),
        );
        write(&root.join("resources/horizon-resources.json"), "{}");
        write(&root.join("resources/registries.json"), "{}");
        std::fs::create_dir_all(root.join("instance/saves")).unwrap();
        let files = [
            native_mod(&root.join("files"), "lights", "2.0.0"),
            native_mod(&root.join("files"), "greeter", "1.0.0"),
        ];
        let setup = Self {
            _turn: turn,
            dirs: NativeDirs { builds: root.join("native"), tools: root.join("builder") },
            mods: read_native_mods(&files).unwrap(),
            helper: Helper { program: root.join("fake").join(SCRIPT), version: "0.2.139".into() },
            root,
        };
        setup.record(json!(["greeter", "lights"]), json!([]));
        setup.script(BUILDS);
        setup
    }

    fn record(&self, built: serde_json::Value, left_out: serde_json::Value) {
        let mods: Vec<_> = built
            .as_array()
            .unwrap()
            .iter()
            .map(|id| json!({"id": id, "version": "1.0.0"}))
            .collect();
        let record = json!({"base": ENGINE, "mods": mods, "left_out": left_out});
        write(&self.root.join("fake/record.json"), record.to_string());
    }

    fn script(&self, body: &str) {
        write(&self.helper.program, body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&self.helper.program, mode).unwrap();
        }
    }

    fn build_as(
        &self,
        consent: Option<&NativeConsent>,
        back_up_worlds: bool,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(NativeProgress),
    ) -> Result<NativeBuild, NativeError> {
        let request = BuildRequest {
            engine_version: ENGINE,
            engine_dir: &self.root.join("engine"),
            resources_dir: &self.root.join("resources"),
            instance_dir: &self.root.join("instance"),
            mods: &self.mods,
            consent,
            back_up_worlds,
        };
        build_with(&self.helper, &request, &self.dirs, cancel, progress)
    }

    fn build(&self) -> Result<NativeBuild, NativeError> {
        let consent = NativeConsent::for_mods(&self.mods);
        self.build_as(Some(&consent), false, &AtomicBool::new(false), &mut |_| {})
    }

    fn name(&self) -> String {
        build_name(ENGINE, &self.mods)
    }

    fn nothing_built(&self) -> bool {
        std::fs::read_dir(&self.dirs.builds).map_or(true, |mut entries| entries.next().is_none())
    }

    fn save_world(&self, id: &str) {
        let mut nbt = vec![8, 0, 2, b'i', b'd', 0, id.len() as u8];
        nbt.extend(id.as_bytes());
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&nbt).unwrap();
        write(&self.root.join("instance/saves/Home/level.dat"), gz.finish().unwrap());
    }
    /// The builder's own output is gone from its versions folder after a
    /// build (its finished build was moved out, or it never finished);
    /// the engine's link stays there for the next build, and nothing else
    /// is left behind.
    fn no_build_left_in_the_builder(&self) {
        let versions = self.dirs.tools.join("home/versions");
        let _ = std::fs::read_dir(&versions)
            .map(|entries| {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    assert!(!name.starts_with("native-"), "{name} was left in the builder");
                }
            });
    }
}

#[cfg(windows)]
const SCRIPT: &str = "horizon-launcher.cmd";
#[cfg(not(windows))]
const SCRIPT: &str = "horizon-launcher";

#[cfg(windows)]
const BUILDS: &str = "@echo off\r
echo run>> \"%~dp0runs.txt\"\r
echo %*> \"%~dp0args.txt\"\r
set HORIZON_> \"%~dp0env.txt\"\r
dir /s /b \"%HORIZON_LAUNCHER_HOME%\" > \"%~dp0home.txt\"\r
dir /s /b \"%~2\" > \"%~dp0mods.txt\"\r
echo {}> \"%HORIZON_LAUNCHER_HOME%\\settings.json\"\r
echo Compiling greeter (1 of 2) 1>&2\r
set \"OUT=%HORIZON_LAUNCHER_HOME%\\versions\\native-0342a42-abc\"\r
mkdir \"%OUT%\"\r
echo patched> \"%OUT%\\horizon-client.exe\"\r
copy /y \"%~dp0record.json\" \"%OUT%\\native-mods.json\" >nul\r
echo.> \"%OUT%\\.installed\"\r
";
#[cfg(not(windows))]
const BUILDS: &str = "#!/bin/sh
here=$(dirname \"$0\")
echo run >> \"$here/runs.txt\"
echo \"$@\" > \"$here/args.txt\"
env | grep HORIZON_ > \"$here/env.txt\"
find \"$HORIZON_LAUNCHER_HOME\" > \"$here/home.txt\"
find \"$2\" > \"$here/mods.txt\"
echo '{}' > \"$HORIZON_LAUNCHER_HOME/settings.json\"
echo 'Compiling greeter (1 of 2)' >&2
out=\"$HORIZON_LAUNCHER_HOME/versions/native-0342a42-abc\"
mkdir -p \"$out\"
echo patched > \"$out/horizon-client\"
cp \"$here/record.json\" \"$out/native-mods.json\"
touch \"$out/.installed\"
";

#[cfg(windows)]
const FAILS: &str = "@echo off\r
mkdir \"%HORIZON_LAUNCHER_HOME%\\versions\\native-0342a42-abc\"\r
echo {}> \"%HORIZON_LAUNCHER_HOME%\\settings.json\"\r
echo Checking 2 mods 1>&2\r
echo error: greeter does not compile 1>&2\r
echo expected a semicolon 1>&2\r
exit /b 1\r
";
#[cfg(not(windows))]
const FAILS: &str = "#!/bin/sh
mkdir -p \"$HORIZON_LAUNCHER_HOME/versions/native-0342a42-abc\"
echo '{}' > \"$HORIZON_LAUNCHER_HOME/settings.json\"
echo 'Checking 2 mods' >&2
echo 'error: greeter does not compile' >&2
echo 'expected a semicolon' >&2
exit 1
";

#[cfg(windows)]
const ASKS_ABOUT_WORLDS: &str = "@echo off\r
echo error: The world Home was saved with greeter. 1>&2\r
echo Staying: nothing changed. Or run again with --back-up-worlds to go on. 1>&2\r
exit /b 1\r
";
#[cfg(not(windows))]
const ASKS_ABOUT_WORLDS: &str = "#!/bin/sh
echo 'error: The world Home was saved with greeter.' >&2
echo 'Staying: nothing changed. Or run again with --back-up-worlds to go on.' >&2
exit 1
";

/// Starts a compiler of its own, which keeps writing to `beat.txt`.
#[cfg(windows)]
const COMPILES_FOREVER: &str = "@echo off\r
if \"%1\"==\"compiler\" goto compiler\r
cmd /c \"\"%~f0\" compiler\"\r
exit /b 1\r
:compiler\r
echo compiling 1>&2\r
:again\r
echo beat>> \"%~dp0beat.txt\"\r
ping -n 2 127.0.0.1 >nul\r
goto again\r
";
#[cfg(not(windows))]
const COMPILES_FOREVER: &str = "#!/bin/sh
here=$(dirname \"$0\")
sh -c 'echo compiling >&2; while true; do echo beat >> \"$0/beat.txt\"; sleep 0.5; done' \"$here\"
exit 1
";

#[test]
fn the_name_is_stable_and_follows_the_engine_and_every_mod() {
    let root = scratch("name");
    let a = native_mod(&root, "greeter", "1.0.0");
    let b = native_mod(&root, "lights", "2.0.0");
    let newer = native_mod(&root, "greeter", "1.0.1");
    let read = |files: &[&PathBuf]| read_native_mods(files).unwrap();
    let name = build_name(ENGINE, &read(&[&a, &b]));

    assert_eq!(name, build_name(ENGINE, &read(&[&b, &a])));
    assert!(name.starts_with(&format!("{ENGINE}-")), "{name}");
    let others = [
        build_name("nightly-2026-12-26-0342a42", &read(&[&a, &b])),
        build_name(ENGINE, &read(&[&a])),
        build_name(ENGINE, &read(&[&newer, &b])),
    ];
    assert!(others.iter().all(|other| *other != name), "{others:?}");
    write(&a, zip(&[("horizon-mod.toml", b"id = \"greeter\"\nversion = \"1.0.0\"\n[native]\n")]));
    assert_ne!(name, build_name(ENGINE, &read(&[&a, &b])), "changed files, same version");
}

#[test]
fn only_native_mods_are_read_and_bad_ids_are_refused() {
    let root = scratch("read");
    let wasm = root.join("wasm.hmod");
    write(&wasm, zip(&[("horizon-mod.toml", b"id = \"w\"\nversion = \"1\"\n[wasm]\n")]));
    assert!(read_native_mods(&[&wasm]).unwrap().is_empty());
    let bad = root.join("bad.hmod");
    write(&bad, zip(&[("horizon-mod.toml", b"id = \"../up\"\nversion = \"1\"\n[native]\n")]));
    assert!(read_native_mods(&[&bad]).is_err());
    let one = native_mod(&root, "greeter", "1.0.0");
    let two = native_mod(&root, "greeter", "1.0.1");
    assert!(read_native_mods(&[&one, &two]).is_err(), "one mod twice");
}

#[test]
fn nothing_runs_without_consent_to_these_exact_mods() {
    let setup = Setup::new("consent");
    let never = AtomicBool::new(false);
    let partial = NativeConsent::for_mods(&setup.mods[..1]);
    for (consent, missing) in [(None, 2), (Some(&partial), 1)] {
        match setup.build_as(consent, false, &never, &mut |_| {}) {
            Err(NativeError::ConsentNeeded(mods)) => assert_eq!(mods.len(), missing),
            other => panic!("{other:?}"),
        }
    }
    assert!(!setup.root.join("fake/runs.txt").exists());
    assert!(!setup.dirs.tools.exists() && !setup.dirs.builds.exists());

    setup.build().unwrap();
    let again = setup.build_as(None, false, &never, &mut |_| {});
    assert!(matches!(again, Err(NativeError::ConsentNeeded(_))), "a finished build too");
}

#[test]
fn a_mod_changed_after_consent_is_not_built() {
    let setup = Setup::new("changed");
    write(&setup.mods[0].path, "something else");
    let error = setup.build().unwrap_err().to_string();
    assert!(error.contains(&setup.mods[0].id), "{error}");
    assert!(!setup.root.join("fake/runs.txt").exists());
}

#[test]
fn a_build_lands_in_its_own_folder_and_is_reused() {
    let setup = Setup::new("lands");
    let consent = NativeConsent::for_mods(&setup.mods);
    let mut lines = Vec::new();
    let built = setup
        .build_as(Some(&consent), false, &AtomicBool::new(false), &mut |step| {
            if let NativeProgress::Line(line) = step {
                lines.push(line);
            }
        })
        .unwrap();

    assert_eq!(built.name, setup.name());
    assert_eq!(built.dir, setup.dirs.builds.join(&built.name));
    assert!(std::fs::read_to_string(&built.client).unwrap().contains("patched"));
    assert!(lines.iter().any(|line| line.contains("Compiling greeter")), "{lines:?}");
    let log = std::fs::read_to_string(setup.dirs.build_log()).unwrap();
    assert!(log.contains("Compiling greeter"), "{log}");
    assert_eq!(std::fs::read_dir(&setup.dirs.builds).unwrap().count(), 1);

    assert_eq!(setup.build().unwrap(), built);
    assert_eq!(find_build(&setup.dirs, &built.name).unwrap(), built);
    let runs = std::fs::read_to_string(setup.root.join("fake/runs.txt")).unwrap();
    assert_eq!(runs.lines().count(), 1);

    #[cfg(windows)]
    {
        let playing = std::fs::File::open(&built.client).unwrap();
        assert!(remove_build(&setup.dirs, &built.name).is_err());
        assert_eq!(find_build(&setup.dirs, &built.name).unwrap(), built);
        drop(playing);
    }
    remove_build(&setup.dirs, &built.name).unwrap();
    assert!(setup.nothing_built());
    assert!(remove_build(&setup.dirs, "../engine").is_err());
}

#[test]
fn the_helper_gets_the_engine_the_instance_and_the_mods() {
    let setup = Setup::new("inputs");
    std::env::set_var("HORIZON_SDK_BASE", "somewhere else");
    setup.build().unwrap();
    let read = |file: &str| {
        let text = std::fs::read_to_string(setup.root.join("fake").join(file)).unwrap();
        text.replace('\\', "/")
    };
    let args = read("args.txt");
    assert!(args.contains("native-build") && args.contains("--trust-native-code"), "{args}");
    assert!(args.contains(&format!("--version {ENGINE}")), "{args}");
    assert!(!args.contains("--back-up-worlds"), "{args}");
    let env = read("env.txt");
    let instance = setup.root.join("instance").display().to_string().replace('\\', "/");
    assert!(env.contains(&format!("HORIZON_HOME={instance}")), "{env}");
    assert!(!env.contains("HORIZON_SDK_BASE"), "{env}");
    let home = read("home.txt");
    for file in [
        CLIENT,
        "exporters/data.txt",
        ".local/horizon-client/26.4.1/registries.json",
        ".installed",
    ] {
        assert!(home.contains(&format!("versions/{ENGINE}/{file}")), "{file}: {home}");
    }
    let mods = read("mods.txt");
    assert!(mods.contains("greeter/horizon-mod.toml") && mods.contains("lights/src/lib.rs"), "{mods}");
}

#[test]
fn consent_is_not_kept_after_a_build() {
    let setup = Setup::new("forgets");
    for script in [BUILDS, FAILS] {
        setup.script(script);
        let _ = setup.build();
        let _ = remove_build(&setup.dirs, &setup.name());
        assert!(!setup.dirs.tools.join("home/settings.json").exists());
        setup.no_build_left_in_the_builder();
    }
    assert!(setup.root.join("engine").join(CLIENT).is_file(), "the engine stays");
}

#[test]
fn a_failed_build_leaves_nothing_and_says_why() {
    let setup = Setup::new("fails");
    setup.script(FAILS);
    let error = setup.build().unwrap_err().to_string();
    assert_eq!(error, "greeter does not compile\nexpected a semicolon");
    assert!(setup.nothing_built());
}

#[test]
fn an_unfinished_result_is_not_published() {
    let setup = Setup::new("unfinished");
    for (built, left_out) in [
        (json!(["greeter"]), json!([])),
        (json!(["greeter", "lights", "stranger"]), json!([])),
        (json!([]), json!([{"id": "greeter", "version": "1.0.0", "why": "clash", "with": "lights"},
                            {"id": "lights", "version": "2.0.0", "why": "unfit", "with": "no"}])),
    ] {
        setup.record(built, left_out);
        assert!(setup.build().is_err());
        assert!(setup.nothing_built());
    }
}

#[test]
fn an_existing_folder_is_never_overwritten() {
    let setup = Setup::new("taken");
    let taken = setup.dirs.builds.join(setup.name());
    write(&taken.join("mine.txt"), "mine");
    assert!(setup.build().is_err());
    assert_eq!(std::fs::read_to_string(taken.join("mine.txt")).unwrap(), "mine");
    assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 1);
    assert!(find_build(&setup.dirs, &setup.name()).is_none());
}

#[test]
fn mods_that_do_not_fit_are_named() {
    let setup = Setup::new("unfit");
    setup.record(
        json!(["greeter"]),
        json!([{"id": "lights", "version": "2.0.0", "why": "unfit", "with": "two items changed"}]),
    );
    let built = setup.build().unwrap();
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].id, "lights");
    assert!(built.left_out[0].reason.contains("two items changed"), "{built:?}");
    assert_eq!(setup.build().unwrap().left_out, built.left_out, "a reused build says so too");
}

#[test]
fn worlds_saved_with_a_left_out_mod_are_asked_about() {
    let setup = Setup::new("worlds");
    setup.script(ASKS_ABOUT_WORLDS);
    match setup.build() {
        Err(NativeError::WorldsAtStake(text)) => {
            assert_eq!(text, "The world Home was saved with greeter.");
        }
        other => panic!("{other:?}"),
    }
    setup.script(BUILDS);
    setup.record(
        json!(["greeter"]),
        json!([{"id": "lights", "version": "2.0.0", "why": "needs", "with": "corelib"}]),
    );
    setup.build().unwrap();

    setup.save_world("greeter");
    setup.build().unwrap();
    setup.save_world("lights");
    let again = setup.build();
    assert!(matches!(again, Err(NativeError::WorldsAtStake(_))), "{again:?}");
    let consent = NativeConsent::for_mods(&setup.mods);
    setup.build_as(Some(&consent), true, &AtomicBool::new(false), &mut |_| {}).unwrap();
    let backups: Vec<_> =
        std::fs::read_dir(setup.root.join("instance/backups")).unwrap().flatten().collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].path().join("level.dat").is_file());
}

#[test]
fn unprepared_game_files_are_reported() {
    let setup = Setup::new("unprepared");
    std::fs::remove_file(setup.root.join("resources/registries.json")).unwrap();
    let error = setup.build().unwrap_err().to_string();
    assert!(error.contains("prepare"), "{error}");
    assert!(!setup.root.join("fake/runs.txt").exists());
}

#[test]
fn cancelling_ends_the_compiler_too() {
    let setup = Setup::new("cancel");
    setup.script(COMPILES_FOREVER);
    let cancel = AtomicBool::new(false);
    let consent = NativeConsent::for_mods(&setup.mods);
    let mut second = None;
    let result = setup.build_as(Some(&consent), false, &cancel, &mut |step| {
        second.get_or_insert_with(|| setup.build());
        if matches!(&step, NativeProgress::Line(line) if line.contains("compiling")) {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(result, Err(NativeError::Cancelled)), "{result:?}");
    let second = second.unwrap().unwrap_err().to_string();
    assert!(second.contains("still running"), "{second}");
    assert!(setup.nothing_built());
    setup.no_build_left_in_the_builder();
    let beats = || std::fs::read_to_string(setup.root.join("fake/beat.txt")).map(|t| t.len()).ok();
    let before = beats();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(beats(), before, "the compiler still runs");
}
