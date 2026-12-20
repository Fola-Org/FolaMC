//! The Java client's side menu — the `NavigationRail`.
//!
//! Extracted from the Java client (`lib/javaclient`) as a shared component:
//! the rail is generic over its owning view. It only needs the weak entity
//! of the view, the currently selected destination, and two callbacks —
//! `on_nav` when a destination is picked, `on_create` for the FAB.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::icons::{Icon as MaterialIcon, Symbol};
use gpui_kit_material::prelude::*;

/// Resolve a Material Symbol by upstream name once, falling back to any
/// catalog symbol if a name is unavailable in the pinned font catalog.
fn symbol(name: &str) -> Symbol {
    Symbol::named(name).unwrap_or_else(|| {
        tracing::warn!("Material symbol `{name}` is not in the catalog");
        Symbol::all()
            .next()
            .expect("Material Symbols catalog is non-empty")
    })
}

/// An icon for a `MaterialButton`/`SplitButton`, which supplies its own
/// content color from the button's M3 palette.
fn button_icon(name: &str) -> MaterialIcon {
    MaterialIcon::from(symbol(name))
}

/// The Java client side menu: Home / Instances / Discover / Skins /
/// Gallery / Servers, collapsed rail style, with the "Create instance" FAB.
///
/// - `selected` — the current destination value ("home", "instances",
///   "discover", "skins", "gallery", "servers").
/// - `on_nav`   — called with the picked destination's index (0-5) when the
///   selection changes.
/// - `on_create` — called when the FAB is clicked.
pub fn java_side_menu<T: 'static>(
    view: WeakEntity<T>,
    selected: &'static str,
    on_nav: fn(&mut T, usize, &mut Context<T>),
    on_create: fn(&mut T, &mut Context<T>),
) -> NavigationRail {
    let destinations = [
        ("home", "Home", "home"),
        ("instances", "Instances", "folder"),
        ("discover", "Discover", "explore"),
        ("skins", "Skins", "checkroom"),
        ("gallery", "Gallery", "photo_library"),
        ("servers", "Servers", "dns"),
    ];
    let items = destinations
        .into_iter()
        .map(|(value, label, icon_name)| {
            NavItem::new(value, label, NavIcon::symbol(symbol(icon_name)))
        })
        .collect::<Vec<_>>();

    let fab = Fab::new("java-rail-fab", button_icon("add"), "Create instance")
        .size(FabSize::Regular)
        .color(FabColor::PrimaryContainer)
        .on_click({
            let view = view.clone();
            move |_, _window, cx| {
                let _ = view.update(cx, on_create);
            }
        });

    NavigationRail::new("java-nav-rail", "Main navigation")
        .items(items)
        .selected(selected)
        .expanded(false)
        .container(ColorRole::SURFACE_CONTAINER_LOW)
        .fab(fab)
        .on_change(move |value, _window, cx| {
            let value = value.clone();
            let _ = view.update(cx, |this, cx| {
                let nav = match value.as_ref() {
                    "home" => 0,
                    "instances" => 1,
                    "discover" => 2,
                    "skins" => 3,
                    "gallery" => 4,
                    _ => 5,
                };
                on_nav(this, nav, cx);
            });
        })
}
