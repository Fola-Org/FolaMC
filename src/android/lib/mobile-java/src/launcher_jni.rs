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

use std::sync::Mutex;

use launcher_core::auth;
use launcher_core::rust::release;
use launcher_core::config;
use launcher_core::data;
use launcher_core::deps;
use launcher_core::discord;
use launcher_core::downloads;
use launcher_core::java::assets;
use launcher_core::java::catalog;
use launcher_core::java::instances::{self, InstanceConfig};
use launcher_core::java::javamanager;
use launcher_core::java::layout;
use launcher_core::java::loaders;
use launcher_core::java::modinstall;
use launcher_core::java::modpack;
use launcher_core::update;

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
        // Discord Rich Presence boot parity (the desktop's app.rs):
        // apply the persisted switch + application ID, then publish the
        // first screen. On a device with no Discord desktop client the
        // worker just finds no IPC socket and retries quietly — the
        // settings flow behaves identically on both platforms.
        let stored = data::load_settings().unwrap_or_default();
        discord::configure(
            stored.advanced.discord_rich_presence,
            &stored.advanced.discord_client_id,
        );
        discord::set_activity(discord::Activity::login());
        // launcher.info — the desktop's report card, rewritten on every
        // startup (main.rs does the same right after ensure_layout): the
        // version + track + the device profile (the Android branch reads
        // the model out of /system/build.prop), so anything reading the
        // data folder — the installer wizard's installed-app report, the
        // Tests contract — sees the same file on both platforms.
        // Best-effort: a failed write skips the report, never the launch.
        // The CHANNEL leaf names the BUILD's channel (the desktop's
        // main.rs does the same): a Beta build reports "beta" whether or
        // not the updater's Get-Beta switch is on — the switch only picks
        // which channel the launcher CHECKS, not what it is.
        let build_is_beta = crate::version::is_beta();
        let _ = launcher_core::launcher_info::write(
            &launcher_version(),
            crate::version::verid(),
            build_is_beta,
        );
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
/// compile-time bake of the workflow's Version String first, then the
/// `FOLAMC_VERSION` environment variable when set, otherwise the
/// in-source `DEFAULT_VERSION` ("0.1.0_05a"). No ENV needed on Android.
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

/// `Launcher.settingsApply(json)` — persist a full settings document,
/// then apply the live side effects the desktop's settings view does.
pub fn settings_apply(raw: &str) -> String {
    ok_or(|| {
        let settings: launcher_core::data::LauncherSettings = serde_json::from_str(raw)?;
        data::save_settings(&settings)?;
        // Discord Rich Presence live parity (the desktop's Advanced
        // features switches): the enable flip turns the worker on/off
        // right away and a custom application ID reconnects with the
        // new handshake. Pure no-ops without a Discord IPC endpoint.
        discord::set_enabled(settings.advanced.discord_rich_presence);
        discord::set_client_id(&settings.advanced.discord_client_id);
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.accountsState()` — the top-bar chip + the settings account
/// manager in one call.
pub fn accounts_state() -> String {
    // username/kind serialize as plain strings, never JSON null: the
    // org.json build on some devices hands `null` through optString as
    // the literal text "null", which rendered as "Continue as null" on
    // the login screen. Absent = "" (the Java side also guards).
    let username = data::active_username().unwrap_or_default();
    let kind = data::active_account_kind().unwrap_or("");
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
        // The Ely.By gate: the Microsoft-gated sign-in locks read this
        // flag (Ely.By behaves like offline until a Microsoft account
        // is signed in).
        "microsoft": data::has_microsoft_account(),
        "signed_in": kind != "",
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
/// and save + activate the account. Microsoft-gated, like the desktop:
/// without a saved Microsoft account Ely.By behaves like offline (no
/// online login) — the desktop and Android dialogs lock the form behind
/// this same rule, and this is the enforcement behind those locks.
pub fn elyby_login(user: &str, pass: &str, otp: &str) -> String {
    ok_or(|| {
        if !data::has_microsoft_account() {
            anyhow::bail!(
                "Ely.By sign-in is locked — sign in with a Microsoft account first."
            );
        }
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
    let cleaned: String = label
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match cleaned.as_str() {
        "modpack" | "modpacks" => catalog::CatalogKind::Modpack,
        "shader" | "shaders" | "shaderpack" | "shaderpacks" => catalog::CatalogKind::Shader,
        "resourcepack" | "resourcepacks" => catalog::CatalogKind::ResourcePack,
        _ => catalog::CatalogKind::Mod,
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

/// `Launcher.catalogDominantIconColor(url)` — the desktop's Discover
/// card seed: the cached icon's dominant color (colorful pixels only,
/// 16³ buckets over a 24px thumbnail). Answers {"hex": "#RRGGBB"} or
/// an empty object when the icon is missing or undecodable.
pub fn catalog_dominant_icon_color(url: &str) -> String {
    let Some(path) = catalog::cached_icon_path_if_exists(url) else {
        return json!({}).to_string();
    };
    match catalog::dominant_icon_color(&path) {
        Some(color) => json!({ "hex": format!("#{color:06X}") }).to_string(),
        None => json!({}).to_string(),
    }
}

/// `Launcher.javaHomeWarning()` — the desktop Home rule: the warning
/// card shows while no Java is found (detect_any_java, a managed
/// JavaManager install, or an installed engine bundle all count as
/// found on Android).
pub fn java_home_warning() -> String {
    let detected = javamanager::detect_any_java().is_some()
        || javamanager::load_downloaded()
            .map(|list| !list.java.installed.is_empty())
            .unwrap_or(false);
    let bundles = serde_json::from_str::<Value>(&crate::launcher_jni::engine_bundles())
        .ok()
        .and_then(|v| {
            v["bundles"].as_array().map(|list| {
                list.iter().any(|b| b["installed"].as_bool().unwrap_or(false))
            })
        })
        .unwrap_or(false);
    json!({ "show": !(detected || bundles) }).to_string()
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

// ---------------------------------------------------------------------------
// Instances tab — tiles, folder groups and the persisted layout
// (desktop parity with `preparing.rs`'s tab, nightly-1/3)
// ---------------------------------------------------------------------------

/// Guard a `rel`/`name` path piece: no parent hops, no separators, non-empty.
fn valid_piece(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
}

fn rel_is_valid(rel: &str) -> bool {
    rel.split('/').all(valid_piece)
}

fn instances_base() -> anyhow::Result<std::path::PathBuf> {
    let base = config::java_instances_dir()?;
    std::fs::create_dir_all(&base)?;
    Ok(base)
}

/// One instance tile: the folder address (`rel`), the group folder it sits
/// in (None = the bottom "No group" section, serialized as "" — some
/// org.json builds hand a JSON null through optString as the literal text
/// "null", which painted a group heading literally named "null") and the
/// instance config.
fn tile_json(rel: &str, group: Option<&str>, cfg: &InstanceConfig) -> Value {
    json!({
        "rel": rel,
        "group": group.unwrap_or(""),
        "cfg": serde_json::to_value(cfg).unwrap_or(Value::Null),
    })
}

/// `Launcher.instancesListTiles()` — every Java instance tile, the exact
/// scan the desktop Instances tab does: top-level instance folders plus
/// every group folder's children (`rel` = `<group>/<slug>` or `<slug>`),
/// newest first.
pub fn instances_list_tiles() -> String {
    let mut tiles: Vec<Value> = Vec::new();
    if let Ok(base) = instances_base() {
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if path.join("instance.json").is_file() {
                    if let Ok(cfg) =
                        serde_json::from_str::<InstanceConfig>(&std::fs::read_to_string(
                            path.join("instance.json"),
                        )
                        .unwrap_or_default())
                    {
                        tiles.push(tile_json(&name, None, &cfg));
                    }
                    continue;
                }
                // A group folder: every child with an instance.json is a tile.
                if let Ok(children) = std::fs::read_dir(&path) {
                    for child in children.flatten() {
                        let cpath = child.path();
                        if !cpath.is_dir() || !cpath.join("instance.json").is_file() {
                            continue;
                        }
                        let cname = child.file_name().to_string_lossy().to_string();
                        if let Ok(cfg) = serde_json::from_str::<InstanceConfig>(
                            &std::fs::read_to_string(cpath.join("instance.json"))
                                .unwrap_or_default(),
                        ) {
                            tiles.push(tile_json(
                                &format!("{name}/{cname}"),
                                Some(&name),
                                &cfg,
                            ));
                        }
                    }
                }
            }
        }
    }
    // Newest first, the desktop's tile order before the layout re-orders.
    // Ties (same-second created_at) break on the rel, so the order is
    // deterministic — the layout file re-orders the tiles afterwards.
    tiles.sort_by(|a, b| {
        let created = |v: &Value| {
            v["cfg"]["created_at"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        };
        created(b)
            .cmp(&created(a))
            .then_with(|| a["rel"].as_str().unwrap_or("").cmp(b["rel"].as_str().unwrap_or("")))
    });
    json!({ "tiles": tiles }).to_string()
}

/// `Launcher.layoutGet()` — the whole `instances-layout.json` document
/// (groups with collapse state, tile order, slug → group membership).
pub fn layout_get() -> String {
    serde_json::to_string(&layout::load()).unwrap_or_else(|e| err(e))
}

fn save_layout(l: &layout::InstanceLayout) -> anyhow::Result<()> {
    layout::save(l)
}

/// `Launcher.groupCreate(name)` — a group folder on disk + the persisted
/// order entry. Empty / `..` / separator / duplicate names are rejected.
pub fn group_create(name: &str) -> String {
    ok_or(|| {
        let name = name.trim();
        anyhow::ensure!(valid_piece(name), "invalid group name");
        let base = instances_base()?;
        let dir = base.join(name);
        anyhow::ensure!(!dir.exists(), "Group {name} already exists");
        std::fs::create_dir_all(&dir)?;
        let mut lay = layout::load();
        layout::add_group_named(&mut lay, name);
        save_layout(&lay)?;
        Ok(json!({ "ok": true, "notice": format!("Group {name} created") }).to_string())
    })
}

/// `Launcher.groupDelete(name)` — the group's instances move to the root
/// ("No group"), the empty folder goes away, the layout entry with it.
pub fn group_delete(name: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(valid_piece(name), "invalid group name");
        let base = instances_base()?;
        let dir = base.join(name);
        anyhow::ensure!(dir.is_dir(), "no such group: {name}");
        anyhow::ensure!(
            !dir.join("instance.json").is_file(),
            "{name} is an instance, not a group"
        );
        if let Ok(children) = std::fs::read_dir(&dir) {
            for child in children.flatten() {
                let child_name = child.file_name().to_string_lossy().to_string();
                let target = base.join(&child_name);
                if !target.exists() {
                    let _ = std::fs::rename(child.path(), target);
                }
            }
        }
        std::fs::remove_dir(&dir)?;
        let mut lay = layout::load();
        layout::delete_group_by_name(&mut lay, name);
        save_layout(&lay)?;
        Ok(json!({ "ok": true, "notice": format!("Group {name} deleted — its tiles moved to No group") }).to_string())
    })
}

/// `Launcher.groupToggleCollapse(name)` — collapse/expand in the layout.
pub fn group_toggle_collapse(name: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(valid_piece(name), "invalid group name");
        let mut lay = layout::load();
        layout::toggle_group_by_name(&mut lay, name);
        save_layout(&lay)?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.groupReorder(namesJson)` — the persisted group order becomes
/// exactly `names` (the touch Move up / Move down equivalent).
pub fn group_reorder(names_json: &str) -> String {
    ok_or(|| {
        let names: Vec<String> = serde_json::from_str(names_json)?;
        anyhow::ensure!(names.iter().all(|n| valid_piece(n)), "invalid group name");
        let mut lay = layout::load();
        layout::set_group_order_by_name(&mut lay, &names);
        save_layout(&lay)?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.tileMoveToGroup(rel, groupJson)` — move an instance folder
/// into a group folder (or back to the root). The desktop's rules: a
/// collision refuses with its notice text, the source group folder stays
/// (an empty group is legal).
pub fn tile_move_to_group(rel: &str, group_json: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let group: Option<String> = if group_json.trim().is_empty()
            || group_json.trim() == "null"
        {
            None
        } else {
            Some(serde_json::from_str::<String>(group_json)?.trim().to_string())
        };
        if let Some(g) = &group {
            anyhow::ensure!(valid_piece(g), "invalid group name");
        }
        let base = instances_base()?;
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let from = base.join(rel);
        let to = match &group {
            Some(g) => base.join(g).join(&name),
            None => base.join(&name),
        };
        anyhow::ensure!(from.is_dir(), "no such instance: {rel}");
        anyhow::ensure!(
            from != to && !to.exists(),
            "{name} already exists in {}",
            group.clone().unwrap_or_else(|| "No group".into())
        );
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&from, &to)?;
        let notice = match &group {
            Some(g) => format!("Moved {name} into {g}"),
            None => format!("Moved {name} to No group"),
        };
        Ok(json!({ "ok": true, "notice": notice }).to_string())
    })
}

/// `Launcher.tileDelete(rel)` — remove the instance folder entirely.
pub fn tile_delete(rel: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let base = instances_base()?;
        let dir = base.join(rel);
        anyhow::ensure!(dir.is_dir(), "no such instance: {rel}");
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        std::fs::remove_dir_all(&dir)?;
        Ok(json!({ "ok": true, "notice": format!("Deleted {name}") }).to_string())
    })
}

/// `Launcher.tileMoveBefore(slug, target)` — the auto-snap tile reorder
/// (the layout's display order, persisted).
pub fn tile_move_before(slug: &str, target: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(valid_piece(slug) && valid_piece(target), "invalid slug");
        let mut lay = layout::load();
        layout::move_before(&mut lay, slug, target);
        save_layout(&lay)?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.instanceCreateInGroup(cfgJson, groupJson)` — create the
/// instance inside an optional group folder; answers the `rel` address
/// every other shim keys on.
pub fn instance_create_in_group(cfg_json: &str, group_json: &str) -> String {
    ok_or(|| {
        let cfg: InstanceConfig = serde_json::from_str(cfg_json)?;
        let group: Option<String> = if group_json.trim().is_empty()
            || group_json.trim() == "null"
        {
            None
        } else {
            Some(serde_json::from_str::<String>(group_json)?.trim().to_string())
        };
        if let Some(g) = &group {
            anyhow::ensure!(valid_piece(g), "invalid group name");
        }
        let rel = instances::create_java_instance_in_group(&cfg, group.as_deref())?;
        Ok(json!({ "ok": true, "rel": rel }).to_string())
    })
}

// ---------------------------------------------------------------------------
// Preparing — the create/prepare pipelines and the Java picker
// (desktop parity with `preparing.rs`'s dialog set, nightly-1)
// ---------------------------------------------------------------------------

/// One preparing step as the dialog renders it.
#[derive(Clone)]
struct StepSnapshot {
    label: String,
    /// "pending" | "running" | "done" | "failed"
    state: String,
    fraction: f32,
}

/// The preparing dialog's whole state, polled by the UI while the OS
/// thread runs the pipeline (the desktop's `PreparingState` + tick loop).
#[derive(Clone)]
struct PrepareSnapshot {
    rel: String,
    /// "vanilla" | "modded"
    flow: String,
    game_version: String,
    loader_version: String,
    running: bool,
    done: bool,
    error: Option<String>,
    steps: Vec<StepSnapshot>,
    /// Vanilla progress handle (`flow == "vanilla"`).
    vanilla: Option<assets::ProgressHandle>,
    /// Loader progress handle (`flow == "modded"`).
    loader: Option<loaders::LoaderProgress>,
}

static PREPARE: std::sync::Mutex<Option<PrepareSnapshot>> =
    std::sync::Mutex::new(None);

fn step(label: &str, state: &str, fraction: f32) -> StepSnapshot {
    StepSnapshot {
        label: label.to_string(),
        state: state.to_string(),
        fraction,
    }
}

/// The step list the desktop's `PreparingState::reset` seeds.
fn seed_steps(
    flow: &str,
    game_version: &str,
    loader_version: &str,
) -> Vec<StepSnapshot> {
    let lv = if loader_version.is_empty() {
        "latest".to_string()
    } else {
        loader_version.to_string()
    };
    if flow == "vanilla" {
        vec![
            step(&format!("Download Minecraft {game_version} jar"), "running", 0.0),
            step("Download the Minecraft index", "pending", 0.0),
            step("Download assets into objects", "pending", 0.0),
        ]
    } else {
        vec![
            step(&format!("Check the Minecraft {game_version} jar"), "pending", 0.0),
            step(&format!("Check the Minecraft {game_version} index"), "pending", 0.0),
            step(&format!("Download {} {lv} jar", flow), "running", 0.0),
        ]
    }
}

/// Read the progress handles into the step list — the desktop's
/// `sync_steps` logic, run inside the status getter (no ticker thread).
fn sync_prepare_steps(snap: &mut PrepareSnapshot) {
    match snap.flow.as_str() {
        "vanilla" => {
            let Some(handle) = &snap.vanilla else { return };
            let s = handle.snapshot();
            if !s.jar_done {
                return;
            }
            snap.steps[0].state = "done".into();
            snap.steps[1].state = if s.index_done { "done".into() } else { "running".into() };
            snap.steps[1].fraction = 0.5;
            let frac = if s.objects_total == 0 {
                if s.index_done { 1.0 } else { 0.0 }
            } else {
                (s.objects_done as f32 / s.objects_total as f32).clamp(0.0, 1.0)
            };
            if s.index_done && frac >= 1.0 {
                snap.steps[2].state = "done".into();
                snap.steps[2].fraction = 1.0;
            } else if s.index_done {
                snap.steps[2].state = "running".into();
                snap.steps[2].fraction = frac;
            } else {
                snap.steps[2].state = "pending".into();
            }
        }
        _ => {
            let Some(progress) = &snap.loader else { return };
            let (done, total) = progress.snapshot();
            if total == 0 {
                return;
            }
            let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
            snap.steps[0].state = "done".into();
            snap.steps[1].state = "done".into();
            if frac >= 1.0 {
                snap.steps[2].state = "done".into();
                snap.steps[2].fraction = 1.0;
            } else {
                snap.steps[2].state = "running".into();
                snap.steps[2].fraction = frac;
            }
        }
    }
}

fn prepare_status_locked(mut snap: PrepareSnapshot) -> Value {
    if snap.running {
        sync_prepare_steps(&mut snap);
    }
    let steps: Vec<Value> = snap
        .steps
        .iter()
        .map(|s| json!({ "label": s.label, "state": s.state, "fraction": s.fraction }))
        .collect();
    json!({
        "rel": snap.rel,
        "flow": snap.flow,
        "game_version": snap.game_version,
        "loader_version": snap.loader_version,
        "running": snap.running,
        "done": snap.done,
        "error": snap.error,
        "steps": steps,
    })
}

/// The background half of the prepare flow — the desktop's
/// `start_vanilla_prepare` / `start_modded_prepare` pipelines verbatim,
/// minus the GPUI executor (an OS thread runs it; the UI polls
/// [`prepare_status`]).
fn run_prepare(
    rel: String,
    loader: loaders::LoaderKind,
    loader_version: String,
    game_version: String,
) {
    let is_vanilla = loader == loaders::LoaderKind::Vanilla;
    let flow = if is_vanilla {
        "vanilla".to_string()
    } else {
        loader.label().to_string()
    };
    let vanilla_handle = assets::ProgressHandle::new();
    let loader_progress = loaders::LoaderProgress::new();
    {
        let mut guard = PREPARE.lock().unwrap_or_else(|p| p.into_inner());
        *guard = Some(PrepareSnapshot {
            rel: rel.clone(),
            flow,
            game_version: game_version.clone(),
            loader_version: loader_version.clone(),
            running: true,
            done: false,
            error: None,
            steps: seed_steps(
                if is_vanilla { "vanilla" } else { loader.label() },
                &game_version,
                &loader_version,
            ),
            vanilla: is_vanilla.then(|| vanilla_handle.clone()),
            loader: (!is_vanilla).then(|| loader_progress.clone()),
        });
    }
    std::thread::spawn(move || {
        // The desktop's start_vanilla_prepare / start_modded_prepare
        // pipelines, minus the GPUI executor.
        let result: anyhow::Result<Option<std::path::PathBuf>> = if is_vanilla {
            assets::prepare_vanilla_blocking(&game_version, true, &vanilla_handle)
                .map(|report| Some(report.jar_path))
        } else {
            (|| -> anyhow::Result<Option<std::path::PathBuf>> {
                // The desktop's start_modded_prepare order, verbatim:
                // client jar (streaming fractions into the same handle
                // the dialog polls) → the version's own libraries →
                // the asset index → the loader.
                if assets::needs_client_jar(&game_version) {
                    downloads::download_client_jar_blocking_with(
                        &game_version,
                        Some(&vanilla_handle),
                    )
                    .map_err(|e| anyhow::anyhow!(e))?;
                } else {
                    vanilla_handle.set_jar_done();
                }
                // The version's own libraries (launchwrapper + LWJGL
                // era, guava/brigadier era) — launch-critical but
                // best-effort like the desktop: offline, the launch
                // continues with whatever is on disk and the game's own
                // error says what is missing. Without this step a
                // modded instance boots without guava/authlib/brigadier
                // and dies in NoClassDefFoundError — 1:1 with the
                // desktop's pipeline means the shared assets/download
                // tree is populated here too (the launch classpath
                // picks every jar under it up, Maven-style).
                if let Err(e) = downloads::download_libraries_blocking(&game_version) {
                    // no tracing logger on this side; the failure is
                    // non-fatal exactly like the desktop's warn.
                    let _ = e;
                }
                vanilla_handle.set_libs_done();
                if assets::needs_index(&game_version) {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    rt.block_on(assets::download_index(&game_version))?;
                    vanilla_handle.set_index_done();
                } else {
                    vanilla_handle.set_index_done();
                }
                loaders::install_loader_blocking(
                    loader,
                    &loader_version,
                    &game_version,
                    &loader_progress,
                )?;
                Ok(None)
            })()
        };
        let mut guard = PREPARE.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(snap) = guard.as_mut() {
            snap.running = false;
            snap.done = true;
            match result {
                Ok(_jar) => {
                    for s in snap.steps.iter_mut() {
                        s.state = "done".into();
                        s.fraction = 1.0;
                    }
                    let _ = instances::update_instance_by_rel(&rel, |cfg| {
                        cfg.prepared = true;
                        cfg.processors_pending =
                            !is_vanilla && loader.defers_processors();
                    });
                }
                Err(e) => {
                    snap.error = Some(e.to_string());
                }
            }
        }
    });
}

/// `Launcher.instancePrepareStart(rel, loader, loaderVersion, gameVersion)`
/// — kick off the prepare pipeline on a worker thread; the UI polls
/// [`prepare_status`].
pub fn instance_prepare_start(
    rel: &str,
    loader: &str,
    loader_version: &str,
    game_version: &str,
) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        anyhow::ensure!(!game_version.is_empty(), "no game version");
        let kind = loaders::LoaderKind::from_label(loader);
        let rel = rel.to_string();
        let lv = loader_version.to_string();
        let gv = game_version.to_string();
        run_prepare(rel, kind, lv, gv);
        Ok(json!({ "ok": true, "started": true }).to_string())
    })
}

/// `Launcher.prepareStatus()` — the dialog's polled snapshot.
pub fn prepare_status() -> String {
    let guard = PREPARE.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "running": false, "done": false, "steps": [] }).to_string(),
        Some(snap) => prepare_status_locked(snap.clone()).to_string(),
    }
}

// ---------------------------------------------------------------------------
// Java picker + JavaManager (desktop parity, nightly-1)
// ---------------------------------------------------------------------------

/// The java-install progress the picker polls (desktop
/// `pick_java_provider`'s fraction pair).
struct JavaInstallSnapshot {
    provider: String,
    version: String,
    running: bool,
    done: u64,
    total: u64,
    result: Option<Value>,
    error: Option<String>,
}

static JAVA_INSTALL: std::sync::Mutex<Option<JavaInstallSnapshot>> =
    std::sync::Mutex::new(None);

fn offer_json(provider: &str, version: &str, entry: &javamanager::JavaSourceEntry) -> Value {
    json!({
        "provider": provider,
        "version": version,
        "size_mib": entry.size,
    })
}

/// The offer per provider for a game that needs Java `wanted` — the
/// desktop picker's preselection.
fn recommended_offers(sources: &javamanager::JavaSources, wanted: Option<u32>) -> Vec<Value> {
    javamanager::PROVIDERS
        .iter()
        .filter_map(|provider| {
            javamanager::preferred_offer(sources, provider, wanted)
                .map(|(version, entry)| offer_json(provider, version, entry))
        })
        .collect()
}

/// Every offer, by provider then Java major.
fn all_offers(sources: &javamanager::JavaSources) -> Vec<Value> {
    javamanager::PROVIDERS
        .iter()
        .flat_map(|provider| {
            let mut offers: Vec<_> = sources
                .java
                .source
                .get(*provider)
                .into_iter()
                .flatten()
                .collect();
            offers.sort_by_key(|(_, entry)| javamanager::java_major(&entry.version));
            offers
                .into_iter()
                .map(|(version, entry)| offer_json(provider, version, entry))
        })
        .collect()
}

/// `Launcher.javaPickerCheck(rel, gameVersion)` — whether the "Do you want
/// to install java" dialog should show (the desktop's
/// `open_java_picker_with_version` gate: an installed Java covering the
/// wanted major hides it).
pub fn java_picker_check(rel: &str, game_version: &str) -> String {
    let wanted_major = catalog::java_major_for_version(game_version)
        .or_else(|| javamanager::java_major(game_version).map(|m| m as u32))
        .or(Some(17));
    let covered = wanted_major
        .and_then(javamanager::find_installed_with_major)
        .is_some();
    json!({
        "rel": rel,
        "game_version": game_version,
        "wanted_major": wanted_major,
        "recommended": recommended_offers(
            &javamanager::load_sources().unwrap_or_default(),
            wanted_major,
        ),
        "show": !covered,
    })
    .to_string()
}

/// `Launcher.javaSourcesGet()` — the cached provider offers + staleness.
pub fn java_sources_get() -> String {
    let sources = javamanager::load_sources().unwrap_or_default();
    json!({
        "stale": javamanager::sources_stale(),
        "providers": javamanager::PROVIDERS,
        "offers": all_offers(&sources),
    })
    .to_string()
}

/// `Launcher.javaSourcesRefresh()` — re-fetch the provider offers
/// (blocking; the UI calls it on a worker thread).
pub fn java_sources_refresh() -> String {
    ok_or(|| {
        let sources = javamanager::refresh_sources_blocking()?;
        Ok(json!({
            "stale": javamanager::sources_stale(),
            "providers": javamanager::PROVIDERS,
            "offers": all_offers(&sources),
        })
        .to_string())
    })
}

/// `Launcher.javaDownloaded()` — the JavaManager installs (Settings ▸ Java
/// installation): provider, version, size, exe path.
pub fn java_downloaded() -> String {
    let installed = javamanager::load_downloaded().unwrap_or_default();
    let mut javas: Vec<Value> = Vec::new();
    for (provider, versions) in &installed.java.installed {
        for (version, entry) in versions {
            let exe = javamanager::installed_java_exe(provider, version)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            javas.push(json!({
                "provider": provider,
                "version": version,
                "size_mib": entry.size,
                "location": entry.location,
                "exe": exe,
            }));
        }
    }
    json!({ "javas": javas }).to_string()
}

/// `Launcher.javaInstallStart(provider, version)` — install one offer on a
/// worker thread with progress; the UI polls [`java_install_status`].
pub fn java_install_start(provider: &str, version: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(
            javamanager::PROVIDERS.contains(&provider),
            "unknown provider: {provider}"
        );
        let sources = javamanager::load_sources()?;
        let (version, entry) = sources
            .java
            .source
            .get(provider)
            .and_then(|m| m.get_key_value(version))
            .map(|(k, v)| (k.clone(), v.clone()))
            .ok_or_else(|| {
                anyhow::anyhow!("no {provider} Java {version} in the cached sources")
            })?;
        {
            let mut guard = JAVA_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            anyhow::ensure!(
                !guard.as_ref().is_some_and(|s| s.running),
                "another Java is still installing"
            );
            *guard = Some(JavaInstallSnapshot {
                provider: provider.to_string(),
                version: version.clone(),
                running: true,
                done: 0,
                total: 0,
                result: None,
                error: None,
            });
        }
        let link = entry.download_link.clone();
        let provider = provider.to_string();
        std::thread::spawn(move || {
            let out = javamanager::install_with_progress(&provider, &version, &link, {
                |done, total| {
                    let mut guard = JAVA_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(s) = guard.as_mut() {
                        s.done = done;
                        s.total = total;
                    }
                }
            });
            let mut guard = JAVA_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(s) = guard.as_mut() {
                s.running = false;
                match out {
                    Ok(entry) => {
                        s.result = Some(json!({
                            "version": entry.version,
                            "exe": javamanager::installed_java_exe(&provider, &entry.version)
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        }));
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
            }
        });
        Ok(json!({ "ok": true, "started": true }).to_string())
    })
}

/// `Launcher.javaInstallStatus()` — the picker's polled install state.
pub fn java_install_status() -> String {
    let guard = JAVA_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "running": false }).to_string(),
        Some(s) => {
            let fraction = if s.total == 0 {
                0.0
            } else {
                (s.done as f32 / s.total as f32).clamp(0.0, 1.0)
            };
            json!({
                "running": s.running,
                "provider": s.provider,
                "version": s.version,
                "fraction": fraction,
                "done": s.done,
                "total": s.total,
                "result": s.result,
                "error": s.error,
            })
            .to_string()
        }
    }
}

/// `Launcher.instanceSetJava(rel, pathJson)` — record (or clear, `null`)
/// the managed Java the instance runs on.
pub fn instance_set_java(rel: &str, path_json: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let path: Option<String> = if path_json.trim().is_empty()
            || path_json.trim() == "null"
        {
            None
        } else {
            Some(serde_json::from_str::<String>(path_json)?)
        };
        instances::update_instance_by_rel(rel, |cfg| {
            cfg.java_path = path.clone();
        })?;
        Ok(json!({ "ok": true }).to_string())
    })
}

/// `Launcher.javaUninstall(provider, version)` — drop a managed install.
pub fn java_uninstall(provider: &str, version: &str) -> String {
    ok_or(|| {
        let removed = javamanager::uninstall(provider, version)?;
        Ok(json!({ "ok": true, "removed": removed }).to_string())
    })
}

// ---------------------------------------------------------------------------
// Instance details — content tabs, import, console tail (desktop parity
// with `details.rs`, nightly-5)
// ---------------------------------------------------------------------------

/// The instance's `minecraft/` folder, or None when it does not exist yet.
fn instance_mc_dir(rel: &str) -> Option<std::path::PathBuf> {
    let dir = instances_base().ok()?.join(rel).join("minecraft");
    dir.is_dir().then_some(dir)
}

/// One listed content entry (desktop `ContentEntry`).
fn entry_json(name: &str, is_dir: bool, bytes: u64, category: &str) -> Value {
    json!({ "name": name, "is_dir": is_dir, "bytes": bytes, "category": category })
}

/// Every direct child of `dir` (files + folders), name-sorted — the
/// desktop's `scan_dir`. A missing folder lists nothing.
fn scan_dir(dir: &std::path::Path, category: &str) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = entries
        .flatten()
        .map(|entry| {
            let meta = entry.metadata().ok();
            entry_json(
                &entry.file_name().to_string_lossy(),
                meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                meta.as_ref().map(|m| m.len()).unwrap_or(0),
                category,
            )
        })
        .collect();
    out.sort_by_key(|e| e["name"].as_str().unwrap_or_default().to_lowercase());
    out
}

/// The on-disk folder a category lists.
fn category_dir(mc: &std::path::Path, category: &str) -> Option<std::path::PathBuf> {
    let sub = match category {
        "mods" => "mods",
        "resourcepacks" => "resourcepacks",
        "shaderpacks" => "shaderpacks",
        "world" => "saves",
        "screenshots" => "screenshots",
        _ => return None,
    };
    Some(mc.join(sub))
}

/// `Launcher.instanceDetails(rel)` — the §7 scans: direct children per
/// category, the vanilla Content overview merged (mods + datapacks +
/// resourcepacks + shaderpacks + saves, the desktop's
/// `scan_content_overview`), and the Console tail of this instance's own
/// `minecraft/logs/latest.log` (newest first, the desktop's 160 lines).
pub fn instance_details(rel: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let mc = instance_mc_dir(rel);
        let scan = |key: &str, label: &str| -> Vec<Value> {
            mc.as_deref()
                .and_then(|mc| category_dir(mc, key))
                .map(|dir| scan_dir(&dir, label))
                .unwrap_or_default()
        };
        let mut content: Vec<Value> = Vec::new();
        if let Some(mc) = &mc {
            for (sub, label) in [
                ("mods", "Mod"),
                ("datapacks", "Datapack"),
                ("resourcepacks", "Resource pack"),
                ("shaderpacks", "Shader pack"),
                ("saves", "World"),
            ] {
                content.extend(scan_dir(&mc.join(sub), label));
            }
            content.sort_by_key(|e| e["name"].as_str().unwrap_or_default().to_lowercase());
        }
        let console: Value = mc
            .as_deref()
            .and_then(|mc| {
                let log = mc.join("logs").join("latest.log");
                let meta = std::fs::metadata(&log).ok()?;
                let raw = std::fs::read_to_string(&log).ok()?;
                let lines: Vec<String> = raw
                    .lines()
                    .rev()
                    .take(160)
                    .map(str::to_string)
                    .collect();
                Some(json!({
                    "file": "latest.log",
                    "lines": lines,
                    "bytes": meta.len(),
                }))
            })
            .unwrap_or(Value::Null);
        Ok(json!({
            "mc_exists": mc.is_some(),
            "mods": scan("mods", "Mod"),
            "resourcepacks": scan("resourcepacks", "Resource pack"),
            "shaderpacks": scan("shaderpacks", "Shader pack"),
            "world": scan("world", "World"),
            "screenshots": scan("screenshots", "Screenshot"),
            "content": content,
            "console": console,
        })
        .to_string())
    })
}

/// The import routing of the desktop's `import_paths_blocking`: where a
/// picked path lands per category (`.jar` → mods, `.zip` → resourcepacks,
/// folders → saves; Content routes by what was picked).
fn import_dest(mc: &std::path::Path, category: &str, path: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    Ok(match category {
        "world" => mc.join("saves"),
        "mods" => mc.join("mods"),
        "resourcepacks" => mc.join("resourcepacks"),
        "shaderpacks" => mc.join("shaderpacks"),
        "content" => {
            if path.is_dir() {
                mc.join("saves")
            } else {
                match path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_lowercase())
                    .as_deref()
                {
                    Some("jar") => mc.join("mods"),
                    Some("zip") => mc.join("resourcepacks"),
                    _ => mc.join("resourcepacks"),
                }
            }
        }
        _ => anyhow::bail!("this category does not support adding content"),
    })
}

fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// `Launcher.instanceImportContent(rel, category, pathsJson)` — copy the
/// picked paths into the instance's category folders, never overwriting
/// ("name (2).ext", "name (3)"…, the desktop's rule). Blocking: the UI
/// calls it on a worker thread.
pub fn instance_import_content(rel: &str, category: &str, paths_json: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let paths: Vec<String> = serde_json::from_str(paths_json)?;
        anyhow::ensure!(
            !matches!(category, "screenshots" | "console"),
            "this category does not support adding content"
        );
        let mc = instance_mc_dir(rel)
            .unwrap_or_else(|| instances_base().unwrap().join(rel).join("minecraft"));
        let mut count = 0usize;
        for raw in &paths {
            let path = std::path::PathBuf::from(raw);
            anyhow::ensure!(path.exists(), "picked path is gone: {raw}");
            let dest_dir = import_dest(&mc, category, &path)?;
            std::fs::create_dir_all(&dest_dir)?;
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "content".into());
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string());
            let ext = path
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()));
            let mut target = dest_dir.join(&file_name);
            // The plan §8 rule: "name (2).ext", "name (3)"… (note the
            // desktop's code starts its counter at (1); this bridge
            // follows the plan text instead).
            let mut n = 2u32;
            while target.exists() {
                let name = match (&stem, &ext) {
                    (Some(stem), Some(ext)) => format!("{stem} ({n}){ext}"),
                    _ => format!("{file_name} ({n})"),
                };
                target = dest_dir.join(name);
                n += 1;
            }
            if path.is_dir() {
                copy_dir_recursive(&path, &target)?;
            } else {
                std::fs::copy(&path, &target)?;
            }
            count += 1;
        }
        Ok(json!({ "ok": true, "imported": count }).to_string())
    })
}

/// `Launcher.instanceDeleteEntry(rel, category, name)` — remove one listed
/// entry (file or folder) under the category's folder, traversal-guarded.
pub fn instance_delete_entry(rel: &str, category: &str, name: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        anyhow::ensure!(valid_piece(name), "invalid entry name");
        let mc = instance_mc_dir(rel).ok_or_else(|| anyhow::anyhow!("no minecraft folder"))?;
        let dir = category_dir(&mc, category)
            .ok_or_else(|| anyhow::anyhow!("this category is view-only"))?;
        let target = dir.join(name);
        anyhow::ensure!(
            target.is_file() || target.is_dir(),
            "no such entry: {name}"
        );
        if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else {
            std::fs::remove_file(&target)?;
        }
        // The desktop's details.rs rule: a deleted Mods entry also drops
        // its provider origin row, so the update check forgets the mod
        // (best effort — the delete itself already succeeded).
        if category.eq_ignore_ascii_case("mods") {
            let _ = modinstall::remove_origin_blocking(&instances_base()?.join(rel), name);
        }
        Ok(json!({ "ok": true, "notice": format!("Deleted {name}") }).to_string())
    })
}


// ---------------------------------------------------------------------------
// Game launch + the engine's runtime bundles (the Play flow)
// ---------------------------------------------------------------------------

/// The device ABI the engine provisions for — the .so's own target
/// triple (the tests default to the dominant arm64).
pub fn device_abi() -> launcher_core::java::engine::AndroidAbi {
    #[cfg(target_arch = "aarch64")]
    {
        launcher_core::java::engine::AndroidAbi::Aarch64
    }
    #[cfg(target_arch = "arm")]
    {
        launcher_core::java::engine::AndroidAbi::Armv7
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
    {
        launcher_core::java::engine::AndroidAbi::Aarch64
    }
}

/// `Launcher.gameLaunch(rel)` — the Play flow (see `game.rs`): resolve
/// the instance, the account and the engine content, then run the JVM.
pub fn game_launch(rel: &str) -> String {
    crate::game::game_launch(rel, device_abi(), 0)
}

/// `Launcher.gameStatus()` — the polled session snapshot.
pub fn game_status() -> String {
    crate::game::game_status()
}

/// `Launcher.gameLogTail(lines)` — the session console's tail.
pub fn game_log_tail(lines: i32) -> String {
    let lines = if lines <= 0 { 160 } else { lines as usize };
    crate::game::game_log_tail(lines)
}

/// `Launcher.gameStop()` — ask the running game to halt.
pub fn game_stop() -> String {
    crate::game::game_stop()
}

/// `Launcher.gameSetSurface(handle)` — hand the game activity's
/// ANativeWindow to the engine (the graphics bridge consumes it; it is
/// parked here until that phase lands).
pub fn game_set_surface(handle: usize) -> String {
    crate::game::game_set_surface(handle)
}

/// The shell's pointer actions as `Launcher.gameSendMotion` numbers
/// them (GameInput.DOWN … CANCEL).
fn pointer_motion(action: i32) -> Option<folamc_glbridge::input::Motion> {
    use folamc_glbridge::input::Motion;
    match action {
        0 => Some(Motion::Down),
        1 => Some(Motion::Move),
        2 => Some(Motion::Up),
        3 => Some(Motion::Tick),
        4 => Some(Motion::Cancel),
        _ => None,
    }
}

/// `Launcher.gameSendMotion(action, pointer, x, y, nowMs)` — one touch
/// or mouse event on the game surface, in surface pixels. Answers the
/// number of game events the gesture produced.
pub fn game_send_motion(action: i32, pointer: i32, x: f32, y: f32, now_ms: i64) -> String {
    let count = match pointer_motion(action) {
        Some(motion) => folamc_glbridge::host::shell_motion(motion, pointer.max(0) as u32, x, y, now_ms.max(0) as u64),
        None => 0,
    };
    json!({ "ok": true, "queued": count }).to_string()
}

/// `Launcher.gameSendKey(keycode, scancode, action, metaState)` — a key
/// event as Android reports it (action 0 down, 1 up, 2 repeat).
pub fn game_send_key(keycode: i32, scancode: i32, action: i32, meta_state: i32) -> String {
    let delivered = folamc_glbridge::host::shell_key(keycode, scancode, action, meta_state);
    json!({ "ok": true, "delivered": delivered }).to_string()
}

/// `Launcher.gameSendChar(codepoint)` — a typed character (an IME commit
/// or a key's own character).
pub fn game_send_char(codepoint: i32) -> String {
    if let Some(character) = char::from_u32(codepoint as u32) {
        folamc_glbridge::host::shell_char(character as u32);
    }
    json!({ "ok": true }).to_string()
}

/// `Launcher.gameSendHover(x, y)` — a mouse pointer moved over the surface.
pub fn game_send_hover(x: f32, y: f32) -> String {
    folamc_glbridge::host::shell_hover(x, y);
    json!({ "ok": true }).to_string()
}

/// `Launcher.gameSendScroll(dx, dy)` — a mouse wheel, in units.
pub fn game_send_scroll(dx: f32, dy: f32) -> String {
    folamc_glbridge::host::shell_wheel(dx, dy);
    json!({ "ok": true }).to_string()
}

/// `Launcher.gameSendMouseButton(button, action)` — a real mouse button
/// (GLFW numbering: 0 left, 1 right, 2 middle; action 1 press, 0 release).
pub fn game_send_mouse_button(button: i32, action: i32) -> String {
    folamc_glbridge::host::shell_mouse_button(button, action);
    json!({ "ok": true }).to_string()
}

/// `Launcher.gameResizeInput(width, height)` — the surface's pixel size
/// changed; the gesture rules and the cursor stay in proportion.
pub fn game_resize_input(width: i32, height: i32) -> String {
    folamc_glbridge::host::shell_resize(width, height);
    json!({ "ok": true }).to_string()
}

/// `Launcher.gameInputState()` — `{grabbed, window, error}`: whether the
/// game holds the mouse, whether the host has a window, and the host's
/// last EGL diagnostic ("" when none).
pub fn game_input_state() -> String {
    json!({
        "grabbed": folamc_glbridge::host::shell_grabbed(),
        "window": folamc_glbridge::host::shell_has_window(),
        "error": folamc_glbridge::host::shell_last_error(),
    })
    .to_string()
}

// ---------------------------------------------------------------------------
// The Rust engine (Horizon) on Android
// ---------------------------------------------------------------------------

/// The application id of the Android engine build (the dialog's
/// `ENGINE_PACKAGE`); the build on the engine channel must use it.
pub const RUST_ENGINE_PACKAGE: &str = "org.fola.horizon";

/// One download in flight or finished, polled by the dialog.
#[derive(Clone)]
struct RustInstall {
    version: String,
    running: bool,
    done: u64,
    total: u64,
    error: Option<String>,
}

static RUST_INSTALL: Mutex<Option<RustInstall>> = Mutex::new(None);

/// `Launcher.rustEngineState()` — installed build, newest build on the
/// channel, and where it comes from.
pub fn rust_engine_state() -> String {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let installed_version = release::installed_engines()
        .ok()
        .and_then(|engines| engines.first().map(|engine| engine.version.clone()))
        .unwrap_or_default();
    let listed = release::list_engine_releases(&cancel);
    let error = listed.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
    let latest = listed.unwrap_or_default().into_iter().max_by_key(|r| r.published_at.clone());
    json!({
        "installed_version": installed_version,
        "latest": latest.map(|r| json!({ "version": r.version, "date": r.date, "size": r.size })),
        "source": release::ANDROID_REPOSITORY,
        "package": RUST_ENGINE_PACKAGE,
        "error": error,
    })
    .to_string()
}

/// `Launcher.rustEngineInstallStart(version)` — download, verify and
/// file the build on a worker thread; the dialog polls the progress.
pub fn rust_engine_install_start(version: &str) -> String {
    {
        let mut guard = RUST_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
        if guard.as_ref().is_some_and(|s| s.running) {
            return json!({ "error": "a download is already running" }).to_string();
        }
        *guard = Some(RustInstall {
            version: version.to_string(),
            running: true,
            done: 0,
            total: 0,
            error: None,
        });
    }
    let wanted = version.to_string();
    std::thread::Builder::new()
        .name("folamc-rust-engine".into())
        .spawn(move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let result = release::list_engine_releases(&cancel)
                .and_then(|releases| {
                    releases
                        .into_iter()
                        .find(|r| r.version == wanted)
                        .ok_or_else(|| anyhow::anyhow!("the channel has no build named {wanted:?}"))
                })
                .and_then(|release| {
                    release::install_engine(
                        &release,
                        &|done, total| {
                            let mut guard = RUST_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
                            if let Some(snapshot) = guard.as_mut() {
                                snapshot.done = done;
                                snapshot.total = total;
                            }
                        },
                        &cancel,
                    )
                });
            let mut guard = RUST_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            *guard = Some(RustInstall {
                version: wanted,
                running: false,
                done: guard.as_ref().map(|s| s.done).unwrap_or(0),
                total: guard.as_ref().map(|s| s.total).unwrap_or(0),
                error: result.as_ref().err().map(|e| e.to_string()),
            });
        })
        .ok()
        .map(|_| json!({ "ok": true }).to_string())
        .unwrap_or_else(|| json!({ "error": "cannot start the download thread" }).to_string())
}

/// `Launcher.rustEngineInstallStatus()` — the download's polled state.
pub fn rust_engine_install_status() -> String {
    let guard = RUST_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "version": "", "running": false, "done": 0, "total": 0, "error": null }).to_string(),
        Some(snapshot) => json!({
            "version": snapshot.version,
            "running": snapshot.running,
            "done": snapshot.done,
            "total": snapshot.total,
            "error": snapshot.error,
        })
        .to_string(),
    }
}

/// `Launcher.rustEngineApk(version)` — the verified APK of an installed
/// build, in the app's private folder.
pub fn rust_engine_apk(version: &str) -> String {
    match release::installed_engine(version) {
        Ok(Some(engine)) => match engine.android_apk() {
            Some(apk) => json!({ "apk": apk.to_string_lossy() }).to_string(),
            None => json!({ "error": format!("build {version} is not a whole Android build") }).to_string(),
        },
        Ok(None) => json!({ "error": format!("build {version} is not installed") }).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

/// `Launcher.engineBundles()` — Settings ▸ Java's Android runtime list.
pub fn engine_bundles() -> String {
    crate::game::engine_bundles(device_abi())
}

/// `Launcher.engineInstallStart(id)` — install one runtime.
pub fn engine_install_start(id: &str) -> String {
    crate::game::engine_install_start(id, device_abi())
}

/// `Launcher.engineInstallStatus()` — the install progress poll.
pub fn engine_install_status() -> String {
    crate::game::engine_install_status()
}

/// `Launcher.engineUninstall(id)` — remove one runtime.
pub fn engine_uninstall(id: &str) -> String {
    ok_or(|| {
        let removed = launcher_core::java::engine::uninstall_jre(id)?;
        Ok(json!({
            "ok": true,
            "removed": removed,
            "bundles": serde_json::from_str::<Value>(&engine_bundles())
                .ok()
                .map(|v| v["bundles"].clone())
                .unwrap_or_else(|| json!([])),
        })
        .to_string())
    })
}

// ---------------------------------------------------------------------------
// Mod page, installs, updates, export, the launcher updater and live
// search — the desktop's modpage.rs / modpack.rs / update.rs flows,
// each behind the same JSON envelope.
// ---------------------------------------------------------------------------

/// "modrinth" / "curseforge" (any case) onto the catalog source.
fn parse_source(label: &str) -> anyhow::Result<catalog::CatalogSource> {
    match label.trim().to_ascii_lowercase().as_str() {
        "modrinth" => Ok(catalog::CatalogSource::Modrinth),
        "curseforge" => Ok(catalog::CatalogSource::CurseForge),
        other => anyhow::bail!("unknown source {other:?}"),
    }
}

/// "mod" / "modpack" / "shader" / "resourcepack" onto the catalog kind.
fn parse_kind(label: &str) -> anyhow::Result<catalog::CatalogKind> {
    match label.trim().to_ascii_lowercase().as_str() {
        "mod" => Ok(catalog::CatalogKind::Mod),
        "modpack" => Ok(catalog::CatalogKind::Modpack),
        "shader" => Ok(catalog::CatalogKind::Shader),
        "resourcepack" => Ok(catalog::CatalogKind::ResourcePack),
        other => anyhow::bail!("unknown kind {other:?}"),
    }
}

/// A JSON array of strings onto `Vec<String>` (missing → empty).
fn string_array(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|list| {
            list.iter()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// One `ModFile` in the shape the Android mod page consumes (the same
/// fields the desktop's pickers read).
fn mod_file_json(file: &modinstall::ModFile) -> Value {
    json!({
        "label": file.label,
        "filename": file.filename,
        "url": file.url,
        "size": file.size,
        "game_versions": file.game_versions,
        "loaders": file.loaders,
        "date_published": file.date_published,
        "downloads": file.downloads,
    })
}

/// The mod page's picked file, sent back over the bridge unchanged.
fn mod_file_from_json(v: &Value) -> anyhow::Result<modinstall::ModFile> {
    let label = v["label"].as_str().unwrap_or_default().to_string();
    let filename = v["filename"].as_str().unwrap_or_default().to_string();
    let url = v["url"].as_str().unwrap_or_default().to_string();
    anyhow::ensure!(!filename.is_empty(), "the picked file has no name");
    anyhow::ensure!(!url.is_empty(), "the picked file has no url");
    Ok(modinstall::ModFile {
        label,
        filename,
        url,
        size: v["size"].as_u64().unwrap_or(0),
        game_versions: string_array(&v["game_versions"]),
        loaders: string_array(&v["loaders"]),
        date_published: v["date_published"].as_str().unwrap_or_default().to_string(),
        downloads: v["downloads"].as_u64().unwrap_or(0),
    })
}

/// The instance's config, read straight off its `instance.json` (the
/// desktop's `open_instance.cfg`).
fn instance_cfg_of(rel: &str) -> anyhow::Result<InstanceConfig> {
    let path = config::java_instances_dir()?.join(rel).join("instance.json");
    let raw = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&raw)?)
}

/// `Launcher.modFiles(source, projectId)` — the mod page's pickers: a
/// project's installable files plus the distinct game versions and
/// loaders they cover (the desktop's `fetch_mod_files_blocking`).
pub fn mod_files(source: &str, project_id: &str) -> String {
    ok_or(|| {
        let src = parse_source(source)?;
        let files = modinstall::fetch_mod_files_blocking(src, project_id)
            .map_err(|e| anyhow::anyhow!(e))?;
        Ok(json!({
            "files": files.files.iter().map(mod_file_json).collect::<Vec<_>>(),
            "game_versions": files.game_versions,
            "loaders": files.loaders,
        })
        .to_string())
    })
}

/// `Launcher.modInstall(rel, kind, fileJson, originJson)` — the desktop's
/// Install step: download the picked file into the instance's category
/// folder and record its provider origin (what the update check reads).
pub fn mod_install(rel: &str, kind: &str, file_json: &str, origin_json: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let kind = parse_kind(kind)?;
        let file = mod_file_from_json(&serde_json::from_str::<Value>(file_json)?)?;
        let origin: modinstall::InstalledOrigin = serde_json::from_str(origin_json)?;
        let dest = modinstall::download_mod_into_instance_blocking(&instances_base()?.join(rel), kind, &file)?;
        let _ = modinstall::record_origin_blocking(&instances_base()?.join(rel), &file.filename, &origin);
        Ok(json!({ "ok": true, "path": dest }).to_string())
    })
}

/// `Launcher.modUpdatesCheck(rel)` — the instance update check: every
/// installed file with a recorded origin is re-fetched from its provider
/// and the newest file the instance can still run is compared by label.
/// Blocking (one provider round-trip per tracked mod) — worker thread.
pub fn mod_updates_check(rel: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let cfg = instance_cfg_of(rel)?;
        let mut updates = Vec::new();
        for (filename, origin) in modinstall::load_origins_blocking(&instances_base()?.join(rel)) {
            let source = match origin.source.as_str() {
                "curseforge" => catalog::CatalogSource::CurseForge,
                _ => catalog::CatalogSource::Modrinth,
            };
            let Ok(files) = modinstall::fetch_mod_files_blocking(source, &origin.project_id)
            else {
                continue;
            };
            // The newest file the instance can still run.
            let newest = files
                .matching(&cfg.game_version, &cfg.loader)
                .into_iter()
                .next()
                .cloned();
            if let Some(file) = newest {
                if file.label != origin.label {
                    updates.push(json!({
                        "filename": filename,
                        "current": origin.label,
                        "file": mod_file_json(&file),
                        "source": origin.source,
                        "project_id": origin.project_id,
                    }));
                }
            }
        }
        Ok(json!({ "ok": true, "updates": updates }).to_string())
    })
}

/// `Launcher.modUpdateApply(rel, filename)` — apply one pending update:
/// re-download the newest matching file over the old one and refresh
/// its origin row.
pub fn mod_update_apply(rel: &str, filename: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        anyhow::ensure!(!filename.is_empty(), "no file selected");
        let cfg = instance_cfg_of(rel)?;
        let origin = modinstall::load_origins_blocking(&instances_base()?.join(rel))
            .into_iter()
            .find(|(name, _)| name == filename)
            .map(|(_, origin)| origin)
            .ok_or_else(|| anyhow::anyhow!("{filename} has no recorded origin"))?;
        let source = match origin.source.as_str() {
            "curseforge" => catalog::CatalogSource::CurseForge,
            _ => catalog::CatalogSource::Modrinth,
        };
        let files = modinstall::fetch_mod_files_blocking(source, &origin.project_id)
            .map_err(|e| anyhow::anyhow!(e))?;
        let newest = files
            .matching(&cfg.game_version, &cfg.loader)
            .into_iter()
            .next()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no newer file for this instance"))?;
        modinstall::download_mod_into_instance_blocking(&instances_base()?.join(rel), catalog::CatalogKind::Mod, &newest)?;
        let recorded = modinstall::InstalledOrigin {
            source: origin.source,
            project_id: origin.project_id,
            label: newest.label.clone(),
            game_version: cfg.game_version.clone(),
            loader: cfg.loader.clone(),
        };
        modinstall::record_origin_blocking(&instances_base()?.join(rel), &filename, &recorded)?;
        Ok(json!({ "ok": true, "label": newest.label }).to_string())
    })
}

/// The export format from its label OR file extension ("MRPACK" /
/// ".mrpack" / "mrpack" all mean the same thing).
fn parse_format(label: &str) -> anyhow::Result<modpack::ModpackFormat> {
    let cleaned = label
        .trim()
        .trim_start_matches('.')
        .to_ascii_uppercase();
    match cleaned.as_str() {
        "MRPACK" => Ok(modpack::ModpackFormat::Mrpack),
        "FMCPACK" => Ok(modpack::ModpackFormat::FmcPack),
        "ZIP" => Ok(modpack::ModpackFormat::Zip),
        "FMCZIP" => Ok(modpack::ModpackFormat::FmcZip),
        other => anyhow::bail!("unknown export format {other:?}"),
    }
}

/// An export section from its label ("Mods", "Worlds", …).
fn parse_section(label: &str) -> Option<modpack::ExportSection> {
    match label.trim() {
        "Mods" => Some(modpack::ExportSection::Mods),
        "Config" => Some(modpack::ExportSection::Config),
        "Resource packs" => Some(modpack::ExportSection::ResourcePacks),
        "Shader packs" => Some(modpack::ExportSection::ShaderPacks),
        "Worlds" => Some(modpack::ExportSection::Saves),
        "Screenshots" => Some(modpack::ExportSection::Screenshots),
        _ => None,
    }
}

/// `Launcher.instanceExport(rel, format, sectionsJson, destPath)` — the
/// "Export Instance" flow: pack the picked sections into `destPath` in
/// the picked format (the desktop's `export_modpack_blocking`). The
/// Java side owns the file picker (SAF); this only writes the file.
pub fn instance_export(rel: &str, format: &str, sections_json: &str, dest: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let format = parse_format(format)?;
        let sections: Vec<modpack::ExportSection> = serde_json::from_str::<Value>(sections_json)?
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().and_then(parse_section))
                    .collect()
            })
            .unwrap_or_default();
        anyhow::ensure!(
            !sections.is_empty(),
            "pick at least one content section"
        );
        anyhow::ensure!(!dest.trim().is_empty(), "no destination picked");
        let cfg = instance_cfg_of(rel)?;
        let dir = config::java_instances_dir()?.join(rel);
        let dest_path = std::path::PathBuf::from(dest.trim());
        let report = modpack::export_modpack_blocking(&dir, &cfg, &dest_path, format, &sections)?;
        let bytes = std::fs::metadata(&report.path).map(|m| m.len()).unwrap_or(0);
        Ok(json!({
            "ok": true,
            "path": report.path,
            "bytes": bytes,
            "warning": report.unlinked_warning(),
        })
        .to_string())
    })
}

/// The desktop's "last check" stamp format — local time, minute
/// precision, exactly what Settings ▸ Update shows.
fn chrono_now_local() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

/// The desktop's `update_channel()` rule: the BUILD's own channel is the
/// floor (a Beta build reads the Beta channel whatever the switch says —
/// its verid only means anything on the Beta line), and the "Get Beta
/// Release" switch (`updater.beta_channel` in settings.json) opts a
/// Release build into Beta. The channel is the repo: Release reads
/// FolaAssets, Beta reads FolaAssets-BETA.
fn update_channel() -> update::UpdateChannel {
    if crate::version::is_beta()
        || data::load_settings()
            .map(|s| s.updater.beta_channel)
            .unwrap_or(false)
    {
        update::UpdateChannel::Beta
    } else {
        update::UpdateChannel::Release
    }
}

/// The desktop's resolve chain (the installer wizard and the live
/// contract test): one of the release's OWN assets, matched to this
/// platform (`folamc-android-armv7.apk` / `folamc-android-arm.apk`).
/// `None` when the release ships none — callers decide whether that is
/// fatal.
fn resolve_artifact(release: &update::UpdateRelease) -> Option<String> {
    update::artifact_for(release)
}

/// `Launcher.launcherUpdateCheck()` — the Settings ▸ Update check, the
/// exact rule the desktop runs: fetch the release page of the channel's
/// OWN repo (Release → FolaAssets, Beta → FolaAssets-BETA — full
/// releases only on both), compare the newest tag id against this
/// build's, remember the check in settings.json. On Android an update
/// means installing the newer APK.
pub fn launcher_update_check() -> String {
    ok_or(|| {
        let channel = update_channel();
        let index = update::fetch_index_blocking(channel)?;
        let latest = index.latest();
        // Same-channel only: Release ids and Beta ids are separate
        // sequences, so a check across channels (a Release build asking
        // the Beta line) never reports outdated — installing across
        // channels is the beta switch's flow, not an update.
        let outdated = crate::version::is_beta() == channel.is_beta()
            && index.is_outdated(crate::version::verid());
        // GitHub dates the release itself — the check needs no second
        // request for the date.
        let date = latest
            .and_then(|r| r.date_added.clone())
            .unwrap_or_default();
        // Remember the check like the desktop's settings view does.
        if let Ok(mut settings) = data::load_settings() {
            settings.updater.last_check =
                Some(chrono_now_local());
            settings.updater.known_latest = latest.map(|r| r.version.clone());
            settings.updater.known_latest_verid = latest.map(|r| r.verid);
            settings.updater.known_release_date = Some(date.clone()).filter(|d| !d.is_empty());
            let _ = data::save_settings(&settings);
        }
        // Best-effort, like the desktop's check: the artifact is the
        // updater's job to resolve — a release with no Android asset
        // just leaves the field null instead of failing the check.
        let artifact = latest.and_then(resolve_artifact);
        Ok(json!({
            "ok": true,
            "current": launcher_version(),
            "current_verid": crate::version::verid(),
            "channel": channel.key(),
            "latest": latest.map(|r| r.version.clone()),
            "latest_verid": latest.map(|r| r.verid),
            "outdated": outdated,
            "artifact": artifact,
            "release_date": date,
        })
        .to_string())
    })
}

/// `Launcher.launcherUpdateDownload()` — the "Download update" step:
/// fetch this platform's artifact from the channel's own repo
/// (FolaAssets on Release, FolaAssets-BETA on Beta) into the launcher's
/// `update/` folder (the shared `download_update_blocking`, exactly the
/// desktop's destination) and answer `{path, name, bytes}` — the Java
/// side then streams it into the user-picked SAF destination.
pub fn launcher_update_download() -> String {
    ok_or(|| {
        // The same channel rule as the check — the desktop installs
        // from the releases the beta switch picked.
        let channel = update_channel();
        let index = update::fetch_index_blocking(channel)?;
        let latest = index
            .latest()
            .ok_or_else(|| anyhow::anyhow!("the release page publishes no versions yet"))?;
        // The desktop's resolve chain: one of the release's own assets
        // (folamc-android-armv7.apk / folamc-android-arm.apk).
        let artifact = resolve_artifact(latest)
            .ok_or_else(|| anyhow::anyhow!("this release ships no Android asset"))?;
        let dest = update::download_update_blocking(&artifact, &|_, _| {})?;
        Ok(json!({
            "ok": true,
            "path": dest,
            "name": latest.version,
            "bytes": std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0),
        })
        .to_string())
    })
}

/// `Launcher.searchLive(source, kind, query)` — the live provider search
/// (the Discover tab's fallback when the cache is empty or stale), the
/// desktop's `search_live_blocking` with the same card shape as
/// `catalogItems`.
pub fn search_live(source: &str, kind: &str, query: &str) -> String {
    ok_or(|| {
        let src = parse_source(source)?;
        let kind = parse_kind(kind)?;
        let result = catalog::search_live_blocking(src, kind, query, 40)
            .map_err(|e| anyhow::anyhow!(e))?;
        Ok(json!({
            "items": result.items.iter().map(item_json).collect::<Vec<_>>(),
            "total": result.total,
        })
        .to_string())
    })
}

// ---------------------------------------------------------------------------
// The `<instancename>.json` launch profile (the visual profile editor)
// ---------------------------------------------------------------------------

/// `Launcher.profileGet(rel)` — the instance's launch profile, creating
/// the launcher-computed defaults first when the file does not exist
/// (the desktop editor's `load_or_init_profile`).
pub fn profile_get(rel: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let dir = config::java_instances_dir()?.join(rel);
        let cfg = instance_cfg_of(rel)?;
        let profile = launcher_core::java::launch::load_or_init_profile(&dir, &cfg)?;
        Ok(json!({
            "ok": true,
            "profile": serde_json::to_value(&profile)?,
            "loader": profile.loader_label(&cfg),
            "loader_version": profile.loader_version(&cfg),
        })
        .to_string())
    })
}

/// `Launcher.profileSave(rel, profileJson)` — the editor's Save: write
/// the trimmed profile, then mirror NAME + ICON + MODLOADER into
/// `instance.json` so the tile, the header and the prepare flows follow
/// (the desktop's `submit_profile_editor` background half, exactly).
pub fn profile_save(rel: &str, profile_json: &str) -> String {
    ok_or(|| {
        anyhow::ensure!(rel_is_valid(rel), "invalid instance path {rel:?}");
        let parsed: launcher_core::java::launch::LaunchProfile =
            serde_json::from_str(profile_json)?;
        let profile = parsed.trimmed();
        anyhow::ensure!(
            !profile.name.is_empty(),
            "The instance needs a name."
        );
        anyhow::ensure!(
            !profile.client_jar_file.is_empty(),
            "CLIENT_JAR_FILE is required — the game needs its client jar."
        );
        let dir = config::java_instances_dir()?.join(rel);
        launcher_core::java::launch::save_profile(&dir, &profile)?;
        instances::update_instance_by_rel(rel, |cfg| {
            cfg.name = profile.name.clone();
            if let Some(loader) = profile.modloader.as_deref() {
                cfg.loader = loader.to_string();
            } else {
                cfg.loader = "Vanilla".to_string();
            }
            cfg.loader_version = profile
                .modloader_version
                .clone()
                .unwrap_or_else(|| "Stable".to_string());
            match launcher_core::java::launch::resolve_icon(&profile.icon) {
                launcher_core::java::launch::IconRef::Preset { symbol, bg } => {
                    cfg.icon_symbol = Some(symbol.to_string());
                    cfg.icon_bg = Some(format!("#{bg:06X}"));
                    cfg.icon_image = None;
                }
                launcher_core::java::launch::IconRef::File(path) => {
                    cfg.icon_image = Some(path.to_string_lossy().to_string());
                }
            }
        })?;
        Ok(json!({ "ok": true }).to_string())
    })
}


// ---------------------------------------------------------------------------
// Modpack import (desktop parity: pick → inspect → destination → install)
// ---------------------------------------------------------------------------

/// The desktop's create-dialog fallbacks for the game version line.
const FALLBACK_GAME_VERSIONS: [&str; 8] =
    ["26.4", "26.3", "26.2", "26.1", "1.21.4", "1.21.3", "1.21.1", "1.20.1"];

/// The install job the Android dialog polls (desktop `ModpackJob`).
struct ModpackInstallSnapshot {
    running: bool,
    stage: String,
    done: usize,
    total: usize,
    rel: String,
    name: String,
    game_version: String,
    loader: String,
    loader_version: String,
    report: Option<Value>,
    error: Option<String>,
}

static MODPACK_INSTALL: std::sync::Mutex<Option<ModpackInstallSnapshot>> =
    std::sync::Mutex::new(None);

fn modpack_install_status_locked(snap: &ModpackInstallSnapshot) -> Value {
    json!({
        "running": snap.running,
        "stage": snap.stage,
        "done": snap.done,
        "total": snap.total,
        "fraction": if snap.total > 0 {
            snap.done as f64 / snap.total as f64
        } else if snap.report.is_some() { 1.0 } else { 0.0 },
        "rel": snap.rel,
        "name": snap.name,
        "game_version": snap.game_version,
        "loader": snap.loader,
        "loader_version": snap.loader_version,
        "report": snap.report,
        "error": snap.error,
    })
}

/// `Launcher.modpackInspect(path)` — the desktop's
/// `create_instance_from_modpack` inspect half: which format, what
/// manifest (mrpack/fmcpack) or bundled instance marker, and the
/// name/game-version/loader chain the create flow derives from them.
pub fn modpack_inspect(path: &str) -> String {
    ok_or(|| {
        let path = path.trim();
        anyhow::ensure!(!path.is_empty(), "no modpack path");
        let info = modpack::inspect_modpack_blocking(std::path::Path::new(path))?;
        let manifest = info.manifest.as_ref();
        let marker = info.instance_cfg.as_ref();
        let file_name = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Modpack")
            .to_string();
        let name = manifest
            .filter(|m| !m.name.is_empty())
            .map(|m| m.name.clone())
            .or_else(|| marker.map(|c| c.name.clone()))
            .unwrap_or(file_name);
        let game_version = manifest
            .filter(|m| !m.game_version.is_empty())
            .map(|m| m.game_version.clone())
            .or_else(|| marker.map(|c| c.game_version.clone()))
            .unwrap_or_else(|| FALLBACK_GAME_VERSIONS[0].to_string());
        let loader = manifest
            .filter(|m| m.loader != "Vanilla" && !m.loader.is_empty())
            .map(|m| m.loader.clone())
            .or_else(|| {
                marker
                    .map(|c| c.loader.clone())
                    .filter(|l| l != "Modpack" && !l.is_empty())
            })
            .unwrap_or_else(|| "Vanilla".to_string());
        let loader_version = manifest
            .filter(|m| !m.loader_version.is_empty())
            .map(|m| m.loader_version.clone())
            .or_else(|| {
                marker
                    .map(|c| c.loader_version.clone())
                    .filter(|v| v != "Stable" && !v.is_empty())
            })
            .unwrap_or_default();
        let downloads = manifest.map(|m| m.downloads.len()).unwrap_or(0);
        Ok(json!({
            "ok": true,
            "format": info.format.label(),
            "bundles_jars": info.format.bundles_jars(),
            "name": name,
            "game_version": game_version,
            "loader": loader,
            "loader_version": loader_version,
            "downloads": downloads,
            "entries": info.entries.len(),
            "path": path,
        })
        .to_string())
    })
}

/// `Launcher.modpackInstallStart(cfgJson, groupJson, path)` — the desktop
/// `submit_destination` + `start_modpack_install` pair: create the
/// instance (in the picked group), then run inspect + extract + manifest
/// downloads on a worker thread; the dialog polls
/// [`modpack_install_status`].
pub fn modpack_install_start(cfg_json: &str, group_json: &str, path: &str) -> String {
    ok_or(|| {
        let path = path.trim().to_string();
        anyhow::ensure!(!path.is_empty(), "no modpack path");

        // The create half: the exact create_instance_in_group rule.
        let cfg: instances::InstanceConfig = serde_json::from_str(cfg_json)?;
        let group: Option<String> = if group_json.trim().is_empty()
            || group_json.trim() == "null"
        {
            None
        } else {
            Some(serde_json::from_str::<String>(group_json)?.trim().to_string())
        };
        if let Some(g) = &group {
            anyhow::ensure!(valid_piece(g), "invalid group name");
        }
        let rel = instances::create_java_instance_in_group(&cfg, group.as_deref())?;

        {
            let mut guard = MODPACK_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            *guard = Some(ModpackInstallSnapshot {
                running: true,
                stage: "Reading the pack…".to_string(),
                done: 0,
                total: 1,
                rel: rel.clone(),
                name: cfg.name.clone(),
                game_version: cfg.game_version.clone(),
                loader: cfg.loader.clone(),
                loader_version: cfg.loader_version.clone(),
                report: None,
                error: None,
            });
        }

        let rel_for_thread = rel.clone();
        std::thread::spawn(move || {
            // Phase 1: inspect (which format, what manifest).
            let inspected = modpack::inspect_modpack_blocking(std::path::Path::new(&path));
            let info = match inspected {
                Ok(info) => info,
                Err(e) => {
                    let mut guard =
                        MODPACK_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
                    *guard = Some(ModpackInstallSnapshot {
                        running: false,
                        stage: "Could not read the pack".to_string(),
                        done: 0,
                        total: 1,
                        rel: rel_for_thread,
                        name: String::new(),
                        game_version: String::new(),
                        loader: String::new(),
                        loader_version: String::new(),
                        report: None,
                        error: Some(format!("{e:#}")),
                    });
                    return;
                }
            };
            {
                let mut guard = MODPACK_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(snap) = guard.as_mut() {
                    snap.stage = "Extracting the pack…".to_string();
                }
            }
            // Phase 2: install into the instance (extract + downloads)
            // with the shared progress counters the poll reads.
            let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let total = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(1));
            let instance_dir = config::java_instances_dir()
                .map(|base| base.join(&rel_for_thread))
                .map_err(|e| e.to_string());
            let install_result = match instance_dir {
                Err(e) => Err(anyhow::anyhow!(e)),
                Ok(dir) => {
                    let done_sink = std::sync::Arc::clone(&done);
                    let total_sink = std::sync::Arc::clone(&total);
                    modpack::install_modpack_blocking(&dir, &info, &move |finished, of| {
                        done_sink.store(finished, std::sync::atomic::Ordering::Relaxed);
                        total_sink.store(of, std::sync::atomic::Ordering::Relaxed);
                    })
                }
            };
            let mut guard = MODPACK_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            let current = guard.take();
            let mut snap = current.unwrap_or(ModpackInstallSnapshot {
                running: false,
                stage: String::new(),
                done: 0,
                total: 1,
                rel: rel_for_thread,
                name: String::new(),
                game_version: String::new(),
                loader: String::new(),
                loader_version: String::new(),
                report: None,
                error: None,
            });
            snap.running = false;
            match install_result {
                Ok(report) => {
                    snap.stage = "Modpack content installed".to_string();
                    snap.done = snap.total;
                    snap.report = Some(json!({
                        "extracted": report.extracted,
                        "downloaded": report.downloaded,
                        "skipped_no_url": report.skipped_no_url,
                        "warnings": report.warnings,
                    }));
                }
                Err(e) => {
                    snap.stage = "The install failed".to_string();
                    snap.error = Some(format!("{e:#}"));
                }
            }
            *guard = Some(snap);
        });

        Ok(json!({ "ok": true, "rel": rel, "name": cfg.name }).to_string())
    })
}

/// `Launcher.modpackInstallStatus()` — the install dialog's snapshot.
pub fn modpack_install_status() -> String {
    let guard = MODPACK_INSTALL.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "running": false, "stage": "", "fraction": 0.0 }).to_string(),
        Some(snap) => modpack_install_status_locked(snap).to_string(),
    }
}

// ---------------------------------------------------------------------------
// Discord Rich Presence screen sync (the desktop's sync_discord_presence)
// ---------------------------------------------------------------------------

/// `Launcher.discordSetScreen(screen, detail)` — publish the current
/// screen to Discord Rich Presence, the bridge twin of the desktop's
/// `sync_discord_presence` (every tab change calls it). `screen` is one
/// of the fixed ids below; `detail` carries the variable half (the
/// Discover tab + source, or the Settings section label).
///
/// Cheap and fire-and-forget on both ends: the worker coalesces updates,
/// and when the Advanced-features switch is off (or no Discord desktop
/// client is reachable — the normal case on a phone) the command is
/// dropped without touching the caller.
pub fn discord_set_screen(screen: &str, detail: &str) -> String {
    let activity = match screen {
        "login" => discord::Activity::login(),
        "mode_select" => discord::Activity::mode_select(),
        "home" => discord::Activity::home(),
        "instances" => discord::Activity::instances(),
        "discover" => {
            let (tab, source) = detail.split_once('|').unwrap_or((detail, ""));
            discord::Activity::discover(tab, source)
        }
        "skins" => discord::Activity::skins(),
        "gallery" => discord::Activity::gallery(),
        "servers" => discord::Activity::servers(),
        "settings" => discord::Activity::settings(if detail.is_empty() {
            "Settings"
        } else {
            detail
        }),
        other => {
            return err(format!("unknown screen {other:?}"));
        }
    };
    discord::set_activity(activity);
    json!({ "ok": true, "screen": screen }).to_string()
}

/// `Launcher.discordShutdown()` — clear the activity and stop the worker
/// when the launcher UI is going away (the desktop's RootView exit path
/// calls `discord::shutdown()`; Android's equivalent moment is
/// MainActivity finishing).
pub fn discord_shutdown() -> String {
    discord::shutdown();
    json!({ "ok": true }).to_string()
}

// ---------------------------------------------------------------------------
// launcher.conf writes (the desktop's mode-select bookkeeping)
// ---------------------------------------------------------------------------

/// `Launcher.confSetEnginepageSelected(selected)` — the launcher.conf
/// ENGINEPAGE_SELECTED flag the desktop's mode select writes next to
/// persisting `engine` in settings.json (both Choose-Java and
/// Choose-Rust paths call it). The shared core owns the file; this is
/// the same write, exposed so the Android picker keeps the conf byte
/// identical between platforms. `set_loginscreen_skipped` needs no twin:
/// the shared auth flows (device code / elyby / the session save) write
/// it themselves on both platforms.
pub fn conf_set_enginepage_selected(selected: bool) -> String {
    ok_or(|| {
        data::set_enginepage_selected(selected)?;
        Ok(json!({ "ok": true, "enginepage_selected": selected }).to_string())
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
    pub(super) fn with_test_data_dir<T>(f: impl FnOnce() -> T) -> T {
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
    fn launcher_version_is_the_shared_version_rs_chain() {
        // The bridge must show the desktop's number: the compile-time
        // bake first (release builds bake the workflow's Version String),
        // then the runtime override, then the shared src/version.rs
        // DEFAULT_VERSION.
        let expected = crate::version::BAKED_VERSION_RAW
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .or_else(|| {
                std::env::var("FOLAMC_VERSION")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
            })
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

    // ── Instances tab: tiles, groups, layout ──────────────────────────────

    /// One instance JSON the bridge's create shims accept.
    pub(super) fn instance_cfg(name: &str) -> String {
        json!({
            "name": name,
            "engine": "java",
            "loader": "Vanilla",
            "game_version": "26.3",
            "loader_version": "Latest",
        })
        .to_string()
    }

    #[test]
    fn tiles_scan_sees_group_folders() {
        with_test_data_dir(|| {
            let created: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Alpha"))).unwrap();
            assert_eq!(created["ok"], true);
            let grouped: Value = serde_json::from_str(&instance_create_in_group(
                &instance_cfg("Beta"),
                "\"Packs\"",
            ))
            .unwrap();
            assert_eq!(grouped["ok"], true);
            assert_eq!(grouped["rel"], "Packs/beta");

            let tiles: Value = serde_json::from_str(&instances_list_tiles()).unwrap();
            let list = tiles["tiles"].as_array().unwrap().clone();
            assert_eq!(list.len(), 2, "top-level + grouped instance: {list:?}");
            // Both tiles exist with the right grouping (the tie order of
            // same-second created_at stamps is not part of the contract —
            // the layout file owns the final order).
            let mut by_rel = std::collections::BTreeMap::new();
            for tile in &list {
                by_rel.insert(tile["rel"].as_str().unwrap_or("").to_string(), tile.clone());
            }
            assert_eq!(by_rel["Packs/beta"]["group"], "Packs");
            // Ungrouped serializes as "" (never JSON null — the Android
            // side reads group with optString and a literal null string
            // would paint a group heading named "null").
            assert_eq!(by_rel["alpha"]["group"], "");
        });
    }

    #[test]
    fn group_lifecycle_through_the_bridge() {
        with_test_data_dir(|| {
            assert_eq!(
                serde_json::from_str::<Value>(&group_create("  ")).unwrap()["error"]
                    .as_str()
                    .is_some(),
                true,
                "empty names are rejected"
            );
            let made: Value = serde_json::from_str(&group_create("Packs")).unwrap();
            assert_eq!(made["ok"], true);
            // A duplicate name refuses.
            assert!(serde_json::from_str::<Value>(&group_create("Packs"))
                .unwrap()
                .get("error")
                .is_some());

            let laid: Value = serde_json::from_str(&layout_get()).unwrap();
            assert_eq!(laid["groups"][0]["name"], "Packs");

            assert_eq!(
                serde_json::from_str::<Value>(&group_toggle_collapse("Packs")).unwrap()
                    ["ok"],
                true
            );
            let laid: Value = serde_json::from_str(&layout_get()).unwrap();
            assert_eq!(laid["groups"][0]["collapsed"], true);

            assert_eq!(
                serde_json::from_str::<Value>(&group_delete("Packs")).unwrap()["ok"],
                true
            );
            let laid: Value = serde_json::from_str(&layout_get()).unwrap();
            assert!(laid["groups"].as_array().unwrap().is_empty());
        });
    }

    #[test]
    fn tile_moves_between_groups_on_disk() {
        with_test_data_dir(|| {
            let _ = group_create("Packs");
            let made: Value = serde_json::from_str(&instance_create(&instance_cfg(
                "Solo",
            )))
            .unwrap();
            let slug = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let moved: Value = serde_json::from_str(&tile_move_to_group(
                &slug,
                "\"Packs\"",
            ))
            .unwrap();
            assert_eq!(moved["ok"], true);
            let tiles: Value = serde_json::from_str(&instances_list_tiles()).unwrap();
            assert_eq!(tiles["tiles"][0]["rel"], format!("Packs/{slug}"));
            // Back to No group.
            let moved: Value = serde_json::from_str(&tile_move_to_group(
                &format!("Packs/{slug}"),
                "null",
            ))
            .unwrap();
            assert_eq!(moved["ok"], true);
            // A collision refuses with the desktop's notice text: moving
            // "Packs/<slug>" onto itself (the same address) hits the
            // from == to guard with the group's name in the message.
            let _ = tile_move_to_group(&slug, "\"Packs\"");
            let again: Value = serde_json::from_str(&tile_move_to_group(
                &format!("Packs/{slug}"),
                "\"Packs\"",
            ))
            .unwrap();
            assert_eq!(
                again["error"],
                format!("{slug} already exists in Packs")
            );
        });
    }

    #[test]
    fn prepare_status_shape_before_any_flow() {
        with_test_data_dir(|| {
            let status: Value = serde_json::from_str(&prepare_status()).unwrap();
            assert_eq!(status["running"], false);
            assert_eq!(status["done"], false);
            assert!(status["steps"].as_array().unwrap().is_empty());
        });
    }

    #[test]
    fn java_picker_recommends_the_wanted_major_and_lists_every_offer() {
        with_test_data_dir(|| {
            let mut sources = javamanager::JavaSources::default();
            for (provider, versions) in [
                ("mojang", vec!["16.0.1", "25.0.5", "8.0.202"]),
                ("azul", vec!["25.0.5", "26.0.2"]),
            ] {
                let offers = versions
                    .into_iter()
                    .map(|version| {
                        let entry = javamanager::JavaSourceEntry {
                            download_link: "https://example/java".into(),
                            version: version.into(),
                            size: 1,
                        };
                        (version.to_string(), entry)
                    })
                    .collect();
                sources.java.source.insert(provider.into(), offers);
            }
            javamanager::save_sources(&sources).unwrap();
            let versions = |list: &Value| -> Vec<String> {
                list.as_array()
                    .unwrap()
                    .iter()
                    .map(|o| format!("{} {}", o["provider"], o["version"]).replace('"', ""))
                    .collect()
            };

            let check: Value =
                serde_json::from_str(&java_picker_check("a/b", "26.4")).unwrap();
            assert_eq!(check["wanted_major"], 25);
            assert_eq!(versions(&check["recommended"]), ["mojang 25.0.5", "azul 25.0.5"]);

            let listed: Value = serde_json::from_str(&java_sources_get()).unwrap();
            assert_eq!(
                versions(&listed["offers"]),
                ["mojang 8.0.202", "mojang 16.0.1", "mojang 25.0.5", "azul 25.0.5", "azul 26.0.2"]
            );

            let missing: Value =
                serde_json::from_str(&java_install_start("mojang", "26.0.2")).unwrap();
            assert!(missing["error"].as_str().unwrap().contains("26.0.2"));

            *JAVA_INSTALL.lock().unwrap() = Some(JavaInstallSnapshot {
                provider: "azul".into(),
                version: "26.0.2".into(),
                running: true,
                done: 0,
                total: 0,
                result: None,
                error: None,
            });
            let second: Value =
                serde_json::from_str(&java_install_start("mojang", "25.0.5")).unwrap();
            *JAVA_INSTALL.lock().unwrap() = None;
            assert!(second["error"].as_str().unwrap().contains("still installing"));
        });
    }

    #[test]
    fn java_picker_check_gates_on_installed_major() {
        with_test_data_dir(|| {
            let check: Value =
                serde_json::from_str(&java_picker_check("a/b", "26.3")).unwrap();
            assert!(check["wanted_major"].is_u64(), "{check:?}");
            assert_eq!(check["show"], true, "nothing installed yet");
            assert_eq!(
                serde_json::from_str::<Value>(&java_sources_get()).unwrap()["providers"],
                json!(["mojang", "azul", "adoptium"])
            );
            let downloaded: Value =
                serde_json::from_str(&java_downloaded()).unwrap();
            assert!(downloaded["javas"].as_array().unwrap().is_empty());
        });
    }

    #[test]
    fn details_scans_and_never_overwrite_import() {
        with_test_data_dir(|| {
            let made: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Det"))).unwrap();
            let rel = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let mc = instances_base().unwrap().join(&rel).join("minecraft");
            std::fs::create_dir_all(mc.join("mods")).unwrap();
            std::fs::write(mc.join("mods").join("a.jar"), b"one").unwrap();

            // Import: .jar routes to mods, and a second import of the same
            // name never overwrites ("a (2).jar").
            let src_dir = std::env::temp_dir().join("folamc-jni-import-src");
            std::fs::create_dir_all(&src_dir).unwrap();
            let src = src_dir.join("a.jar");
            std::fs::write(&src, b"two").unwrap();
            let imported: Value = serde_json::from_str(&instance_import_content(
                &rel,
                "content",
                &json!([src.to_string_lossy()]).to_string(),
            ))
            .unwrap();
            assert_eq!(imported["imported"], 1);
            assert!(mc.join("mods").join("a.jar").is_file(), "the original stays");
            assert!(
                mc.join("mods").join("a (2).jar").is_file(),
                "mods listing: {:?}",
                std::fs::read_dir(mc.join("mods"))
                    .map(|d| d
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .collect::<Vec<_>>())
                    .unwrap_or_default()
            );

            let details: Value =
                serde_json::from_str(&instance_details(&rel)).unwrap();
            assert_eq!(details["mc_exists"], true);
            let mods = details["mods"].as_array().unwrap();
            assert_eq!(mods.len(), 2);
            assert_eq!(mods[0]["category"], "Mod");
            assert_eq!(details["console"], Value::Null, "no log yet");

            // Deleting one entry leaves the other.
            let deleted: Value = serde_json::from_str(&instance_delete_entry(
                &rel,
                "mods",
                "a.jar",
            ))
            .unwrap();
            assert_eq!(deleted["ok"], true);
            let details: Value =
                serde_json::from_str(&instance_details(&rel)).unwrap();
            assert_eq!(details["mods"].as_array().unwrap().len(), 1);
        });
    }

    #[test]
    fn console_tail_reads_this_instances_log() {
        with_test_data_dir(|| {
            let made: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Log"))).unwrap();
            let rel = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let mc = instances_base().unwrap().join(&rel).join("minecraft");
            std::fs::create_dir_all(mc.join("logs")).unwrap();
            let lines: Vec<String> = (0..200).map(|i| format!("line {i}")).collect();
            std::fs::write(mc.join("logs").join("latest.log"), lines.join("\n"))
                .unwrap();
            let details: Value =
                serde_json::from_str(&instance_details(&rel)).unwrap();
            let tail = details["console"]["lines"].as_array().unwrap();
            assert_eq!(tail.len(), 160);
            assert_eq!(tail[0], "line 199", "newest first");
        });
    }

    // ── the mod page / export / update surface ──────────────────────────

    #[test]
    fn mod_file_round_trips_through_the_bridge_json() {
        let file = modinstall::ModFile {
            label: "Sodium 0.6 (0.6.0)".into(),
            filename: "sodium-fabric-0.6.0.jar".into(),
            url: "https://cdn.modrinth.com/data/sodium.jar".into(),
            size: 1_234_567,
            game_versions: vec!["1.21.4".into(), "1.21.5".into()],
            loaders: vec!["Fabric".into()],
            date_published: "2026-01-02T03:04:05Z".into(),
            downloads: 42,
        };
        let json_text = mod_file_json(&file).to_string();
        let back =
            mod_file_from_json(&serde_json::from_str::<Value>(&json_text).unwrap()).unwrap();
        assert_eq!(back.label, file.label);
        assert_eq!(back.filename, file.filename);
        assert_eq!(back.url, file.url);
        assert_eq!(back.size, file.size);
        assert_eq!(back.game_versions, file.game_versions);
        assert_eq!(back.loaders, file.loaders);
    }

    #[test]
    fn mod_file_json_rejects_missing_identity() {
        let bad = json!({ "label": "x", "url": "" }).to_string();
        let err = mod_file_from_json(&serde_json::from_str::<Value>(&bad).unwrap())
            .unwrap_err()
            .to_string();
        assert!(err.contains("no name") || err.contains("no url"));
    }

    #[test]
    fn source_and_kind_parsers_cover_the_provider_labels() {
        assert!(matches!(
            parse_source("Modrinth"),
            Ok(catalog::CatalogSource::Modrinth)
        ));
        assert!(matches!(
            parse_source("curseforge"),
            Ok(catalog::CatalogSource::CurseForge)
        ));
        assert!(parse_source("github").is_err());
        assert!(matches!(
            parse_kind("mod"),
            Ok(catalog::CatalogKind::Mod)
        ));
        assert!(matches!(
            parse_kind("ResourcePack"),
            Ok(catalog::CatalogKind::ResourcePack)
        ));
        assert!(parse_kind("skin").is_err());
    }

    #[test]
    fn export_format_and_section_parsers_match_the_desktop_labels() {
        assert!(matches!(
            parse_format(".mrpack"),
            Ok(modpack::ModpackFormat::Mrpack)
        ));
        assert!(matches!(
            parse_format("FMCZIP"),
            Ok(modpack::ModpackFormat::FmcZip)
        ));
        assert!(parse_format("tar").is_err());
        // Every ALL label must parse back (the Java side sends labels).
        for section in modpack::ExportSection::ALL {
            let parsed = parse_section(section.label())
                .unwrap_or_else(|| panic!("label {} did not parse", section.label()));
            assert_eq!(parsed.label(), section.label());
        }
    }

    #[test]
    fn instance_export_writes_the_picked_sections_into_the_archive() {
        with_test_data_dir(|| {
            let made: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Exported"))).unwrap();
            let rel = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let mc = instances_base().unwrap().join(&rel).join("minecraft");
            std::fs::create_dir_all(mc.join("mods")).unwrap();
            std::fs::create_dir_all(mc.join("screenshots")).unwrap();
            std::fs::write(mc.join("mods").join("a.jar"), b"jar bytes").unwrap();
            std::fs::write(mc.join("screenshots").join("shot.png"), b"png").unwrap();
            let dest = std::env::temp_dir().join(format!("folamc-export-{rel}.zip"));
            let out: Value = serde_json::from_str(&instance_export(
                &rel,
                "ZIP",
                r#"["Mods","Screenshots"]"#,
                dest.to_str().unwrap(),
            ))
            .unwrap();
            assert_eq!(out["ok"], true, "the export json was {out}");
            assert!(std::fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false));
            let _ = std::fs::remove_file(&dest);

            // No sections picked → the desktop's "pick at least one" error.
            let none: Value = serde_json::from_str(&instance_export(
                &rel,
                "ZIP",
                "[]",
                dest.to_str().unwrap(),
            ))
            .unwrap();
            assert!(none["error"].as_str().is_some());
        });
    }

    #[test]
    fn mod_install_downloads_and_records_the_origin() {
        with_test_data_dir(|| {
            let made: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Modded"))).unwrap();
            let rel = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let file = json!({
                "label": "Test 1.0",
                "filename": "test-1.0.jar",
                "url": "https://127.0.0.1.invalid/test-1.0.jar",
                "size": 13,
                "game_versions": ["1.21.4"],
                "loaders": ["Fabric"],
                "date_published": "",
                "downloads": 0,
            });
            let origin = json!({
                "source": "modrinth",
                "project_id": "test-project",
                "label": "Test 1.0",
                "game_version": "1.21.4",
                "loader": "Fabric",
            });
            // An unreachable provider URL must come back as the bridge's
            // error envelope (never a panic, never a partial file).
            let failed: Value = serde_json::from_str(&mod_install(
                &rel,
                "mod",
                &file.to_string(),
                &origin.to_string(),
            ))
            .unwrap();
            assert!(failed["error"].as_str().is_some(), "json was {failed}");
            let base = instances_base().unwrap().join(&rel).join("minecraft");
            assert!(
                !base.join("mods").join("test-1.0.jar").is_file(),
                "a failed download must not leave a file behind"
            );
            assert!(
                modinstall::load_origins_blocking(&instances_base().unwrap().join(&rel)).is_empty(),
                "a failed install records no origin"
            );

            // The origin registry itself — what the update check reads —
            // round-trips exactly as the desktop writes it.
            let recorded = modinstall::InstalledOrigin {
                source: "modrinth".into(),
                project_id: "test-project".into(),
                label: "Test 1.0".into(),
                game_version: "1.21.4".into(),
                loader: "Fabric".into(),
            };
            modinstall::record_origin_blocking(&instances_base().unwrap().join(&rel), "test-1.0.jar", &recorded).unwrap();
            let loaded = modinstall::load_origins_blocking(&instances_base().unwrap().join(&rel));
            assert_eq!(loaded.len(), 1);
            assert_eq!(loaded[0].0, "test-1.0.jar");
            assert_eq!(loaded[0].1, recorded);
        });
    }

    #[test]
    fn profile_get_initializes_and_save_mirrors_into_instance_json() {
        with_test_data_dir(|| {
            let made: Value =
                serde_json::from_str(&instance_create(&instance_cfg("Prof"))).unwrap();
            let rel = std::path::Path::new(made["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();

            // Get writes the launcher-computed defaults first.
            let first: Value = serde_json::from_str(&profile_get(&rel)).unwrap();
            assert_eq!(first["ok"], true, "json was {first}");
            let profile = first["profile"].clone();
            assert_eq!(profile["NAME"], "Prof");
            assert!(!profile["CLIENT_JAR_FILE"].as_str().unwrap().is_empty());

            // Save mirrors NAME + MODLOADER into instance.json.
            let mut edited = profile.clone();
            edited["NAME"] = json!("Renamed");
            edited["MODLOADER"] = json!("Fabric");
            edited["MODLOADER_VERSION"] = json!("0.16.9");
            let saved: Value =
                serde_json::from_str(&profile_save(&rel, &edited.to_string())).unwrap();
            assert_eq!(saved["ok"], true, "json was {saved}");
            let cfg = instance_cfg_of(&rel).unwrap();
            assert_eq!(cfg.name, "Renamed");
            assert_eq!(cfg.loader, "Fabric");
            assert_eq!(cfg.loader_version, "0.16.9");

            // The desktop's two validation errors come back as envelopes.
            let mut no_name = edited.clone();
            no_name["NAME"] = json!("  ");
            let refused: Value =
                serde_json::from_str(&profile_save(&rel, &no_name.to_string())).unwrap();
            assert!(refused["error"].as_str().unwrap().contains("name"));
            let mut no_jar = edited.clone();
            no_jar["CLIENT_JAR_FILE"] = json!("");
            let refused_jar: Value =
                serde_json::from_str(&profile_save(&rel, &no_jar.to_string())).unwrap();
            assert!(refused_jar["error"].as_str().unwrap().contains("CLIENT_JAR_FILE"));
        });
    }
}

