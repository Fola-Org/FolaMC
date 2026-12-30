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

/// Whether a version string is a Beta's: it carries a standalone `beta`
/// word ("0.1.2 Beta 3", "0.1.2 beta", "beta", "0.1.2-beta" all count);
/// a version merely *containing* the letters (e.g. a codename) does not.
///
/// Pure on purpose — the identity chain ([`is_beta`]) and the tests
/// both run on the same rule, so a new release shape (the Build
/// workflow's channel + label form) is pinned by a test, not by eye.
pub fn has_beta_word(version: &str) -> bool {
    version
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "beta")
}

/// Whether this build was compiled as a Beta (the Build workflow's
/// Release/Beta channel choice).
///
/// The flag rides the version string itself: a Beta build's Version
/// String carries a `beta`/`Beta` word (the workflow composes
/// "0.1.2 Beta 3" — the channel word followed by the dispatcher's
/// label — matching the app's `FolaMC (Beta)` window title), while a
/// Release build passes "0.1.2", "0.1.2 Release 1" or "0.1.2 Release
/// Preview" (no beta word). So the whole channel identity of a build —
/// Beta title, Beta comparisons, Beta badge — follows the ONE variable,
/// baked or overridden, and a locally-built untagged binary is a
/// Release like before.
///
/// The workflow refuses a label that would blur this rule (a Release
/// label containing the word "beta" would read as a Beta build here),
/// so the word always means what it says.
pub fn is_beta() -> bool {
    has_beta_word(&effective_version())
}

/// The build's release-track number the way the launcher shows it
/// beside the version: `(6)` — never "track 6" or "version track 6".
///
/// This is the display form only; the updater keeps comparing the bare
/// [`verid`] number. Every screen that names the running build's track
/// inside a sentence (the Beta confirmations) reads this one helper, so
/// the shape cannot drift between them; a chip or a card reads
/// [`track_number`] instead.
// The display helpers below are read by the screens crate, which compiles
// this file by path; the binary crate compiles it too and calls none of
// them, which rustc would otherwise report as dead code here.
#[allow(dead_code)]
pub fn track_label() -> String {
    format!("({})", verid())
}

/// The build's release-track number the way it reads inside a chip, a
/// pill or a card — the bare number: `8`. A pill is its own enclosure, so
/// the parentheses [`track_label`] uses in a sentence would only add a
/// second pair of brackets around the same digits.
#[allow(dead_code)]
pub fn track_number() -> String {
    verid().to_string()
}

/// The launcher's user-facing version line: the version with its `v`
/// prefix — `v0.1.2 Beta 3`. The track label is separate
/// ([`track_label`]) so a screen can place it as its own chip.
#[allow(dead_code)]
pub fn display_version() -> String {
    format!("v{}", version())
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
            .map(super::has_beta_word)
            .unwrap_or(false);
        let runtime_set = std::env::var("FOLAMC_VERSION").ok().is_some();
        if !baked_beta && !runtime_set {
            assert!(!is_beta());
        }
    }

    /// The Build workflow's identity form — `<base> <Channel> <label>`
    /// — read back exactly as the binary bakes it. Every row of the
    /// dispatch form's table: a Beta always carries the word (with or
    /// without a label), a Release never does, whatever its label says.
    #[test]
    fn has_beta_word_reads_the_channel_label_form() {
        // Beta — the channel word, with and without a label.
        assert!(super::has_beta_word("0.1.2 Beta 3"));
        assert!(super::has_beta_word("0.1.2 Beta"));
        assert!(super::has_beta_word("0.1.2 Beta Preview"));
        assert!(
            super::has_beta_word("0.1.2 beta 3"),
            "the lowercase spelling still counts"
        );
        // Release — the channel word never makes a Beta, with or
        // without a label.
        assert!(!super::has_beta_word("0.1.2 Release 1"));
        assert!(!super::has_beta_word("0.1.2 Release Preview"));
        assert!(!super::has_beta_word("0.1.2 Release"));
        assert!(!super::has_beta_word("0.1.2"));
        // The word must stand alone: a codename merely containing the
        // letters is not a Beta marker.
        assert!(!super::has_beta_word("0.1.2 Betamax"));
        assert!(!super::has_beta_word("0.1.2 Alphabet"));
        assert!(!super::has_beta_word("0.1.2 Rebate"));
        // …and the older spellings keep working (a local --version).
        assert!(super::has_beta_word("0.1.1 beta"));
        assert!(super::has_beta_word("0.1.1-beta"));
        assert!(super::has_beta_word("beta"));
    }

    /// The track is shown as a parenthesised number — `(6)` — with no
    /// "track" / "version track" wording left anywhere the helper feeds.
    #[test]
    fn track_label_is_a_parenthesised_number() {
        let label = super::track_label();
        assert_eq!(label, format!("({})", verid()));
        assert!(
            label.starts_with('(') && label.ends_with(')'),
            "got {label}"
        );
        assert!(
            label[1..label.len() - 1]
                .chars()
                .all(|c| c.is_ascii_digit()),
            "the track label carries only the number: {label}"
        );
        assert!(!label.to_ascii_lowercase().contains("track"), "got {label}");
    }

    /// Inside a chip the track is the bare number — the same digits the
    /// parenthesised label carries, with no brackets and nothing else.
    #[test]
    fn track_number_is_the_bare_number() {
        let number = super::track_number();
        assert_eq!(number, verid().to_string());
        assert_eq!(super::track_label(), format!("({number})"));
        assert!(number.chars().all(|c| c.is_ascii_digit()), "got {number}");
    }

    /// The display line is the version behind a `v` — nothing else is
    /// added to it (the track label is a separate chip).
    #[test]
    fn display_version_is_the_version_behind_a_v() {
        let shown = super::display_version();
        assert_eq!(shown, format!("v{}", version()));
        assert!(!shown.contains(&super::track_label()), "got {shown}");
    }

    /// The Beta flag and the display line agree with the identity chain
    /// they were built from (the bake, else the runtime override, else
    /// the in-source default).
    #[test]
    fn is_beta_follows_the_effective_version() {
        assert_eq!(is_beta(), super::has_beta_word(&version()));
    }
}
