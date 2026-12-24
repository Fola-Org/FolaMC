//! Material Symbol + icon + color helpers for the GUI library.
//!
//! One resolution path for every surface: icons resolve through the catalog
//! once (with a logged fallback), `role_icon` tints standalone icons with an
//! M3 color role, and `button_icon` relies on MaterialButton to supply the
//! content color from its own palette.

use gpui_kit::*;
use gpui_kit_material::icons::{Icon as MaterialIcon, Symbol};
use gpui_kit_material::prelude::*;

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// Symbol names the fallback already warned about. The fallback icon is
/// requested EVERY render frame, so a name missing from the pinned catalog
/// used to log the same warning line dozens of times per second (the
/// `cube` wall: 80+ lines while one dialog was open). Each name warns
/// exactly once per run instead.
static WARNED_NAMES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// Resolve a Material Symbol by upstream name, falling back to any catalog
/// symbol if a name is unavailable in the pinned font catalog.
pub fn symbol(name: &str) -> Symbol {
    Symbol::named(name).unwrap_or_else(|| {
        let first_warn = WARNED_NAMES
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .map(|mut seen| seen.insert(name.to_string()))
            .unwrap_or(true);
        if first_warn {
            tracing::warn!("Material symbol `{name}` is not in the catalog");
        }
        Symbol::all()
            .next()
            .expect("Material Symbols catalog is non-empty")
    })
}

/// A standalone icon colored with an M3 color role.
pub fn role_icon(name: &str, size: f32, role: ColorRole) -> MaterialIcon {
    MaterialIcon::from(symbol(name))
        .size(px(size))
        .color(Hsla::from(color(role)))
}

/// An icon for a `MaterialButton`/`SplitButton`, which supplies its own
/// content color from the button's M3 palette.
pub fn button_icon(name: &str) -> MaterialIcon {
    MaterialIcon::from(symbol(name))
}

/// `0xRRGGBB` + alpha -> GPUI `Rgba`.
pub fn hex_rgba(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    rgba((hex << 8) | a)
}
