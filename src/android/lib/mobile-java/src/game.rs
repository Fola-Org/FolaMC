//! The mobile game launch pipeline — instance → JVM spec → running game.
//!
//! This is the Android re-housing of the desktop's
//! `launcher-core::java::launch` flow: the same `<instancename>.json`
//! profile, the same online/offline account decision and the same
//! argument shape, resolved into the engine's [`JvmSpec`] and started
//! through the JNI bridge.
//!
//! What is the same as the desktop, deliberately:
//!
//! - the profile file the user can customise (ICON / NAME /
//!   CLIENT_JAR_FILE / INDEX / LWJGL / LOG / MODLOADER);
//! - the account chain (`refresh_active_account_blocking` before online
//!   launches, the offline fallback, the `--username … --accessToken …`
//!   argument order);
//! - the classpath shape (client jar + every jar under the profile's
//!   LWJGL root, which carries the loader jars).
//!
//! What is different on Android, by necessity:
//!
//! - the **patched LWJGL component** (the 12 engine jars) is prepended to
//!   the classpath — its GLFW/OpenGL surface is the host bridge, so it
//!   must shadow the game's stock LWJGL jars;
//! - there is no `java` binary to spawn: the bridge loads the runtime's
//!   `libjvm.so` and runs `main` in-process (see `bridge.rs`);
//! - `--gameDir` and friends are absolute (the process cannot `chdir`
//!   safely under the app);
//! - the renderer (Settings ▸ Mobile options) maps to the engine's
//!   translation shims (`libgl4es_114.so` today) instead of the GPU
//!   driver.

use anyhow::{anyhow, bail, Context, Result};

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use launcher_core::config;
use launcher_core::data::{self, LauncherSettings, RustEngineSettings};
use launcher_core::java::engine::{self, AndroidAbi, LaunchContent};
use launcher_core::java::instances::InstanceConfig;
use launcher_core::java::launch::{
    self, active_launch_account, refresh_active_account_blocking, LaunchAccount, LaunchProfile,
};
use launcher_core::java::loaders::LoaderKind;

use crate::bridge;
use crate::runtime::{JvmOptions, JreRuntime, JvmSpec, MemorySize};


// ---------------------------------------------------------------------------
// The renderer table
// ---------------------------------------------------------------------------

/// One entry of Settings ▸ Mobile options' renderer list.
struct RendererMapping {
    /// The Zalith-style id (`opengles2`, `vulkan_zink`, …).
    id: &'static str,
    /// The translation library the id wants (None = a renderer family
    /// the engine does not ship yet).
    libname: Option<&'static str>,
    /// Env overrides gl4es-family renderers read.
    env: &'static [(&'static str, &'static str)],
}

/// The eight renderers Settings offers, mapped to what the engine
/// provisioned. The gl4es family is the only one with shipped shims
/// today; the rest fall back to gl4es with a console notice rather than
/// failing the launch.
const RENDERERS: [RendererMapping; 8] = [
    RendererMapping {
        id: "opengles2",
        libname: Some("libgl4es_114.so"),
        env: &[("LIBGL_ES", "2"), ("LIBGL_MIPMAP", "3"), ("LIBGL_NORMALIZE", "1")],
    },
    RendererMapping {
        id: "opengles3",
        libname: None, // Krypton wrapper — not shipped yet
        env: &[("LIBGL_ES", "2"), ("LIBGL_MIPMAP", "3"), ("LIBGL_NORMALIZE", "1")],
    },
    RendererMapping {
        id: "opengles3_mobileglues",
        libname: None, // MobileGlues — not shipped yet
        env: &[("LIBGL_ES", "2"), ("LIBGL_MIPMAP", "3"), ("LIBGL_NORMALIZE", "1")],
    },
    RendererMapping {
        id: "vulkan_zink",
        libname: None, // Mesa Zink over Vulkan — not shipped yet
        env: &[("FOLAMC_ZINK_PREFER_SYSTEM_DRIVER", "0")],
    },
    RendererMapping {
        id: "opengles3_desktopgl_zink_kopper",
        libname: None, // Kopper — not shipped yet
        env: &[],
    },
    RendererMapping {
        id: "gallium_virgl",
        libname: None, // VirGL — not shipped yet
        env: &[],
    },
    RendererMapping {
        id: "gallium_freedreno",
        libname: None, // Freedreno driver — not shipped yet
        env: &[],
    },
    RendererMapping {
        id: "gallium_panfrost",
        libname: None, // Panfrost driver — not shipped yet
        env: &[],
    },
];

/// Resolve the renderer setting: the id, the library the launch will
/// actually use, and whether the pick fell back to gl4es.
pub struct RendererChoice {
    pub id: String,
    /// The library this launch hands `org.lwjgl.opengl.libname`.
    pub libname: String,
    /// The pick was not shippable and fell back to gl4es.
    pub fell_back: bool,
    /// The env overrides that go with the launch.
    pub env: Vec<(String, String)>,
}

fn resolve_renderer(rust: &RustEngineSettings) -> RendererChoice {
    let id = if rust.renderer.is_empty() {
        "opengles2"
    } else {
        rust.renderer.as_str()
    };
    for entry in RENDERERS.iter() {
        if entry.id == id {
            return match entry.libname {
                Some(libname) => RendererChoice {
                    id: entry.id.to_string(),
                    libname: libname.to_string(),
                    fell_back: false,
                    env: entry
                        .env
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .chain(extra_env(&rust.renderer_env))
                        .collect(),
                },
                None => RendererChoice {
                    id: entry.id.to_string(),
                    libname: "libgl4es_114.so".to_string(),
                    fell_back: true,
                    env: RENDERERS[0]
                        .env
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .chain(extra_env(&rust.renderer_env))
                        .collect(),
                },
            };
        }
    }
    // Unknown id (hand-edited settings.json): gl4es, flagged as a
    // fallback so the console can say so.
    RendererChoice {
        id: id.to_string(),
        libname: "libgl4es_114.so".to_string(),
        fell_back: true,
        env: RENDERERS[0]
            .env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .chain(extra_env(&rust.renderer_env))
            .collect(),
    }
}

/// The `KEY=VALUE`-per-line renderer_env setting (Settings ▸ Mobile),
/// parsed into pairs; junk lines are skipped, not fatal.
fn extra_env(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------
// The spec builder
// ---------------------------------------------------------------------------

/// Everything `build_game_spec` resolved — the parts the caller needs
/// before arming the bridge (the spec itself plus where its logs go).
pub struct GamePlan {
    pub spec: JvmSpec,
    /// The instance's `minecraft/logs` folder — the JVM's stdout is
    /// captured to `engine.log` beside the game's own `latest.log`.
    pub logs_dir: PathBuf,
    /// The instance folder address ("Group/slug") the plan came from.
    pub rel: String,
    /// The renderer pick fell back to gl4es (the console says so).
    pub renderer_fallback: bool,
}

/// Resolve the instance → profile → account chain into a [`GamePlan`].
///
/// `content` is the engine content for this launch (the caller installed
/// or verified it through `engine::ensure_launch_content_blocking`).
pub fn build_game_plan(
    rel: &str,
    instance_dir: &Path,
    cfg: &InstanceConfig,
    profile: &LaunchProfile,
    account: &LaunchAccount,
    settings: &LauncherSettings,
    content: &LaunchContent,
    abi: AndroidAbi,
) -> Result<GamePlan> {
    let rust = &settings.rust_engine;
    let instance_dir = instance_dir
        .canonicalize()
        .unwrap_or_else(|_| instance_dir.to_path_buf());

    // The game jar must exist — Prepare ran first.
    let client_jar = PathBuf::from(&profile.client_jar_file);
    anyhow::ensure!(
        client_jar.is_file(),
        "The client jar is missing: {} — run Prepare first",
        profile.client_jar_file
    );

    // The patched LWJGL component comes FIRST so its GLFW/OpenGL surface
    // shadows the game's stock LWJGL jars; then the client jar; then
    // the jars under the profile's LWJGL root (loader jars + their
    // companions live there, Maven-style — same list as the desktop).
    let mut classpath: Vec<String> = Vec::new();
    for name in LWJGL_CLASSPATH_ORDER {
        let jar = content.lwjgl_jars.join(name);
        anyhow::ensure!(
            jar.is_file(),
            "the LWJGL component is incomplete: {} is missing",
            jar.display()
        );
        classpath.push(jar.to_string_lossy().to_string());
    }
    classpath.push(client_jar.to_string_lossy().to_string());
    let lwjgl_root = PathBuf::from(&profile.lwjgl);
    if lwjgl_root.is_dir() {
        let jars = launch::library_classpath(&lwjgl_root, &cfg.game_version);
        classpath.extend(jars.iter().map(|p| p.to_string_lossy().to_string()));
    }

    // The game dir + logs: absolute, because the process cannot chdir.
    let game_dir = instance_dir.join("minecraft");
    std::fs::create_dir_all(&game_dir)
        .with_context(|| format!("creating the game dir {}", game_dir.display()))?;
    let logs_dir = game_dir.join("logs");
    std::fs::create_dir_all(&logs_dir)
        .with_context(|| format!("creating the log dir {}", logs_dir.display()))?;
    std::fs::create_dir_all(&logs_dir.join("crash-reports"))
        .context("creating the crash-reports dir")?;

    let assets_dir = config::assets_dir()?;
    let renderer = resolve_renderer(rust);

    // Heap: the mobile setting rules; the desktop Java options only
    // apply when the user has not set the engine memory.
    let max_mib = if rust.memory_mb > 0 {
        rust.memory_mb
    } else {
        settings.java.max_memory_mb
    };
    anyhow::ensure!(
        max_mib >= 256,
        "the engine needs at least 256 MB of heap (Settings ▸ Mobile options)"
    );
    let options = JvmOptions {
        initial_heap: MemorySize::mib(max_mib as u64),
        max_heap: MemorySize::mib(max_mib as u64),
        gc: "g1".to_string(),
        properties: vec![
            // The desktop classpath separator rule does not apply on
            // Android: bionic, like Linux, uses ':'.
            ("java.class.path".into(), classpath.join(":")),
            ("java.home".into(), content.jre_root.to_string_lossy().to_string()),
            ("os.name".into(), "Linux".into()),
            ("os.arch".into(), abi.arch_property().to_string()),
            ("user.home".into(), game_dir.to_string_lossy().to_string()),
            ("org.lwjgl.opengl.libname".into(), renderer.libname.clone()),
            ("org.lwjgl.vulkan.libname".into(), "libvulkan.so".into()),
        ],
    };

    // The main class — the desktop's resolve_main_class rule: the
    // version JSON's own mainClass first (launchwrapper pre-1.6, the
    // real modern class), then the loader's class.
    let loader = LoaderKind::from_label(&profile.loader_label(cfg));
    let main_class = launch::resolve_main_class(loader, &cfg.game_version);

    // Game arguments — the desktop's exact shapes. Modern versions get
    // the argument block with the version JSON's real assetIndex id
    // (pre-1.6 indexes are named "legacy"/"pre-1.6", not the version);
    // pre-1.6 versions boot through launchwrapper, whose jopt-simple
    // parser rejects unknown options — positional args only.
    let mut game_args = if launch::version_is_pre_1_6(&cfg.game_version) {
        let session = if account.offline {
            "token:0".to_string()
        } else {
            format!("token:{}", account.access_token)
        };
        vec![
            account.username.clone(),
            session,
            "--gameDir".to_string(),
            game_dir.to_string_lossy().to_string(),
            "--assetsDir".to_string(),
            assets_dir.to_string_lossy().to_string(),
        ]
    } else {
        let index_id = launcher_core::java::assets::index_id(&cfg.game_version);
        vec![
            "--username".to_string(),
            account.username.clone(),
            "--version".to_string(),
            cfg.game_version.clone(),
            "--gameDir".to_string(),
            game_dir.to_string_lossy().to_string(),
            "--assetsDir".to_string(),
            assets_dir.to_string_lossy().to_string(),
            "--assetIndex".to_string(),
            index_id,
            "--accessToken".to_string(),
            if account.offline {
                "0".to_string()
            } else {
                account.access_token.clone()
            },
            "--uuid".to_string(),
            account.uuid.clone(),
            "--userType".to_string(),
            account.user_type.to_string(),
        ]
    };
    if settings.java.window_width > 0 && settings.java.window_height > 0 {
        game_args.push("--width".into());
        game_args.push(settings.java.window_width.to_string());
        game_args.push("--height".into());
        game_args.push(settings.java.window_height.to_string());
    }

    // Env: the renderer family + the user's KEY=VALUE overrides.
    let mut env = renderer.env;
    env.push(("FOLAMC_RENDERER".into(), renderer.id.clone()));
    if rust.version_isolation {
        env.push(("FOLAMC_ISOLATED_GAME_DIR".into(), game_dir.to_string_lossy().to_string()));
    }

    let spec = JvmSpec {
        runtime: JreRuntime {
            bundle_id: content.jre_id.to_string(),
            version: content
                .jvm_library
                .as_ref()
                .map(|_| content.jre_id.replace("jre-", ""))
                .unwrap_or_default(),
        },
        options,
        classpath,
        natives_dir: content.lwjgl_natives.to_string_lossy().to_string(),
        renderers_dir: engine::renderer_dir(abi)
            .map(|dir| dir.to_string_lossy().to_string())
            .unwrap_or_default(),
        main_class,
        game_args,
        env,
    };

    let renderer_fallback = renderer.fell_back;
    Ok(GamePlan {
        spec,
        logs_dir,
        rel: rel.to_string(),
        renderer_fallback,
    })
}

/// The 12 patched jars in the order they must sit on the classpath
/// (core first, the merged module jar last).
const LWJGL_CLASSPATH_ORDER: [&str; 12] = [
    "lwjgl.jar",
    "lwjgl-lwjglx.jar",
    "lwjgl-freetype.jar",
    "lwjgl-nanovg.jar",
    "lwjgl-openal.jar",
    "lwjgl-shaderc.jar",
    "lwjgl-spvc.jar",
    "lwjgl-stb.jar",
    "lwjgl-tinyfd.jar",
    "lwjgl-vma.jar",
    "lwjgl-vulkan.jar",
    "lwjgl-3.3.3-merged-modules.jar",
];

/// The folder of one instance, addressed by its rel to
/// `java/instances/` — the same guard rails `update_instance_by_rel`
/// applies.
fn instance_dir_by_rel(rel: &str) -> Result<PathBuf> {
    let rel_path = Path::new(rel);
    anyhow::ensure!(
        !rel_path
            .components()
            .any(|c| c == std::path::Component::ParentDir),
        "invalid instance path {rel:?}"
    );
    let dir = config::java_instances_dir()?.join(rel_path);
    anyhow::ensure!(
        dir.join("instance.json").is_file(),
        "instance {rel} does not exist"
    );
    Ok(dir)
}

/// Read one instance's `instance.json`.
fn read_instance_config(dir: &Path) -> Result<InstanceConfig> {
    let raw = std::fs::read_to_string(dir.join("instance.json"))?;
    Ok(serde_json::from_str(&raw)?)
}

// ---------------------------------------------------------------------------
// The running-game registry
// ---------------------------------------------------------------------------

/// One game's phase, polled by the UI.
#[derive(Clone, Debug, PartialEq)]
pub enum GamePhase {
    /// Nothing is running.
    Idle,
    /// The content is installing / the JVM is starting.
    Launching(String),
    /// The JVM booted; main is running.
    Running,
    /// main returned or the JVM died; the payload explains which.
    Exited(String),
    /// The launch failed before the game booted.
    Failed(String),
}

/// The one game the engine hosts at a time.
#[derive(Clone, Debug)]
pub struct GameSession {
    pub rel: String,
    pub instance_name: String,
    pub phase: GamePhase,
    /// The installed content's jre id (`jre-21`).
    pub jre_id: String,
    /// Absolute path of the captured stdout log.
    pub log_path: PathBuf,
    /// Whether the renderer pick fell back to gl4es.
    pub renderer_fallback: bool,
    /// What the game runs without; the status line shows it while it runs.
    pub warning: String,
    pub spec: Option<JvmSpec>,
}

static GAME: Mutex<Option<GameSession>> = Mutex::new(None);

/// Set by `game_stop` while a launch is still preparing: the launching
/// thread checks it between its steps and gives up before the JVM starts.
static CANCEL_LAUNCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn launch_cancelled() -> bool {
    CANCEL_LAUNCH.load(std::sync::atomic::Ordering::Acquire)
}

/// The current session as JSON (the UI's poll): `{"running": bool,
/// "phase": "launching"|"running"|"exited"|"failed", "rel", "name",
/// "jre", "log", "renderer_fallback", "message"}`.
pub fn game_status() -> String {
    let guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "running": false, "phase": "idle" }).to_string(),
        Some(session) => {
            let (phase, message) = match &session.phase {
                GamePhase::Idle => ("idle", String::new()),
                GamePhase::Launching(note) => ("launching", note.clone()),
                GamePhase::Running => ("running", session.warning.clone()),
                GamePhase::Exited(note) => ("exited", note.clone()),
                GamePhase::Failed(note) => ("failed", note.clone()),
            };
            json!({
                "running": matches!(session.phase, GamePhase::Launching(_) | GamePhase::Running),
                "phase": phase,
                "rel": session.rel,
                "name": session.instance_name,
                "jre": session.jre_id,
                "log": session.log_path.to_string_lossy(),
                "renderer_fallback": session.renderer_fallback,
                "message": message,
            })
            .to_string()
        }
    }
}

/// The last `max_lines` of the running game's captured stdout — the
/// session console the GameActivity streams.
pub fn game_log_tail(max_lines: usize) -> String {
    let guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
    let Some(session) = guard.as_ref() else {
        return json!({ "lines": [] }).to_string();
    };
    let lines = tail_file(&session.log_path, max_lines.max(16).min(800));
    json!({ "lines": lines }).to_string()
}

/// Read the last `max_lines` lines of a UTF-8 file (lossy).
fn tail_file(path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(raw) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&raw);
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    lines.into_iter().map(str::to_string).collect()
}

/// Update the session's phase (the bridge + the launching thread call
/// in). No-op when no session exists.
fn set_phase(f: impl FnOnce(&mut GameSession)) {
    let mut guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(session) = guard.as_mut() {
        f(session);
    }
}

// ---------------------------------------------------------------------------
// The launch flow
// ---------------------------------------------------------------------------

/// `Launcher.gameLaunch(rel)` — the Play flow. Resolves the instance,
/// the profile and the account, installs any missing engine content,
/// builds the plan and starts the JVM on the engine's host thread. The
/// UI polls [`game_status`] / [`game_log_tail`]; errors surface as
/// `{"error": …}` exactly like every other launcher call.
pub fn game_launch(rel: &str, abi: AndroidAbi, surface: usize) -> String {
    match game_launch_inner(rel, abi, surface) {
        Ok(()) => json!({ "ok": true, "started": true }).to_string(),
        Err(e) => {
            set_phase(|session| session.phase = GamePhase::Failed(e.to_string()));
            json!({ "error": e.to_string() }).to_string()
        }
    }
}

fn game_launch_inner(rel: &str, abi: AndroidAbi, surface: usize) -> Result<()> {
    anyhow::ensure!(!rel.is_empty() && !rel.contains(".."), "invalid instance path {rel:?}");

    // One game at a time.
    {
        let guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(session) = guard.as_ref() {
            if matches!(
                session.phase,
                GamePhase::Launching(_) | GamePhase::Running
            ) {
                bail!(
                    "another instance ({}) is already running — stop it first",
                    session.instance_name
                );
            }
        }
    }

    // The instance + its user profile.
    let instances = instance_dir_by_rel(rel)?;
    let cfg = read_instance_config(&instances)
        .with_context(|| format!("reading the instance config for {rel}"))?;
    anyhow::ensure!(
        cfg.prepared || cfg.processors_pending,
        "the instance is not prepared yet — run Prepare first"
    );
    let profile = launch::load_or_init_profile(&instances, &cfg)?;

    CANCEL_LAUNCH.store(false, std::sync::atomic::Ordering::Release);
    // The session shell exists before anything slow, so the UI can poll
    // from the first moment.
    {
        let logs_dir = instances.join("minecraft").join("logs");
        std::fs::create_dir_all(&logs_dir)?;
        let mut guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
        *guard = Some(GameSession {
            rel: rel.to_string(),
            instance_name: profile.name.clone(),
            phase: GamePhase::Launching("Resolving the account…".into()),
            jre_id: String::new(),
            log_path: logs_dir.join("engine.log"),
            renderer_fallback: false,
            warning: String::new(),
            spec: None,
        });
    }

    // Everything slow happens off the caller's thread; the UI gets
    // progress through the phase notes + the log tail.
    let rel_owned = rel.to_string();
    std::thread::Builder::new()
        .name("folamc-game".into())
        .spawn(move || {
            if let Err(e) = game_launch_thread(&rel_owned, abi, surface) {
                set_phase(|session| session.phase = GamePhase::Failed(e.to_string()));
            }
        })
        .context("spawning the game thread")?;
    Ok(())
}

fn game_launch_thread(rel: &str, abi: AndroidAbi, surface: usize) -> Result<()> {
    let instances = instance_dir_by_rel(rel)?;
    let cfg = read_instance_config(&instances)?;
    let profile = launch::load_or_init_profile(&instances, &cfg)?;
    let settings = data::load_settings()?;

    // The account: refresh a Microsoft token before online launches, the
    // cached session otherwise (the desktop chain, one call).
    set_phase(|s| s.phase = GamePhase::Launching("Preparing the account…".into()));
    if launch_cancelled() {
        bail!("stopped before the game started");
    }
    let online = launch::internet_online();
    let account = refresh_active_account_blocking().or_else(|refresh_error| {
        active_launch_account(!online).ok_or_else(|| {
            anyhow!(
                "no account is signed in (the last refresh said: {refresh_error}) — sign in or launch offline from Settings"
            )
        })
    })?;

    // The engine content: installs whatever the launch misses.
    set_phase(|s| {
        s.phase = GamePhase::Launching("Fetching the Android runtime…".into())
    });
    let content: LaunchContent =
        engine::ensure_launch_content_blocking(&cfg.game_version, abi, None)?;

    if launch_cancelled() {
        bail!("stopped before the game started");
    }
    // The desktop's launch self-heal: libraries, asset index, objects.
    set_phase(|s| {
        s.phase = GamePhase::Launching("Checking the game files…".into())
    });
    let warning = launch::ensure_launch_dependencies(&cfg, &Default::default());

    // The plan.
    let plan = build_game_plan(
        rel,
        &instances,
        &cfg,
        &profile,
        &account,
        &settings,
        &content,
        abi,
    )?;
    set_phase(|s| {
        s.jre_id = content.jre_id.to_string();
        s.renderer_fallback = plan.renderer_fallback;
        s.log_path = plan.logs_dir.join("engine.log");
        s.warning = warning.unwrap_or_default();
        s.spec = Some(plan.spec.clone());
        s.phase = GamePhase::Launching("Starting the JVM…".into());
    });

    if launch_cancelled() {
        bail!("stopped before the game started");
    }
    // The bridge start (and its lifetime) is platform-specific.
    crate::bridge::host_launch(plan, bridge::SurfaceHandle(surface))
}

/// `Launcher.gameStop()` — ask the running game to exit. The in-process
/// JVM model has no external process to kill, so the engine asks the VM
/// to halt itself; see `bridge.rs` for what that means on each host.
pub fn game_stop() -> String {
    let guard = GAME.lock().unwrap_or_else(|p| p.into_inner());
    let state = guard.as_ref().map(|s| match s.phase {
        GamePhase::Running => 2,
        GamePhase::Launching(_) => 1,
        _ => 0,
    }).unwrap_or(0);
    drop(guard);
    if state == 1 {
        // Still preparing: the launching thread gives up at its next step
        // (a download in flight finishes first).
        CANCEL_LAUNCH.store(true, std::sync::atomic::Ordering::Release);
        return json!({ "ok": true, "note": "stopping" }).to_string();
    }
    if state != 2 {
        return json!({ "ok": false, "note": "no game is running" }).to_string();
    }
    match crate::bridge::host_stop() {
        Ok(()) => json!({ "ok": true }).to_string(),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    }
}

/// The game activity's ANativeWindow handle — parked for the graphics
/// bridge phase (the JVM itself needs no surface; the renderer will).
static SURFACE: Mutex<usize> = Mutex::new(0);

/// `Launcher.gameSetSurface(handle)` — hand the window the renderer
/// draws into to the GL bridge (0 forgets it: the surface went away).
/// Answers the handle so the activity can confirm the hand-off.
pub fn game_set_surface(handle: usize) -> String {
    {
        let mut guard = SURFACE.lock().unwrap_or_else(|p| p.into_inner());
        *guard = handle;
    }
    let window = if handle == 0 { None } else { Some(handle as *mut std::ffi::c_void) };
    folamc_glbridge::host::shell_set_window(window);
    json!({ "ok": true, "surface": handle }).to_string()
}

/// The parked surface handle (0 = none handed over yet).
pub fn current_surface() -> usize {
    *SURFACE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Mark the session over (the bridge reports the exit here).
pub fn report_game_exit(reason: &str) {
    set_phase(|s| s.phase = GamePhase::Exited(reason.to_string()));
}

/// Mark the JVM alive (the bridge reports the first successful
/// `FindClass`/`main` arm).
pub fn report_game_running() {
    set_phase(|s| s.phase = GamePhase::Running);
}

// ---------------------------------------------------------------------------
// The JSON surface the UI consumes directly (bundle state etc.)
// ---------------------------------------------------------------------------

/// `Launcher.engineBundles()` — the Settings ▸ Java Android-runtimes
/// list: every catalog bundle with its install state.
pub fn engine_bundles(abi: AndroidAbi) -> String {
    let installed = engine::load_bundles();
    let mut bundles: Vec<Value> = Vec::new();
    for bundle in engine::JRE_BUNDLES.iter() {
        let state = installed.jres.get(bundle.id);
        bundles.push(json!({
            "id": bundle.id,
            "version": bundle.version,
            "installed": state.is_some() && engine::jvm_library(bundle.id, abi).is_some(),
            "size_mib": state.map(|s| s.size_mib).unwrap_or(0),
            "needed_for": needed_for_label(bundle.id),
            "download_mib": (bundle.universal.size
                + bundle.bins[engine::ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0)].size
            ) / (1024 * 1024),
        }));
    }
    json!({ "bundles": bundles }).to_string()
}

fn needed_for_label(id: &str) -> &'static str {
    match id {
        "jre-8" => "Minecraft ≤ 1.16.5",
        "jre-17" => "Minecraft 1.17 – 1.20.4",
        "jre-21" => "Minecraft 1.20.5 and newer",
        "jre-25" => "The newest Minecraft snapshots",
        _ => "",
    }
}

/// `Launcher.engineInstallStart(id, abiName)` — Settings' install
/// button; installs the runtime on a worker thread. Progress is
/// reported through `engineInstallStatus`.
static INSTALL: Mutex<Option<InstallSnapshot>> = Mutex::new(None);

#[derive(Clone)]
struct InstallSnapshot {
    id: String,
    running: bool,
    done: u64,
    total: u64,
    error: Option<String>,
}

/// `Launcher.engineInstallStatus()` — the polled install state.
pub fn engine_install_status() -> String {
    let guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
    match guard.as_ref() {
        None => json!({ "running": false, "id": "", "fraction": 0, "error": null }).to_string(),
        Some(snap) => {
            let fraction = if snap.total > 0 {
                snap.done as f64 / snap.total as f64
            } else {
                0.0
            };
            json!({
                "running": snap.running,
                "id": snap.id,
                "done": snap.done,
                "total": snap.total,
                "fraction": fraction,
                "error": snap.error,
            })
            .to_string()
        }
    }
}

/// Start a runtime install (worker thread + polled progress).
pub fn engine_install_start(id: &str, abi: AndroidAbi) -> String {
    if engine::jre_bundle(id).is_none() {
        return json!({ "error": format!("unknown runtime bundle {id:?}") }).to_string();
    }
    {
        let mut guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
        if guard.as_ref().is_some_and(|s| s.running) {
            return json!({ "error": "an install is already running" }).to_string();
        }
        *guard = Some(InstallSnapshot {
            id: id.to_string(),
            running: true,
            done: 0,
            total: 0,
            error: None,
        });
    }
    let total_bytes: u64 = {
        let bundle = engine::jre_bundle(id).expect("checked above");
        let bin = bundle.bins[engine::ALL_ABIS.iter().position(|a| *a == abi).unwrap_or(0)];
        bundle.universal.size + bin.size
    };
    {
        let mut guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(snap) = guard.as_mut() {
            snap.total = total_bytes;
        }
    }
    let id = id.to_string();
    let spawn = std::thread::Builder::new()
        .name("folamc-engine-install".into())
        .spawn(move || {
            let progress = |done: u64, total: u64| {
                let mut guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(snap) = guard.as_mut() {
                    snap.done = done;
                    snap.total = snap.total.max(total);
                }
            };
            let result = engine::install_jre_blocking(&id, abi, Some(&progress));
            let mut guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(snap) = guard.as_mut() {
                snap.running = false;
                if let Err(e) = result {
                    snap.error = Some(e.to_string());
                }
            }
        });
    if spawn.is_err() {
        let mut guard = INSTALL.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(snap) = guard.as_mut() {
            snap.running = false;
            snap.error = Some("cannot spawn the install worker".into());
        }
        return json!({ "error": "cannot spawn the install worker" }).to_string();
    }
    json!({ "ok": true }).to_string()
}

// ---------------------------------------------------------------------------
// Tests — the spec builder is pure logic; every input is host-made
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use launcher_core::java::instances::InstanceConfig;

    fn test_settings() -> LauncherSettings {
        let mut settings = LauncherSettings::default();
        settings.rust_engine.memory_mb = 2048;
        settings.java.window_width = 854;
        settings.java.window_height = 480;
        settings
    }

    fn test_content(dir: &Path) -> LaunchContent {
        // A hand-built content tree: the jars + natives + renderer files
        // exist (empty) so the builder can resolve them.
        let jars = dir.join("engine/lwjgl/3.3.3/jars");
        let natives = dir.join("engine/lwjgl/3.3.3/natives/aarch64");
        let renderers = dir.join("engine/renderers/aarch64");
        std::fs::create_dir_all(&jars).unwrap();
        std::fs::create_dir_all(&natives).unwrap();
        std::fs::create_dir_all(&renderers).unwrap();
        for name in LWJGL_CLASSPATH_ORDER {
            std::fs::write(jars.join(name), b"").unwrap();
        }
        std::fs::write(natives.join("liblwjgl.so"), b"").unwrap();
        std::fs::write(renderers.join("libgl4es_114.so"), b"").unwrap();
        LaunchContent {
            jre_id: "jre-21",
            jre_root: dir.join("engine/jres/jre-21"),
            jvm_library: Some(dir.join("engine/jres/jre-21/lib/aarch64/server/libjvm.so")),
            lwjgl_jars: jars,
            lwjgl_natives: natives,
            renderers,
        }
    }

    fn test_plan(dir: &Path) -> GamePlan {
        let instance = dir.join("my-pack");
        std::fs::create_dir_all(instance.join("minecraft/logs")).unwrap();
        // A client jar + two library jars under the LWJGL root.
        let assets = dir.join("assets/download");
        std::fs::create_dir_all(assets.join("org/lwjgl/lwjgl/3.3.3")).unwrap();
        std::fs::write(dir.join("client.jar"), b"jar").unwrap();
        std::fs::write(assets.join("org/lwjgl/lwjgl/3.3.3/lwjgl.jar"), b"jar").unwrap();
        std::fs::create_dir_all(assets.join("net/fabricmc")).unwrap();
        std::fs::write(assets.join("net/fabricmc/fabric-loader.jar"), b"jar").unwrap();

        let cfg = InstanceConfig::new_java("My Pack", "Fabric", "1.21.4", "0.16.9", 3);
        let profile = LaunchProfile {
            icon: "launcher:1".into(),
            name: "My Pack".into(),
            client_jar_file: dir.join("client.jar").to_string_lossy().to_string(),
            index: dir.join("index.json").to_string_lossy().to_string(),
            lwjgl: assets.to_string_lossy().to_string(),
            log: instance.join("minecraft/logs").to_string_lossy().to_string(),
            modloader: Some("Fabric".into()),
            modloader_version: Some("0.16.9".into()),
        };
        let account = LaunchAccount {
            username: "Steve".into(),
            uuid: "0-0-0".into(),
            access_token: "token123".into(),
            user_type: "msa",
            offline: false,
        };
        let content = test_content(dir);
        build_game_plan(
            "my-pack",
            &instance,
            &cfg,
            &profile,
            &account,
            &test_settings(),
            &content,
            AndroidAbi::Aarch64,
        )
        .unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("folamc-game-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn spec_carries_the_android_surface() {
        let dir = scratch("spec");
        let plan = test_plan(&dir);

        // Classpath order: the patched LWJGL first, the client jar right
        // after, the profile's library jars behind them.
        let cp = &plan.spec.classpath;
        assert!(cp.len() >= 14, "12 patched + client + libraries, got {}", cp.len());
        assert!(cp[0].ends_with("lwjgl.jar"), "patched LWJGL leads: {}", cp[0]);
        assert!(cp[11].ends_with("lwjgl-3.3.3-merged-modules.jar"));
        assert!(cp[12].ends_with("client.jar"), "client jar follows the patch set");
        assert!(cp.iter().any(|p| p.contains("fabric-loader.jar")));

        // Properties: os.name/os.arch (Minecraft's natives pick), the
        // renderer libname, java.home, the classpath.
        let props: Vec<_> = plan
            .spec
            .options
            .properties
            .iter()
            .cloned()
            .collect();
        let prop = |key: &str| {
            props
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert_eq!(prop("os.name"), "Linux");
        assert_eq!(prop("os.arch"), "aarch64");
        assert_eq!(prop("org.lwjgl.opengl.libname"), "libgl4es_114.so");
        assert!(prop("java.home").contains("jre-21"));
        assert!(prop("java.class.path").contains("client.jar"));

        // The heap from the mobile setting.
        assert_eq!(plan.spec.options.max_heap.to_string(), "2G");

        // Fabric boots through Knot — the desktop mapping, shared.
        assert_eq!(
            plan.spec.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );

        // Game args: the desktop's shape with absolute paths.
        let args = &plan.spec.game_args;
        let find = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .map(|i| args[i + 1].clone())
                .unwrap_or_default()
        };
        assert_eq!(find("--username"), "Steve");
        assert_eq!(find("--version"), "1.21.4");
        assert_eq!(find("--accessToken"), "token123");
        assert!(find("--gameDir").contains("my-pack/minecraft"));
        assert!(!find("--gameDir").starts_with("."));
        assert_eq!(find("--width"), "854");

        // Env: the renderer family + FOLAMC_RENDERER.
        let has = |key: &str| plan.spec.env.iter().any(|(k, _)| k == key);
        assert!(has("FOLAMC_RENDERER"));
        assert!(has("LIBGL_ES"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn asset_index_and_pre_1_6_args_match_the_desktop() {
        // No cached version JSON: the game version stands in as the
        // asset index id (the desktop's fallback rule). Hermetic: the
        // versions cache is cleared wherever the data dir resolves
        // (BASE_DIR may or may not be pinned by a parallel jni test),
        // and cleaned again at the end.
        let _ = std::fs::remove_file(config::version_json_path("1.21.4").unwrap());
        let dir = scratch("asset-index");
        let plan = test_plan(&dir);
        let args = &plan.spec.game_args;
        let index = args
            .iter()
            .position(|a| a == "--assetIndex")
            .expect("--assetIndex present");
        assert_eq!(args[index + 1], "1.21.4", "fallback id");

        // A cached version JSON with assetIndex.id: the real id wins
        // (indexes are named "17"/"legacy", not the game version). The
        // versions cache lives under the pinned data dir.
        let versions = config::assets_versions_dir().unwrap();
        std::fs::create_dir_all(&versions).unwrap();
        std::fs::write(
            versions.join("1.21.4.json"),
            br#"{"assetIndex": {"id": "17"}}"#,
        )
        .unwrap();
        let plan2 = test_plan(&dir);
        let args2 = &plan2.spec.game_args;
        let index2 = args2
            .iter()
            .position(|a| a == "--assetIndex")
            .expect("--assetIndex present");
        assert_eq!(args2[index2 + 1], "17", "the version JSON's id");

        // Pre-1.6: launchwrapper's positional command line — no modern
        // argument block at all, and the version JSON's mainClass
        // (launchwrapper's Launch) resolves as the main class.
        let cfg = InstanceConfig::new_java("Old", "Vanilla", "1.5.2", "Stable", 5);
        let instance = dir.join("old-pack");
        std::fs::create_dir_all(instance.join("minecraft/logs")).unwrap();
        let profile = LaunchProfile {
            icon: "launcher:1".into(),
            name: "Old".into(),
            client_jar_file: dir.join("client.jar").to_string_lossy().to_string(),
            index: dir.join("index.json").to_string_lossy().to_string(),
            lwjgl: dir.join("assets/download").to_string_lossy().to_string(),
            log: instance.join("minecraft/logs").to_string_lossy().to_string(),
            modloader: None,
            modloader_version: None,
        };
        let account = LaunchAccount {
            username: "Steve".into(),
            uuid: "0-0-0".into(),
            access_token: "token123".into(),
            user_type: "msa",
            offline: false,
        };
        let plan3 = build_game_plan(
            "old-pack",
            &instance,
            &cfg,
            &profile,
            &account,
            &test_settings(),
            &test_content(&dir),
            AndroidAbi::Aarch64,
        )
        .unwrap();
        let args3 = &plan3.spec.game_args;
        assert!(
            !args3.contains(&"--username".to_string()),
            "no modern block on pre-1.6: {args3:?}"
        );
        assert_eq!(args3.first().map(String::as_str), Some("Steve"));
        assert!(
            args3.iter().any(|a| a.starts_with("token:")),
            "the session token is positional"
        );
        assert!(
            plan3.spec.main_class.contains("launchwrapper")
                || plan3.spec.main_class.contains("Main"),
            "pre-1.6 main class: {}",
            plan3.spec.main_class
        );
        let _ = std::fs::remove_file(config::version_json_path("1.21.4").unwrap());
        let _ = std::fs::remove_file(config::version_json_path("1.5.2").unwrap());
    }

    #[test]
    fn offline_launches_use_a_zero_token() {
        let dir = scratch("offline");
        let mut plan = test_plan(&dir);
        plan.spec.game_args.clear();
        // (rebuild with an offline account)
        let instance = dir.join("my-pack");
        let cfg = InstanceConfig::new_java("My Pack", "Vanilla", "1.20.4", "", 1);
        let profile = LaunchProfile {
            icon: "launcher:1".into(),
            name: "My Pack".into(),
            client_jar_file: dir.join("client.jar").to_string_lossy().to_string(),
            index: String::new(),
            lwjgl: dir.join("assets/download").to_string_lossy().to_string(),
            log: String::new(),
            modloader: None,
            modloader_version: None,
        };
        let account = LaunchAccount {
            username: "Alex".into(),
            uuid: "u".into(),
            access_token: "0".into(),
            user_type: "legacy",
            offline: true,
        };
        let content = test_content(&dir);
        let plan = build_game_plan(
            "my-pack",
            &instance,
            &cfg,
            &profile,
            &account,
            &test_settings(),
            &content,
            AndroidAbi::Aarch64,
        )
        .unwrap();
        let token = plan
            .spec
            .game_args
            .windows(2)
            .find(|w| w[0] == "--accessToken")
            .map(|w| w[1].clone())
            .unwrap();
        assert_eq!(token, "0");
        // Vanilla 1.20.4 runs the vanilla main.
        assert_eq!(plan.spec.main_class, "net.minecraft.client.main.Main");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn renderer_table_maps_and_falls_back() {
        let mut settings = test_settings();
        settings.rust_engine.renderer = "opengles2".into();
        assert_eq!(resolve_renderer(&settings.rust_engine).libname, "libgl4es_114.so");
        assert!(!resolve_renderer(&settings.rust_engine).fell_back);

        settings.rust_engine.renderer = "vulkan_zink".into();
        let zink = resolve_renderer(&settings.rust_engine);
        assert!(zink.fell_back, "zink is not shipped yet — falls back");
        assert_eq!(zink.libname, "libgl4es_114.so");
        assert_eq!(zink.id, "vulkan_zink");

        // The user's KEY=VALUE overrides ride along.
        settings.rust_engine.renderer = "opengles2".into();
        settings.rust_engine.renderer_env = "LIBGL_NOERROR=1\n\n# comment\nBAD".into();
        let choice = resolve_renderer(&settings.rust_engine);
        assert!(choice.env.iter().any(|(k, v)| k == "LIBGL_NOERROR" && v == "1"));
        assert!(!choice.env.iter().any(|(k, _)| k == "BAD"));

        // Hand-edited unknown ids fall back too.
        settings.rust_engine.renderer = "from_the_future".into();
        assert!(resolve_renderer(&settings.rust_engine).fell_back);
    }

    #[test]
    fn status_answers_the_idle_shape() {
        let status = game_status();
        let value: Value = serde_json::from_str(&status).unwrap();
        assert_eq!(value["phase"], "idle");
        assert_eq!(value["running"], false);

        let log = game_log_tail(64);
        let value: Value = serde_json::from_str(&log).unwrap();
        assert!(value["lines"].as_array().unwrap().is_empty());
    }

    #[test]
    fn extra_env_parses_key_value_lines() {
        assert_eq!(
            extra_env("A=1\nB = 2\n\n#c\nD=\n=E\nF = "),
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "2".to_string()),
            ]
        );
    }
}
