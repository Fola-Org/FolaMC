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
///
/// The launcher's own name per layout: `folamc.exe` / `folamc` (the
/// platform zip's plain binary), and `folamc.appimage` — the Linux
/// AppImage artifact, which is what the workflow actually ships (the
/// shortcut and Launch steps both went "no launcher binary found" over
/// it). A `bin/` and a `FolaMC/` subfolder layout are covered too.
pub fn find_launcher(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for name in ["folamc.exe", "folamc", "folamc.appimage"] {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_appimage_layout_is_a_launcher_the_finder_picks() {
        // The Linux artifact ships folamc.appimage — the name both the
        // shortcut step and the Final page's Launch went "no launcher
        // binary found" over (the user's run log).
        let dir = std::env::temp_dir().join(format!("folamc-launch-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let appimage = dir.join("folamc.appimage");
        std::fs::write(&appimage, b"#!appimage").unwrap();

        let found = find_launcher(&dir).expect("the AppImage is the launcher");
        assert_eq!(found, appimage);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_plain_binary_names_still_win_first() {
        let dir = std::env::temp_dir().join(format!("folamc-launch-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin").join("folamc"), b"bin").unwrap();
        std::fs::write(dir.join("folamc.appimage"), b"img").unwrap();

        let found = find_launcher(&dir).expect("a launcher is found");
        assert_eq!(found, dir.join("bin").join("folamc"));

        let _ = std::fs::remove_dir_all(&dir);
    }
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
