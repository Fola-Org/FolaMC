package org.fola.folamc;

/**
 * The launcher bridge into the shared FolaMC launcher core
 * (libfolamc_mobile.so, built from src/android/lib/mobile-java which
 * links src/lib/launcher-core — the exact launcher logic the desktop app
 * uses).
 *
 * Every method is blocking and must run on a worker thread; every method
 * returns JSON the caller parses with org.json. Errors never throw across
 * the bridge — they come back as {"error": "..."} objects the UI renders
 * inline, exactly like the desktop's dialog status lines.
 *
     * Call {@link #init(String)} once from the main thread before anything
     * else, with the PUBLIC data root (/storage/emulated/0/FolaMCData —
     * DataHome resolves it; an app-storage fallback is used when the
     * user declines the permission) — it pins the launcher's data
     * folder there (a legacy dayz-mc/ folder migrates on first start).
 */
public final class Launcher {

    static {
        System.loadLibrary("folamc_mobile");
    }

    private Launcher() {
    }

    // ── lifecycle ───────────────────────────────────────────────────────

    /** Pin the data dir to the app's storage; returns {ok, launcher, engine, arch}. */
    public static native String init(String baseDir);

    /** {launcher, engine, core} version lines. */
    public static native String versionInfo();

    // ── settings.json ────────────────────────────────────────────────────

    /** The full settings document. */
    public static native String settingsGet();

    /** Persist a full settings document; {"ok":true} or {"error":...}. */
    public static native String settingsApply(String settingsJson);

    // ── accounts ─────────────────────────────────────────────────────────

    /**
     * {username, kind, status, status_dot, saved:[{name,kind}],
     * premium, signed_in} — the top-bar chip and the Account section.
     */
    public static native String accountsState();

    /** Activate a saved account by name. */
    public static native String accountSwitch(String name);

    /** Clear the active session ("Logout"). */
    public static native String accountSignOut();

    /** Refresh the Microsoft token chain ("Update profile"). */
    public static native String sessionRefresh();

    // ── sign-in flows ────────────────────────────────────────────────────

    /**
     * Request a device code: {user_code, verification_uri, interval,
     * expires_in}. The UI shows the code and then polls
     * {@link #authPollDeviceCode(String)} every {@code interval} seconds.
     */
    public static native String authStartDeviceCode();

    /**
     * One device-flow poll cycle: {"state":"pending"},
     * {"state":"signed_in","username":...} or
     * {"state":"error","message":...}.
     */
    public static native String authPollDeviceCode(String deviceCode);

    /** Ely.By username/password/OTP sign-in; saves + activates the account. */
    public static native String elybyLogin(String user, String pass, String otp);

    /** Create an offline profile (the UI gates this behind premium). */
    public static native String offlineProfile(String name);

    // ── instances ────────────────────────────────────────────────────────

    /** Every Java instance as a JSON array of InstanceConfig. */
    public static native String instancesList();

    /** Create an instance from an InstanceConfig JSON. */
    public static native String instanceCreate(String instanceConfigJson);

    /** Import instances from other launchers; takes a JSON array of paths. */
    public static native String instancesImport(String pathsJson);

    // ── catalog (Mojang versions + Modrinth/CurseForge + loaders) ────────

    /** What is cached: {versions, modrinth_mods, ..., loaders}. */
    public static native String catalogState();

    /** {versions:[{id, kind, release_time}]} from the cached manifest. */
    public static native String catalogVersions();

    /** {builds:[...]} loader builds for a loader label + game version. */
    public static native String catalogLoaders(String loader, String gameVersion);

    /** Run all six fetch jobs (blocking; call from a worker thread). */
    public static native String catalogFetchAll();

    /** Create-dialog search: {items:[...], total} across all sources. */
    public static native String catalogSearch(String query);

    /** One Discover list: {items:[...]} for a source + kind. */
    public static native String catalogItems(String source, String kind);

    /** {path} — a local icon PNG (downloads it when missing). */
    public static native String catalogIconPath(String url);

    // ── client jars ──────────────────────────────────────────────────────

    /** {jars:[{name, bytes}]} — the downloaded client jars. */
    public static native String clientJars();

    /** Download one client jar (blocking). */
    public static native String clientJarDownload(String version);

    /** Delete a client jar by file name. */
    public static native String clientJarDelete(String name);

    // ── instances tab: tiles, groups, layout ──────────────────────────────

    /**
     * Every Java instance tile (top-level + group folders), newest first:
     * {tiles:[{rel, group, cfg}]}. {@code rel} is the folder address
     * ("&lt;group&gt;/&lt;slug&gt;" or "&lt;slug&gt;") every other shim keys on.
     */
    public static native String instancesListTiles();

    /** The whole instances-layout.json: {groups, order, group_of}. */
    public static native String layoutGet();

    /** Create a group folder; {"ok":true,"notice":...} or {"error":...}. */
    public static native String groupCreate(String name);

    /** Delete a group; its instances move to the root (No group). */
    public static native String groupDelete(String name);

    /** Collapse/expand a group in the persisted layout. */
    public static native String groupToggleCollapse(String name);

    /** Persist the group order; takes a JSON array of group names. */
    public static native String groupReorder(String namesJson);

    /** Move an instance folder into a group (null / "null" = No group). */
    public static native String tileMoveToGroup(String rel, String groupJson);

    /** Delete an instance folder entirely. */
    public static native String tileDelete(String rel);

    /** Auto-snap the tile order: move {@code slug} onto {@code target}. */
    public static native String tileMoveBefore(String slug, String target);

    /** Create an instance inside an optional group; answers {"rel": ...}. */
    public static native String instanceCreateInGroup(String cfgJson, String groupJson);

    // ── preparing + java picker + JavaManager ─────────────────────────────

    /**
     * Kick off the "Preparing …" pipeline on a worker thread (the desktop
     * start_vanilla/start_modded_prepare flows); poll
     * {@link #prepareStatus()}.
     */
    public static native String instancePrepareStart(
            String rel, String loader, String loaderVersion, String gameVersion);

    /**
     * The preparing dialog's polled snapshot: {rel, flow, running, done,
     * error, steps:[{label, state, fraction}]}.
     */
    public static native String prepareStatus();

    /**
     * Whether the "Do you want to install java" dialog shows:
     * {rel, game_version, wanted_major, recommended:[{provider, version,
     * size_mib}], show} — hidden when an installed Java already covers the
     * wanted major.
     */
    public static native String javaPickerCheck(String rel, String gameVersion);

    /** {stale, providers, offers:[{provider, version, size_mib}]}. */
    public static native String javaSourcesGet();

    /** Re-fetch the provider offers (blocking). */
    public static native String javaSourcesRefresh();

    /** {javas:[{provider, version, size_mib, location, exe}]} for Settings. */
    public static native String javaDownloaded();

    /** Install one offered Java (worker thread); poll
     * {@link #javaInstallStatus()}. */
    public static native String javaInstallStart(String provider, String version);

    /** {running, provider, version, fraction, done, total, result, error}. */
    public static native String javaInstallStatus();

    /** Record (or clear, null) the managed Java an instance runs on. */
    public static native String instanceSetJava(String rel, String pathJson);

    /** Drop one managed Java install. */
    public static native String javaUninstall(String provider, String version);

    // ── instance details: content tabs, import, console ───────────────────

    /**
     * The §7 scans for one instance: {mc_exists, mods, resourcepacks,
     * shaderpacks, world, screenshots, content, console} — every list a
     * {name, is_dir, bytes, category} array, console the {file, lines,
     * bytes} tail of this instance's own logs/latest.log.
     */
    public static native String instanceDetails(String rel);

    /**
     * Copy picked paths into the instance's category folders, never
     * overwriting ("name (2).ext"); Content routes by what was picked.
     */
    public static native String instanceImportContent(
            String rel, String category, String pathsJson);

    /** Remove one listed entry (file or folder) from a category. */
    public static native String instanceDeleteEntry(
            String rel, String category, String name);

    // ── system ────────────────────────────────────────────────────────────

    /** {instances, assets, catalog, total} byte sizes for Resources. */
    public static native String storageScan();

    /** Rebuild the launcher folder tree. */
    public static native String repairFolders();

    /** {found, path, version, mobile_note, data_dir} for Settings ▸ Java installation. */
    public static native String javaRuntimeInfo();

    /** Empty a cache: "icons" or "catalog" (Settings ▸ Resources). */
    public static native String cacheClear(String kind);

    // ── game launch + the engine runtimes ─────────────────────────────

    /**
     * The Play flow: resolves the instance, the account and the engine
     * content (installing any missing runtime), then runs the JVM.
     * Start it on a worker thread; poll {@link #gameStatus()} and
     * {@link #gameLogTail(int)}.
     */
    public static native String gameLaunch(String rel);

    /**
     * {running, phase: idle|launching|running|exited|failed, rel, name,
     * jre, log, renderer_fallback, message} — the game session's polled
     * snapshot.
     */
    public static native String gameStatus();

    /** The session console: {lines:[…]} — the captured stdout tail. */
    public static native String gameLogTail(int lines);

    /** Ask the running game to halt (see Engine docs for the model). */
    public static native String gameStop();

    /**
     * Hand the game activity's window to the engine (0 forgets) — the
     * graphics bridge draws into it.
     */
    public static native String gameSetSurface(long handle);

    /**
     * Register the game activity's SurfaceView as the renderer's window —
     * the object form of {@link #gameSetSurface(long)}: the native side
     * extracts the ANativeWindow from the Surface (dlopen'd libandroid,
     * no crash when unavailable), releases the previously held reference
     * and parks the pointer where the graphics bridge reads it. Pass
     * null to forget (surfaceDestroyed).
     */
    public static native String gameSetSurfaceObject(android.view.Surface surface);

    // ── the game's input ──────────────────────────────────────────────
    // The engine's GL bridge translates these into the game's mouse and
    // keyboard: a virtual cursor, tap = left click, long press = right
    // click, two fingers = scroll. Coordinates are surface pixels.

    /**
     * One pointer event: action 0 down, 1 move, 2 up, 3 tick (sent every
     * ~90 ms while the first finger is down), 4 cancel; pointer 0 is the
     * first finger, 1 the second. Answers {queued: n}.
     */
    public static native String gameSendMotion(int action, int pointer,
            float x, float y, long nowMs);

    /**
     * A key as Android reports it (action 0 down, 1 up, 2 repeat); the
     * engine maps the keycode onto the game's key table. Answers
     * {delivered: bool}.
     */
    public static native String gameSendKey(int keycode, int scancode,
            int action, int metaState);

    /** A typed character (an IME commit or a key's own character). */
    public static native String gameSendChar(int codepoint);

    /** A mouse pointer moved over the surface (pixels). */
    public static native String gameSendHover(float x, float y);

    /** A mouse wheel, in units. */
    public static native String gameSendScroll(float dx, float dy);

    /**
     * A real mouse button: 0 left, 1 right, 2 middle; action 1 press,
     * 0 release.
     */
    public static native String gameSendMouseButton(int button, int action);

    /** The surface's pixel size changed. */
    public static native String gameResizeInput(int width, int height);

    /** {grabbed, window, error} — whether the game holds the mouse, whether the host has a window, and the last EGL diagnostic. */
    public static native String gameInputState();

    // ── the Rust engine (Horizon) on this device ─────────────────────
    // The Rust edition arrives as a signed, installable Android build:
    // the engine downloads and verifies it into the app's private
    // folder; Android's package installer sets it up and Open starts it.

    /**
     * {installed_version, latest: {version, date, size} | null, source,
     * package, error} — what is installed and what the channel offers.
     */
    public static native String rustEngineState();

    /** Start downloading and verifying build {@code version} (polled with {@link #rustEngineInstallStatus()}). */
    public static native String rustEngineInstallStart(String version);

    /** {version, running, done, total, error} — the download's progress. */
    public static native String rustEngineInstallStatus();

    /** {apk} — the verified APK of an installed build, in the private folder. */
    public static native String rustEngineApk(String version);

    /**
     * {bundles:[{id, version, installed, size_mib, needed_for,
     * download_mib}]} — the Android JVM runtimes for Settings ▸ Java.
     */
    public static native String engineBundles();

    /** Install one runtime on a worker thread; poll {@link #engineInstallStatus()}. */
    public static native String engineInstallStart(String id);

    /** {running, id, done, total, fraction, error}. */
    public static native String engineInstallStatus();

    /** Remove one installed runtime (answers the refreshed bundle list). */
    public static native String engineUninstall(String id);

    // ── the mod page, installs, updates and export ────────────────────────

    /**
     * A project's installable files for the mod page: {files:[{label,
     * filename, url, size, game_versions, loaders, date_published,
     * downloads}], game_versions:[...], loaders:[...]} — the desktop's
     * fetch_mod_files_blocking.
     */
    public static native String modFiles(String source, String projectId);

    /**
     * The Install step: download the picked file into the instance's
     * category folder and record its provider origin (what the update
     * check reads). Answers {"ok":true,"path":...} or {"error":...}.
     */
    public static native String modInstall(
            String rel, String kind, String fileJson, String originJson);

    /**
     * The instance update check: {updates:[{filename, current, file,
     * source, project_id}]} — every tracked mod with a newer provider
     * file this instance can still run. Blocking; worker thread.
     */
    public static native String modUpdatesCheck(String rel);

    /**
     * Apply one pending update (re-download over the old file, refresh
     * the origin row). Answers {"ok":true,"label":...} or {"error":...}.
     */
    public static native String modUpdateApply(String rel, String filename);

    /**
     * The "Export Instance" flow: pack the picked sections into
     * destPath in the picked format ("MRPACK" / "FMCPACK" / "ZIP" /
     * "FMCZIP"). The Java side owns the file picker (SAF).
     */
    public static native String instanceExport(
            String rel, String format, String sectionsJson, String destPath);

    // ── the desktop parity extras (dominant color, java warning) ─────────

    /**
     * The Discover card seed: the cached icon's dominant color.
     * {"hex": "#RRGGBB"} or {} when the icon is missing/undecodable.
     */
    public static native String catalogDominantIconColor(String url);

    /**
     * The Home rule: {show} — true while no Java exists for launching
     * (no detected java, no managed JavaManager install, no engine
     * bundle installed).
     */
    public static native String javaHomeWarning();

    // ── modpack import (the desktop's Upload-a-modpack flow) ──────────────

    /**
     * The inspect half: {ok, format, bundles_jars, name, game_version,
     * loader, loader_version, downloads, entries, path} — the manifest /
     * instance-marker chain the create flow derives its config from.
     */
    public static native String modpackInspect(String path);

    /**
     * The install half (desktop submit_destination +
     * start_modpack_install): create the instance from cfgJson in the
     * picked group, then extract + fetch the pack on a worker thread.
     * Answers {"ok":true,"rel":...}; poll
     * {@link #modpackInstallStatus()}.
     */
    public static native String modpackInstallStart(
            String cfgJson, String groupJson, String path);

    /**
     * {running, stage, done, total, fraction, rel, name, game_version,
     * loader, loader_version, report:{extracted, downloaded,
     * skipped_no_url, warnings}, error} — the install dialog's snapshot.
     */
    public static native String modpackInstallStatus();

    // ── the launcher updater ──────────────────────────────────────────────

    /**
     * The Settings ▸ Update check, the desktop's exact rule: the newest
     * verid on the channel's own release page (FolaAssets on Release,
     * FolaAssets-BETA on Beta) against this build's. Answers {current,
     * latest, latest_verid, outdated, artifact, release_date} or
     * {"error":...}.
     */
    public static native String launcherUpdateCheck();

    /**
     * Fetch the newest Android artifact into the launcher's update
     * folder. Answers {"ok":true,"path":...,"name":...,"bytes":...} —
     * the UI then streams it into the user-picked SAF destination.
     */
    public static native String launcherUpdateDownload();

    // ── live search ───────────────────────────────────────────────────────

    /**
     * The live provider search (Discover's fallback when the cache is
     * empty): {items:[...], total} in the same card shape as
     * {@link #catalogItems(String, String)}.
     */
    public static native String searchLive(String source, String kind, String query);

    // ── the visual profile editor ─────────────────────────────────────────

    /**
     * The `<instancename>.json` launch profile: {profile:{ICON, NAME,
     * CLIENT_JAR_FILE, INDEX, LWJGL, LOG, MODLOADER, MODLOADER_VERSION},
     * loader, loader_version} — writing the launcher-computed defaults
     * first when the file does not exist yet.
     */
    public static native String profileGet(String rel);

    /**
     * The editor's Save: write the trimmed profile and mirror NAME +
     * ICON + MODLOADER into instance.json (the tile, the header and the
     * prepare flows follow). Answers {"ok":true} or {"error":...}.
     */
    public static native String profileSave(String rel, String profileJson);

    // ── Discord Rich Presence (the desktop's live screen sync) ───────────

    /**
     * Publish the visible screen as the Discord activity — the Android
     * twin of the desktop's sync_discord_presence, called on every tab /
     * section change. `screen` is one of "login", "mode_select", "home",
     * "instances", "discover", "skins", "gallery", "servers", "settings";
     * `detail` carries the Discover "tab|source" pair or the Settings
     * section label. Fire-and-forget: the worker drops it while the
     * Advanced-features switch is off.
     */
    public static native String discordSetScreen(String screen, String detail);

    /**
     * Clear the activity and stop the presence worker when the launcher
     * UI is going away (MainActivity finishing — the desktop's exit
     * path does the same).
     */
    public static native String discordShutdown();

    // ── launcher.conf (the mode-select bookkeeping) ───────────────────────

    /**
     * The launcher.conf ENGINEPAGE_SELECTED flag the desktop's mode
     * select writes alongside persisting `engine` in settings.json —
     * called by both Choose-Java and Choose-Rust so the conf file stays
     * byte-identical between platforms.
     */
    public static native String confSetEnginepageSelected(boolean selected);
}
