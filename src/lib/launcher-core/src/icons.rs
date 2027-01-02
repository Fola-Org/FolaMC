//! Writing the selected launcher icon where the OS keeps its own:
//! the start menu, the desktop shortcut, the taskbar grouping.
//!
//! In-app the icon is an `img()` that re-resolves whenever the pack
//! changes; the OS side needs files. Linux reads the icon from the
//! hicolor theme (a user-level copy overrides the system one for the
//! same name), so each size lands in `~/.local/share/icons/hicolor/
//! <N>x<N>/apps/folamc.png`. Windows shortcuts point their
//! `IconLocation` at an `.ico`; the launcher writes
//! `<data>/launcher/icons/folamc.ico` (PNG-in-ICO entries, big to
//! small) and repoints every FolaMC shortcut it can find — the Start
//! Menu's and the Desktop's. macOS bundles the icon inside the .app,
//! which a fresh install carries; a running launcher cannot rewrite
//! its own bundle (signed), so macOS is out of scope here.

use anyhow::{Context, Result};

/// The desktop entry name the launcher installs under (both the normal
/// and the Beta build — the icon is shared).
const DESKTOP_ID: &str = "folamc";

/// One `(pixel size, PNG bytes)` of the selected icon.
pub struct IconImage {
    pub size: u32,
    pub bytes: Vec<u8>,
}

/// Install `images` (every size the pack carries) as the launcher's OS
/// icon. Best effort per platform: a step that cannot run on this OS
/// (or a shortcut that is not there) is skipped, not failed — the
/// in-app icon already changed.
pub fn install_os_icon(images: &[IconImage]) -> Result<()> {
    if images.is_empty() {
        return Ok(());
    }
    if cfg!(target_os = "linux") {
        install_hicolor(images)?;
    } else if cfg!(target_os = "windows") {
        install_windows_ico(images)?;
    }
    Ok(())
}

// ─── Linux: the hicolor theme ───────────────────────────────────────────────

/// Write each size into the user's hicolor theme. A user-level icon
/// overrides the system one for the same name, so no root is needed and
/// the .desktop file (`Icon=folamc`) stays as it is.
fn install_hicolor(images: &[IconImage]) -> Result<()> {
    let home = std::env::var_os("HOME").context("the HOME folder is not set")?;
    let base = std::path::PathBuf::from(home)
        .join(".local/share/icons/hicolor");
    for image in images {
        let dir = base.join(format!("{}x{}/apps", image.size, image.size));
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating {}", dir.display()))?;
        let dest = dir.join(format!("{DESKTOP_ID}.png"));
        std::fs::write(&dest, &image.bytes)
            .with_context(|| format!("writing {}", dest.display()))?;
    }
    Ok(())
}

// ─── Windows: an .ico plus the shortcuts that point at it ────────────────────

/// Build a PNG-in-ICO (the Vista+ format: every entry may be a PNG
/// blob) from `images`, biggest first.
pub fn build_ico(images: &[IconImage]) -> Result<Vec<u8>> {
    let mut sorted: Vec<&IconImage> = images.iter().collect();
    sorted.sort_by(|a, b| b.size.cmp(&a.size));
    anyhow::ensure!(!sorted.is_empty(), "no icons to pack");
    let mut out = Vec::with_capacity(
        6 + 16 * sorted.len() + sorted.iter().map(|i| i.bytes.len()).sum::<usize>(),
    );
    // ICONDIR: reserved 0, type 1 (icon), count.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sorted.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sorted.len();
    for image in &sorted {
        // ICONDIRENTRY: width and height in one byte each (0 = 256),
        // no palette, one plane, 32 bpp, the blob's size and offset.
        let wh = u8::try_from(image.size).unwrap_or(0);
        out.push(wh);
        out.push(wh);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(image.bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += image.bytes.len();
    }
    for image in sorted {
        out.extend_from_slice(&image.bytes);
    }
    Ok(out)
}

/// Write the `.ico` under the data folder and repoint the FolaMC
/// shortcuts (Start Menu, Desktop) at it. A shortcut that is not there
/// is skipped — the Installer may not have run, or the person removed
/// it; the icon file is still written for the next one.
fn install_windows_ico(images: &[IconImage]) -> Result<()> {
    let ico = build_ico(images)?;
    let dir = crate::data::data_dir()?.join("launcher").join("icons");
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    let ico_path = dir.join(format!("{DESKTOP_ID}.ico"));
    std::fs::write(&ico_path, &ico)
        .with_context(|| format!("writing {}", ico_path.display()))?;

    let appdata = std::env::var("APPDATA").unwrap_or_default();
    if appdata.is_empty() {
        return Ok(());
    }
    let mut shortcuts = vec![std::path::PathBuf::from(&appdata)
        .join(r"Microsoft\Windows\Start Menu\Programs\FolaMC.lnk")];
    if let Ok(desktop) = std::env::var("USERPROFILE") {
        shortcuts.push(std::path::PathBuf::from(desktop).join("Desktop").join("FolaMC.lnk"));
    }
    for shortcut in shortcuts {
        if !shortcut.is_file() {
            continue;
        }
        // The same WScript.Shell route the Installer's shortcut writer
        // uses: read the shortcut, repoint its icon, save it in place.
        let script = format!(
            "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); \
             $s.IconLocation = '{},0'; $s.Save()",
            shortcut.display(),
            ico_path.display()
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output();
        match status {
            Ok(out) if out.status.success() => {}
            other => tracing::warn!(
                "could not repoint {}: {other:?}",
                shortcut.display()
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(size: u32, fill: u8) -> IconImage {
        IconImage {
            size,
            bytes: vec![fill; size as usize],
        }
    }

    #[test]
    fn an_ico_packs_biggest_first_with_png_entries() {
        let ico = build_ico(&[image(96, 1), image(512, 2), image(256, 3)]).unwrap();
        // Header: 6 bytes, then 3 entries of 16 bytes each.
        assert_eq!(&ico[0..2], &0u16.to_le_bytes());
        assert_eq!(&ico[2..4], &1u16.to_le_bytes());
        assert_eq!(&ico[4..6], &3u16.to_le_bytes());
        // The first entry is the 512 one: width byte 0 (256 and over),
        // its blob size and its offset past every entry.
        assert_eq!(ico[6], 0);
        assert_eq!(ico[7], 0);
        let size = u32::from_le_bytes(ico[14..18].try_into().unwrap());
        assert_eq!(size, 512);
        let offset = u32::from_le_bytes(ico[18..22].try_into().unwrap());
        assert_eq!(offset, 6 + 16 * 3);
        assert_eq!(&ico[offset as usize..offset as usize + 512], &[2; 512]);
        // The 96 entry keeps its real width byte.
        assert_eq!(ico[6 + 32], 96);
    }

    #[test]
    fn an_empty_ico_is_refused() {
        assert!(build_ico(&[]).is_err());
    }
}
