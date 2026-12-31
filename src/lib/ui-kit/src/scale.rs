//! The launcher's UI scale — the one number Compact UI moves.
//!
//! Everything the launcher measures in rems follows the window's rem size,
//! which the Material theme sets from this scale. Everything it measures in
//! design pixels goes through [`sx`], so a compact launcher shrinks as one
//! piece: text and the boxes it sits in by the same amount.
//!
//! The scale is per thread: the UI thread reads what the UI thread wrote.
//!
//! A second, much shorter-lived scale rides on top of it: the **travel
//! scale**. A popup a travelling window carries (a dialog growing out of its
//! button) is built and laid out smaller than it rests, so the window never
//! shows a cut-off corner of it. [`with_travel_scale`] sets it for exactly
//! the build of such a popup, [`sx`] multiplies by it, and a launcher that
//! carries nothing reads 1.0.

use std::cell::Cell;

thread_local! {
    // Thousandths, so a read is exact between frames.
    static SCALE: Cell<u32> = const { Cell::new(1000) };
    static TRAVEL_SCALE: Cell<u32> = const { Cell::new(1000) };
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

/// The travel scale: how big a travelling window's popup is drawn against
/// the launcher, 1.0 while no travel is being drawn. Set it with
/// [`with_travel_scale`], never without.
pub fn travel_scale() -> f32 {
    TRAVEL_SCALE.with(|scale| scale.get() as f32 / 1000.0)
}

/// Run `build` with the travel scale at `scale`: every [`sx`] it evaluates
/// is that much of the launcher's. The scale that was in force is back
/// afterwards, however `build` leaves — a panic unwinding through it
/// included — so a travel never leaks into the rest of a frame.
pub fn with_travel_scale<R>(scale: f32, build: impl FnOnce() -> R) -> R {
    let _previous = TravelScale::enter(scale);
    build()
}

/// Puts the previous travel scale back when it drops.
struct TravelScale(u32);

impl TravelScale {
    fn enter(scale: f32) -> Self {
        // A scale that is not a number, or none at all, would make a popup
        // of no size; it reads as the plain one.
        let scale = if scale.is_finite() { scale.clamp(0.05, 4.0) } else { 1.0 };
        TRAVEL_SCALE.with(|stored| Self(stored.replace((scale * 1000.0).round() as u32)))
    }
}

impl Drop for TravelScale {
    fn drop(&mut self) {
        TRAVEL_SCALE.with(|stored| stored.set(self.0));
    }
}

/// A length in design pixels, scaled with the UI — and with the travel of
/// the popup it is drawn for, while there is one.
pub fn sx(design_px: f32) -> gpui_kit::Pixels {
    gpui_kit::px(design_px * ui_scale() * travel_scale())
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

    /// A travelling window's popup is drawn at the travel's scale: its
    /// design pixels shrink with it, only while the scale is entered, and
    /// whatever way the build leaves.
    #[test]
    fn design_pixels_follow_the_travel_scale_while_it_is_entered() {
        let before = ui_scale();
        set_ui_scale(1.0);
        assert_eq!(travel_scale(), 1.0, "nothing is travelling");
        assert_eq!(sx(52.0), px(52.0));
        let (scale, length) = with_travel_scale(0.5, || (travel_scale(), sx(52.0)));
        assert_eq!((scale, length), (0.5, px(26.0)));
        assert_eq!(travel_scale(), 1.0, "the plain scale is back");
        assert_eq!(sx(52.0), px(52.0));
        // Nested: the inner scale wins inside, the outer one around it.
        let nested = with_travel_scale(0.25, || {
            let inner = with_travel_scale(2.0, || sx(52.0));
            (inner, sx(52.0))
        });
        assert_eq!(nested, (px(104.0), px(13.0)));
        // Compact UI and the travel multiply.
        set_ui_scale(0.5);
        assert_eq!(with_travel_scale(0.5, || sx(52.0)), px(13.0));
        set_ui_scale(1.0);
        // A scale that is not a number, or none at all, still makes a popup.
        assert_eq!(with_travel_scale(f32::NAN, || sx(52.0)), px(52.0));
        assert_eq!(with_travel_scale(0.0, travel_scale), 0.05, "never a popup of no size");
        // A build that panics leaves the plain scale behind it.
        let unwound = std::panic::catch_unwind(|| with_travel_scale(0.5, || -> () {
            panic!("a popup failed to build")
        }));
        assert!(unwound.is_err());
        assert_eq!(travel_scale(), 1.0, "the plain scale is back after a panic");
        set_ui_scale(before);
    }
}
