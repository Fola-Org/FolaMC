//! The FolaMC desktop installer.
//!
//! A Material 3 Expressive setup wizard built with the launcher's own widget
//! library (`folamc-ui-kit`), so the wavy progress indicators, the bouncy
//! motion and the whole look are FolaMC's, not a generic wizard template.
//!
//! The window is locked at 400x600 (not user-resizable) and the theme is a
//! Material dynamic color scheme generated from the user's desktop wallpaper
//! seed — the same dynamic-color pipeline the launcher uses.

use anyhow::Result;
use gpui_kit::AppContext;

mod assets;
mod detect;
mod install;
mod installer;
mod launch;
mod pages;
mod releases;
mod shortcut;
mod theme;

fn main() -> Result<()> {
    // The wizard's console: without a subscriber every tracing call in the
    // installer (the launcher.info detection line, manifest warnings)
    // vanished. Quiet default, no ANSI — the plain informative line the
    // wizard opens with is what matters.
    tracing_subscriber::fmt().with_ansi(false).init();

    gpui_kit::application()
        .with_assets(assets::InstallerAssets::new())
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);

            // The Material typography asks for family "Roboto" at weights
            // 400/500/600 — register the bundled faces before the first
            // frame so the wizard renders identically on every machine.
            assets::register_fonts(cx);

            // The palette comes from the user's desktop wallpaper, exactly
            // like the launcher's "Background from wallpaper" mode.
            theme::init_installer_theme(cx);

            // 400x600, locked: not resizable, no min/max games — the bounds
            // ARE the size and the window cannot leave it. The first frame
            // re-asserts the content size (installer.rs's
            // enforce_locked_size) for compositors that size a fresh
            // window from their own defaults.
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(
                            None,
                            gpui_kit::size(
                                gpui_kit::px(installer::WINDOW_W),
                                gpui_kit::px(installer::WINDOW_H),
                            ),
                            cx,
                        ),
                    )),
                    window_min_size: Some(gpui_kit::size(
                        gpui_kit::px(installer::WINDOW_W),
                        gpui_kit::px(installer::WINDOW_H),
                    )),
                    is_resizable: false,
                    titlebar: Some(gpui_kit::TitlebarOptions {
                        title: Some("FolaMC Installer".into()),
                        ..Default::default()
                    }),
                    app_id: Some("org.fola.folamc.installer".into()),
                    ..Default::default()
                },
                cx,
                |_window, cx| cx.new(installer::InstallerView::new),
            )
            .expect("failed to open the installer window");
        });

    Ok(())
}
