//! Starting the game: the instance's folder, the build's own options, and the
//! session on standard input only.

mod horizon_engine_support;

use horizon_engine_support::*;
use launcher_core::config;
use launcher_core::rust::launch::{
    game_dir, plan_launch, spawn_horizon, HorizonExit, HorizonOptions,
};
use std::sync::atomic::AtomicBool;

static RUNNING: AtomicBool = AtomicBool::new(false);
const OPTIONS: [&str; 6] = [
    "--resources",
    "--game-dir",
    "--home",
    "--width",
    "--height",
    "--session-stdin",
];

#[test]
fn the_session_reaches_the_game_on_stdin_only() {
    let engine = fake_engine("launch-session");
    std::fs::write(engine.dir.join("horizon-client.api"), api_reply("26.4.1", 1, &OPTIONS)).unwrap();
    std::fs::write(engine.dir.join("exit"), "1").unwrap();
    std::fs::write(
        engine.dir.join("stderr"),
        "oops\nHorizon: crash report saved to /tmp/crash.txt\n",
    )
    .unwrap();
    let options = HorizonOptions {
        window_size: Some((800, 600)),
        ..Default::default()
    };
    let resources = engine.dir.join("resources");
    let plan = plan_launch(&engine.client(), &resources, "group/one", &options, &RUNNING).unwrap();
    assert!(!format!("{plan:?}").contains("secret-token"));

    let output = spawn_horizon(&plan, &account("msa"))
        .unwrap()
        .wait_with_output()
        .unwrap();

    let game_dir = config::rust_instances_dir().unwrap().join("group").join("one").join("minecraft");
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(game_dir.join("session.json")).unwrap()).unwrap();
    assert_eq!(
        session,
        serde_json::json!({
            "name": "Alex",
            "uuid": "069a79f444e94726a5befca90e38aaf5",
            "access_token": "secret-token",
            "user_type": "msa",
        })
    );
    let calls = std::fs::read_to_string(engine.dir.join("horizon-client.calls")).unwrap();
    assert!(!calls.contains("secret-token"));
    let dir = game_dir.display();
    assert!(
        calls.ends_with(&format!(
            "--resources|{}|--game-dir|{dir}|--home|{dir}|--width|800|--height|600|--session-stdin\n",
            resources.display()
        )),
        "{calls}"
    );
    let stderr: Vec<String> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(str::to_string)
        .collect();
    let exit = HorizonExit::new(output.status.code(), &stderr);
    assert_eq!(
        exit,
        HorizonExit::Crashed {
            report: Some("/tmp/crash.txt".into())
        }
    );
}

#[test]
fn a_game_that_refuses_its_options_still_says_why() {
    let engine = fake_engine("launch-refused");
    std::fs::write(engine.dir.join("horizon-client.api"), api_reply("26.4.1", 1, &OPTIONS)).unwrap();
    std::fs::write(engine.dir.join("mode"), "deaf").unwrap();
    std::fs::write(engine.dir.join("exit"), "2").unwrap();
    std::fs::write(engine.dir.join("stderr"), "Horizon: --width: too small\n").unwrap();
    let options = HorizonOptions::default();
    let plan = plan_launch(&engine.client(), &engine.dir, "two", &options, &RUNNING).unwrap();

    let output = spawn_horizon(&plan, &account("msa"))
        .unwrap()
        .wait_with_output()
        .unwrap();

    let stderr = vec![String::from_utf8_lossy(&output.stderr).to_string()];
    let exit = HorizonExit::new(output.status.code(), &stderr);
    assert!(exit.message().unwrap().contains("--width: too small"));
}

#[test]
fn the_player_is_counted_only_after_saying_yes() {
    let engine = fake_engine("launch-ping");
    std::fs::write(engine.dir.join("horizon-client.api"), api_reply("26.4.1", 1, &OPTIONS)).unwrap();
    std::fs::write(engine.dir.join("exit"), "0").unwrap();
    for count_me in [false, true] {
        let options = HorizonOptions { count_me, ..Default::default() };
        let plan = plan_launch(&engine.client(), &engine.dir, "ping", &options, &RUNNING).unwrap();

        spawn_horizon(&plan, &account("msa")).unwrap().wait().unwrap();

        let pinged = std::fs::read_to_string(engine.dir.join("ping")).unwrap();
        assert_eq!(pinged, count_me.to_string());
    }
}

/// Any signed-in account starts the game — Microsoft, Ely.By or offline;
/// only nobody at all is refused, before anything is made.
#[test]
fn every_signed_in_account_starts_the_game_and_nobody_never_does() {
    let engine = fake_engine("launch-owner");
    std::fs::write(engine.dir.join("horizon-client.api"), api_reply("26.4.1", 1, &OPTIONS)).unwrap();
    let options = HorizonOptions::default();

    let plan = plan_launch(&engine.client(), &engine.dir, "three", &options, &RUNNING).unwrap();
    let nobody = launcher_core::java::launch::LaunchAccount {
        username: String::new(),
        ..account("msa")
    };
    let error = spawn_horizon(&plan, &nobody).unwrap_err().to_string();
    assert!(error.contains("Sign in"), "{error}");
    assert!(!plan.game_dir.exists());

    let plan = plan_launch(&engine.client(), &engine.dir, "four", &options, &RUNNING).unwrap();
    spawn_horizon(&plan, &account("legacy")).unwrap().wait().unwrap();
    assert!(plan.game_dir.exists(), "an Ely.By or offline account plays too");
}

#[test]
fn an_instance_folder_stays_among_the_instances() {
    pin_home();
    let root = config::rust_instances_dir().unwrap();

    assert_eq!(game_dir("a").unwrap(), root.join("a").join("minecraft"));
    assert_eq!(game_dir("group/a").unwrap(), root.join("group").join("a").join("minecraft"));
    for rel in ["", ".", "..", "../java", "a/../../b", "/etc", "\\x", "C:/x", "C:x"] {
        assert!(game_dir(rel).is_err(), "{rel}");
    }
}

#[test]
fn a_native_build_starts_with_its_base_engines_resources() {
    let base = fake_engine("launch-base");
    let build = config::rust_instances_dir().unwrap().with_file_name("native-build");
    std::fs::create_dir_all(&build).unwrap();
    let client = build.join(program("horizon-client"));
    std::fs::copy(base.client(), &client).unwrap();
    std::fs::write(build.join("horizon-client.api"), api_reply("26.4.1", 1, &OPTIONS)).unwrap();
    std::fs::write(build.join("exit"), "0").unwrap();
    let resources = base.dir.join("resources");
    let options = HorizonOptions::default();
    let plan = plan_launch(&client, &resources, "native", &options, &RUNNING).unwrap();

    let status = spawn_horizon(&plan, &account("msa")).unwrap().wait().unwrap();

    assert_eq!(status.code(), Some(0));
    assert_eq!(plan.program, client);
    let calls = std::fs::read_to_string(build.join("horizon-client.calls")).unwrap();
    assert!(calls.contains(&format!("--resources|{}|", resources.display())), "{calls}");
    assert!(!base.dir.join("horizon-client.calls").exists());
}
