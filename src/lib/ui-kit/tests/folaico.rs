//! The folaico icon-pack resolution, as an integration test: the ui-kit
//! lib's own `--test` target and this crate's proc macros do not get
//! along in every environment (a `mod tests` inside `assets/mod.rs`
//! crashed the macro in one sandbox; the same tests compile and run
//! here unchanged).

use folamc_ui_kit::assets::{
    available_packs, icon_bytes, icon_pack, launcher_icon_uri, pack_icon_uri, set_icon_pack,
    set_runtime_icons_dir,
};

#[test]
fn the_shipped_pack_is_available_and_resolves_at_every_size() {
    // The embedded pack "1" (the Try2hard drawing) is there at all four
    // sizes, and it is the default.
    assert_eq!(icon_pack(), "1");
    assert!(available_packs().contains(&"1".to_string()));
    for size in [96u32, 128, 256, 512] {
        assert!(icon_bytes("1", size).is_some(), "1.png at {size}");
    }
    assert_eq!(pack_icon_uri("1").as_deref(), Some("assets/96/folaico/1.png"));
    // A pack nobody has resolves to nothing.
    assert!(pack_icon_uri("nobody").is_none());
    assert!(icon_bytes("nobody", 96).is_none());
}

#[test]
fn a_runtime_pack_is_found_from_its_folder() {
    let dir = std::env::temp_dir().join(format!("folamc-icons-{}-runtime", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The person's pack: a folder "2" with 96/2.png and 128/2.png.
    std::fs::create_dir_all(dir.join("2").join("96")).unwrap();
    std::fs::create_dir_all(dir.join("2").join("128")).unwrap();
    std::fs::write(dir.join("2").join("96").join("2.png"), b"png96").unwrap();
    std::fs::write(dir.join("2").join("128").join("2.png"), b"png128").unwrap();
    // A folder with no icons inside is not a pack.
    std::fs::create_dir_all(dir.join("empty").join("96")).unwrap();
    set_runtime_icons_dir(Some(dir.clone()));

    assert!(available_packs().contains(&"2".to_string()));
    assert!(!available_packs().contains(&"empty".to_string()));
    assert_eq!(icon_bytes("2", 96).as_deref(), Some(b"png96".as_ref()));
    assert_eq!(icon_bytes("2", 128).as_deref(), Some(b"png128".as_ref()));
    assert_eq!(icon_bytes("2", 256), None);
    // The URI points at the smallest size it has; the asset source
    // behind it reads the folder.
    assert_eq!(pack_icon_uri("2").as_deref(), Some("assets/96/folaico/2.png"));

    // The selected pack drives the launcher icon's URI.
    set_icon_pack("2");
    assert!(launcher_icon_uri(1280.0, 1.0).unwrap().ends_with("128/folaico/2.png"));
    set_icon_pack("1");
    set_runtime_icons_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unset_pack_falls_back_to_the_shipped_one() {
    // "" (never set, or set empty by hand) reads as "1".
    set_icon_pack("");
    assert!(launcher_icon_uri(1920.0, 1.0).unwrap().contains("folaico/1.png"));
    set_icon_pack("1");
}
