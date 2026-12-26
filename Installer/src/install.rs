//! The install pipeline behind page 4: download the picked release asset
//! (from the channel's repo — FolaAssets on Release, FolaAssets-BETA on
//! Beta), place it into the chosen install folder, record the manifest.
//!
//! Runs entirely on a background thread and reports through a shared
//! [`InstallProgress`] the Progress page polls every frame — the UI keeps
//! painting the FolaMC wavy indicators (from `folamc_ui_kit::gui::progress`,
//! the exact Loading Circle + Progressbar the launcher uses) while the
//! thread works.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::detect::{self, InstallManifest};
use crate::installer::PendingInstall;

/// What the Progress page renders from.
#[derive(Clone, Debug)]
pub struct InstallProgress {
    /// Downloading → Installing → Done / Failed.
    pub phase: Phase,
    /// The display version being installed ("0.1.1").
    pub version: String,
    /// Bytes transferred in the current phase.
    pub done: u64,
    /// Bytes of the current phase (0 = unknown yet).
    pub total: u64,
    /// The failure message when `phase == Failed`.
    pub error: Option<String>,
    /// How the desktop / menu shortcut step ended — one line for the Final
    /// page ("2 shortcuts created", or why none could be written).
    pub shortcut: Option<String>,
}

/// The pipeline's phases — page 4 shows one row per phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Fetching the artifact from the channel's release.
    Downloading,
    /// Placing / extracting it into the install folder.
    Installing,
    /// Both phases succeeded — the page auto-advances to Final.
    Done,
    /// Something failed; the message is carried separately.
    Failed,
}

/// The handle the Progress page polls.
pub type SharedProgress = Arc<Mutex<InstallProgress>>;

/// Run the whole pipeline. Blocking — call on a background thread.
pub fn run(pending: PendingInstall, progress: SharedProgress) -> Result<PathBuf> {
    let install_dir = pending.install_dir.clone();

    let result = (|| -> Result<PathBuf> {
        // ── Phase 1: download ───────────────────────────────────────────
        {
            let mut state = progress.lock().unwrap();
            state.phase = Phase::Downloading;
            state.done = 0;
            state.total = 0;
        }
        let downloaded = launcher_core::update::download_update_blocking(
            &pending.artifact,
            &|done: u64, total: u64| {
                let mut state = progress.lock().unwrap();
                state.done = done;
                state.total = total;
            },
        )
        .context("downloading the FolaMC artifact")?;

        // ── Phase 2: install ────────────────────────────────────────────
        {
            let mut state = progress.lock().unwrap();
            state.phase = Phase::Installing;
            state.done = 0;
            state.total = std::fs::metadata(&downloaded)
                .map(|meta| meta.len())
                .unwrap_or(0);
        }
        std::fs::create_dir_all(&install_dir).context("creating the install folder")?;

        // An update/reinstall REPLACES what is already there: every file
        // in the install folder goes first (the Windows update spec:
        // "doesn't need to create folder but just remove all file and put
        // new one from .zip"), then the new archive unpacks over the
        // cleaned folder. A fresh Complete/Portable install keeps whatever
        // the folder had.
        let replaces_previous =
            pending.install_type == "update" || pending.install_type == "reinstall";
        if replaces_previous {
            clear_dir_contents(&install_dir)
                .context("clearing the previous FolaMC install")?;
        }

        let placed = match artifact_kind(&pending.artifact) {
            ArtifactKind::Zip => {
                let placed = extract_zip(&downloaded, &install_dir, &progress)?;
                // "remove .zip to save space" — the archive already
                // unpacked into the install folder, the downloaded copy is
                // dead weight.
                let _ = std::fs::remove_file(&downloaded);
                placed
            }
            // .dmg: the platform's own installer package — the wizard
            // places it into the install folder and records it; the Final
            // page's Launch step hands it to the OS installer. (Windows
            // publishes .zip archives now, so this is macOS-only.)
            _ => copy_with_progress(&downloaded, &install_dir, &progress)?,
        };

        // ── The manifest: what detection later reads ────────────────────
        let manifest = InstallManifest {
            version: pending.version.clone(),
            verid: pending.verid,
            install_type: pending.install_type.to_string(),
            install_dir: install_dir.clone(),
            installed_at: rfc3339_now(),
        };
        detect::write_manifest(&install_dir, &manifest)
            .context("recording the install manifest")?;

        // ── The shortcuts: desktop + applications menu ───────────────────
        // "When the user is done installing, it creates an app shortcut on
        // the desktop" — plus the menu entry every launcher reads
        // (openbox, Hyprland, GNOME/KDE, the Windows Start Menu, the macOS
        // Applications folder). Shortcut trouble must never fail an
        // install: the launcher is already in place, the Final page says
        // what happened to the shortcut.
        let report = crate::shortcut::create(&install_dir, &pending.version);
        {
            let mut state = progress.lock().unwrap();
            state.shortcut = Some(if report.created.is_empty() {
                report.skipped.join("; ")
            } else {
                report.summary()
            });
        }
        if !report.skipped.is_empty() {
            tracing::warn!("FolaMC shortcut notes: {}", report.skipped.join("; "));
        }

        {
            let mut state = progress.lock().unwrap();
            state.phase = Phase::Done;
            state.done = state.total;
        }
        Ok(placed)
    })();

    if let Err(error) = &result {
        let mut state = progress.lock().unwrap();
        state.phase = Phase::Failed;
        state.error = Some(format!("{error:#}"));
        tracing::error!("FolaMC install failed: {error:#}");
    }
    result
}

/// The artifact types the releases publish per OS.
enum ArtifactKind {
    Zip,
    Dmg,
    Other,
}

fn artifact_kind(artifact: &str) -> ArtifactKind {
    let lower = artifact.to_lowercase();
    if lower.ends_with(".zip") {
        ArtifactKind::Zip
    } else if lower.ends_with(".dmg") {
        ArtifactKind::Dmg
    } else {
        ArtifactKind::Other
    }
}

/// Remove every file and sub-folder INSIDE `dir`, keeping `dir` itself —
/// the update path's "remove all file" step. Entries that refuse to go
/// are skipped (a running launcher's locked files must not abort the
/// whole install); the fresh archive overwrites whatever remains.
fn clear_dir_contents(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("reading {} for the replace step", dir.display()))?
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

/// Copy one file into `dir`, reporting copied bytes through the shared
/// progress (the Installing bar rides the copy).
fn copy_with_progress(
    from: &Path,
    dir: &Path,
    progress: &SharedProgress,
) -> Result<PathBuf> {
    let file_name = from
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    let dest = dir.join(file_name);
    let total = std::fs::metadata(from)?.len();
    let mut reader = std::fs::File::open(from).context("opening the downloaded artifact")?;
    let mut writer = std::fs::File::create(&dest).context("creating the placed artifact")?;
    let mut buffer = [0u8; 64 * 1024];
    let mut copied: u64 = 0;
    loop {
        let read = std::io::Read::read(&mut reader, &mut buffer)?;
        if read == 0 {
            break;
        }
        std::io::Write::write_all(&mut writer, &buffer[..read])?;
        copied += read as u64;
        let mut state = progress.lock().unwrap();
        state.done = copied;
        state.total = total;
    }
    std::io::Write::flush(&mut writer)?;
    Ok(dest)
}

/// Extract a `.zip` artifact (Linux and Windows both publish zips now)
/// into the install folder, entry by entry, reporting progress by
/// uncompressed bytes. Entry paths are normalized and kept inside the
/// folder (zip-slip guard).
fn extract_zip(
    archive_path: &Path,
    dir: &Path,
    progress: &SharedProgress,
) -> Result<PathBuf> {
    let file = std::fs::File::open(archive_path).context("opening the zip artifact")?;
    let mut archive =
        zip::ZipArchive::new(file).context("reading the zip artifact")?;

    // Total uncompressed size drives the Installing bar.
    let total: u64 = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().map(|entry| entry.size()))
        .sum();
    {
        let mut state = progress.lock().unwrap();
        state.total = total;
    }

    let mut extracted = 0u64;
    let mut marker: Option<PathBuf> = None;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .context("reading a zip entry")?;
        let Some(relative) = entry.enclosed_name().map(|path| path.to_path_buf()) else {
            // Absolute or `..` paths are skipped — never written outside.
            continue;
        };
        let dest = dir.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest).ok();
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let mut writer = std::fs::File::create(&dest)
            .with_context(|| format!("creating {}", dest.display()))?;
        std::io::copy(&mut entry, &mut writer)
            .with_context(|| format!("extracting {}", dest.display()))?;
        // Preserve the executable bit (the `folamc` binary ships +x).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(mode));
            }
        }
        // Remember the launcher binary-ish marker for the Launch step —
        // every name the artifact ships it under, AppImage included
        // (the Linux zip's launcher is folamc.appimage).
        let name = relative
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if marker.is_none()
            && (name == "folamc"
                || name == "folamc.exe"
                || name == "folamc.appimage")
        {
            marker = Some(dest);
        }

        extracted += entry.size();
        let mut state = progress.lock().unwrap();
        state.done = extracted.min(total);
    }

    Ok(marker.unwrap_or_else(|| dir.to_path_buf()))
}

/// RFC 3339 timestamp for the manifest (chrono is already in the graph via
/// launcher-core; format it by hand so the installer keeps no extra deps).
fn rfc3339_now() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // chrono is available through launcher-core's dep tree; use it for a
    // correct UTC stamp.
    let seconds = chrono::DateTime::from_timestamp(secs as i64, 0).unwrap_or_default();
    seconds.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
