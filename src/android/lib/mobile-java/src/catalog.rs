//! MC version → Java feature level → JRE bundle id mapping.
//!
//! Mirrors the established mobile runtime split (jre8 / jre17 / jre21): a single
//! JVM build does not cover all Minecraft versions, so every instance must
//! resolve to exactly one runtime bundle before launch.

use std::collections::BTreeMap;

/// Java feature level a Minecraft version requires.
///
/// The boundaries follow Minecraft's own toolchain history:
/// - ≤ 1.16.x: Java 8;
/// - 1.17 – 1.20.4: Java 17;
/// - 1.20.5+: Java 21.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum JavaFeatureLevel {
    Java8,
    Java17,
    Java21,
}

impl JavaFeatureLevel {
    /// Resolve the feature level for a Minecraft version string
    /// (`"1.20.4"`, `"1.21"`, `"26.4"`, …).
    ///
    /// Parses `major.minor[.patch]`; unknown/future versions resolve to the
    /// newest level rather than failing, so new releases stay launchable.
    pub fn for_game_version(version: &str) -> Self {
        let parts: Vec<u32> = version
            .split('.')
            .map(|p| p.trim_start_matches('v').parse::<u32>().unwrap_or(0))
            .collect();
        if parts.is_empty() || parts[0] == 0 {
            // Unparseable: assume modern.
            return Self::Java21;
        }
        // Post-"1.x" versioning (e.g. the 26.x scheme) is by definition
        // newer than every 1.x release: newest level.
        if parts[0] > 1 {
            return Self::Java21;
        }
        let minor = *parts.get(1).unwrap_or(&0);
        if minor >= 20 && *parts.get(2).unwrap_or(&0) >= 5 || minor >= 21 {
            Self::Java21
        } else if minor >= 17 {
            Self::Java17
        } else {
            Self::Java8
        }
    }

    pub fn default_bundle_id(self) -> &'static str {
        match self {
            Self::Java8 => "jre8-aarch64",
            Self::Java17 => "jre17-aarch64",
            Self::Java21 => "jre21-aarch64",
        }
    }
}

/// One downloadable runtime bundle in the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Stable identifier, e.g. `jre21-aarch64`.
    pub id: String,
    pub level: JavaFeatureLevel,
    /// Target Android ABI (`aarch64-v8a`, `x86_64`, …).
    pub abi: String,
    /// Version label of the runtime build (`21.0.3+9`).
    pub version: String,
    /// Download URL (P1 will pin real URLs + SHA-256).
    pub url: String,
    /// SHA-256 of the bundle archive.
    pub sha256: String,
    /// Approximate unpacked size in bytes, for storage warnings.
    pub unpacked_bytes: u64,
}

/// Resolves instances to runtime bundles, with a per-user override table
/// (stored beside the instance data; see `provision::BundleLayout`).
#[derive(Clone, Debug, Default)]
pub struct RuntimeCatalog {
    entries: BTreeMap<String, CatalogEntry>,
    /// Game-version overrides for edge cases (snapshots, pinned old
    /// versions on modern JREs).
    overrides: BTreeMap<String, String>,
}

impl RuntimeCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, entry: CatalogEntry) {
        self.entries.insert(entry.id.clone(), entry);
    }

    pub fn get(&self, id: &str) -> Option<&CatalogEntry> {
        self.entries.get(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Set a game-version → bundle-id override (e.g. `"1.7.10"` →
    /// `"jre8-aarch64"` even if a newer jre8 build ships under another id).
    pub fn override_version(&mut self, version: &str, bundle_id: &str) {
        self.overrides
            .insert(version.to_string(), bundle_id.to_string());
    }

    /// Resolve the bundle id an instance should use.
    pub fn resolve(&self, game_version: &str) -> Option<String> {
        if let Some(id) = self.overrides.get(game_version) {
            return Some(id.clone());
        }
        Some(JavaFeatureLevel::for_game_version(game_version).default_bundle_id().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_boundaries() {
        assert_eq!(JavaFeatureLevel::for_game_version("1.7.10"), JavaFeatureLevel::Java8);
        assert_eq!(JavaFeatureLevel::for_game_version("1.16.5"), JavaFeatureLevel::Java8);
        assert_eq!(JavaFeatureLevel::for_game_version("1.17"), JavaFeatureLevel::Java17);
        assert_eq!(JavaFeatureLevel::for_game_version("1.20.4"), JavaFeatureLevel::Java17);
        assert_eq!(JavaFeatureLevel::for_game_version("1.20.5"), JavaFeatureLevel::Java21);
        assert_eq!(JavaFeatureLevel::for_game_version("1.21.4"), JavaFeatureLevel::Java21);
        // FolaMC-style future versions (26.x) stay on the newest level.
        assert_eq!(JavaFeatureLevel::for_game_version("26.4"), JavaFeatureLevel::Java21);
    }

    #[test]
    fn override_wins() {
        let mut cat = RuntimeCatalog::new();
        assert_eq!(cat.resolve("1.7.10").as_deref(), Some("jre8-aarch64"));
        cat.override_version("1.7.10", "jre8-aarch64-lwjgl2");
        assert_eq!(cat.resolve("1.7.10").as_deref(), Some("jre8-aarch64-lwjgl2"));
    }
}
