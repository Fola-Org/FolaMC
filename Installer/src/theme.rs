//! The installer theme: a Material 3 dynamic color scheme generated from the
//! user's desktop wallpaper — the same pipeline the launcher's Appearance
//! settings use (`launcher-core::palette` finds the wallpaper and reduces it
//! to one seed; the kit's `SeedScheme` (a material-color-utilities port)
//! generates the scheme from that seed).
//!
//! The launcher probes Linux desktops; the installer adds the Windows probe
//! (the registry value the personalization panel writes) so the wizard picks
//! up the wallpaper where most FolaMC users run.

use gpui_kit::App;
use gpui_kit_material::color::dynamic::SeedScheme;
use gpui_kit_material::theme;

/// The seed used when no wallpaper can be found (or it is a plain colour /
/// unreachable): the Fola logo's own pink, so the fallback is still FolaMC.
pub const FALLBACK_SEED: u32 = 0xFF9D9D;

/// The desktop wallpaper's seed colour, `0xrrggbb`.
///
/// Windows: `HKCU\Control Panel\Desktop → WallPaper` (the path the
/// personalization panel writes). Linux/macOS: launcher-core's probes
/// (gsettings / KDE / XFCE / swaybg / nitrogen / feh).
pub fn wallpaper_seed() -> Option<u32> {
    let path = wallpaper_path()?;
    let bytes = std::fs::read(path).ok()?;
    launcher_core::palette::image_seed(&bytes)
}

/// Where the desktop wallpaper lives, if it can be found.
fn wallpaper_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        // `reg query HKCU\Control Panel\Desktop /v WallPaper` prints the
        // value as the last whitespace-separated token of the matching row.
        let out = std::process::Command::new("reg")
            .args(["query", r"HKCU\Control Panel\Desktop", "/v", "WallPaper"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with("WallPaper") {
                let value = line.split_whitespace().last()?.trim_matches('"');
                let path = std::path::PathBuf::from(value);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        launcher_core::palette::desktop_wallpaper()
    }
}

/// Initialize the component theme from the wallpaper seed (dark scheme —
/// installers run briefly and the launcher's default mode is dark too).
pub fn init_installer_theme(cx: &mut App) {
    let seed = wallpaper_seed().unwrap_or(FALLBACK_SEED);
    let scheme = SeedScheme::new(seed).dark(true).scheme();
    theme::init_component_theme(scheme, 1.0, cx);
}
