//! The launcher's GUI library — design tokens plus one canonical widget per
//! visual pattern (badges, chips, rows, block cards, menu triggers, empty
//! states).
//!
//! Every surface — topbar, Discover, Settings, dialogs — builds from these
//! parts, so the app shares a single anatomy instead of per-screen
//! hand-rolled div chains. This module owns nothing but look; behavior
//! stays with the screens.

pub mod tokens;
pub mod widgets;

pub mod progress;
pub mod symbols;

pub use symbols::{button_icon, hex_rgba, role_icon, symbol};
