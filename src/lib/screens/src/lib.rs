//! FolaMC's launcher screens.
//!
//! - `loginscreen` — the Microsoft / Ely.By / offline sign-in screen
//! - `modeselect`  — the engine (Java / Rust) selector
//! - `javaclient`  — the Java-mode surface (Home, Instances, Discover,
//!   Skins, Gallery, Servers, Settings, the preparing/picker dialogs)
//!
//! Split from the binary crate so screen edits do not recompile the
//! launcher shell (and its release LTO link) — the old single-crate build
//! recompiled everything on every change.

pub mod javaclient;
pub mod loginscreen;
pub mod modeselect;

/// Settings helpers the shell uses at startup (theme scheme resolution).
pub use javaclient::settings::{theme_scheme_of, ui_scale_of};
pub use folamc_ui_kit::scale;

/// Whether this build was compiled with the opt-in `offline-login` feature.
pub const fn is_offline_login_enabled() -> bool {
    cfg!(feature = "offline-login")
}

/// `crate::launcher` inside the screens = launcher-core (compat shim).
#[path = "launcher.rs"]
pub mod launcher;

/// The screens' host navigation: the binary crate's RootView registers the
/// three `open_*` jumps here, so the screens never depend on the shell
/// crate (which depends on them — a cycle otherwise).
pub mod nav;

/// `crate::version` inside the screens (the shared `src/version.rs`).
#[path = "../../../version.rs"]
pub mod version;
