//! Installed-FolaMC detection.
//!
//! The wizard shows "Reinstall" (page 2) and "Update" (page 3) only when a
//! FolaMC is already on the device. Detection reads the installer's own
//! manifest (`folamc-install.json`, written by the Install step) from the
//! well-known install folders, and falls back to the launcher's data folder
//! (`launcher-core::data`) — a launcher installed by other means still
//! counts as installed, it just has no recorded version.

use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The install type picked on page 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// Full per-user install in the standard programs folder.
    Complete,
    /// A standalone folder the user points at.
    Portable,
    /// Replace the install the manifest recorded (only offered when one
    /// was detected).
    Reinstall,
}

impl InstallKind {
    /// The manifest label for the finished install.
    pub fn as_label(self) -> &'static str {
        match self {
            InstallKind::Complete => "complete",
            InstallKind::Portable => "portable",
            InstallKind::Reinstall => "reinstall",
        }
    }
}

/// What the Install step records about a completed installation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallManifest {
    /// The display version installed ("0.1.0" — the index's VERSION_STR).
    pub version: String,
    /// The index track number the version came from.
    pub verid: u64,
    /// "complete" | "portable" | "reinstall" | "update".
    pub install_type: String,
    /// Where the launcher now lives.
    pub install_dir: PathBuf,
    /// RFC 3339 timestamp of the install.
    pub installed_at: String,
}

/// The result of looking for an existing FolaMC.
#[derive(Clone, Debug, Default)]
pub struct InstalledInfo {
    /// The manifest found in a well-known install folder, if any.
    pub manifest: Option<InstallManifest>,
    /// Whether the launcher's own data folder exists (the launcher has run
    /// here before, even if this installer did not place it).
    pub data_dir_present: bool,
}

impl InstalledInfo {
    /// Whether the device has a FolaMC the wizard should offer Reinstall /
    /// Update for.
    pub fn is_installed(&self) -> bool {
        self.manifest.is_some() || self.data_dir_present
    }
}

/// The manifest file name inside an install folder.
const MANIFEST_NAME: &str = "folamc-install.json";

/// The default **Complete** install location.
///
/// - **Windows**: `C:\Program Files\FolaMC` — the program (folamc.exe and
///   its .dlls) goes there (the user's ZIP-work spec: "For windows install
///   put the program in C:/Program Files/FolaMC/").
/// - **Linux**: `~/.local/bin/FolaMC-launcher` — a programs folder, NOT
///   the data folder (the user's spec: "Fix the installation place from
///   .local/share/FolaMC to .local/bin/FolaMC-launcher, share does use
///   for data"; the launcher keeps its DATA under
///   `~/.local/share/folamc` as before — only the PROGRAM moves).
/// - **macOS**: `~/Applications/FolaMC`.
pub fn default_complete_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        dirs_override()
            .map(|d| d.join("FolaMC"))
            .or_else(|| {
                // Program Files needs the machine's real path (x86/x64
                // redirection is irrelevant for a 64-bit-only program).
                std::env::var_os("ProgramFiles")
                    .or_else(|| std::env::var_os("ProgramW6432"))
                    .map(|base| PathBuf::from(base).join("FolaMC"))
            })
            .or_else(dirs::data_local_dir)
            .map(|d| d.join("Programs").join("FolaMC"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\FolaMC"))
    }
    #[cfg(target_os = "macos")]
    {
        dirs_override()
            .or_else(dirs::home_dir)
            .map(|h| h.join("Applications").join("FolaMC"))
            .unwrap_or_else(|| PathBuf::from("/Applications/FolaMC"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs_override()
            .or_else(dirs::home_dir)
            // The program lives in ~/.local/bin/FolaMC-launcher — the
            // data dir (~/.local/share) is for DATA, not programs.
            .map(|h| h.join(".local").join("bin").join("FolaMC-launcher"))
            .unwrap_or_else(|| PathBuf::from("~/.local/bin/FolaMC-launcher"))
    }
}

/// The default **Portable** location: next to the user, not registered with
/// the system in any way.
pub fn default_portable_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        dirs_override()
            .or_else(dirs::home_dir)
            .map(|h| h.join("FolaMC"))
            .unwrap_or_else(|| PathBuf::from(r"C:\FolaMC"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs_override()
            .or_else(dirs::home_dir)
            .map(|h| h.join("FolaMC"))
            .unwrap_or_else(|| PathBuf::from("~/FolaMC"))
    }
}

/// `FOLAMC_INSTALL_DIR` moves every default (the build scripts and tests
/// use it to keep the real machine folders untouched).
fn dirs_override() -> Option<PathBuf> {
    std::env::var_os("FOLAMC_INSTALL_DIR").map(PathBuf::from)
}

/// Look for an existing FolaMC: the installer manifest in either well-known
/// install folder, else the launcher's data folder.
pub fn detect_installed() -> InstalledInfo {
    let mut info = InstalledInfo::default();
    for dir in [default_complete_dir(), default_portable_dir()] {
        let manifest_path = dir.join(MANIFEST_NAME);
        if let Ok(text) = std::fs::read_to_string(&manifest_path) {
            match serde_json::from_str::<InstallManifest>(&text) {
                Ok(manifest) => {
                    info.manifest = Some(manifest);
                    break;
                }
                Err(e) => {
                    tracing::warn!("unreadable install manifest at {}: {e}", manifest_path.display());
                }
            }
        }
    }
    info.data_dir_present = launcher_core::data::data_dir()
        .map(|dir| dir.join("launcher.conf").is_file())
        .unwrap_or(false);
    info
}

/// Write the manifest after a finished install (the Install step calls this).
pub fn write_manifest(dir: &std::path::Path, manifest: &InstallManifest) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(manifest)?;
    std::fs::write(dir.join(MANIFEST_NAME), text)
        .context("writing the folamc-install.json manifest")
}
