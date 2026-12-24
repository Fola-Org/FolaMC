//! Page 1 — Welcome.
//!
//! The banner (banner_1.png) carries the Fola logo; the centered content is
//! the one line the spec pins: "Welcome to FolaMC installer." It lands on
//! the bouncy spring. When the launcher's `launcher.info` reports a FolaMC
//! already on this device, its app version + device profile rides under
//! the hero — the wizard opens already knowing what it found.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::installer::InstallerView;
use crate::pages::{page_body, page_enter};

pub fn render(view: &mut InstallerView, _cx: &mut Context<InstallerView>) -> AnyElement {
    // Centered hero block: the greeting line the spec asks for, with the
    // installer's supporting line under it. The block enters on the bouncy
    // spring; the whole body is already the flex center.
    let mut hero = div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            m3_type(div(), TypeRole::HeadlineSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .text_align(TextAlign::Center)
                .child("Welcome to FolaMC installer."),
        )
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .text_align(TextAlign::Center)
                .child("This wizard will set up the FolaMC launcher on your device."),
        );

    // What the launcher itself reported (launcher.info): the app version
    // and the device it runs on. Best-effort — a device without one still
    // just sees the plain welcome.
    if let Some(summary) = view.installed.installed_summary() {
        hero = hero
            .child(
                div().w_full().h(px(1.0)).bg(color(ColorRole::OUTLINE_VARIANT)),
            )
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .text_align(TextAlign::Center)
                    .child("FolaMC found on this device"),
            )
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .text_align(TextAlign::Center)
                    .child(summary),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .text_align(TextAlign::Center)
                    .child(
                        view.installed
                            .installed_device()
                            .unwrap_or_else(|| "No device profile recorded yet.".to_string()),
                    ),
            );
    }

    page_body(
        div()
            .flex_1()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .child(page_enter("welcome-enter", hero)),
    )
    .into_any_element()
}
