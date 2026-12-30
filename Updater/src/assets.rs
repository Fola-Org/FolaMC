//! Embedded updater assets: the Roboto faces the Material typography asks
//! for (the same files the installer embeds — one shared set in the repo).

use anyhow::{anyhow, Result};
use gpui_kit::AssetSource;
use gpui_kit_material::icons::Assets as MaterialIcons;
use rust_embed::RustEmbed;
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "../Installer/assets/fonts/"]
pub struct EmbeddedFonts;

impl AssetSource for EmbeddedFonts {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        EmbeddedFonts::get(path)
            .map(|f| Some(f.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{path}\""))
    }

    fn list(&self, path: &str) -> Result<Vec<gpui_kit::SharedString>> {
        Ok(EmbeddedFonts::iter()
            .filter_map(|p| p.starts_with(path).then(|| p.into()))
            .collect())
    }
}

/// Combined asset source: Material Symbols + the Roboto faces.
pub struct UpdaterAssets {
    inner: MaterialIcons<EmbeddedFonts>,
}

impl UpdaterAssets {
    pub fn new() -> Self {
        Self {
            inner: MaterialIcons::with(EmbeddedFonts),
        }
    }
}

impl AssetSource for UpdaterAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with("assets/") {
            if let Some(file) = EmbeddedFonts::get(path.trim_start_matches("assets/")) {
                return Ok(Some(file.data));
            }
        }
        self.inner.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<gpui_kit::SharedString>> {
        self.inner.list(path)
    }
}

/// Register the bundled Roboto faces (Regular/Medium/SemiBold) with GPUI's
/// text system — the kit's type roles request family "Roboto" at weights
/// 400/500/600, and on hosts without Roboto installed every label would
/// fall back to an arbitrary system font.
pub fn register_fonts(cx: &mut gpui_kit::App) {
    const ROBOTO_FACES: &[&str] = &[
        "Roboto-Regular.ttf",
        "Roboto-Medium.ttf",
        "Roboto-SemiBold.ttf",
    ];
    let mut faces = Vec::with_capacity(ROBOTO_FACES.len());
    for path in ROBOTO_FACES {
        match EmbeddedFonts::get(path) {
            Some(file) => faces.push(file.data),
            None => tracing::warn!("bundled font missing: {path}"),
        }
    }
    if let Err(e) = cx.text_system().add_fonts(faces) {
        tracing::warn!("registering bundled Roboto fonts: {e}");
    }
}
