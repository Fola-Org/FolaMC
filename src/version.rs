/// The version identity's in-source fallback. A build compiled through
/// the Build workflow (or build.sh --version/--verid) BAKES the real
/// identity in at compile time — see [`BAKED_VERSION_RAW`] /
/// [`BAKED_VERID_RAW`] — so these two only speak for a plain local
/// `cargo build` that exported nothing.
pub const DEFAULT_VERSION: &str = "0.1.1";
pub const VERID: u64 = 3;

/// The raw `FOLAMC_VERSION` this crate was COMPILED under — the Build
/// workflow's Version String input (build.sh's --version), exported to
/// every cargo invocation. `option_env!` is resolved by rustc when the
/// crate compiles, so the value is baked into the binary: the released
/// AppImage/exe reports it with no environment variable set at runtime.
/// `None` = a local build that exported nothing.
///
/// Every crate that compiles this file (the launcher, the screens crate,
/// the Android library) re-emits the variable through its own build.rs,
/// so a changed identity re-bakes even against a warm target cache.
pub const BAKED_VERSION_RAW: Option<&str> = option_env!("FOLAMC_VERSION");

/// The raw `FOLAMC_VERID` this crate was compiled under (same baking
/// rule as [`BAKED_VERSION_RAW`]).
pub const BAKED_VERID_RAW: Option<&str> = option_env!("FOLAMC_VERID");

/// The effective version string (trimmed): the build-time bake first — a
/// released binary's identity is fixed by the workflow dispatch, and no
/// stray environment variable on a user's machine can change it — then
/// the runtime override (local dev testing on an unbaked build), then
/// the in-source default.
fn effective_version() -> String {
    if let Some(baked) = BAKED_VERSION_RAW.map(str::trim).filter(|v| !v.is_empty()) {
        return baked.to_string();
    }
    if let Some(runtime) = std::env::var("FOLAMC_VERSION")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return runtime;
    }
    DEFAULT_VERSION.to_string()
}

/// The launcher's user-facing version — the baked Version String when the
/// build shipped one, else the runtime override, else [`DEFAULT_VERSION`].
pub fn version() -> String {
    effective_version()
}

/// The build's release-track number — the id the updater compares against
/// the release page's tags (`r<N>` / `b<N>`). The baked VersionID the
/// workflow dispatched with comes first; a local build falls back to the
/// runtime override, then the in-source default.
pub fn verid() -> u64 {
    if let Some(baked) = BAKED_VERID_RAW
        .map(str::trim)
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|id| *id >= 1)
    {
        return baked;
    }
    if let Some(runtime) = std::env::var("FOLAMC_VERID")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|id| *id >= 1)
    {
        return runtime;
    }
    VERID
}

/// Whether this build was compiled as a Beta (the Build workflow's
/// Release/Beta choice).
///
/// The flag rides the version string itself: a Beta build's Version
/// String carries a `beta`/`Beta` word (the workflow passes "0.1.1
/// beta" — matching the app's `FolaMC (Beta)` window title), while a
/// Release build passes the plain "0.1.1". So the whole channel identity
/// of a build — Beta title, Beta comparisons, Beta badge — follows the
/// ONE variable, baked or overridden, and a locally-built untagged
/// binary is a Release like before.
///
/// The word must stand alone ("0.1.1 beta", "beta", "0.1.1-beta" all
/// count); a version merely *containing* the letters (e.g. a codename)
/// does not.
pub fn is_beta() -> bool {
    effective_version()
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "beta")
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — see skin3d.rs for why (the kit's test macro
    // would shadow the built-in #[test] when imported wholesale).
    use super::{is_beta, verid, version, DEFAULT_VERSION, VERID};

    /// The expectation the tests mirror: the same bake → runtime →
    /// default chain the functions run.
    fn expected_version() -> String {
        super::BAKED_VERSION_RAW
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .or_else(|| {
                std::env::var("FOLAMC_VERSION")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
            })
            .unwrap_or_else(|| DEFAULT_VERSION.to_string())
    }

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
    fn version_falls_back_through_the_chain() {
        // The bake wins when one shipped; else the runtime override; else
        // the in-source default. (A test binary compiled by the workflow
        // bakes the dispatched Version String, so the expectation mirrors
        // the same chain.)
        assert_eq!(version(), expected_version());
    }

    #[test]
    fn verid_falls_back_through_the_chain() {
        let expected = super::BAKED_VERID_RAW
            .map(str::trim)
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|id| *id >= 1)
            .or_else(|| {
                std::env::var("FOLAMC_VERID")
                    .ok()
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .filter(|id| *id >= 1)
            })
            .unwrap_or(VERID);
        assert_eq!(verid(), expected);
    }

    #[test]
    fn beta_is_a_standalone_word_not_a_substring() {
        // Only a standalone "beta" word counts — pinned through the real
        // identity chain: with no bake and no runtime override, the
        // default string carries no beta word.
        let baked_beta = super::BAKED_VERSION_RAW
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| {
                v.to_ascii_lowercase()
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|word| word == "beta")
            })
            .unwrap_or(false);
        let runtime_set = std::env::var("FOLAMC_VERSION").ok().is_some();
        if !baked_beta && !runtime_set {
            assert!(!is_beta());
        }
    }
}
