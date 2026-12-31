//! Menus that grow out of their trigger and sink back into it.
//!
//! The kit's popup reveals a menu from its top edge. Here the menu is
//! carried by a container-transform window that starts as the trigger
//! itself — its rectangle, its corner, its container colour — and grows to
//! the menu's resting place on the bouncy spring, so the trigger reads as
//! becoming the menu. A press outside it, or Escape, sends the window back
//! the same way. Choosing an item is an action, not a close: the menu is
//! gone on that frame.
//!
//! Each site draws only its trigger, where the kit's popup used to be, and
//! leaves the menu it built with its `SuckMenu`. The client's root draws
//! every mounted menu as one layer above all the dialogs: a menu opened
//! inside a dialog has to paint over it, and the layer's window is the
//! whole window whatever positioned box the trigger sits in.

use gpui_kit_material::tokens::elevation;

use super::dialogs::{RestingBounds, bounds_recorder};
use super::preparing::{Travel, container_transform, content_opacity, window_at};
use super::*;

/// The corner the window rounds to at the menu: the expressive menu's own,
/// which the kit draws in rems, so it follows the UI's scale with it.
fn menu_corner(rem_size: Pixels) -> f32 {
    f32::from(rem(MENU_CORNER).to_pixels(rem_size))
}

/// The menu's surface colour: the kit menu's container in its Standard
/// style, which every menu here is drawn in.
fn menu_surface() -> Rgba {
    color(ColorRole::SURFACE_CONTAINER_LOW)
}

/// The corner the window starts with: the trigger's own — a round one is
/// half the trigger's smaller side.
fn trigger_corner(trigger: Bounds<Pixels>) -> f32 {
    f32::from(trigger.size.width.min(trigger.size.height)) / 2.0
}

/// The travelling window's corner at `u`, between the trigger's and the
/// menu's.
pub(super) fn window_corner(trigger: Bounds<Pixels>, menu_corner: f32, u: f32) -> f32 {
    window_at(trigger, trigger, trigger_corner(trigger), menu_corner, u).radius
}

/// Which of a menu's horizontal edges lines up with the trigger's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuAlign {
    /// The menu's start edge is the trigger's (the kit's default anchor).
    Start,
    /// The menu's end edge is the trigger's: a form field's picker, which
    /// sits at the end of the field it names.
    End,
}

/// Nothing the kit's popup places rests closer than this to a window edge
/// (gpui-base's `Popup` keeps 8 px), so neither does a menu at rest.
const MENU_EDGE: f32 = 8.0;
/// The room between a trigger and its menu: the kit's own offset, the gap
/// `MenuPopup` opens its popup below the trigger, in rems like the kit's.
const MENU_GAP: f32 = 4.0;
/// The menu's corner, which the window rounds to: the kit menu's own
/// `MENU_RADIUS`, drawn in rems as the kit draws it.
const MENU_CORNER: f32 = 16.0;
/// From this much of the travel on, the items take a press.
const ITEM_PRESS_AT: f32 = 0.9;
/// The kit's menu width, in design px, before the layer has carried the
/// menu and knows its own.
const MENU_WIDTH: f32 = 200.0;

/// Where a menu of `menu` size rests for a trigger at `trigger`: below it,
/// `gap` clear of it, its start (or end, by `align`) edge on the trigger's.
/// A menu that would pass the window's right edge is pushed left to the
/// margin (one that would pass the left edge, right), and one that would
/// pass the bottom edge sits above the trigger instead. One that fits
/// neither way takes the side with more room and is held inside the
/// margins.
pub(super) fn menu_rest(
    trigger: Bounds<Pixels>,
    menu: Size<Pixels>,
    viewport: Size<Pixels>,
    gap: f32,
    align: MenuAlign,
) -> Bounds<Pixels> {
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let (mw, mh) = (f32::from(menu.width), f32::from(menu.height));
    let (left, top) = (
        f32::from(trigger.origin.x),
        f32::from(trigger.origin.y),
    );
    let (tw, th) = (
        f32::from(trigger.size.width),
        f32::from(trigger.size.height),
    );
    let wanted = match align {
        MenuAlign::Start => left,
        MenuAlign::End => left + tw - mw,
    };
    let x = wanted.min(vw - MENU_EDGE - mw).max(MENU_EDGE);
    let below = top + th + gap;
    let above = top - gap - mh;
    let y = if below + mh <= vh - MENU_EDGE {
        below
    } else if above >= MENU_EDGE {
        above
    } else {
        let room_below = vh - MENU_EDGE - below;
        let room_above = top - gap - MENU_EDGE;
        let side = if room_below >= room_above { below } else { above };
        side.clamp(MENU_EDGE, (vh - MENU_EDGE - mh).max(MENU_EDGE))
    };
    Bounds::new(point(px(x), px(y)), size(px(mw), px(mh)))
}

/// What a menu grows out of: the trigger's container colour (what the
/// window is, and what it returns to), whether the trigger fills its
/// parent, and which of the menu's edges lines up with it.
#[derive(Clone, Copy)]
pub(super) struct SuckOrigin {
    ink: Rgba,
    fill: bool,
    align: MenuAlign,
}

impl SuckOrigin {
    /// A tonal button, the kit's `menu_trigger`.
    pub fn tonal() -> Self {
        Self {
            ink: color(ColorRole::SECONDARY_CONTAINER),
            fill: false,
            align: MenuAlign::Start,
        }
    }

    /// A filled button, a split button's chevron.
    pub fn filled() -> Self {
        Self {
            ink: color(ColorRole::PRIMARY),
            fill: false,
            // The kit rests a split button's menu on the chevron's end edge.
            align: MenuAlign::End,
        }
    }

    /// An outlined button that hugs its label: no container of its own, so
    /// the window starts transparent.
    pub fn outlined() -> Self {
        Self {
            ink: transparent(color(ColorRole::SURFACE_CONTAINER)),
            fill: false,
            align: MenuAlign::Start,
        }
    }

    /// A form field: an outlined button as wide as its column, with no
    /// container of its own (the window starts transparent), whose picker
    /// lines up with its end edge.
    pub fn field() -> Self {
        Self {
            ink: transparent(color(ColorRole::SURFACE_CONTAINER)),
            fill: true,
            align: MenuAlign::End,
        }
    }
}

/// The colour with none of its opacity.
fn transparent(c: Rgba) -> Rgba {
    Rgba { a: 0.0, ..c }
}

/// One site's menu: the trigger's rectangle and the menu's own (recorded
/// at paint, in window coordinates), the spring that travels between them,
/// and whether the menu is asked for.
pub(super) struct SuckMenu {
    /// Whether the menu is asked for; the spring follows it.
    pub open: bool,
    /// The travel: 0 at the trigger, 1 at the menu's resting place, past
    /// either at the bounce.
    pub t: M3Motion,
    /// The trigger's rectangle, written by a canvas over it every frame it
    /// paints.
    pub trigger: RestingBounds,
    /// The menu's rectangle, as the layer last carried it.
    pub rest: RestingBounds,
    /// The menu's own focus: taken as the menu opens, so its arrows, Enter
    /// and Escape are the menu's and not the dialog's under it.
    focus: FocusHandle,
    /// The menu still has to take the focus (it can only once drawn).
    take_focus: bool,
    /// What the site built this frame: the menu the root layer carries.
    content: Option<MaterialMenu>,
    /// What the menu grows out of.
    origin: SuckOrigin,
}

impl SuckMenu {
    pub fn new(now_ms: f64, cx: &mut App) -> Self {
        Self {
            open: false,
            t: M3Motion::bouncy(0.0, now_ms),
            trigger: Arc::default(),
            rest: Arc::default(),
            focus: cx.focus_handle(),
            take_focus: false,
            content: None,
            origin: SuckOrigin::tonal(),
        }
    }

    /// Asked for: the spring runs to the menu's resting place.
    pub fn show(&mut self, now_ms: f64) {
        self.open = true;
        self.take_focus = true;
        self.t.set_target(1.0, now_ms);
    }

    /// Dismissed: the spring runs back to the trigger. The layer stays
    /// mounted until the window has arrived.
    pub fn hide(&mut self, now_ms: f64) {
        self.open = false;
        // The way back starts at once (`M3Motion::depart`).
        self.t.depart(0.0, now_ms);
    }

    /// An item was chosen, or the site is gone: no travel back — the menu
    /// is away on this frame.
    pub fn dismiss(&mut self, now_ms: f64) {
        self.open = false;
        self.t = M3Motion::bouncy(0.0, now_ms);
    }

    /// Advance the spring to `now_ms`; true while it still travels.
    pub fn settle(&mut self, now_ms: f64) -> bool {
        let _ = self.t.sample(now_ms);
        !self.t.is_settled()
    }

    /// Whether the layer draws the menu: asked for, or still on its way
    /// back into the trigger.
    pub fn mounted(&self) -> bool {
        self.open || self.t.value > 0.01
    }
}

/// The sheet over a menu's items while they must not take a press. It is
/// the surface's last child, so it is painted over them and heard first;
/// it keeps the press to itself and the items never see it.
fn press_guard() -> Div {
    div()
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A trigger that says where it rests: the wrapper is exactly the
/// trigger's size, so the canvas inside records the trigger's own bounds
/// every frame it is painted. A trigger that fills its parent keeps doing
/// so; any other has to sit where the wrapper can hug it — a row, or a
/// column that starts its items.
fn tracked_trigger(trigger: impl IntoElement, origin: SuckOrigin, slot: RestingBounds) -> AnyElement {
    div()
        .relative()
        .when(origin.fill, |wrapper| wrapper.w_full())
        .child(trigger)
        .child(bounds_recorder(slot))
        .into_any_element()
}

/// The layer of one menu: the full-window catcher and the surface, as
/// siblings (see `context_menu_layer` for why), with the surface carried
/// by the window that travels from the trigger to the menu's resting place.
fn suck_layer(
    site: &'static str,
    menu: &SuckMenu,
    content: MaterialMenu,
    viewport: Size<Pixels>,
    rem_size: Pixels,
    cx: &mut Context<JavaClientView>,
) -> AnyElement {
    // Nothing to grow out of until the trigger has painted once.
    let (Some(trigger), rest) = (
        menu.trigger.lock().ok().and_then(|b| *b),
        menu.rest.lock().ok().and_then(|b| *b),
    ) else {
        return div().into_any_element();
    };
    let u = menu.t.value;
    // The menu's size: what the layer measured last time it carried it,
    // and until then the kit's own account of it — the first frame, on
    // which none of the menu shows yet.
    let menu_size = rest.map_or_else(
        || {
            size(
                rem(MENU_WIDTH).to_pixels(rem_size),
                rem(content.visible_height()).to_pixels(rem_size),
            )
        },
        |rest| rest.size,
    );
    let to = menu_rest(
        trigger,
        menu_size,
        viewport,
        f32::from(rem(MENU_GAP).to_pixels(rem_size)),
        menu.origin.align,
    );
    let view = cx.entity().downgrade();
    let content = content
        // The shadow is the layer's own: the window clips what it carries.
        .elevated(false)
        .track_focus(&menu.focus)
        .on_dismiss({
            let view = view.clone();
            move |_, cx| {
                let _ = view.update(cx, |this, cx| this.hide_suck_menu(site, cx));
            }
        })
        .on_activate({
            let view = view.clone();
            move |_, cx| {
                let _ = view.update(cx, |this, cx| this.dismiss_suck_menu(site, cx));
            }
        });
    // The surface paints no background of its own: the window is the menu's
    // surface colour (`ink_to`, the kit menu's own container) and carries the
    // menu clipped to its rectangle; the kit menu rounds its own groups, and
    // at rest the window is exactly the menu's box, so the dropdown keeps the
    // kit's rounded corners.
    let surface = div()
        .relative()
        .flex()
        .flex_row()
        .items_start()
        // The menu at its own size, and the canvas that says what that is.
        .child(div().relative().child(content).child(bounds_recorder(menu.rest.clone())))
        // A menu still growing out of its trigger is not a target yet: the
        // items take no press until the window has nearly arrived (and none
        // again once it is on its way back). The surface's own handler could
        // not do this — the items are its children, painted above it and
        // heard first — so a sheet over them keeps the press from them.
        .when(u <= ITEM_PRESS_AT, |surface| surface.child(press_guard()));
    let corner = menu_corner(rem_size);
    let rect = window_at(trigger, to, trigger_corner(trigger), corner, u);
    // The menu's shadow, under the window and following it: a shadow is
    // painted outside its box, and the window clips at its own edge. It
    // comes in with the menu's content.
    let shadow: Vec<BoxShadow> = elevation::level2()
        .into_iter()
        .map(|mut layer| {
            layer.color.a *= content_opacity(u);
            layer
        })
        .collect();
    // A press anywhere else closes the menu, and is the catcher's alone:
    // let through, the trigger under the layer would also take it and open
    // the menu again on release, the moment it closed.
    div()
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .child(
            div()
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.hide_suck_menu(site, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.hide_suck_menu(site, cx);
                    }),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.w))
                .h(px(rect.h))
                .rounded(px(window_corner(trigger, corner, u)))
                .shadow(shadow),
        )
        .child(container_transform(
            Travel::new(trigger, to, trigger_corner(trigger), menu_corner(rem_size), surface.into_any_element())
                // The kit menu's own container (its Standard style): the
                // window is that colour at rest, so there is no seam where
                // the menu's rounded groups end and the window begins.
                .ink(menu.origin.ink, menu_surface())
                // The layer paints the menu's own shadow beside the window.
                .elevation(elevation::level0())
                .at(u),
        ))
        .into_any_element()
}

/// [`JavaClientView::suck_dropdown`] on the menus themselves, for a site
/// that draws with a shared borrow of the view (the profile editor holds
/// `&self.profile_editor` while it draws).
pub(super) fn dropdown(
    menus: &mut HashMap<&'static str, SuckMenu>,
    now: f64,
    site: &'static str,
    origin: SuckOrigin,
    trigger: MaterialButton,
    menu: MaterialMenu,
    cx: &mut Context<JavaClientView>,
) -> AnyElement {
    let entry = menus
        .entry(site)
        .or_insert_with(|| SuckMenu::new(now, cx));
    entry.content = Some(menu);
    entry.origin = origin;
    let slot = entry.trigger.clone();
    tracked_trigger(
        trigger.on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_suck_menu(site, cx);
        })),
        origin,
        slot,
    )
}

impl JavaClientView {
    /// The site's menu, made the first time the site is drawn or pressed.
    fn suck_menu_mut(&mut self, site: &'static str, cx: &mut Context<Self>) -> &mut SuckMenu {
        let now = self.now_ms();
        self.suck_menus
            .entry(site)
            .or_insert_with(|| SuckMenu::new(now, cx))
    }

    /// Whether `site`'s menu is asked for (growing, or at rest).
    pub(super) fn suck_menu_open(&self, site: &str) -> bool {
        self.suck_menus.get(site).is_some_and(|menu| menu.open)
    }

    /// A dropdown in one step: the trigger keeps its look and records where
    /// it rests, a press on it toggles the menu that grows out of it (see
    /// `origin`), and the menu is left for the root layer.
    pub(super) fn suck_dropdown(
        &mut self,
        site: &'static str,
        origin: SuckOrigin,
        trigger: MaterialButton,
        menu: MaterialMenu,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = self.now_ms();
        dropdown(&mut self.suck_menus, now, site, origin, trigger, menu, cx)
    }

    /// A `label: value` single-choice dropdown (Sort by / View) whose menu
    /// grows out of its trigger: the lib's `menu_select` anatomy — the
    /// trigger shows the active value, the active item carries the check —
    /// on a `SuckMenu` instead of the kit's popup. A picked item closes the
    /// menu itself (an item's activation dismisses it).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn suck_select(
        &mut self,
        site: &'static str,
        label: &str,
        icon_name: &str,
        value: &str,
        options: &[&str],
        active: usize,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let trigger = menu_trigger(site, format!("{label}: {value}"), icon_name);
        let view = cx.entity().downgrade();
        let menu = MaterialMenu::new(format!("{site}-menu")).items(options.iter().enumerate().map(
            |(idx, option)| {
                let view = view.clone();
                let on_pick = on_pick.clone();
                menu_item(
                    *option,
                    icon_name,
                    idx == active,
                    &view,
                    move |this, window, cx| on_pick(this, idx, window, cx),
                )
            },
        ));
        self.suck_dropdown(site, SuckOrigin::tonal(), trigger, menu, cx)
    }

    /// The slot the trigger of a site that draws its own records its
    /// rectangle in — a trigger the kit draws inside one of its components,
    /// which `suck_dropdown` cannot wrap.
    pub(super) fn suck_trigger_slot(
        &mut self,
        site: &'static str,
        cx: &mut Context<Self>,
    ) -> RestingBounds {
        self.suck_menu_mut(site, cx).trigger.clone()
    }

    /// The menu a site leaves for the root layer this frame, and what it
    /// grows out of.
    pub(super) fn suck_menu_content(
        &mut self,
        site: &'static str,
        origin: SuckOrigin,
        menu: MaterialMenu,
        cx: &mut Context<Self>,
    ) {
        let entry = self.suck_menu_mut(site, cx);
        entry.content = Some(menu);
        entry.origin = origin;
    }

    /// A press on `site`'s trigger: closed, the menu grows out of the
    /// trigger; open, it sinks back in.
    pub(super) fn toggle_suck_menu(&mut self, site: &'static str, cx: &mut Context<Self>) {
        let open = !self.suck_menu_open(site);
        self.set_suck_menu(site, open, cx);
    }

    /// Whether `site`'s menu is asked for. One menu is open at a time: one
    /// asked for here while another is open sends that one away on this
    /// frame.
    pub(super) fn set_suck_menu(&mut self, site: &'static str, open: bool, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if open {
            for menu in self.suck_menus.values_mut() {
                if menu.open {
                    menu.dismiss(now);
                }
            }
            let menu = self.suck_menu_mut(site, cx);
            if !menu.open {
                menu.show(now);
            }
        } else if let Some(menu) = self.suck_menus.get_mut(site) {
            menu.hide(now);
        }
        cx.notify();
    }

    /// The menu is dismissed from outside: it travels back into its trigger.
    pub(super) fn hide_suck_menu(&mut self, site: &'static str, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(menu) = self.suck_menus.get_mut(site) {
            menu.hide(now);
            cx.notify();
        }
    }

    /// Escape: the open menu sinks back into its trigger. True when there
    /// was one — the key was its, and nothing under it should read it too.
    pub(super) fn escape_suck_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(site) = self
            .suck_menus
            .iter()
            .find(|(_, menu)| menu.open)
            .map(|(site, _)| *site)
        else {
            return false;
        };
        self.hide_suck_menu(site, cx);
        true
    }

    /// An item of `site`'s menu was chosen: the menu is away on this frame.
    pub(super) fn dismiss_suck_menu(&mut self, site: &'static str, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(menu) = self.suck_menus.get_mut(site) {
            menu.dismiss(now);
            cx.notify();
        }
    }

    /// Every menu is away on this frame, travel or not (the page that held
    /// them is gone).
    pub(super) fn dismiss_suck_menus(&mut self) {
        let now = self.now_ms();
        for menu in self.suck_menus.values_mut() {
            menu.dismiss(now);
        }
    }

    /// The layer of every mounted menu, for the client's root: above the
    /// dialogs, under the notifications. Each carries the menu its site
    /// built this frame; one left from an earlier frame is not drawn.
    pub(super) fn render_suck_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (viewport, rem_size) = (window.viewport_size(), window.rem_size());
        let mut layers = Vec::new();
        for (site, menu) in self.suck_menus.iter_mut() {
            let content = menu.content.take();
            if !menu.mounted() {
                continue;
            }
            // The menu takes the focus on the frame it is first drawn: a
            // handle focused before that is not in the focus tree yet, and
            // the root would take the focus straight back.
            if std::mem::replace(&mut menu.take_focus, false) && menu.open {
                menu.focus.focus(window, cx);
            }
            if let Some(content) = content {
                layers.push(suck_layer(site, menu, content, viewport, rem_size, cx));
            }
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MENU_CORNER, MENU_EDGE, MENU_GAP, MenuAlign, menu_rest, trigger_corner, window_corner,
    };
    use gpui_kit::{Bounds, Pixels, Size, point, px, size};
    use gpui_kit_material::prelude::rem;

    fn menu() -> Size<Pixels> {
        size(px(240.0), px(160.0))
    }

    fn window() -> Size<Pixels> {
        size(px(1200.0), px(800.0))
    }

    fn rest(trigger: Bounds<Pixels>, viewport: Size<Pixels>, align: MenuAlign) -> Bounds<Pixels> {
        menu_rest(trigger, menu(), viewport, 4.0, align)
    }

    fn at(bounds: Bounds<Pixels>, x: f32, y: f32, w: f32, h: f32) -> bool {
        let (o, s) = (bounds.origin, bounds.size);
        (f32::from(o.x), f32::from(o.y), f32::from(s.width), f32::from(s.height)) == (x, y, w, h)
    }

    /// The window's corner is the trigger's at the start and the menu's at
    /// the end, between on the way, and never negative past the trigger.
    #[test]
    fn the_window_keeps_a_round_corner_all_the_way() {
        let trigger = Bounds::new(point(px(100.0), px(200.0)), size(px(48.0), px(40.0)));
        assert_eq!(trigger_corner(trigger), 20.0);
        assert_eq!(window_corner(trigger, MENU_CORNER, 0.0), 20.0);
        assert_eq!(window_corner(trigger, MENU_CORNER, 1.0), MENU_CORNER);
        assert_eq!(window_corner(trigger, MENU_CORNER, 0.5), 18.0);
        let sliver = Bounds::new(point(px(0.0), px(0.0)), size(px(4.0), px(4.0)));
        assert_eq!(window_corner(sliver, MENU_CORNER, -0.2), 2.0, "never past the trigger");
    }

    #[test]
    fn a_menu_rests_below_its_trigger_on_its_start_edge() {
        let trigger = Bounds::new(point(px(100.0), px(200.0)), size(px(80.0), px(40.0)));
        assert!(at(rest(trigger, window(), MenuAlign::Start), 100.0, 244.0, 240.0, 160.0));
    }

    /// The kit's popup anchors a menu at the trigger's bottom-left, a
    /// `POPUP_GAP` of 4 dp below it (`MenuPopup` on gpui-base's `Popup`),
    /// and keeps 8 px off the window's edges. A menu at rest does the same.
    #[test]
    fn a_menu_rests_a_kit_offset_below_its_trigger() {
        let trigger = Bounds::new(point(px(100.0), px(200.0)), size(px(80.0), px(40.0)));
        let gap = f32::from(rem(MENU_GAP).to_pixels(px(14.0)));
        assert!((gap - 4.0).abs() < 1e-5, "the kit's offset at the plain rem: {gap}");
        assert!(at(menu_rest(trigger, menu(), window(), gap, MenuAlign::Start), 100.0, 244.0, 240.0, 160.0));
        // The offset follows the rem, as the kit's does.
        let wide = f32::from(rem(MENU_GAP).to_pixels(px(21.0)));
        let big = menu_rest(trigger, menu(), window(), wide, MenuAlign::Start);
        assert!((f32::from(big.origin.y) - 246.0).abs() < 1e-4, "{big:?}");
        // A trigger at the window's left edge: the menu keeps the kit's margin.
        let edge = Bounds::new(point(px(2.0), px(200.0)), size(px(80.0), px(40.0)));
        assert!(at(rest(edge, window(), MenuAlign::Start), MENU_EDGE, 244.0, 240.0, 160.0));
    }

    #[test]
    fn a_menu_on_its_trigger_s_end_edge_ends_where_the_trigger_does() {
        let trigger = Bounds::new(point(px(1000.0), px(200.0)), size(px(80.0), px(40.0)));
        assert!(at(rest(trigger, window(), MenuAlign::End), 1000.0 + 80.0 - 240.0, 244.0, 240.0, 160.0));
    }

    #[test]
    fn a_menu_that_would_leave_the_right_edge_is_pushed_back_to_the_margin() {
        let trigger = Bounds::new(point(px(1100.0), px(100.0)), size(px(80.0), px(40.0)));
        assert!(at(
            rest(trigger, window(), MenuAlign::Start),
            1200.0 - MENU_EDGE - 240.0,
            144.0,
            240.0,
            160.0
        ));
    }

    #[test]
    fn a_menu_that_would_leave_the_bottom_edge_sits_above_its_trigger() {
        let low = Bounds::new(point(px(100.0), px(700.0)), size(px(80.0), px(40.0)));
        // The trigger's top, less the gap and the menu's height.
        assert!(at(rest(low, window(), MenuAlign::Start), 100.0, 536.0, 240.0, 160.0));
    }

    #[test]
    fn a_menu_that_fits_neither_way_stays_on_the_roomier_side_inside_the_margins() {
        let short = size(px(1200.0), px(300.0));
        // More room below: it stays below, held off the bottom edge by the
        // kit's margin: 300 - MENU_EDGE - 160.
        let higher = Bounds::new(point(px(100.0), px(100.0)), size(px(80.0), px(40.0)));
        assert!(at(rest(higher, short, MenuAlign::Start), 100.0, 132.0, 240.0, 160.0));
        // More room above: it goes up as far as the top margin.
        let lower = Bounds::new(point(px(100.0), px(170.0)), size(px(80.0), px(40.0)));
        assert!(at(rest(lower, short, MenuAlign::Start), 100.0, MENU_EDGE, 240.0, 160.0));
    }
}
