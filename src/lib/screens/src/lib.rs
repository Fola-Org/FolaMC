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

/// The build-time environment switch this crate's `build.rs` re-emits: on
/// only when the variable was exactly `1` when the crate was built, and
/// only in a build that carries the opt-in feature above. It is a constant
/// for the whole build — screens read it to decide what exists at all.
pub const fn env_switch_on() -> bool {
    // A const fn may not compare `str`, so the value is compared as bytes.
    let on = match option_env!("BUILD_OFFLINE") {
        Some(value) => matches!(value.as_bytes(), b"1"),
        None => false,
    };
    cfg!(feature = "offline-login") && on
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_switch_is_off_unless_the_build_said_otherwise() {
        let built_with_the_variable = matches!(option_env!("BUILD_OFFLINE"), Some("1"));
        if !built_with_the_variable {
            // The default build: the variable was unset or not "1".
            assert!(!crate::env_switch_on());
        } else {
            // Built with it: the switch still follows the feature it needs.
            assert_eq!(crate::env_switch_on(), cfg!(feature = "offline-login"));
        }
    }
}
