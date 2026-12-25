//! Installed-FolaMC detection.
//!
//! The wizard shows "Reinstall" (page 2) and "Update" (page 3) only when a
//! FolaMC is already on the device. Detection reads the installer's own
//! manifest (`folamc-install.json`, written by the Install step) from the
//! well-known install folders, falls back to the launcher's data folder
//! (`launcher-core::data`) — and reads `launcher.info`, the report card the
//! LAUNCHER writes into folamc/ on every startup (its version + the user's
//! device), which covers a FolaMC installed by any means, not just this
//! wizard. That file is also what the version page prints and compares
//! against the selected release.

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
    /// The display version installed ("0.1.1" — the index's VERSION_STR).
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

/// The verdict of the installed build's track against the track the
/// wizard is about to install — the comparison the version page prints
/// from the launcher.info the launcher wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstalledVsTarget {
    /// The device's build is AHEAD of the target — installing would
    /// downgrade it.
    Newer,
    /// Same track — the install is a reinstall of the same build.
    Same,
    /// The target is ahead — a real update.
    Older,
}

/// The result of looking for an existing FolaMC.
#[derive(Clone, Debug, Default)]
pub struct InstalledInfo {
    /// The manifest found in a well-known install folder, if any.
    pub manifest: Option<InstallManifest>,
    /// Whether the launcher's own data folder exists (the launcher has run
    /// here before, even if this installer did not place it).
    pub data_dir_present: bool,
    /// The launcher's `launcher.info` (app version + device profile) —
    /// written by the launcher on every startup, so present whenever
    /// FolaMC ever ran on this machine, however it got installed.
    pub launcher_info: Option<launcher_core::launcher_info::LauncherInfo>,
}

impl InstalledInfo {
    /// Whether the device has a FolaMC the wizard should offer Reinstall /
    /// Update for.
    pub fn is_installed(&self) -> bool {
        self.manifest.is_some() || self.data_dir_present || self.launcher_info.is_some()
    }

    /// The installed build's verdict against the track the wizard targets
    /// — `None` when the launcher never wrote a launcher.info.
    ///
    /// Only meaningful when the installed build sits on the SAME channel
    /// as the target — see [`Self::build_channel`]: Release ids and Beta
    /// ids are separate sequences (`r20` and `b21` are not comparable).
    pub fn vs_verid(&self, target_verid: u64) -> Option<InstalledVsTarget> {
        let verid = self.launcher_info.as_ref()?.verid;
        Some(if verid > target_verid {
            InstalledVsTarget::Newer
        } else if verid == target_verid {
            InstalledVsTarget::Same
        } else {
            InstalledVsTarget::Older
        })
    }

    /// The channel the INSTALLED BUILD was compiled on — the
    /// launcher.info `CHANNEL` leaf the launcher writes at startup
    /// (Beta build vs Release build, not which channel it checks).
    /// `None` when the launcher never wrote a launcher.info.
    pub fn build_channel(&self) -> Option<launcher_core::update::UpdateChannel> {
        let channel = self.launcher_info.as_ref()?.channel.as_str();
        if channel.is_empty() {
            // A launcher.info from before the CHANNEL leaf existed —
            // every build of that age was a Release.
            return Some(launcher_core::update::UpdateChannel::Release);
        }
        Some(launcher_core::update::UpdateChannel::parse(channel))
    }

    /// One readable line of the installed build — "FolaMC 0.1.0 (track 1,
    /// release channel)" — from the launcher's own launcher.info.
    pub fn installed_summary(&self) -> Option<String> {
        let info = self.launcher_info.as_ref()?;
        let channel = if info.channel.is_empty() {
            "release"
        } else {
            info.channel.as_str()
        };
        Some(format!(
            "FolaMC {} (track {}, {} channel)",
            info.version, info.verid, channel
        ))
    }

    /// The device profile line the launcher recorded —
    /// "daisy · Debian GNU/Linux 13 · x86_64 · 8 cores · 16012 MB".
    pub fn installed_device(&self) -> Option<String> {
        let info = self.launcher_info.as_ref()?;
        let mut parts: Vec<String> = Vec::new();
        if let Some(host) = info.hostname.as_deref().filter(|h| !h.is_empty()) {
            parts.push(host.to_string());
        }
        if let Some(os) = info.os_name.as_deref().filter(|o| !o.is_empty()) {
            parts.push(os.to_string());
        }
        if !info.arch.is_empty() {
            parts.push(info.arch.clone());
        }
        if let Some(cores) = info.cpu_cores {
            parts.push(format!("{cores} cores"));
        }
        if let Some(mb) = info.memory_mb {
            parts.push(format!("{mb} MB"));
        }
        if parts.is_empty() {
            // The launcher.info predates the probes — the raw os/arch
            // pair is still something.
            if info.os.is_empty() && info.arch.is_empty() {
                return None;
            }
            parts.push(format!("{} · {}", info.os, info.arch));
        }
        Some(parts.join(" · "))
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
    // The launcher's own report card — written on every launcher startup,
    // so this is how a FolaMC installed outside this wizard still tells
    // the wizard what it is and what it runs on.
    info.launcher_info = launcher_core::launcher_info::read();
    if info.launcher_info.is_some() {
        // The user's ask: on read, print the app version and the device
        // info the launcher recorded — the console line the wizard opens
        // with.
        tracing::info!(
            "launcher.info: {} on {}",
            info.installed_summary().unwrap_or_default(),
            info.installed_device().unwrap_or_default()
        );
    }
    info
}

/// Write the manifest after a finished install (the Install step calls this).
pub fn write_manifest(dir: &std::path::Path, manifest: &InstallManifest) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(manifest)?;
    std::fs::write(dir.join(MANIFEST_NAME), text)
        .context("writing the folamc-install.json manifest")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An InstalledInfo whose launcher.info reported `verid`.
    fn info_with_verid(verid: u64) -> InstalledInfo {
        let mut info = InstalledInfo::default();
        info.launcher_info = Some(launcher_core::launcher_info::LauncherInfo {
            verid,
            version: format!("0.{verid}.0"),
            channel: "release".to_string(),
            ..Default::default()
        });
        info
    }

    #[test]
    fn launcher_info_counts_as_installed() {
        // A launcher that ran but this wizard never installed — still a
        // FolaMC the wizard should offer Reinstall/Update for.
        assert!(info_with_verid(1).is_installed());
        // And nothing at all is not.
        assert!(!InstalledInfo::default().is_installed());
    }

    #[test]
    fn the_verdict_covers_all_three_sides() {
        assert_eq!(
            info_with_verid(1).vs_verid(2),
            Some(InstalledVsTarget::Older)
        );
        assert_eq!(
            info_with_verid(2).vs_verid(2),
            Some(InstalledVsTarget::Same)
        );
        assert_eq!(
            info_with_verid(3).vs_verid(2),
            Some(InstalledVsTarget::Newer)
        );
        // No launcher.info → no verdict, the page just skips the card.
        assert_eq!(InstalledInfo::default().vs_verid(2), None);
    }

    #[test]
    fn summary_and_device_lines_format_from_the_report() {
        let mut info = InstalledInfo::default();
        info.launcher_info = Some(launcher_core::launcher_info::LauncherInfo {
            verid: 1,
            version: "0.1.1".to_string(),
            channel: "beta".to_string(),
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            hostname: Some("daisy".to_string()),
            os_name: Some("Debian GNU/Linux 13".to_string()),
            kernel: None,
            cpu_cores: Some(8),
            memory_mb: Some(16012),
            data_dir: String::new(),
            written_at: String::new(),
        });
        assert_eq!(
            info.installed_summary().as_deref(),
            Some("FolaMC 0.1.0 (track 1, beta channel)")
        );
        assert_eq!(
            info.installed_device().as_deref(),
            Some("daisy · Debian GNU/Linux 13 · x86_64 · 8 cores · 16012 MB")
        );

        // A channel-less report falls back to "release" (the channel
        // key is as old as the file's format).
        info.launcher_info.as_mut().unwrap().channel = String::new();
        assert!(info
            .installed_summary()
            .is_some_and(|s| s.contains("release channel")));
    }
}
