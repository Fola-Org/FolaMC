//! The Java launch pipeline: `<instancename>.json` profiles, the
//! online/offline account decision, and spawning the game process.
//!
//! Every instance folder carries a `<instancename>.json` beside the
//! launcher's own `instance.json` — the file the user can customise
//! (the details page's visual editor writes it, the Play flow reads it):
//!
//! ```json
//! {
//!   "vanilla-1-0": {
//!     "ICON": "launcher:2",
//!     "NAME": "Vanilla 1.0",
//!     "CLIENT_JAR_FILE": ".../assets/download/com/mojang/minecraft/1.21.4/minecraft-1.21.4.jar",
//!     "INDEX": ".../assets/indexes/1.21.4.json",
//!     "LWJGL": ".../assets/download",
//!     "LOG": ".../instances/vanilla-1-0/minecraft/logs"
//!   }
//! }
//! ```
//!
//! `ICON` is either one of the four launcher-made presets (`launcher:1`
//! .. `launcher:4`) or the path of an existing icon file (png / svg /
//! ico). The launcher writes these defaults the first time the instance
//! is opened in the editor or launched; after that the file is the
//! user's — their edits survive.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::BTreeMap;
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config;
use crate::data::{self, JavaSettings};
use crate::deps;
use crate::downloads;
use crate::java::instances::InstanceConfig;
use crate::java::{javamanager, loaders::LoaderKind};

// ─── The launcher-made icon presets ─────────────────────────────────────────

/// One of the four `launcher:N` icon presets the launcher itself offers.
#[derive(Clone, Copy, Debug)]
pub struct LauncherIconPreset {
    /// The value stored in `ICON` (`launcher:N`).
    pub id: &'static str,
    /// The preset's Material symbol name.
    pub symbol: &'static str,
    /// The preset's background colour (0xRRGGBB).
    pub bg: u32,
}

/// The four presets. `1..=4` index into this table (`launcher:1` …).
pub const LAUNCHER_ICON_PRESETS: [LauncherIconPreset; 4] = [
    LauncherIconPreset {
        id: "launcher:1",
        symbol: "deployed_code",
        bg: 0x6750A4,
    },
    LauncherIconPreset {
        id: "launcher:2",
        symbol: "cube",
        bg: 0xB3261E,
    },
    LauncherIconPreset {
        id: "launcher:3",
        symbol: "stadia_controller",
        bg: 0x00696E,
    },
    LauncherIconPreset {
        id: "launcher:4",
        symbol: "smart_toy",
        bg: 0x7D5260,
    },
];

/// Resolve an `ICON` value: a `launcher:N` preset → `(symbol, bg)`;
/// any other value is a user icon file path.
pub fn resolve_icon(icon: &str) -> IconRef {
    if let Some(rest) = icon.strip_prefix("launcher:") {
        if let Ok(idx) = rest.trim().parse::<usize>() {
            if (1..=LAUNCHER_ICON_PRESETS.len()).contains(&idx) {
                let preset = &LAUNCHER_ICON_PRESETS[idx - 1];
                return IconRef::Preset {
                    symbol: preset.symbol,
                    bg: preset.bg,
                };
            }
        }
    }
    IconRef::File(PathBuf::from(icon))
}

/// What an `ICON` value resolved to.
#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Preset { symbol: &'static str, bg: u32 },
    File(PathBuf),
}

// ─── The `<instancename>.json` profile ──────────────────────────────────────

/// The per-instance launch profile stored in `<instancename>.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LaunchProfile {
    /// `launcher:1` .. `launcher:4`, or a path to a png / svg / ico.
    #[serde(rename = "ICON")]
    pub icon: String,
    /// The instance's display name.
    #[serde(rename = "NAME")]
    pub name: String,
    /// The client jar to launch (the version file).
    #[serde(rename = "CLIENT_JAR_FILE")]
    pub client_jar_file: String,
    /// The asset index the game runs with.
    #[serde(rename = "INDEX")]
    pub index: String,
    /// The libraries root (LWJGL + loader jars live under it, Maven-style).
    #[serde(rename = "LWJGL")]
    pub lwjgl: String,
    /// Where the game's logs go (defaults to `<instance>/minecraft/logs`).
    #[serde(rename = "LOG")]
    pub log: String,
    /// The modloader this instance launches with ("Vanilla", "Fabric",
    /// "Quilt", "NeoForge", "Forge") — how modloaders work: the loader
    /// jar + its companion libraries live under the LWJGL libraries root
    /// (Maven-style, see `java/loaders.rs`), the classpath picks them up,
    /// and the loader's own main class replaces the vanilla one.
    #[serde(rename = "MODLOADER", default)]
    pub modloader: Option<String>,
    /// The modloader's version ("0.16.9", "21.1.77", …; empty = Vanilla).
    #[serde(rename = "MODLOADER_VERSION", default)]
    pub modloader_version: Option<String>,
}

impl LaunchProfile {
    /// All fields trimmed (the editor writes what the user typed).
    pub fn trimmed(mut self) -> Self {
        self.icon = self.icon.trim().to_string();
        self.name = self.name.trim().to_string();
        self.client_jar_file = self.client_jar_file.trim().to_string();
        self.index = self.index.trim().to_string();
        self.lwjgl = self.lwjgl.trim().to_string();
        self.log = self.log.trim().to_string();
        self.modloader = self
            .modloader
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.modloader_version = self
            .modloader_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self
    }

    /// The loader a launch runs: the profile's MODLOADER, falling back to
    /// the instance config's loader (profiles written before the field
    /// existed).
    pub fn loader_label(&self, cfg: &InstanceConfig) -> String {
        self.modloader.clone().unwrap_or_else(|| cfg.loader.clone())
    }

    /// The loader version a launch records (profile first, then config).
    pub fn loader_version(&self, cfg: &InstanceConfig) -> String {
        self.modloader_version
            .clone()
            .unwrap_or_else(|| cfg.loader_version.clone())
    }
}

/// The `<instancename>.json` file name: the instance folder's own name.
fn profile_filename(instance_dir: &Path) -> Result<String> {
    let name = instance_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("instance folder has no name"))?;
    Ok(format!("{name}.json"))
}

/// The profile file's path inside the instance folder.
pub fn profile_path(instance_dir: &Path) -> Result<PathBuf> {
    Ok(instance_dir.join(profile_filename(instance_dir)?))
}

/// The launcher-computed default profile for an instance (what gets
/// written the first time the file does not exist yet).
pub fn default_profile(instance_dir: &Path, cfg: &InstanceConfig) -> LaunchProfile {
    let icon = if let Some(image) = cfg.icon_image.as_deref().filter(|s| !s.is_empty()) {
        image.to_string()
    } else {
        let preset = 1 + (cfg.icon_seed % LAUNCHER_ICON_PRESETS.len() as u32);
        format!("launcher:{preset}")
    };
    let client_jar_file = downloads::client_jar_dest(&cfg.game_version)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let index = config::assets_indexes_dir()
        .map(|d| d.join(format!("{}.json", cfg.game_version)))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let lwjgl = config::assets_download_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let log = instance_dir
        .join("minecraft")
        .join("logs")
        .to_string_lossy()
        .to_string();
    LaunchProfile {
        icon,
        name: cfg.name.clone(),
        client_jar_file,
        index,
        lwjgl,
        log,
        modloader: Some(cfg.loader.clone()).filter(|l| !l.is_empty()),
        modloader_version: Some(cfg.loader_version.clone())
            .filter(|v| !v.is_empty() && v != "Stable"),
    }
}

/// Read the instance's `<instancename>.json` — `None` when the file does
/// not exist (or holds no entry for this instance).
pub fn read_profile(instance_dir: &Path) -> Option<LaunchProfile> {
    let path = profile_path(instance_dir).ok()?;
    let raw = std::fs::read_to_string(&path).ok()?;
    let map: BTreeMap<String, LaunchProfile> = serde_json::from_str(&raw).ok()?;
    let key = profile_filename(instance_dir).ok()?;
    let file_stem = key.trim_end_matches(".json").to_string();
    // The entry is keyed by the folder name; accept the first entry when
    // the key drifted (a hand-renamed folder still opens).
    map.get(&file_stem).or_else(|| map.values().next()).cloned()
}

/// Read the profile, writing the launcher-computed defaults first when
/// the file does not exist yet. From then on the file is the user's —
/// their edits survive.
pub fn load_or_init_profile(instance_dir: &Path, cfg: &InstanceConfig) -> Result<LaunchProfile> {
    if let Some(existing) = read_profile(instance_dir) {
        return Ok(existing);
    }
    let profile = default_profile(instance_dir, cfg);
    save_profile(instance_dir, &profile)?;
    Ok(profile)
}

/// Write the profile as `{ "<folder name>": { … } }`.
pub fn save_profile(instance_dir: &Path, profile: &LaunchProfile) -> Result<()> {
    let path = profile_path(instance_dir)?;
    let key = profile_filename(instance_dir)?;
    let file_stem = key.trim_end_matches(".json").to_string();
    // Preserve any other entries (the file is a map keyed by instance).
    let mut map: Map<String, serde_json::Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    map.insert(
        file_stem,
        serde_json::to_value(profile.clone().trimmed())
            .context("serialising the launch profile")?,
    );
    std::fs::create_dir_all(instance_dir)?;
    let json = serde_json::to_string_pretty(&map)?;
    std::fs::write(&path, format!("{json}\n"))?;
    Ok(())
}

// ─── Connection + account ───────────────────────────────────────────────────

/// Quick connectivity probe: TCP to Mojang's meta host, then a raw-IP
/// fallback. Both failing inside ~2 s each = offline.
pub fn internet_online() -> bool {
    for (host, port) in [("launchermeta.mojang.com", 443u16), ("1.1.1.1", 53u16)] {
        if let Ok(mut addrs) = (host, port).to_socket_addrs() {
            if let Some(addr) = addrs.next() {
                if std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok() {
                    return true;
                }
            }
        }
    }
    false
}

/// The account a launch runs as.
#[derive(Clone, Debug)]
pub struct LaunchAccount {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    /// `msa`, `legacy` (offline / Ely.By sessions).
    pub user_type: &'static str,
    /// True when this launch runs offline (no connectivity).
    pub offline: bool,
}

/// The active account as-is, without touching the network.
pub fn active_launch_account(offline: bool) -> Option<LaunchAccount> {
    let kind = data::active_account_kind()?;
    let session = crate::auth::load_session().ok()?;
    if session.username.is_empty() {
        return None;
    }
    Some(LaunchAccount {
        username: session.username,
        uuid: session.uuid,
        access_token: session.mc_access_token.clone(),
        user_type: if kind == "microsoft" { "msa" } else { "legacy" },
        offline,
    })
}

/// Refresh the active Microsoft account (device-flow tokens expire hourly;
/// the refresh token buys a fresh access token before every online
/// launch). Non-Microsoft (Ely.By / offline) sessions pass through as-is.
pub fn refresh_active_account_blocking() -> Result<LaunchAccount> {
    let kind = data::active_account_kind();
    let session = crate::auth::load_session()?;
    if session.username.is_empty() {
        anyhow::bail!("No account is signed in. Add one in Settings ▸ Accounts first.");
    }
    if kind.as_deref() == Some("microsoft") && !session.ms_refresh_token.is_empty() {
        match crate::auth::refresh_session_blocking(&session.ms_refresh_token) {
            Ok(fresh) => {
                let _ = crate::auth::save_session(&fresh);
                return Ok(LaunchAccount {
                    username: fresh.username,
                    uuid: fresh.uuid,
                    access_token: fresh.mc_access_token,
                    user_type: "msa",
                    offline: false,
                });
            }
            // A failed refresh (server down, token revoked) must not stop
            // the launch when a still-valid access token exists — the
            // game itself rejects it if it really is stale.
            Err(e) => {
                tracing::warn!("Microsoft refresh failed, launching with the cached token: {e}");
            }
        }
    }
    Ok(LaunchAccount {
        username: session.username,
        uuid: session.uuid,
        access_token: session.mc_access_token,
        user_type: if kind.as_deref() == Some("microsoft") {
            "msa"
        } else {
            "legacy"
        },
        offline: false,
    })
}

/// Create + persist an offline profile for this launch (the offline flow
/// after "no internet" — the user confirms the name and plays).
pub fn offline_account_named(username: &str) -> Result<LaunchAccount> {
    let username = username.trim();
    if username.is_empty() {
        anyhow::bail!("Enter a player name for the offline profile.");
    }
    let uuid = uuid::Uuid::new_v4().to_string();
    data::save_offline_session(username, &uuid)?;
    Ok(LaunchAccount {
        username: username.to_string(),
        uuid,
        access_token: "0".to_string(),
        user_type: "legacy",
        offline: true,
    })
}

// ─── The launch plan + process ──────────────────────────────────────────────

/// Everything the spawned java command needs.
#[derive(Clone, Debug)]
pub struct LaunchPlan {
    /// The java executable (or a wrapper that ends up running it).
    pub java_exe: PathBuf,
    /// JVM-level arguments (heap, encoding, the user's custom args).
    pub jvm_args: Vec<String>,
    /// The classpath: client jar + every jar under the LWJGL root.
    pub classpath: Vec<PathBuf>,
    /// The main class to run.
    pub main_class: String,
    /// Program arguments (`--username …`).
    pub args: Vec<String>,
    /// The game's working directory (the instance's `minecraft/` folder —
    /// the home the jar runs in).
    pub cwd: PathBuf,
}

/// Resolve the java executable for an instance: the instance's own
/// override, the pinned managed install, the settings' custom path, the
/// per-major pinned executable, the matching managed install, the first
/// managed install, then a detected system Java (JAVA_HOME / PATH / common
/// install folders).
pub fn resolve_java_exe(cfg: &InstanceConfig, settings: &JavaSettings) -> Result<PathBuf> {
    if let Some(path) = cfg.java_path.as_deref().filter(|p| !p.is_empty()) {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Ok(p);
        }
    }
    if !settings.pinned_java_provider.is_empty() && !settings.pinned_java_version.is_empty() {
        if let Some(exe) = javamanager::installed_java_exe(
            &settings.pinned_java_provider,
            &settings.pinned_java_version,
        ) {
            return Ok(exe);
        }
    }
    if !settings.java_path.is_empty() {
        let p = PathBuf::from(&settings.java_path);
        if p.is_file() {
            return Ok(p);
        }
    }

    let required = crate::java::catalog::java_major_for_version(&cfg.game_version);

    // Per-major pinned executable ("Pinned Java Installations" in Settings).
    if let Some(major) = required {
        if let Some(path) = settings.pinned_java_paths.get(&major.to_string()) {
            let p = PathBuf::from(path.trim());
            if p.is_file() && javamanager::probe_java_info(&p).is_some() {
                return Ok(p);
            }
        }
    }

    if settings.auto_pick_runtime {
        // Prefer an installed managed runtime that matches the game's Java
        // major; fall back to any managed runtime, then a detected system Java.
        if let Ok(downloaded) = javamanager::load_downloaded() {
            if let Ok(root) = javamanager::manager_root() {
                let mut any_managed: Option<PathBuf> = None;
                for provider in javamanager::PROVIDERS {
                    let Some(map) = downloaded.java.installed.get(provider) else {
                        continue;
                    };
                    for (key, entry) in map {
                        let Some(exe) = javamanager::find_java_exe(&root.join(&entry.location))
                        else {
                            continue;
                        };
                        let major = javamanager::java_major(&entry.version)
                            .or_else(|| javamanager::java_major(key));
                        if required.is_some() && major == required {
                            return Ok(exe);
                        }
                        if any_managed.is_none() {
                            any_managed = Some(exe);
                        }
                    }
                }
                if let Some(exe) = any_managed {
                    return Ok(exe);
                }
            }
        }
        if let Some(major) = required {
            if let Some((path, _, _)) = javamanager::detect_java_for_major(major) {
                return Ok(path);
            }
        }
        if let Some((path, _, _)) = javamanager::detect_any_java() {
            return Ok(path);
        }
    }
    deps::find_java_runtime().ok_or_else(|| {
        anyhow!("No Java runtime found — install one in Settings ▸ Java, or set JAVA_HOME.")
    })
}

/// Collect every `.jar` under `dir`, recursively, sorted and de-duplicated.
fn jars_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The main class per loader: Fabric / Quilt boot through their Knot
/// client mains; Vanilla (and, best-effort, Forge / NeoForge before the
/// engine's processor pipeline lands) runs the vanilla main. Shared
/// with the Android engine's launch pipeline (game.rs).
pub fn main_class_for(loader: LoaderKind) -> &'static str {
    match loader {
        LoaderKind::Fabric => "net.fabricmc.loader.impl.launch.knot.KnotClient",
        LoaderKind::Quilt => "org.quiltmc.loader.impl.launch.knot.QuiltClient",
        LoaderKind::Vanilla | LoaderKind::Forge | LoaderKind::NeoForge => {
            "net.minecraft.client.main.Main"
        }
    }
}

/// Build the launch plan from the instance, the user's `<instancename>.json`
/// profile and the account the flow resolved. The instance folder is the
/// jar's home: `--gameDir` (and the process cwd) is `<instance>/minecraft`.
pub fn build_launch_plan(
    instance_dir: &Path,
    cfg: &InstanceConfig,
    profile: &LaunchProfile,
    account: &LaunchAccount,
    settings: &JavaSettings,
) -> Result<LaunchPlan> {
    let instance_dir = instance_dir
        .canonicalize()
        .unwrap_or_else(|_| instance_dir.to_path_buf());
    let client_jar = PathBuf::from(&profile.client_jar_file);
    anyhow::ensure!(
        client_jar.is_file(),
        "The client jar is missing: {} — run Prepare first",
        profile.client_jar_file
    );

    // Classpath: the client jar first, then every jar under the LWJGL
    // root (the shared libraries tree — loader jars, their companions
    // and LWJGL itself all live there, Maven-style).
    let mut classpath = vec![client_jar.clone()];
    let lwjgl_root = PathBuf::from(&profile.lwjgl);
    if lwjgl_root.is_dir() {
        classpath.extend(jars_under(&lwjgl_root));
    }

    // JVM args: heap (unless the user opted for Java's default), the
    // encoding Minecraft needs, then any custom args verbatim.
    let mut jvm_args = vec!["-Dfile.encoding=UTF-8".to_string()];
    if !settings.memory_auto {
        if settings.min_memory_mb > 0 {
            jvm_args.push(format!("-Xms{}M", settings.min_memory_mb));
        }
        if settings.max_memory_mb > 0 {
            jvm_args.push(format!("-Xmx{}M", settings.max_memory_mb));
        }
    }
    jvm_args.extend(settings.custom_args.split_whitespace().map(str::to_string));

    let cwd = instance_dir.join("minecraft");
    std::fs::create_dir_all(&cwd)
        .with_context(|| format!("creating the game dir {}", cwd.display()))?;
    std::fs::create_dir_all(&cwd.join("logs"))
        .with_context(|| format!("creating the log dir {}", cwd.join("logs").display()))?;

    let assets_dir = config::assets_dir()?;
    let index_id = cfg.game_version.clone();

    // The modloader this launch uses: the profile's MODLOADER field wins
    // (the user may have switched it in the editor); older profiles fall
    // back to the instance config's loader. Fabric / Quilt boot through
    // their Knot mains, which then bring in the loader jars from the
    // classpath (all under the LWJGL root, Maven-style).
    let loader = LoaderKind::from_label(&profile.loader_label(cfg));
    let mut args = vec![
        "--username".to_string(),
        account.username.clone(),
        "--version".to_string(),
        cfg.game_version.clone(),
        "--gameDir".to_string(),
        ".".to_string(),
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
    ];
    if settings.window_width > 0 && settings.window_height > 0 {
        args.push("--width".into());
        args.push(settings.window_width.to_string());
        args.push("--height".into());
        args.push(settings.window_height.to_string());
    }

    Ok(LaunchPlan {
        java_exe: resolve_java_exe(cfg, settings)?,
        jvm_args,
        classpath,
        main_class: main_class_for(loader).to_string(),
        args,
        cwd,
    })
}

/// The full command line a plan runs (the console shows it on launch).
pub fn plan_command(plan: &LaunchPlan) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = write!(out, "{}", plan.java_exe.to_string_lossy());
    for arg in &plan.jvm_args {
        let _ = write!(out, " {arg}");
    }
    let _ = write!(out, " -cp");
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath: Vec<String> = plan
        .classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let _ = write!(out, " \"{}\"", classpath.join(separator));
    let _ = write!(out, " {}", plan.main_class);
    for arg in &plan.args {
        let _ = write!(out, " {arg}");
    }
    out
}

/// Spawn the game: the java process with piped stdout / stderr (the
/// console tab streams them), cwd = the instance's `minecraft/` folder.
/// The optional wrapper (`gamemoderun`, `mangohud`, `prime-run`, …)
/// prefixes the java call.
pub fn spawn_game(
    plan: &LaunchPlan,
    wrapper: Option<&str>,
) -> std::io::Result<std::process::Child> {
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath: Vec<String> = plan
        .classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();

    let mut cmd = std::process::Command::new(plan.java_exe.clone());
    if let Some(wrapper) = wrapper.filter(|w| !w.trim().is_empty()) {
        // A wrapper replaces the program; java becomes its first args.
        let mut wrapped = std::process::Command::new(wrapper.trim());
        wrapped.arg(&plan.java_exe);
        cmd = wrapped;
    }
    cmd.args(&plan.jvm_args)
        .arg("-cp")
        .arg(classpath.join(separator))
        .arg(&plan.main_class)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null());
    cmd.spawn()
}

/// The settings' launch wrapper: `gamemoderun` when GameMode is on,
/// `mangohud` when MangoHUD is on (Linux), else the custom wrapper.
pub fn launch_wrapper(settings: &JavaSettings) -> Option<String> {
    let mut wrapper = settings.launch_wrapper.trim().to_string();
    if cfg!(target_os = "linux") {
        if settings.gamemode {
            wrapper = "gamemoderun".into();
        } else if settings.mangohud {
            wrapper = "mangohud".into();
        }
    }
    (!wrapper.is_empty()).then_some(wrapper)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile_json() -> String {
        r#"{
  "vanilla-1-0": {
    "ICON": "launcher:2",
    "NAME": "Vanilla 1.0",
    "CLIENT_JAR_FILE": "/x/minecraft-1.21.4.jar",
    "INDEX": "/x/1.21.4.json",
    "LWJGL": "/x/download",
    "LOG": "/x/logs"
  }
}"#
        .to_string()
    }

    #[test]
    fn profile_round_trips_the_custom_key_format() {
        let dir = std::env::temp_dir().join(format!("folamc-test-{}", std::process::id()));
        let instance = dir.join("vanilla-1-0");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::write(instance.join("vanilla-1-0.json"), profile_json()).unwrap();

        let profile = read_profile(&instance).expect("reads the file");
        assert_eq!(profile.icon, "launcher:2");
        assert_eq!(profile.name, "Vanilla 1.0");
        assert_eq!(profile.client_jar_file, "/x/minecraft-1.21.4.jar");

        save_profile(&instance, &profile).unwrap();
        let again = read_profile(&instance).expect("reads it back");
        assert_eq!(profile, again);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn icon_values_resolve_to_presets_or_files() {
        assert!(matches!(resolve_icon("launcher:1"), IconRef::Preset { .. }));
        assert!(matches!(resolve_icon("launcher:4"), IconRef::Preset { .. }));
        assert!(matches!(resolve_icon("launcher:9"), IconRef::File(_)));
        assert!(matches!(
            resolve_icon("/home/z/icons/cool.png"),
            IconRef::File(_)
        ));
    }

    #[test]
    fn default_profile_uses_the_shared_layout() {
        let dir = std::env::temp_dir().join(format!("folamc-default-{}", std::process::id()));
        let instance = dir.join("my-pack");
        std::fs::create_dir_all(&instance).unwrap();
        let cfg = InstanceConfig::new_java("My Pack", "Fabric", "1.21.4", "0.16.9", 7);
        let profile = default_profile(&instance, &cfg);
        assert!(profile.icon.starts_with("launcher:"));
        assert!(profile.name == "My Pack");
        assert!(profile.client_jar_file.contains("minecraft"));
        assert!(profile.index.contains("1.21.4.json"));
        assert!(profile.lwjgl.ends_with("download"));
        assert!(profile.log.ends_with("my-pack/minecraft/logs"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn modloader_fields_round_trip_and_fall_back() {
        // The MODLOADER keys persist and old files fall back to the
        // instance config's loader.
        let dir = std::env::temp_dir().join(format!("folamc-loader-{}", std::process::id()));
        let instance = dir.join("modded");
        std::fs::create_dir_all(&instance).unwrap();
        let mut profile = default_profile(
            &instance,
            &InstanceConfig::new_java("Modded", "Fabric", "1.21.4", "0.16.9", 1),
        );
        assert_eq!(
            profile.loader_label(&InstanceConfig::new_java("m", "Vanilla", "1.21.4", "", 0)),
            "Fabric"
        );
        assert_eq!(
            profile.loader_version(&InstanceConfig::new_java("m", "Fabric", "1.21.4", "", 0)),
            "0.16.9"
        );

        // The user switches the instance to Quilt in the editor.
        profile.modloader = Some("Quilt".into());
        profile.modloader_version = Some("0.29.0-beta.1".into());
        save_profile(&instance, &profile).unwrap();
        let back = read_profile(&instance).unwrap();
        assert_eq!(back.modloader.as_deref(), Some("Quilt"));
        assert_eq!(back.modloader_version.as_deref(), Some("0.29.0-beta.1"));

        // A pre-MODLOADER profile (old file) still parses and falls back.
        let legacy = r#"{ "modded": { "ICON": "launcher:1", "NAME": "Modded",
            "CLIENT_JAR_FILE": "/x.jar", "INDEX": "/i.json", "LWJGL": "/l", "LOG": "/g" } }"#;
        std::fs::write(instance.join("modded.json"), legacy).unwrap();
        let old = read_profile(&instance).unwrap();
        assert!(old.modloader.is_none());
        assert_eq!(
            old.loader_label(&InstanceConfig::new_java(
                "m", "NeoForge", "1.21.4", "21.1.77", 0
            )),
            "NeoForge"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
