//! Cross-platform data folder (`folamc`) + `launcher.conf` + Users session storage.
//!
//! Windows: %APPDATA%\folamc\
//! Linux:   $XDG_DATA_HOME/folamc/ (fallback ~/.local/share/folamc/)
//! macOS:   ~/Library/Application Support/folamc/
//!
//! Directory layout:
//! folamc/
//! ├── JavaManager/          managed Java installations (java/javamanager.rs)
//! ├── launcher.conf
//! └── Users/
//!     ├── login_session.json
//!     └── stored_session.json
//!
//! The folder was called `dayz-mc/` before 2026-12-19; an existing folder is
//! renamed in place on first start (`migrate_legacy_data_dir`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

/// Data-dir override pinned by a mobile host (the Android app's private
/// storage). Desktop never sets this — it uses `FOLAMC_HOME` (the old
/// `DAYZ_MC_HOME` name still works) / the platform data dir.
static BASE_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Pins the launcher data folder, creating it if missing. Once set this
/// wins over `FOLAMC_HOME` / `DAYZ_MC_HOME` and the platform data dir;
/// subsequent calls are ignored (the launcher runs against one home per
/// process).
pub fn set_base_dir(dir: PathBuf) {
    if let Err(prior) = BASE_DIR.set(dir) {
        tracing::debug!("data dir already pinned: {}", prior.display());
    }
}

/// The data folder the environment asks for: the launcher's `FOLAMC_HOME`,
/// or — for one more release — its old `DAYZ_MC_HOME` name, which still
/// moves the folder but is flagged so the launcher can say it is going.
pub(crate) enum HomeOverride {
    New(PathBuf),
    Legacy(PathBuf),
}

/// Picks the override from the two names the launcher answers to:
/// `FOLAMC_HOME` wins; `DAYZ_MC_HOME` is honoured only when the new name is
/// absent or empty. An empty value counts as unset under either name.
pub(crate) fn home_override_from(folamc_home: Option<String>, dayz_mc_home: Option<String>) -> Option<HomeOverride> {
    if let Some(path) = folamc_home.filter(|v| !v.is_empty()) {
        return Some(HomeOverride::New(PathBuf::from(path)));
    }
    dayz_mc_home
        .filter(|v| !v.is_empty())
        .map(|path| HomeOverride::Legacy(PathBuf::from(path)))
}

/// The environment's data-folder override, with the deprecation line for
/// the old name written once per process (data paths are resolved many
/// times a second; the warning must not be).
fn home_override() -> Option<HomeOverride> {
    let picked = home_override_from(
        std::env::var("FOLAMC_HOME").ok(),
        std::env::var("DAYZ_MC_HOME").ok(),
    );
    if matches!(picked, Some(HomeOverride::Legacy(_))) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                "DAYZ_MC_HOME is deprecated — set FOLAMC_HOME instead (the old name keeps working for now)"
            )
        });
    }
    picked
}

/// Returns `.../folamc` base data directory, creating it if missing.
pub fn data_dir() -> Result<PathBuf> {
    if let Some(p) = BASE_DIR.get() {
        std::fs::create_dir_all(p)?;
        return Ok(p.clone());
    }
    match home_override() {
        Some(HomeOverride::New(p)) | Some(HomeOverride::Legacy(p)) => {
            std::fs::create_dir_all(&p)?;
            return Ok(p);
        }
        None => {}
    }
    let mut p = dirs::data_dir().context("Could not resolve platform data directory")?;
    p.push("folamc");
    std::fs::create_dir_all(&p)?;
    Ok(p)
}

/// Rename a legacy `dayz-mc/` folder to `folamc/` in place, keeping every
/// file inside identical. Runs once from `ensure_initialized` before the
/// new tree is created. The old folder is never deleted on failure: if the
/// rename (or the copy fallback) fails, a fresh folder is used and the
/// legacy data is left untouched.
fn migrate_legacy_data_dir(base: &std::path::Path) {
    let legacy = base.join("dayz-mc");
    let target = base.join("folamc");
    if !legacy.is_dir() {
        return;
    }
    // An existing `folamc/` only blocks the rename when it holds data — an
    // empty one (created by a process that started before the migration
    // ran) is removed first so the real data moves over.
    if target.is_dir() {
        let empty = std::fs::read_dir(&target)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty {
            return;
        }
        if std::fs::remove_dir(&target).is_err() {
            tracing::warn!("Could not remove the empty folamc folder for migration");
            return;
        }
    }
    if std::fs::rename(&legacy, &target).is_ok() {
        tracing::info!(
            "Migrated data folder: {} -> {}",
            legacy.display(),
            target.display()
        );
        return;
    }
    tracing::info!(
        "rename failed, copying {} -> {}",
        legacy.display(),
        target.display()
    );
    if copy_tree(&legacy, &target).is_ok() {
        tracing::info!(
            "Migrated data folder (copy): {} -> {}",
            legacy.display(),
            target.display()
        );
    } else {
        tracing::warn!(
            "Could not migrate legacy data folder {} — starting fresh; the old folder is kept",
            legacy.display()
        );
    }
}

/// Recursively copy `from` to `to`, creating `to` (the fallback when the
/// legacy folder cannot simply be renamed, e.g. across devices; also the
/// pre-1.6 vanilla-home migration's copier — see java/launch.rs).
pub(crate) fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst = to.join(entry.file_name());
        if ty.is_dir() {
            copy_tree(&entry.path(), &dst)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), dst)?;
        }
    }
    Ok(())
}

pub fn users_dir() -> Result<PathBuf> {
    let mut p = data_dir()?;
    p.push("Users");
    std::fs::create_dir_all(&p)?;
    Ok(p)
}

pub fn launcher_conf_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("launcher.conf"))
}

pub fn login_session_path() -> Result<PathBuf> {
    Ok(users_dir()?.join("login_session.json"))
}

pub fn stored_session_path() -> Result<PathBuf> {
    Ok(users_dir()?.join("stored_session.json"))
}

pub fn settings_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("settings.json"))
}

// ---------------------------------------------------------------------------
// launcher.conf
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct LauncherConf {
    pub loginscreen_skipped: bool,
    pub enginepage_selected: bool,
}

impl Default for LauncherConf {
    fn default() -> Self {
        Self {
            loginscreen_skipped: false,
            enginepage_selected: false,
        }
    }
}

const DEFAULT_CONF: &str = "#Launcher Config\n\nLOGINSCREEN_SKIPPED=\"0\"\nENGINEPAGE_SELECTED=\"0\"\n\n#End Launcher Config\n";

impl LauncherConf {
    /// Safe parse: ignore `#` comments & blank lines; strip surrounding quotes.
    pub fn parse(contents: &str) -> Self {
        let mut conf = Self::default();
        for raw in contents.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let value = v.trim().trim_matches('"').trim_matches('\'').trim();
            match key {
                "LOGINSCREEN_SKIPPED" => {
                    conf.loginscreen_skipped = value == "1";
                }
                "ENGINEPAGE_SELECTED" => {
                    conf.enginepage_selected = value == "1";
                }
                _ => {}
            }
        }
        conf
    }

    pub fn to_string_preserved(&self) -> String {
        format!(
            "#Launcher Config\n\nLOGINSCREEN_SKIPPED=\"{}\"\nENGINEPAGE_SELECTED=\"{}\"\n\n#End Launcher Config\n",
            if self.loginscreen_skipped { "1" } else { "0" },
            if self.enginepage_selected { "1" } else { "0" },
        )
    }
}

/// Load `launcher.conf`, creating defaults if missing.
pub fn load_launcher_conf() -> Result<LauncherConf> {
    let path = launcher_conf_path()?;
    if !path.exists() {
        std::fs::write(&path, DEFAULT_CONF)?;
        return Ok(LauncherConf::default());
    }
    let raw = std::fs::read_to_string(&path)?;
    Ok(LauncherConf::parse(&raw))
}

/// Persist `launcher.conf` with standard header/footer.
pub fn save_launcher_conf(conf: &LauncherConf) -> Result<()> {
    let path = launcher_conf_path()?;
    let tmp = path.with_extension("conf.tmp");
    std::fs::write(&tmp, conf.to_string_preserved())?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn set_loginscreen_skipped(skipped: bool) -> Result<()> {
    let mut conf = load_launcher_conf()?;
    conf.loginscreen_skipped = skipped;
    save_launcher_conf(&conf)
}

pub fn set_enginepage_selected(selected: bool) -> Result<()> {
    let mut conf = load_launcher_conf()?;
    conf.enginepage_selected = selected;
    save_launcher_conf(&conf)
}

// ---------------------------------------------------------------------------
// Users/login_session.json
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct AccountEntry {
    #[serde(rename = "Token", default)]
    pub token: String,
    #[serde(rename = "Session", default)]
    pub session: String,
    #[serde(rename = "UUID", default)]
    pub uuid: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LoginSessionData {
    #[serde(default)]
    pub user_microsoft: BTreeMap<String, AccountEntry>,
    #[serde(default)]
    #[cfg(feature = "offline-login")]
    pub user_offline: BTreeMap<String, AccountEntry>,
    #[serde(default)]
    pub user_elyby: BTreeMap<String, AccountEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LoginSessionFile {
    #[serde(default)]
    pub login_session: LoginSessionData,
}

impl LoginSessionFile {
    pub fn load_or_init() -> Result<Self> {
        let path = login_session_path()?;
        if !path.exists() {
            let def = Self::default();
            def.save()?;
            return Ok(def);
        }
        let raw = std::fs::read_to_string(&path)?;
        if raw.trim().is_empty() {
            let def = Self::default();
            def.save()?;
            return Ok(def);
        }
        let parsed: Self = serde_json::from_str(&raw).unwrap_or_default();
        Ok(parsed)
    }

    pub fn save(&self) -> Result<()> {
        let path = login_session_path()?;
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, format!("{}\n", json))?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Users/stored_session.json
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StoredLogin {
    #[serde(rename = "Username", default)]
    pub username: String,
    #[serde(rename = "Session", default)]
    pub session: String,
    #[serde(rename = "UUID", default)]
    pub uuid: String,
    #[serde(rename = "COOKIE", default)]
    pub cookie: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SessionIdData {
    #[serde(default)]
    pub loggedin: StoredLogin,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StoredSessionFile {
    #[serde(default)]
    pub sessionid: SessionIdData,
}

impl StoredSessionFile {
    pub fn load_or_init() -> Result<Self> {
        let path = stored_session_path()?;
        if !path.exists() {
            let def = Self::default();
            def.save()?;
            return Ok(def);
        }
        let raw = std::fs::read_to_string(&path)?;
        if raw.trim().is_empty() {
            let def = Self::default();
            def.save()?;
            return Ok(def);
        }
        let parsed: Self = serde_json::from_str(&raw).unwrap_or_default();
        Ok(parsed)
    }

    pub fn save(&self) -> Result<()> {
        let path = stored_session_path()?;
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, format!("{}\n", json))?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn active_username(&self) -> Option<String> {
        let name = self.sessionid.loggedin.username.trim();
        if name.is_empty() {
            None
        } else {
            Some(name.to_string())
        }
    }
}

/// Signed-in username from `stored_session.json`, if any.
pub fn active_username() -> Option<String> {
    StoredSessionFile::load_or_init()
        .ok()
        .and_then(|f| f.active_username())
}

/// True when `Users/login_session.json` contains at least one Microsoft
/// account.
pub fn has_microsoft_account() -> bool {
    LoginSessionFile::load_or_init()
        .map(|f| !f.login_session.user_microsoft.is_empty())
        .unwrap_or(false)
}

/// True when at least one Ely.By account is saved.
pub fn has_elyby_account() -> bool {
    LoginSessionFile::load_or_init()
        .map(|f| !f.login_session.user_elyby.is_empty())
        .unwrap_or(false)
}

/// True when any premium account (Microsoft or Ely.By) exists.
pub fn has_premium_account() -> bool {
    has_microsoft_account() || has_elyby_account()
}

// ─── Account status (top-bar Account chip) ─────────────────────────────────

/// The status shown next to the active account in the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountStatus {
    /// Signed in with Microsoft, token valid.
    Ready,
    /// Microsoft token expired or expiring soon — refresh it.
    NeedRefresh,
    /// Signed in with Ely.By (Yggdrasil tokens carry no client-visible
    /// expiry; they are refreshed before play).
    ElyBy,
    /// Using an offline profile while a premium account exists.
    #[cfg(feature = "offline-login")]
    Offline,
    /// No session at all.
    NotSignedIn,
}

impl AccountStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NeedRefresh => "Need refresh",
            Self::ElyBy => "Ely.By",
            #[cfg(feature = "offline-login")]
            Self::Offline => "Offline",
            Self::NotSignedIn => "Not signed in",
        }
    }

    /// A status dot color (0xRRGGBB).
    pub fn dot_hex(self) -> u32 {
        match self {
            Self::Ready => 0x4ADE80,
            Self::NeedRefresh => 0xF5C542,
            Self::ElyBy => 0x4ADE80,
            #[cfg(feature = "offline-login")]
            Self::Offline => 0x9CA3AF,
            Self::NotSignedIn => 0x9CA3AF,
        }
    }
}

/// Status of the active account for the top-bar chip.
pub fn account_status() -> AccountStatus {
    match active_account_kind() {
        Some("microsoft") => {
            // `session.json` (written by the auth chain) carries expires_at.
            match crate::auth::load_session() {
                Ok(session)
                    if session.expires_at > 0
                        && chrono::Utc::now().timestamp() + 600 > session.expires_at =>
                {
                    AccountStatus::NeedRefresh
                }
                _ => AccountStatus::Ready,
            }
        }
        Some("elyby") => AccountStatus::ElyBy,
        #[cfg(feature = "offline-login")]
        Some("offline") => {
            if has_premium_account() {
                AccountStatus::Offline
            } else {
                AccountStatus::NotSignedIn
            }
        }
        _ => AccountStatus::NotSignedIn,
    }
}

/// List every saved account: `(username, kind)` with kind `"microsoft"` /
/// `"elyby"` / `"offline"` (the last only with the `offline-login`
/// feature). Microsoft first, then Ely.By, then offline.
pub fn saved_accounts() -> Vec<(String, &'static str)> {
    let file = LoginSessionFile::load_or_init().unwrap_or_default();
    let mut out = Vec::new();
    for name in file.login_session.user_microsoft.keys() {
        out.push((name.clone(), "microsoft"));
    }
    for name in file.login_session.user_elyby.keys() {
        out.push((name.clone(), "elyby"));
    }
    #[cfg(feature = "offline-login")]
    for name in file.login_session.user_offline.keys() {
        out.push((name.clone(), "offline"));
    }
    out
}

/// Make `name` the active profile: writes `session.json` and
/// `stored_session.json` from its saved `Users/login_session.json` entry.
pub fn switch_active_account(name: &str) -> Result<()> {
    let file = LoginSessionFile::load_or_init()?;
    if let Some(entry) = file.login_session.user_microsoft.get(name) {
        let _ = crate::auth::save_session(&crate::auth::AuthSession {
            mc_access_token: entry.token.clone(),
            ms_refresh_token: entry.session.clone(),
            username: name.to_string(),
            uuid: entry.uuid.clone(),
            expires_at: 0,
        });
        StoredSessionFile {
            sessionid: SessionIdData {
                loggedin: StoredLogin {
                    username: name.to_string(),
                    session: entry.token.clone(),
                    uuid: entry.uuid.clone(),
                    cookie: entry.session.clone(),
                },
            },
        }
        .save()?;
        Ok(())
    } else if let Some(entry) = file.login_session.user_elyby.get(name) {
        let _ = crate::auth::save_session(&crate::auth::AuthSession {
            mc_access_token: entry.token.clone(),
            ms_refresh_token: entry.session.clone(),
            username: name.to_string(),
            uuid: entry.uuid.clone(),
            expires_at: 0,
        });
        StoredSessionFile {
            sessionid: SessionIdData {
                loggedin: StoredLogin {
                    username: name.to_string(),
                    session: entry.token.clone(),
                    uuid: entry.uuid.clone(),
                    cookie: entry.session.clone(),
                },
            },
        }
        .save()?;
        Ok(())
    } else {
        #[cfg(feature = "offline-login")]
        if let Some(entry) = file.login_session.user_offline.get(name) {
            let _ = crate::auth::save_session(&crate::auth::AuthSession {
                mc_access_token: String::new(),
                ms_refresh_token: String::new(),
                username: name.to_string(),
                uuid: entry.uuid.clone(),
                expires_at: 0,
            });
            StoredSessionFile {
                sessionid: SessionIdData {
                    loggedin: StoredLogin {
                        username: name.to_string(),
                        session: String::new(),
                        uuid: entry.uuid.clone(),
                        cookie: String::new(),
                    },
                },
            }
            .save()?;
            return Ok(());
        }
        anyhow::bail!("no saved account named {name}")
    }
}

/// The saved UUID of the account named `name` (any kind) — the session
/// server's skin lookup needs it when no bearer token is usable.
pub fn uuid_of_saved_account(name: &str) -> Option<String> {
    let file = LoginSessionFile::load_or_init().ok()?;
    let entry = file
        .login_session
        .user_microsoft
        .get(name)
        .or_else(|| file.login_session.user_elyby.get(name));
    #[cfg(feature = "offline-login")]
    let entry = entry.or_else(|| file.login_session.user_offline.get(name));
    entry.map(|entry| entry.uuid.clone()).filter(|uuid| !uuid.is_empty())
}

/// Sign out: clear the active session files (saved accounts are kept).
pub fn clear_active_session() -> Result<()> {
    let _ = std::fs::remove_file(crate::auth::data_dir()?.join("session.json"));
    StoredSessionFile::default().save()?;
    Ok(())
}

/// What kind of account the active session is: `"microsoft"`, `"elyby"`,
/// `"offline"`, or `None` when nobody (or an unknown profile) is signed in.
pub fn active_account_kind() -> Option<&'static str> {
    let name = active_username()?;
    let login = LoginSessionFile::load_or_init().ok()?;
    if login.login_session.user_microsoft.contains_key(&name) {
        Some("microsoft")
    } else if login.login_session.user_elyby.contains_key(&name) {
        Some("elyby")
    } else {
        #[cfg(feature = "offline-login")]
        if login.login_session.user_offline.contains_key(&name) {
            return Some("offline");
        }
        None
    }
}

/// Save a Microsoft-authenticated session into both JSON files.
pub fn save_microsoft_session(
    username: &str,
    mc_access_token: &str,
    ms_refresh_token: &str,
    uuid: &str,
) -> Result<()> {
    let mut login_file = LoginSessionFile::load_or_init()?;
    login_file.login_session.user_microsoft.insert(
        username.to_string(),
        AccountEntry {
            token: mc_access_token.to_string(),
            session: ms_refresh_token.to_string(),
            uuid: uuid.to_string(),
        },
    );
    login_file.save()?;

    let stored = StoredSessionFile {
        sessionid: SessionIdData {
            loggedin: StoredLogin {
                username: username.to_string(),
                session: mc_access_token.to_string(),
                uuid: uuid.to_string(),
                cookie: ms_refresh_token.to_string(),
            },
        },
    };
    stored.save()?;
    Ok(())
}

/// Save an Ely.By-authenticated session into both JSON files.
pub fn save_elyby_session(
    username: &str,
    access_token: &str,
    client_token: &str,
    uuid: &str,
) -> Result<()> {
    let mut login_file = LoginSessionFile::load_or_init()?;
    login_file.login_session.user_elyby.insert(
        username.to_string(),
        AccountEntry {
            token: access_token.to_string(),
            session: client_token.to_string(),
            uuid: uuid.to_string(),
        },
    );
    login_file.save()?;

    let stored = StoredSessionFile {
        sessionid: SessionIdData {
            loggedin: StoredLogin {
                username: username.to_string(),
                session: access_token.to_string(),
                uuid: uuid.to_string(),
                cookie: client_token.to_string(),
            },
        },
    };
    stored.save()?;
    Ok(())
}

/// Save an offline session into both JSON files.
#[cfg(feature = "offline-login")]
pub fn save_offline_session(username: &str, uuid: &str) -> Result<()> {
    let mut login_file = LoginSessionFile::load_or_init()?;
    login_file.login_session.user_offline.insert(
        username.to_string(),
        AccountEntry {
            token: String::new(),
            session: String::new(),
            uuid: uuid.to_string(),
        },
    );
    login_file.save()?;

    let stored = StoredSessionFile {
        sessionid: SessionIdData {
            loggedin: StoredLogin {
                username: username.to_string(),
                session: String::new(),
                uuid: uuid.to_string(),
                cookie: String::new(),
            },
        },
    };
    stored.save()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Ensure entire data tree exists
// ---------------------------------------------------------------------------

pub fn ensure_initialized() -> Result<()> {
    let base = data_dir()?;
    migrate_legacy_data_dir(&base);
    let _ = users_dir()?;
    let _ = load_launcher_conf()?;
    let _ = LoginSessionFile::load_or_init()?;
    let _ = StoredSessionFile::load_or_init()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// settings.json — the launcher's persistent settings (old fields kept for
// compatibility; every new block is serde-defaulted so an existing
// settings.json written by an older build still loads).
// ---------------------------------------------------------------------------

/// Appearance: the Material palette + mode + contrast painted by the kit.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppearanceSettings {
    /// Material palette id ("baseline", "expressive", …) — used while
    /// [`Self::background_palettes`] is off.
    pub theme: String,
    /// "light" | "dark".
    pub mode: String,
    /// "standard" | "medium" | "high".
    pub contrast: String,
    /// "Background palettes": when on, the palette set above is greyed
    /// out and the palette is generated from a picture or from the desktop
    /// wallpaper instead.
    #[serde(default)]
    pub background_palettes: bool,
    /// Where that background comes from: "picture" | "color" (a colour
    /// the user picks in Settings ▸ Appearance) | "wallpaper".
    #[serde(default = "default_background_source")]
    pub background_source: String,
    /// The picture the user chose (read for "picture" only).
    #[serde(default)]
    pub background_picture: String,
    /// The seed colour (`#rrggbb`) the last generation produced. Kept so
    /// the palette survives the picture or wallpaper disappearing, and so
    /// a saved palette is a plain string.
    #[serde(default)]
    pub background_seed: String,
    /// "Compact UI": the whole launcher — text, controls and the boxes they
    /// sit in — is drawn at [`Self::ui_scale`] percent of its size.
    #[serde(default)]
    pub compact_ui: bool,
    /// That size, in percent (25..=200). Only read while `compact_ui` is on.
    #[serde(default = "default_ui_scale")]
    pub ui_scale: u32,
    /// The launcher icon pack (`assets/<size>/folaico/<pack>.png`): the
    /// name of the pack the whole launcher — splash, top bar, the OS's
    /// own shortcuts — draws its icon from. "1" is the shipped set.
    #[serde(default = "default_icon_pack")]
    pub icon_pack: String,
}

fn default_icon_pack() -> String {
    "1".to_string()
}

fn default_ui_scale() -> u32 {
    75
}

fn default_background_source() -> String {
    "wallpaper".to_string()
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            // Baseline — the Material 3 default scheme, the purple-blue
            // seed (#6750A4 light / #D0BCFF dark) every fresh install
            // starts on. Sage ivory (the Dec-23 video's green) and the
            // other palettes stay one tap away in Settings ▸ Appearance,
            // and an explicit "sage_ivory" in an existing settings.json
            // still wins over this default.
            theme: "baseline".into(),
            mode: "dark".into(),
            contrast: "standard".into(),
            background_palettes: false,
            background_source: default_background_source(),
            background_picture: String::new(),
            compact_ui: false,
            ui_scale: default_ui_scale(),
            background_seed: String::new(),
            icon_pack: default_icon_pack(),
        }
    }
}

/// A palette the user saved from Appearance.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CustomPalette {
    pub name: String,
    /// `#rrggbb`.
    pub seed: String,
}

/// What the Settings ▸ Update menu remembers between runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UpdaterSettings {
    /// When "Check for updates" last ran (local time, ISO 8601). Empty
    /// until the first check — the menu shows "Never" then.
    #[serde(default)]
    pub last_check: Option<String>,
    /// The latest version the last check saw, so the menu can say
    /// "update available" before the next network round-trip. This is the
    /// index's `VERSION_STR` — display only.
    #[serde(default)]
    pub known_latest: Option<String>,
    /// The verid the last check saw alongside `known_latest` — the number
    /// the outdated comparison actually uses (`version.rs`'s `VERID` vs
    /// this). Persisted so the badge survives restarts without a re-check.
    #[serde(default)]
    pub known_latest_verid: Option<u64>,
    /// The release date reported with `known_latest` (the assets repo's
    /// last index change, ISO 8601).
    #[serde(default)]
    pub known_release_date: Option<String>,
    /// When THIS install first started (local time, e.g. "23/12/2026") —
    /// stamped once on the first run and never overwritten. Written into
    /// the updater's update.info as INSTALLED_DATE.
    #[serde(default)]
    pub installed_date: Option<String>,
    /// Check the launcher's update channel automatically when the launcher
    /// starts (Release reads FolaAssets' releases, Beta reads
    /// FolaAssets-BETA's; the launcher updater's own switch — `auto_update`
    /// above belongs to the catalog fetch and stays separate).
    #[serde(default = "default_true")]
    pub auto_check: bool,
    /// The "Get Beta Release" switch: check (and install) updates from
    /// the index's `beta` channel instead of `release`. Flipping it
    /// re-runs the check through the new channel immediately.
    #[serde(default)]
    pub beta_channel: bool,
}

impl Default for UpdaterSettings {
    fn default() -> Self {
        Self {
            last_check: None,
            known_latest: None,
            known_latest_verid: None,
            known_release_date: None,
            installed_date: None,
            auto_check: true,
            beta_channel: false,
        }
    }
}

/// Launch behavior: what the client does when it opens / launches a game.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BehaviorSettings {
    /// Landing page after login: "home" | "discover".
    pub default_page: String,
    /// Keep the launcher window open after launching the game (the launch
    /// pipeline reads this when it lands).
    pub keep_open_on_launch: bool,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            default_page: "home".into(),
            keep_open_on_launch: true,
        }
    }
}

/// Advanced features: power-user switches.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AdvancedSettings {
    /// Work offline: start with only the cached catalog data, no network
    /// fetches until the user asks for them.
    pub work_offline: bool,
    /// Debug-level launcher logging (applied on the next start).
    pub verbose_logging: bool,
    /// The game version picker opens with Snapshots visible too.
    pub show_snapshots_default: bool,
    /// Discord Rich Presence: show the launcher's current screen on the
    /// user's Discord profile (Settings ▸ Advanced features switch; applied
    /// live). Defaults to on for settings files written before it existed.
    #[serde(default = "default_true")]
    pub discord_rich_presence: bool,
    /// Discord application ID used for Rich Presence ("" = use the launcher's
    /// built-in default / `FOLAMC_DISCORD_CLIENT_ID`).
    #[serde(default)]
    pub discord_client_id: String,
}

fn default_true() -> bool {
    true
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            work_offline: false,
            verbose_logging: false,
            show_snapshots_default: false,
            discord_rich_presence: true,
            discord_client_id: String::new(),
        }
    }
}

/// Java engine launch options (read by the Java launch pipeline).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JavaSettings {
    /// Custom java executable path ("" = auto-detect JAVA_HOME/PATH).
    pub java_path: String,
    /// Pick a detected runtime automatically over the custom path.
    pub auto_pick_runtime: bool,
    /// Minimum heap (-Xms), MB.
    pub min_memory_mb: u32,
    /// Maximum heap (-Xmx), MB.
    pub max_memory_mb: u32,
    /// PermGen / metaspace for legacy Java 8 setups, MB (0 = default).
    pub perm_gen_mb: u32,
    /// Ignore the custom memory values and use the Java default.
    pub memory_auto: bool,
    /// Game window size.
    pub window_width: u32,
    pub window_height: u32,
    /// Extra JVM launch args, space separated.
    pub custom_args: String,
    /// Optional launch wrapper command that wraps the java invocation
    /// (e.g. "prime-run", "gamescope --").
    pub launch_wrapper: String,
    /// Wrap the game in MangoHUD on Linux.
    pub mangohud: bool,
    /// Launch-time plugin jars/paths, comma separated.
    pub plugins: String,
    /// Skip the Java compatibility check when launching.
    #[serde(default)]
    pub skip_compatibility_checks: bool,
    /// Skip the "set up Java" prompt shown on startup.
    #[serde(default)]
    pub skip_java_setup_prompt: bool,
    /// Automatically download Mojang's Java runtime when one is needed.
    #[serde(default = "default_true")]
    pub auto_download_mojang_java: bool,
    /// Per-major pinned Java executables, keyed by Java major (`"8"`,
    /// `"17"`, …) → path to the `java`/`java.exe` binary.
    #[serde(default)]
    pub pinned_java_paths: BTreeMap<String, String>,
    /// Provider id of the pinned managed Java installation ("" = none).
    #[serde(default)]
    pub pinned_java_provider: String,
    /// `downloaded.json` key of the pinned managed Java installation.
    #[serde(default)]
    pub pinned_java_version: String,
    /// Launch through GameMode (`gamemoderun`) when available.
    #[serde(default)]
    pub gamemode: bool,
}

impl Default for JavaSettings {
    fn default() -> Self {
        Self {
            java_path: String::new(),
            auto_pick_runtime: true,
            min_memory_mb: 512,
            max_memory_mb: 4096,
            perm_gen_mb: 256,
            memory_auto: true,
            window_width: 854,
            window_height: 480,
            custom_args: String::new(),
            launch_wrapper: String::new(),
            mangohud: false,
            plugins: String::new(),
            skip_compatibility_checks: false,
            skip_java_setup_prompt: false,
            auto_download_mojang_java: true,
            pinned_java_paths: BTreeMap::new(),
            pinned_java_provider: String::new(),
            pinned_java_version: String::new(),
            gamemode: false,
        }
    }
}

/// Rust engine (mobile) options — renderer ids follow the Zalith launcher
/// (opengles2 / opengles3 / vulkan_zink / gallium_virgl / …).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RustEngineSettings {
    /// Zalith-style renderer id ("opengles2" is the default).
    pub renderer: String,
    /// Render resolution scale, percent (100 = native).
    pub resolution_scale: u32,
    /// Memory allocation for the engine, MB.
    pub memory_mb: u32,
    /// Extra engine JVM-style args.
    pub jvm_args: String,
    /// Isolate each instance's working directory.
    pub version_isolation: bool,
    /// Skip the engine's game integrity check.
    pub skip_integrity_check: bool,
    /// Pick the java runtime for the engine automatically.
    pub auto_pick_java_runtime: bool,
    /// Extra renderer env overrides, KEY=VALUE per line.
    pub renderer_env: String,
}

impl Default for RustEngineSettings {
    fn default() -> Self {
        Self {
            renderer: "opengles2".into(),
            resolution_scale: 100,
            memory_mb: 4096,
            jvm_args: String::new(),
            version_isolation: false,
            skip_integrity_check: false,
            auto_pick_java_runtime: true,
            renderer_env: String::new(),
        }
    }
}

/// How Horizon games start (Settings ▸ Horizon). `rust::options` turns it into
/// launch options.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HorizonSettings {
    /// Off: the game picks its own window size.
    pub custom_window_size: bool,
    pub window_width: u32,
    pub window_height: u32,
    pub fullscreen: bool,
    /// Let the game count this player at playhorizon.dev. Horizon counts by
    /// default but tells its players; FolaMC asks instead.
    pub count_me: bool,
}

impl Default for HorizonSettings {
    fn default() -> Self {
        Self {
            custom_window_size: false,
            // Horizon's own default.
            window_width: 1280,
            window_height: 720,
            fullscreen: false,
            count_me: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LauncherSettings {
    pub engine: Option<String>,
    pub version: Option<String>,
    pub game_args: String,
    pub auto_update: bool,
    #[serde(default)]
    pub appearance: AppearanceSettings,
    #[serde(default)]
    pub behavior: BehaviorSettings,
    #[serde(default)]
    pub advanced: AdvancedSettings,
    #[serde(default)]
    pub java: JavaSettings,
    #[serde(default)]
    pub rust_engine: RustEngineSettings,
    #[serde(default)]
    pub horizon: HorizonSettings,
    /// Palettes the user saved from Appearance, in the order they were
    /// saved.
    #[serde(default)]
    pub custom_palettes: Vec<CustomPalette>,
    /// The Settings ▸ Update menu's memory (last check / known latest).
    #[serde(default)]
    pub updater: UpdaterSettings,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            engine: None,
            version: None,
            game_args: String::new(),
            auto_update: true,
            appearance: AppearanceSettings::default(),
            behavior: BehaviorSettings::default(),
            advanced: AdvancedSettings::default(),
            java: JavaSettings::default(),
            rust_engine: RustEngineSettings::default(),
            horizon: HorizonSettings::default(),
            custom_palettes: Vec::new(),
            updater: UpdaterSettings::default(),
        }
    }
}

pub fn load_settings() -> Result<LauncherSettings> {
    let path = settings_path()?;
    if !path.exists() {
        let mut def = LauncherSettings::default();
        // First start ever: stamp the install date (the updater's
        // update.info carries it as INSTALLED_DATE).
        def.updater.installed_date =
            Some(chrono::Local::now().format("%d/%m/%Y").to_string());
        save_settings(&def)?;
        return Ok(def);
    }
    let raw = std::fs::read_to_string(&path)?;
    let mut settings: LauncherSettings = serde_json::from_str(&raw).unwrap_or_default();
    if settings.updater.installed_date.is_none() {
        // The settings file predates the stamp — this run counts as the
        // first start.
        settings.updater.installed_date =
            Some(chrono::Local::now().format("%d/%m/%Y").to_string());
        save_settings(&settings)?;
    }
    Ok(settings)
}

pub fn save_settings(settings: &LauncherSettings) -> Result<()> {
    let path = settings_path()?;
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(settings)?;
    std::fs::write(&tmp, format!("{}\n", json))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "folamc-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create temp home");
        dir
    }

    #[test]
    fn an_older_settings_json_still_loads_and_the_new_fields_save() {
        // A file written before Background palettes existed: no
        // background_* fields, no custom_palettes.
        let old = r#"{"engine":null,"version":null,"game_args":"","auto_update":true,
            "appearance":{"theme":"forest","mode":"light","contrast":"high"}}"#;
        let settings: LauncherSettings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.appearance.theme, "forest");
        assert!(!settings.appearance.background_palettes);
        assert_eq!(settings.appearance.background_source, "wallpaper");
        assert!(settings.appearance.background_seed.is_empty());
        assert!(settings.custom_palettes.is_empty());
        assert!(!settings.appearance.compact_ui);
        assert_eq!(settings.appearance.ui_scale, 75, "Compact UI starts at 75%");

        // And the new fields survive a save/load round trip.
        let mut settings = settings;
        settings.appearance.background_palettes = true;
        settings.appearance.background_source = "picture".into();
        settings.appearance.background_seed = "#1a2b3c".into();
        settings.custom_palettes.push(CustomPalette {
            name: "Dusk".into(),
            seed: "#1a2b3c".into(),
        });
        settings.appearance.compact_ui = true;
        settings.appearance.ui_scale = 140;
        let json = serde_json::to_string(&settings).unwrap();
        let back: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert!(back.appearance.background_palettes);
        assert_eq!(back.appearance.background_source, "picture");
        assert_eq!(back.appearance.background_seed, "#1a2b3c");
        assert_eq!(back.custom_palettes.len(), 1);
        assert!(back.appearance.compact_ui);
        assert_eq!(back.appearance.ui_scale, 140);
        assert_eq!(back.custom_palettes[0].name, "Dusk");
    }

    /// Frosty Glass is gone. A settings.json written while it existed
    /// still carries its keys; they are ignored on load and gone on the
    /// next save, and nothing about the rest of the file changes.
    #[test]
    fn a_settings_file_from_the_frosty_glass_builds_still_loads() {
        let old = r##"{"engine":null,"version":null,"game_args":"","auto_update":true,
            "appearance":{"theme":"sage_ivory","mode":"dark","contrast":"standard",
            "frosty_glass":true,
            "frosty":{"blur_radius":80,"blur_strength":45,"tint":"#4F2E8C",
            "tint_opacity":100,"saturation":200,"noise":12,"corner_radius":0,
            "blur_chrome":false,"blur_settings_page":true}}}"##;
        let settings: LauncherSettings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.appearance.theme, "sage_ivory");
        let saved = serde_json::to_string(&settings).unwrap();
        assert!(!saved.contains("frosty"), "the retired keys are not written back: {saved}");
        let back: LauncherSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.appearance.theme, "sage_ivory");
    }

    #[test]
    fn settings_from_before_horizon_still_load() {
        let mut saved = serde_json::to_value(LauncherSettings {
            game_args: "--demo".into(),
            ..Default::default()
        })
        .unwrap();
        saved.as_object_mut().unwrap().remove("horizon");
        let old: LauncherSettings = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(old.horizon, HorizonSettings::default());
        assert_eq!(old.game_args, "--demo");

        saved["horizon"] = serde_json::json!({"fullscreen": true, "later": 1});
        let partial: LauncherSettings = serde_json::from_value(saved).unwrap();
        assert!(partial.horizon.fullscreen);
        assert_eq!(partial.horizon.window_width, 1280);
    }

    #[test]
    fn data_dir_respects_folamc_home() {
        let tmp = temp_home();
        std::env::set_var("FOLAMC_HOME", &tmp);
        let dir = data_dir().expect("data dir");
        assert_eq!(dir, tmp);
        std::env::remove_var("FOLAMC_HOME");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn legacy_dayz_mc_folder_is_migrated() {
        let tmp = temp_home();
        let legacy = tmp.join("dayz-mc");
        std::fs::create_dir_all(&legacy).expect("legacy dir");
        std::fs::write(legacy.join("launcher.conf"), "#Launcher Config\n").expect("conf");
        migrate_legacy_data_dir(&tmp);
        let migrated = tmp.join("folamc").join("launcher.conf");
        assert!(migrated.is_file(), "launcher.conf must move to folamc/");
        let raw = std::fs::read_to_string(&migrated).expect("read migrated conf");
        assert_eq!(raw, "#Launcher Config\n");
        assert!(!legacy.exists(), "the legacy folder must be renamed away");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn migration_skipped_when_folamc_has_data() {
        let tmp = temp_home();
        let legacy = tmp.join("dayz-mc");
        std::fs::create_dir_all(&legacy).expect("legacy dir");
        std::fs::write(legacy.join("keep.txt"), "old").expect("old file");
        let target = tmp.join("folamc");
        std::fs::create_dir_all(&target).expect("target dir");
        std::fs::write(target.join("new.txt"), "new").expect("new file");
        migrate_legacy_data_dir(&tmp);
        assert!(target.join("new.txt").is_file());
        assert!(legacy.join("keep.txt").is_file(), "legacy folder untouched");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn migration_moves_over_an_empty_folamc() {
        let tmp = temp_home();
        let legacy = tmp.join("dayz-mc");
        std::fs::create_dir_all(&legacy).expect("legacy dir");
        std::fs::write(legacy.join("launcher.conf"), "data").expect("conf");
        // An empty folamc was created by an earlier process that started
        // before the migration could run — it must not block the rename.
        std::fs::create_dir_all(tmp.join("folamc")).expect("empty target");
        migrate_legacy_data_dir(&tmp);
        assert_eq!(
            std::fs::read_to_string(tmp.join("folamc").join("launcher.conf")).expect("migrated"),
            "data"
        );
        assert!(!legacy.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // ── The data-folder override: FOLAMC_HOME, with the old name honoured ──

    fn some(value: &str) -> Option<String> {
        Some(value.to_string())
    }

    #[test]
    fn folamc_home_wins_over_the_old_dayz_mc_home() {
        let picked = home_override_from(some("/new/home"), some("/old/home")).expect("an override");
        assert!(matches!(picked, HomeOverride::New(ref p) if p == std::path::Path::new("/new/home")));
    }

    #[test]
    fn the_old_dayz_mc_home_still_moves_the_folder_but_is_flagged() {
        let picked = home_override_from(None, some("/old/home")).expect("the old name is honoured");
        assert!(matches!(picked, HomeOverride::Legacy(ref p) if p == std::path::Path::new("/old/home")));
    }

    #[test]
    fn an_empty_new_name_falls_back_to_the_old_one() {
        let picked = home_override_from(some(""), some("/old/home")).expect("empty FOLAMC_HOME is unset");
        assert!(matches!(picked, HomeOverride::Legacy(ref p) if p == std::path::Path::new("/old/home")));
    }

    #[test]
    fn neither_name_gives_the_platform_data_dir() {
        assert!(home_override_from(None, None).is_none());
        assert!(home_override_from(some(""), some("")).is_none());
    }
}
