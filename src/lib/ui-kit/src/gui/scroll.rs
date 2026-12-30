//! The launcher's smooth-scroll panes.
//!
//! GPUI's native `overflow_y_scroll` applies every wheel notch as an
//! instant jump. This module wraps a scroll container (a plain div column
//! or a virtualized `uniform_list`) in a [`SmoothWheel`] element that
//! intercepts discrete wheel deltas in the CAPTURE phase (so the native
//! bubble-phase applier never jumps), accumulates them into a target
//! offset, and glides the pane toward it frame by frame — the fluent
//! scrolling every Material app has. Trackpad pixel deltas and
//! horizontal intents are left native (they are already smooth / not
//! ours), and `reduce motion` collapses the glide to the native jump.
//!
//! The interception composes with nested panes the way GPUI's own
//! `ScrollBounce` does: a capture-phase "claim" listener registered
//! before the children lets the innermost pane under the cursor win the
//! wheel (see [`SmoothScrollOwner`]), and a pane with nothing to scroll
//! never stops propagation, so outer panes keep scrolling (scroll
//! chaining).
//!
//! Usage:
//!
//! - Plain column lists: `smooth_scroll_list("my-list")` replaces
//!   `div().id("my-list").overflow_y_scroll()` — chain the same styles
//!   and children as before.
//! - Virtualized lists: `smooth_scroll_virtual("my-list", uniform_list(..))`
//!   tracks a keyed [`UniformListScrollHandle`] and wraps the list.
//!
//! Every pane also overlays the M3 scrollbar slider on its right edge — a
//! slim always-visible pill the user can grab and drag (see
//! [`m3_scrollbar``]). Dragging the thumb moves the handle directly; the
//! glide re-anchors on the next wheel notch (external moves cancel an
//! in-flight glide).

use crate::scale::sx;
use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode, ScrollbarStyles};
use gpui_kit::base::StyledExt as _;

use gpui_kit::*;
use gpui_kit_material::prelude::*;

// ─── The wheel claim: the innermost smooth pane owns the scroll ────────────

/// Which pane's wheel handler may act. Set in the CAPTURE phase by every
/// pane under the cursor — the innermost pane's claim lands last and
/// overwrites the outer ones, so only the pane the cursor is really on
/// stops propagation. Mirrors GPUI's own `ScrollBounce` claim protocol.
#[derive(Default)]
struct SmoothScrollOwner(Option<HitboxId>);

impl Global for SmoothScrollOwner {}

/// Where every smooth-scroll list was last left, by its id. A list that
/// unmounts — a page that takes the whole window over unmounts the
/// launcher, and mounts it again on the way back — comes back where it was
/// left instead of at its top: GPUI drops a list's scroll state with the
/// list, so its place is kept here.
#[derive(Default)]
struct ScrollMemory(std::collections::HashMap<ElementId, Point<Pixels>>);

impl Global for ScrollMemory {}


// ─── The glide animation ───────────────────────────────────────────────────

/// One pane's glide state, kept in element state keyed by the pane id.
#[derive(Default)]
struct WheelAnim {
    /// The offset the wheel deltas accumulate into (y, pixels, ≤ 0).
    target_y: f32,
    /// What the animation last wrote to the handle — a mismatch means
    /// something else moved the pane (scrollbar drag, programmatic
    /// scroll) and the glide must re-anchor.
    last_written_y: f32,
    /// A glide is in flight (animation frames are being requested).
    running: bool,
    /// Timestamp of the previous tick, for frame-rate independence.
    last_t: Option<Instant>,
}

/// The exponential approach's time constant (seconds): larger = floatier,
/// smaller = snappier. 45ms settles a notch in ~150ms — visibly smooth,
/// never laggy.
const SMOOTH_TAU: f32 = 0.045;

/// Remaining distance (px) under which the glide snaps to the target and
/// stops requesting frames.
const SETTLE_EPS: f32 = 0.5;

/// The scrollable extent (px): how far the handle can scroll down.
fn max_scroll_extent(handle: &dyn ScrollbarHandle) -> f32 {
    (handle.content_size().height - handle.viewport_bounds().size.height)
        .max(px(0.))
        .as_f32()
}

/// Advance one pane's glide by one frame: move the handle a fraction of
/// the way to `target_y` (exponentially, so the speed eases out), and ask
/// for the next frame while the glide is still in flight. Called from
/// [`SmoothWheel`]'s prepaint — once per repaint the pane gets.
fn step_glide(
    handle: &dyn ScrollbarHandle,
    anim: &Rc<RefCell<WheelAnim>>,
    window: &mut Window,
    cx: &App,
) {
    let mut anim = anim.borrow_mut();
    if !anim.running {
        return;
    }
    let now = Instant::now();
    let dt = anim
        .last_t
        .replace(now)
        .map(|t| now.duration_since(t).as_secs_f32())
        .unwrap_or(1.0 / 60.0)
        .max(0.0);
    let max = max_scroll_extent(handle);
    let current = handle.offset().y.as_f32();
    if (current - anim.last_written_y).abs() > SETTLE_EPS {
        // Someone else moved the pane (scrollbar drag, relayout): cancel
        // the glide and follow from wherever it now is.
        anim.target_y = current.clamp(-max, 0.0);
        anim.last_written_y = current;
        anim.running = false;
        return;
    }
    anim.target_y = anim.target_y.clamp(-max, 0.0);
    // `reduce motion` collapses the glide to an instant settle.
    let tau = if cx.reduce_motion() { 0.0 } else { SMOOTH_TAU };
    let approach = if tau <= 0.0 {
        1.0
    } else {
        1.0 - (-dt / tau).exp()
    };
    let next = current + (anim.target_y - current) * approach;
    let mut offset = handle.offset();
    if (anim.target_y - next).abs() <= SETTLE_EPS {
        offset.y = px(anim.target_y);
        handle.set_offset(offset);
        anim.last_written_y = anim.target_y;
        anim.running = false;
    } else {
        offset.y = px(next);
        handle.set_offset(offset);
        anim.last_written_y = next;
        window.request_animation_frame();
    }
}

// ─── SmoothWheel: the interception element ─────────────────────────────────

/// Everything [`SmoothWheel::paint`] needs after prepainting.
pub struct WheelPrepaint {
    anim: Rc<RefCell<WheelAnim>>,
    hitbox: Hitbox,
}

/// Wraps a scroll container (a tracked `overflow_y_scroll` div, or a
/// `uniform_list`) and takes over its wheel scrolling: discrete wheel
/// notches glide instead of jumping.
///
/// The wrapped child stays the layout owner — this element is
/// layout-transparent (`request_layout` delegates to the child) and only
/// adds a hitbox over the same bounds plus the wheel listeners.
pub struct SmoothWheel {
    id: ElementId,
    handle: Rc<dyn ScrollbarHandle>,
    child: AnyElement,
}

impl SmoothWheel {
    /// Wrap `child` (the scroll container tracked by `handle`).
    pub fn new(
        id: impl Into<ElementId>,
        handle: Rc<dyn ScrollbarHandle>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            handle,
            child: child.into_any_element(),
        }
    }
}

impl Element for SmoothWheel {
    type RequestLayoutState = ();
    type PrepaintState = WheelPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let anim: Rc<RefCell<WheelAnim>> = window.with_element_state(
            id.expect("SmoothWheel has an id"),
            |state: Option<Rc<RefCell<WheelAnim>>>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            },
        );
        // One glide step per repaint, while a glide is in flight.
        step_glide(self.handle.as_ref(), &anim, window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint(window, cx);
        });
        WheelPrepaint { anim, hitbox }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Before the children: claim the wheel whenever this pane is
        // under the cursor. Capture phase, registered first — an inner
        // pane's claim lands later in the dispatch order and overwrites
        // ours, so the innermost pane wins.
        {
            let hitbox = prepaint.hitbox.id;
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                    cx.default_global::<SmoothScrollOwner>().0 = Some(hitbox);
                }
            });
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx)
        });
        // After the children — so an inner pane's logic listener
        // registered during their paint runs before ours in the dispatch
        // order — the wheel interception itself. Capture phase: stopping
        // here keeps the native bubble-phase applier from jumping the
        // pane.
        {
            let hitbox = prepaint.hitbox.id;
            let anim = prepaint.anim.clone();
            let handle = self.handle.clone();
            let view = window.current_view();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                    return;
                }
                // Only the pane that claimed the wheel acts.
                if !cx
                    .try_global::<SmoothScrollOwner>()
                    .is_some_and(|owner| owner.0 == Some(hitbox))
                {
                    return;
                }
                // Trackpad pixel deltas are already smooth — leave them
                // to the native applier. Only discrete wheel notches
                // (Lines) glide.
                let ScrollDelta::Lines(delta) = event.delta else {
                    return;
                };
                // Horizontal intents are not ours either.
                if delta.y == 0.0 {
                    return;
                }
                // Nothing to scroll → don't block outer panes (chaining).
                if max_scroll_extent(handle.as_ref()) <= 0.0 {
                    return;
                }
                // This pane owns the wheel from here on.
                cx.stop_propagation();
                let notch = delta.y * window.line_height().as_f32();
                let mut anim = anim.borrow_mut();
                let current = handle.offset().y.as_f32();
                // Re-anchor on external moves / a settled previous glide.
                if !anim.running || (current - anim.last_written_y).abs() > SETTLE_EPS {
                    anim.target_y = current;
                }
                // Accumulate the notch into the target — the same math
                // the native applier runs (offset += delta), but into
                // the glide target instead of the offset itself.
                let max = max_scroll_extent(handle.as_ref());
                anim.target_y = (anim.target_y + notch).clamp(-max, 0.0);
                anim.running = true;
                drop(anim);
                // `request_animation_frame` is paint-only in this GPUI (it
                // reads the current view); notifying the view schedules the
                // redraw, and the glide's own prepaint keeps the frames
                // coming until it settles.
                cx.notify(view);
            });
        }
    }
}

// ─── The M3 scrollbar slider ────────────────────────────────────────────────

/// The scrollbar's M3 look: a slim always-visible pill in on-surface-variant
/// that grows on hover and turns primary while grabbed, an invisible track
/// (the user grabs the thumb, not a big bar).
fn m3_scrollbar_styles(styles: ScrollbarStyles) -> ScrollbarStyles {
    // Idle thumb: quiet — 55% on-surface-variant.
    let mut idle: Hsla = color(ColorRole::ON_SURFACE_VARIANT).into();
    idle.a = 0.55;
    // Hover: clearer — 80% on-surface.
    let mut hovered: Hsla = color(ColorRole::ON_SURFACE).into();
    hovered.a = 0.8;
    // Grabbed: primary, the M3 "active" state.
    let grabbed: Hsla = color(ColorRole::PRIMARY).into();
    styles
        .thumb(|thumb| {
            thumb
                .bg(idle)
                .width(sx(6.0))
                .inset(sx(3.0))
                .radius(sx(3.0))
                .min_length(sx(48.0))
        })
        .thumb_hover(|thumb| {
            thumb
                .bg(hovered)
                .width(sx(8.0))
                .inset(sx(2.0))
                .radius(sx(4.0))
        })
        .thumb_active(|thumb| {
            thumb
                .bg(grabbed)
                .width(sx(8.0))
                .inset(sx(2.0))
                .radius(sx(4.0))
        })
}

/// The pane's right-edge slider overlay: the draggable scrollbar thumb
/// over the full pane area (absolute, so it never affects layout).
/// `window.is_inspector_picking` hides it (same as GPUI's own scrollbars).
fn m3_scrollbar_overlay<H: ScrollbarHandle + Clone + 'static>(
    id: &ElementId,
    handle: &H,
    window: &mut Window,
    cx: &App,
) -> Option<Div> {
    if window.is_inspector_picking(cx) {
        return None;
    }
    Some(
        div().absolute().inset_0().child(
            Scrollbar::new(handle)
                .id((id.clone(), "scrollbar"))
                .axis(ScrollbarAxis::Vertical)
                .viewport_from_layout()
                .mode(ScrollbarMode::Always)
                .styles(m3_scrollbar_styles),
        ),
    )
}

// ─── Plain column lists: smooth_scroll_list ────────────────────────────────

/// A smooth-scrolling column list — the drop-in replacement for
/// `div().id(..).overflow_y_scroll()` chains.
///
/// Chain the same styles and children as the old scroll container: they
/// land on the scrolling content, while the outer layout-critical ones
/// (size, min/max, flex, align) are copied onto the pane wrapper — the
/// same split GPUI's own `Scrollable` performs.
#[derive(IntoElement)]
pub struct SmoothScrollList {
    id: ElementId,
    element: Div,
}

/// Wrap a column of rows in the smooth-scroll pane. `id` replaces the old
/// `div().id(..)` id (it keys the scroll position and the glide state).
pub fn smooth_scroll_list(id: impl Into<ElementId>) -> SmoothScrollList {
    SmoothScrollList {
        id: id.into(),
        element: div(),
    }
}

impl Styled for SmoothScrollList {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl ParentElement for SmoothScrollList {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements)
    }
}

impl RenderOnce for SmoothScrollList {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The state is made once per mount: a list that comes back after it
        // was unmounted starts where it was left (see `ScrollMemory`).
        let key = self.id.clone();
        let handle = window
            .use_keyed_state(self.id.clone(), cx, move |_, cx| {
                let handle = ScrollHandle::default();
                if let Some(left) = cx
                    .try_global::<ScrollMemory>()
                    .and_then(|memory| memory.0.get(&key).copied())
                {
                    handle.set_offset(left);
                }
                handle
            })
            .read(cx)
            .clone();
        // Where the list is at this frame is where it will be put back.
        cx.default_global::<ScrollMemory>()
            .0
            .insert(self.id.clone(), handle.offset());

        // The caller's outer layout styles move onto the pane wrapper
        // (computed BEFORE the content overrides below are applied).
        let root_style = root_style_from(&mut self.element);

        // The caller's element becomes the scrolling CONTENT: it grows
        // with its children and never caps them (a max height here would
        // hide the overflow and kill the scrolling). The content is
        // explicitly full-width — the caller's own `w_full` moved onto the
        // pane wrapper above, and without this the auto-width content
        // shrink-wraps to its widest child (the group banners and every
        // other full-width row stopped short of the window's right edge).
        let mut content = self
            .element
            .id((self.id.clone(), "content"))
            .flex_none()
            .w_full()
            .h_auto()
            .min_h_full();
        content.style().max_size.height = None;

        // The scroll AREA: the tracked container the wheel glides.
        let area = div()
            .id((self.id.clone(), "area"))
            .size_full()
            .flex()
            .flex_col()
            .track_scroll(&handle)
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .child(SmoothWheel::new(
                (self.id.clone(), "wheel"),
                Rc::new(handle.clone()),
                content,
            ));

        // The wrapper: the caller's outer layout lives here, the scrolled
        // axis clipped so the pane can shrink inside flex parents. The
        // right-edge slider overlays it.
        let pane_id = self.id.clone();
        let mut root = div()
            .id(self.id)
            .size_full()
            .refine_style(&root_style)
            .relative()
            .flex()
            .flex_col()
            .child(area);
        if let Some(slider) = m3_scrollbar_overlay(&pane_id, &handle, window, cx) {
            root = root.child(slider);
        }
        root
    }
}

// ─── Virtualized lists: smooth_scroll_virtual ──────────────────────────────

/// A smooth-scrolling `uniform_list` pane — the Discover card list shape.
///
/// The caller builds the `uniform_list` (id, rows, render closure) and
/// hands it over; this wrapper keys a [`UniformListScrollHandle`] for it
/// (so the scroll position survives repaints) and glides the wheel.
/// Styles chained here land on the pane wrapper.
#[derive(IntoElement)]
pub struct SmoothVirtualList {
    id: ElementId,
    list: UniformList,
    style: StyleRefinement,
}

/// Wrap a `uniform_list` in the smooth-scroll pane.
pub fn smooth_scroll_virtual(id: impl Into<ElementId>, list: UniformList) -> SmoothVirtualList {
    SmoothVirtualList {
        id: id.into(),
        list,
        style: StyleRefinement::default(),
    }
}

impl Styled for SmoothVirtualList {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SmoothVirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The keyed handle: one per pane id, stable across repaints, so
        // the glide and the wheel listeners drive the same list.
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();

        // The list is its own scroll container — it just needs tracking
        // (so the glide can drive it) and to fill the pane wrapper.
        let list = self.list.track_scroll(&handle).flex_1().min_h_0();

        // The pane wrapper + the right-edge slider overlay.
        let mut root = div()
            .id(self.id.clone())
            .refine_style(&self.style)
            .relative()
            .flex()
            .flex_col()
            .child(SmoothWheel::new(
                (self.id.clone(), "wheel"),
                Rc::new(handle.clone()),
                list,
            ));
        if let Some(slider) = m3_scrollbar_overlay(&self.id, &handle, window, cx) {
            root = root.child(slider);
        }
        root
    }
}

// ─── Shared helpers ─────────────────────────────────────────────────────────

/// The layout-critical styles moved from the scrolling content onto the
/// pane wrapper: size, min/max size, flex participation and self
/// alignment, plus the scrolled axis clipped (an unclipped wrapper would
/// push its siblings instead of scrolling — a flex item only drops its
/// content-based minimum when its own overflow is not visible).
/// Mirrors GPUI's `Scrollable::root_style_from`.
fn root_style_from<E: Styled>(element: &mut E) -> StyleRefinement {
    let style = element.style();
    StyleRefinement {
        size: style.size.clone(),
        min_size: style.min_size.clone(),
        max_size: style.max_size.clone(),
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        flex_basis: style.flex_basis,
        align_self: style.align_self,
        overflow: PointRefinement {
            x: None,
            y: Some(Overflow::Hidden),
        },
        ..Default::default()
    }
}

// ─── Tests: the glide, driven by the kit's headless UI harness ─────────────

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` — the kit's test macro would shadow the
    // built-in #[test] when imported wholesale (see skin3d.rs).
    use super::smooth_scroll_list;
    use crate::scale::sx;
    use gpui_kit::base::TestSupportExt as _;
    use gpui_kit::test::{TestEventExt, TestWindowExt};
    use gpui_kit::InputEvent as _;
    use gpui_kit::{
        AnyWindowHandle, App, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
        ParentElement, Pixels, Point, Render, ScrollDelta, SharedString,
        Styled, TestAppContext, Window, WindowBounds, WindowOptions,
        div, point, px, size,
    };
    use std::ops::Range;

    /// A view whose whole body is one smooth-scroll list of tall rows.
    struct TallList {
        rows: usize,
        /// False: the list is not in the tree this frame.
        shown: bool,
    }

    impl Render for TallList {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            if !self.shown {
                return div().into_any_element();
            }
            smooth_scroll_list("test-scroll")
                .size_full()
                .flex()
                .flex_col()
                .children((0..self.rows).map(|i| {
                    div()
                        .id(SharedString::from(format!("row-{i}")))
                        .h(sx(40.0))
                        .w_full()
                        .flex_none()
                        // Register the row for the harness's queries.
                        .test_support()
                }))
                .into_any_element()
        }
    }

    fn open_tall_list(cx: &mut TestAppContext, rows: usize) -> (AnyWindowHandle, Entity<TallList>) {
        let bounds = Bounds {
            origin: Point::default(),
            size: size(sx(400.0), sx(300.0)),
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            let list = cx.new(|_| TallList { rows, shown: true });
            let (window, _) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |_, _| list.clone(),
            )
            .expect("open test window");
            (window, list)
        })
    }

    /// The first row's top edge in window coordinates after a fresh frame.
    fn first_row_top(window: &mut Window, cx: &mut App) -> Pixels {
        window.render_frame(cx);
        window.find("row-0").bounds().origin.y
    }

    /// A list that unmounts and comes back — a page that takes the window
    /// over unmounts the launcher, and mounts it again on the way back —
    /// continues where it was left instead of jumping to its top.
    #[gpui_kit::test]
    fn a_list_that_comes_back_continues_where_it_was_left(cx: &mut TestAppContext) {
        let (window, list) = open_tall_list(cx, 60);
        let _ = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let position = window.find("row-2").bounds().center();
            let wheel = |window: &mut Window, cx: &mut App| {
                window.pointer_move(position, None, cx);
                window.dispatch_event(
                    gpui_kit::ScrollEvent {
                        position,
                        delta: ScrollDelta::Lines(point(0.0, -3.0)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            };
            for _ in 0..3 {
                wheel(window, cx);
            }
            // Let the glide settle.
            let mut top = window.find("row-0").bounds().origin.y;
            for _ in 0..400 {
                window.render_frame(cx);
                let next = window.find("row-0").bounds().origin.y;
                if next == top {
                    break;
                }
                top = next;
            }
            assert!(top < px(-60.0), "the list scrolled down (top={top:?})");

            // Away for a few frames — its scroll state goes with it — and
            // back.
            list.update(cx, |list, _| list.shown = false);
            for _ in 0..3 {
                window.render_frame(cx);
            }
            list.update(cx, |list, cx| {
                list.shown = true;
                cx.notify();
            });
            window.render_frame(cx);
            let back = window.find("row-0").bounds().origin.y;
            assert_eq!(back, top, "the list is where it was left");
        });
    }

    #[gpui_kit::test]
    fn wheel_notch_glides_instead_of_jumping(cx: &mut TestAppContext) {
        let (window, _) = open_tall_list(cx, 60);
        // 60 rows × 40px = 2400px of content in a 300px viewport.
        let _ = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let start = window.find("row-0").bounds().origin.y;
            assert_eq!(start, sx(0.0), "the list starts unscrolled");

            // One wheel notch down — Lines, like every platform's mouse
            // wheel (down = negative y in GPUI's convention).
            window.scroll("row-5", ScrollDelta::Lines(point(0.0, -3.0)), cx);

            // The very next frame must NOT be at the final position: the
            // notch glides. (If the native applier had won, the offset
            // would already equal the whole 3-line jump on this frame.)
            let first = first_row_top(window, cx);
            assert!(
                first < sx(0.0),
                "the wheel moved the list (top={first:?})"
            );

            // Let the glide settle: keep drawing frames until the top
            // stops changing (the exponential approach never oscillates,
            // so "unchanged" means settled).
            let mut top = first;
            let mut settled = false;
            for _ in 0..400 {
                let next = first_row_top(window, cx);
                if next == top {
                    settled = true;
                    break;
                }
                top = next;
            }
            assert!(settled, "the glide settles within 400 frames");
            assert!(
                top < first,
                "the settled offset is farther down than the first glide frame \
                 (first={first:?}, settled={top:?}) — the notch eased in, not jumped"
            );
        });
    }

    #[gpui_kit::test]
    fn notches_accumulate_and_clamp_at_the_end(cx: &mut TestAppContext) {
        let (window, _) = open_tall_list(cx, 60);
        let _ = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);

            // A burst of notches accumulates into ONE glide target. The
            // events are dispatched at a FIXED position (the pane's own
            // center, captured once) — unlike the harness's `scroll`, which
            // re-resolves its target every call and would panic once the
            // target row has scrolled out of the viewport.
            let position = window.find("row-2").bounds().center();
            let wheel = |window: &mut Window, cx: &mut App| {
                window.pointer_move(position, None, cx);
                window.dispatch_event(
                    gpui_kit::ScrollEvent {
                        position,
                        delta: ScrollDelta::Lines(point(0.0, -3.0)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            };
            for _ in 0..5 {
                wheel(window, cx);
            }
            // Settle.
            let mut top = window.find("row-0").bounds().origin.y;
            for _ in 0..400 {
                window.render_frame(cx);
                let next = window.find("row-0").bounds().origin.y;
                if next == top {
                    break;
                }
                top = next;
            }
            let scrolled = -top.as_f32();

            // 5 notches × 3 lines × ~16px line height ≈ 240px — far more
            // than one notch (~51px): the notches accumulated.
            assert!(
                scrolled > 120.0,
                "five notches scrolled farther than one (top={top:?})"
            );
            // … and far less than the whole list: still mid-list.
            assert!(
                scrolled < 2000.0,
                "nowhere near the end yet (top={top:?})"
            );

            // Now fling far past the end: the glide clamps at the last row.
            for _ in 0..200 {
                wheel(window, cx);
            }
            let mut final_top = window.find("row-0").bounds().origin.y;
            for _ in 0..400 {
                window.render_frame(cx);
                let next = window.find("row-0").bounds().origin.y;
                if next == final_top {
                    break;
                }
                final_top = next;
            }
            // Content is 2400px in a 300px viewport: the clamp is -2100.
            assert!(
                final_top.as_f32() <= -2099.0 && final_top.as_f32() >= -2101.0,
                "the glide clamped at the end (top={final_top:?})"
            );
        });
    }

    #[gpui_kit::test]
    fn scrollbar_thumb_drag_moves_the_list(cx: &mut TestAppContext) {
        let (window, _) = open_tall_list(cx, 60);
        let _ = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);

            // The slider strip hugs the pane's right edge; the rows are
            // full-width, so a row's right edge IS the strip's outer edge.
            let right = window.find("row-2").bounds().right() - sx(6.0);
            // The pane top: row 2 sits 80px into the (unscrolled) list.
            let top = window.find("row-2").bounds().origin.y - sx(80.0);
            // At rest the thumb rides the top of the track (48px long).
            let thumb = point(right, top + sx(20.0));

            // Grab the thumb and drag it down the track.
            window.drag(thumb, point(right, top + sx(120.0)), cx);
            let scrolled = window.find("row-0").bounds().origin.y;
            assert!(
                scrolled < px(-50.0),
                "dragging the slider down scrolled the list (top={scrolled:?})"
            );

            // Drag it back up: the list returns toward the top.
            window.drag(point(right, top + sx(120.0)), thumb, cx);
            let back = window.find("row-0").bounds().origin.y;
            assert!(
                back > scrolled,
                "dragging the slider back up scrolled the list back (top={back:?})"
            );
        });
    }

    #[gpui_kit::test]
    fn virtual_list_glide(cx: &mut TestAppContext) {
        use super::smooth_scroll_virtual;

        struct Virtual {
            count: usize,
            _cx: std::marker::PhantomData<()>,
        }

        impl Render for Virtual {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let count = self.count;
                smooth_scroll_virtual("test-vscroll", render_vrows(count)).size_full()
            }
        }

        fn render_vrows(count: usize) -> gpui_kit::UniformList {
            gpui_kit::uniform_list(
                "test-vrows",
                count,
                move |range: Range<usize>, _: &mut Window, _: &mut App| {
                    range
                        .map(|i| {
                            div()
                                .id(SharedString::from(format!("vrow-{i}")))
                                .h(sx(40.0))
                                .w_full()
                                .flex_none()
                                .test_support()
                        })
                        .collect::<Vec<_>>()
                },
            )
        }

        let bounds = Bounds {
            origin: Point::default(),
            size: size(sx(400.0), sx(300.0)),
        };
        let window: AnyWindowHandle = cx.update(|cx| {
            gpui_kit::init(cx);
            let (window, _) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| Virtual {
                        count: 60,
                        _cx: std::marker::PhantomData,
                    })
                },
            )
            .expect("open test window");
            window
        });

        let _ = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            // vrow-2 sits 80px down, so it stays painted through the whole
            // glide (uniform lists only paint the visible range — row 0
            // would scroll out of the window and stop registering).
            let start = window.find("vrow-2").bounds().origin.y;
            assert_eq!(start, sx(80.0));

            let position = window.find("vrow-2").bounds().center();
            window.pointer_move(position, None, cx);
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(point(0.0, -3.0)),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);

            let first = window.find("vrow-2").bounds().origin.y;
            assert!(
                first < start,
                "the virtual list glided (top={first:?})"
            );
            let mut top = first;
            for _ in 0..400 {
                window.render_frame(cx);
                let next = window.find("vrow-2").bounds().origin.y;
                if next == top {
                    break;
                }
                top = next;
            }
            assert!(
                top < first,
                "the virtual list eased to its settled offset (first={first:?}, settled={top:?})"
            );
        });
    }


}
