//! Page 5 — Final.
//!
//! banner_final.png up top, "Thankyou for using FolaMC." centered, the
//! "+ Launch FolaMC" checkbox (default on), and the navigation bar with
//! only Done. Done quits the wizard — and launches FolaMC when the
//! checkbox is ticked.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::installer::InstallerView;
use crate::pages::{page_body, page_enter};

pub fn render(view: &mut InstallerView, cx: &mut Context<InstallerView>) -> AnyElement {
    // Where FolaMC just landed — from the pipeline when it ran, else the
    // manifest the device already had.
    let (version, dir) = install_summary(view);
    let weak = cx.entity().downgrade();

    let hero = div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(
            // The success mark, in the theme's primary container.
            div()
                .size(px(64.0))
                .rounded_full()
                .bg(color(ColorRole::PRIMARY_CONTAINER))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    folamc_ui_kit::gui::role_icon(
                        "check",
                        32.0,
                        ColorRole::ON_PRIMARY_CONTAINER,
                    ),
                ),
        )
        .child(
            m3_type(div(), TypeRole::HeadlineSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .text_align(TextAlign::Center)
                .child("Thankyou for using FolaMC."),
        )
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .text_align(TextAlign::Center)
                .child(format!("FolaMC {version} is ready at {}", dir.display())),
        )
        // The shortcut step's verdict — "2 shortcuts created — FolaMC is in
        // your applications menu", or the reason none could be written.
        .when_some(shortcut_line(view), |hero, line| {
            hero.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .text_align(TextAlign::Center)
                    .child(line),
            )
        })
        // "+ Launch FolaMC" — the spec's checkbox row, default ticked.
        .child(
            div()
                .rounded(px(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .px(px(16.0))
                .py(px(10.0))
                .child(
                    MaterialCheckbox::new("installer-launch-check", "Launch FolaMC")
                        .checked(view.launch_after)
                        .on_change(move |state, _window, cx| {
                            let checked = *state == gpui_kit_material::components::CheckboxState::Checked;
                            let _ = weak.update(cx, |this, cx| {
                                this.launch_after = checked;
                                cx.notify();
                            });
                        }),
                ),
        );

    page_body(
        div()
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .child(page_enter("final-enter", hero)),
    )
    .into_any_element()
}

/// What the shortcut step reported (nothing until the pipeline ran).
fn shortcut_line(view: &InstallerView) -> Option<String> {
    view.install_state
        .as_ref()
        .and_then(|state| state.lock().ok())
        .and_then(|state| state.shortcut.clone())
}

/// The version + folder the final line reports.
fn install_summary(view: &InstallerView) -> (String, std::path::PathBuf) {
    if let Some(pending) = &view.pending_install {
        return (pending.version.clone(), pending.install_dir.clone());
    }
    if let Some(manifest) = &view.installed.manifest {
        return (manifest.version.clone(), manifest.install_dir.clone());
    }
    // Nothing this wizard installed and no manifest: report the default.
    ("0.1.1".to_string(), crate::detect::default_complete_dir())
}
