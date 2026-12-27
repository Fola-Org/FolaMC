//! LWJGL lives in `LWJGL/<version>/` under the library roots, and a launch
//! only sees the LWJGL files its own version names. Runs in its own process,
//! so the data dir can be pinned to a scratch folder.

use launcher_core::java::launch::library_classpath;
use launcher_core::{config, data, downloads};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Once;

/// Nothing listens on the discard port: any fetch fails at once.
const DEAD_URL: &str = "http://127.0.0.1:9/file.jar";
const CLASSIFIER: &str = "natives";

static HOME: Once = Once::new();

fn pin_home() {
    HOME.call_once(|| {
        let home = std::env::temp_dir().join(format!("folamc-lwjgl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        data::set_base_dir(home);
    });
}

/// A file entry whose content is its own Maven path.
fn file_entry(path: &str) -> Value {
    let mut sha1 = sha1_smol::Sha1::new();
    sha1.update(path.as_bytes());
    json!({
        "path": path,
        "sha1": sha1.digest().to_string(),
        "size": path.len(),
        "url": DEAD_URL,
    })
}

fn artifact(path: &str) -> Value {
    json!({"name": path, "downloads": {"artifact": file_entry(path)}})
}

fn natives(path: &str) -> Value {
    json!({
        "name": path,
        "natives": {"linux": CLASSIFIER, "osx": CLASSIFIER, "windows": CLASSIFIER},
        "downloads": {"classifiers": {CLASSIFIER: file_entry(path)}},
    })
}

fn cache_version_json(version: &str, libraries: Vec<Value>) {
    let path = config::version_json_path(version).unwrap();
    write(&path, &json!({ "libraries": libraries }).to_string());
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// Put a file where launchers up to 0.1.1 kept it.
fn write_old(root: &Path, maven_path: &str) -> PathBuf {
    let path = root.join(maven_path);
    write(&path, maven_path);
    path
}

fn download_root() -> PathBuf {
    config::assets_download_dir().unwrap()
}

#[test]
fn old_files_are_reused_in_the_version_folder_and_kept() {
    pin_home();
    let core = "org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar";
    let freetype =
        "org/lwjgl/lwjgl-freetype/3.4.3-mojang-2.15.0/lwjgl-freetype-3.4.3-mojang-2.15.0.jar";
    let platform = "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives.jar";
    let gson = "com/google/code/gson/gson/2.15.0/gson-2.15.0.jar";
    cache_version_json(
        "reuse",
        vec![artifact(core), artifact(freetype), natives(platform), artifact(gson)],
    );
    let natives_root = config::natives_cache_dir().unwrap();
    let old = [
        write_old(&download_root(), core),
        write_old(&download_root(), freetype),
        write_old(&natives_root, platform),
        write_old(&download_root(), gson),
    ];

    let report = downloads::download_libraries_blocking("reuse").unwrap();

    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let lwjgl = download_root().join("LWJGL");
    let new_core = lwjgl.join("3.4.3-mojang/lwjgl-3.4.3-mojang.jar");
    assert_eq!(std::fs::read_to_string(new_core).unwrap(), core);
    assert!(lwjgl
        .join("3.4.3-mojang-2.15.0/lwjgl-freetype-3.4.3-mojang-2.15.0.jar")
        .is_file());
    assert_eq!(
        downloads::cached_natives_jars("reuse"),
        [natives_root.join("LWJGL/2.9.0/lwjgl-platform-2.9.0-natives.jar")]
    );
    assert!(old.iter().all(|path| path.is_file()), "old files stay");
}

#[test]
fn a_damaged_old_file_is_not_reused() {
    pin_home();
    let core = "org/lwjgl/lwjgl/3.1.6/lwjgl-3.1.6.jar";
    cache_version_json("damaged", vec![artifact(core)]);
    write(&download_root().join(core), "damaged");

    let report = downloads::download_libraries_blocking("damaged").unwrap();

    assert_eq!(report.failures.len(), 1);
    assert!(!download_root().join("LWJGL/3.1.6/lwjgl-3.1.6.jar").exists());
}

#[test]
fn natives_in_the_old_place_still_extract() {
    pin_home();
    let platform = "org/lwjgl/lwjgl/lwjgl-platform/2.9.4/lwjgl-platform-2.9.4-natives.jar";
    cache_version_json("old-natives", vec![natives(platform)]);
    let old = write_old(&config::natives_cache_dir().unwrap(), platform);

    assert_eq!(downloads::cached_natives_jars("old-natives"), [old]);
}

#[test]
fn the_classpath_holds_only_the_versions_own_lwjgl() {
    pin_home();
    let core = "org/lwjgl/lwjgl/3.4.0/lwjgl-3.4.0.jar";
    let openal = "org/lwjgl/lwjgl-openal/3.4.0/lwjgl-openal-3.4.0.jar";
    cache_version_json("classpath", vec![artifact(core), artifact(openal), artifact(core)]);
    let root = std::env::temp_dir().join(format!("folamc-lwjgl-cp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let new_core = root.join("LWJGL/3.4.0/lwjgl-3.4.0.jar");
    write(&new_core, core);
    write_old(&root, core);
    let old_openal = write_old(&root, openal);
    write_old(&root, "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar");
    write(&root.join("LWJGL/2.9.0/lwjgl-2.9.0.jar"), "");
    let gson = write_old(&root, "com/google/code/gson/gson/2.15.0/gson-2.15.0.jar");

    let mut classpath = library_classpath(&root, "classpath");
    classpath.sort();

    let mut expected = vec![new_core, old_openal, gson];
    expected.sort();
    assert_eq!(classpath, expected);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_missing_jar_does_not_bring_other_versions_back() {
    pin_home();
    let core = "org/lwjgl/lwjgl/3.2.2/lwjgl-3.2.2.jar";
    let openal = "org/lwjgl/lwjgl-openal/3.2.2/lwjgl-openal-3.2.2.jar";
    cache_version_json("incomplete", vec![artifact(core), artifact(openal)]);
    let own = write_old(&download_root(), core);
    let other = write_old(&download_root(), "org/lwjgl/lwjgl/3.2.1/lwjgl-3.2.1.jar");

    let classpath = library_classpath(&download_root(), "incomplete");

    assert!(classpath.contains(&own));
    assert!(!classpath.contains(&other));
}

#[test]
fn a_custom_lwjgl_folder_is_used_as_it_is() {
    pin_home();
    let core = "org/lwjgl/lwjgl/3.4.1/lwjgl-3.4.1.jar";
    cache_version_json("custom", vec![artifact(core)]);
    let root = std::env::temp_dir().join(format!("folamc-lwjgl-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let own = write_old(&root, "org/lwjgl/lwjgl/3.9.9/lwjgl-own.jar");

    assert_eq!(library_classpath(&root, "custom"), [own.clone()]);
    assert_eq!(library_classpath(&root, "never-cached"), [own]);
    std::fs::remove_dir_all(&root).ok();
}
