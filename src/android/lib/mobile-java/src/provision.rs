//! On-disk layout and verification model for runtime bundles.
//!
//! Bundles are *content*, not code: downloaded archives unpacked under the
//! FolaMC data folder (renamed `folamc` on desktop, 2026-12-19), never compiled
//! into the APK. This keeps the app small
//! and lets runtimes upgrade independently of app releases.

use std::path::{Path, PathBuf};

/// SHA-256 digest of a bundle archive (hex-encoded, 64 chars).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checksum(pub String);

impl Checksum {
    pub fn is_valid_hex(&self) -> bool {
        self.0.len() == 64
            && self
                .0
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}

/// Where a bundle lives once provisioned.
///
/// Layout (host root is the platform data dir, `folamc` on desktop and the
/// app-external files dir on Android):
///
/// ```text
/// folamc/
/// └── engine/
///     ├── jres/
///     │   └── <bundle-id>/
///     │       ├── MANIFEST.json      (id, version, abi, sha256)
///     │       └── bin/… lib/…        (OpenJDK-style runtime tree)
///     └── renderers/<abi>/           the translation shims (gl4es, ANGLE)
/// ```
#[derive(Clone, Debug)]
pub struct BundleLayout {
    /// `<data>/engine/jres/<bundle-id>`
    pub root: PathBuf,
}

impl BundleLayout {
    pub fn new(data_dir: &Path, bundle_id: &str) -> Self {
        Self {
            root: data_dir.join("engine").join("jres").join(bundle_id),
        }
    }

    /// True when the bundle root exists and contains a manifest.
    pub fn is_provisioned(&self) -> bool {
        self.root.join("MANIFEST.json").is_file()
    }

    /// `libjvm.so` inside the runtime tree (path shape verified against the
    /// bundle's own manifest at load time by the P2 bridge).
    pub fn jvm_library(&self) -> PathBuf {
        self.root.join("lib").join("server").join("libjvm.so")
    }

    /// A translation shim under the engine's shared renderer folder
    /// (`<data>/engine/renderers/<abi>/<so>`), not inside one bundle.
    pub fn renderer_library(data_dir: &Path, abi_slot: &str, so_name: &str) -> PathBuf {
        data_dir
            .join("engine")
            .join("renderers")
            .join(abi_slot)
            .join(so_name)
    }
}

/// Errors from the P1 provisioning pipeline.
#[derive(Debug)]
pub enum ProvisionError {
    MissingBundle { bundle_id: String },
    ChecksumMismatch { bundle_id: String },
    Io(String),
    Manifest(String),
}

impl std::fmt::Display for ProvisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingBundle { bundle_id } => {
                write!(f, "runtime bundle `{bundle_id}` is not provisioned")
            }
            Self::ChecksumMismatch { bundle_id } => {
                write!(f, "runtime bundle `{bundle_id}` failed SHA-256 verification")
            }
            Self::Io(e) => write!(f, "bundle io error: {e}"),
            Self::Manifest(e) => write!(f, "bundle manifest error: {e}"),
        }
    }
}

impl std::error::Error for ProvisionError {}
