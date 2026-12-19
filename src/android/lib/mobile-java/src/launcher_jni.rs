//! The launcher JNI surface — `org.fola.folamc.Launcher`.
//!
//! The Android UI is a re-housing of the desktop launcher: every screen it
//! draws is driven by the same `launcher-core` code the GPUI app uses
//! (settings.json, folamc/Users sessions, instances, the catalog caches,
//! the auth flows). This module is the bridge: one native method per
//! launcher operation, JSON in / JSON out, hand-rolled over the JNI
//! function table in the crate's P0 style (no `jni` crate).
//!
//! Every shim is **blocking** and cheap to panic-guard; the Java side
//! calls them on worker threads (never the UI thread) and parses the
//! returned JSON with `org.json`. Errors never throw across FFI — they
//! surface as `{"error": "…"}` objects the UI renders inline.
//!
//! The pure helpers (`settings_get`, `accounts_state`, …) are plain
//! functions, unit-testable on desktop; only the `#[no_mangle]` shims in
//! [`android_exports`] are Android-only. The Java side that binds to
//! these shims is `src/android/apk/java/org/fola/folamc/Launcher.java` —
//! keep the class name in sync with the mangled symbols below.

use launcher_core::auth;
use launcher_core::config;
use launcher_core::data;
use launcher_core::deps;
use launcher_core::downloads;
use launcher_core::java::catalog;
use launcher_core::java::instances::{self, InstanceConfig};

use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Pure helpers — JSON in / JSON out, unit-tested on desktop
// ---------------------------------------------------------------------------

/// An error turned into the bridge's error envelope.
fn err(e: impl std::fmt::Display) -> String {
    json!({ "error": e.to_string() }).to_string()
}

/// Run `f`, mapping its `anyhow::Result` onto the JSON envelope.
fn ok_or(f: impl FnOnce() -> anyhow::Result<String>) -> String {
    match f() {
        Ok(s) => s,
        Err(e) => err(e),
    }
}

/// `Launcher.init(baseDir)` — pin the data folder to the app's private
/// storage, make sure the launcher tree exists, and report versions.
pub fn init(base_dir: &str) -> String {
    ok_or(|| {
        let dir = std::path::PathBuf::from(base_dir);
        std::fs::create_dir_all(&dir)?;
        data::set_base_dir(dir);
        config::ensure_layout()?;
        Ok(json!({
            "ok": true,
            "launcher": launcher_version(),
            "engine": crate::jni::engine_version(),
            "arch": std::env::consts::ARCH,
        })
        .to_string())
    })
}

/// The launcher-core version — the exact rule the desktop's `version.rs`
/// applies (`crate::version` is that file, included by path): the
/// `FOLAMC_VERSION` environment variable when set, otherwise the
/// in-source `DEFAULT_VERSION` ("0.1.0_1a"). No ENV needed on Android.
pub fn launcher_version() -> String {
    crate::version::version()
}

/// `Launcher.versionInfo()`.
pub fn version_info() -> String {
    json!({
        "launcher": launcher_version(),
        "engine": crate::jni::engine_version(),
        "core": env!("CARGO_PKG_VERSION"),
    })
    .to_string()
}

/// `Launcher.settingsGet()` — the full `settings.json` document.
pub fn settings_get() -> String {
    match data::load_settings() {
        Ok(s) => serde_json::to_string(&s).unwrap_or_else(|e| err(e)),
        Err(e) => err(e),
    }
}

/// `Launcher.settingsApply(json)` — persist a full settings document.
pub fn settings_apply(raw: &str) -> String {
    ok_or(|| {
        let settings: launcher_core::data::LauncherSettings = serde_json::from_str(raw)?;
        data::save_settings(&settings)?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.accountsState()` — the top-bar chip + the settings account
/// manager in one call.
pub fn accounts_state() -> String {
    let username = data::active_username();
    let kind = data::active_account_kind();
    let status = data::account_status();
    let saved: Vec<Value> = data::saved_accounts()
        .into_iter()
        .map(|(name, kind)| json!({ "name": name, "kind": kind }))
        .collect();
    json!({
        "username": username,
        "kind": kind,
        "status": status.label(),
        "status_dot": format!("#{:06X}", status.dot_hex()),
        "saved": saved,
        "premium": data::has_premium_account(),
        "signed_in": kind.is_some(),
    })
    .to_string()
}

/// `Launcher.accountSwitch(name)` — activate a saved account.
pub fn account_switch(name: &str) -> String {
    ok_or(|| {
        data::switch_active_account(name)?;
        Ok(json!({ "ok": true, "username": name }).to_string())
    })
}

/// `Launcher.accountSignOut()` — back to "Not signed in".
pub fn account_sign_out() -> String {
    ok_or(|| {
        data::clear_active_session()?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.sessionRefresh()` — the top-bar "Update profile" action:
/// refresh the Microsoft token chain and re-save the session.
pub fn session_refresh() -> String {
    ok_or(|| {
        let session = auth::load_session()?;
        let refreshed = auth::refresh_session_blocking(&session.ms_refresh_token)?;
        let name = refreshed.username.clone();
        let uuid = refreshed.uuid.clone();
        auth::save_session(&refreshed)?;
        data::save_microsoft_session(
            &refreshed.username,
            &refreshed.mc_access_token,
            &refreshed.ms_refresh_token,
            &refreshed.uuid,
        )?;
        Ok(json!({ "ok": true, "username": name, "uuid": uuid }).to_string())
    })
}

/// `Launcher.authStartDeviceCode()` — request a device code; the user
/// finishes sign-in in the browser while the UI polls
/// [`auth_poll_device_code`].
pub fn auth_start_device_code() -> String {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => return err(e),
    };
    match rt.block_on(auth::request_device_code()) {
        Ok(res) => json!({
            "user_code": res.user_code,
            "verification_uri": res.verification_uri,
            "interval": res.interval,
            "expires_in": res.expires_in,
        })
        .to_string(),
        Err(e) => err(e),
    }
}

/// `Launcher.authPollDeviceCode(deviceCode)` — one poll cycle:
/// `{"state":"pending"}`, `{"state":"signed_in","username":…}` or
/// `{"state":"error","message":…}`. The Java side owns the retry clock.
pub fn auth_poll_device_code(device_code: &str) -> String {
    match auth::device_flow_sign_in_blocking(device_code) {
        Ok(auth::DeviceFlowStep::Pending) => json!({ "state": "pending" }).to_string(),
        Ok(auth::DeviceFlowStep::SignedIn { username, uuid }) => {
            json!({ "state": "signed_in", "username": username, "uuid": uuid }).to_string()
        }
        Err(e) => json!({ "state": "error", "message": e.to_string() }).to_string(),
    }
}

/// `Launcher.elybyLogin(user, pass, otp)` — authenticate against Ely.By
/// and save + activate the account.
pub fn elyby_login(user: &str, pass: &str, otp: &str) -> String {
    ok_or(|| {
        let session = launcher_core::elyby::authenticate_blocking(user, pass, otp)?;
        data::save_elyby_session(
            &session.name,
            &session.access_token,
            &session.client_token,
            &session.uuid,
        )?;
        data::switch_active_account(&session.name)?;
        Ok(json!({ "ok": true, "username": session.name }).to_string())
    })
}

/// `Launcher.offlineProfile(name)` — the premium-gated offline flow. The
/// gate itself is UI policy (desktop locks it the same way).
pub fn offline_profile(name: &str) -> String {
    ok_or(|| {
        let uuid = uuid::Uuid::new_v4().to_string();
        let session = auth::AuthSession {
            mc_access_token: String::new(),
            ms_refresh_token: String::new(),
            username: name.to_string(),
            uuid: uuid.clone(),
            expires_at: 0,
        };
        auth::save_session(&session)?;
        data::save_offline_session(name, &uuid)?;
        Ok(json!({ "ok": true, "username": name, "uuid": uuid }).to_string())
    })
}

/// `Launcher.instancesList()` — every Java instance on disk.
pub fn instances_list() -> String {
    serde_json::to_string(&instances::load_java_instances())
        .unwrap_or_else(|e| err(e))
}

/// `Launcher.instanceCreate(cfg)` — one `InstanceConfig` JSON in, a new
/// instance folder out.
pub fn instance_create(cfg_json: &str) -> String {
    ok_or(|| {
        let cfg: InstanceConfig = serde_json::from_str(cfg_json)?;
        let path = instances::create_java_instance(&cfg)?;
        Ok(json!({ "ok": true, "path": path.display().to_string() }).to_string())
    })
}

/// `Launcher.instancesImport(paths)` — import from other launchers; takes
/// a JSON array of folder paths.
pub fn instances_import(paths_json: &str) -> String {
    ok_or(|| {
        let paths: Vec<String> = serde_json::from_str(paths_json)?;
        let owned: Vec<std::path::PathBuf> = paths.into_iter().map(std::path::PathBuf::from).collect();
        let imported = instances::import_launcher_paths(&owned)?;
        Ok(json!({ "ok": true, "imported": imported.len() }).to_string())
    })
}

/// One `CatalogItem` as the JSON shape the Android cards consume.
fn item_json(item: &catalog::CatalogItem) -> Value {
    json!({
        "id": item.id,
        "source": item.source.label(),
        "kind": item.kind.label(),
        "title": item.title,
        "author": item.author,
        "description": item.description,
        "icon_url": item.icon_url,
        "downloads": item.downloads,
        "follows": item.follows,
        "categories": item.categories,
        "versions": item.versions,
        "url": item.url,
        "created_at": item.created_at,
        "updated_at": item.updated_at,
        "accent": item.accent,
    })
}

/// `Launcher.catalogState()` — what is cached, for the Discover header and
/// the "no cache yet" empty states.
pub fn catalog_state() -> String {
    let cache = catalog::load_cached();
    json!({
        "versions": cache.versions.len(),
        "modrinth_mods": cache.modrinth_mods.len(),
        "modrinth_modpacks": cache.modrinth_modpacks.len(),
        "curseforge_mods": cache.curseforge_mods.len(),
        "curseforge_modpacks": cache.curseforge_modpacks.len(),
        "loaders": !cache.loader_versions.is_empty(),
    })
    .to_string()
}

/// `Launcher.catalogVersions()` — the Mojang version manifest, cached.
pub fn catalog_versions() -> String {
    let cache = catalog::load_cached();
    let versions: Vec<Value> = cache
        .versions
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "kind": v.kind,
                "release_time": v.release_time,
            })
        })
        .collect();
    json!({ "versions": versions }).to_string()
}

/// `Launcher.catalogLoaders(loader, gameVersion)` — the loader-build
/// dropdown for the create-instance dialog.
pub fn catalog_loaders(loader: &str, game_version: &str) -> String {
    let cache = catalog::load_cached();
    json!({ "builds": cache.loader_versions.for_loader(loader, game_version) }).to_string()
}

/// `Launcher.catalogFetchAll()` — run the whole fetch job set (blocking,
/// minutes on a cold cache; the UI calls it on a worker thread).
pub fn catalog_fetch_all() -> String {
    let mut errors: Vec<String> = Vec::new();
    for job in catalog::FetchJob::ALL {
        if let Err(e) = catalog::run_job(job) {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        json!({ "ok": true }).to_string()
    } else {
        json!({ "ok": false, "errors": errors }).to_string()
    }
}

/// `Launcher.catalogSearch(query)` — the create-dialog search: the
/// top-16 matches across both sources and both kinds, plus the total.
pub fn catalog_search(query: &str) -> String {
    let cache = catalog::load_cached();
    let (top, total) = cache.search_all(query);
    let items: Vec<Value> = top.iter().map(item_json).collect();
    json!({ "items": items, "total": total }).to_string()
}

fn source_of(label: &str) -> catalog::CatalogSource {
    if label.eq_ignore_ascii_case("curseforge") {
        catalog::CatalogSource::CurseForge
    } else {
        catalog::CatalogSource::Modrinth
    }
}

fn kind_of(label: &str) -> catalog::CatalogKind {
    if label.eq_ignore_ascii_case("modpack") || label.eq_ignore_ascii_case("modpacks") {
        catalog::CatalogKind::Modpack
    } else {
        catalog::CatalogKind::Mod
    }
}

/// `Launcher.catalogItems(source, kind)` — one cached list for Discover.
pub fn catalog_items(source: &str, kind: &str) -> String {
    let cache = catalog::load_cached();
    let items: Vec<Value> = cache
        .items(source_of(source), kind_of(kind))
        .iter()
        .map(item_json)
        .collect();
    json!({ "items": items }).to_string()
}

/// `Launcher.catalogIconPath(url)` — the shared icon cache: a local PNG
/// path, downloading it first when missing (empty string on failure).
pub fn catalog_icon_path(url: &str) -> String {
    if let Some(path) = catalog::cached_icon_path_if_exists(url) {
        return json!({ "path": path.display().to_string() }).to_string();
    }
    match catalog::download_icon_blocking(url) {
        Ok(path) => json!({ "path": path.display().to_string() }).to_string(),
        Err(_) => json!({ "path": "" }).to_string(),
    }
}

/// `Launcher.clientJars()` — the downloaded client jars list.
pub fn client_jars() -> String {
    let jars: Vec<Value> = downloads::list_client_jars()
        .into_iter()
        .map(|(name, bytes)| json!({ "name": name, "bytes": bytes }))
        .collect();
    json!({ "jars": jars }).to_string()
}

/// `Launcher.clientJarDownload(version)` — fetch one client jar into the
/// maven layout (blocking).
pub fn client_jar_download(version: &str) -> String {
    match downloads::download_client_jar_blocking(version) {
        Ok(path) => json!({ "ok": true, "path": path.display().to_string() }).to_string(),
        Err(e) => err(e),
    }
}

/// `Launcher.clientJarDelete(name)`.
pub fn client_jar_delete(name: &str) -> String {
    ok_or(|| {
        let deleted = downloads::delete_client_jar(name)?;
        Ok(json!({ "ok": true, "deleted": deleted }).to_string())
    })
}

/// Recursive folder size in bytes, `None` when the folder is missing.
fn dir_size(path: &std::path::Path) -> Option<u64> {
    let mut stack = vec![path.to_path_buf()];
    let mut total: u64 = 0;
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// `Launcher.storageScan()` — the Settings ▸ Resources numbers: instances,
/// shared assets, catalog caches, and the launcher total.
pub fn storage_scan() -> String {
    let size = |p: Result<std::path::PathBuf, anyhow::Error>| {
        p.map(|d| dir_size(&d).unwrap_or(0)).unwrap_or(0)
    };
    let instances = size(config::java_instances_dir()) + size(config::rust_instances_dir());
    let assets = size(config::assets_dir());
    let catalog_bytes = size(config::html_dir()) + size(config::icons_cache_dir());
    let total = size(config::launcher_root());
    json!({
        "instances": instances,
        "assets": assets,
        "catalog": catalog_bytes,
        "total": total,
    })
    .to_string()
}

/// `Launcher.repairFolders()` — Settings ▸ Troubleshooting's rebuild.
pub fn repair_folders() -> String {
    ok_or(|| {
        config::ensure_layout()?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.javaRuntimeInfo()` — a mobile note: on Android the JVM is
/// provisioned by the mobile engine, not probed from PATH like desktop.
pub fn java_runtime_info() -> String {
    let data_dir = data::data_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let runtime = match deps::find_java_runtime() {
        Some(path) => match deps::probe_java_version(&path) {
            Some(v) => json!({
                "found": true,
                "path": path.display().to_string(),
                "version": v,
                "mobile_note": "Detected a java executable on this device.",
            })
            .to_string(),
            None => json!({
                "found": true,
                "path": path.display().to_string(),
                "version": "",
                "mobile_note": "The detected runtime did not report a version.",
            })
            .to_string(),
        },
        None => json!({
            "found": false,
            "path": "",
            "version": "",
            "mobile_note": "Android build — the mobile Java engine bundles the JVM when an instance runs.",
        })
        .to_string(),
    };
    let mut value: Value = serde_json::from_str(&runtime).unwrap_or_else(|_| json!({}));
    value["data_dir"] = json!(data_dir);
    value.to_string()
}

/// `Launcher.cacheClear(kind)` — Settings ▸ Resources: "icons" empties the
/// icon cache dir, "catalog" the catalog cache dir.
pub fn cache_clear(kind: &str) -> String {
    ok_or(|| {
        let dir = match kind {
            "icons" => config::icons_cache_dir(),
            _ => config::html_dir(),
        }?;
        if dir.exists() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                if entry.path().is_dir() {
                    std::fs::remove_dir_all(entry.path())?;
                } else {
                    std::fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(json!({ "ok": true }).to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One data dir per test process, tests serialized: `set_base_dir`
    /// wins only once (a process has one launcher home), so parallel
    /// per-test dirs would race. The lock + shared dir keep the stateful
    /// tests hermetic without flakes; read-only tests run against the
    /// same harmless empty home.
    fn with_test_data_dir<T>(f: impl FnOnce() -> T) -> T {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static DIR: std::sync::OnceLock<std::path::PathBuf> =
            std::sync::OnceLock::new();
        let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = DIR.get_or_init(|| {
            let d = std::env::temp_dir()
                .join(format!("folamc-jni-tests-{}", std::process::id()));
            data::set_base_dir(d.clone());
            d
        });
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        let out = f();
        let _ = std::fs::remove_dir_all(dir);
        out
    }

    #[test]
    fn version_info_is_json() {
        let v: Value = serde_json::from_str(&version_info()).unwrap();
        assert!(v["launcher"].as_str().is_some());
        assert!(v["engine"].as_str().is_some());
    }

    #[test]
    fn launcher_version_is_the_shared_version_rs_default() {
        // The bridge must show the desktop's number: ENV when set (release
        // builds), the shared src/version.rs DEFAULT_VERSION otherwise.
        let expected = std::env::var("FOLAMC_VERSION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| crate::version::DEFAULT_VERSION.to_string());
        assert_eq!(launcher_version(), expected);
    }

    #[test]
    fn accounts_state_is_json_with_defaults() {
        with_test_data_dir(|| {
            let state: Value = serde_json::from_str(&accounts_state()).unwrap();
            assert_eq!(state["status"], "Not signed in");
            assert_eq!(state["username"], Value::Null);
            assert_eq!(state["premium"], false);
        });
    }

    #[test]
    fn catalog_shapes_round_trip() {
        with_test_data_dir(|| {
            let state: Value = serde_json::from_str(&catalog_state()).unwrap();
            assert!(state["versions"].is_u64());
            let items: Value =
                serde_json::from_str(&catalog_items("modrinth", "modpack")).unwrap();
            assert!(items["items"].is_array());
            let search: Value = serde_json::from_str(&catalog_search("fabric")).unwrap();
            assert!(search["total"].is_u64());
        });
    }

    #[test]
    fn instances_list_is_an_array() {
        with_test_data_dir(|| {
            let raw = instances_list();
            let v: Value = serde_json::from_str(&raw).unwrap();
            assert!(v.is_array());
        });
    }

    #[test]
    fn settings_round_trip_through_the_bridge() {
        with_test_data_dir(|| {
            let raw = settings_get();
            let v: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(v["appearance"]["mode"], "dark");
            let applied: Value =
                serde_json::from_str(&settings_apply(&raw)).unwrap();
            assert_eq!(applied["ok"], true);
        });
    }
}
