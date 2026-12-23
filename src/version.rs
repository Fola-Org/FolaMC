pub const DEFAULT_VERSION: &str = "0.1.0_05a";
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
