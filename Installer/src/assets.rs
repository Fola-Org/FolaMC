//! Embedded installer assets: the page banners (1024x512 PNGs) and the
//! Roboto faces the Material typography asks for.
//!
//! Same shape as the launcher's `folamc_ui_kit::assets`: a `rust-embed`
//! folder wrapped in the Material icons asset source, so `img("assets/…")`
//! resolves and the Material Symbols render from the bundled catalog.

use anyhow::{anyhow, Result};
use gpui_kit::AssetSource;
use gpui_kit_material::icons::Assets as MaterialIcons;
use rust_embed::RustEmbed;
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct EmbeddedAssets;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        EmbeddedAssets::get(path)
            .map(|f| Some(f.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{path}\""))
    }

    fn list(&self, path: &str) -> Result<Vec<gpui_kit::SharedString>> {
        Ok(EmbeddedAssets::iter()
            .filter_map(|p| p.starts_with(path).then(|| p.into()))
            .collect())
    }
}

/// Combined asset source: Material Symbols + the installer's own PNGs.
pub struct InstallerAssets {
    inner: MaterialIcons<EmbeddedAssets>,
}

impl InstallerAssets {
    pub fn new() -> Self {
        Self {
            inner: MaterialIcons::with(EmbeddedAssets),
        }
    }
}

impl AssetSource for InstallerAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // Our embedded files first for `assets/…` paths (banners, fonts),
        // then the Material icon catalog.
        if path.starts_with("assets/") {
            if let Some(file) = EmbeddedAssets::get(path.trim_start_matches("assets/")) {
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

/// One wizard page's banner, as the `img()` URI the asset source serves.
/// The PNGs are 1024x512 (2:1); the installer shows the top of the window
/// at 400x200, so the banner fills it edge to edge with no letterboxing.
pub fn banner_uri(page: Page) -> &'static str {
    match page {
        Page::Welcome => "assets/banner_1.png",
        Page::InstallType => "assets/banner_2.png",
        Page::Version => "assets/banner_3.png",
        Page::Final => "assets/banner_final.png",
        // The progress page keeps the version banner — the wizard is still
        // working on what page 3 chose.
        Page::Progress => "assets/banner_3.png",
    }
}

/// The wizard pages, in navigation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Welcome,
    InstallType,
    Version,
    Progress,
    Final,
}
