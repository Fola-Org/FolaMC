//! The canonical widget set — one anatomy per visual pattern.
//!
//! Every surface (topbar, Discover, Settings, dialogs) builds from these
//! parts instead of hand-rolled `div()` chains, so the same pattern never
//! grows two different looks:
//!
//! - [`m3_type`]        — apply an M3 type role to any styled element
//! - [`icon_badge`]     — rounded leading badge with a Material Symbol
//! - [`avatar_initial`] — colored circle carrying the account's initial
//! - [`status_chip`]    — status dot + label pill
//! - [`version_chip`]   — the running build's version line + animated track pill
//! - [`section_header`] — pane heading + supporting line
//! - [`info_row`]       — label-left / value-right fact row
//! - [`block_card`]     — the standard settings block card
//! - [`empty_state`]    — icon + title + body placeholder pane
//! - [`action_button`]  — a labeled tonal button bound to the view
//! - [`menu_trigger`]   — the standard dropdown trigger (tonal, caret)
//! - [`menu_item`]     — a dropdown item deep-linked into a view handler
//! - [`menu_select`]    — a `label: value` trigger for single-choice menus
//! - [`m3_list_row`]    — the M3 lists-spec row: its own rounded container
//! - [`m3_list`]        — the M3 lists-spec column: own-container rows + 4px gaps

use crate::scale::sx;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;

use super::symbols::{button_icon, hex_rgba, role_icon};
use super::tokens::{
    radius, sp, R_CARD, R_LIST, SP_1, SP_2, SP_3, SP_4, SP_5, LIST_ROW_GAP,
};

/// Apply an M3 type role (family, size, line height and weight).
pub fn m3_type<E: Styled>(element: E, role: TypeRole) -> E {
    let scale = role.scale();
    element
        .font_family(scale.font_family)
        .text_size(scale.font_size)
        .line_height(scale.line_height)
        .font_weight(FontWeight(scale.font_weight as f32))
}

/// A rounded leading badge with a Material Symbol — the icon chip that
/// heads every settings block and list row.
pub fn icon_badge(icon_name: &str, container: ColorRole, on_container: ColorRole) -> Div {
    // The kit's `rem()` takes design px (typography::BASE_PX = 14), so the
    // old `rem(2.25)` was a 2.25px box, not the intended 2.25 CSS-rem ≈
    // 36px badge — the 19px symbol overflowed it and painted hanging
    // below the title line (picture 5).
    div()
        .size(rem(36.0))
        .rounded(sx(13.0))
        .bg(color(container))
        .flex()
        .items_center()
        .justify_center()
        .child(role_icon(icon_name, 19.0, on_container))
}

/// A colored circle carrying the first letter of an account name.
pub fn avatar_initial(name: &str, kind: &str) -> Div {
    let (container, on_container) = if kind == "offline" {
        (
            ColorRole::TERTIARY_CONTAINER,
            ColorRole::ON_TERTIARY_CONTAINER,
        )
    } else {
        (
            ColorRole::SECONDARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        )
    };
    div()
        .size(sx(30.0))
        .rounded_full()
        .bg(color(container))
        .flex()
        .items_center()
        .justify_center()
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(on_container))
                .child(
                    name.chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "?".into()),
                ),
        )
}

/// A status dot + label pill (topbar account trigger, Account profile card).
pub fn status_chip(dot_hex: u32, label: &str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(sp(SP_1))
        .px(sx(10.0))
        .py(sx(4.0))
        .rounded_full()
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .child(
            div()
                .size(sx(8.0))
                .rounded_full()
                .bg(hex_rgba(dot_hex, 1.0)),
        )
        .child(
            m3_type(div(), TypeRole::LabelMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(label.to_string()),
        )
}

/// How far behind the version line the track pill starts, in milliseconds.
const VERSION_TRACK_DELAY_MS: u64 = 90;

/// The track pill's growth at `delta` — the animation's raw progress
/// through its stretched run (delay + the bouncy spring's duration).
///
/// Held at rest (≤ 0) until the delay gate opens, then the spring's own
/// progress, UNCLAMPED: the bouncy curve travels past 1.0 and that
/// overshoot is the pop. Callers clamp what must settle (opacity) and
/// keep the overshoot on what should jelly (the padding).
fn version_track_growth(delta: f32) -> f32 {
    let bouncy = crate::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL.duration_ms;
    let gate = (VERSION_TRACK_DELAY_MS as f32 / (VERSION_TRACK_DELAY_MS + bouncy) as f32)
        .clamp(0.0, 0.9);
    if gate > 0.0 {
        (delta - gate) / (1.0 - gate)
    } else {
        delta
    }
}

/// The running build's identity as ONE animated chip — the top bar and
/// Settings ▸ Update both build from it, so the two never drift:
///
/// - the version line ("v0.1.2 Beta 3") slides in from the left and
///   fades up on the fast expressive spring;
/// - a beat later, the track pill ("8") pops in behind it on the
///   bouncy spring: its padding grows from nothing, so the pill reads
///   as scaling up, and the token's overshoot past 1.0 is the jelly.
///
/// `track` arrives as the bare number — "8": the pill is its own
/// enclosure, so it needs no parentheses (and never "track 6").
/// `id_prefix` keys the one-shot animations; GPUI drops an element's
/// animation state once it leaves the tree, so a chip that is rebuilt
/// (Settings re-opened on its section) plays its entrance again.
pub fn version_chip(id_prefix: &str, version: &str, track: &str) -> Stateful<Div> {
    let version_token = crate::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let version_anim =
        gpui_kit::Animation::new(std::time::Duration::from_millis(version_token.duration_ms))
            .with_easing(crate::xml::motion::easing(version_token));

    // The pill follows the version line by a fixed beat: the animation's
    // total run is stretched by the delay and the gate (inside
    // `version_track_growth`) holds the pill at rest until its share
    // starts, so it really waits instead of just running slower.
    let track_token = crate::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
    let track_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
        VERSION_TRACK_DELAY_MS + track_token.duration_ms,
    ))
    .with_easing(crate::xml::motion::easing(track_token));

    div()
        .id(SharedString::from(format!("{id_prefix}-version-chip")))
        .flex()
        .flex_row()
        .items_center()
        .gap(sx(6.0))
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-version-line")))
                .with_animation("folamc-version-line", version_anim, |el, delta| {
                    // Opacity settles at 1; the slide keeps the token's
                    // overshoot, so the line lands with a tiny recoil.
                    let settled = delta.clamp(0.0, 1.0);
                    el.opacity(settled).ml(px(-14.0 * (1.0 - delta)))
                })
                .child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(version.to_string()),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-version-track")))
                .rounded_full()
                .bg(color(ColorRole::SECONDARY_CONTAINER))
                .with_animation("folamc-version-track", track_anim, |el, delta| {
                    let grown = version_track_growth(delta);
                    // No clamp on the padding: the bouncy spring travels
                    // past 1.0 and that overshoot is the pop.
                    let size = grown.max(0.0);
                    el.opacity(grown.clamp(0.0, 1.0))
                        .px(sx(8.0 * size))
                        .py(sx(2.0 * size))
                })
                .child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        .child(track.to_string()),
                ),
        )
}

#[cfg(test)]
mod version_chip_tests {
    // No `use super::*` — the kit's test macro would shadow the built-in
    // #[test] when imported wholesale (see xml/render.rs).
    use super::{version_track_growth, VERSION_TRACK_DELAY_MS};
    use crate::xml::motion::{easing, EXPRESSIVE_BOUNCY_SPATIAL};

    #[test]
    fn track_pill_waits_for_its_beat_then_grows() {
        // The stretched run is delay + spring; the gate is the delay's
        // share of it.
        let bouncy = EXPRESSIVE_BOUNCY_SPATIAL.duration_ms as f32;
        let gate = VERSION_TRACK_DELAY_MS as f32 / (VERSION_TRACK_DELAY_MS as f32 + bouncy);
        assert!(gate > 0.0 && gate < 0.5, "the beat is a short share of the run: {gate}");

        // Before the gate opens the pill is held at rest (≤ 0, so the
        // caller's `.max(0.0)` keeps its padding at nothing).
        assert!(version_track_growth(0.0) <= 0.0);
        assert!(version_track_growth(gate * 0.5) < 0.0);
        assert!(version_track_growth(gate - 0.001) < 0.0);
        // The gate opens exactly at zero growth, and the run ends settled
        // at exactly 1.0.
        assert!((version_track_growth(gate) - 0.0).abs() < 1e-5);
        assert!((version_track_growth(1.0) - 1.0).abs() < 1e-5);
        // Monotonic growth once it starts.
        let mut last = f32::MIN;
        let mut steps = 0;
        let mut d = gate;
        while d <= 1.0 {
            let g = version_track_growth(d);
            assert!(g >= last, "growth went backwards at {d}: {g} < {last}");
            last = g;
            d += 0.01;
            steps += 1;
        }
        assert!(steps > 50);
    }

    #[test]
    fn track_pill_overshoots_then_settles() {
        // The pop: through the bouncy easing the pill's growth travels
        // PAST 1.0 mid-run (the padding overshoots — the jelly), and
        // lands exactly on 1.0 at the end.
        let bouncy = easing(EXPRESSIVE_BOUNCY_SPATIAL);
        let mut peak = f32::MIN;
        let mut steps = 0;
        let mut d = 0.0f32;
        while d <= 1.0 {
            peak = peak.max(version_track_growth(bouncy(d)));
            d += 0.005;
            steps += 1;
        }
        assert!(peak > 1.05, "the pill must visibly overshoot: peak {peak}");
        assert!(peak < 1.5, "…but not absurdly: peak {peak}");
        assert!((version_track_growth(bouncy(1.0)) - 1.0).abs() < 1e-4);
        assert!(steps > 100);
    }
}

/// Section heading inside a content pane.
pub fn section_header(title: &str, subtitle: &str) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(sx(2.0))
        .child(
            m3_type(div(), TypeRole::HeadlineSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .child(title.to_string()),
        )
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(subtitle.to_string()),
        )
}

/// A label-left / value-right information row (facts like paths and sizes).
pub fn info_row(label: &str, value: String) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(sp(SP_3))
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(label.to_string()),
        )
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE))
                .max_w(sx(420.0))
                .truncate()
                .child(value),
        )
}

/// The M3 lists-spec row container: its OWN rounded rectangle (16dp
/// radius), full width, the spec's row height — the anatomy every list in
/// the spec screenshots wears (each row a separate rounded container, a
/// thin background sliver between them, no dividers). Pair with
/// [`m3_row_body`] for the canonical inner layout, and [`m3_list`] for the
/// column. `height` takes the spec's one-line (48) / two-line (64) values
/// from [`super::tokens::H_LIST_1LINE`] / [`super::tokens::H_LIST_2LINE`].
pub fn m3_list_row(id: impl Into<ElementId>, height: f32) -> MaterialCard {
    MaterialCard::new(id, CardVariant::Filled)
        .rounded(radius(R_LIST))
        .w_full()
        .h(sx(height))
}

/// The canonical M3 list-row body: 16dp leading/trailing padding, content
/// vertically centered, 16dp between the leading icon/avatar and the text
/// (the lists spec's baseline paddings). Chain children onto it; add
/// `.justify_between()` when a trailing element must hug the right edge.
pub fn m3_row_body() -> Div {
    div()
        .w_full()
        .h_full()
        .px(sp(SP_4))
        .flex()
        .flex_row()
        .items_center()
        .gap(sp(SP_4))
}

/// The M3 lists-spec column: own-container rows separated by the thin 4px
/// background sliver of the spec's contained-list demos. This is the list
/// wrapper every plain scrollable list in the launcher uses.
pub fn m3_list() -> Div {
    div().flex().flex_col().gap(sx(LIST_ROW_GAP))
}

/// The inner padding of a tab's content card.
pub const TAB_CARD_PADDING: f32 = 16.0;
/// The least height of a tab's content card: a tab with one row shows a
/// card of about this size, not a sliver under the shelf.
pub const TAB_CARD_MIN_HEIGHT: f32 = 220.0;

/// The content card of an instance details tab: every tab's content sits
/// in the same card — as wide as its pane (full width), the same padding,
/// the same 20 px corners, and never shorter than
/// [`TAB_CARD_MIN_HEIGHT`] — so Mods, Screenshots, Resourcepacks,
/// Shaderpacks and World all show a card of one size whether they hold
/// one row or twenty. Rows inside take the card's width.
pub fn tab_card(child: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_h(sx(TAB_CARD_MIN_HEIGHT))
        .flex_shrink_0()
        .rounded(sx(20.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .p(sx(TAB_CARD_PADDING))
        .flex()
        .flex_col()
        .gap(sx(LIST_ROW_GAP))
        .child(child)
}

/// The standard settings block card: icon badge + title heading one line,
/// with the supporting line under the title — the one block every settings
/// section is built from.
pub fn block_card(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    title: &'static str,
    supporting: &str,
    body: impl IntoElement,
) -> AnyElement {
    // Picture 2: the badge belongs on the TITLE line — (icon) Title — like
    // a normal settings header. Centering it against the whole two-line
    // header block dropped it level with the supporting text, so the name
    // read as unaccompanied and the icon floated next to the description.
    MaterialCard::new(id, CardVariant::Filled)
        .rounded(radius(R_CARD))
        .w_full()
        // GPUI flex children shrink by default. Inside a height-bounded scroll
        // column that squeezed cards below their content height, collapsing
        // the supporting line so body controls overlapped it. A card is sized
        // by its own content, never by the leftover viewport height.
        .flex_shrink_0()
        // `MaterialCard`'s surface is an inner child: a padding on the card
        // itself only insets the surface, leaving the content flush against
        // its edge. Pad an inner wrapper so the heading and body sit inside
        // the visible card.
        .child(
            div()
                .w_full()
                .p(sp(SP_5))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(sp(SP_3))
                        .pb(sp(SP_2))
                        .child(icon_badge(
                            icon_name,
                            ColorRole::SECONDARY_CONTAINER,
                            ColorRole::ON_SECONDARY_CONTAINER,
                        ))
                        .child(
                            m3_type(div().flex_1().min_w_0(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(title.to_string()),
                        ),
                )
                .child(
                    // Picture 2, second round: the supporting line used to
                    // be indented to align under the TITLE text (48px in)
                    // while the body below starts at the card's content
                    // edge — two different left edges made the sub-header
                    // read as a floating boxed fragment between them. It
                    // now aligns with the badge and the body, like the
                    // other description lines in the card.
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .pb(sp(SP_2))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(supporting.to_string()),
                        ),
                )
                .child(body),
        )
        .into_any_element()
}

/// A centered placeholder pane: icon + title + supporting body.
///
/// The empty state animates itself in: icon, title and body stagger on the
/// expressive fast-spatial curve (slide-up + fade with the M3E overshoot),
/// so even a "nothing here" pane is alive rather than static (task 6 — no
/// UI without animation).
pub fn empty_state(icon_name: &str, title: &str, body: &str) -> Div {
    use crate::xml::motion::{self, EXPRESSIVE_FAST_SPATIAL};

    let enter = |delay_ms: u64, slide: f32| {
        // One GPUI animation per element: the token's bezier drives the
        // delta, and a small linear delay gate holds the element at 0
        // until its share of the run starts (the same approach the XML
        // renderer's `delay_gate` uses).
        let token = EXPRESSIVE_FAST_SPATIAL;
        let gate = if delay_ms == 0 {
            0.0
        } else {
            (delay_ms as f32 / (delay_ms + token.duration_ms) as f32).clamp(0.0, 0.9)
        };
        (
            gpui_kit::Animation::new(std::time::Duration::from_millis(
                delay_ms + token.duration_ms,
            ))
            .with_easing(motion::easing(token)),
            gate,
            slide,
        )
    };

    let (anim_icon, gate_icon, slide_icon) = enter(0, 10.0);
    let (anim_title, gate_title, slide_title) = enter(110, 8.0);
    let (anim_body, gate_body, slide_body) = enter(200, 6.0);

    let step = |delta: f32, gate: f32, slide: f32| {
        let t = if gate > 0.0 {
            ((delta - gate) / (1.0 - gate)).clamp(0.0, 1.0)
        } else {
            delta.clamp(0.0, 1.0)
        };
        // Slide up while fading in; the token's overshoot past 1.0 is the
        // expressive bounce, so let both travel past their rest values.
        (slide * (1.0 - t), t)
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(sp(SP_2))
        .py(rem(6.0))
        .child(
            div()
                .id("m3-empty-state-icon")
                .with_animation("empty-state-icon", anim_icon, move |el, delta| {
                    let (mt, op) = step(delta, gate_icon, slide_icon);
                    el.mt(px(mt)).opacity(op)
                })
                .child(role_icon(icon_name, 56.0, ColorRole::OUTLINE)),
        )
        .child(
            div()
                .id("m3-empty-state-title")
                .with_animation("empty-state-title", anim_title, move |el, delta| {
                    let (mt, op) = step(delta, gate_title, slide_title);
                    el.mt(px(mt)).opacity(op)
                })
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(title.to_string()),
                ),
        )
        .child(
            div()
                .id("m3-empty-state-body")
                .with_animation("empty-state-body", anim_body, move |el, delta| {
                    let (mt, op) = step(delta, gate_body, slide_body);
                    el.mt(px(mt)).opacity(op)
                })
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(body.to_string()),
                ),
        )
}

/// A labeled tonal action button bound to the owning view.
pub fn action_button<T: 'static>(
    cx: &Context<T>,
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut T, &ClickEvent, &mut Window, &mut Context<T>) + 'static,
) -> MaterialButton {
    material_button(id, ButtonVariant::Tonal)
        .button_size(ButtonSize::Small)
        .icon(button_icon(icon_name))
        .child(label.to_string())
        .on_click(cx.listener(on_click))
}

/// The standard dropdown trigger: a tonal small button with the pattern's
/// icon in trailing (caret) position — the same anatomy for the topbar
/// account menu and the Discover Sort by / View menus.
pub fn menu_trigger(
    id: &'static str,
    label: impl Into<SharedString>,
    icon_name: &str,
) -> MaterialButton {
    material_button(id, ButtonVariant::Tonal)
        .button_size(ButtonSize::Small)
        .icon(button_icon(icon_name))
        .icon_position(ButtonIconPosition::Trailing)
        .child(label.into().to_string())
}

/// A dropdown item whose activation runs `on_click` on the owning view.
pub fn menu_item<V: 'static>(
    label: impl Into<SharedString>,
    icon_name: &str,
    selected: bool,
    view: &WeakEntity<V>,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> MaterialMenuItem {
    let view = view.clone();
    MaterialMenuItem::new(label)
        .leading(button_icon(icon_name))
        .selected(selected)
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| on_click(this, window, cx));
        })
}

/// A `label: value` single-choice dropdown (Sort by / View): the trigger
/// shows the active value, the active item carries the check.
// A menu builder needs the trigger identity, the choice list AND the
// handler; a params struct would hide the call sites' meaning without
// shrinking the surface.
#[allow(clippy::too_many_arguments)]
pub fn menu_select<V: 'static>(
    id: &'static str,
    label: &str,
    icon_name: &str,
    value: &str,
    options: &[&str],
    active: usize,
    open: bool,
    on_open_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    view: &WeakEntity<V>,
    on_pick: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    let trigger = menu_trigger(id, format!("{label}: {value}"), icon_name);
    let menu = MaterialMenu::new(format!("{id}-menu")).items(options.iter().enumerate().map(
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
    let popup = MenuPopup::new(format!("{id}-popup"), trigger, menu)
        .open(open)
        .on_open_change(on_open_change);
    // Every dropdown gets the M3E menu entrance: fade + a springy drop
    // that overshoots past its anchor on the bouncy spatial token — no
    // dead pops anywhere in the launcher.
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(240)).with_easing(
        crate::xml::motion::easing(crate::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL),
    );
    div()
        .with_animation(
            SharedString::from(format!("{id}-menu-enter").leak()),
            anim,
            |el, d| {
                // Unclamped d: the bezier overshoots past 1.0 (the bounce).
                el.opacity(d.clamp(0.0, 1.0)).mt(px(-6.0 * (1.0 - d)))
            },
        )
        .child(popup)
        .into_any_element()
}
