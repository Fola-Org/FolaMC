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
//!     "INDEX": ".../assets/indexes/19.json",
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
/// The symbols must exist in the pinned Material Symbols catalog — `cube`
/// is NOT one (it logged "Material symbol `cube` is not in the catalog"
/// every frame and rendered the fallback glyph); `view_in_ar` is the
/// 3D-box symbol the red preset meant.
pub const LAUNCHER_ICON_PRESETS: [LauncherIconPreset; 4] = [
    LauncherIconPreset {
        id: "launcher:1",
        symbol: "deployed_code",
        bg: 0x6750A4,
    },
    LauncherIconPreset {
        id: "launcher:2",
        symbol: "view_in_ar",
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
    /// The libraries root: loader jars Maven-style, LWJGL in
    /// `LWJGL/<version>/`.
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
    let index = crate::java::assets::index_path(&cfg.game_version)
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
#[cfg(feature = "offline-login")]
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
    /// The classpath: client jar + [`library_classpath`].
    pub classpath: Vec<PathBuf>,
    /// The main class to run.
    pub main_class: String,
    /// Program arguments (`--username …`).
    pub args: Vec<String>,
    /// The game's working directory (the instance's `minecraft/` folder —
    /// the home the jar runs in).
    pub cwd: PathBuf,
    /// Environment overrides the game process starts with — the pre-1.6
    /// Windows leg of the data-dir redirect (APPDATA pointed inside the
    /// instance, where the jar reads it; modern launches and other OSes
    /// carry none).
    pub env: Vec<(String, String)>,
    /// The local MinecraftResources gateway a pre-1.6 launch runs with —
    /// `None` for every modern version. The console stops it when the
    /// game exits; it also self-exits after a quiet window.
    pub legacy_gateway: Option<crate::java::legacy_gateway::LegacyGateway>,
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

/// The library jars a launch of `version` puts on the classpath: every jar
/// under `root`, but of LWJGL only the version's own files — mixed LWJGL
/// versions break the game. The whole tree is used for a custom folder
/// without that full set, and while the version JSON is not cached.
pub fn library_classpath(root: &Path, version: &str) -> Vec<PathBuf> {
    let mut jars = jars_under(root);
    if let Some(lwjgl) = downloads::lwjgl_jars(root, version) {
        jars.retain(|path| !downloads::is_lwjgl_path(root, path));
        jars.extend(lwjgl);
        jars.sort();
        jars.dedup();
    }
    jars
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

/// Is this a pre-1.6 game id ("1.5.2", "1.0", old snapshots like "13w02a",
/// "b1.8.1", "a1.2.6", "rd-132211")? Those versions boot through
/// `net.minecraft.launchwrapper.Launch` with positional-arg command lines
/// — `net.minecraft.client.main.Main` didn't exist yet.
pub fn version_is_pre_1_6(version: &str) -> bool {
    let v = version.trim();
    // Classic release ids: "1.<minor>[.<patch>]".
    let mut parts = v.split('.');
    if let (Some("1"), Some(minor)) = (parts.next(), parts.next()) {
        let minor: String = minor
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(minor) = minor.parse::<u32>() {
            return minor < 6;
        }
    }
    // Old snapshot ids are YYwWW[a-c]. 1.6 shipped in July 2013 (13w26),
    // so every earlier year — and 13w20 down — is pre-1.6.
    if v.len() >= 5 {
        let b = v.as_bytes();
        if b[0].is_ascii_digit() && b[1].is_ascii_digit() && b[2] == b'w' {
            let year = (b[0] - b'0') as u32 * 10 + (b[1] - b'0') as u32;
            let week: String = v[3..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(week) = week.parse::<u32>() {
                return year < 13 || (year == 13 && week <= 20);
            }
        }
    }
    // Beta / alpha / classic / pre-classic ids.
    v.starts_with("b1") || v.starts_with("a1") || v.starts_with("c0") || v.starts_with("rd-")
}

/// 1.13 was the LWJGL 3 switch: from there on the natives dir is also
/// advertised as `org.lwjgl.librarypath` (LWJGL 3 looks there first).
fn version_at_least_1_13(version: &str) -> bool {
    let mut parts = version.trim().split('.');
    let (Some("1"), Some(minor)) = (parts.next(), parts.next()) else {
        return true; // unknown ids: assume modern
    };
    let minor: String = minor
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    minor.parse::<u32>().map(|m| m >= 13).unwrap_or(true)
}

/// The main class a launch runs: the loader's own main for Fabric /
/// Quilt; otherwise the version's package JSON `mainClass` (Mojang names
/// `net.minecraft.launchwrapper.Launch` for every pre-1.6 version,
/// `net.minecraft.client.main.Main` after), with the era heuristic as
/// the fallback when the package JSON was never cached.
pub fn resolve_main_class(loader: LoaderKind, version: &str) -> String {
    match loader {
        LoaderKind::Fabric | LoaderKind::Quilt => main_class_for(loader).to_string(),
        LoaderKind::Vanilla | LoaderKind::Forge | LoaderKind::NeoForge => {
            if let Some(json) = crate::downloads::cached_version_json(version) {
                if let Some(main) = json
                    .get("mainClass")
                    .and_then(|m| m.as_str())
                    .filter(|m| !m.is_empty())
                {
                    return main.to_string();
                }
            }
            if version_is_pre_1_6(version) {
                "net.minecraft.launchwrapper.Launch".to_string()
            } else {
                main_class_for(loader).to_string()
            }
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

    // Classpath: the client jar first, then the jars under the LWJGL
    // root (the shared libraries tree — the version's own libraries,
    // loader jars and their companions live there Maven-style, LWJGL in
    // `LWJGL/<version>/`). The client jar is often also inside the tree, so the
    // whole list is de-duplicated by canonical path — a jar twice on
    // `-cp` is noise in the console line and hides real problems.
    let mut classpath = vec![client_jar.clone()];
    let lwjgl_root = PathBuf::from(&profile.lwjgl);
    if lwjgl_root.is_dir() {
        classpath.extend(library_classpath(&lwjgl_root, &cfg.game_version));
    }
    let mut seen = std::collections::HashSet::new();
    classpath.retain(|p| {
        let key = p
            .canonicalize()
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .to_string();
        seen.insert(key)
    });

    // JVM args: heap (unless the user opted for Java's default), the
    // encoding Minecraft needs, the log4shell hardening (old versions
    // ship vulnerable log4j2 builds), then any custom args verbatim.
    let mut jvm_args = vec![
        "-Dfile.encoding=UTF-8".to_string(),
        "-Dlog4j2.formatMsgNoLookups=true".to_string(),
    ];
    if !settings.memory_auto {
        if settings.min_memory_mb > 0 {
            jvm_args.push(format!("-Xms{}M", settings.min_memory_mb));
        }
        if settings.max_memory_mb > 0 {
            jvm_args.push(format!("-Xmx{}M", settings.max_memory_mb));
        }
    }
    // The natives: extracted from the cached per-OS natives jars into
    // the instance's own folder (see ensure_launch_dependencies). Present
    // for every version that has natives in its package JSON.
    let natives_dir = extract_natives(&instance_dir, &cfg.game_version);
    if let Some(dir) = &natives_dir {
        jvm_args.push(format!(
            "-Djava.library.path={}",
            dir.to_string_lossy()
        ));
        if version_at_least_1_13(&cfg.game_version) {
            jvm_args.push(format!(
                "-Dorg.lwjgl.librarypath={}",
                dir.to_string_lossy()
            ));
        }
    }
    jvm_args.extend(settings.custom_args.split_whitespace().map(str::to_string));

    let cwd = instance_dir.join("minecraft");
    std::fs::create_dir_all(&cwd)
        .with_context(|| format!("creating the game dir {}", cwd.display()))?;
    std::fs::create_dir_all(&cwd.join("logs"))
        .with_context(|| format!("creating the log dir {}", cwd.join("logs").display()))?;

    let assets_dir = config::assets_dir()?;

    // The pre-1.6 sound fix — and the data-dir redirect that comes with
    // it. Those versions IGNORE launchwrapper's --gameDir: the 1.0–1.5.2
    // jar resolves its data folder itself (`Minecraft.b()` in the jar —
    // `System.getProperty("user.home")` on Linux/macOS,
    // `System.getenv("APPDATA")` on Windows), so the instance's
    // `minecraft/` folder never held saves, options or the `resources/`
    // pack the old sound system boots from, and the game ran silent
    // against the dead MinecraftResources bucket. The plan redirects
    // the game's own resolution into the instance (user.home / APPDATA
    // → <instance>/mcdata), migrates any world the pre-fix launches left
    // in the real home, syncs the sound pack into the folder the game
    // actually reads, and starts the local bucket gateway so the
    // hardcoded S3 listing resolves to this machine — the boot installs
    // every sound with no exception, no stack trace.
    let mut env: Vec<(String, String)> = Vec::new();
    let mut legacy_gateway = None;
    if version_is_pre_1_6(&cfg.game_version) {
        let game_home = redirect_legacy_game_home(&instance_dir, &mut jvm_args, &mut env);
        migrate_legacy_vanilla_home(&game_home);
        if let Err(e) =
            crate::java::assets::sync_legacy_resources_blocking(&game_home, &cfg.game_version)
        {
            tracing::warn!("legacy resources sync failed (sounds may be missing): {e:#}");
        }
        match crate::java::legacy_gateway::LegacyGateway::start(game_home.join("resources")) {
            Ok(gateway) => {
                jvm_args.extend(gateway.proxy_args());
                legacy_gateway = Some(gateway);
            }
            Err(e) => tracing::warn!(
                "the legacy sound gateway could not start ({e}) \
                 — the game falls back to the synced resources folder"
            ),
        }
        // The 2026-12-23 sync wrote the pack into
        // <instance>/minecraft/resources — the folder the game never
        // read. Drop it so a stale ~50 MB copy isn't left beside every
        // instance.
        let _ = std::fs::remove_dir_all(cwd.join("resources"));
    }

    // The window icons VanillaTweakInjector reads at boot (see the fn).
    ensure_window_icons(&assets_dir);

    // The modloader this launch uses: the profile's MODLOADER field wins
    // (the user may have switched it in the editor); older profiles fall
    // back to the instance config's loader. Fabric / Quilt boot through
    // their Knot mains, which then bring in the loader jars from the
    // classpath (all under the LWJGL root, Maven-style).
    let loader = LoaderKind::from_label(&profile.loader_label(cfg));

    // Pre-1.6 versions boot through launchwrapper, whose jopt-simple
    // command line parser rejects unknown options: the game args are the
    // pair of positional `${auth_player_name} ${auth_session}` followed
    // by `--gameDir` / `--assetsDir` — exactly the version's own
    // `minecraftArguments` template. Everything else (the modern
    // `--username …` block, width/height) must stay off the command line.
    let args = if version_is_pre_1_6(&cfg.game_version) {
        let session = if account.offline {
            "token:0".to_string()
        } else {
            format!("token:{}", account.access_token)
        };
        vec![
            account.username.clone(),
            session,
            "--gameDir".to_string(),
            cwd.to_string_lossy().to_string(),
            "--assetsDir".to_string(),
            assets_dir.to_string_lossy().to_string(),
        ]
    } else {
        // The assetIndex id the game expects is the package JSON's
        // (pre-1.6 indexes are named "legacy"/"pre-1.6", not "1.0").
        let index_id = crate::java::assets::index_id(&cfg.game_version);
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
        args
    };

    Ok(LaunchPlan {
        java_exe: resolve_java_exe(cfg, settings)?,
        jvm_args,
        classpath,
        main_class: resolve_main_class(loader, &cfg.game_version),
        args,
        cwd,
        env,
        legacy_gateway,
    })
}

// ─── The pre-1.6 data-dir redirect ──────────────────────────────────────────

/// The data folder a pre-1.6 jar resolves once its home is `mcdata` —
/// the exact rules of Minecraft's `getWorkingDirectory("minecraft")`
/// (`Minecraft.b()` in the 1.1 jar): `.minecraft` under the home on
/// Windows and Linux, `Library/Application Support/minecraft` on macOS.
/// Those versions ignore launchwrapper's --gameDir, so redirecting their
/// home is the only way instance data (saves, options, the sound pack)
/// stays inside the instance.
pub fn legacy_game_home_in(mcdata: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        mcdata
            .join("Library")
            .join("Application Support")
            .join("minecraft")
    }
    #[cfg(not(target_os = "macos"))]
    {
        mcdata.join(".minecraft")
    }
}

/// Redirect a pre-1.6 game's own data-dir resolution into the instance
/// and return the folder it will land in: `-Duser.home=<instance>/mcdata`
/// on the JVM (Linux/macOS read it from `user.home`), plus
/// `APPDATA=<instance>/mcdata` in the process environment on Windows
/// (the jar reads the environment there — a JVM property cannot reach
/// it). Best-effort folder creation; the jar mkdirs its own target too.
fn redirect_legacy_game_home(
    instance_dir: &Path,
    jvm_args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
) -> PathBuf {
    let mcdata = instance_dir.join("mcdata");
    let _ = std::fs::create_dir_all(&mcdata);
    jvm_args.push(format!("-Duser.home={}", mcdata.to_string_lossy()));
    #[cfg(target_os = "windows")]
    env.push(("APPDATA".to_string(), mcdata.to_string_lossy().to_string()));
    #[cfg(not(target_os = "windows"))]
    let _ = env;
    legacy_game_home_in(&mcdata)
}

/// The real, OS-standard vanilla data folder on this machine — where
/// pre-1.6 games saved their worlds before instances redirected their
/// data (and still would, unredirected).
fn real_vanilla_home() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|appdata| appdata.join(".minecraft"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = dirs::home_dir()?;
        #[cfg(target_os = "macos")]
        {
            Some(
                home.join("Library")
                    .join("Application Support")
                    .join("minecraft"),
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            Some(home.join(".minecraft"))
        }
    }
}

/// One-time continuity for the redirect: worlds a pre-1.6 game saved
/// under the real home before its instance redirected data follow into
/// the instance — copied, never moved, and only while the instance's own
/// folder is still fresh (no `saves/`, no `options.txt`). Best-effort:
/// every failure is silent (a fresh instance stays fresh).
fn migrate_legacy_vanilla_home(game_home: &Path) {
    let Some(source) = real_vanilla_home() else {
        return;
    };
    migrate_vanilla_home(&source, game_home);
}

/// The migration itself, parameterized for tests: copy `saves/`,
/// `screenshots/` and `options.txt` from `source` into `target` while
/// `target` carries none of its own. Files are copied, the source is
/// never touched.
fn migrate_vanilla_home(source: &Path, target: &Path) {
    let target_has_data = target.join("saves").is_dir() || target.join("options.txt").is_file();
    if target_has_data {
        return;
    }
    let source_has_data = source.join("saves").is_dir() || source.join("options.txt").is_file();
    if !source_has_data {
        return;
    }
    let _ = std::fs::create_dir_all(target);
    let mut copied = 0usize;
    for dir_name in ["saves", "screenshots"] {
        let from = source.join(dir_name);
        if from.is_dir() {
            let to = target.join(dir_name);
            if !to.exists() && crate::data::copy_tree(&from, &to).is_ok() {
                copied += 1;
            }
        }
    }
    let options_from = source.join("options.txt");
    if options_from.is_file() && !target.join("options.txt").is_file() {
        if std::fs::copy(&options_from, target.join("options.txt")).is_ok() {
            copied += 1;
        }
    }
    if copied > 0 {
        tracing::info!(
            "Migrated {} vanilla data item(s) from {} into the instance's redirected folder {}",
            copied,
            source.display(),
            target.display()
        );
    }
}

/// Extract the version's natives into `<instance>/natives/<version>` and
/// return the folder — `None` when this machine has no cached natives
/// jars for the version (no natives in its package JSON, or the jar
/// downloads never ran). The folder is rebuilt fresh on every launch so
/// a version switch can never mix .so files.
fn extract_natives(instance_dir: &Path, version: &str) -> Option<PathBuf> {
    let jars = crate::downloads::cached_natives_jars(version);
    if jars.is_empty() {
        return None;
    }
    let dir = instance_dir.join("natives").join(version);
    // Fresh on every launch: stale libraries from a previous version
    // would shadow the right ones.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    for jar in &jars {
        // The libraries' `extract` field names what to drop — always
        // META-INF junk in practice.
        if let Err(e) = crate::java::javamanager::extract_zip_excluding(
            jar,
            &dir,
            &["META-INF/", "META-INF"],
        ) {
            tracing::warn!("natives {} extraction failed: {e}", jar.display());
        }
    }
    // Only hand the folder over when something actually landed.
    let populated = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().count() > 0)
        .unwrap_or(false);
    populated.then_some(dir)
}

/// Launch-time self-heal for instances prepared before the library
/// pipeline existed (their classpath was a lone, duplicated client jar):
/// cache the version's package JSON when missing and download the
/// version's libraries, asset index and objects. Best-effort — offline,
/// the launch continues with whatever is on disk and the game's own error
/// says what is missing.
/// `progress` follows the object downloads. Returns a message for the user
/// when the game will start without some of its files.
/// Blocking; call from a background executor.
pub fn ensure_launch_dependencies(
    cfg: &InstanceConfig,
    progress: &crate::java::assets::ProgressHandle,
) -> Option<String> {
    let version = cfg.game_version.trim();
    if version.is_empty() {
        return None;
    }
    if crate::downloads::cached_version_json(version).is_some() {
        // The metadata is cached — the library jars were (or are being)
        // resolved against it; a quick completeness check happens inside.
    } else {
        tracing::info!(
            "No cached package JSON for {version} — fetching it for the launch"
        );
    }
    match crate::downloads::download_libraries_blocking(version) {
        Ok(report) => {
            if report.artifacts > 0 || report.natives > 0 {
                tracing::info!(
                    "Launch libraries for {version}: {} jars + {} natives on disk",
                    report.artifacts,
                    report.natives
                );
            }
            if !report.failures.is_empty() {
                tracing::warn!(
                    "Some libraries for {version} could not be fetched: {}",
                    report.failures.join("; ")
                );
            }
        }
        Err(e) => {
            // Offline launches (and instances whose version left the
            // manifest) still go through — the plan falls back to the
            // era heuristics.
            tracing::warn!("Launch library check for {version} failed: {e}");
        }
    }
    let problem = match crate::java::assets::ensure_assets_blocking(version, progress) {
        Ok(0) => return None,
        Ok(missing) => format!("{missing} game file(s) could not be downloaded"),
        Err(e) => {
            tracing::warn!("Launch asset check for {version} failed: {e:#}");
            "The game files could not be checked".to_string()
        }
    };
    tracing::warn!("{problem} for {version}");
    Some(format!(
        "{problem}. Sounds, languages or other files may be missing until you play with a working connection."
    ))
}

/// The full command line a plan runs. Careful: this carries the whole
/// classpath AND the account's session token — the console deliberately
/// shows the compact [`plan_summary`] instead.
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

/// A compact one-line summary of what the launch runs — the console's
/// launch header. The old console printed the FULL command line: a
/// screen-wide classpath wall that also leaked the Microsoft session
/// token; this says what the launch actually is in one readable line.
pub fn plan_summary(plan: &LaunchPlan) -> String {
    format!(
        "Main class {} — {} jar(s) on the classpath",
        plan.main_class,
        plan.classpath.len()
    )
}

/// Write the window icons launchwrapper's `VanillaTweakInjector` looks
/// for — `<assetsDir>/icons/icon_16x16.png` + `icon_32x32.png` (the
/// pre-1.6 boot reads them for the window's title bar). Missing icons
/// leave the `javax.imageio.IIOException: Can't read input file!`
/// stack in every pre-1.6 launch log. Best-effort: present files are
/// never rewritten, failures only warn.
fn ensure_window_icons(assets_dir: &Path) {
    const ICON_16: &[u8] = include_bytes!("../../assets/icons/icon_16x16.png");
    const ICON_32: &[u8] = include_bytes!("../../assets/icons/icon_32x32.png");
    let icons = [("icon_16x16.png", ICON_16), ("icon_32x32.png", ICON_32)];
    let dir = assets_dir.join("icons");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!("window icons folder {}: {e}", dir.display());
        return;
    }
    for (name, bytes) in icons {
        let dest = dir.join(name);
        if dest.is_file() {
            continue;
        }
        if let Err(e) = std::fs::write(&dest, bytes) {
            tracing::warn!("window icon {}: {e}", dest.display());
        }
    }
}

/// Spawn the game: the java process with piped stdout / stderr (the
/// console tab streams them), cwd = the instance's `minecraft/` folder.
/// The optional wrapper (`gamemoderun`, `mangohud`, `prime-run`, …)
/// prefixes the java call.
pub fn spawn_game(
    plan: &LaunchPlan,
    wrapper: Option<&str>,
) -> std::io::Result<std::process::Child> {
    game_command(plan, wrapper).spawn()
}

/// The command [`spawn_game`] runs, built here and only here — the log's
/// command line ([`redacted_command_line`]) reads it back, so the two can
/// never drift apart.
fn game_command(plan: &LaunchPlan, wrapper: Option<&str>) -> std::process::Command {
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
    // The pre-1.6 Windows data-dir redirect rides the environment
    // (APPDATA pointed inside the instance — see redirect_legacy_game_home).
    for (key, value) in &plan.env {
        cmd.env(key, value);
    }
    cmd
}

/// What the session token reads as in the log's command line.
pub const REDACTED: &str = "***";

/// The command line [`spawn_game`] runs — the wrapper (if any), java and
/// every argument, in order — with one thing left out: the session token.
/// The command line carries it in two shapes, the value after
/// `--accessToken` (every modern version) and the `token:<session>`
/// positional of a pre-1.6 launch, and both read `{REDACTED}` here.
/// Nothing else is touched; the rest is what the game was given.
pub fn redacted_command_line(plan: &LaunchPlan, wrapper: Option<&str>) -> String {
    let command = game_command(plan, wrapper);
    let mut words = vec![quoted(&command.get_program().to_string_lossy())];
    let mut hide_next = false;
    for arg in command.get_args() {
        let arg = arg.to_string_lossy();
        let shown = if hide_next {
            hide_next = false;
            REDACTED.to_string()
        } else if arg == "--accessToken" {
            hide_next = true;
            arg.into_owned()
        } else if arg.starts_with("token:") {
            format!("token:{REDACTED}")
        } else {
            arg.into_owned()
        };
        words.push(quoted(&shown));
    }
    words.join(" ")
}

/// A word of a command line: quoted when it has a space or a quote in it,
/// so the line can be read back as the words it was made of.
fn quoted(word: &str) -> String {
    if word.contains([' ', '\t', '"']) {
        format!("{word:?}")
    } else {
        word.to_string()
    }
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

    #[test]
    fn pre_1_6_versions_are_detected_by_era() {
        // Classic releases before the modern launcher era.
        for v in ["1.0", "1.5.2", "1.4.7", "1.2.5", "1.1"] {
            assert!(version_is_pre_1_6(v), "{v} should be pre-1.6");
        }
        // Old snapshot / beta / alpha / classic ids.
        for v in ["b1.8.1", "b1.7.3", "a1.2.6", "c0.30", "rd-132211", "13w02a"] {
            assert!(version_is_pre_1_6(v), "{v} should be pre-1.6");
        }
        // The modern era boots through net.minecraft.client.main.Main.
        for v in ["1.6.4", "1.12.2", "1.13", "1.21.4", "24w14a", "1.20.1"] {
            assert!(!version_is_pre_1_6(v), "{v} should NOT be pre-1.6");
        }
    }

    #[test]
    fn pre_1_6_launches_boot_through_launchwrapper() {
        // Without a cached package JSON the era heuristic names the real
        // entry point; modern versions keep the classic main.
        assert_eq!(
            resolve_main_class(LoaderKind::Vanilla, "1.0"),
            "net.minecraft.launchwrapper.Launch"
        );
        assert_eq!(
            resolve_main_class(LoaderKind::Vanilla, "1.21.4"),
            "net.minecraft.client.main.Main"
        );
        // Loader mains always win.
        assert_eq!(
            resolve_main_class(LoaderKind::Fabric, "1.0"),
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
    }

    #[test]
    fn lwjgl3_versions_advertise_the_librarypath() {
        assert!(version_at_least_1_13("1.13"));
        assert!(version_at_least_1_13("1.21.4"));
        assert!(!version_at_least_1_13("1.12.2"));
        assert!(!version_at_least_1_13("1.0"));
    }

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
        let index = crate::java::assets::index_path("1.21.4").unwrap();
        assert_eq!(profile.index, index.to_string_lossy());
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

    // ─── The logged command line ────────────────────────────────────────

    #[test]
    fn the_logged_command_line_is_the_one_run_minus_the_session_token() {
        let plan = LaunchPlan {
            java_exe: PathBuf::from("/java/bin/java"),
            jvm_args: vec!["-Xmx2G".into(), "-Duser.name=a b".into()],
            classpath: vec![PathBuf::from("/libs/a.jar"), PathBuf::from("/libs/b.jar")],
            main_class: "net.minecraft.client.main.Main".into(),
            args: vec![
                "--username".into(),
                "Alex".into(),
                "--accessToken".into(),
                "SECRET-MODERN-TOKEN".into(),
                "--uuid".into(),
                "069a79f4".into(),
            ],
            cwd: PathBuf::from("/instance/minecraft"),
            env: Vec::new(),
            legacy_gateway: None,
        };
        let separator = if cfg!(windows) { ";" } else { ":" };
        let line = redacted_command_line(&plan, Some("gamemoderun"));
        assert_eq!(
            line,
            format!(
                "gamemoderun /java/bin/java -Xmx2G \"-Duser.name=a b\" -cp /libs/a.jar{separator}/libs/b.jar \
                 net.minecraft.client.main.Main --username Alex --accessToken {REDACTED} --uuid 069a79f4"
            )
        );
        assert!(!line.contains("SECRET"), "the token stays out of the log");

        // The pre-1.6 shape: the session is the second positional.
        let mut legacy = plan.clone();
        legacy.args = vec!["Alex".into(), "token:SECRET-LEGACY-TOKEN".into(), "--gameDir".into(), ".".into()];
        let line = redacted_command_line(&legacy, None);
        assert!(line.starts_with("/java/bin/java -Xmx2G"), "no wrapper: java is the program");
        assert!(line.contains(&format!(" Alex token:{REDACTED} --gameDir .")));
        assert!(!line.contains("SECRET"), "the legacy token stays out of the log");
    }

    #[test]
    fn an_access_token_flag_with_no_value_prints_the_flag_alone() {
        let plan = LaunchPlan {
            java_exe: PathBuf::from("/java/bin/java"),
            jvm_args: Vec::new(),
            classpath: Vec::new(),
            main_class: "Main".into(),
            args: vec!["--accessToken".into()],
            cwd: PathBuf::from("/instance/minecraft"),
            env: Vec::new(),
            legacy_gateway: None,
        };
        assert_eq!(
            redacted_command_line(&plan, Some("  ")),
            "/java/bin/java -cp  Main --accessToken",
            "a blank wrapper is no wrapper"
        );
    }

    // ─── The pre-1.6 data-dir redirect ─────────────────────────────────

    #[test]
    fn legacy_game_home_mirrors_the_jar_rules() {
        // `Minecraft.b()` in the jar: `.minecraft` under the home on
        // Windows and Linux, `Library/Application Support/minecraft` on
        // macOS — the folder the game actually reads is derived from
        // the home, never from --gameDir.
        let home = legacy_game_home_in(Path::new("/instance/mcdata"));
        #[cfg(target_os = "macos")]
        assert!(home.ends_with("Library/Application Support/minecraft"));
        #[cfg(not(target_os = "macos"))]
        assert!(home.ends_with(".minecraft"));
        #[cfg(target_os = "macos")]
        assert!(home.starts_with("/instance/mcdata"));
        #[cfg(not(target_os = "macos"))]
        assert!(home.starts_with("/instance/mcdata"));
    }

    #[test]
    fn redirect_pushes_the_jvm_and_env_overrides() {
        let dir = std::env::temp_dir().join(format!("folamc-redirect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut jvm = vec!["-Xmx1024M".to_string()];
        let mut env: Vec<(String, String)> = Vec::new();
        let home = redirect_legacy_game_home(&dir, &mut jvm, &mut env);

        assert_eq!(home, legacy_game_home_in(&dir.join("mcdata")));
        let expected = format!("-Duser.home={}", dir.join("mcdata").to_string_lossy());
        assert!(jvm.contains(&expected), "{jvm:?}");
        // Windows resolves the game dir through the APPDATA environment
        // — a JVM property cannot reach getenv — so it rides the env.
        #[cfg(target_os = "windows")]
        assert!(
            env.iter().any(|(k, v)| k == "APPDATA" && v == &dir.join("mcdata").to_string_lossy().to_string()),
            "{env:?}"
        );
        #[cfg(not(target_os = "windows"))]
        assert!(env.is_empty(), "{env:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn vanilla_home_migration_copies_once_and_never_overwrites() {
        let tag = format!("folamc-migrate-{}", std::process::id());
        let source = std::env::temp_dir().join(&tag).join("source");
        let target = std::env::temp_dir().join(&tag).join("target");
        std::fs::create_dir_all(source.join("saves/World1")).unwrap();
        std::fs::write(source.join("saves/World1/level.dat"), b"level").unwrap();
        std::fs::write(source.join("options.txt"), b"options").unwrap();

        // Fresh target → saves + options follow, source untouched.
        migrate_vanilla_home(&source, &target);
        assert!(target.join("saves/World1/level.dat").is_file());
        assert!(target.join("options.txt").is_file());
        assert!(source.join("saves/World1/level.dat").is_file());

        // A second pass never overwrites the instance's own data.
        std::fs::write(target.join("saves/World1/level.dat"), b"changed").unwrap();
        migrate_vanilla_home(&source, &target);
        assert_eq!(std::fs::read(target.join("saves/World1/level.dat")).unwrap(), b"changed");

        // A target that already owns data is left alone entirely.
        let other = std::env::temp_dir().join(&tag).join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("options.txt"), b"own").unwrap();
        migrate_vanilla_home(&source, &other);
        assert_eq!(std::fs::read(other.join("options.txt")).unwrap(), b"own");
        assert!(!other.join("saves").exists());

        std::fs::remove_dir_all(std::env::temp_dir().join(&tag)).ok();
    }

    // ─── End-to-end (network): the real Mojang pipeline for 1.0 ─────────
    //
    // cargo test -p launcher-core --lib -- --ignored launch_1_0 --nocapture
    #[test]
    #[ignore]
    fn launch_1_0_end_to_end_against_mojang() {
        let home = std::env::temp_dir().join(format!("folamc-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("FOLAMC_HOME", &home);
        crate::config::ensure_layout().unwrap();

        // A fake-but-present java executable so the plan resolves.
        let fake_java = home.join("fake-java");
        std::fs::write(&fake_java, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(
                &fake_java,
                std::fs::Permissions::from_mode(0o755),
            );
        }

        // The manifest cache the launcher ships after a Discover fetch —
        // the download client (the ~800 KB body must survive a slow link;
        // the JSON client's 22 s whole-request cap used to kill it as an
        // opaque decode error).
        let client = crate::java::catalog::http_download_client().unwrap();
        let manifest: serde_json::Value = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                client
                    .get("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json")
                    .send()
                    .await
                    .unwrap()
                    .json::<serde_json::Value>()
                    .await
                    .unwrap()
            });
        std::fs::write(
            crate::config::html_dir()
                .unwrap()
                .join(crate::java::catalog::MINECRAFT_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();

        // The vanilla prepare (objects off — the plan's own pre-1.6 sync
        // below pulls the sound pack, which is part of what this test
        // verifies).
        let report = crate::java::assets::prepare_vanilla_blocking(
            "1.0",
            false,
            &crate::java::assets::ProgressHandle::new(),
        )
        .expect("prepare");
        assert!(report.jar_path.is_file(), "client jar on disk");
        assert!(
            report.libraries >= 7,
            "the 1.0 library set landed: {report:?}"
        );

        // The plan the launcher would run.
        let instance = home.join("instances").join("vanilla-1-0");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg = InstanceConfig::new_java("Vanilla 1.0", "Vanilla", "1.0", "", 0);
        cfg.java_path = Some(fake_java.to_string_lossy().to_string());
        let profile = default_profile(&instance, &cfg);
        let settings = crate::data::JavaSettings::default();
        let account = LaunchAccount {
            username: "Tester".into(),
            uuid: "d5f9b7d0c45d4c0fbdd7d5311c1a2f9e".into(),
            access_token: "0".into(),
            user_type: "msa",
            offline: true,
        };
        let plan =
            build_launch_plan(&instance, &cfg, &profile, &account, &settings).expect("plan");

        assert_eq!(plan.main_class, "net.minecraft.launchwrapper.Launch");
        let classpath: Vec<String> = plan
            .classpath
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        assert!(classpath.iter().any(|p| p.contains("launchwrapper-1.5.jar")));
        assert!(classpath.iter().any(|p| p.contains("lwjgl-2.9.0.jar")));
        assert!(!classpath.iter().any(|p| p.contains("natives")));
        // No duplicate entries (the user's bug: minecraft-1.0.jar twice).
        let mut sorted = classpath.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), classpath.len(), "classpath has no duplicates");
        // The legacy arg block: username, token:<session>, --gameDir,
        // --assetsDir — and no modern args (launchwrapper's jopt-simple
        // parser drops unknown options).
        assert_eq!(plan.args[0], "Tester");
        assert_eq!(plan.args[1], "token:0");
        assert!(plan.args.contains(&"--gameDir".to_string()));
        assert!(plan.args.contains(&"--assetsDir".to_string()));
        assert!(!plan.args.iter().any(|a| a.starts_with("--username")));
        assert!(!plan.args.iter().any(|a| a.starts_with("--version")));
        // The natives folder landed and is on java.library.path.
        let natives = instance.join("natives").join("1.0");
        assert!(natives.is_dir(), "{}", natives.display());
        assert!(plan
            .jvm_args
            .iter()
            .any(|a| a.starts_with("-Djava.library.path=")));
        let so_files: Vec<_> = std::fs::read_dir(&natives)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|e| e.to_str()) == Some("so"))
            .map(|e| e.file_name())
            .collect();
        assert!(!so_files.is_empty(), "lwjgl/jinput .so files extracted");
        println!("extracted natives: {so_files:?}");

        // The pre-1.6 data-dir redirect: the game's own resolution is
        // pointed inside the instance, the sound pack synced into the
        // folder the jar actually reads, and the local bucket gateway
        // rides the plan (the game's HTTP proxied to it).
        assert!(plan
            .jvm_args
            .iter()
            .any(|a| a.starts_with("-Duser.home=")),
            "the pre-1.6 home redirect is on the JVM args");
        assert!(
            plan.jvm_args.iter().any(|a| a == "-Dhttp.proxyHost=127.0.0.1"),
            "the gateway proxy host is set: {:?}",
            plan.jvm_args
        );
        assert!(
            plan.jvm_args.iter().any(|a| a.starts_with("-Dhttp.proxyPort=")),
            "the gateway proxy port is set"
        );
        let gateway = plan
            .legacy_gateway
            .as_ref()
            .expect("the pre-1.6 launch carries the sound gateway");
        let game_home = legacy_game_home_in(&instance.join("mcdata"));
        assert_eq!(
            gateway.resources_dir,
            game_home.join("resources"),
            "the gateway serves the folder the game reads"
        );
        // The plan's own sync (build_launch_plan) materialized the pack —
        // this asserts it landed where the jar reads, the fix's core
        // claim. (The migration never fires here: the e2e temp home has
        // no real ~/.minecraft behind it.)
        assert!(
            game_home.join("resources/newsound/step/grass1.ogg").is_file(),
            "the pre-1.6 sound pack synced into the redirected game home"
        );
        gateway.stop();

        std::env::remove_var("FOLAMC_HOME");
        let _ = std::fs::remove_dir_all(&home);
    }
}
