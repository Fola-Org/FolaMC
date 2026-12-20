//! The typed shape of a declarative XML screen.
//!
//! `quick-xml` + `serde` deserialize a screen file straight into these
//! structs. Every XML attribute is read as a string and converted by the
//! renderer, so a malformed number is reported with the attribute and screen
//! it came from instead of failing the whole parse.
//!
//! The XML keeps a single child element name — `<div>` — so child order (which
//! is layout order) survives deserialization: serde collects repeated
//! elements into one `Vec` in document order, while different element names
//! would land in unrelated fields and lose their interleaving. Text, icons,
//! spacers and slots are therefore *attributes* of a `<div>` (`text=`,
//! `icon=`, `spacer=`, `slot=`), not separate elements.

use serde::Deserialize;

/// The root `<Screen>` element.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "Screen")]
pub struct ScreenDoc {
    /// Screen id, for diagnostics.
    #[serde(rename = "@name", default)]
    pub name: String,
    /// Root alignment: `center`, `start`, `stretch`.
    #[serde(rename = "@align", default)]
    pub align: String,
    /// Root background, as an M3 color role name.
    #[serde(rename = "@background", default)]
    pub background: String,
    /// Inline motion token declarations (`<Motion><Token/></Motion>`).
    #[serde(rename = "Motion", default)]
    pub motion: MotionDoc,
    /// One-shot, self-timed entrances.
    #[serde(rename = "Animate", default)]
    pub animate: Vec<AnimateDoc>,
    /// Host-driven state transitions (a morph the owning view samples).
    #[serde(rename = "Transition", default)]
    pub transition: Vec<TransitionDoc>,
    /// The screen body, in document order.
    #[serde(rename = "div", default)]
    pub div: Vec<NodeDoc>,
}

/// `<Motion>` — the token table a screen ships with.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "Motion")]
pub struct MotionDoc {
    #[serde(rename = "Token", default)]
    pub token: Vec<TokenDoc>,
}

/// `<Token name duration bezier spring/>`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename = "Token")]
pub struct TokenDoc {
    #[serde(rename = "@name", default)]
    pub name: String,
    /// Duration in milliseconds.
    #[serde(rename = "@duration", default)]
    pub duration: String,
    /// `x1,y1,x2,y2`.
    #[serde(rename = "@bezier", default)]
    pub bezier: String,
    /// `response_ms,damping`.
    #[serde(rename = "@spring", default)]
    pub spring: String,
}

/// A property range written as `from:to` (for example `opacity="0:1"`).
pub type Span = Option<(f32, f32)>;

/// `<Animate id token delay opacity offset_x offset_y radius width height/>`.
///
/// A self-timed entrance: the renderer wraps the node in GPUI's
/// `with_animation` and interpolates every listed property over the token's
/// duration. One `<Animate>` per node — a node's properties share one clock,
/// exactly like an M3 motion spec.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "Animate")]
pub struct AnimateDoc {
    #[serde(rename = "@id", default)]
    pub id: String,
    /// Token name; falls back to `expressive_default_spatial`.
    #[serde(rename = "@token", default)]
    pub token: String,
    /// Delay in milliseconds before the curve starts.
    #[serde(rename = "@delay", default)]
    pub delay: String,
    #[serde(rename = "@opacity", default)]
    pub opacity: String,
    #[serde(rename = "@offset_x", default)]
    pub offset_x: String,
    #[serde(rename = "@offset_y", default)]
    pub offset_y: String,
    #[serde(rename = "@radius", default)]
    pub radius: String,
    #[serde(rename = "@width", default)]
    pub width: String,
    #[serde(rename = "@height", default)]
    pub height: String,
}

/// `<Transition id token opacity offset_x offset_y radius width height/>`.
///
/// The host-driven counterpart of [`AnimateDoc`]: the owning view samples a
/// spring (or any progress value) and publishes it with
/// [`crate::xml::XmlScreen::set`]; the renderer applies the interpolation at
/// that progress instead of running its own clock.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "Transition")]
pub struct TransitionDoc {
    #[serde(rename = "@id", default)]
    pub id: String,
    #[serde(rename = "@token", default)]
    pub token: String,
    #[serde(rename = "@opacity", default)]
    pub opacity: String,
    #[serde(rename = "@offset_x", default)]
    pub offset_x: String,
    #[serde(rename = "@offset_y", default)]
    pub offset_y: String,
    #[serde(rename = "@radius", default)]
    pub radius: String,
    #[serde(rename = "@width", default)]
    pub width: String,
    #[serde(rename = "@height", default)]
    pub height: String,
}

/// One `<div>` node — the universal layout, text, icon, spacer and slot
/// element of the XML UI.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename = "div")]
pub struct NodeDoc {
    /// Element id (also the animation channel when `animate` is set).
    #[serde(rename = "@id", default)]
    pub id: String,

    // ── content ────────────────────────────────────────────────────────────
    /// Text content. Empty = no text.
    #[serde(rename = "@text", default)]
    pub text: String,
    /// Material Symbol name, rendered before the text.
    #[serde(rename = "@icon", default)]
    pub icon: String,
    /// Host-provided element id (`XmlScreen::slot`).
    #[serde(rename = "@slot", default)]
    pub slot: String,
    /// `true` = an empty flexible spacer.
    #[serde(rename = "@spacer", default)]
    pub spacer: String,

    // ── layout ─────────────────────────────────────────────────────────────
    /// `row` | `column` (a node with children defaults to `column`).
    #[serde(rename = "@flex", default)]
    pub flex: String,
    /// `start` | `center` | `end` | `stretch` | `baseline`.
    #[serde(rename = "@items", default)]
    pub items: String,
    /// `start` | `center` | `end` | `between` | `around` | `evenly`.
    #[serde(rename = "@justify", default)]
    pub justify: String,
    #[serde(rename = "@gap", default)]
    pub gap: String,
    #[serde(rename = "@padding", default)]
    pub padding: String,
    #[serde(rename = "@padding_x", default)]
    pub padding_x: String,
    #[serde(rename = "@padding_y", default)]
    pub padding_y: String,
    #[serde(rename = "@width", default)]
    pub width: String,
    #[serde(rename = "@height", default)]
    pub height: String,
    #[serde(rename = "@size", default)]
    pub size: String,
    #[serde(rename = "@min_height", default)]
    pub min_height: String,
    /// Minimum width in px (a flex child's floor).
    #[serde(rename = "@min_width", default)]
    pub min_width: String,
    #[serde(rename = "@max_width", default)]
    pub max_width: String,
    /// `1` = grow to fill the remaining space.
    #[serde(rename = "@grow", default)]
    pub grow: String,
    #[serde(rename = "@margin_top", default)]
    pub margin_top: String,
    #[serde(rename = "@margin_bottom", default)]
    pub margin_bottom: String,
    /// Corner radius in px, or `full`.
    #[serde(rename = "@radius", default)]
    pub radius: String,
    /// `true` = clip children to the rounded bounds (`overflow` is an alias).
    #[serde(rename = "@clip", default)]
    pub clip: String,
    #[serde(rename = "@overflow", default)]
    pub overflow: String,
    /// `true` = single line, ellipsized.
    #[serde(rename = "@truncate", default)]
    pub truncate: String,
    /// Static opacity multiplier.
    #[serde(rename = "@opacity", default)]
    pub opacity: String,

    // ── paint ──────────────────────────────────────────────────────────────
    /// Background as an M3 color role name.
    #[serde(rename = "@tonal", default)]
    pub tonal: String,
    /// Background as `RRGGBB`.
    #[serde(rename = "@tonal_hex", default)]
    pub tonal_hex: String,
    /// Text color as an M3 color role name.
    #[serde(rename = "@on", default)]
    pub on: String,
    /// Text color as `RRGGBB`.
    #[serde(rename = "@on_hex", default)]
    pub on_hex: String,
    /// M3 type role (`HeadlineSmall`, `BodyMedium`, `LabelLarge`, ...).
    #[serde(rename = "@role", default)]
    pub role: String,
    /// Font size in px; overrides the type role's size.
    #[serde(rename = "@text_size", default)]
    pub text_size: String,
    /// Line height in px; overrides the type role's line height.
    #[serde(rename = "@line_height", default)]
    pub line_height: String,
    /// `normal` | `medium` | `semibold` | `bold`.
    #[serde(rename = "@weight", default)]
    pub weight: String,
    /// Icon size in px (default 20).
    #[serde(rename = "@icon_size", default)]
    pub icon_size: String,

    // ── motion ─────────────────────────────────────────────────────────────
    /// Id of an `<Animate>` definition applied on mount.
    #[serde(rename = "@animate", default)]
    pub animate: String,
    /// Id of a `<Transition>` definition driven by the host.
    #[serde(rename = "@transition", default)]
    pub transition: String,

    /// Child nodes, in document order.
    #[serde(default)]
    pub div: Vec<NodeDoc>,
}

impl NodeDoc {
    /// Numeric attribute helper: `None` when absent or unparsable.
    pub fn number(&self, value: &str) -> Option<f32> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        value.parse::<f32>().ok()
    }

    /// `from:to` attribute helper.
    pub fn span(value: &str) -> Span {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let (from, to) = value.split_once(':')?;
        match (from.trim().parse::<f32>(), to.trim().parse::<f32>()) {
            (Ok(from), Ok(to)) => Some((from, to)),
            _ => None,
        }
    }

    /// Boolean attribute helper (`true`/`1`).
    pub fn flag(value: &str) -> bool {
        matches!(value.trim(), "true" | "1" | "yes")
    }
}

impl AnimateDoc {
    pub fn opacity(&self) -> Span {
        NodeDoc::span(&self.opacity)
    }
    pub fn offset_x(&self) -> Span {
        NodeDoc::span(&self.offset_x)
    }
    pub fn offset_y(&self) -> Span {
        NodeDoc::span(&self.offset_y)
    }
    pub fn radius(&self) -> Span {
        NodeDoc::span(&self.radius)
    }
    pub fn width(&self) -> Span {
        NodeDoc::span(&self.width)
    }
    pub fn height(&self) -> Span {
        NodeDoc::span(&self.height)
    }
    pub fn delay_ms(&self) -> u64 {
        self.delay.trim().parse::<u64>().unwrap_or(0)
    }
}

impl TransitionDoc {
    pub fn opacity(&self) -> Span {
        NodeDoc::span(&self.opacity)
    }
    pub fn offset_x(&self) -> Span {
        NodeDoc::span(&self.offset_x)
    }
    pub fn offset_y(&self) -> Span {
        NodeDoc::span(&self.offset_y)
    }
    pub fn radius(&self) -> Span {
        NodeDoc::span(&self.radius)
    }
    pub fn width(&self) -> Span {
        NodeDoc::span(&self.width)
    }
    pub fn height(&self) -> Span {
        NodeDoc::span(&self.height)
    }
}
