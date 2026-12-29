//! Frosty Glass — the Android 17 window-blur look
//! (source.android.com/docs/core/display/window-blurs) for the desktop
//! launcher.
//!
//! Android blurs the content *behind* a window and dims/tints the result;
//! the desktop translation here has two halves:
//!
//! 1. **A frosted copy of the user's desktop wallpaper is baked inside the
//!    app** so every knob really does something on every machine: the
//!    wallpaper is loaded, downscaled, Gaussian-blurred by the user's
//!    radius, mixed with the sharp original by the user's strength,
//!    saturation-shifted, grain-speckled and cached as one PNG in the data
//!    folder. The UI mounts that pane INSIDE the launcher's panels (under
//!    the content panel, behind the top bar / rail when their knob is on),
//!    under a configurable colour tint and corner radius — the frost
//!    replaces the PANELS' background; the window itself keeps a plain
//!    opaque Material surface.
//! 2. The pane imitates the compositor's own blur of the desktop behind a
//!    translucent window (macOS vibrancy, Windows 11's DWM backdrop,
//!    Wayland's ext-background-effects / kde-blur) — the bake carries the
//!    same look onto every machine, compositors without a blur protocol
//!    included.
//!
//! Everything persists through `appearance.frosty`
//! ([`crate::data::FrostyGlassSettings`]).

use crate::data::FrostyGlassSettings;
use anyhow::{Context, Result};
use std::path::PathBuf;

/// The cache folder: `<data>/folamc/frosty/`.
fn frosty_dir() -> Result<PathBuf> {
    let dir = crate::data::data_dir()
        .context("the launcher data folder is not available")?
        .join("frosty");
    std::fs::create_dir_all(&dir).context("creating the frosty cache folder")?;
    Ok(dir)
}

/// Where the baked frost PNG lands (and what the UI watches for changes).
pub fn frost_png_path() -> Result<PathBuf> {
    Ok(frosty_dir()?.join("wallpaper-frost.png"))
}

/// A short stamp of the inputs that produced the cached PNG — the UI
/// regenerates when it differs.
pub fn signature(settings: &FrostyGlassSettings, wallpaper: Option<&std::path::Path>) -> String {
    let source = wallpaper
        .and_then(|p| p.metadata().ok())
        .map(|meta| format!("{}:{}", meta.len(), meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)))
        .unwrap_or_else(|| "none".to_string());
    format!(
        "{source}|r{}|s{}|t{}|o{}|c{}|n{}",
        settings.blur_radius,
        settings.blur_strength,
        settings.tint_rgb(),
        settings.tint_opacity,
        settings.saturation,
        settings.noise
    )
}

/// Bake the frost PNG: wallpaper → blur → strength mix → saturation →
/// grain, written to the cache path. Blocking — run off the UI thread.
pub fn generate(settings: &FrostyGlassSettings) -> Result<PathBuf> {
    let wallpaper = crate::palette::desktop_wallpaper();
    let base = load_base(&wallpaper, settings);
    let frost = frost_image(base, settings);
    let out = frost_png_path()?;
    image::DynamicImage::ImageRgba8(frost)
        .to_rgb8()
        .save(&out)
        .with_context(|| format!("writing the frost image to {}", out.display()))?;
    let stamp = frosty_dir()?.join("wallpaper-frost.txt");
    std::fs::write(&stamp, signature(settings, wallpaper.as_deref()))
        .context("writing the frost cache stamp")?;
    Ok(out)
}

/// The stamp recorded at the last [`generate`] — differs from
/// [`signature`] when the wallpaper or a knob changed.
pub fn cached_signature() -> String {
    frosty_dir()
        .ok()
        .and_then(|dir| std::fs::read_to_string(dir.join("wallpaper-frost.txt")).ok())
        .unwrap_or_default()
}

/// The base image: the desktop wallpaper, or a soft two-stop vertical
/// gradient of the user's tint when no wallpaper could be found (the
/// frost must still render on servers and minimal window managers).
fn load_base(wallpaper: &Option<PathBuf>, settings: &FrostyGlassSettings) -> image::RgbaImage {
    // The canvas is about a launcher window's width, so the blur's radius
    // and the grain's speckle keep their size on screen instead of being
    // magnified by an upscale (the old 640 px canvas doubled every speckle
    // on a 1300 px window, which read as blocky noise, not glass).
    const BASE_WIDTH: u32 = 1280;
    if let Some(path) = wallpaper {
        if let Ok(open) = image::open(path) {
            // Downscale hard: the blur erases detail anyway, and a small
            // canvas keeps the Gaussian cheap (a few ms, not seconds).
            let full = open.to_rgba8();
            let (w, h) = full.dimensions();
            if w > 0 && h > 0 {
                let scale = BASE_WIDTH as f32 / w.max(h) as f32;
                let (tw, th) = if scale < 1.0 {
                    ((w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32)
                } else {
                    (w, h)
                };
                let small = image::imageops::resize(&full, tw.max(1), th.max(1), image::imageops::FilterType::Triangle);
                return small;
            }
        }
    }
    gradient_base(BASE_WIDTH, BASE_WIDTH / 16 * 9, settings)
}

/// The fallback: a quiet vertical wash built from the tint colour.
fn gradient_base(w: u32, h: u32, settings: &FrostyGlassSettings) -> image::RgbaImage {
    let top = settings.tint_rgb();
    let lighten = |c: u32, amount: f32| -> u8 {
        let channel = (c >> 16) as u8;
        let lifted = channel as f32 + (255.0 - channel as f32) * amount;
        lifted.clamp(0.0, 255.0) as u8
    };
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        let t = y as f32 / h.max(1) as f32;
        let amount = 0.18 * (1.0 - t);
        let r = lighten(top, amount);
        let g = lighten(top >> 8, amount);
        let b = lighten(top >> 16, amount);
        for x in 0..w {
            img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    img
}

/// The frost pipeline proper: blur → strength cross-fade → saturation →
/// grain. Pure over an image, so it is unit-testable.
pub fn frost_image(base: image::RgbaImage, settings: &FrostyGlassSettings) -> image::RgbaImage {
    let blurred = if settings.blur_radius > 0 {
        // Radius 0-100dp → Gaussian sigma 0-50 on the ~1280 px canvas: a
        // radius knob that reads like Android's (80 px is a real frost —
        // shapes behind it, not letters), capped so the bake stays quick.
        let sigma = settings.blur_radius.min(100) as f32 * 0.5;
        image::imageops::blur(&base, sigma)
    } else {
        base.clone()
    };

    // Strength: 0% keeps the wallpaper sharp, 100% is fully frosted — a
    // per-pixel cross-fade of the two.
    let strength = settings.blur_strength.min(100) as f32 / 100.0;
    // Saturation: 0% greyscale … 100% untouched … 200% pushed past the
    // original (Android's blur saturation knob works the same way).
    let saturation = settings.saturation.min(200) as f32 / 100.0;

    let (w, h) = blurred.dimensions();
    let mut out = image::RgbaImage::new(w, h);
    let mut rng = Rng(0x5F3E_6C21 | 1);
    let grain = settings.noise.min(100) as f32 / 100.0;
    for y in 0..h {
        for x in 0..w {
            let base_px = base.get_pixel(x, y);
            let blur_px = blurred.get_pixel(x, y);
            let mut r = mix(base_px[0], blur_px[0], strength);
            let mut g = mix(base_px[1], blur_px[1], strength);
            let mut b = mix(base_px[2], blur_px[2], strength);

            // Saturation around the pixel's own luma (BT.601).
            let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            r = (luma + (r as f32 - luma) * saturation).clamp(0.0, 255.0) as u8;
            g = (luma + (g as f32 - luma) * saturation).clamp(0.0, 255.0) as u8;
            b = (luma + (b as f32 - luma) * saturation).clamp(0.0, 255.0) as u8;

            // Grain: deterministic speckle, ±20% of the knob at full.
            if grain > 0.0 {
                let noise = (rng.next_f32() - 0.5) * 51.0 * grain;
                r = (r as f32 + noise).clamp(0.0, 255.0) as u8;
                g = (g as f32 + noise).clamp(0.0, 255.0) as u8;
                b = (b as f32 + noise).clamp(0.0, 255.0) as u8;
            }

            out.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    out
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 * (1.0 - t) + b as f32 * t).round().clamp(0.0, 255.0) as u8
}

/// The xorshift the rest of the codebase uses for decorative randomness
/// (same shape as `home_bg`).
struct Rng(u32);

impl Rng {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / ((1u32 << 24) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(radius: u32, strength: u32, saturation: u32, noise: u32) -> FrostyGlassSettings {
        FrostyGlassSettings {
            blur_radius: radius,
            blur_strength: strength,
            saturation,
            noise,
            ..FrostyGlassSettings::default()
        }
    }

    fn solid(color: [u8; 3], w: u32, h: u32) -> image::RgbaImage {
        image::RgbaImage::from_pixel(w, h, image::Rgba([color[0], color[1], color[2], 255]))
    }

    #[test]
    fn strength_zero_keeps_the_wallpaper_sharp() {
        // A half-red half-blue canvas: at 0% strength the frost output
        // equals the input pixel for pixel (no blur radius, no effects).
        let mut base = solid([200, 40, 40], 8, 8);
        for y in 0..8 {
            for x in 4..8 {
                base.put_pixel(x, y, image::Rgba([40, 40, 200, 255]));
            }
        }
        let out = frost_image(base.clone(), &settings(0, 0, 100, 0));
        assert_eq!(out.dimensions(), base.dimensions());
        assert_eq!(*out.get_pixel(0, 0), image::Rgba([200, 40, 40, 255]));
        assert_eq!(*out.get_pixel(7, 0), image::Rgba([40, 40, 200, 255]));
    }

    #[test]
    fn full_strength_blur_flattens_a_contrast_edge() {
        // A hard red/blue edge must smear: the pixel ON the edge moves
        // toward the neighbouring colour after a radius-100 frosted pass.
        let mut base = solid([220, 20, 20], 16, 16);
        for y in 0..16 {
            for x in 8..16 {
                base.put_pixel(x, y, image::Rgba([20, 20, 220, 255]));
            }
        }
        let out = frost_image(base, &settings(100, 100, 100, 0));
        let edge = out.get_pixel(8, 8);
        assert!(edge[0] < 220, "the red side of the edge must lose red: {edge:?}");
        assert!(edge[2] > 20, "the red side must gain blue: {edge:?}");
    }

    #[test]
    fn saturation_zero_is_greyscale() {
        let out = frost_image(solid([200, 100, 20], 6, 6), &settings(0, 0, 0, 0));
        let px = out.get_pixel(3, 3);
        let spread = px[0].abs_diff(px[1]).max(px[1].abs_diff(px[2])) as u32;
        assert!(spread <= 1, "0% saturation must collapse the channels: {px:?}");
    }

    #[test]
    fn grain_changes_solid_areas_but_stays_deterministic() {
        let a = frost_image(solid([90, 90, 90], 6, 6), &settings(0, 0, 100, 80));
        let b = frost_image(solid([90, 90, 90], 6, 6), &settings(0, 0, 100, 80));
        // Same inputs → the same speckle (the UI re-bakes only on change).
        assert_eq!(a, b);
        let px = a.get_pixel(0, 0);
        assert!(px[0] != 90 || px[1] != 90, "grain must disturb a flat area: {px:?}");
    }

    #[test]
    fn the_signature_moves_with_every_knob() {
        let base = settings(24, 60, 110, 0);
        assert_ne!(signature(&base, None), signature(&FrostyGlassSettings { blur_radius: 25, ..base.clone() }, None));
        assert_ne!(signature(&base, None), signature(&FrostyGlassSettings { blur_strength: 61, ..base.clone() }, None));
        assert_ne!(signature(&base, None), signature(&FrostyGlassSettings { noise: 1, ..base.clone() }, None));
    }

    #[test]
    fn the_gradient_fallback_uses_the_tint() {
        let img = gradient_base(64, 32, &FrostyGlassSettings::default());
        assert_eq!(img.dimensions(), (64, 32));
        // The top row is lighter than the bottom (the wash darkens down).
        let top = img.get_pixel(0, 0)[0];
        let bottom = img.get_pixel(0, 31)[0];
        assert!(top >= bottom, "the gradient must fade down: {top} vs {bottom}");
    }
}
