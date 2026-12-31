//! Pages that take the whole window over from the launcher.
//!
//! The Settings page set the rule, and the Update page follows it: while
//! the page is coming in or is up, the launcher beneath it is **unmounted**.
//! Covered is not enough — anything left mounted behind an overlay still
//! takes clicks and scrolls (the "Create instance was still clickable inside
//! Settings" bug). Once Back is pressed the launcher mounts again under the
//! page, so the page slides off the launcher itself and not off a blank
//! surface; the frame takes every click until the page has gone. A page
//! slides in from the right on the emphasized spatial spring as it
//! opens and back out as it closes. A Discover project is not one of these
//! any more: it is a popup that travels out of its Install button, over the
//! launcher (`modpage`).
//!
//! [`PageMotion`] holds where one page is on that way; [`back_arrow`] and
//! [`frame`] give the pages one look: the top row with its back arrow, the
//! body under it, on the page's own surface.

use super::*;
use crate::scale::sx;

/// Where a page is on its way in or out.
#[derive(Debug, Default)]
pub(super) struct PageMotion {
    /// The page is mounted: on its way in, up, or on its way out.
    pub open: bool,
    /// Back was pressed: the page is on its way out, and unmounts once
    /// the spring settles (see [`PageMotion::tick`]).
    pub closing: bool,
    /// The back arrow is held down: its state layer shows.
    pub back_pressed: bool,
    slide: Option<M3Motion>,
}

impl PageMotion {
    /// Mount the page and start its way in.
    pub(super) fn show(&mut self, now_ms: f64) {
        self.open = true;
        self.closing = false;
        self.back_pressed = false;
        let mut slide = M3Motion::spatial(0.0, now_ms);
        slide.set_target(1.0, now_ms);
        self.slide = Some(slide);
    }

    /// Start the page's way out. The motion tick unmounts it when the
    /// spring settles.
    pub(super) fn hide(&mut self, now_ms: f64) {
        if !self.open {
            return;
        }
        self.closing = true;
        if let Some(slide) = self.slide.as_mut() {
            slide.set_target(0.0, now_ms);
        }
    }

    /// Sample the page's slide, and unmount a page whose exit has played.
    /// True while the page moves or just left — the caller keeps frames
    /// coming, which is what mounts the launcher again.
    pub(super) fn tick(&mut self, now_ms: f64) -> bool {
        if !self.open {
            return false;
        }
        let Some(slide) = self.slide.as_mut() else {
            return false;
        };
        let _ = slide.sample(now_ms);
        if self.closing && slide.is_settled() {
            self.open = false;
            self.closing = false;
            return true;
        }
        !slide.is_settled()
    }

    /// Where the page is: 0 outside the window, 1 in place.
    pub(super) fn at(&mut self, now_ms: f64) -> f32 {
        self.slide.as_mut().map_or(1.0, |slide| slide.sample(now_ms)).clamp(0.0, 1.0)
    }
}

/// The page's back arrow, as on the Settings page: a round state layer
/// lights up while the button is held, and the page leaves on release.
/// `page` is the page's own motion on the view — the held state is kept
/// there, so the arrow re-renders with its page.
pub(super) fn back_arrow(
    id: &'static str,
    label: &'static str,
    held: bool,
    page: fn(&mut JavaClientView) -> &mut PageMotion,
    on_back: fn(&mut JavaClientView, &mut Context<JavaClientView>),
    cx: &mut Context<JavaClientView>,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{id}-press")))
        .rounded_full()
        .when(held, |el| el.bg(color(ColorRole::ON_SURFACE).opacity(0.10)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                page(this).back_pressed = true;
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                page(this).back_pressed = false;
                cx.notify();
            }),
        )
        .child(
            IconButton::new(id, button_icon("arrow_back"), label)
                .button_size(ButtonSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| on_back(this, cx))),
        )
}

/// A page's frame: its top row and body on the page's own surface, sliding
/// in from the right and back out (`at` is [`PageMotion::at`]).
///
/// The frame takes every click and scroll that lands on it: on its way out
/// the launcher is already mounted underneath, and nothing of it may be
/// pressed or scrolled through the page while the page is still on screen.
pub(super) fn frame(
    at: f32,
    top: impl IntoElement,
    body: impl IntoElement,
) -> AnyElement {
    div()
        .size_full()
        .relative()
        .child(
            div()
                .size_full()
                .bg(color(ColorRole::SURFACE))
                .flex()
                .flex_col()
                .child(top)
                .child(body),
        )
    .absolute()
    .inset_0()
    .occlude()
    // Shared axis: the page slides in from the right and fades up as it
    // opens, and slides back out to the right as it closes — the same
    // spring drives `at` both ways.
    .opacity(at)
    .ml(sx(40.0 * (1.0 - at)))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::PageMotion;

    /// A page comes in on its spring, goes back out on the same one, and
    /// leaves the tree only once its exit has played.
    #[test]
    fn a_page_slides_in_and_leaves_after_its_exit() {
        let mut page = PageMotion::default();
        assert!(!page.open && !page.tick(0.0), "nothing is mounted");

        page.show(1_000.0);
        assert!(page.open && !page.closing);
        assert!(page.at(1_000.0) < 0.01, "it starts outside the window");
        assert!(page.tick(1_016.0), "it is on its way in");
        let later = page.at(2_500.0);
        assert!((later - 1.0).abs() < 0.01, "it rests in place: {later}");
        assert!(!page.tick(2_500.0), "a page at rest asks for no frame");

        page.hide(3_000.0);
        assert!(page.open && page.closing, "on its way out it is still mounted");
        assert!(page.tick(3_016.0));
        assert!(page.at(5_000.0) < 0.01, "it is outside the window again");
        // The exit has played: it leaves the tree and says so once.
        assert!(page.tick(5_000.0));
        assert!(!page.open && !page.closing);
        assert!(!page.tick(5_016.0));

        // Closing a page that is not up does nothing.
        page.hide(6_000.0);
        assert!(!page.open);
    }

    /// A page closed while it is still coming in turns around and leaves
    /// the same way.
    #[test]
    fn a_page_closed_on_its_way_in_turns_around() {
        let mut page = PageMotion::default();
        page.show(0.0);
        page.hide(40.0);
        assert!(page.open && page.closing);
        assert!(page.tick(10_000.0), "it left");
        assert!(!page.open);
    }

    /// Opening a page again replays its entrance from the start, whatever
    /// it was doing before.
    #[test]
    fn a_page_reopened_starts_over() {
        let mut page = PageMotion::default();
        page.show(0.0);
        page.hide(100.0);
        page.show(120.0);
        assert!(page.open && !page.closing);
        assert!(page.at(120.0) < 0.01);
        assert!((page.at(2_000.0) - 1.0).abs() < 0.01);
    }
}
