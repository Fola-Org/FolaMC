//! Launching the installed FolaMC from the Final page.
//!
//! The Launch step looks into the install folder for the launcher binary
//! the artifact unpacked (`folamc.exe` / `folamc`, including a `bin/`
//! layout). If the artifact was the platform's own installer package
//! (`.msi` / `.dmg`), "Launch" hands that package to the OS installer
//! instead — the wizard placed it into the install folder in part 4.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Find the FolaMC launcher inside the install folder, or the installer
/// package when the artifact shipped as `.msi`/`.dmg`.
pub fn find_launcher(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for name in ["folamc.exe", "folamc"] {
        candidates.push(dir.join(name));
        candidates.push(dir.join("bin").join(name));
        candidates.push(dir.join("FolaMC").join(name));
    }
    // The placed MSI / DMG from a Windows / macOS artifact.
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut packages: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .map(|ext| {
                        let ext = ext.to_string_lossy().to_lowercase();
                        ext == "msi" || ext == "dmg"
                    })
                    .unwrap_or(false)
            })
            .collect();
        candidates.append(&mut packages);
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Start FolaMC (or its installer package) detached from the wizard — the
/// installer is about to quit and must not take the launcher down with it.
pub fn launch(dir: &Path) -> Result<String> {
    let path = find_launcher(dir)
        .with_context(|| format!("no FolaMC launcher found in {}", dir.display()))?;
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    #[cfg(target_os = "windows")]
    {
        let is_msi = path
            .extension()
            .map(|ext| ext.eq_ignore_ascii_case("msi"))
            .unwrap_or(false);
        if is_msi {
            std::process::Command::new("msiexec")
                .arg("/i")
                .arg(&path)
                .spawn()
                .context("launching msiexec")?;
            return Ok("FolaMC's installer is running.".into());
        }
        // `start` detaches the child from this (soon-exiting) process.
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "/D"])
            .arg(path.parent().unwrap_or(Path::new(".")))
            .arg(&path)
            .spawn()
            .context("launching FolaMC")?;
        return Ok("FolaMC is starting.".into());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .context("opening FolaMC")?;
        return Ok("FolaMC is starting.".into());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new(&path)
            .current_dir(path.parent().unwrap_or(Path::new(".")))
            .spawn()
            .context("launching FolaMC")?;
        Ok("FolaMC is starting.".into())
    }
}
