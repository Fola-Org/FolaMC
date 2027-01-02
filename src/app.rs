use anyhow::Result;
use gpui_kit::*;
use gpui_kit_material::theme;

use crate::launcher::data;
use crate::ui::root::RootView;

pub fn run() -> Result<()> {
    tracing::info!("opening login screen");

    if let Err(e) = crate::launcher::deps::check_dependencies() {
        tracing::error!("\n\n{}\n\n", e);
        std::process::exit(1);
    }

    gpui_kit::application()
        .with_assets(crate::lib::assets::LauncherAssets::new())
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);

            // Register the bundled Roboto faces (Regular/Medium/SemiBold)
            // before the first frame asks the text system for "Roboto".
            crate::lib::assets::register_fonts(cx);

            // Initialize the theme from the persisted Appearance settings
            // (Settings ▸ Appearance can retarget it live afterwards).
            let stored = data::load_settings().unwrap_or_default();
            let scheme = folamc_screens::theme_scheme_of(&stored);
            // Compact UI: the scale goes in before the first frame, so the
            // launcher opens at the size it was saved at.
            let ui_scale = folamc_screens::ui_scale_of(&stored);
            folamc_screens::scale::set_ui_scale(ui_scale);
            theme::init_component_theme(scheme, ui_scale, cx);

            // The launcher icon pack: the selected pack goes in before the
            // splash asks for the icon, and the folder the person's own
            // packs live in (the launcher's data folder) is handed to the
            // asset source so those packs resolve without a rebuild.
            crate::lib::assets::set_icon_pack(&stored.appearance.icon_pack);
            let runtime_icons = data::data_dir()
                .ok()
                .map(|dir| dir.join("launcher").join("assets").join("folaico"));
            crate::lib::assets::set_runtime_icons_dir(runtime_icons);

            // Discord Rich Presence: apply the persisted switch + application
            // ID, then publish the first screen (RootView keeps it in sync
            // with every later screen change).
            crate::launcher::discord::configure(
                stored.advanced.discord_rich_presence,
                &stored.advanced.discord_client_id,
            );
            crate::launcher::discord::set_activity(crate::launcher::discord::Activity::login());

            // QoL: "Press N to quick create an instance" (Java client Home).
            // Active only in the JavaClient context, never while typing in an
            // input (`!Input`), so the Discover search field is unaffected.
            cx.bind_keys([KeyBinding::new(
                "n",
                crate::lib::javaclient::CreateInstanceQuick,
                Some("JavaClient && !Input"),
            )]);

            // The window title names the build's channel: a Release build
            // is "FolaMC", a Beta build (the Build workflow's Release/Beta
            // choice — the version string carries the beta word) is
            // "FolaMC (Beta)". The same flag drives the launcher.info
            // CHANNEL leaf written at startup, so the installer wizard's
            // installed report and the window title always agree.
            let window_title = if crate::version::is_beta() {
                "FolaMC (Beta)"
            } else {
                "FolaMC"
            };
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1100.0), px(720.0)),
                        cx,
                    ))),
                    titlebar: Some(gpui_kit::TitlebarOptions {
                        title: Some(window_title.into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |_window, cx| cx.new(|cx| RootView::new(cx)),
            )
            .expect("failed to open window");
        });

    Ok(())
}
