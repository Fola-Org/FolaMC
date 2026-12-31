//! Declarative XML screens for FolaMC's Material 3 Expressive UI.
//!
//! A screen is an XML file placed next to the Rust view that owns it
//! (`loginscreen.xml` beside `loginscreen/mod.rs`, `startupscreen.xml` beside
//! `ui/root.rs`, ...). The file describes layout, hierarchy, text, icons,
//! tonal surfaces and motion; Rust keeps behavior.
//!
//! # Reading a screen
//!
//! ```ignore
//! use folamc_ui_kit::xml::XmlScreen;
//!
//! let mut screen = XmlScreen::parse(include_str!("loginscreen.xml"))
//!     .unwrap_or_default();
//! screen.slot("microsoft-button", my_button.into_any_element());
//! screen.set("login.morph", 0.4);
//! let element = screen.render(window, cx);
//! ```
//!
//! # The XML vocabulary
//!
//! Everything is a `<div>` — the universal node — specialized by attributes:
//!
//! | attribute | meaning |
//! | --- | --- |
//! | `text="..."` | text content |
//! | `icon="symbol"` | a Material Symbol leading the text |
//! | `slot="id"` | a host-supplied element (`XmlScreen::slot`; `XmlScreen::hide_slot` takes the node out of the layout) |
//! | `spacer="true"` | an empty flexible spacer |
//! | `role="HeadlineSmall"` | an M3 type role |
//! | `tonal="SURFACE_CONTAINER_HIGH"` | an M3 tonal surface |
//! | `on="ON_SURFACE"` / `on_hex="CFC6FF"` | text color |
//! | `flex="row"` / `"column"` | direction (children default to column) |
//! | `items="center"`, `justify="between"` | alignment |
//! | `gap`, `padding`, `width`, `height`, `radius` | geometry, in px |
//! | `animate="id"` | a self-timed `<Animate>` on mount |
//! | `transition="id"` | a host-driven `<Transition>` |
//!
//! # Motion
//!
//! Every screen declares its tokens inline (`<Motion><Token/></Motion>`) and
//! references them from `<Animate>` and `<Transition>` definitions. The four
//! M3 Expressive tokens — `expressive_fast_spatial`,
//! `expressive_default_spatial`, `expressive_slow_spatial` and
//! `expressive_fast_effects` — are built in; a file only has to declare the
//! ones it overrides.
//!
//! - `<Animate id token delay opacity offset_y .../>` — GPUI's
//!   `with_animation` samples the token's bezier over its duration and
//!   interpolates the listed properties (self-timed entrances).
//! - `<Transition id token opacity height radius .../>` — the owning view
//!   publishes a 0..1 progress with [`XmlScreen::set`] and the renderer
//!   applies the interpolation at that value (host-driven morphs).

pub mod motion;
mod render;
mod schema;

pub use render::XmlScreen;
pub use schema::{AnimateDoc, MotionDoc, NodeDoc, ScreenDoc, TokenDoc, TransitionDoc};
