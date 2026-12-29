//! Frosty Glass for the Java client: the Android 17 window-blur look
//! (source.android.com/docs/core/display/window-blurs) as the launcher's
//! frosted PANEL background.
//!
//! The look follows the material-3-frosted reference
//! (https://github.com/marodriguezd/material-3-frosted): the baked frost
//! runs AOSP's 80px frosted blur fully on, tinted with the theme's own
//! tone, with grain, on the user's corners — and the pane carries the
//! reference's EDGES (a specular top rim, an edge shadow along the
//! bottom), painted in [`FrostBackground::render`].
//!
//! Shape: ONE glass, one card. The chrome (top bar and rail) sits on a
//! glass that spans the whole window and follows the window's own corners;
//! the content is a single floating glass card inset from it, rounded with
//! the user's corner radius. Both show the same baked wallpaper at the
//! same place (the card's pane is the window's pane, clipped to the card),
//! the card a little more tinted, so the card reads as a layer above the
//! chrome instead of a second, unrelated slab.
//!
//! Tint: the tint follows the theme. In the dark theme the user's tint
//! colour is used as chosen; in the light theme the same hue is lifted
//! toward white, so the theme's dark text keeps its contrast (the old
//! tint ignored the theme and put dark text on a dark veil in light
//! mode). The rims follow the theme too.
//!
//! The frosted wallpaper is BAKED off the UI thread by launcher-core
//! (`launcher_core::frosty::generate` — blur radius, strength, saturation
//! and grain all live in that pass), cached as one PNG in the data folder.
//! This element watches the settings, re-bakes when a knob moves, and
//! cross-fades the new bake over the old one instead of cutting to it.
//!
//! Perf rules (same SUPER CHECK as home_bg): the bake never touches the UI
//! thread, the image is re-decoded only when the cache file changes, and
//! the paint is one `paint_image` call per frame and layer.

use super::*;
use crate::launcher::data::FrostyGlassSettings;
use gpui_kit::RenderImage;
use std::sync::Arc;

/// How long a new bake takes to fade in over the one before it.
const BAKE_FADE_MS: u64 = 220;

/// Whether the Material theme is light (its surface is lighter than mid
/// grey). The frost's tint and rims follow it.
pub(super) fn light_theme() -> bool {
    let surface = color(ColorRole::SURFACE);
    (0.299 * surface.r + 0.587 * surface.g + 0.114 * surface.b) > 0.5
}

/// The tint painted over the frost: the user's colour and opacity in the
/// dark theme; in the light theme the same hue lifted toward white, so the
/// theme's dark text keeps its contrast on the glass.
pub(super) fn frost_tint(settings: &FrostyGlassSettings, light: bool) -> Rgba {
    let mut tint = rgba(settings.tint_argb());
    if light {
        let lift = |c: f32| c + (1.0 - c) * 0.82;
        tint.r = lift(tint.r);
        tint.g = lift(tint.g);
        tint.b = lift(tint.b);
    }
    tint
}

/// The content card's colour scheme: the surface roles go translucent, so
/// the cards and lists inside the card sit on the glass and let it show
/// through, instead of being opaque patches on it. Text and icon roles
/// keep their full contrast.
pub(super) fn content_scheme() -> gpui_kit_material::color::Scheme {
    let translucent = |role: ColorRole, alpha: f32| {
        let c = color(role);
        gpui_kit_material::color::Color { r: c.r, g: c.g, b: c.b, a: alpha }
    };
    gpui_kit_material::theme::scheme()
        .with_role(ColorRole::SURFACE, translucent(ColorRole::SURFACE, 0.45))
        .with_role(ColorRole::SURFACE_CONTAINER_LOW, translucent(ColorRole::SURFACE_CONTAINER_LOW, 0.55))
        .with_role(ColorRole::SURFACE_CONTAINER, translucent(ColorRole::SURFACE_CONTAINER, 0.6))
        .with_role(ColorRole::SURFACE_CONTAINER_HIGH, translucent(ColorRole::SURFACE_CONTAINER_HIGH, 0.6))
        .with_role(ColorRole::SURFACE_CONTAINER_HIGHEST, translucent(ColorRole::SURFACE_CONTAINER_HIGHEST, 0.7))
}

/// The frosted background: the baked frost image, the bake before it
/// (while a new one fades in) and the live state.
pub(super) struct FrostBackground {
    /// The decoded frost PNG (None until the first bake lands).
    image: Option<Arc<RenderImage>>,
    /// The bake the current image replaced, still underneath it while the
    /// current one fades in.
    previous: Option<Arc<RenderImage>>,
    /// Counts bakes: the fade-in's element id carries it, so every new bake
    /// plays its own fade.
    generation: u64,
    /// The settings the current image was baked for (None = never baked
    /// this session). The tick compares and re-bakes on any change.
    baked_for: Option<FrostyGlassSettings>,
    /// A bake is in flight — the tick starts no second one.
    baking: bool,
}

impl FrostBackground {
    pub(super) fn new() -> Self {
        // A warm cache from a previous run paints immediately; the first
        // tick still re-bakes, so a changed wallpaper refreshes it.
        let image = load_cached();
        Self { image, previous: None, generation: 0, baked_for: None, baking: false }
    }

    /// Drive the frost: re-bake when the settings changed. Called every
    /// frame while Frosty Glass is on — the compare is one `PartialEq`
    /// against a small struct, so the idle cost is nil.
    pub(super) fn tick(
        &mut self,
        settings: &FrostyGlassSettings,
        cx: &mut Context<JavaClientView>,
    ) {
        if self.baking || self.baked_for.as_ref() == Some(settings) {
            return;
        }
        self.baking = true;
        let wanted = settings.clone();
        let bake = wanted.clone();
        cx.spawn(async move |this, cx| {
            let baked = cx
                .background_executor()
                .spawn(async move {
                    // The bake itself (wallpaper probe included) stays off
                    // the UI thread — it decodes and blurs a whole image.
                    launcher_core::frosty::generate(&bake).is_ok()
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                let frost = &mut view.frost_bg;
                frost.baking = false;
                if baked {
                    let fresh = load_cached();
                    // Only a different file is a new bake to fade in.
                    if !same_image(frost.image.as_ref(), fresh.as_ref()) {
                        frost.previous = frost.image.take();
                        frost.image = fresh;
                        frost.generation = frost.generation.wrapping_add(1);
                    }
                    frost.baked_for = Some(wanted);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One frosted pane: the baked image, aspect-cover, rounded to the
    /// user's corner radius, under the colour tint (`tint_opacity` is the
    /// tint's alpha; `extra` deepens it for the floating card). Falls back
    /// to a plain tint while the very first bake runs, so the pane is never
    /// blank.
    ///
    /// `aligned`: place the image as it is placed for the whole window
    /// (`window` is the window's size), so a pane clipped out of the window
    /// shows the same part of the wallpaper as the glass around it.
    fn pane(
        &self,
        settings: &FrostyGlassSettings,
        light: bool,
        extra: f32,
        radius: Pixels,
        aligned: Option<Size<Pixels>>,
    ) -> Div {
        let radius_f = f32::from(radius);
        let mut tint = frost_tint(settings, light);
        tint.a = (tint.a + extra).min(1.0);

        let mut pane = div().size_full().relative().overflow_hidden().rounded(radius);
        // The bake before this one, under the one fading in.
        if let Some(image) = &self.previous {
            pane = pane.child(image_layer(Arc::clone(image), radius, aligned, None));
        }
        if let Some(image) = &self.image {
            let fade = self.previous.as_ref().map(|_| self.generation);
            pane = pane.child(image_layer(Arc::clone(image), radius, aligned, fade));
        }
        // The colour veil over the frost.
        pane = pane.child(div().size_full().bg(tint));
        // The GlassStyle.regular EDGES (material-3-frosted): a specular rim
        // along the top and an edge shadow along the bottom — together
        // they are what makes a frosted rectangle read as a pane of glass
        // instead of a blur with a border. Drawn inset by the corner radius
        // so the rims stay inside the rounding; which one is the highlight
        // follows the theme.
        let (top_rim, bottom_rim) = if light {
            (0x1A000000u32, 0x40FFFFFF)
        } else {
            (0x7AFFFFFF, 0x24000000)
        };
        pane = pane.child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 4.0 || h <= 4.0 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let inset = radius_f.min(w / 3.0).min(h / 3.0);

                    let mut rim = |x0: f32, x1: f32, y: f32, argb: u32| {
                        let mut path = PathBuilder::default().with_style(PathStyle::Stroke(
                            StrokeOptions {
                                line_width: 1.0,
                                line_cap: LineCap::Round,
                                line_join: LineJoin::Round,
                                ..Default::default()
                            },
                        ));
                        path.move_to(point(px(ox + x0), px(oy + y)));
                        path.line_to(point(px(ox + x1), px(oy + y)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgba(argb));
                        }
                    };
                    rim(inset, w - inset, 0.5, top_rim);
                    rim(inset, w - inset, h - 0.5, bottom_rim);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        pane
    }

    /// The chrome's glass: the whole window, following the window's own
    /// shape (no rounding of its own).
    pub(super) fn render_chrome(
        &self,
        settings: &FrostyGlassSettings,
        light: bool,
        ) -> Div {
        self.pane(settings, light, 0.0, px(0.0), None)
    }

    /// The floating content card: inset by its caller, rounded with the
    /// user's corner radius, a little more tinted than the chrome, and
    /// showing the window's glass where the card is.
    pub(super) fn render_card(
        &self,
        settings: &FrostyGlassSettings,
        light: bool,
        window: Size<Pixels>,
        ) -> Div {
        let radius = px(settings.corner_radius.clamp(12, 64) as f32);
        self.pane(settings, light, 0.10, radius, Some(window))
    }

    /// A floating dialog's glass (the create dialog, the server wizard):
    /// the dialog's own bounds, the Material 28 px corners, as deep as the
    /// card.
    pub(super) fn render_dialog(
        &self,
        settings: &FrostyGlassSettings,
        light: bool,
        ) -> Div {
        self.pane(settings, light, 0.10, px(28.0), None)
    }

    /// The fullscreen Settings page's glass: the whole page, following the
    /// window's shape, as deep as the card.
    pub(super) fn render_page(
        &self,
        settings: &FrostyGlassSettings,
        light: bool,
        ) -> Div {
        self.pane(settings, light, 0.10, px(0.0), None)
    }
}

/// Two decoded images are the same file when they are the same allocation.
fn same_image(a: Option<&Arc<RenderImage>>, b: Option<&Arc<RenderImage>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// One bake as a layer: aspect-cover of the pane (or of the window it is
/// aligned to, when `aligned` is given), clipped to the pane's bounds and
/// rounding. `fade` (a bake's generation) fades the layer in.
fn image_layer(
    data: Arc<RenderImage>,
    radius: Pixels,
    aligned: Option<Size<Pixels>>,
    fade: Option<u64>,
) -> AnyElement {
    let element = canvas(
        move |_, _, _| {},
        move |bounds, _, window: &mut Window, _| {
            // Aspect-cover: scale the baked image so it fills the area
            // it is placed for, centred, cropping the overflow — a
            // stretched frost would smear its grain unevenly.
            let (iw, ih) = {
                let size = data.size(0);
                (size.width.0 as f32, size.height.0 as f32)
            };
            if iw <= 0.0 || ih <= 0.0 {
                return;
            }
            // A pane aligned to the window is placed as the window's pane
            // is, so the wallpaper continues from the glass around it.
            let (area, origin) = match aligned {
                Some(window) => (window, point(px(0.0), px(0.0))),
                None => (bounds.size, bounds.origin),
            };
            let scale = (f32::from(area.width) / iw).max(f32::from(area.height) / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            let image_bounds = Bounds {
                origin: origin
                    + point(
                        px((f32::from(area.width) - dw) / 2.0),
                        px((f32::from(area.height) - dh) / 2.0),
                    ),
                size: size(px(dw), px(dh)),
            };
            let _ = window.paint_image(bounds, image_bounds, Corners::all(radius), data, 0, false);
        },
    )
    .size_full();
    match fade {
        Some(generation) => div()
            .id(SharedString::from(format!("java-frost-bake-{generation}")))
            .size_full()
            .absolute()
            .inset_0()
            .with_animation(
                "java-frost-bake-fade",
                gpui_kit::Animation::new(std::time::Duration::from_millis(BAKE_FADE_MS)),
                |el, delta| el.opacity(delta.clamp(0.0, 1.0)),
            )
            .child(element)
            .into_any_element(),
        None => div().size_full().absolute().inset_0().child(element).into_any_element(),
    }
}

/// Decode the cached frost PNG into a paintable image.
fn load_cached() -> Option<Arc<RenderImage>> {
    let path = launcher_core::frosty::frost_png_path().ok()?;
    let bytes = std::fs::read(&path).ok()?;
    let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(
        decoded,
    )])))
}

#[cfg(test)]
mod tests {
    use super::{frost_tint, FrostyGlassSettings};

    /// In the dark theme the tint is the user's own; in the light theme
    /// the same hue is lifted toward white so dark text stays readable.
    #[test]
    fn the_tint_follows_the_theme() {
        // A dark tint chosen for the dark theme.
        let settings = FrostyGlassSettings { tint: "#1B1B1F".into(), ..FrostyGlassSettings::default() };
        let dark = frost_tint(&settings, false);
        let light = frost_tint(&settings, true);
        assert!(light.r > dark.r && light.g > dark.g && light.b > dark.b, "{dark:?} vs {light:?}");
        assert!((light.a - dark.a).abs() < 1e-6, "the opacity stays the user's");
        assert!(light.r > 0.8, "a light-theme glass is light: {light:?}");
        // The default white tint is already light: it stays as it is.
        let white = FrostyGlassSettings::default();
        let as_dark = frost_tint(&white, false);
        let as_light = frost_tint(&white, true);
        assert!((as_light.r - as_dark.r).abs() < 1e-6);
    }
}
