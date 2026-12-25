//! Desktop and application-menu shortcuts for the freshly installed
//! launcher.
//!
//! "When the user is done installing, it creates an app shortcut on the
//! desktop" — and the same entry goes into the menu system so the launcher
//! is reachable without the desktop icon at all:
//!
//! * **Linux** — a freedesktop `.desktop` entry. It is written to
//!   `~/.local/share/applications` (what every menu reads: openbox's
//!   `menu.xml` pipe, Hyprland's wofi/rofi/anyrun, GNOME/KDE/Cinnamon/
//!   XFCE's launchers, swayfx's app bars) *and* copied onto the Desktop
//!   folder. The icon is installed into the hicolor theme under
//!   `~/.local/share/icons`, so the entry shows the launcher's own artwork
//!   instead of a generic gear.
//! * **Windows** — a real `.lnk` on the Desktop and a second one in the
//!   per-user Start Menu `Programs` folder (no admin rights needed). The
//!   shell link is produced by the shell itself through PowerShell's
//!   `WScript.Shell` COM object, so no hand-rolled binary `.lnk` writer.
//! * **macOS** — an `FolaMC.app` wrapper in `~/Applications` when the
//!   install produced a runnable binary. A `.dmg` install keeps its own
//!   drag-to-Applications flow, so the wizard reports that instead of
//!   faking a bundle.
//!
//! Shortcut trouble never fails an install: a machine with a read-only
//! home or no desktop folder still ends up with a working launcher, and
//! the Final page says what happened.

use crate::assets::EmbeddedAssets;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The launcher's name as menus and the desktop show it.
pub const APP_NAME: &str = "FolaMC";
/// The freedesktop id (file name without `.desktop`).
pub const DESKTOP_ID: &str = "folamc";

/// What the shortcut step achieved.
#[derive(Clone, Debug, Default)]
pub struct ShortcutReport {
    /// Every shortcut path that now exists (desktop entry, Start Menu
    /// link, the `.app` wrapper).
    pub created: Vec<PathBuf>,
    /// Human-readable notes for the places that could not be written.
    pub skipped: Vec<String>,
}

impl ShortcutReport {
    /// One line for the Final page ("Desktop and menu shortcuts created").
    pub fn summary(&self) -> String {
        if self.created.is_empty() {
            return "No shortcut was created — start FolaMC from its install folder.".to_string();
        }
        format!("{} shortcut(s) created — FolaMC is in your applications menu.", self.created.len())
    }
}

/// Create every shortcut this platform supports for the launcher that just
/// landed in `install_dir`.
pub fn create(install_dir: &Path, version: &str) -> ShortcutReport {
    let mut report = ShortcutReport::default();
    let launcher = crate::launch::find_launcher(install_dir);

    #[cfg(target_os = "windows")]
    {
        windows_shortcuts(install_dir, launcher.as_deref(), version, &mut report);
    }

    #[cfg(target_os = "macos")]
    {
        macos_shortcut(install_dir, launcher.as_deref(), version, &mut report);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = launcher;
        linux_shortcuts(install_dir, version, &mut report);
    }

    report
}

// ─── Linux: the freedesktop entry ───────────────────────────────────────────

/// The `.desktop` file body. Pure so it can be asserted on in tests.
pub fn desktop_entry(exec: &str, icon: &str, version: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={APP_NAME}\n\
         GenericName=Minecraft Launcher\n\
         Comment=Material 3 Minecraft launcher (version {version})\n\
         Exec={exec}\n\
         Path={path}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Game;ActionGame;AdventureGame;\n\
         StartupWMClass=FolaMC\n\
         StartupNotify=true\n",
        path = exec_path(exec),
    )
}

/// `Exec=` wants the working directory as `Path=`, and the command quoted
/// when it carries spaces (freedesktop's quoting rules).
fn exec_path(exec: &str) -> String {
    let trimmed = exec.trim_matches('"');
    Path::new(trimmed)
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default()
}

/// Quote a path for `Exec=` (freedesktop: double quotes, escaped).
fn quote_for_exec(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains(char::is_whitespace) || text.contains('"') {
        format!("\"{}\"", text.replace('"', "\\\""))
    } else {
        text
    }
}

/// Write the `.desktop` entry + its icon, then place a copy on the Desktop.
fn linux_shortcuts(install_dir: &Path, version: &str, report: &mut ShortcutReport) {
    let Some(launcher) = crate::launch::find_launcher(install_dir) else {
        report
            .skipped
            .push("no launcher binary found in the install folder".to_string());
        return;
    };
    let launcher = launcher.canonicalize().unwrap_or(launcher);
    let exec = quote_for_exec(&launcher);

    let icon_path = match install_linux_icon() {
        Ok(path) => path.display().to_string(),
        Err(error) => {
            report
                .skipped
                .push(format!("launcher icon not installed ({error})"));
            DESKTOP_ID.to_string()
        }
    };

    let entry = desktop_entry(&exec, &icon_path, version);

    // 1. The applications menu — what openbox, Hyprland, GNOME, KDE, …
    //    all read. `~/.local/share/applications` is per-user, so no root.
    if let Some(apps) = linux_applications_dir() {
        match write_if_changed(&apps.join(format!("{DESKTOP_ID}.desktop")), &entry) {
            Ok(path) => report.created.push(path),
            Err(error) => report
                .skipped
                .push(format!("applications menu entry not written ({error})")),
        }
    } else {
        report.skipped.push("no applications folder on this machine".to_string());
    }

    // 2. The Desktop copy — the literal "app shortcut on the desktop".
    //    Honours XDG_DESKTOP_DIR / ~/.config/user-dirs.dirs; ~/Desktop when
    //    neither says anything.
    let desktop = dirs::desktop_dir()
        .or_else(|| home_fallback().map(|home| home.join("Desktop")))
        .unwrap_or_else(|| install_dir.to_path_buf());
    match write_if_changed(&desktop.join(format!("{DESKTOP_ID}.desktop")), &entry) {
        Ok(path) => {
            // Desktop copies only launch once they are executable on some
            // file managers (and marked trusted on others).
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    &path,
                    std::fs::Permissions::from_mode(0o755),
                );
            }
            report.created.push(path);
        }
        Err(error) => report
            .skipped
            .push(format!("desktop shortcut not written ({error})")),
    }
}

/// Where the per-user applications live (`$XDG_DATA_HOME/applications`).
fn linux_applications_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("applications"));
        }
    }
    dirs::data_dir().map(|data| data.join("applications"))
}

/// Write the launcher icon into the hicolor theme and return its path.
fn install_linux_icon() -> Result<PathBuf> {
    const ICON: &str = "icon.png";
    let bytes = EmbeddedAssets::get(ICON)
        .map(|file| file.data.into_owned())
        .context("the bundled icon.png is missing")?;
    let dir = dirs::data_dir()
        .or_else(|| home_fallback().map(|home| home.join(".local/share")))
        .context("no data folder for the icon")?
        .join("icons/hicolor/256x256/apps");
    std::fs::create_dir_all(&dir).context("creating the icon folder")?;
    let path = dir.join(format!("{DESKTOP_ID}.png"));
    std::fs::write(&path, bytes).context("writing the launcher icon")?;
    Ok(path)
}

// ─── Windows: shell links ───────────────────────────────────────────────────

/// Desktop + Start Menu `.lnk` files, produced by the shell's own COM
/// object through PowerShell (no hand-rolled binary format).
#[allow(dead_code)]
fn windows_shortcuts(
    _install_dir: &Path,
    launcher: Option<&Path>,
    _version: &str,
    report: &mut ShortcutReport,
) {
    let Some(launcher) = launcher else {
        report
            .skipped
            .push("no launcher program found in the install folder".to_string());
        return;
    };
    let target = launcher.canonicalize().unwrap_or_else(|_| launcher.to_path_buf());
    if target.extension().map(|ext| ext.eq_ignore_ascii_case("msi")).unwrap_or(false) {
        // An MSI is run by msiexec, not linked as a program.
        report
            .skipped
            .push("the MSI package creates its own shortcuts when it runs".to_string());
        return;
    }
    let working_dir = target
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();

    let mut destinations: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(desktop) = dirs::desktop_dir() {
        destinations.push((desktop.join(format!("{APP_NAME}.lnk")), "Desktop"));
    }
    if let Some(data) = dirs::data_dir() {
        let programs = data
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        destinations.push((programs.join(format!("{APP_NAME}.lnk")), "Start Menu"));
    }

    for (path, label) in destinations {
        match write_windows_link(&path, &target, &working_dir) {
            Ok(()) => report.created.push(path),
            Err(error) => report
                .skipped
                .push(format!("{label} shortcut not written ({error})")),
        }
    }
}

/// Ask PowerShell's `WScript.Shell` to write one shortcut.
fn write_windows_link(link: &Path, target: &Path, working_dir: &str) -> Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).context("creating the shortcut folder")?;
    }
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut({link}); \
         $s.TargetPath = {target}; \
         $s.WorkingDirectory = {dir}; \
         $s.IconLocation = {icon}; \
         $s.Description = 'FolaMC launcher'; \
         $s.Save()",
        link = ps_single_quoted(&link.display().to_string()),
        target = ps_single_quoted(&target.display().to_string()),
        dir = ps_single_quoted(working_dir),
        icon = ps_single_quoted(&format!("{},0", target.display())),
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .context("starting PowerShell to write the shortcut")?;
    if !status.status.success() {
        anyhow::bail!(
            "PowerShell could not write the shortcut: {}",
            String::from_utf8_lossy(&status.stderr).trim()
        );
    }
    Ok(())
}

/// PowerShell single-quoted literal: `'` inside is doubled.
#[allow(dead_code)]
fn ps_single_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

// ─── macOS: the .app wrapper ────────────────────────────────────────────────

/// `~/Applications/FolaMC.app` — a thin bundle that execs the installed
/// binary, so Launchpad / Spotlight / the Dock see a real application.
#[allow(dead_code)]
fn macos_shortcut(
    _install_dir: &Path,
    launcher: Option<&Path>,
    version: &str,
    report: &mut ShortcutReport,
) {
    let Some(launcher) = launcher else {
        report
            .skipped
            .push("no launcher program found in the install folder".to_string());
        return;
    };
    let target = launcher.canonicalize().unwrap_or_else(|_| launcher.to_path_buf());
    if target.extension().map(|ext| ext.eq_ignore_ascii_case("dmg")).unwrap_or(false) {
        report.skipped.push(
            "the .dmg install puts FolaMC.app in Applications from Finder".to_string(),
        );
        return;
    }
    let Some(home) = home_fallback() else {
        report.skipped.push("no home folder for the application".to_string());
        return;
    };
    let apps = home.join("Applications");
    let bundle = apps.join(format!("{APP_NAME}.app"));
    let contents = bundle.join("Contents");
    let macos = contents.join("MacOS");
    if let Err(error) = std::fs::create_dir_all(&macos) {
        report
            .skipped
            .push(format!("application bundle not created ({error})"));
        return;
    }

    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleName</key>\n\t<string>{APP_NAME}</string>\n\
         \t<key>CFBundleDisplayName</key>\n\t<string>{APP_NAME}</string>\n\
         \t<key>CFBundleIdentifier</key>\n\t<string>org.fola.folamc</string>\n\
         \t<key>CFBundleShortVersionString</key>\n\t<string>{version}</string>\n\
         \t<key>CFBundleVersion</key>\n\t<string>{version}</string>\n\
         \t<key>CFBundleExecutable</key>\n\t<string>{APP_NAME}</string>\n\
         \t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\
         \t<key>LSMinimumSystemVersion</key>\n\t<string>10.15</string>\n\
         </dict>\n</plist>\n"
    );
    let script = format!(
        "#!/bin/sh\n\
         exec \"{target}\" \"$@\"\n",
        target = target.display()
    );
    let icon = install_macos_icon(&contents);

    let written = std::fs::write(contents.join("Info.plist"), plist)
        .and_then(|()| std::fs::write(macos.join(APP_NAME), script));
    match written {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    macos.join(APP_NAME),
                    std::fs::Permissions::from_mode(0o755),
                );
            }
            if let Err(error) = icon {
                report
                    .skipped
                    .push(format!("application icon not installed ({error})"));
            }
            report.created.push(bundle);
        }
        Err(error) => report
            .skipped
            .push(format!("application bundle not written ({error})")),
    }
}

/// `Contents/Resources/folamc.icns` is what the Dock shows; the bundled PNG
/// is a usable stand-in until the build ships a real `.icns`.
#[allow(dead_code)]
fn install_macos_icon(contents: &Path) -> Result<()> {
    let bytes = EmbeddedAssets::get("icon.png")
        .map(|file| file.data.into_owned())
        .context("the bundled icon.png is missing")?;
    let resources = contents.join("Resources");
    std::fs::create_dir_all(&resources)?;
    std::fs::write(resources.join("folamc.icns"), bytes)?;
    Ok(())
}

// ─── shared helpers ─────────────────────────────────────────────────────────

/// Write `contents` to `path` only when it differs (so a reinstall does not
/// rewrite a file the desktop environment already trusts).
fn write_if_changed(path: &Path, contents: &str) -> Result<PathBuf> {
    if let Ok(current) = std::fs::read_to_string(path) {
        if current == contents {
            return Ok(path.to_path_buf());
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, contents)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path.to_path_buf())
}

/// `$HOME`, the last-resort base for every per-user folder.
fn home_fallback() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_entry_names_the_launcher_and_its_menu_identity() {
        let entry = desktop_entry("\"/opt/FolaMC/folamc.appimage\"", "/home/me/.local/share/icons/hicolor/256x256/apps/folamc.png", "0.1.1");
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("Type=Application\n"));
        assert!(entry.contains("Name=FolaMC\n"));
        assert!(entry.contains("Comment=Material 3 Minecraft launcher (version 0.1.1)\n"));
        // A path with spaces must survive the Exec line quoted.
        assert!(entry.contains("Exec=\"/opt/FolaMC/folamc.appimage\"\n"));
        // Path= is the working directory, not the command.
        assert!(entry.contains("Path=/opt/FolaMC\n"));
        assert!(entry.contains("Icon=/home/me/.local/share/icons/hicolor/256x256/apps/folamc.png\n"));
        // Menus group the launcher with the games, and the window manager
        // can match the running window back to this entry.
        assert!(entry.contains("Categories=Game;"));
        assert!(entry.contains("StartupWMClass=FolaMC\n"));
        assert!(entry.contains("Terminal=false\n"));
    }

    #[test]
    fn the_exec_line_quotes_only_when_needed() {
        assert_eq!(quote_for_exec(Path::new("/opt/folamc")), "/opt/folamc");
        assert_eq!(
            quote_for_exec(Path::new("/opt/My Games/folamc")),
            "\"/opt/My Games/folamc\""
        );
    }

    #[test]
    fn a_missing_launcher_is_reported_not_a_crash() {
        let dir = std::env::temp_dir().join("folamc-shortcut-empty");
        let _ = std::fs::create_dir_all(&dir);
        let report = create(&dir, "0.1.1");
        assert!(report.created.is_empty());
        assert!(!report.skipped.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn powershell_literals_quote_embedded_quotes() {
        assert_eq!(ps_single_quoted("plain"), "'plain'");
        assert_eq!(ps_single_quoted("it's"), "'it''s'");
    }
}
