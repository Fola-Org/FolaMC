//! Page 2 — Choose type to install.
//!
//! Radio rows for Complete / Portable — each with its own "[path to
//! location]" input + Browse button — and Reinstall, which only appears
//! when a FolaMC was detected on the device (`crate::detect`). The picked
//! row drives where the Install step puts the launcher.

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::role_icon;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::detect::{self, InstallKind};
use crate::installer::{InstallerView, PathSlot};
use crate::pages::{page_body, page_enter, page_header};

/// One "type" row: the radio + supporting line, and — for Complete /
/// Portable — the path input + Browse button underneath.
fn type_row(
    radio_id: &'static str,
    title: &'static str,
    supporting: &'static str,
    selected: bool,
    pick: InstallKind,
    view: gpui_kit::WeakEntity<InstallerView>,
    path_slot: Option<(
        &'static str,
        gpui_kit::Entity<InputState>,
        gpui_kit::WeakEntity<InstallerView>,
    )>,
) -> Div {
    let mut row = div()
        .w_full()
        .rounded(px(16.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            // visible_label(true): MaterialRadio hides its label unless
            // asked — without it the row showed a bare 20dp ring and the
            // "Complete / Portable / Reinstall" choice text was missing
            // entirely (the "gui not show the radio button choice" bug).
            MaterialRadio::new(radio_id, title)
                .visible_label(true)
                .selected(selected)
                .on_change(move |selected, _window, cx| {
                    if *selected {
                        let _ = view.update(cx, |this, cx| {
                            this.selected_kind = pick;
                            cx.notify();
                        });
                    }
                }),
        )
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(supporting.to_string()),
        );

    if let Some((browse_id, input, view)) = path_slot {
        row = row.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    TextField::new(format!("{browse_id}-input"), &input)
                        .label("Path to location")
                        .variant(TextFieldVariant::Outlined)
                        .shape(TextFieldShape::Rounded)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    material_button(browse_id, ButtonVariant::Tonal)
                        .icon(role_icon("folder_open", 18.0, ColorRole::ON_SURFACE_VARIANT))
                        .child("Browse")
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, InstallerView::start_browse);
                        }),
                ),
        );
    }

    row
}

pub fn render(
    view: &mut InstallerView,
    window: &mut Window,
    cx: &mut Context<InstallerView>,
) -> AnyElement {
    let entity = cx.entity();
    let weak = entity.downgrade();
    let installed = view.installed.clone();
    let kind = view.selected_kind;

    let complete_input = view.ensure_path_input(PathSlot::Complete, window, cx);
    let portable_input = view.ensure_path_input(PathSlot::Portable, window, cx);

    let mut rows = div().w_full().flex().flex_col().gap(px(10.0));

    rows = rows.child(type_row(
        "installer-radio-complete",
        "Complete",
        "A full install for this user, in the standard programs folder.",
        kind == InstallKind::Complete,
        InstallKind::Complete,
        weak.clone(),
        Some(("installer-browse-complete", complete_input, weak.clone())),
    ));

    rows = rows.child(type_row(
        "installer-radio-portable",
        "Portable",
        "A standalone folder — nothing registered with the system.",
        kind == InstallKind::Portable,
        InstallKind::Portable,
        weak.clone(),
        Some(("installer-browse-portable", portable_input, weak.clone())),
    ));

    // Reinstall only shows when the device already has FolaMC — the wizard
    // offers to replace the exact install it found.
    if installed.is_installed() {
        let (version, dir) = match &installed.manifest {
            Some(manifest) => (
                manifest.version.clone(),
                manifest.install_dir.display().to_string(),
            ),
            None => (
                "unknown version".to_string(),
                detect::default_complete_dir().display().to_string(),
            ),
        };
        let reinstall_view = weak.clone();
        rows = rows.child(
            div()
                .w_full()
                .rounded(px(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    MaterialRadio::new("installer-radio-reinstall", "Reinstall")
                        .visible_label(true)
                        .selected(kind == InstallKind::Reinstall)
                        .on_change(move |selected, _window, cx| {
                            if *selected {
                                let _ = reinstall_view.update(cx, |this, cx| {
                                    this.selected_kind = InstallKind::Reinstall;
                                    cx.notify();
                                });
                            }
                        }),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("FolaMC {version} found at {dir} — this replaces it.")),
                ),
        );
    }

    page_body(
        div()
            .id("installer-type-scroll")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .overflow_y_scroll()
            .child(page_enter(
                "type-enter",
                page_header(
                    "Choose type to install",
                    "How should FolaMC be set up on this device?",
                ),
            ))
            .child(page_enter("type-rows-enter", rows)),
    )
    .into_any_element()
}
