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

/// A pill's size on screen: `width` and `height` are design pixels, and
/// the UI's scale applies to both, so a pill shrinks with the card it
/// sits in — 480 × 52 on the design is 360 × 39 at three quarters.
pub(crate) fn pill_size(width: f32, height: f32) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    (crate::scale::sx(width), crate::scale::sx(height))
}

/// Renders a pill through `MaterialButton` so the ripple expands from the
/// mouse pointer and fills the pill, and the state layer lights the pill on
/// hover/press, using `gpui_kit_material`'s M3 Expressive implementation.
///
/// `width` and `height` are design pixels; the UI's scale applies to them
/// ([`pill_size`]).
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

    let (scaled_width, scaled_height) = pill_size(width.unwrap_or(0.0), height);
    if width.is_some() {
        btn = btn.w(scaled_width);
    }
    btn = btn.h(scaled_height);

    btn = btn.on_click(cx.listener(
        move |this: &mut T, _: &ClickEvent, window: &mut Window, cx: &mut Context<T>| {
            on_click(this, window, cx);
        },
    ));

    btn.into_any_element()
}

#[cfg(test)]
mod tests {
    // Explicit imports, no glob: under `gpui_kit::*` GPUI's `test`
    // attribute macro shadows the built-in one.
    use super::pill_size;
    use gpui_kit::px;

    #[test]
    fn a_pill_follows_the_ui_scale() {
        let before = crate::scale::ui_scale();
        crate::scale::set_ui_scale(0.75);
        assert_eq!(pill_size(480.0, 52.0), (px(360.0), px(39.0)));
        crate::scale::set_ui_scale(1.0);
        assert_eq!(pill_size(480.0, 52.0), (px(480.0), px(52.0)));
        crate::scale::set_ui_scale(before);
    }
}
