//! Design tokens for the GUI library — the spacing and corner-radius scales
//! every widget (and every consumer surface) reads from.
//!
//! Values are rem units on the Material 4pt grid; `sp()`/`radius()` convert
//! them to GPUI `Pixels` under the app font scale, so paddings and corner
//! radii stop being per-call magic numbers.

// The scale is intentionally complete — a design system, not a grab bag of
// the values used today.
#![allow(dead_code)]

// `rem()` comes from the Material kit's typography tokens; `px()`/`Pixels`
// come from the kit root.
use gpui_kit::*;
use gpui_kit_material::prelude::*;

// ─── Spacing scale (rem) ────────────────────────────────────────────────────

/// Intra-component gaps (icon ↔ text inside one row).
pub const SP_1: f32 = 4.0;
/// Between tightly related items inside one card.
pub const SP_2: f32 = 8.0;
/// Between rows / medium gaps.
pub const SP_3: f32 = 12.0;
/// Between blocks inside a pane.
pub const SP_4: f32 = 16.0;
/// Standard block padding.
pub const SP_5: f32 = 18.0;
/// Pane gutters.
pub const SP_6: f32 = 24.0;

/// Token spacing (rem) as `Pixels`.
pub fn sp(v: f32) -> Rems {
    rem(v)
}

// ─── Corner-radius scale (rem) ──────────────────────────────────────────────

/// Small controls: chips, small badges.
pub const R_CHIP: f32 = 8.0;
/// List rows and tiles.
pub const R_ROW: f32 = 14.0;
/// Block cards and dialogs.
pub const R_CARD: f32 = 20.0;
/// M3 list-item containers (the lists spec's own-container rows).
pub const R_LIST: f32 = 16.0;

/// Token corner radius (design px) as `Pixels`, following the UI's scale.
pub fn radius(v: f32) -> Pixels {
    crate::scale::sx(v)
}

// ─── M3 list metrics (m3.material.io/components/lists/specs) ───────────────

/// One-line list item height (48dp).
pub const H_LIST_1LINE: f32 = 48.0;
/// Two-line list item height (64dp).
pub const H_LIST_2LINE: f32 = 64.0;
/// The thin background sliver between a list's own-container rows — the
/// separated-container look of the spec's contained-list demos (use as the
/// gap of the list's column and, for `uniform_list`, the extra row height).
pub const LIST_ROW_GAP: f32 = 4.0;

#[cfg(test)]
mod tests {
    // Explicit imports, no glob: under `gpui_kit::*` GPUI's `test`
    // attribute macro shadows the built-in one.
    use super::{radius, R_CARD};
    use gpui_kit::px;

    #[test]
    fn a_card_corner_follows_the_ui_scale() {
        let before = crate::scale::ui_scale();
        crate::scale::set_ui_scale(0.75);
        assert_eq!(radius(R_CARD), px(15.0));
        crate::scale::set_ui_scale(1.0);
        assert_eq!(radius(R_CARD), px(20.0));
        crate::scale::set_ui_scale(before);
    }
}
