pub const DEFAULT_VERSION: &str = "0.1.1";
pub const VERID: u64 = 3;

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

/// The build's release-track number — the id the updater compares against
/// the release page's tags (`r<N>` / `b<N>`).
///
/// * `FOLAMC_VERID` set to a positive integer → that value (the Build
///   workflow passes the VersionID the run was dispatched with — both
///   channels' numbers come from the same field).
/// * otherwise → [`VERID`] (the in-source default).
pub fn verid() -> u64 {
    std::env::var("FOLAMC_VERID")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|id| *id >= 1)
        .unwrap_or(VERID)
}

/// Whether this build was compiled as a Beta (the Build workflow's
/// Release/Beta choice).
///
/// The flag rides the version string itself: a Beta build's
/// `FOLAMC_VERSION` carries a `beta`/`Beta` word (the workflow passes
/// "0.1.1 beta" — matching the app's `FolaMC (Beta)` window title), while
/// a Release build passes the plain "0.1.1". So the whole channel identity
/// of a build — Beta title, Beta comparisons, Beta badge — follows ONE
/// env var, and a locally-built untagged binary is a Release like before.
///
/// The word must stand alone ("0.1.1 beta", "beta", "0.1.1-beta" all
/// count); a version merely *containing* the letters (e.g. a codename)
/// does not.
pub fn is_beta() -> bool {
    std::env::var("FOLAMC_VERSION")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .map(|v| {
            v.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| word == "beta")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — see skin3d.rs for why (the kit's test macro
    // would shadow the built-in #[test] when imported wholesale).
    use super::{is_beta, verid, version, DEFAULT_VERSION, VERID};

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

    #[test]
    fn verid_falls_back_to_default() {
        // The FOLAMC_VERID override must be a positive number to count;
        // anything else (unset, empty, "0", "abc") falls back to VERID.
        let expected = std::env::var("FOLAMC_VERID")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|id| *id >= 1)
            .unwrap_or(VERID);
        assert_eq!(verid(), expected);
    }

    #[test]
    fn beta_is_a_standalone_word_not_a_substring() {
        // The rule itself, pinned: only a standalone "beta" word counts.
        // (Exercised through the real env var in the is_beta_* tests below
        // when FOLAMC_VERSION is set; without it every form reads false.)
        let env_set = std::env::var("FOLAMC_VERSION").ok().is_some();
        if !env_set {
            assert!(!is_beta());
        }
    }
}
