//! The updater's engine: resolve the target release on the channel's own
//! release page (the hand-off file's channel + id — FolaAssets on Release,
//! FolaAssets-BETA on Beta, full releases only), download its asset, and
//! replace the running install.
//!
//! Per the spec:
//! - **Windows** — "when it download for windows it delete and do what
//!   installer Update function did": remove every file in the install
//!   folder, unpack the new `.zip` (folamc.exe + .dlls), remove the .zip.
//! - **Linux** — "while linux it delete the bin and replace it with new
//!   one": the `folamc` binary is deleted and the new one takes its place
//!   (plus the new updater when the archive carries it).
//! - **macOS** — "do what you know": a `.dmg` is mounted, its contents
//!   copied over the install, the image detached; a `.zip` follows the
//!   Linux path.
//!
//! Everything runs on a background thread and reports through a shared
//! [`UpdateProgress`] the dialog polls every frame, exactly like the
//! installer's page 4.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
// Only the Windows retry loop sleeps between attempts, and only the
// macOS dmg branch bails out early — each import rides with its user.
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "macos")]
use anyhow::bail;
use anyhow::{Context, Result};
use launcher_core::update::{self, UpdateInfo};

/// What the dialog renders from.
#[derive(Clone, Debug)]
pub struct UpdateProgress {
    pub phase: Phase,
    /// Bytes transferred while downloading.
    pub done: u64,
    /// Bytes of the download (0 = unknown yet).
    pub total: u64,
    /// The failure message when `phase == Failed`.
    pub error: Option<String>,
}

/// The pipeline's phases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Reading update.info + resolving the artifact from the channel's
    /// release page.
    Resolving,
    /// Fetching the artifact from the channel's release.
    Downloading,
    /// Swapping the files on disk.
    Replacing,
    /// The install was replaced; FolaMC is restarting.
    Done,
    /// Something failed; the message is carried separately.
    Failed,
}

/// The handle the dialog polls.
pub type SharedProgress = Arc<Mutex<UpdateProgress>>;

/// Run the whole pipeline for the update described by `info`, installed
/// in `install_dir` (the updater's own folder). Blocking — call on a
/// background thread.
pub fn run(install_dir: &Path, info: &UpdateInfo, progress: SharedProgress) -> Result<()> {
    let result = (|| -> Result<()> {
        // ── The payload: staged by the launcher, or fetched here ─────────
        //
        // The update popup downloads the artifact itself and hands the
        // file over in update.info (PAYLOAD_PATH). When that file is
        // really there, there is nothing to resolve or fetch — the swap
        // starts at once. When it is not (the file was cleaned up between
        // the hand-off and the updater starting, or the launcher wrote an
        // older hand-off), the updater resolves and downloads the artifact
        // exactly as it always did, so the update still lands.
        let downloaded = match ready_payload(info) {
            Some(path) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let mut state = progress.lock().unwrap();
                state.done = size;
                state.total = size;
                state.phase = Phase::Replacing;
                path
            }
            None => {
                // ── Resolve: the release page's asset for the target verid ─
                {
                    progress.lock().unwrap().phase = Phase::Resolving;
                }
                // The target's channel comes from the hand-off file (Release
                // for older files), and the channel IS the repo it reads:
                // FolaAssets on Release, FolaAssets-BETA on Beta, full
                // releases only (a pre-release or a draft is never an
                // update). The tag's number finds the target, and the
                // artifact is one of that release's own assets.
                let index = update::fetch_index_blocking(info.channel)
                    .with_context(|| format!("fetching the {} releases", info.channel.repo()))?;
                let release = index.find(info.update_version_id).with_context(|| {
                    format!(
                        "the {} channel publishes no release id {} (FolaMC {}) — check {}",
                        info.channel.label(),
                        info.update_version_id,
                        info.update_version,
                        info.channel.releases_page_url()
                    )
                })?;
                let artifact = update::artifact_for(release).with_context(|| {
                    format!(
                        "the FolaMC {} release ships no asset for this platform",
                        info.update_version
                    )
                })?;

                // ── Download ─────────────────────────────────────────────
                {
                    let mut state = progress.lock().unwrap();
                    state.phase = Phase::Downloading;
                    state.done = 0;
                    state.total = 0;
                }
                update::download_update_blocking(&artifact, &|done: u64, total: u64| {
                    let mut state = progress.lock().unwrap();
                    state.done = done;
                    state.total = total;
                })
                .context("downloading the update")?
            }
        };

        // ── Replace ──────────────────────────────────────────────────────
        {
            progress.lock().unwrap().phase = Phase::Replacing;
        }
        replace_install(install_dir, &downloaded)?;

        // The hand-off file and the archive both did their job.
        let _ = std::fs::remove_file(install_dir.join("update.info"));
        let _ = std::fs::remove_file(&downloaded);

        {
            let mut state = progress.lock().unwrap();
            state.phase = Phase::Done;
        }
        Ok(())
    })();

    if let Err(error) = &result {
        let mut state = progress.lock().unwrap();
        state.phase = Phase::Failed;
        state.error = Some(format!("{error:#}"));
        tracing::error!("FolaMC update failed: {error:#}");
    }
    result
}

/// The payload the launcher staged for this update, when it is really
/// there: `info.payload_path` pointing at a non-empty regular file.
/// Anything else — no path, a missing file, an empty one (a download
/// that never finished) — is `None`, and the pipeline fetches instead.
pub(crate) fn ready_payload(info: &UpdateInfo) -> Option<PathBuf> {
    let path = info.payload_path.as_ref()?;
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return None;
    }
    Some(path.clone())
}
/// Restart FolaMC from `install_dir` after a successful swap.
pub fn relaunch_launcher(install_dir: &Path) -> Result<String> {
    let launcher = find_launcher(install_dir);
    let Some(path) = launcher else {
        // Not fatal — the user can start it themselves; the update itself
        // succeeded.
        tracing::warn!("no FolaMC binary found in {} to relaunch", install_dir.display());
        return Ok("Updated — start FolaMC yourself.".into());
    };

    #[cfg(target_os = "windows")]
    {
        // `start` detaches the child from this (soon-exiting) updater.
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "/D"])
            .arg(path.parent().unwrap_or(Path::new(".")))
            .arg(&path)
            .spawn()
            .context("restarting FolaMC")?;
        return Ok("Updated — FolaMC is restarting.".into());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .context("restarting FolaMC")?;
        return Ok("Updated — FolaMC is restarting.".into());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new(&path)
            .current_dir(path.parent().unwrap_or(Path::new(".")))
            .spawn()
            .context("restarting FolaMC")?;
        Ok("Updated — FolaMC is restarting.".into())
    }
}

/// The launcher binary inside the install folder (`folamc.exe` /
/// `folamc`, including the bin/ and FolaMC/ layouts). A Linux AppImage
/// install's launcher is `folamc.appimage` — same rule, one more name.
fn find_launcher(dir: &Path) -> Option<PathBuf> {
    let names = if cfg!(target_os = "windows") {
        vec!["folamc.exe"]
    } else {
        vec!["folamc.appimage", "folamc"]
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for name in names {
        candidates.push(dir.join(name));
        candidates.push(dir.join("bin").join(name));
        candidates.push(dir.join("FolaMC").join(name));
    }
    candidates.into_iter().find(|path| path.is_file())
}

// ─── Per-OS replacement ─────────────────────────────────────────────────────

/// Swap the install's files for the freshly downloaded artifact.
fn replace_install(install_dir: &Path, downloaded: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    return replace_windows(install_dir, downloaded);
    #[cfg(all(unix, not(target_os = "macos")))]
    return replace_linux(install_dir, downloaded);
    #[cfg(target_os = "macos")]
    return replace_macos(install_dir, downloaded);
}

/// Retry a file operation that the still-running launcher may block —
/// it takes Windows a beat to release the exe after the launcher quits.
#[cfg(target_os = "windows")]
fn with_retries<T>(mut attempts: u8, mut op: impl FnMut() -> Result<T>) -> Result<T> {
    let mut last: Option<anyhow::Error> = None;
    while attempts > 0 {
        match op() {
            Ok(value) => return Ok(value),
            Err(e) => {
                tracing::warn!("retrying a blocked file operation: {e:#}");
                last = Some(e);
                attempts -= 1;
                if attempts > 0 {
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("the operation kept failing")))
}

/// Windows: what the installer's Update function does, from inside the
/// install itself. The running updater.exe cannot be deleted or
/// overwritten, so it first renames ITSELF away (`updater.exe` ->
/// `updater.old.exe`), the cleanup then skips that renamed file, the new
/// archive unpacks a fresh `updater.exe` in its place, and the stale
/// `.old` is swept on a later run.
#[cfg(target_os = "windows")]
fn replace_windows(install_dir: &Path, downloaded: &Path) -> Result<()> {
    let updater_path = std::env::current_exe().unwrap_or_else(|_| install_dir.join("updater.exe"));
    let updater_old = updater_path.with_extension("exe.old");

    // Sweep stale leftovers from previous updates.
    if updater_old.is_file() {
        let _ = std::fs::remove_file(&updater_old);
    }

    // Step aside so the cleanup can empty the folder and the new archive
    // can place a fresh updater.exe. Renaming a running exe is allowed.
    if updater_path.is_file() {
        let _ = std::fs::rename(&updater_path, &updater_old);
    }

    // Remove all files (the renamed self and the hand-off file are kept).
    let keep: Vec<PathBuf> = [updater_old.clone(), install_dir.join("update.info")]
        .into_iter()
        .collect();
    let cleanup = || -> Result<()> {
        clear_dir_except(install_dir, &keep)?;
        Ok(())
    };
    with_retries(4, cleanup).context("clearing the previous FolaMC (is FolaMC still running?)")?;

    // Unpack the new release (folamc.exe + .dlls + the new updater.exe).
    with_retries(4, || extract_zip(downloaded, install_dir))
        .context("unpacking the update archive")?;

    // The new archive carries its own updater.exe — the renamed self is
    // dead weight now (removal may fail while we still run; the next
    // update sweeps it).
    let _ = std::fs::remove_file(&updater_old);
    Ok(())
}

/// Linux: "it delete the bin and replace it with new one" — the archive
/// unpacks into a staging folder, then the launcher binary is deleted and
/// the new one moves into its place (plus the new updater when the
/// archive carries it). An AppImage install swaps the same way — its
/// binaries are `folamc.appimage` / `updater.appimage` — and removing a
/// RUNNING AppImage file is fine: the process keeps its squashfs mount.
///
/// The staging folder lives INSIDE the install folder, never in /tmp:
/// the swap's move must stay on the destination's OWN filesystem — /tmp
/// is usually tmpfs, and moving tmpfs → ~/.local dies with
/// EXDEV ("Invalid cross-device link", os error 18). A hidden folder
/// next to the binaries is writable, same-device, and swept on the way
/// out (stale ones from crashed runs too).
fn replace_linux(install_dir: &Path, downloaded: &Path) -> Result<()> {
    sweep_stale_staging(install_dir);
    let staging = install_dir.join(format!(".folamc-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).context("creating the update staging folder")?;
    extract_zip(downloaded, &staging)?;

    let swap = |name: &str| -> Result<()> {
        let new_file = staging.join(name);
        let dest = install_dir.join(name);
        if !new_file.is_file() {
            return Ok(());
        }
        if dest.is_file() || dest.is_symlink() {
            // "delete the bin" — removing a RUNNING binary is fine on
            // Linux; the process keeps its inode.
            std::fs::remove_file(&dest).with_context(|| format!("removing the old {name}"))?;
        }
        // "replace it with new one" — same-filesystem here, and the
        // cross-device fallback catches exotic mounts anyway.
        update::move_into_place(&new_file, &dest)
            .with_context(|| format!("moving the new {name} into place"))?;
        make_executable(&dest);
        Ok(())
    };

    // Every layout the install could be: the plain-binary names and the
    // AppImage names. Only the ones the archive actually carries swap —
    // `swap` is a no-op for the rest.
    for name in ["folamc", "updater", "folamc.appimage", "updater.appimage"] {
        let target = if name == "folamc" || name == "folamc.appimage" {
            "the folamc binary"
        } else {
            "the updater binary"
        };
        swap(name).with_context(|| format!("replacing {target}"))?;
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// Remove `.folamc-update-*` folders previous updater runs left behind —
/// a crash or a kill between staging and the sweep should not leave the
/// next update to work around a stale half-unpacked tree.
fn sweep_stale_staging(install_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(install_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with(".folamc-update-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// macOS: "do what you know" — a `.dmg` artifact is mounted at a private
/// mountpoint, its contents are copied over the install (the classic
/// drag-over), and the image is detached. A `.zip` artifact follows the
/// Linux swap path.
#[cfg(target_os = "macos")]
fn replace_macos(install_dir: &Path, downloaded: &Path) -> Result<()> {
    let is_dmg = downloaded
        .extension()
        .map(|e| e.eq_ignore_ascii_case("dmg"))
        .unwrap_or(false);
    if !is_dmg {
        return replace_linux(install_dir, downloaded);
    }

    let mount = std::env::temp_dir().join(format!("folamc-update-mount-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&mount);
    std::fs::create_dir_all(&mount).context("creating the update mountpoint")?;

    let status = std::process::Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-mountpoint"])
        .arg(&mount)
        .arg(downloaded)
        .status()
        .context("mounting the update disk image")?;
    if !status.success() {
        bail!("hdiutil could not mount the update disk image");
    }

    let copy = || -> Result<()> {
        for entry in std::fs::read_dir(&mount)
            .with_context(|| "reading the mounted update")?
            .flatten()
        {
            let name = entry.file_name();
            let dest = install_dir.join(&name);
            if dest.is_dir() {
                let _ = std::fs::remove_dir_all(&dest);
            }
            std::fs::copy(entry.path(), &dest)
                .with_context(|| format!("copying {} from the update image", name.to_string_lossy()))?;
        }
        Ok(())
    };
    let result = copy();
    let _ = std::process::Command::new("hdiutil")
        .args(["detach", &mount.display().to_string()])
        .status();
    result
}

// ─── Shared helpers ─────────────────────────────────────────────────────────

/// Remove every file and sub-folder INSIDE `dir` except the listed paths.
/// Entries that refuse to go are skipped (the caller retries the whole
/// pass); the fresh archive overwrites whatever remains.
// Only the Windows swap uses the clear-and-reunpack dance (its running
// updater.exe cannot be replaced in place); the other platforms swap by
// rename, which needs no sweep.
#[cfg(target_os = "windows")]
fn clear_dir_except(dir: &Path, keep: &[PathBuf]) -> Result<()> {
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("reading {} for the replace step", dir.display()))?
        .flatten()
    {
        let path = entry.path();
        if keep.iter().any(|k| k == &path) {
            continue;
        }
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

/// Extract a `.zip` archive into `dir`, entry by entry. Entry paths are
/// normalized and kept inside the folder (zip-slip guard), and the
/// executable bit is preserved on unix.
fn extract_zip(archive_path: &Path, dir: &Path) -> Result<()> {
    let file = std::fs::File::open(archive_path).context("opening the update archive")?;
    let mut archive = zip::ZipArchive::new(file).context("reading the update archive")?;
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

/// Mark +x (best-effort) so the swapped binaries actually run.
fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::ready_payload;
    use launcher_core::update::{UpdateChannel, UpdateInfo};
    use std::path::PathBuf;

    fn info(payload: Option<PathBuf>) -> UpdateInfo {
        UpdateInfo {
            payload_path: payload,
            curr_version_id: 1,
            curr_version: "0.1.0".into(),
            installed_date: String::new(),
            update_version_id: 2,
            update_version: "0.1.1".into(),
            channel: UpdateChannel::Release,
        }
    }

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("folamc-updater-test-{name}-{}", std::process::id()));
        std::fs::write(&path, bytes).expect("write the temp file");
        path
    }

    /// The launcher's staged payload — a real, non-empty file — is used
    /// as it is.
    #[test]
    fn a_staged_non_empty_file_is_the_ready_payload() {
        let path = temp_file("ready", b"PK\x05\x06 payload");
        assert_eq!(ready_payload(&info(Some(path.clone()))), Some(path.clone()));
        let _ = std::fs::remove_file(path);
    }

    /// A hand-off without a payload path (every file written before the
    /// popup) means the updater fetches.
    #[test]
    fn no_payload_path_is_not_ready() {
        assert_eq!(ready_payload(&info(None)), None);
    }

    /// A path that points at nothing — the file was cleaned up between
    /// the hand-off and the updater starting — is not ready, so the
    /// updater fetches instead of failing.
    #[test]
    fn a_missing_file_is_not_ready() {
        let path = std::env::temp_dir().join(format!(
            "folamc-updater-test-missing-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        assert_eq!(ready_payload(&info(Some(path))), None);
    }

    /// An empty file is a download that never finished: not ready.
    #[test]
    fn an_empty_file_is_not_ready() {
        let path = temp_file("empty", b"");
        assert_eq!(ready_payload(&info(Some(path.clone()))), None);
        let _ = std::fs::remove_file(path);
    }

    /// A directory is not a payload.
    #[test]
    fn a_directory_is_not_ready() {
        let path =
            std::env::temp_dir().join(format!("folamc-updater-test-dir-{}", std::process::id()));
        std::fs::create_dir_all(&path).expect("mkdir");
        assert_eq!(ready_payload(&info(Some(path.clone()))), None);
        let _ = std::fs::remove_dir(path);
    }
}
