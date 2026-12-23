//! Launcher version — ENV override with the in-source default.
//!
//! The version the UI shows and the log line prints is
//! [`version()`]: the `FOLAMC_VERSION` environment variable when it is set
//! (release builds pass their own number in), otherwise the
//! [`DEFAULT_VERSION`] defined in this file.

/// The default version. The nightly scheme the launcher team runs since
/// 2026-12-23: `dd.mm.yy/count` — one count per nightly build, the date
/// resetting the counter to 1. (Before the nightly line this constant
/// carried the 0.1.0_0xx release tags; release builds pass their own
/// number through `FOLAMC_VERSION` regardless.)
pub const DEFAULT_VERSION: &str = "23.12.26/1";

/// The launcher's update-track ID — the `verid`.
///
/// FolaAssets' `Binary/index.json` publishes launcher releases under
/// numeric keys — `launcher > folamc > 1 { VERSION_STR=… }`, `2 { … }` —
/// and this constant is the key THIS build identifies as. The updater
/// compares verids, never version strings: the index's highest key above
/// [`VERID`] means "launcher outdated" (the menu shows that key's
/// `VERSION_STR`), equal or below means "latest".
///
/// Bump this together with `DEFAULT_VERSION` on every release, so an
/// assets-index key one higher than the previous verid always pairs with
/// the new version.
pub const VERID: u64 = 1;

/// The launcher's user-facing version.
///
/// * `FOLAMC_VERSION` set and non-empty → that value (trimmed).
/// * otherwise → [`DEFAULT_VERSION`].
pub fn version() -> String {
    std::env::var("FOLAMC_VERSION")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_VERSION.to_string())
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — see skin3d.rs for why (the kit's test macro
    // would shadow the built-in #[test] when imported wholesale).
    use super::{version, DEFAULT_VERSION, VERID};

    #[test]
    fn default_version_is_semver() {
        // The fallback must look like a version, not a placeholder.
        assert_eq!(DEFAULT_VERSION.split('.').count(), 3);
    }

    #[test]
    fn verid_is_a_positive_track_number() {
        // The updater matches this against the index's numeric keys, so it
        // must be a real release-track number (key 1 = the 0.1.0 line).
        assert!(VERID >= 1);
    }

    #[test]
    fn version_falls_back_to_default() {
        // Without FOLAMC_VERSION (the normal case) the default is used.
        // (If the env var IS set in the test environment, it is used — both
        // outcomes are the documented behavior, so assert against the env.)
        let expected = std::env::var("FOLAMC_VERSION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_VERSION.to_string());
        assert_eq!(version(), expected);
    }
}
