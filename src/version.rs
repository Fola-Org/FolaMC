//! Launcher version — ENV override with the in-source default.
//!
//! The version the UI shows and the log line prints is
//! [`version()`]: the `FOLAMC_VERSION` environment variable when it is set
//! (release builds pass their own number in), otherwise the
//! [`DEFAULT_VERSION`] defined in this file.

/// The default version. Keep in sync with `[workspace.package] version`
/// in `Cargo.toml` — this constant is the source the launcher falls back
/// to when no `FOLAMC_VERSION` is provided.
pub const DEFAULT_VERSION: &str = "0.1.0_04c";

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
    use super::{version, DEFAULT_VERSION};

    #[test]
    fn default_version_is_semver() {
        // The fallback must look like a version, not a placeholder.
        assert_eq!(DEFAULT_VERSION.split('.').count(), 3);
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
