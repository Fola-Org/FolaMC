//! Page 3 — Choose Version.
//!
//! Radio rows for Latest (no sub menu), Custom (a "Version picker" button
//! that swaps the ENTIRE screen to the picker: Date | Version | Size |
//! select per row) and Update, which only appears when a FolaMC was
//! detected on the device. The Release / Beta chips pick WHICH REPO the
//! list is read from — FolaAssets on Release, FolaAssets-BETA on Beta,
//! full releases only — and the source line under them names that repo.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::progress::m3e_linear_indicator;
use folamc_ui_kit::gui::role_icon;
use folamc_ui_kit::gui::widgets::m3_type;

use crate::installer::{InstallerView, VersionChoice};
use crate::detect::InstalledVsTarget;
use crate::pages::{page_body, page_enter, page_header};
use crate::releases::ReleaseRow;
use folamc_ui_kit::gui::button_icon;
use launcher_core::update::UpdateChannel;

/// The "Source" line under the channel chips: the repo this channel
/// reads. Its element id carries the channel, so the one-shot slide-in
/// replays on every switch (a stable id would only play once); the shell
/// keeps frames coming for it through `channel_switched_ms`. `surface`
/// keeps the page's line and the picker's line distinct elements.
fn source_line(surface: &'static str, channel: UpdateChannel) -> AnyElement {
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let anim = Animation::new(std::time::Duration::from_millis(token.duration_ms))
        .with_easing(folamc_ui_kit::xml::motion::easing(token));
    div()
        .id(SharedString::from(format!(
            "installer-{surface}-source-{}",
            channel.key()
        )))
        .with_animation(
            SharedString::from(format!("installer-{surface}-source-enter")),
            anim,
            move |el, delta| {
                let t = delta.clamp(0.0, 1.0);
                el.opacity(t).ml(px(24.0 * (1.0 - t)))
            },
        )
        .child(
            m3_type(div(), TypeRole::LabelMedium)
                .text_color(color(ColorRole::PRIMARY))
                .child(format!("Source: github.com/{}", channel.repo())),
        )
        .into_any_element()
}

/// One Release/Beta target chip (page 3's channel selector).
fn channel_chip(
    chip_id: &'static str,
    label: &'static str,
    supporting: &'static str,
    selected: bool,
    pick: UpdateChannel,
    view: gpui_kit::WeakEntity<InstallerView>,
) -> AnyElement {
    let mut chip = FilterChip::new(chip_id, label).selected(selected);
    chip = chip.on_toggle(move |_checked, _window, cx| {
        let _ = view.update(cx, |this, cx| {
            this.switch_channel(pick, cx);
        });
    });
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(chip)
        .child(
            m3_type(div(), TypeRole::LabelSmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(supporting),
        )
        .into_any_element()
}

/// One radio row of the version page.
fn choice_row(
    radio_id: &'static str,
    title: &'static str,
    supporting: String,
    selected: bool,
    pick: VersionChoice,
    view: gpui_kit::WeakEntity<InstallerView>,
    below: Option<AnyElement>,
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
            // visible_label(true) — same fix as page 2: without it the
            // "Latest / Custom / Update" choice text never showed.
            MaterialRadio::new(radio_id, title)
                .visible_label(true)
                .selected(selected)
                .on_change(move |selected, _window, cx| {
                    if *selected {
                        let _ = view.update(cx, |this, cx| {
                            this.version_choice = pick;
                            cx.notify();
                        });
                    }
                }),
        )
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(supporting),
        );

    if let Some(below) = below {
        row = row.child(below);
    }
    row
}

pub fn render(view: &mut InstallerView, cx: &mut Context<InstallerView>) -> AnyElement {
    // "click to change entirely screen to Version picker": while the picker
    // is open, THIS page renders the picker instead of itself.
    if view.picker_open {
        return picker_screen(view, cx);
    }

    let weak = cx.entity().downgrade();
    let installed = view.installed.clone();
    let choice = view.version_choice;
    let channel = view.channel;

    // The target channel selector: Release (FolaAssets, the stable line)
    // or Beta (FolaAssets-BETA, preview builds). Switching re-fetches the
    // list below; the source line under the chips names the repo being
    // read and slides in on every switch.
    let channel_row: AnyElement = div()
        .w_full()
        .rounded(px(16.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE))
                .child("Target channel"),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(channel_chip(
                    "installer-channel-release",
                    "Release",
                    "FolaAssets — the stable line",
                    channel == UpdateChannel::Release,
                    UpdateChannel::Release,
                    weak.clone(),
                ))
                .child(channel_chip(
                    "installer-channel-beta",
                    "Beta",
                    "FolaAssets-BETA — preview builds",
                    channel == UpdateChannel::Beta,
                    UpdateChannel::Beta,
                    weak.clone(),
                )),
        )
        .child(source_line("version", channel))
        .into_any_element();

    // The Custom sub menu: the button that opens the whole-screen picker,
    // with the picked version echoed on it.
    let custom_below: AnyElement = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            material_button("installer-open-picker", ButtonVariant::Tonal)
                .icon(role_icon("format_list_numbered", 18.0, ColorRole::ON_SURFACE_VARIANT))
                .child("Version picker")
                .on_click({
                    let weak = weak.clone();
                    move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.picker_open = true;
                            this.start_version_fetch(cx);
                            cx.notify();
                        });
                    }
                }),
        )
        .child(match picked_custom(view) {
            Some(row) => m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!("Picked: {} (track {})", row.version, row.verid)),
            None => m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("Pick a track from the version picker."),
        })
        .into_any_element();
    let update_supporting = match &installed.manifest {
        Some(manifest) => format!(
            "The FolaMC {} at {} is replaced with the newest version.",
            manifest.version,
            manifest.install_dir.display()
        ),
        None => "Replace the FolaMC found on this device with the newest version.".to_string(),
    };

    let error_line: Option<AnyElement> = view.version_error.clone().map(|error| {
        div()
            .w_full()
            .rounded(px(12.0))
            .bg(color(ColorRole::ERROR_CONTAINER))
            .p(px(10.0))
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                    .child(error),
            )
            .into_any_element()
    });

    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(choice_row(
            "installer-radio-latest",
            "Latest",
            format!(
                "Install the newest FolaMC the {} channel publishes.",
                channel.label().to_lowercase()
            ),
            choice == VersionChoice::Latest,
            VersionChoice::Latest,
            weak.clone(),
            None,
        ))
        .child(choice_row(
            "installer-radio-custom",
            "Custom",
            format!(
                "Pick a specific {} release from the version list.",
                channel.label().to_lowercase()
            ),
            choice == VersionChoice::Custom,
            VersionChoice::Custom,
            weak.clone(),
            Some(custom_below),
        ));

    // Update only shows when the device has FolaMC (the page-2 detection).
    if installed.is_installed() {
        column = column.child(choice_row(
            "installer-radio-update",
            "Update",
            update_supporting,
            choice == VersionChoice::Update,
            VersionChoice::Update,
            weak.clone(),
            None,
        ));
    }

    let mut body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(page_enter(
            "version-enter",
            page_header(
                "Choose Version",
                "Which FolaMC release should this wizard install?",
            ),
        ))
        // The Release/Beta target selector rides right under the header —
        // it re-fetches the list, so every choice below it follows.
        .child(page_enter("version-channel-enter", channel_row));
    // While the channel's release page is being read, the wavy M3E bar
    // runs under the selector (time-driven — the shell's frame loop runs
    // for the whole fetch).
    if view.version_rows.is_none() && view.version_error.is_none() {
        body = body.child(page_enter(
            "version-loading-enter",
            loading_row(channel, view.now_ms()),
        ));
    }
    // What the launcher's launcher.info reported, and its verdict against
    // the channel's newest track once the list lands — the comparison
    // the wizard's decision runs on (Update vs fresh install).
    if let Some(report) = installed_report_card(&installed, view) {
        body = body.child(page_enter("version-installed-enter", report));
    }
    body = body.child(page_enter("version-rows-enter", column));
    if let Some(error) = error_line {
        body = body.child(page_enter("version-error-enter", error));
    }

    page_body(
        div()
            .id("installer-version-scroll")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(body),
    )
    .into_any_element()
}

/// The Custom radio's currently picked row, if any.
fn picked_custom(view: &InstallerView) -> Option<ReleaseRow> {
    let verid = view.custom_verid?;
    view.version_rows
        .as_ref()?
        .iter()
        .find(|row| row.verid == verid)
        .cloned()
}

/// The installed-device card: the launcher's launcher.info summary + the
/// device profile line, and — once the channel's rows land — the verdict
/// of the installed track against the track the wizard would install.
/// `None` when the launcher never ran here (no card; the page reads as a
/// fresh-install page).
fn installed_report_card(
    installed: &crate::detect::InstalledInfo,
    view: &InstallerView,
) -> Option<AnyElement> {
    let summary = installed.installed_summary()?;
    let device = installed
        .installed_device()
        .unwrap_or_else(|| "No device profile recorded yet.".to_string());

    // The comparison needs the channel's newest installable track.
    let newest = view.version_rows.as_ref().and_then(|rows| {
        rows.iter()
            .filter(|row| row.artifact.is_some())
            .max_by_key(|row| row.verid)
    });
    // Release ids and Beta ids are SEPARATE sequences — `r21` and `b20`
    // do not compare. The verdict only runs when the installed build sits
    // on the SAME channel the wizard targets (launcher.info's CHANNEL
    // leaf names the channel the launcher was BUILT on): picking Beta
    // with a Release build installed (or the reverse) is a channel
    // switch, not an update or a downgrade — the card just says what
    // installing means instead of comparing numbers across channels.
    let verdict_line = match (
        installed.launcher_info.as_ref().map(|info| info.verid),
        installed.build_channel(),
        newest,
    ) {
        (Some(installed_verid), Some(installed_channel), Some(newest))
            if installed_channel == view.channel =>
        {
            match installed.vs_verid(newest.verid) {
                Some(InstalledVsTarget::Older) => format!(
                    "Update available: track {installed_verid} → track {} ({}).",
                    newest.verid,
                    newest.version
                ),
                Some(InstalledVsTarget::Same) => format!(
                    "Already the newest {} build — track {} ({}). Installing it again replaces the same files.",
                    view.channel.label().to_lowercase(),
                    newest.verid,
                    newest.version
                ),
                Some(InstalledVsTarget::Newer) => format!(
                    "The installed build (track {installed_verid}) is NEWER than the newest {} track ({}). Installing this would downgrade.",
                    view.channel.label().to_lowercase(),
                    newest.verid
                ),
                None => "The installed launcher.info carries no track number.".to_string(),
            }
        }
        // Cross-channel target: no comparison — a Release build's track
        // number means nothing on the Beta line and vice versa, so the
        // card only names what the install does.
        (Some(_), Some(_), Some(newest)) => format!(
            "Install the latest {} version — {} (track {}).",
            view.channel.label(),
            newest.version,
            newest.verid
        ),
        // Rows still loading (or the release page unreachable) — the card still
        // shows what is installed; the verdict follows once they land.
        _ => "The version list is still loading — the comparison follows it.".to_string(),
    };

    Some(
        div()
            .w_full()
            .rounded(px(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Installed on this device"),
            )
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(summary),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(device),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(verdict_line),
            )
            .into_any_element(),
    )
}

// ─── The whole-screen version picker ─────────────────────────────────────────

/// The picker replaces the whole screen: a Date | Version | Size | (select)
/// table of every published track, plus a back arrow.
fn picker_screen(view: &mut InstallerView, cx: &mut Context<InstallerView>) -> AnyElement {
    let weak = cx.entity().downgrade();
    let channel = view.channel;

    // Table header: LabelMedium caps over each column. The four columns
    // are sized for the locked 400px window: 78 + 88 fixed, the Version
    // column flexes, and the select button keeps its own width — the old
    // layout (88+80+110 + a 70px spacer + the button) overflowed the row,
    // which squeezed the select button out of view entirely (the
    // "download button doesn't show" bug).
    let header = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(4.0))
        .child(table_cell_date("Date", true))
        .child(table_cell_version("Version", true))
        .child(table_cell_size("Size", true))
        .child(
            m3_type(div().w(px(64.0)).flex_shrink_0(), TypeRole::LabelMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(""),
        );

    let mut rows = div().w_full().flex().flex_col().gap(px(6.0)).child(header);

    match &view.version_rows {
        None if view.version_error.is_some() => rows = rows.child(error_row(
            view.version_error.clone().unwrap_or_default(),
        )),
        None => rows = rows.child(loading_row(channel, view.now_ms())),
        Some(list) if list.is_empty() => rows = rows.child(empty_row(channel)),
        Some(list) => {
            for row in list {
                let view_row = weak.clone();
                let row = row.clone();
                let selected = view.custom_verid == Some(row.verid);
                rows = rows.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(12.0))
                        .when(selected, |el| {
                            el.bg(color(ColorRole::SECONDARY_CONTAINER))
                        })
                        .child(table_cell_date(
                            &row.date.clone().unwrap_or_else(|| "…".to_string()),
                            false,
                        ))
                        .child(table_cell_version(&row.version, false))
                        .child(table_cell_size(
                            &row.size
                                .map(|bytes| format!("{bytes} bytes"))
                                .unwrap_or_else(|| "…".to_string()),
                            false,
                        ))
                        // The select button rides its own cell — never
                        // shrunk, never pushed off the 400px row.
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(
                                    material_button(
                                        format!("installer-pick-{}", row.verid),
                                        ButtonVariant::Text,
                                    )
                                    .button_size(ButtonSize::Small)
                                    .child("Select")
                                    .on_click(move |_, _, cx| {
                                        let _ = view_row.update(cx, |this, cx| {
                                            this.custom_verid = Some(row.verid);
                                            this.picker_open = false;
                                            this.version_choice = VersionChoice::Custom;
                                            cx.notify();
                                        });
                                    }),
                                ),
                        ),
                );
            }
        }
    }

    page_body(
        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                // The picker's own header row: back arrow + title.
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        IconButton::new(
                            "installer-picker-back",
                            button_icon("arrow_back"),
                            "Back to versions",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.picker_open = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!(
                                "Version picker — {} channel",
                                channel.label()
                            )),
                    ),
            )
            .child(source_line("picker", channel))
            .child(
                div()
                    .id("installer-picker-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .child(page_enter("picker-rows-enter", rows)),
            ),
    )
    .into_any_element()
}

/// Fixed-width table cells (the picker's Date | Version | Size columns,
/// sized for the locked 400px window — see `picker_screen`).
fn table_cell_date(text: &str, header: bool) -> AnyElement {
    cell(text, px(78.0), header, false)
}

fn table_cell_version(text: &str, header: bool) -> AnyElement {
    cell(text, px(72.0), header, true)
}

fn table_cell_size(text: &str, header: bool) -> AnyElement {
    cell(text, px(88.0), header, false)
}

fn cell(text: &str, width: Pixels, header: bool, grow: bool) -> AnyElement {
    let mut el = m3_type(
        div(),
        if header {
            TypeRole::LabelMedium
        } else {
            TypeRole::BodyMedium
        },
    )
    .text_color(color(if header {
        ColorRole::ON_SURFACE_VARIANT
    } else {
        ColorRole::ON_SURFACE
    }))
    .w(width)
    .flex_shrink_0()
    .truncate()
    .child(text.to_string());
    if grow {
        el = el.flex_grow(1.0).min_w_0();
    }
    el.into_any_element()
}

/// The loading row while the channel's release page is being read: the
/// wavy M3E indeterminate bar over the repo being read. The bar is
/// time-driven — the shell's frame loop keeps frames coming while the
/// fetch is in flight.
fn loading_row(channel: UpdateChannel, now_ms: f64) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .py(px(6.0))
        .child(m3e_linear_indicator(now_ms, 0.0, true))
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!(
                    "Loading {} versions from {}…",
                    channel.label().to_lowercase(),
                    channel.repo_name()
                )),
        )
        .into_any_element()
}

fn empty_row(channel: UpdateChannel) -> AnyElement {
    div()
        .w_full()
        .p(px(16.0))
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!(
                    "The {} channel ({}) publishes no versions yet.",
                    channel.label(),
                    channel.repo_name()
                )),
        )
        .into_any_element()
}

fn error_row(message: String) -> AnyElement {
    div()
        .w_full()
        .rounded(px(12.0))
        .bg(color(ColorRole::ERROR_CONTAINER))
        .p(px(12.0))
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                .child(message),
        )
        .into_any_element()
}
