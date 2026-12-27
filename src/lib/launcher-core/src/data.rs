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
/// storage). Desktop never sets this — it uses `DAYZ_MC_HOME` / the
/// platform data dir.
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

/// Returns `.../folamc` base data directory, creating it if missing.
pub fn data_dir() -> Result<PathBuf> {
    if let Some(p) = BASE_DIR.get() {
        std::fs::create_dir_all(p)?;
        return Ok(p.clone());
    }
    if let Ok(custom) = std::env::var("FOLAMC_HOME") {
        let p = PathBuf::from(custom);
        std::fs::create_dir_all(&p)?;
        return Ok(p);
    }
    if let Ok(custom) = std::env::var("DAYZ_MC_HOME") {
        let p = PathBuf::from(custom);
        std::fs::create_dir_all(&p)?;
        return Ok(p);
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
    /// Where that background comes from: "picture" | "wallpaper".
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
    /// "Frosty Glass": Android 17's window blurs (source.android.com/docs/
    /// core/display/window-blurs) — the desktop behind the launcher is
    /// blurred and tinted through a translucent window. Off by default.
    #[serde(default)]
    pub frosty_glass: bool,
    /// Every knob of the frosty glass look. Kept even while the feature is
    /// off, so turning it back on restores the exact look.
    #[serde(default)]
    pub frosty: FrostyGlassSettings,
}

/// The Frosty Glass look (Appearance ▸ Windows & Blurs): what gets blurred,
/// how strong, and which tint rides on top. Everything lives in settings.json
/// under `appearance.frosty`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FrostyGlassSettings {
    /// The blur radius in dp — the "blur_radius" of Android's window blur,
    /// how far the desktop behind the window smears out.
    #[serde(default = "default_frosty_radius")]
    pub blur_radius: u32,
    /// How strong the window-level blur is, 0-100% — below 100 the blur is
    /// mixed with a clear view of the desktop.
    #[serde(default = "default_frosty_strength")]
    pub blur_strength: u32,
    /// The tint colour painted over the blur, `#rrggbb`.
    #[serde(default = "default_frosty_tint")]
    pub tint: String,
    /// How opaque that tint is, 0-100%.
    #[serde(default = "default_frosty_tint_opacity")]
    pub tint_opacity: u32,
    /// Colour saturation of the blurred content behind, 0-200% (Android's
    /// blur "saturation" knob; >100% makes the frost pop).
    #[serde(default = "default_frosty_saturation")]
    pub saturation: u32,
    /// Film grain over the frost, 0-100% — 0 is plain glass (the
    /// reference's Haze materials ship 15% grain by default).
    #[serde(default = "default_frosty_noise")]
    pub noise: u32,
    /// The corner radius of the launcher's frosted pane, in px.
    #[serde(default = "default_frosty_corner_radius")]
    pub corner_radius: u32,
    /// Whether the side rail + top bar share the frost.
    #[serde(default = "default_frosty_chrome")]
    pub blur_chrome: bool,
    /// Whether the fullscreen Settings page shares the frost.
    #[serde(default = "default_frosty_chrome")]
    pub blur_settings_page: bool,
}

fn default_frosty_radius() -> u32 {
    // material-3-frosted: AOSP's window-blur guidance says "80 px =
    // good frosted glass" — the reference look the launcher ships with.
    80
}
fn default_frosty_strength() -> u32 {
    // Fully frosted, like every glass preset in the reference (Haze's
    // materials blur the backdrop outright; the strength mix stays a
    // knob for the user who wants a clearer view).
    100
}
fn default_frosty_tint() -> String {
    // GlassStyle.regular's white tint — glass, not a dark dim layer.
    "#FFFFFF".to_string()
}
fn default_frosty_tint_opacity() -> u32 {
    // GlassStyle.regular: tint White @ 16% alpha.
    16
}
fn default_frosty_saturation() -> u32 {
    110
}
fn default_frosty_corner_radius() -> u32 {
    // The reference's dialog shape: 28dp corners.
    28
}
fn default_frosty_noise() -> u32 {
    // Haze's default noiseFactor 0.15 — the grain that keeps big frosted
    // panes from banding.
    15
}
fn default_frosty_chrome() -> bool {
    true
}

impl Default for FrostyGlassSettings {
    fn default() -> Self {
        Self {
            blur_radius: default_frosty_radius(),
            blur_strength: default_frosty_strength(),
            tint: default_frosty_tint(),
            tint_opacity: default_frosty_tint_opacity(),
            saturation: default_frosty_saturation(),
            noise: default_frosty_noise(),
            corner_radius: default_frosty_corner_radius(),
            blur_chrome: default_frosty_chrome(),
            blur_settings_page: default_frosty_chrome(),
        }
    }
}

impl FrostyGlassSettings {
    /// The tint colour as a `#rrggbb` u32 (0xRRGGBB); the default tint when
    /// the stored string does not parse.
    pub fn tint_rgb(&self) -> u32 {
        let hex = self.tint.trim().trim_start_matches('#');
        if hex.len() == 6 {
            if let Ok(value) = u32::from_str_radix(&hex.to_ascii_lowercase(), 16) {
                return value;
            }
        }
        0xFFFFFF
    }

    /// The tint colour as GPUI's 0xRRGGBBAA (alpha from `tint_opacity`).
    pub fn tint_argb(&self) -> u32 {
        let alpha = (self.tint_opacity.clamp(0, 100) as f32 / 100.0 * 255.0).round() as u32;
        (self.tint_rgb() << 8) | (alpha & 0xFF)
    }

    /// One-time migration: a settings file still carrying the PRE-reference
    /// defaults (radius 24, strength 60, the dark `#1B1B1F` tint at 55%,
    /// no grain, 18px corners) moves to the material-3-frosted reference
    /// defaults, so an existing install actually SEES the reworked look —
    /// defaults alone would leave it on the values it already saved. A
    /// knob the user really moved is left exactly as they set it.
    pub fn migrate_reference_defaults(&mut self) {
        if *self == Self::pre_reference_defaults() {
            *self = Self::default();
        }
    }

    /// The defaults the pre-reference build wrote — the migration's
    /// before-picture.
    fn pre_reference_defaults() -> Self {
        Self {
            blur_radius: 24,
            blur_strength: 60,
            tint: "#1B1B1F".to_string(),
            tint_opacity: 55,
            saturation: 110,
            noise: 0,
            corner_radius: 18,
            blur_chrome: true,
            blur_settings_page: true,
        }
    }
}

fn default_background_source() -> String {
    "wallpaper".to_string()
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            // Sage ivory — the green scheme the nightly runs in (the
            // launcher's face since the Dec-23 video): every fresh
            // install starts there instead of the purple Baseline, and
            // an explicit "baseline" in an existing settings.json still
            // wins over this default.
            theme: "sage_ivory".into(),
            mode: "dark".into(),
            contrast: "standard".into(),
            background_palettes: false,
            background_source: default_background_source(),
            background_picture: String::new(),
            background_seed: String::new(),
            frosty_glass: false,
            frosty: FrostyGlassSettings::default(),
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
    // Frosty Glass: a file saved before the material-3-frosted rework
    // still carries the OLD defaults — bump it to the reference look
    // once (any knob the user actually moved is left alone).
    settings.appearance.frosty.migrate_reference_defaults();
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
    fn frosty_reference_defaults_match_the_material_3_frosted_reference() {
        // AOSP 80px frosted blur, fully frosted, white tint at 16%,
        // 15% grain, 28dp corners — the reference look the launcher
        // ships with.
        let def = FrostyGlassSettings::default();
        assert_eq!(def.blur_radius, 80);
        assert_eq!(def.blur_strength, 100);
        assert_eq!(def.tint.to_ascii_uppercase(), "#FFFFFF");
        assert_eq!(def.tint_opacity, 16);
        assert_eq!(def.noise, 15);
        assert_eq!(def.corner_radius, 28);
        assert_eq!(def.tint_rgb(), 0xFFFFFF);
        assert_eq!(def.tint_argb() >> 8, 0xFFFFFF);
        assert_eq!((def.tint_argb() & 0xFF), 41, "16% alpha ≈ 41/255");
    }

    #[test]
    fn frosty_old_defaults_migrate_a_touched_knob_stays() {
        // The before-picture (what a pre-reference file saved) moves to
        // the reference defaults…
        let mut old = FrostyGlassSettings::pre_reference_defaults();
        old.migrate_reference_defaults();
        assert_eq!(old, FrostyGlassSettings::default());
        // …but ONE moved knob pins the whole set to the user's choice.
        let mut touched = FrostyGlassSettings::pre_reference_defaults();
        touched.blur_radius = 37; // anything but the old default
        touched.migrate_reference_defaults();
        assert_eq!(touched.blur_radius, 37);
        assert_eq!(touched.tint, "#1B1B1F", "the rest stays as the user had it");
        // And an already-migrated file is a no-op away from the floor.
        let mut fresh = FrostyGlassSettings::default();
        fresh.migrate_reference_defaults();
        assert_eq!(fresh, FrostyGlassSettings::default());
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

        // And the new fields survive a save/load round trip.
        let mut settings = settings;
        settings.appearance.background_palettes = true;
        settings.appearance.background_source = "picture".into();
        settings.appearance.background_seed = "#1a2b3c".into();
        settings.custom_palettes.push(CustomPalette {
            name: "Dusk".into(),
            seed: "#1a2b3c".into(),
        });
        let json = serde_json::to_string(&settings).unwrap();
        let back: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert!(back.appearance.background_palettes);
        assert_eq!(back.appearance.background_source, "picture");
        assert_eq!(back.appearance.background_seed, "#1a2b3c");
        assert_eq!(back.custom_palettes.len(), 1);
        assert_eq!(back.custom_palettes[0].name, "Dusk");
    }

    #[test]
    fn frosty_glass_is_off_by_default_and_fully_round_trips() {
        // A settings.json written before Frosty Glass existed: no
        // frosty_glass / frosty keys at all — the feature must load OFF,
        // not crash, and carry its own defaults.
        let old = r#"{"engine":null,"version":null,"game_args":"","auto_update":true,
            "appearance":{"theme":"sage_ivory","mode":"dark","contrast":"standard"}}"#;
        let settings: LauncherSettings = serde_json::from_str(old).unwrap();
        assert!(!settings.appearance.frosty_glass);
        // The material-3-frosted reference defaults (see
        // migrate_reference_defaults): 80px frosted blur, white tint.
        assert_eq!(settings.appearance.frosty.blur_radius, 80);
        assert_eq!(settings.appearance.frosty.tint_rgb(), 0xFFFFFF);

        // The user's exact look survives a save/load round trip, and the
        // tint alpha rides tint_opacity into the 0xAARRGGBB-free form the
        // renderer paints (0xRRGGBBAA: alpha last).
        let mut settings = settings;
        settings.appearance.frosty_glass = true;
        settings.appearance.frosty.blur_radius = 80;
        settings.appearance.frosty.blur_strength = 45;
        settings.appearance.frosty.tint = "#4F2E8C".into();
        settings.appearance.frosty.tint_opacity = 100;
        settings.appearance.frosty.saturation = 200;
        settings.appearance.frosty.noise = 12;
        settings.appearance.frosty.corner_radius = 0;
        settings.appearance.frosty.blur_chrome = false;
        let json = serde_json::to_string(&settings).unwrap();
        let mut back: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert!(back.appearance.frosty_glass);
        assert_eq!(back.appearance.frosty.blur_radius, 80);
        assert_eq!(back.appearance.frosty.tint, "#4F2E8C");
        assert_eq!(back.appearance.frosty.tint_rgb(), 0x4F2E8C);
        assert_eq!(back.appearance.frosty.tint_argb(), 0x4F2E8CFF);
        assert!(!back.appearance.frosty.blur_chrome);

        // A malformed tint falls back to the default instead of panicking.
        back.appearance.frosty.tint = "not a colour".into();
        assert_eq!(back.appearance.frosty.tint_rgb(), 0xFFFFFF);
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
}
