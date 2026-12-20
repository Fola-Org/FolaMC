//! Material Symbol + icon + color helpers for the GUI library.
//!
//! One resolution path for every surface: icons resolve through the catalog
//! once (with a logged fallback), `role_icon` tints standalone icons with an
//! M3 color role, and `button_icon` relies on MaterialButton to supply the
//! content color from its own palette.

use gpui_kit::*;
use gpui_kit_material::icons::{Icon as MaterialIcon, Symbol};
use gpui_kit_material::prelude::*;

/// Resolve a Material Symbol by upstream name, falling back to any catalog
/// symbol if a name is unavailable in the pinned font catalog.
pub fn symbol(name: &str) -> Symbol {
    Symbol::named(name).unwrap_or_else(|| {
        tracing::warn!("Material symbol `{name}` is not in the catalog");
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
