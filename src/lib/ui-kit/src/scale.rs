//! The launcher's UI scale — the one number Compact UI moves.
//!
//! Everything the launcher measures in rems follows the window's rem size,
//! which the Material theme sets from this scale. Everything it measures in
//! design pixels goes through [`sx`], so a compact launcher shrinks as one
//! piece: text and the boxes it sits in by the same amount.
//!
//! The scale is per thread: the UI thread reads what the UI thread wrote.

use std::cell::Cell;

thread_local! {
    // Thousandths, so a read is exact between frames.
    static SCALE: Cell<u32> = const { Cell::new(1000) };
}

/// Compact UI's smallest and largest size, in percent.
pub const COMPACT_MIN_PERCENT: u32 = 25;
pub const COMPACT_MAX_PERCENT: u32 = 200;
/// The size Compact UI starts at.
pub const COMPACT_DEFAULT_PERCENT: u32 = 75;

/// The UI scale: 1.0 unless Compact UI is on.
pub fn ui_scale() -> f32 {
    SCALE.with(|scale| scale.get() as f32 / 1000.0)
}

/// Move the UI scale. A theme step carries it to the window's rem size.
pub fn set_ui_scale(scale: f32) {
    // A scale that is not a number would make a launcher of no size at
    // all; it reads as the plain one.
    let scale = if scale.is_finite() { scale.clamp(0.1, 4.0) } else { 1.0 };
    SCALE.with(|stored| stored.set((scale * 1000.0).round() as u32));
}

/// A length in design pixels, scaled with the UI.
pub fn sx(design_px: f32) -> gpui_kit::Pixels {
    gpui_kit::px(design_px * ui_scale())
}

/// The scale a size in percent means: the chosen percent when Compact UI
/// is on, the plain launcher (1.0) when it is off. Sizes outside the
/// slider's range read as the nearest end of it.
pub fn compact_scale(compact: bool, percent: u32) -> f32 {
    if !compact {
        return 1.0;
    }
    percent.clamp(COMPACT_MIN_PERCENT, COMPACT_MAX_PERCENT) as f32 / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn compact_ui_scales_by_its_size_and_off_is_the_plain_launcher() {
        assert_eq!(compact_scale(true, COMPACT_DEFAULT_PERCENT), 0.75);
        assert_eq!(compact_scale(true, 200), 2.0);
        assert_eq!(compact_scale(false, 25), 1.0);
        // Outside the slider's range: the nearest end.
        assert_eq!(compact_scale(true, 0), 0.25);
        assert_eq!(compact_scale(true, 500), 2.0);
    }

    #[test]
    fn design_pixels_follow_the_scale() {
        let before = ui_scale();
        set_ui_scale(0.75);
        assert_eq!(sx(52.0), px(39.0));
        assert_eq!(sx(148.0), px(111.0));
        set_ui_scale(1.0);
        assert_eq!(sx(52.0), px(52.0));
        // An impossible scale still makes a usable launcher.
        set_ui_scale(f32::NAN);
        assert_eq!(ui_scale(), 1.0);
        set_ui_scale(0.0);
        assert_eq!(ui_scale(), 0.1);
        set_ui_scale(before);
    }
}
