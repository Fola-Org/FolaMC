//! Material 3 Expressive pill helpers.
//!
//! `m3_pill` delegates to `gpui_kit_material`'s `MaterialButton`, which owns
//! the real Material 3 interaction system:
//! - pointer-origin ripple (starts at the press point, grows ~0.5 s and
//!   fades out ~0.4 s after release)
//! - hover 8% / focus & press 10% state layers in the content color
//! - focus ring and M3 Expressive pressed-shape morph on a pill.

use gpui_kit::*;
use gpui_kit_material::prelude::{material_button, ButtonVariant};

pub fn rgba_hex(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    rgba((hex << 8) | a)
}

/// Kept for view-struct compatibility. Timing/state is owned by
/// `MaterialButton` now, so ticking always reports settled.
#[derive(Clone, Copy, Debug)]
pub struct M3PillState;

impl M3PillState {
    pub fn new(_now_ms: f64) -> Self {
        Self
    }

    pub fn tick(&mut self, _now_ms: f64) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // Outlined/Tonal kept for future screens
pub enum M3PillVariant {
    Filled { bg: u32, fg: u32 },
    Outlined { bg: u32, border: u32, fg: u32 },
    Tonal { bg: u32, fg: u32 },
    Text { fg: u32 },
}

/// Renders a pill through `MaterialButton` so the ripple expands from the
/// mouse pointer and fills the pill, and the state layer lights the pill on
/// hover/press, using `gpui_kit_material`'s M3 Expressive implementation.
pub fn m3_pill<T: 'static>(
    id: &'static str,
    _state: &mut M3PillState,
    _state_getter: impl Fn(&mut T) -> &mut M3PillState + Clone + 'static,
    variant: M3PillVariant,
    width: Option<f32>,
    height: f32,
    _now_ms: f64,
    content: impl IntoElement,
    on_click: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) -> AnyElement {
    let (bv, bg, border, fg) = match variant {
        M3PillVariant::Filled { bg, fg } => (ButtonVariant::Filled, Some(bg), None, fg),
        M3PillVariant::Outlined { bg, border, fg } => {
            (ButtonVariant::Outlined, Some(bg), Some(border), fg)
        }
        M3PillVariant::Tonal { bg, fg } => (ButtonVariant::Tonal, Some(bg), None, fg),
        M3PillVariant::Text { fg } => (ButtonVariant::Text, None, None, fg),
    };

    let mut btn = material_button(id, bv).child(content);

    if let Some(bg) = bg {
        let alpha = if matches!(variant, M3PillVariant::Outlined { .. }) && bg == 0x000000 {
            0.0
        } else {
            1.0
        };
        btn = btn.bg(rgba_hex(bg, alpha));
    }
    if let Some(border) = border {
        btn = btn.border_1().border_color(rgba_hex(border, 0.55));
    }
    btn = btn.text_color(rgba_hex(fg, 0.92));

    if let Some(w) = width {
        btn = btn.w(px(w));
    }
    btn = btn.h(px(height));

    btn = btn.on_click(cx.listener(
        move |this: &mut T, _: &ClickEvent, window: &mut Window, cx: &mut Context<T>| {
            on_click(this, window, cx);
        },
    ));

    btn.into_any_element()
}
