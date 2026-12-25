//! Frosty Glass for the Java client: the Android 17 window-blur look
//! (source.android.com/docs/core/display/window-blurs) as the launcher's
//! frosted PANEL background.
//!
//! The look follows the material-3-frosted reference
//! (https://github.com/marodriguezd/material-3-frosted): the baked
//! frost runs AOSP's 80px frosted blur fully on, tinted with the
//! GlassStyle.regular white @ 16% and 15% grain, on 28dp corners — and
//! the pane carries the reference's EDGES (a specular top rim, a dark
//! bottom edge shadow), painted in [`FrostBackground::render`].
//!
//! The frosted wallpaper is BAKED off the UI thread by launcher-core
//! (`launcher_core::frosty::generate` — blur radius, strength, saturation
//! and grain all live in that pass), cached as one PNG in the data folder.
//! The client mounts the pane INSIDE its panels — under the content panel
//! (and behind the top bar / rail when their knob is on) — so the frost
//! REPLACES the panels' background instead of taking the whole window
//! over. This element watches the settings, re-bakes when a knob moves,
//! and paints the cached image under a colour tint whose hue and opacity
//! are the user's too — nothing about the frost is hard-coded.
//!
//! Perf rules (same SUPER CHECK as home_bg): the bake never touches the UI
//! thread, the image is re-decoded only when the cache file changes, and
//! the paint is one `paint_image` call per frame.

use super::*;
use crate::launcher::data::FrostyGlassSettings;
use gpui_kit::RenderImage;
use std::sync::Arc;

/// The frosted background: the baked frost image + its live state.
pub(super) struct FrostBackground {
    /// The decoded frost PNG (None until the first bake lands).
    image: Option<Arc<RenderImage>>,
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
        Self {
            image,
            baked_for: None,
            baking: false,
        }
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
                    frost.image = load_cached();
                    frost.baked_for = Some(wanted);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The frost layer for the client root: the baked image (aspect-cover,
    /// rounded to the user's corner radius) under the colour tint whose
    /// alpha is `tint_opacity`. Falls back to a plain tint while the very
    /// first bake runs, so the pane is never blank.
    pub(super) fn render(&self, settings: &FrostyGlassSettings) -> Div {
        let radius_f = settings.corner_radius.min(64) as f32;
        let radius = px(radius_f);
        let tint = rgba(settings.tint_argb());

        let mut pane = div().size_full().relative().overflow_hidden().rounded(radius);
        if let Some(image) = &self.image {
            let data = Arc::clone(image);
            pane = pane.child(
                canvas(
                    move |_, _, _| {},
                    move |bounds, _, window: &mut Window, _| {
                        // Aspect-cover: scale the baked image so it fills
                        // the pane, centred, cropping the overflow — a
                        // stretched frost would smear its grain unevenly.
                        let (iw, ih) = {
                            let size = data.size(0);
                            (size.width.0 as f32, size.height.0 as f32)
                        };
                        if iw <= 0.0 || ih <= 0.0 {
                            return;
                        }
                        let scale = (bounds.size.width / iw).max(bounds.size.height / ih);
                        let dw = iw * scale;
                        let dh = ih * scale;
                        let image_bounds = Bounds {
                            origin: bounds.origin
                                + point(
                                    (bounds.size.width - dw) / 2.0,
                                    (bounds.size.height - dh) / 2.0,
                                ),
                            size: size(dw, dh),
                        };
                        let _ = window.paint_image(
                            bounds,
                            image_bounds,
                            Corners::all(radius),
                            Arc::clone(&data),
                            0,
                            false,
                        );
                    },
                )
                .size_full(),
            );
        }
        // The colour veil over the frost — the reference's tint
        // (GlassStyle: white @ 16% by default; the knob decides).
        pane = pane.child(div().size_full().bg(tint));
        // The GlassStyle.regular EDGES (material-3-frosted): a specular
        // rim along the top (white at ~0.48 specularIntensity) and the
        // edge shadow along the bottom (black at 14%) — together they
        // are what makes a frosted rectangle read as a pane of glass
        // instead of a blur with a border. Drawn inset by the corner
        // radius so the rims stay inside the rounding.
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
                    // Top: the specular highlight (0.48 ≈ 122/255).
                    rim(inset, w - inset, 0.5, 0x7AFFFFFF);
                    // Bottom: the edge shadow (14% ≈ 36/255).
                    rim(inset, w - inset, h - 0.5, 0x24000000);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        pane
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
