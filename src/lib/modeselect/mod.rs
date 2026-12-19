//! "Select Mode" — authentic M3 Expressive split-screen engine selector.
//!
//! Hero shapes morph Cookie12Sided -> Heart via ShapeFrame::morph on a
//! spatial spring. Logos sit centered on bright M3 primary circles inside
//! a relative/absolute stack (not flex row). Tonal M3 dark-red/dark-blue.

use gpui_kit::base::{spring, Spring};
use gpui_kit::*;
use gpui_kit_material::shapes::{ShapeFrame, ShapeKind};
use std::time::Duration;

use crate::lib::assets::{engine_icon, Engine};
use crate::launcher::data;
use crate::lib::m3pill::{
    m3_pill, rgba_hex as m3_rgba_hex, M3PillState, M3PillVariant,
};
use crate::ui::root::RootView;

fn rgba_hex(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    rgba((hex << 8) | a)
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Paint a static M3E shape at (x, y) with rotation and RGBA ink.
fn floating_shape(
    kind: ShapeKind,
    x: f32,
    y: f32,
    size: f32,
    rotation: f32,
    ink: Rgba,
) -> impl IntoElement {
    div()
        .absolute()
        .left(px(x - size / 2.0))
        .top(px(y - size / 2.0))
        .w(px(size))
        .h(px(size))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let side = f32::from(bounds.size.width.min(bounds.size.height));
                    let center = bounds.center();
                    let frame = ShapeFrame {
                        rotation_degrees: rotation,
                        ..ShapeFrame::still(kind)
                    };
                    if let Some(path) = frame.path(center, side) {
                        window.paint_path(path, ink);
                    }
                },
            )
            .size_full(),
        )
}

/// Paint a morphing M3E shape filling its parent box (centered via parent).
fn morph_shape(
    from: ShapeKind,
    to: ShapeKind,
    progress: f32,
    size: f32,
    rotation: f32,
    ink: Rgba,
) -> impl IntoElement {
    let t = progress.clamp(0.0, 1.0);
    div().w(px(size)).h(px(size)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let side = f32::from(bounds.size.width.min(bounds.size.height));
                let center = bounds.center();
                let frame = ShapeFrame {
                    rotation_degrees: rotation,
                    ..ShapeFrame::morph(from, to, t)
                };
                if let Some(path) = frame.path(center, side) {
                    window.paint_path(path, ink);
                }
            },
        )
        .size_full(),
    )
}

pub struct ModeSelectView {
    parent: WeakEntity<RootView>,
    entrance_id: &'static str,
    entrance_primed: bool,
    cursor_x: f32,
    cursor_y: f32,
    has_mouse_moved: bool,
    mouse_idle_secs: f32,
    rust_btn_pill: M3PillState,
    java_btn_pill: M3PillState,
    /// Status message for the Rust card after a click: (message, is_error).
    rust_note: Option<(String, bool)>,
    start_time: std::time::Instant,
    last_frame_time: std::time::Instant,
}

impl ModeSelectView {
    pub fn new(parent: WeakEntity<RootView>, _cx: &mut Context<Self>) -> Self {
        let uid = uuid::Uuid::new_v4();
        let entrance_id: &'static str =
            Box::leak(format!("mode-select-entrance-{}", uid).into_boxed_str());
        Self {
            parent,
            entrance_id,
            entrance_primed: false,
            cursor_x: 0.0,
            cursor_y: 0.0,
            has_mouse_moved: false,
            mouse_idle_secs: 10.0,
            rust_btn_pill: M3PillState::new(0.0),
            java_btn_pill: M3PillState::new(0.0),
            rust_note: None,
            start_time: std::time::Instant::now(),
            last_frame_time: std::time::Instant::now(),
        }
    }
}

impl Render for ModeSelectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_now = std::time::Instant::now();
        let dt = frame_now.duration_since(self.last_frame_time).as_secs_f32();
        self.last_frame_time = frame_now;

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();

        // Entrance spatial spring with overshoot.
        let spatial = Spring::new(Duration::from_millis(520)).with_damping(0.55);
        let p_raw = if !self.entrance_primed {
            let _ = spring(self.entrance_id, 0.0, spatial, window, cx);
            self.entrance_primed = true;
            0.0
        } else {
            spring(self.entrance_id, 1.0, spatial, window, cx)
        };
        let p = p_raw.clamp(0.0, 1.0);
        let slide_in = 34.0 * (1.0 - p_raw);

        // Hover derived from cursor x.
        if self.has_mouse_moved {
            self.mouse_idle_secs += dt;
        }
        let active = self.has_mouse_moved && self.mouse_idle_secs < 3.0;
        let rust_hovered = active && self.cursor_x < vp_w * 0.5;
        let java_hovered = active && self.cursor_x >= vp_w * 0.5;

        let hover_policy = Spring::new(Duration::from_millis(300)).with_damping(0.6);
        let rust_lift = spring(
            "m3-mode-rust-lift",
            if rust_hovered { 1.0 } else { 0.0 },
            hover_policy,
            window,
            cx,
        );
        let java_lift = spring(
            "m3-mode-java-lift",
            if java_hovered { 1.0 } else { 0.0 },
            hover_policy,
            window,
            cx,
        );

        let now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        let pills_unsettled = self.rust_btn_pill.tick(now_ms) || self.java_btn_pill.tick(now_ms);

        let settling = (rust_lift - if rust_hovered { 1.0 } else { 0.0 }).abs() > 0.002
            || (java_lift - if java_hovered { 1.0 } else { 0.0 }).abs() > 0.002
            || pills_unsettled
            || (p_raw - 1.0).abs() > 0.002;
        if settling {
            window.request_animation_frame();
            cx.notify();
        }

        // Background floating M3E shapes.
        let mut floating: Vec<AnyElement> = Vec::new();
        let bg_shapes: &[(ShapeKind, f32, f32, f32, f32)] = &[
            (ShapeKind::Bun, 0.06, 0.18, 170.0, -22.0),
            (ShapeKind::Flower, 0.14, 0.84, 200.0, 18.0),
            (ShapeKind::Cookie4Sided, 0.26, 0.12, 110.0, 32.0),
            (ShapeKind::Puffy, 0.38, 0.90, 150.0, -12.0),
            (ShapeKind::Clover4Leaf, 0.04, 0.58, 130.0, 44.0),
            (ShapeKind::SoftBurst, 0.22, 0.48, 76.0, -36.0),
            (ShapeKind::Cookie6Sided, 0.56, 0.16, 130.0, -16.0),
            (ShapeKind::Clover8Leaf, 0.70, 0.80, 180.0, 24.0),
            (ShapeKind::SoftBurst, 0.84, 0.14, 130.0, -30.0),
            (ShapeKind::Flower, 0.95, 0.60, 160.0, 14.0),
            (ShapeKind::Ghostish, 0.76, 0.44, 92.0, -18.0),
            (ShapeKind::Bun, 0.62, 0.92, 140.0, 22.0),
            (ShapeKind::Diamond, 0.44, 0.66, 70.0, 22.0),
            (ShapeKind::Sunny, 0.90, 0.90, 110.0, -34.0),
        ];
        for &(kind, xf, yf, size, rot) in bg_shapes {
            let is_left = xf < 0.5;
            let lift = if is_left { rust_lift } else { java_lift }.clamp(0.0, 1.0);
            let other_lift = if is_left { java_lift } else { rust_lift }.clamp(0.0, 1.0);

            let base = rgba_hex(0xFFFFFF, 0.05);
            let tint = if is_left {
                rgba_hex(0xFF8A7A, 0.12)
            } else {
                rgba_hex(0x7AA2FF, 0.12)
            };
            let mut ink = lerp_rgba(base, tint, lift * 0.9);
            ink.a *= 1.0 - 0.4 * other_lift;

            let dir = if is_left { 1.0 } else { -1.0 };
            let x = vp_w * xf + 14.0 * lift * dir;
            let y = vp_h * yf - 10.0 * lift;
            let eff_size = size * (1.0 + 0.06 * lift);
            let eff_rot = rot + 12.0 * lift * dir;

            floating.push(floating_shape(kind, x, y, eff_size, eff_rot, ink).into_any_element());
        }

        // Rust palette (M3 dark red tonal).
        let rust_card_base = rgba_hex(0x241311, 1.0);
        let rust_card_hover = rgba_hex(0x2F1916, 1.0);
        let rust_card_bg = lerp_rgba(rust_card_base, rust_card_hover, rust_lift.clamp(0.0, 1.0));

        let rust_hero_ink = rgba_hex(0x7A261E, 1.0); // primary_container deep red
        let rust_logo_bg = rgba_hex(0xFFB4A8, 1.0); // primary light pastel red
        let rust_logo_ring = rgba_hex(0xFFDAD6, 0.85);
        let rust_title = rgba_hex(0xF5DDDA, 1.0);
        let rust_body = rgba_hex(0xDCC1BD, 0.92);
        let _rust_chip_bg = rgba_hex(0x5D3F3B, 1.0);
        let _rust_chip_fg = rgba_hex(0xFFDAD6, 1.0);
        let _rust_btn_bg = rgba_hex(0xFFB4A8, 1.0);
        let _rust_btn_fg = rgba_hex(0x690005, 1.0);

        // Java palette (M3 dark blue tonal).
        let java_card_base = rgba_hex(0x14192A, 1.0);
        let java_card_hover = rgba_hex(0x1C2238, 1.0);
        let java_card_bg = lerp_rgba(java_card_base, java_card_hover, java_lift.clamp(0.0, 1.0));

        let java_hero_ink = rgba_hex(0x28418F, 1.0); // primary_container deep blue
        let java_logo_bg = rgba_hex(0xB4C5FF, 1.0); // primary light pastel blue
        let java_logo_ring = rgba_hex(0xD9E2FF, 0.85);
        let java_title = rgba_hex(0xDEE1F9, 1.0);
        let java_body = rgba_hex(0xC2C6DC, 0.92);
        let _java_chip_bg = rgba_hex(0x2F4067, 1.0);
        let _java_chip_fg = rgba_hex(0xD9E2FF, 1.0);
        let _java_btn_bg = rgba_hex(0xB4C5FF, 1.0);
        let _java_btn_fg = rgba_hex(0x002A78, 1.0);

        // Hero morph sizes/rotations.
        let rust_hero_size = 190.0 + 16.0 * rust_lift;
        let java_hero_size = 190.0 + 16.0 * java_lift;
        let rust_hero_rot = -8.0 + 16.0 * rust_lift;
        let java_hero_rot = 8.0 - 16.0 * java_lift;

        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgba_hex(0x09090C, 1.0))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                let x: f32 = ev.position.x.into();
                let y: f32 = ev.position.y.into();
                this.cursor_x = x;
                this.cursor_y = y;
                this.has_mouse_moved = true;
                this.mouse_idle_secs = 0.0;
                cx.notify();
            }))
            // 0. Full-screen tint washes that follow the hovered side
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba_hex(
                        0x3A0E0A,
                        (0.42 * rust_lift.clamp(0.0, 1.0)).max(0.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba_hex(
                        0x0A1A4A,
                        (0.42 * java_lift.clamp(0.0, 1.0)).max(0.0),
                    )),
            )
            // 1. Floating background M3E shapes
            .child(div().absolute().inset_0().children(floating))
            // 2. Top bar
            .child(
                div()
                    .absolute()
                    .top(px(22.0))
                    .left(px(26.0))
                    .right(px(26.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(floating_shape(
                                ShapeKind::Sunny,
                                20.0,
                                20.0,
                                40.0,
                                -10.0,
                                rgba_hex(0xCAC4D0, 0.9),
                            ))
                            .child(
                                div()
                                    .px(px(18.0))
                                    .py(px(9.0))
                                    .rounded_full()
                                    .bg(rgba_hex(0x1A1B20, 0.94))
                                    .border_1()
                                    .border_color(rgba_hex(0xFFFFFF, 0.08))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(rgba_hex(0xE6E0E9, 1.0))
                                            .child("FolaMC · Select Engine"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(8.0))
                            .rounded_full()
                            .bg(rgba_hex(0x1A1B20, 0.94))
                            .border_1()
                            .border_color(rgba_hex(0xFFFFFF, 0.08))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgba_hex(0xCAC4D0, 0.95))
                                    .child("Choose your runtime"),
                            ),
                    ),
            )
            // 3. Main split cards
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .pt(px(58.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(36.0))
                    // ================= RUST CARD =================
                    .child(
                        div()
                            .w(px(400.0))
                            .h(px(520.0))
                            .mt(px(-slide_in - 14.0 * rust_lift))
                            .opacity(p)
                            .rounded(px(32.0))
                            .bg(rust_card_bg)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(14.0))
                            .p(px(28.0))
                            // Hero stack: shape behind, logo circle centered on top
                            .child(
                                div()
                                    .relative()
                                    .w(px(210.0))
                                    .h(px(210.0))
                                    // Shape layer
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(morph_shape(
                                                ShapeKind::Cookie12Sided,
                                                ShapeKind::Cookie9Sided,
                                                rust_lift,
                                                rust_hero_size,
                                                rust_hero_rot,
                                                rust_hero_ink,
                                            )),
                                    )
                                    // Logo socket layer — centered absolutely (stacks!)
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .w(px(116.0))
                                                    .h(px(116.0))
                                                    .rounded_full()
                                                    .bg(rust_logo_bg)
                                                    .border_2()
                                                    .border_color(rust_logo_ring)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(engine_icon(Engine::Rust, 78.0)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(27.0))
                                    .text_color(rust_title)
                                    .child("Rust Engine"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(rust_body)
                                    .text_center()
                                    .child("High-performance native Rust runtime. Instant startup, low memory footprint, Vulkan/wgpu rendering."),
                            )
                            .child(
                                div().mt(px(8.0)).child(m3_pill(
                                    "mode-btn-rust",
                                    &mut self.rust_btn_pill,
                                    |v: &mut ModeSelectView| &mut v.rust_btn_pill,
                                    M3PillVariant::Filled {
                                        bg: 0xFFB4A8,
                                        fg: 0x690005,
                                    },
                                    Some(204.0),
                                    52.0,
                                    now_ms,
                                    div()
                                        .text_size(px(14.5))
                                        .text_color(m3_rgba_hex(0x690005, 1.0))
                                        .child("Choose Rust"),
                                    |this, _window, cx| {
                                        if let Ok(mut s) = data::load_settings() {
                                            s.engine = Some("rust".into());
                                            let _ = data::save_settings(&s);
                                        }
                                        let _ = data::set_enginepage_selected(true);
                                        tracing::info!("Engine selected: Rust");
                                        // The Rust engine is its own project now
                                        // — this repo is the launcher only.
                                        // Choosing the mode just persists it.
                                        this.rust_note = Some((
                                            "Rust mode saved — the engine ships as a separate project."
                                                .into(),
                                            false,
                                        ));
                                        cx.notify();
                                    },
                                    cx,
                                )),
                            )
                            // Engine status: what this card does now.
                            .child({
                                let (text, color) = if let Some((msg, is_error)) = &self.rust_note {
                                    let color = if *is_error {
                                        m3_rgba_hex(0xFFB4A8, 1.0)
                                    } else {
                                        rust_title
                                    };
                                    (msg.clone(), color)
                                } else {
                                    (
                                        "The Rust engine ships as a separate project — the launcher stores this choice."
                                            .to_string(),
                                        rust_body,
                                    )
                                };
                                div()
                                    .mt(px(8.0))
                                    .text_size(px(12.0))
                                    .text_color(color)
                                    .text_center()
                                    .child(text)
                            }),
                    )
                    // ================= JAVA CARD =================
                    .child(
                        div()
                            .w(px(400.0))
                            .h(px(520.0))
                            .mt(px(-slide_in - 14.0 * java_lift))
                            .opacity(p)
                            .rounded(px(32.0))
                            .bg(java_card_bg)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(14.0))
                            .p(px(28.0))
                            .child(
                                div()
                                    .relative()
                                    .w(px(210.0))
                                    .h(px(210.0))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(morph_shape(
                                                ShapeKind::Cookie12Sided,
                                                ShapeKind::Cookie9Sided,
                                                java_lift,
                                                java_hero_size,
                                                java_hero_rot,
                                                java_hero_ink,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .w(px(116.0))
                                                    .h(px(116.0))
                                                    .rounded_full()
                                                    .bg(java_logo_bg)
                                                    .border_2()
                                                    .border_color(java_logo_ring)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(engine_icon(Engine::Java, 78.0)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(27.0))
                                    .text_color(java_title)
                                    .child("Java Engine"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(java_body)
                                    .text_center()
                                    .child("Official Minecraft: Java Edition runtime. Full compatibility with vanilla, Fabric, Forge, and mods."),
                            )
                            .child(
                                div().mt(px(8.0)).child(m3_pill(
                                    "mode-btn-java",
                                    &mut self.java_btn_pill,
                                    |v: &mut ModeSelectView| &mut v.java_btn_pill,
                                    M3PillVariant::Filled {
                                        bg: 0xB4C5FF,
                                        fg: 0x002A78,
                                    },
                                    Some(204.0),
                                    52.0,
                                    now_ms,
                                    div()
                                        .text_size(px(14.5))
                                        .text_color(m3_rgba_hex(0x002A78, 1.0))
                                        .child("Choose Java"),
                                    |this, _window, cx| {
                                        if let Ok(mut s) = data::load_settings() {
                                            s.engine = Some("java".into());
                                            let _ = data::save_settings(&s);
                                        }
                                        let _ = data::set_enginepage_selected(true);
                                        tracing::info!("Engine selected: Java");
                                        if let Some(parent) = this.parent.upgrade() {
                                            parent.update(cx, |root, cx| {
                                                root.open_java_client(cx);
                                            });
                                        }
                                    },
                                    cx,
                                )),
                            ),
                    ),
            )
    }
}
