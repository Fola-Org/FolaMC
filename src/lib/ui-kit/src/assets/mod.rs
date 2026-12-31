//! Embedded launcher assets with resolution folders: 96, 128, 256, 512.
//!
//! PNG files (`rust.png`, `java.png`) placed under `src/lib/assets/<size>/`
//! are compiled into the binary via `rust-embed` and registered with
//! GPUI's `AssetSource` so `img("assets/<size>/<engine>.png")` resolves.

use anyhow::anyhow;
use gpui_kit::*;
use gpui_kit_material::icons::Assets as MaterialIcons;
use rust_embed::RustEmbed;
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "src/assets/"]
pub struct EmbeddedAssets;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Self::get(path)
            .map(|f| Some(f.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{path}\""))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter_map(|p| p.starts_with(path).then(|| p.into()))
            .collect())
    }
}

/// Game engine mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Rust,
    Java,
}

impl Engine {
    pub fn file_stem(self) -> &'static str {
        match self {
            Engine::Rust => "rust",
            Engine::Java => "java",
        }
    }
}

/// Choose resolution folder based on effective window width.
pub fn pick_size(window_width: f32, scale: f32) -> u32 {
    let effective = window_width * scale;
    if effective >= 1920.0 {
        512
    } else if effective >= 1280.0 {
        256
    } else if effective >= 800.0 {
        128
    } else {
        96
    }
}

/// Returns `Some("assets/<size>/Try2hardx/launcher.png")` for the best
/// embedded launcher icon.
pub fn launcher_icon_uri(window_width: f32, scale: f32) -> Option<String> {
    let preferred = pick_size(window_width, scale);
    let cascade = match preferred {
        512 => [512u32, 256, 128, 96],
        256 => [256, 512, 128, 96],
        128 => [128, 256, 96, 512],
        _ => [96, 128, 256, 512],
    };
    for size in cascade {
        let rel = format!("{}/Try2hardx/launcher.png", size);
        if EmbeddedAssets::get(&rel).is_some() {
            return Some(format!("assets/{}", rel));
        }
    }
    None
}

/// Launcher icon image sized to `icon_size` design pixels (following the UI's
/// scale), loading `assets/Try2hardx/launcher.png` (or size-folder fallback),
/// with a monogram fallback when no image exists.
pub fn launcher_icon(icon_size: f32, window_width: f32, scale: f32) -> AnyElement {
    if let Some(path) = launcher_icon_uri(window_width, scale) {
        img(SharedString::from(path))
            .w(crate::scale::sx(icon_size))
            .h(crate::scale::sx(icon_size))
            .into_any_element()
    } else {
        div()
            .w(crate::scale::sx(icon_size))
            .h(crate::scale::sx(icon_size))
            .rounded(crate::scale::sx(icon_size * 0.28))
            .bg(rgba(0x28418FFF))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(crate::scale::sx(icon_size * 0.46))
                    .text_color(rgba(0xB4C5FFFF))
                    .child("D"),
            )
            .into_any_element()
    }
}

/// Returns `Some("assets/<size>/<engine>.png")` if the embedded PNG exists.
pub fn icon_uri(engine: Engine, size: u32) -> Option<String> {
    let png = format!("{}/{}.png", size, engine.file_stem());
    if EmbeddedAssets::get(&png).is_some() {
        return Some(format!("assets/{}", png));
    }
    None
}

/// Image element for a given engine, sized for the folder resolution.
/// Falls back to a stylized circular glyph when no PNG is embedded.
pub fn engine_icon(engine: Engine, icon_size: f32) -> AnyElement {
    let uri = icon_uri(engine, pick_size(1280.0, 1.0));
    if let Some(path) = uri {
        img(SharedString::from(path))
            .w(px(icon_size))
            .h(px(icon_size))
            .into_any_element()
    } else {
        let hue = match engine {
            Engine::Rust => 0.02,
            Engine::Java => 0.60,
        };
        let letter = match engine {
            Engine::Rust => "R",
            Engine::Java => "J",
        };
        div()
            .w(px(icon_size))
            .h(px(icon_size))
            .rounded_full()
            .bg(hsla(hue, 0.85, 0.28, 1.0))
            .border_2()
            .border_color(hsla(hue, 0.95, 0.72, 0.7))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(icon_size * 0.42))
                    .text_color(hsla(0.0, 0.0, 0.98, 1.0))
                    .child(letter),
            )
            .into_any_element()
    }
}

/// Returns `Some("assets/<size>/submenu/<name>.png")` for the best
/// embedded submenu icon.
#[allow(dead_code)] // kept: submenu PNG assets stay available for the rail
pub fn submenu_icon_uri(name: &str, window_width: f32, scale: f32) -> Option<String> {
    let preferred = pick_size(window_width, scale);
    let cascade = match preferred {
        512 => [512u32, 256, 128, 96],
        256 => [256, 512, 128, 96],
        128 => [128, 256, 96, 512],
        _ => [96, 128, 256, 512],
    };
    for size in cascade {
        let rel = format!("{}/submenu/{}.png", size, name);
        if EmbeddedAssets::get(&rel).is_some() {
            return Some(format!("assets/{}", rel));
        }
    }
    None
}

/// Image element for a submenu icon (`play`, `compass`, `shirt`, `image`,
/// `server`, `plus`). Falls back to a small tonal dot when missing.
#[allow(dead_code)] // kept: submenu PNG assets stay available for the rail
pub fn submenu_icon(name: &str, icon_size: f32) -> AnyElement {
    if let Some(path) = submenu_icon_uri(name, 1280.0, 1.0) {
        img(SharedString::from(path))
            .w(px(icon_size))
            .h(px(icon_size))
            .into_any_element()
    } else {
        div()
            .w(px(icon_size))
            .h(px(icon_size))
            .rounded(px(icon_size * 0.22))
            .border_2()
            .border_color(rgba(0xCBD8FFFF))
            .into_any_element()
    }
}

/// Combined asset source: Material icons + our embedded PNGs.
pub struct LauncherAssets {
    inner: MaterialIcons<EmbeddedAssets>,
}

impl LauncherAssets {
    pub fn new() -> Self {
        Self {
            inner: MaterialIcons::with(EmbeddedAssets),
        }
    }
}

/// Register the bundled Roboto faces (Regular/Medium/SemiBold) with GPUI's
/// text system. The Material typography asks for family "Roboto" at
/// weights 400/500/600; on hosts without Roboto installed every text
/// render logged "failed to load font … no font found" and fell back to
/// an arbitrary system font. Embedding the three faces the theme actually
/// requests makes the launcher render identically on every machine.
pub fn register_fonts(cx: &mut App) {
    const ROBOTO_FACES: &[&str] = &[
        "fonts/Roboto-Regular.ttf",
        "fonts/Roboto-Medium.ttf",
        "fonts/Roboto-SemiBold.ttf",
    ];
    let mut faces = Vec::with_capacity(ROBOTO_FACES.len());
    for path in ROBOTO_FACES {
        match EmbeddedAssets::get(path) {
            Some(file) => faces.push(file.data),
            None => tracing::warn!("bundled font missing: {path}"),
        }
    }
    if let Err(e) = cx.text_system().add_fonts(faces) {
        tracing::warn!("registering bundled Roboto fonts: {e}");
    }
}

impl AssetSource for LauncherAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // Try our embedded PNGs first for `assets/...` paths.
        if path.starts_with("assets/") {
            if let Some(file) = EmbeddedAssets::get(path.trim_start_matches("assets/")) {
                return Ok(Some(file.data));
            }
        }
        self.inner.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        self.inner.list(path)
    }
}
