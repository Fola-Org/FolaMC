//! Page 1 — Welcome.
//!
//! The banner (banner_1.png) carries the Fola logo; the centered content is
//! the one line the spec pins: "Welcome to FolaMC installer." It lands on
//! the bouncy spring.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::installer::InstallerView;
use crate::pages::{page_body, page_enter};

pub fn render(_cx: &mut Context<InstallerView>) -> AnyElement {
    // Centered hero block: the greeting line the spec asks for, with the
    // installer's supporting line under it. The block enters on the bouncy
    // spring; the whole body is already the flex center.
    let hero = div()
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
