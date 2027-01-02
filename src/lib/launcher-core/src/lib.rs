//! FolaMC launcher core — the launcher logic shared by every front-end.
//!
//! PrismLauncher-style `logic/` tree: auth (Microsoft device-code, Ely.By,
//! offline), accounts/sessions, settings.json, the data folder, the Java
//! catalog (Minecraft versions, Modrinth/CurseForge, loaders), instance
//! management, client-jar downloads, dependency probes, Discord Rich
//! Presence, and the launcher folder layout.
//!
//! The crate is deliberately UI-free: the desktop app (GPUI) and the
//! Android engine (`src/android/lib/mobile-java`) both link it and render
//! their own front-ends over the same behavior.
//!
//! Desktop uses the platform data dir (or `FOLAMC_HOME`; the old
//! `DAYZ_MC_HOME` name still works for one more release); a mobile host
//! pins its private storage first via [`data::set_base_dir`].

/// Whether this build was compiled with the opt-in `offline-login` feature.
/// Standard builds keep offline profile login out of the UI and backend.
pub const fn is_offline_login_enabled() -> bool {
    cfg!(feature = "offline-login")
}

pub mod auth;
pub mod config;
pub mod data;
pub mod deps;
pub mod discord;
pub mod downloads;
pub mod elyby;
pub mod horizon;
pub mod icons;
pub mod java;
pub mod launcher_info;
pub mod palette;
pub mod rust;
pub mod saved_skins;
pub mod server;
pub mod themepack;
pub mod skins;
pub mod update;
pub mod versions;
