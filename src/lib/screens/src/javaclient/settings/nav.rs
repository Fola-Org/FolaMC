//! Which settings sections the engine on screen has, and in which order.
//! Section ids are fixed names: the order on screen is the navigation's.

use super::{
    SettingsNavItem, SECTION_ACCOUNT, SECTION_HORIZON, SECTION_JAVA_INSTALL, SECTION_JAVA_OPTIONS,
    SECTION_MINECRAFT, SECTION_RUST, SECTION_SUNRISE, SETTINGS_NAV_GROUPS,
};
use folamc_ui_kit::assets::Engine;

pub(in crate::javaclient) type NavGroup = (&'static str, &'static [SettingsNavItem]);

/// Rust mode: the Java group makes room for the engine and its two launchers.
const RUST_GROUPS: [NavGroup; 5] = [
    SETTINGS_NAV_GROUPS[0],
    ("Rust settings", &[(SECTION_RUST, "Rust engine", "deployed_code")]),
    ("Horizon", &[(SECTION_HORIZON, "Horizon", "landscape")]),
    ("Sunrise", &[(SECTION_SUNRISE, "Sunrise", "light_mode")]),
    SETTINGS_NAV_GROUPS[3],
];

/// The groups of `engine`. Horizon is for desktops only, so Android has the
/// same ones in both modes.
pub(in crate::javaclient) fn groups(engine: Engine) -> &'static [NavGroup] {
    match engine {
        Engine::Rust if !cfg!(target_os = "android") => &RUST_GROUPS,
        _ => &SETTINGS_NAV_GROUPS,
    }
}

fn items(engine: Engine) -> impl Iterator<Item = &'static SettingsNavItem> {
    groups(engine).iter().flat_map(|(_, items)| items.iter())
}

fn position(engine: Engine, section: usize) -> Option<usize> {
    items(engine).position(|item| item.0 == section)
}

pub(in crate::javaclient) fn title(engine: Engine, section: usize) -> &'static str {
    items(engine)
        .find(|item| item.0 == section)
        .map_or("Settings", |item| item.1)
}

/// `section`, or the closest one `engine` has: the page remembers its section
/// while the engine changes.
pub(in crate::javaclient) fn available(engine: Engine, section: usize) -> usize {
    if position(engine, section).is_some() {
        return section;
    }
    let other = match section {
        SECTION_JAVA_INSTALL | SECTION_MINECRAFT | SECTION_JAVA_OPTIONS => SECTION_RUST,
        SECTION_RUST | SECTION_HORIZON | SECTION_SUNRISE => SECTION_JAVA_INSTALL,
        _ => SECTION_ACCOUNT,
    };
    if position(engine, other).is_some() {
        other
    } else {
        SECTION_ACCOUNT
    }
}

/// 1 when `to` is below `from` in the navigation, -1 when above.
pub(super) fn direction(engine: Engine, from: usize, to: usize) -> f32 {
    if position(engine, to) > position(engine, from) {
        1.0
    } else {
        -1.0
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SECTION_APPEARANCE, SECTION_UPDATE};
    use super::*;
    use gpui_kit_material::icons::Symbol;

    fn sections(engine: Engine) -> Vec<usize> {
        items(engine).map(|item| item.0).collect()
    }

    #[test]
    fn java_mode_keeps_its_settings() {
        let labels: Vec<_> = groups(Engine::Java).iter().map(|group| group.0).collect();
        assert_eq!(labels, ["Launcher", "Java settings", "Rust settings", "Update"]);
        assert!(sections(Engine::Java).is_sorted());
        for rust_only in [SECTION_RUST, SECTION_HORIZON, SECTION_SUNRISE] {
            assert!(!sections(Engine::Java).contains(&rust_only));
        }
    }

    #[test]
    fn rust_mode_has_rust_horizon_and_sunrise_instead_of_java() {
        let labels: Vec<_> = groups(Engine::Rust).iter().map(|group| group.0).collect();
        assert_eq!(labels, ["Launcher", "Rust settings", "Horizon", "Sunrise", "Update"]);
        assert_eq!(title(Engine::Rust, SECTION_HORIZON), "Horizon");
        for java_only in [SECTION_JAVA_INSTALL, SECTION_MINECRAFT, SECTION_JAVA_OPTIONS] {
            assert!(!sections(Engine::Rust).contains(&java_only));
        }
    }

    #[test]
    fn no_section_is_listed_twice() {
        for engine in [Engine::Java, Engine::Rust] {
            let mut ids = sections(engine);
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), sections(engine).len());
        }
    }

    #[test]
    fn every_icon_is_in_the_catalog() {
        for (_, label, icon) in items(Engine::Java).chain(items(Engine::Rust)) {
            assert!(Symbol::named(icon).is_some(), "{label}: {icon}");
        }
    }

    #[test]
    fn a_section_the_engine_lacks_opens_its_counterpart() {
        assert_eq!(available(Engine::Rust, SECTION_JAVA_OPTIONS), SECTION_RUST);
        assert_eq!(available(Engine::Java, SECTION_HORIZON), SECTION_JAVA_INSTALL);
        for engine in [Engine::Java, Engine::Rust] {
            assert_eq!(available(engine, SECTION_APPEARANCE), SECTION_APPEARANCE);
            assert_eq!(available(engine, SECTION_UPDATE), SECTION_UPDATE);
            assert_eq!(available(engine, 999), SECTION_ACCOUNT);
            for section in 0..=SECTION_SUNRISE {
                assert!(sections(engine).contains(&available(engine, section)));
            }
        }
    }

    #[test]
    fn sections_slide_the_way_the_navigation_goes() {
        assert_eq!(direction(Engine::Rust, SECTION_SUNRISE, SECTION_UPDATE), 1.0);
        assert_eq!(direction(Engine::Rust, SECTION_UPDATE, SECTION_RUST), -1.0);
        assert_eq!(direction(Engine::Java, SECTION_ACCOUNT, SECTION_UPDATE), 1.0);
    }
}
