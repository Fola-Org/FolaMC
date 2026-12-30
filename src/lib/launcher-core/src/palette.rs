//! Background palettes: the one seed colour a picture or the desktop
//! wallpaper is reduced to, and where to find that wallpaper.
//!
//! The Material scheme itself is generated from the seed by the kit
//! (`gpui-kit-material-color`'s `SeedScheme`, a port of Material's
//! dynamic colour), so this module only has to answer "which colour?".

use std::path::{Path, PathBuf};

/// Hue steps the picture is bucketed into (15° each).
const HUE_STEPS: usize = 24;
/// Pixels are skipped below this chroma (0..1): greys and near-greys.
const MIN_CHROMA: f32 = 0.10;
/// The grid the picture is downsampled to before it is scored.
const GRID: u32 = 40;

/// The most vivid colour of a picture, as `0xrrggbb` (alpha dropped).
///
/// Samples a `GRID × GRID` grid, skips greys, groups the rest by hue and
/// scores each hue bucket by the sum of `chroma × (1 − |2·L − 1|)` over
/// its pixels — so a hue wins by covering many vivid, mid-toned pixels,
/// not by one bright speck or by a large washed-out area. The winning
/// bucket's average colour is then pushed to at least [`MIN_SEED_CHROMA`]
/// so the palette derived from it is not muddy.
pub fn image_seed(bytes: &[u8]) -> Option<u32> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let step_x = (w / GRID).max(1) as usize;
    let step_y = (h / GRID).max(1) as usize;

    // Per hue bucket: score, pixel count, summed r, g, b.
    let mut score = [0.0f32; HUE_STEPS];
    let mut count = [0.0f32; HUE_STEPS];
    let mut sum_r = [0.0f32; HUE_STEPS];
    let mut sum_g = [0.0f32; HUE_STEPS];
    let mut sum_b = [0.0f32; HUE_STEPS];
    for y in (0..h).step_by(step_y) {
        for x in (0..w).step_by(step_x) {
            let p = img.get_pixel(x, y).0;
            let (r, g, b) = (
                p[0] as f32 / 255.0,
                p[1] as f32 / 255.0,
                p[2] as f32 / 255.0,
            );
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let chroma = max - min;
            if chroma < MIN_CHROMA {
                continue;
            }
            let light = (max + min) / 2.0;
            // Mid-tones carry a hue best; black and white wash it out.
            let weight = chroma * (1.0 - (2.0 * light - 1.0).abs());
            let idx = ((rgb_hue(r, g, b, max, chroma) / 360.0) * HUE_STEPS as f32) as usize
                % HUE_STEPS;
            score[idx] += weight;
            count[idx] += 1.0;
            sum_r[idx] += r;
            sum_g[idx] += g;
            sum_b[idx] += b;
        }
    }

    let winner = (0..HUE_STEPS).max_by(|a, b| score[*a].total_cmp(&score[*b]))?;
    if count[winner] == 0.0 {
        return None;
    }
    let r = sum_r[winner] / count[winner];
    let g = sum_g[winner] / count[winner];
    let b = sum_b[winner] / count[winner];
    let (r, g, b) = raise_chroma(r, g, b, MIN_SEED_CHROMA);
    Some(
        ((r * 255.0).round() as u32) << 16
            | ((g * 255.0).round() as u32) << 8
            | (b * 255.0).round() as u32,
    )
}

/// Scale a colour's distance from grey so its chroma (max − min) reaches
/// `target`, keeping its hue and lightness. A vivid colour is returned
/// unchanged; a dull one becomes a clearer version of the same hue, which
/// is what the generated palette needs as its seed.
fn raise_chroma(r: f32, g: f32, b: f32, target: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    if chroma >= target || chroma <= 0.0 {
        return (r, g, b);
    }
    // Stretch around the mid tone, then clip back into the cube.
    let mid = (max + min) / 2.0;
    let k = target / chroma;
    let stretch = |c: f32| (mid + (c - mid) * k).clamp(0.0, 1.0);
    (stretch(r), stretch(g), stretch(b))
}

/// Hue in degrees (0..360). `max` and `chroma` (max − min) are passed in
/// so the caller does not recompute them.
fn rgb_hue(r: f32, g: f32, b: f32, max: f32, chroma: f32) -> f32 {
    let mut hue = if max == r {
        ((g - b) / chroma) % 6.0
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    if hue < 0.0 {
        hue += 6.0;
    }
    hue * 60.0
}

/// Chroma (0..1) the seed is raised to when the picture's winner is
/// duller, so the generated palette keeps a clear accent.
pub const MIN_SEED_CHROMA: f32 = 0.35;

/// Decode `%xx` escapes of the path part of a `file://` URI.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Strip quotes and a `file://` scheme from a settings value and keep it
/// only when it is an existing file.
fn wallpaper_from_value(value: &str) -> Option<PathBuf> {
    let text = value.trim().trim_matches(|c| c == '\'' || c == '"').trim();
    if text.is_empty() || text == "none" {
        return None;
    }
    let path = text
        .strip_prefix("file://")
        .map(percent_decode)
        .unwrap_or_else(|| text.to_string());
    let path = Path::new(&path);
    path.is_file().then(|| path.to_path_buf())
}

/// The running session's desktop wallpaper, if one can be found.
///
/// Windows reads the classic registry value (and the theme engine's
/// `TranscodedWallpaper`); macOS asks System Events; Linux probes, in
/// order: the GNOME family through `gsettings` (the dark variant first,
/// since the launcher's default mode is dark), KDE Plasma's
/// `plasma-org.kde.plasma.desktop`, XFCE through `xfconf-query`, hyprpaper,
/// swww, waypaper, and the swaybg / nitrogen / feh configs, with
/// `~/.cache/wallpaper` as the last resort. Every probe is best-effort:
/// a missing tool or a failed call is silently skipped.
pub fn desktop_wallpaper() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        return windows_wallpaper();
    }
    if cfg!(target_os = "macos") {
        return macos_wallpaper();
    }
    linux_desktop_wallpaper()
}

/// Windows: the active desktop wallpaper.
///
/// `HKCU\Control Panel\Desktop\WallPaper` names it directly (the value is
/// taken after `REG_SZ`, so paths with spaces survive — `reg query` pads
/// with whitespace, not commas). When the registry value is bare or a
/// theme/slideshow is running, the theme engine's `TranscodedWallpaper`
/// beside the `.theme` files is what the desktop actually paints.
fn windows_wallpaper() -> Option<PathBuf> {
    use std::process::Command;

    let reg = Command::new("reg")
        .args(["query", r"HKCU\Control Panel\Desktop", "/v", "WallPaper"])
        .output();
    if let Ok(out) = reg {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                // "    WallPaper    REG_SZ    C:\Users\me\…\img.jpg"
                if let Some((_, path)) = line.split_once("REG_SZ") {
                    if let Some(path) = wallpaper_from_value(path.trim()) {
                        return Some(path);
                    }
                }
            }
        }
    }
    std::env::var_os("APPDATA")
        .map(|appdata| Path::new(&appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"))
        .filter(|path| path.is_file())
}

/// macOS: the desktop picture System Events reports (the first desktop's,
/// or the only one when they share).
fn macos_wallpaper() -> Option<PathBuf> {
    use std::process::Command;

    let out = Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to get picture of every desktop",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    wallpaper_from_value(&String::from_utf8_lossy(&out.stdout))
}

/// The Linux desktops' wallpaper: gsettings (GNOME/Cinnamon/MATE), KDE
/// Plasma's config, XFCE, then the wallpaper daemons' own configs.
fn linux_desktop_wallpaper() -> Option<PathBuf> {
    use std::process::Command;

    let gsettings = |schema: &str, key: &str| -> Option<PathBuf> {
        let out = Command::new("gsettings").args(["get", schema, key]).output().ok()?;
        out.status.success().then(|| wallpaper_from_value(&String::from_utf8_lossy(&out.stdout)))
            .flatten()
    };
    for (schema, key) in [
        ("org.gnome.desktop.background", "picture-uri-dark"),
        ("org.gnome.desktop.background", "picture-uri"),
        ("org.cinnamon.desktop.background", "picture-uri"),
        ("org.mate.background", "picture-filename"),
    ] {
        if let Some(path) = gsettings(schema, key) {
            return Some(path);
        }
    }

    // KDE Plasma: `Image=file:///…` under the image wallpaper plugin.
    if let Some(text) = dirs::home_dir()
        .map(|h| h.join(".config/plasma-org.kde.plasma.desktop"))
        .and_then(|p| std::fs::read_to_string(p).ok())
    {
        let image = text
            .lines()
            .map(str::trim)
            .filter_map(|line| line.strip_prefix("Image="))
            .last()?;
        if let Some(path) = wallpaper_from_value(image) {
            return Some(path);
        }
    }

    // XFCE: `/backdrop/screenN/monitor0/workspace0/last-image`.
    let Ok(out) = Command::new("xfconf-query")
        .args(["-c", "xfce4-desktop", "-p", "/backdrop", "-l"])
        .output()
    else {
        return config_probe().or_else(cache_probe);
    };
    if out.status.success() {
        for prop in String::from_utf8_lossy(&out.stdout).lines().map(str::trim) {
            if !prop.ends_with("last-image") {
                continue;
            }
            let Ok(value) = Command::new("xfconf-query")
                .args(["-c", "xfce4-desktop", "-p", prop])
                .output()
            else {
                continue;
            };
            if let Some(path) = wallpaper_from_value(&String::from_utf8_lossy(&value.stdout)) {
                return Some(path);
            }
        }
    }

    // The wallpaper daemons that keep their own configs or answer a
    // query: hyprpaper (`~/.config/hypr/hyprpaper.conf`,
    // `wallpaper = ,<path>`), swww (`swww query` names the image each
    // output shows, `<output>,<mode>,<path>`), waypaper (the
    // `wallpaper` key of its config.ini).
    if let Some(home) = dirs::home_dir() {
        let hypr = home.join(".config/hypr/hyprpaper.conf");
        if let Ok(text) = std::fs::read_to_string(&hypr) {
            let path = text
                .lines()
                .map(str::trim)
                .filter_map(|line| line.strip_prefix("wallpaper"))
                .map(|rest| rest.trim_start_matches(['=', ' ']))
                .filter_map(|rest| rest.split(',').next_back())
                .map(str::trim)
                .find(|p| Path::new(p).is_file())
                .map(PathBuf::from);
            if path.is_some() {
                return path;
            }
        }
        if let Ok(out) = Command::new("swww").arg("query").output() {
            if out.status.success() {
                let path = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter_map(|line| line.split(',').next_back())
                    .map(str::trim)
                    .find(|p| Path::new(p).is_file())
                    .map(PathBuf::from);
                if path.is_some() {
                    return path;
                }
            }
        }
        let waypaper = home.join(".config/waypaper/config.ini");
        if let Ok(text) = std::fs::read_to_string(&waypaper) {
            let path = text
                .lines()
                .map(str::trim)
                .filter_map(|line| line.strip_prefix("wallpaper"))
                .map(|rest| rest.trim_start_matches(['=', ' ']))
                .map(str::trim)
                .find(|p| Path::new(p).is_file())
                .map(PathBuf::from);
            if path.is_some() {
                return path;
            }
        }
    }

    config_probe().or_else(cache_probe)
}

/// The wallpaper managers that keep their choice in a config file:
/// swaybg (`~/.config/sway/config` `output * bg <path> fill`), nitrogen
/// (`~/.config/nitrogen/bg-saved.cfg` `file=/<path>`), feh
/// (`~/.fehbg`, the path inside the last `feh … ` command).
fn config_probe() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let sway = home.join(".config/sway/config");
    if let Ok(text) = std::fs::read_to_string(&sway) {
        let path = text
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("output ") && line.contains(" bg "))
            .filter_map(|line| line.split_whitespace().nth(3))
            .find(|p| Path::new(p).is_file())
            .map(PathBuf::from);
        if path.is_some() {
            return path;
        }
    }
    let nitrogen = home.join(".config/nitrogen/bg-saved.cfg");
    if let Ok(text) = std::fs::read_to_string(&nitrogen) {
        let path = text
            .lines()
            .filter_map(|line| line.strip_prefix("file="))
            .find(|p| Path::new(p).is_file())
            .map(PathBuf::from);
        if path.is_some() {
            return path;
        }
    }
    let feh = home.join(".fehbg");
    if let Ok(text) = std::fs::read_to_string(&feh) {
        let path = text
            .lines()
            .map(str::trim)
            .filter_map(|line| line.split_whitespace().last())
            .find(|p| Path::new(p).is_file())
            .map(PathBuf::from);
        if path.is_some() {
            return path;
        }
    }
    None
}

/// The last resort: some desktops and tools drop the CURRENT wallpaper
/// into `~/.cache` — a plain `~/.cache/wallpaper` file, or the first
/// image inside a `~/.cache/wallpaper` folder.
fn cache_probe() -> Option<PathBuf> {
    let direct = dirs::home_dir()?.join(".cache/wallpaper");
    if direct.is_file() {
        return Some(direct);
    }
    if direct.is_dir() {
        let image = std::fs::read_dir(&direct)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "png" | "jpg" | "jpeg" | "webp"
                            )
                        })
            })?;
        return Some(image);
    }
    None
}

/// `#rrggbb`.
pub fn seed_hex(seed: u32) -> String {
    format!("#{:06x}", seed & 0xff_ffff)
}

/// A colour from its hue (degrees, 0..360), saturation and value (0..1),
/// as a seed (`0xrrggbb`) — the colour picker's pad and hue row speak in
/// these terms.
pub fn hsv_seed(hue: f32, saturation: f32, value: f32) -> u32 {
    let hue = ((hue % 360.0) + 360.0) % 360.0;
    let (s, v) = (saturation.clamp(0.0, 1.0), value.clamp(0.0, 1.0));
    let (c, x, m) = {
        let chroma = v * s;
        let sector = hue / 60.0;
        let x = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
        (chroma, x, v - chroma)
    };
    let (r, g, b) = match hue as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let channel = |v: f32| ((v + m) * 255.0).round() as u32;
    channel(r) << 16 | channel(g) << 8 | channel(b)
}

/// The hue (degrees, 0..360), saturation and value (0..1) of a seed
/// colour.
pub fn seed_hsv(seed: u32) -> (f32, f32, f32) {
    let channel = |shift: u32| ((seed >> shift) & 0xFF) as f32 / 255.0;
    let (r, g, b) = (channel(16), channel(8), channel(0));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let hue = if chroma <= f32::EPSILON {
        0.0
    } else {
        rgb_hue(r, g, b, max, chroma).rem_euclid(360.0)
    };
    (hue, if max <= 0.0 { 0.0 } else { chroma / max }, max)
}

/// Parse `#rrggbb` or `rrggbb`.
pub fn parse_seed(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder as _;

    /// A PNG of `img` through the crate's own png encoder.
    fn png_bytes(img: &image::RgbaImage) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    }

    #[test]
    fn a_blue_picture_gives_a_blue_seed() {
        // A 64×64 PNG that is one third vivid blue and two thirds grey.
        let mut img = image::RgbaImage::new(64, 64);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 24 {
                image::Rgba([20, 60, 220, 255])
            } else {
                image::Rgba([128, 128, 128, 255])
            };
        }
        let seed = image_seed(&png_bytes(&img)).unwrap();
        let (r, g, b) = ((seed >> 16) & 0xff, (seed >> 8) & 0xff, seed & 0xff);
        assert!(b > 150, "seed should keep the blue: #{seed:06x}");
        assert!(b as u32 > r as u32 + 40 && b as u32 > g as u32 + 40);
    }

    #[test]
    fn a_grey_picture_has_no_seed() {
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([100, 100, 100, 255]));
        assert!(image_seed(&png_bytes(&img)).is_none());
    }

    #[test]
    fn seed_round_trips_through_hex() {
        assert_eq!(parse_seed("#1a2b3c"), Some(0x1a2b3c));
        assert_eq!(parse_seed("1A2B3C"), Some(0x1a2b3c));
        assert_eq!(parse_seed("blue"), None);
        assert_eq!(seed_hex(0x1a2b3c), "#1a2b3c");
    }

    #[test]
    fn wallpaper_values_lose_their_quotes_and_scheme() {
        let dir = std::env::temp_dir().join(format!("folamc-wall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("my wall.png");
        std::fs::write(&file, b"png").unwrap();
        let path = file.to_string_lossy().replace(' ', "%20");
        assert_eq!(
            wallpaper_from_value(&format!("'file://{path}'")),
            Some(file.clone())
        );
        assert_eq!(wallpaper_from_value("'none'"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod hsv_tests {
    use super::{hsv_seed, seed_hsv};

    /// The picker's corners: a full-value hue, white, black, and a mid
    /// tone — and the way back.
    #[test]
    fn hsv_round_trips_through_a_seed() {
        assert_eq!(hsv_seed(0.0, 1.0, 1.0), 0xFF0000, "pure red");
        assert_eq!(hsv_seed(120.0, 1.0, 1.0), 0x00FF00, "pure green");
        assert_eq!(hsv_seed(240.0, 1.0, 1.0), 0x0000FF, "pure blue");
        assert_eq!(hsv_seed(0.0, 0.0, 1.0), 0xFFFFFF, "no saturation is white");
        assert_eq!(hsv_seed(210.0, 0.5, 0.0), 0x000000, "no value is black");

        for (hue, saturation, value) in
            [(37.0, 0.62, 0.81), (200.0, 0.3, 0.95), (300.0, 0.9, 0.4), (359.0, 1.0, 1.0)]
        {
            let seed = hsv_seed(hue, saturation, value);
            let (back_h, back_s, back_v) = seed_hsv(seed);
            let hue_gap = (back_h - hue).abs().min(360.0 - (back_h - hue).abs());
            assert!(hue_gap < 1.5, "hue {hue} came back {back_h} for #{seed:06x}");
            assert!((back_s - saturation).abs() < 0.02, "saturation {saturation} came back {back_s}");
            assert!((back_v - value).abs() < 0.01, "value {value} came back {back_v}");
        }
        // A grey has no hue; the picker starts it at red.
        assert_eq!(seed_hsv(0x808080), (0.0, 0.0, 128.0 / 255.0));
        // Out-of-range input is brought back in.
        assert_eq!(hsv_seed(360.0, 1.0, 1.0), 0xFF0000);
        assert_eq!(hsv_seed(-90.0, 1.0, 1.0), 0x8000FF, "-90 is 270: violet");
    }
}
