//! Android-only: the 70 JNI shims behind `org.fola.folamc.Launcher`.
//!
//! `launcher_jni.rs` implements every launcher operation as a pure,
//! unit-testable helper (`settings_get`, `accounts_state`, …) — but a
//! Java `native` method only binds to a `Java_org_fola_folamc_Launcher_…`
//! **symbol** in the `.so`. For two sessions the APK shipped with only the
//! two `Engine` shims: every `Launcher.*` call threw
//! `UnsatisfiedLinkError` at runtime, which the UI's worker guards turned
//! into null results (and the null-callback NPE crashed the app). This
//! module closes the bridge: one `#[no_mangle]` shim per Java
//! declaration, hand-rolled over the JNI function table exactly like
//! `jni.rs` (no `jni` crate) — `NewStringUTF` (slot 167),
//! `GetStringUTFChars` (169), `ReleaseStringUTFChars` (170) are the only
//! table calls needed.
//!
//! Every shim is panic-caught (a panic across FFI is UB) and returns the
//! helper's JSON envelope — `{"error": …}` on failure, rendered inline by
//! the UI exactly like the desktop's dialog status lines. The Java side
//! that binds to these shims is
//! `src/android/apk/java/org/fola/folamc/Launcher.java`; the mangling
//! (`Java_org_fola_folamc_Launcher_<method>`) assumes that package,
//! class and method names — keep them in sync.
//!
//! The shims are Android-only: the whole module is cfg-gated in `lib.rs`,
//! so the desktop still builds the pure helpers (and their tests) without
//! an NDK.

use std::ffi::CString;
use std::os::raw::{c_char, c_uchar, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};

use serde_json::json;

use crate::launcher_jni;

// Opaque JNI handles.
type JNIEnv = *mut c_void; // JNIEnv*
type JClass = *mut c_void;
type JString = *mut c_void;
type JObject = *mut c_void;
type JBoolean = c_uchar; // JNI's jboolean (u8: 0 = false, anything else true)

/// `JNINativeInterface` slot of `NewStringUTF`.
const NEW_STRING_UTF: usize = 167;
/// `JNINativeInterface` slot of `GetStringUTFChars`.
const GET_STRING_UTF_CHARS: usize = 169;
/// `JNINativeInterface` slot of `ReleaseStringUTFChars`.
const RELEASE_STRING_UTF_CHARS: usize = 170;

/// Read slot `i` of the `JNINativeInterface` table behind `env`.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` handed to us by the VM.
unsafe fn table_fn(env: JNIEnv, slot: usize) -> *const c_void {
    // env -> struct { const JNINativeInterface* functions; ... }
    let table = *(env as *mut *const c_void);
    // The table is an array of function pointers; read the slot.
    *(table as *const *const c_void).add(slot)
}

/// Wrap `text` as a `java.lang.String` through the hand-rolled table.
///
/// # Safety
/// `env` must be a valid `JNIEnv*` handed to us by the VM.
unsafe fn new_string_utf(env: JNIEnv, text: &str) -> JString {
    // A C string cannot carry an interior NUL — cut before converting.
    let cut = text.find('\0').unwrap_or(text.len());
    let c = match CString::new(&text[..cut]) {
        Ok(c) => c,
        Err(_) => return std::ptr::null_mut(), // unreachable after the cut
    };
    let fptr = table_fn(env, NEW_STRING_UTF);
    let new_string_utf: unsafe extern "C" fn(JNIEnv, *const c_char) -> JString =
        std::mem::transmute(fptr);
    new_string_utf(env, c.as_ptr())
}

/// Read a `java.lang.String` argument into a Rust `String`.
///
/// A null reference (Java `null` passed through the bridge) reads as the
/// empty string — the helpers then answer `{"error": …}` instead of the
/// shim crashing the VM.
///
/// # Safety
/// `env` must be a valid `JNIEnv*`; `jstr` must be a `jstring` from the
/// same VM (or null).
unsafe fn jstring_to_string(env: JNIEnv, jstr: JString) -> String {
    if jstr.is_null() {
        return String::new();
    }
    let fptr = table_fn(env, GET_STRING_UTF_CHARS);
    let get: unsafe extern "C" fn(JNIEnv, JString, *mut c_char) -> *const c_char =
        std::mem::transmute(fptr);
    let chars = get(env, jstr, std::ptr::null_mut());
    if chars.is_null() {
        return String::new(); // out of memory — answer with "", not a crash
    }
    // GetStringUTFChars is NUL-terminated (modified UTF-8; the launcher's
    // JSON/username traffic is plain UTF-8, lossy handles the rest).
    let owned = std::ffi::CStr::from_ptr(chars).to_string_lossy().into_owned();
    let release: unsafe extern "C" fn(JNIEnv, JString, *const c_char) =
        std::mem::transmute(table_fn(env, RELEASE_STRING_UTF_CHARS));
    release(env, jstr, chars);
    owned
}

/// Panic-guard + string-out wrapper shared by every shim: a caught panic
/// becomes the bridge's error envelope, never an abort across FFI.
fn guarded(env: JNIEnv, name: &str, f: impl FnOnce() -> String) -> JString {
    let out = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(s) => s,
        Err(_) => json!({ "error": format!("launcher {name} panicked") }).to_string(),
    };
    // # Safety: called from a JNI shim, env is the VM's own pointer.
    unsafe { new_string_utf(env, &out) }
}

// ── lifecycle ─────────────────────────────────────────────────────────

/// `Launcher.init(baseDir)` — pin the data dir; {ok, launcher, engine, arch}.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_init(
    env: JNIEnv,
    _class: JClass,
    base_dir: JString,
) -> JString {
    let dir = unsafe { jstring_to_string(env, base_dir) };
    guarded(env, "init", move || launcher_jni::init(&dir))
}

/// `Launcher.versionInfo()` — {launcher, engine, core}.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_versionInfo(env: JNIEnv, _class: JClass) -> JString {
    guarded(env, "versionInfo", launcher_jni::version_info)
}

// ── settings.json ──────────────────────────────────────────────────────

/// `Launcher.settingsGet()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_settingsGet(env: JNIEnv, _class: JClass) -> JString {
    guarded(env, "settingsGet", launcher_jni::settings_get)
}

/// `Launcher.settingsApply(settingsJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_settingsApply(
    env: JNIEnv,
    _class: JClass,
    settings: JString,
) -> JString {
    let raw = unsafe { jstring_to_string(env, settings) };
    guarded(env, "settingsApply", move || launcher_jni::settings_apply(&raw))
}

// ── accounts ───────────────────────────────────────────────────────────

/// `Launcher.accountsState()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_accountsState(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "accountsState", launcher_jni::accounts_state)
}

/// `Launcher.accountSwitch(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_accountSwitch(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "accountSwitch", move || launcher_jni::account_switch(&n))
}

/// `Launcher.accountSignOut()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_accountSignOut(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "accountSignOut", launcher_jni::account_sign_out)
}

/// `Launcher.sessionRefresh()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_sessionRefresh(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "sessionRefresh", launcher_jni::session_refresh)
}

// ── sign-in flows ──────────────────────────────────────────────────────

/// `Launcher.authStartDeviceCode()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_authStartDeviceCode(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "authStartDeviceCode", launcher_jni::auth_start_device_code)
}

/// `Launcher.authPollDeviceCode(deviceCode)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_authPollDeviceCode(
    env: JNIEnv,
    _class: JClass,
    device_code: JString,
) -> JString {
    let code = unsafe { jstring_to_string(env, device_code) };
    guarded(env, "authPollDeviceCode", move || {
        launcher_jni::auth_poll_device_code(&code)
    })
}

/// `Launcher.elybyLogin(user, pass, otp)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_elybyLogin(
    env: JNIEnv,
    _class: JClass,
    user: JString,
    pass: JString,
    otp: JString,
) -> JString {
    let (u, p, o) = unsafe {
        (
            jstring_to_string(env, user),
            jstring_to_string(env, pass),
            jstring_to_string(env, otp),
        )
    };
    guarded(env, "elybyLogin", move || launcher_jni::elyby_login(&u, &p, &o))
}

/// `Launcher.offlineProfile(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_offlineProfile(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "offlineProfile", move || launcher_jni::offline_profile(&n))
}

// ── instances ──────────────────────────────────────────────────────────

/// `Launcher.instancesList()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instancesList(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "instancesList", launcher_jni::instances_list)
}

/// `Launcher.instanceCreate(instanceConfigJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceCreate(
    env: JNIEnv,
    _class: JClass,
    cfg: JString,
) -> JString {
    let raw = unsafe { jstring_to_string(env, cfg) };
    guarded(env, "instanceCreate", move || launcher_jni::instance_create(&raw))
}

/// `Launcher.instancesImport(pathsJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instancesImport(
    env: JNIEnv,
    _class: JClass,
    paths: JString,
) -> JString {
    let raw = unsafe { jstring_to_string(env, paths) };
    guarded(env, "instancesImport", move || launcher_jni::instances_import(&raw))
}

// ── catalog ────────────────────────────────────────────────────────────

/// `Launcher.catalogState()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogState(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "catalogState", launcher_jni::catalog_state)
}

/// `Launcher.catalogVersions()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogVersions(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "catalogVersions", launcher_jni::catalog_versions)
}

/// `Launcher.catalogLoaders(loader, gameVersion)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogLoaders(
    env: JNIEnv,
    _class: JClass,
    loader: JString,
    game_version: JString,
) -> JString {
    let (l, v) = unsafe {
        (
            jstring_to_string(env, loader),
            jstring_to_string(env, game_version),
        )
    };
    guarded(env, "catalogLoaders", move || launcher_jni::catalog_loaders(&l, &v))
}

/// `Launcher.catalogFetchAll()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogFetchAll(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "catalogFetchAll", launcher_jni::catalog_fetch_all)
}

/// `Launcher.catalogSearch(query)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogSearch(
    env: JNIEnv,
    _class: JClass,
    query: JString,
) -> JString {
    let q = unsafe { jstring_to_string(env, query) };
    guarded(env, "catalogSearch", move || launcher_jni::catalog_search(&q))
}

/// `Launcher.catalogItems(source, kind)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogItems(
    env: JNIEnv,
    _class: JClass,
    source: JString,
    kind: JString,
) -> JString {
    let (s, k) = unsafe {
        (
            jstring_to_string(env, source),
            jstring_to_string(env, kind),
        )
    };
    guarded(env, "catalogItems", move || launcher_jni::catalog_items(&s, &k))
}

/// `Launcher.catalogIconPath(url)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogIconPath(
    env: JNIEnv,
    _class: JClass,
    url: JString,
) -> JString {
    let u = unsafe { jstring_to_string(env, url) };
    guarded(env, "catalogIconPath", move || launcher_jni::catalog_icon_path(&u))
}

// ── client jars ────────────────────────────────────────────────────────

/// `Launcher.clientJars()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_clientJars(env: JNIEnv, _class: JClass) -> JString {
    guarded(env, "clientJars", launcher_jni::client_jars)
}

/// `Launcher.clientJarDownload(version)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_clientJarDownload(
    env: JNIEnv,
    _class: JClass,
    version: JString,
) -> JString {
    let v = unsafe { jstring_to_string(env, version) };
    guarded(env, "clientJarDownload", move || launcher_jni::client_jar_download(&v))
}

/// `Launcher.clientJarDelete(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_clientJarDelete(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "clientJarDelete", move || launcher_jni::client_jar_delete(&n))
}

// ── instances tab: tiles, groups, layout ───────────────────────────────

/// `Launcher.instancesListTiles()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instancesListTiles(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "instancesListTiles", launcher_jni::instances_list_tiles)
}

/// `Launcher.layoutGet()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_layoutGet(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "layoutGet", launcher_jni::layout_get)
}

/// `Launcher.groupCreate(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_groupCreate(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "groupCreate", move || launcher_jni::group_create(&n))
}

/// `Launcher.groupDelete(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_groupDelete(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "groupDelete", move || launcher_jni::group_delete(&n))
}

/// `Launcher.groupToggleCollapse(name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_groupToggleCollapse(
    env: JNIEnv,
    _class: JClass,
    name: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, name) };
    guarded(env, "groupToggleCollapse", move || {
        launcher_jni::group_toggle_collapse(&n)
    })
}

/// `Launcher.groupReorder(namesJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_groupReorder(
    env: JNIEnv,
    _class: JClass,
    names: JString,
) -> JString {
    let n = unsafe { jstring_to_string(env, names) };
    guarded(env, "groupReorder", move || launcher_jni::group_reorder(&n))
}

/// `Launcher.tileMoveToGroup(rel, groupJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_tileMoveToGroup(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    group: JString,
) -> JString {
    let (r, g) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, group),
        )
    };
    guarded(env, "tileMoveToGroup", move || {
        launcher_jni::tile_move_to_group(&r, &g)
    })
}

/// `Launcher.tileDelete(rel)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_tileDelete(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
) -> JString {
    let r = unsafe { jstring_to_string(env, rel) };
    guarded(env, "tileDelete", move || launcher_jni::tile_delete(&r))
}

/// `Launcher.tileMoveBefore(slug, target)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_tileMoveBefore(
    env: JNIEnv,
    _class: JClass,
    slug: JString,
    target: JString,
) -> JString {
    let (s, t) = unsafe {
        (
            jstring_to_string(env, slug),
            jstring_to_string(env, target),
        )
    };
    guarded(env, "tileMoveBefore", move || {
        launcher_jni::tile_move_before(&s, &t)
    })
}

/// `Launcher.instanceCreateInGroup(cfgJson, groupJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceCreateInGroup(
    env: JNIEnv,
    _class: JClass,
    cfg: JString,
    group: JString,
) -> JString {
    let (c, g) = unsafe {
        (
            jstring_to_string(env, cfg),
            jstring_to_string(env, group),
        )
    };
    guarded(env, "instanceCreateInGroup", move || {
        launcher_jni::instance_create_in_group(&c, &g)
    })
}

// ── preparing + the java picker + JavaManager ──────────────────────────

/// `Launcher.instancePrepareStart(rel, loader, loaderVersion, gameVersion)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instancePrepareStart(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    loader: JString,
    loader_version: JString,
    game_version: JString,
) -> JString {
    let (r, l, lv, gv) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, loader),
            jstring_to_string(env, loader_version),
            jstring_to_string(env, game_version),
        )
    };
    guarded(env, "instancePrepareStart", move || {
        launcher_jni::instance_prepare_start(&r, &l, &lv, &gv)
    })
}

/// `Launcher.prepareStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_prepareStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "prepareStatus", launcher_jni::prepare_status)
}

/// `Launcher.javaPickerCheck(rel, gameVersion)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaPickerCheck(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    game_version: JString,
) -> JString {
    let (r, g) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, game_version),
        )
    };
    guarded(env, "javaPickerCheck", move || {
        launcher_jni::java_picker_check(&r, &g)
    })
}

/// `Launcher.javaSourcesGet()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaSourcesGet(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaSourcesGet", launcher_jni::java_sources_get)
}

/// `Launcher.javaSourcesRefresh()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaSourcesRefresh(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaSourcesRefresh", launcher_jni::java_sources_refresh)
}

/// `Launcher.javaDownloaded()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaDownloaded(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaDownloaded", launcher_jni::java_downloaded)
}

/// `Launcher.javaInstallStart(provider, version)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaInstallStart(
    env: JNIEnv,
    _class: JClass,
    provider: JString,
    version: JString,
) -> JString {
    let (p, v) = unsafe {
        (
            jstring_to_string(env, provider),
            jstring_to_string(env, version),
        )
    };
    guarded(env, "javaInstallStart", move || {
        launcher_jni::java_install_start(&p, &v)
    })
}

/// `Launcher.javaInstallStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaInstallStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaInstallStatus", launcher_jni::java_install_status)
}

/// `Launcher.instanceSetJava(rel, pathJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceSetJava(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    path: JString,
) -> JString {
    let (r, p) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, path),
        )
    };
    guarded(env, "instanceSetJava", move || {
        launcher_jni::instance_set_java(&r, &p)
    })
}

/// `Launcher.javaUninstall(provider, version)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaUninstall(
    env: JNIEnv,
    _class: JClass,
    provider: JString,
    version: JString,
) -> JString {
    let (p, v) = unsafe {
        (
            jstring_to_string(env, provider),
            jstring_to_string(env, version),
        )
    };
    guarded(env, "javaUninstall", move || {
        launcher_jni::java_uninstall(&p, &v)
    })
}

// ── instance details: content tabs, import, console ────────────────────

/// `Launcher.instanceDetails(rel)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceDetails(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
) -> JString {
    let r = unsafe { jstring_to_string(env, rel) };
    guarded(env, "instanceDetails", move || {
        launcher_jni::instance_details(&r)
    })
}

/// `Launcher.instanceImportContent(rel, category, pathsJson)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceImportContent(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    category: JString,
    paths: JString,
) -> JString {
    let (r, c, p) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, category),
            jstring_to_string(env, paths),
        )
    };
    guarded(env, "instanceImportContent", move || {
        launcher_jni::instance_import_content(&r, &c, &p)
    })
}

/// `Launcher.instanceDeleteEntry(rel, category, name)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceDeleteEntry(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    category: JString,
    name: JString,
) -> JString {
    let (r, c, n) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, category),
            jstring_to_string(env, name),
        )
    };
    guarded(env, "instanceDeleteEntry", move || {
        launcher_jni::instance_delete_entry(&r, &c, &n)
    })
}

// ── system ─────────────────────────────────────────────────────────────

/// `Launcher.storageScan()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_storageScan(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "storageScan", launcher_jni::storage_scan)
}

/// `Launcher.repairFolders()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_repairFolders(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "repairFolders", launcher_jni::repair_folders)
}

/// `Launcher.javaRuntimeInfo()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaRuntimeInfo(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaRuntimeInfo", launcher_jni::java_runtime_info)
}

/// `Launcher.cacheClear(kind)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_cacheClear(
    env: JNIEnv,
    _class: JClass,
    kind: JString,
) -> JString {
    let k = unsafe { jstring_to_string(env, kind) };
    guarded(env, "cacheClear", move || launcher_jni::cache_clear(&k))
}

// ── game launch + the engine runtimes ──────────────────────────────────

/// `Launcher.gameLaunch(rel)` — the Play flow (worker thread; the UI
/// then polls `gameStatus`/`gameLogTail`).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameLaunch(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
) -> JString {
    let rel = unsafe { jstring_to_string(env, rel) };
    guarded(env, "gameLaunch", move || launcher_jni::game_launch(&rel))
}

/// `Launcher.gameStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "gameStatus", launcher_jni::game_status)
}

/// `Launcher.gameLogTail(lines)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameLogTail(
    env: JNIEnv,
    _class: JClass,
    lines: i32,
) -> JString {
    guarded(env, "gameLogTail", move || launcher_jni::game_log_tail(lines))
}

/// `Launcher.gameStop()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameStop(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "gameStop", launcher_jni::game_stop)
}

/// `Launcher.gameSetSurface(handle)` — the game activity's window.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSetSurface(
    env: JNIEnv,
    _class: JClass,
    handle: i64,
) -> JString {
    guarded(env, "gameSetSurface", move || {
        launcher_jni::game_set_surface(usize::try_from(handle).unwrap_or(0))
    })
}

/// `Launcher.gameSendMotion(action, pointer, x, y, nowMs)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendMotion(
    env: JNIEnv,
    _class: JClass,
    action: i32,
    pointer: i32,
    x: f32,
    y: f32,
    now_ms: i64,
) -> JString {
    guarded(env, "gameSendMotion", move || {
        launcher_jni::game_send_motion(action, pointer, x, y, now_ms)
    })
}

/// `Launcher.gameSendKey(keycode, scancode, action, metaState)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendKey(
    env: JNIEnv,
    _class: JClass,
    keycode: i32,
    scancode: i32,
    action: i32,
    meta_state: i32,
) -> JString {
    guarded(env, "gameSendKey", move || {
        launcher_jni::game_send_key(keycode, scancode, action, meta_state)
    })
}

/// `Launcher.gameSendChar(codepoint)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendChar(
    env: JNIEnv,
    _class: JClass,
    codepoint: i32,
) -> JString {
    guarded(env, "gameSendChar", move || launcher_jni::game_send_char(codepoint))
}

/// `Launcher.gameSendHover(x, y)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendHover(
    env: JNIEnv,
    _class: JClass,
    x: f32,
    y: f32,
) -> JString {
    guarded(env, "gameSendHover", move || launcher_jni::game_send_hover(x, y))
}

/// `Launcher.gameSendScroll(dx, dy)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendScroll(
    env: JNIEnv,
    _class: JClass,
    dx: f32,
    y: f32,
) -> JString {
    guarded(env, "gameSendScroll", move || launcher_jni::game_send_scroll(dx, y))
}

/// `Launcher.gameSendMouseButton(button, action)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSendMouseButton(
    env: JNIEnv,
    _class: JClass,
    button: i32,
    action: i32,
) -> JString {
    guarded(env, "gameSendMouseButton", move || {
        launcher_jni::game_send_mouse_button(button, action)
    })
}

/// `Launcher.gameResizeInput(width, height)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameResizeInput(
    env: JNIEnv,
    _class: JClass,
    width: i32,
    height: i32,
) -> JString {
    guarded(env, "gameResizeInput", move || launcher_jni::game_resize_input(width, height))
}

/// `Launcher.gameInputState()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameInputState(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "gameInputState", launcher_jni::game_input_state)
}

/// `Launcher.rustEngineState()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_rustEngineState(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "rustEngineState", launcher_jni::rust_engine_state)
}

/// `Launcher.rustEngineInstallStart(version)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_rustEngineInstallStart(
    env: JNIEnv,
    _class: JClass,
    version: JString,
) -> JString {
    let version = unsafe { jstring_to_string(env, version) };
    guarded(env, "rustEngineInstallStart", move || {
        launcher_jni::rust_engine_install_start(&version)
    })
}

/// `Launcher.rustEngineInstallStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_rustEngineInstallStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "rustEngineInstallStatus", launcher_jni::rust_engine_install_status)
}

/// `Launcher.rustEngineApk(version)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_rustEngineApk(
    env: JNIEnv,
    _class: JClass,
    version: JString,
) -> JString {
    let version = unsafe { jstring_to_string(env, version) };
    guarded(env, "rustEngineApk", move || launcher_jni::rust_engine_apk(&version))
}

/// `Launcher.engineBundles()` — the Android runtime list for Settings.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_engineBundles(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "engineBundles", launcher_jni::engine_bundles)
}

/// `Launcher.engineInstallStart(id)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_engineInstallStart(
    env: JNIEnv,
    _class: JClass,
    id: JString,
) -> JString {
    let id = unsafe { jstring_to_string(env, id) };
    guarded(env, "engineInstallStart", move || {
        launcher_jni::engine_install_start(&id)
    })
}

/// `Launcher.engineInstallStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_engineInstallStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "engineInstallStatus", launcher_jni::engine_install_status)
}

/// `Launcher.engineUninstall(id)`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_engineUninstall(
    env: JNIEnv,
    _class: JClass,
    id: JString,
) -> JString {
    let id = unsafe { jstring_to_string(env, id) };
    guarded(env, "engineUninstall", move || {
        launcher_jni::engine_uninstall(&id)
    })
}

// ── the mod page, installs, updates, export and the updater ──────────────

/// `Launcher.modFiles(source, projectId)` — the mod page's pickers (a
/// project's installable files + the game versions/loaders they cover).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modFiles(
    env: JNIEnv,
    _class: JClass,
    source: JString,
    project_id: JString,
) -> JString {
    let (s, p) = unsafe {
        (
            jstring_to_string(env, source),
            jstring_to_string(env, project_id),
        )
    };
    guarded(env, "modFiles", move || launcher_jni::mod_files(&s, &p))
}


/// `Launcher.catalogDominantIconColor(url)` — the Discover card seed.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_catalogDominantIconColor(
    env: JNIEnv,
    _class: JClass,
    url: JString,
) -> JString {
    let u = unsafe { jstring_to_string(env, url) };
    guarded(env, "catalogDominantIconColor", move || {
        launcher_jni::catalog_dominant_icon_color(&u)
    })
}

/// `Launcher.javaHomeWarning()` — the Home tab's no-Java warning rule.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_javaHomeWarning(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "javaHomeWarning", move || {
        launcher_jni::java_home_warning()
    })
}

/// `Launcher.modpackInspect(path)` — the modpack import's inspect step.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modpackInspect(
    env: JNIEnv,
    _class: JClass,
    path: JString,
) -> JString {
    let p = unsafe { jstring_to_string(env, path) };
    guarded(env, "modpackInspect", move || {
        launcher_jni::modpack_inspect(&p)
    })
}

/// `Launcher.modpackInstallStart(cfgJson, groupJson, path)` — create the
/// instance and run the install on a worker thread; poll
/// `Launcher.modpackInstallStatus()`.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modpackInstallStart(
    env: JNIEnv,
    _class: JClass,
    cfg_json: JString,
    group_json: JString,
    path: JString,
) -> JString {
    let (c, g, p) = unsafe {
        (
            jstring_to_string(env, cfg_json),
            jstring_to_string(env, group_json),
            jstring_to_string(env, path),
        )
    };
    guarded(env, "modpackInstallStart", move || {
        launcher_jni::modpack_install_start(&c, &g, &p)
    })
}

/// `Launcher.modpackInstallStatus()` — the install dialog's snapshot.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modpackInstallStatus(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "modpackInstallStatus", move || {
        launcher_jni::modpack_install_status()
    })
}

/// `Launcher.modInstall(rel, kind, fileJson, originJson)` — download the
/// picked file into the instance and record its provider origin.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modInstall(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    kind: JString,
    file_json: JString,
    origin_json: JString,
) -> JString {
    let (r, k, f, o) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, kind),
            jstring_to_string(env, file_json),
            jstring_to_string(env, origin_json),
        )
    };
    guarded(env, "modInstall", move || {
        launcher_jni::mod_install(&r, &k, &f, &o)
    })
}

/// `Launcher.modUpdatesCheck(rel)` — the instance update check.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modUpdatesCheck(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
) -> JString {
    let r = unsafe { jstring_to_string(env, rel) };
    guarded(env, "modUpdatesCheck", move || {
        launcher_jni::mod_updates_check(&r)
    })
}

/// `Launcher.modUpdateApply(rel, filename)` — apply one pending update.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_modUpdateApply(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    filename: JString,
) -> JString {
    let (r, f) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, filename),
        )
    };
    guarded(env, "modUpdateApply", move || {
        launcher_jni::mod_update_apply(&r, &f)
    })
}

/// `Launcher.instanceExport(rel, format, sectionsJson, destPath)` — the
/// "Export Instance" flow (the desktop's export_modpack_blocking).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_instanceExport(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    format: JString,
    sections_json: JString,
    dest: JString,
) -> JString {
    let (r, f, s, d) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, format),
            jstring_to_string(env, sections_json),
            jstring_to_string(env, dest),
        )
    };
    guarded(env, "instanceExport", move || {
        launcher_jni::instance_export(&r, &f, &s, &d)
    })
}

/// `Launcher.launcherUpdateCheck()` — the Settings ▸ Update check.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_launcherUpdateCheck(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "launcherUpdateCheck", launcher_jni::launcher_update_check)
}

/// `Launcher.launcherUpdateDownload()` — fetch the newest Android
/// artifact into the launcher's update folder.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_launcherUpdateDownload(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(
        env,
        "launcherUpdateDownload",
        launcher_jni::launcher_update_download,
    )
}

/// `Launcher.searchLive(source, kind, query)` — the live provider search
/// (Discover's fallback when the cache is empty).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_searchLive(
    env: JNIEnv,
    _class: JClass,
    source: JString,
    kind: JString,
    query: JString,
) -> JString {
    let (s, k, q) = unsafe {
        (
            jstring_to_string(env, source),
            jstring_to_string(env, kind),
            jstring_to_string(env, query),
        )
    };
    guarded(env, "searchLive", move || {
        launcher_jni::search_live(&s, &k, &q)
    })
}

// ── the visual profile editor ────────────────────────────────────────────

/// `Launcher.profileGet(rel)` — the `<instancename>.json` launch profile
/// (writing the launcher-computed defaults first when missing).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_profileGet(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
) -> JString {
    let r = unsafe { jstring_to_string(env, rel) };
    guarded(env, "profileGet", move || launcher_jni::profile_get(&r))
}

/// `Launcher.profileSave(rel, profileJson)` — write the profile and
/// mirror NAME + ICON + MODLOADER into instance.json.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_profileSave(
    env: JNIEnv,
    _class: JClass,
    rel: JString,
    profile_json: JString,
) -> JString {
    let (r, p) = unsafe {
        (
            jstring_to_string(env, rel),
            jstring_to_string(env, profile_json),
        )
    };
    guarded(env, "profileSave", move || {
        launcher_jni::profile_save(&r, &p)
    })
}

// ── Discord Rich Presence screen sync (the desktop's live presence) ──────

/// `Launcher.discordSetScreen(screen, detail)` — publish the visible
/// screen as the Discord activity (the desktop calls
/// `sync_discord_presence` on every tab/section change; this is the
/// Android twin the Java view tree calls from the same moments).
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_discordSetScreen(
    env: JNIEnv,
    _class: JClass,
    screen: JString,
    detail: JString,
) -> JString {
    let (s, d) = unsafe {
        (
            jstring_to_string(env, screen),
            jstring_to_string(env, detail),
        )
    };
    guarded(env, "discordSetScreen", move || {
        launcher_jni::discord_set_screen(&s, &d)
    })
}

/// `Launcher.discordShutdown()` — clear the activity and stop the
/// presence worker when the launcher UI is going away.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_discordShutdown(
    env: JNIEnv,
    _class: JClass,
) -> JString {
    guarded(env, "discordShutdown", launcher_jni::discord_shutdown)
}

// ── launcher.conf writes (the mode-select bookkeeping) ───────────────────

/// `Launcher.confSetEnginepageSelected(selected)` — the launcher.conf
/// ENGINEPAGE_SELECTED flag the desktop's mode select writes alongside
/// persisting `engine` in settings.json.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_confSetEnginepageSelected(
    env: JNIEnv,
    _class: JClass,
    selected: JBoolean,
) -> JString {
    let sel = selected != 0;
    guarded(env, "confSetEnginepageSelected", move || {
        launcher_jni::conf_set_enginepage_selected(sel)
    })
}

// ── the renderer's window (the graphics bridge hand-off) ─────────────────

/// bionic's dynamic loader (the crate's hand-rolled FFI style — no
/// link-time dependency on libandroid).
mod android_window_ffi {
    use std::os::raw::{c_char, c_int, c_void};

    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
}

const RTLD_NOW: i32 = 0x2;

type FromSurfaceFn = unsafe extern "C" fn(env: JNIEnv, surface: *mut c_void) -> *mut c_void;
type ReleaseFn = unsafe extern "C" fn(window: *mut c_void);

/// The `ANativeWindow*` this side currently holds a reference on
/// (0 = none). `ANativeWindow_fromSurface` acquires a reference; the
/// matching `ANativeWindow_release` runs when the next hand-off (or a
/// null forget) replaces it.
static HELD_WINDOW: std::sync::Mutex<usize> = std::sync::Mutex::new(0);

/// `ANativeWindow_fromSurface` through dlopen'd `libandroid.so`.
///
/// # Safety
/// `env` must be the VM's JNIEnv and `surface` a live `android.view.Surface`.
unsafe fn anative_window_from_surface(env: JNIEnv, surface: *mut c_void) -> *mut c_void {
    let name = b"libandroid.so\0";
    let handle = android_window_ffi::dlopen(name.as_ptr() as *const c_char, RTLD_NOW);
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let sym = b"ANativeWindow_fromSurface\0";
    let fptr = android_window_ffi::dlsym(handle, sym.as_ptr() as *const c_char);
    if fptr.is_null() {
        return std::ptr::null_mut();
    }
    let from_surface: FromSurfaceFn = std::mem::transmute(fptr);
    from_surface(env, surface)
}

/// `ANativeWindow_release` through dlopen'd `libandroid.so`.
///
/// # Safety
/// `window` must be a pointer `ANativeWindow_fromSurface` returned and
/// whose reference is still held.
unsafe fn anative_window_release(window: *mut c_void) {
    let name = b"libandroid.so\0";
    let handle = android_window_ffi::dlopen(name.as_ptr() as *const c_char, RTLD_NOW);
    if handle.is_null() {
        return;
    }
    let sym = b"ANativeWindow_release\0";
    let fptr = android_window_ffi::dlsym(handle, sym.as_ptr() as *const c_char);
    if fptr.is_null() {
        return;
    }
    let release: ReleaseFn = std::mem::transmute(fptr);
    release(window);
}

/// `Launcher.gameSetSurfaceObject(surface)` — register the game
/// activity's SurfaceView as the renderer's window: extract the
/// ANativeWindow from the Java Surface (dlopen'd libandroid, no new
/// link-time deps), release the previously held reference, and hand the
/// pointer to the same `game_set_surface` parking spot the graphics
/// bridge reads. `null` forgets the window (surfaceDestroyed) — the
/// exact lifecycle the GameActivity SurfaceHolder callbacks define.
#[no_mangle]
pub extern "C" fn Java_org_fola_folamc_Launcher_gameSetSurfaceObject(
    env: JNIEnv,
    _class: JClass,
    surface: JObject,
) -> JString {
    let registered = {
        let mut held = HELD_WINDOW.lock().unwrap_or_else(|p| p.into_inner());
        // Release the previous reference first: a recreated surface (or
        // the same one re-created after a config change) always yields a
        // fresh pointer from fromSurface.
        if *held != 0 {
            // # Safety: held is a fromSurface pointer we still reference.
            unsafe { anative_window_release(*held as *mut c_void) };
            *held = 0;
        }
        if !surface.is_null() {
            // # Safety: called from the VM's own SurfaceHolder callback
            // with the live Surface object it handed us.
            let window = unsafe { anative_window_from_surface(env, surface) };
            if !window.is_null() {
                *held = window as usize;
            }
        }
        *held
    };
    // 0 forgets (game.rs parks 0 = none) — including the failure path.
    guarded(env, "gameSetSurfaceObject", move || {
        launcher_jni::game_set_surface(registered)
    })
}
