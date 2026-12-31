//! The XML screen renderer: a deserialized [`ScreenDoc`] becomes GPUI
//! `div()` builder chains, with every animated node wrapped in
//! `.with_animation()` on its M3 Expressive token.
//!
//! Every length a screen names — a gap, a padding, a size, a text size, a
//! corner, an animated offset — is in design pixels and goes through
//! [`crate::scale::sx`], so a screen follows Compact UI with the rest of
//! the launcher (the login welcome card is drawn from one).
//!
//! Two motion channels exist, mirroring the two inline definition elements:
//!
//! - `<Animate>` — self-timed. The node is wrapped in GPUI's animation
//!   element, which samples the token's bezier over its duration and hands
//!   the eased progress to a closure that interpolates the listed properties.
//! - `<Transition>` — host-timed. The owning view samples a spring (or any
//!   progress) and publishes it with [`XmlScreen::set`]; the renderer applies
//!   the same interpolation at that progress. Use it for morphs the view
//!   already drives, like the login card's height/radius.
//!
//! Interactive widgets (buttons with handlers, text fields) are supplied by
//! the host through [`XmlScreen::slot`], so the XML owns layout, hierarchy and
//! motion while Rust keeps behavior.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;

use super::motion::{self, MotionToken};
use super::schema::{AnimateDoc, NodeDoc, ScreenDoc, TokenDoc, TransitionDoc};
use crate::gui::symbols::role_icon;
use crate::scale::sx;
use crate::gui::widgets::m3_type;

/// A parsed XML screen, ready to render.
pub struct XmlScreen {
    doc: ScreenDoc,
    tokens: HashMap<String, MotionToken>,
    animates: HashMap<String, AnimateDoc>,
    transitions: HashMap<String, TransitionDoc>,
    /// Host-published transition progress, keyed by `<Transition id>`.
    channels: HashMap<String, f32>,
    /// What the host supplied for each `slot="..."`: the element to render,
    /// or `None` for a slot it took out of the layout ([`XmlScreen::hide_slot`]).
    /// Each entry is removed by the render that places it, so the host
    /// supplies its slots again every frame.
    slots: HashMap<String, Option<AnyElement>>,
}

impl Default for XmlScreen {
    fn default() -> Self {
        Self {
            doc: ScreenDoc::default(),
            tokens: HashMap::new(),
            animates: HashMap::new(),
            transitions: HashMap::new(),
            channels: HashMap::new(),
            slots: HashMap::new(),
        }
    }
}

impl XmlScreen {
    /// Deserialize a screen from its XML source.
    ///
    /// Unknown tokens fall back to the built-in table, so a screen only has
    /// to declare the tokens it overrides.
    pub fn parse(xml: &str) -> Result<Self, String> {
        let doc: ScreenDoc = quick_xml::de::from_str(xml).map_err(|e| e.to_string())?;
        let mut tokens: HashMap<String, MotionToken> = HashMap::new();
        for (name, token) in motion::BUILTIN_TOKENS {
            tokens.insert(name.to_string(), token);
        }
        for token in &doc.motion.token {
            if let Some(parsed) = parse_token(token) {
                tokens.insert(token.name.clone(), parsed);
            }
        }
        let animates = doc
            .animate
            .iter()
            .map(|spec| (spec.id.clone(), spec.clone()))
            .collect();
        let transitions = doc
            .transition
            .iter()
            .map(|spec| (spec.id.clone(), spec.clone()))
            .collect();
        Ok(Self {
            doc,
            tokens,
            animates,
            transitions,
            channels: HashMap::new(),
            slots: HashMap::new(),
        })
    }

    /// The screen's `name` attribute.
    pub fn name(&self) -> &str {
        &self.doc.name
    }

    /// Publish a `<Transition>` progress value (0.0 = start, 1.0 = end).
    pub fn set(&mut self, id: impl Into<String>, progress: f32) {
        self.channels.insert(id.into(), progress.clamp(0.0, 1.0));
    }

    /// Supply the element a `slot="..."` node renders.
    pub fn slot(&mut self, id: impl Into<String>, element: AnyElement) {
        self.slots.insert(id.into(), Some(element));
    }

    /// Take a `slot="..."` node out of the layout: it renders with
    /// `display: none`. A slot node is a `div` of its own, so a hidden
    /// element handed to [`slot`](Self::slot) would only leave that div
    /// empty — still a flex item, and the gap of the column it sits in
    /// would open a hole where it stands.
    pub fn hide_slot(&mut self, id: impl Into<String>) {
        self.slots.insert(id.into(), None);
    }

    /// Render the screen.
    pub fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let mut root = div().size_full();
        match self.doc.align.as_str() {
            "center" => root = root.flex().items_center().justify_center(),
            "start" => root = root.flex().flex_col(),
            _ => {}
        }
        if let Some(role) = color_role(&self.doc.background) {
            root = root.bg(color(role));
        }
        let children = self.doc.div.clone();
        for child in &children {
            root = root.child(self.node(child, window, cx));
        }
        root.into_any_element()
    }

    fn token(&self, name: &str) -> MotionToken {
        self.tokens
            .get(name)
            .copied()
            .or_else(|| motion::token(name))
            .unwrap_or(motion::EXPRESSIVE_DEFAULT_SPATIAL)
    }

    fn node(&mut self, node: &NodeDoc, window: &mut Window, cx: &mut App) -> AnyElement {
        let node = node.clone();
        let mut el = div();

        // Layout.
        match node.flex.as_str() {
            "row" => el = el.flex().flex_row(),
            "column" => el = el.flex().flex_col(),
            _ => {
                if !node.div.is_empty() {
                    el = el.flex().flex_col();
                }
            }
        }
        match node.items.as_str() {
            "start" => el = el.items_start(),
            "center" => el = el.items_center(),
            "end" => el = el.items_end(),
            "stretch" => el = el.items_stretch(),
            "baseline" => el = el.items_baseline(),
            _ => {}
        }
        match node.justify.as_str() {
            "start" => el = el.justify_start(),
            "center" => el = el.justify_center(),
            "end" => el = el.justify_end(),
            "between" => el = el.justify_between(),
            "around" => el = el.justify_around(),
            "evenly" => el = el.justify_evenly(),
            _ => {}
        }
        if let Some(gap) = node.number(&node.gap) {
            el = el.gap(sx(gap));
        }
        if let Some(padding) = node.number(&node.padding) {
            el = el.p(sx(padding));
        }
        if let Some(padding) = node.number(&node.padding_x) {
            el = el.px(sx(padding));
        }
        if let Some(padding) = node.number(&node.padding_y) {
            el = el.py(sx(padding));
        }
        if let Some(width) = node.number(&node.width) {
            el = el.w(sx(width));
        }
        if let Some(height) = node.number(&node.height) {
            el = el.h(sx(height));
        }
        if let Some(size) = node.number(&node.size) {
            el = el.size(sx(size));
        }
        if let Some(min_height) = node.number(&node.min_height) {
            el = el.min_h(sx(min_height));
        }
        if let Some(min_width) = node.number(&node.min_width) {
            el = el.min_w(sx(min_width));
        }
        if let Some(max_width) = node.number(&node.max_width) {
            el = el.max_w(sx(max_width));
        }
        if let Some(grow) = node.number(&node.grow) {
            if grow > 0.0 {
                el = el.flex_grow(grow).min_w_0();
            }
        }
        if let Some(margin) = node.number(&node.margin_top) {
            el = el.mt(sx(margin));
        }
        if let Some(margin) = node.number(&node.margin_bottom) {
            el = el.mb(sx(margin));
        }
        if node.radius.trim().eq_ignore_ascii_case("full") {
            el = el.rounded_full();
        } else if let Some(radius) = node.number(&node.radius) {
            el = el.rounded(sx(radius));
        }
        if NodeDoc::flag(&node.clip) || NodeDoc::flag(&node.overflow) {
            el = el.overflow_hidden();
        }
        if NodeDoc::flag(&node.truncate) {
            el = el.truncate();
        }
        if let Some(opacity) = node.number(&node.opacity) {
            el = el.opacity(opacity.clamp(0.0, 1.0));
        }
        if NodeDoc::flag(&node.spacer) {
            el = el.flex_1().min_h_0();
        }

        // Paint: tonal surface, then text color, then the type role.
        if let Some(role) = color_role(&node.tonal) {
            el = el.bg(color(role));
        } else if let Some(hex) = parse_hex(&node.tonal_hex) {
            el = el.bg(crate::gui::symbols::hex_rgba(hex, 1.0));
        }
        let text_color = color_role(&node.on)
            .map(color)
            .or_else(|| parse_hex(&node.on_hex).map(|hex| crate::gui::symbols::hex_rgba(hex, 1.0)));

        if let Some(role) = type_role(&node.role) {
            el = m3_type(el, role);
        }
        if let Some(size) = node.number(&node.text_size) {
            el = el.text_size(sx(size));
        }
        if let Some(height) = node.number(&node.line_height) {
            el = el.line_height(sx(height));
        }
        el = match node.weight.as_str() {
            "medium" => el.font_weight(FontWeight::MEDIUM),
            "semibold" => el.font_weight(FontWeight::SEMIBOLD),
            "bold" => el.font_weight(FontWeight::BOLD),
            _ => el,
        };
        if let Some(text_color) = text_color {
            el = el.text_color(text_color);
        }

        // Icon, children, text, slot — icon first so it leads the text.
        if !node.icon.is_empty() {
            let size = node.number(&node.icon_size).unwrap_or(20.0);
            let role = color_role(&node.on).unwrap_or(ColorRole::ON_SURFACE_VARIANT);
            el = el.child(role_icon(&node.icon, size, role));
        }
        let children = node.div.clone();
        for child in &children {
            el = el.child(self.node(child, window, cx));
        }
        if !node.text.is_empty() {
            el = el.child(node.text.clone());
        }
        if !node.slot.is_empty() {
            if let Some(filled) = self.slots.remove(&node.slot) {
                el = match filled {
                    Some(element) => el.child(element),
                    None => el.hidden(),
                };
            }
        }

        // Motion.
        if !node.animate.is_empty() {
            if let Some(spec) = self.animates.get(&node.animate).cloned() {
                return self.animate(el, &spec);
            }
        }
        if !node.transition.is_empty() {
            if let Some(spec) = self.transitions.get(&node.transition).cloned() {
                el = apply_transition(el, &spec, self.channels.get(&spec.id).copied());
            }
        }
        el.into_any_element()
    }

    /// Wrap a node in GPUI's animation element on its M3 Expressive token.
    fn animate(&self, el: Div, spec: &AnimateDoc) -> AnyElement {
        let token = self.token(&spec.token);
        let animation = Animation::new(Duration::from_millis(token.duration_ms))
            .with_easing(motion::easing(token));
        let opacity = spec.opacity();
        let offset_x = spec.offset_x();
        let offset_y = spec.offset_y();
        let radius = spec.radius();
        let width = spec.width();
        let height = spec.height();
        let delay_gate = delay_gate(spec.delay_ms(), token.duration_ms);

        el.with_animation(spec.id.clone(), animation, move |el, delta| {
            let t = if delay_gate > 0.0 {
                ((delta - delay_gate) / (1.0 - delay_gate)).clamp(0.0, 1.0)
            } else {
                delta
            };
            let mut el = el;
            if let Some((from, to)) = opacity {
                el = el.opacity((from + (to - from) * t).clamp(0.0, 1.0));
            }
            if let Some((from, to)) = offset_x {
                el = el.ml(sx(from + (to - from) * t));
            }
            if let Some((from, to)) = offset_y {
                el = el.mt(sx(from + (to - from) * t));
            }
            if let Some((from, to)) = radius {
                el = el.rounded(sx((from + (to - from) * t).max(0.0)));
            }
            if let Some((from, to)) = width {
                el = el.w(sx((from + (to - from) * t).max(1.0)));
            }
            if let Some((from, to)) = height {
                el = el.h(sx((from + (to - from) * t).max(1.0)));
            }
            el
        })
        .into_any_element()
    }
}

/// Apply a host-driven transition at `progress`.
fn apply_transition(el: Div, spec: &TransitionDoc, progress: Option<f32>) -> Div {
    let t = progress.unwrap_or(0.0).clamp(0.0, 1.0);
    let mut el = el;
    if let Some((from, to)) = spec.opacity() {
        el = el.opacity((from + (to - from) * t).clamp(0.0, 1.0));
    }
    if let Some((from, to)) = spec.offset_x() {
        el = el.ml(sx(from + (to - from) * t));
    }
    if let Some((from, to)) = spec.offset_y() {
        el = el.mt(sx(from + (to - from) * t));
    }
    if let Some((from, to)) = spec.radius() {
        el = el.rounded(sx((from + (to - from) * t).max(0.0)));
    }
    if let Some((from, to)) = spec.width() {
        el = el.w(sx((from + (to - from) * t).max(1.0)));
    }
    if let Some((from, to)) = spec.height() {
        el = el.h(sx((from + (to - from) * t).max(1.0)));
    }
    el
}

/// The share of an animation's run consumed by its delay, as a 0..1 gate.
fn delay_gate(delay_ms: u64, duration_ms: u64) -> f32 {
    if delay_ms == 0 || duration_ms == 0 {
        return 0.0;
    }
    (delay_ms as f32 / (delay_ms + duration_ms) as f32).clamp(0.0, 0.9)
}

/// Build a token from a `<Token/>` declaration, filling gaps from the
/// built-in table so a file may override only the duration, for example.
fn parse_token(doc: &TokenDoc) -> Option<MotionToken> {
    let fallback = motion::token(&doc.name).unwrap_or(motion::EXPRESSIVE_DEFAULT_SPATIAL);
    let duration_ms = doc
        .duration
        .trim()
        .parse::<u64>()
        .unwrap_or(fallback.duration_ms);
    let bezier = parse_bezier(&doc.bezier).unwrap_or(fallback.bezier);
    let (spring_response_ms, spring_damping) =
        parse_spring(&doc.spring).unwrap_or((fallback.spring_response_ms, fallback.spring_damping));
    Some(MotionToken {
        duration_ms,
        bezier,
        spring_response_ms,
        spring_damping,
    })
}

fn parse_bezier(value: &str) -> Option<[f32; 4]> {
    let mut parts = value.split(',').map(|p| p.trim().parse::<f32>());
    let x1 = parts.next()?.ok()?;
    let y1 = parts.next()?.ok()?;
    let x2 = parts.next()?.ok()?;
    let y2 = parts.next()?.ok()?;
    Some([x1, y1, x2, y2])
}

fn parse_spring(value: &str) -> Option<(u64, f32)> {
    let mut parts = value.split(',').map(|p| p.trim());
    let response = parts.next()?.parse::<u64>().ok()?;
    let damping = parts.next()?.parse::<f32>().ok()?;
    Some((response, damping))
}

/// `RRGGBB` (with or without a leading `#`).
fn parse_hex(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 {
        return None;
    }
    u32::from_str_radix(value, 16).ok()
}

/// Map an M3 color role name onto the kit's `ColorRole`.
fn color_role(name: &str) -> Option<ColorRole> {
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "PRIMARY" => ColorRole::PRIMARY,
        "ON_PRIMARY" => ColorRole::ON_PRIMARY,
        "PRIMARY_CONTAINER" => ColorRole::PRIMARY_CONTAINER,
        "ON_PRIMARY_CONTAINER" => ColorRole::ON_PRIMARY_CONTAINER,
        "SECONDARY" => ColorRole::SECONDARY,
        "ON_SECONDARY" => ColorRole::ON_SECONDARY,
        "SECONDARY_CONTAINER" => ColorRole::SECONDARY_CONTAINER,
        "ON_SECONDARY_CONTAINER" => ColorRole::ON_SECONDARY_CONTAINER,
        "TERTIARY" => ColorRole::TERTIARY,
        "ON_TERTIARY" => ColorRole::ON_TERTIARY,
        "TERTIARY_CONTAINER" => ColorRole::TERTIARY_CONTAINER,
        "ON_TERTIARY_CONTAINER" => ColorRole::ON_TERTIARY_CONTAINER,
        "ERROR" => ColorRole::ERROR,
        "ON_ERROR" => ColorRole::ON_ERROR,
        "ERROR_CONTAINER" => ColorRole::ERROR_CONTAINER,
        "ON_ERROR_CONTAINER" => ColorRole::ON_ERROR_CONTAINER,
        "SURFACE" => ColorRole::SURFACE,
        "ON_SURFACE" => ColorRole::ON_SURFACE,
        "ON_SURFACE_VARIANT" => ColorRole::ON_SURFACE_VARIANT,
        "SURFACE_VARIANT" => ColorRole::SURFACE_VARIANT,
        "SURFACE_DIM" => ColorRole::SURFACE_DIM,
        "SURFACE_BRIGHT" => ColorRole::SURFACE_BRIGHT,
        "SURFACE_CONTAINER_LOWEST" => ColorRole::SURFACE_CONTAINER_LOWEST,
        "SURFACE_CONTAINER_LOW" => ColorRole::SURFACE_CONTAINER_LOW,
        "SURFACE_CONTAINER" => ColorRole::SURFACE_CONTAINER,
        "SURFACE_CONTAINER_HIGH" => ColorRole::SURFACE_CONTAINER_HIGH,
        "SURFACE_CONTAINER_HIGHEST" => ColorRole::SURFACE_CONTAINER_HIGHEST,
        "OUTLINE" => ColorRole::OUTLINE,
        "OUTLINE_VARIANT" => ColorRole::OUTLINE_VARIANT,
        "INVERSE_SURFACE" => ColorRole::INVERSE_SURFACE,
        "INVERSE_ON_SURFACE" => ColorRole::INVERSE_ON_SURFACE,
        "INVERSE_PRIMARY" => ColorRole::INVERSE_PRIMARY,
        "SCRIM" => ColorRole::SCRIM,
        "SHADOW" => ColorRole::SHADOW,
        _ => return None,
    })
}

/// Map an M3 type role name onto the kit's `TypeRole`.
fn type_role(name: &str) -> Option<TypeRole> {
    Some(match name.trim() {
        "DisplayLarge" => TypeRole::DisplayLarge,
        "DisplayMedium" => TypeRole::DisplayMedium,
        "DisplaySmall" => TypeRole::DisplaySmall,
        "HeadlineLarge" => TypeRole::HeadlineLarge,
        "HeadlineMedium" => TypeRole::HeadlineMedium,
        "HeadlineSmall" => TypeRole::HeadlineSmall,
        "TitleLarge" => TypeRole::TitleLarge,
        "TitleMedium" => TypeRole::TitleMedium,
        "TitleSmall" => TypeRole::TitleSmall,
        "BodyLarge" => TypeRole::BodyLarge,
        "BodyMedium" => TypeRole::BodyMedium,
        "BodySmall" => TypeRole::BodySmall,
        "LabelLarge" => TypeRole::LabelLarge,
        "LabelMedium" => TypeRole::LabelMedium,
        "LabelSmall" => TypeRole::LabelSmall,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    // `use gpui_kit::*` (inherited via `use super::*`) glob-imports GPUI's
    // `test` attribute macro, which shadows Rust's built-in `#[test]` and
    // then re-expands itself until rustc blows its stack (upstream's own
    // note in gpui-kit's lib.rs: test modules should import Kit types
    // explicitly). So this module imports only what it uses — no globs.
    use super::{motion, parse_hex, NodeDoc, XmlScreen};

    #[test]
    fn parses_a_screen_with_inline_tokens_and_animations() {
        let xml = r#"<Screen name="demo" align="center" background="SURFACE">
            <Motion>
                <Token name="expressive_fast_spatial" duration="350" bezier="0.42,1.67,0.21,0.90" spring="350,0.80"/>
            </Motion>
            <Animate id="demo.pop" token="expressive_fast_spatial" opacity="0:1" offset_y="12:0"/>
            <Transition id="demo.morph" token="expressive_slow_spatial" height="460:640" radius="24:32"/>
            <div id="card" width="560" height="460" radius="24" tonal="SURFACE_CONTAINER_HIGH" flex="column" gap="16" padding="32" animate="demo.pop">
                <div text="Sign in to play" role="HeadlineSmall" on="ON_SURFACE"/>
                <div flex="row" gap="10" items="center">
                    <div icon="account_circle" icon_size="21"/>
                    <div text="Microsoft account" role="LabelLarge" on_hex="CFC6FF"/>
                </div>
                <div spacer="true"/>
                <div slot="actions"/>
            </div>
        </Screen>"#;
        let screen = XmlScreen::parse(xml).expect("screen parses");
        assert_eq!(screen.name(), "demo");
        assert!(screen.animates.contains_key("demo.pop"));
        assert!(screen.transitions.contains_key("demo.morph"));
        assert_eq!(screen.doc.div.len(), 1);
        assert_eq!(screen.doc.div[0].div.len(), 4);
        // The file's token declaration overrides the built-in duration.
        assert_eq!(screen.token("expressive_fast_spatial").duration_ms, 350);
    }

    #[test]
    fn missing_tokens_fall_back_to_the_builtin_table() {
        let xml = r#"<Screen name="minimal"><div text="Hello"/></Screen>"#;
        let screen = XmlScreen::parse(xml).expect("screen parses");
        assert_eq!(
            screen.token("expressive_slow_spatial"),
            motion::EXPRESSIVE_SLOW_SPATIAL
        );
        assert_eq!(
            screen.token("unknown_token"),
            motion::EXPRESSIVE_DEFAULT_SPATIAL
        );
    }

    #[test]
    fn rejects_malformed_xml() {
        assert!(XmlScreen::parse("<Screen><div></Screen>").is_err());
    }

    #[test]
    fn hex_roles_and_flags_parse() {
        assert_eq!(parse_hex("CFC6FF"), Some(0xCFC6FF));
        assert_eq!(parse_hex("#CFC6FF"), Some(0xCFC6FF));
        assert_eq!(parse_hex("nope"), None);
        assert!(NodeDoc::flag("true"));
        assert!(!NodeDoc::flag("false"));
        assert_eq!(NodeDoc::span("0:1"), Some((0.0, 1.0)));
        assert_eq!(NodeDoc::span("bad"), None);
    }
}
