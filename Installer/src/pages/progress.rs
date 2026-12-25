//! Page 4 — Progress.
//!
//! Two phase blocks, exactly the spec's shape:
//! - "(loading circle) Download (version_name) (file size in byte)" over a
//!   progress bar;
//! - "Loading Circle Installing (version_name) (progress)" over a progress
//!   bar.
//!
//! Both indicators are FolaMC's own: `folamc_ui_kit::gui::progress` — the
//! M3E circular indicator (the launcher's Loading Circle) and the M3E
//! linear indicator (the launcher's Progressbar), whose wavy variant
//! follows the M3 spec's amplitude profile: flat to 10% of progress,
//! waving through the middle, straight again from 95%, with the 4dp
//! track gap and the stop-indicator dot. When both phases succeed the
//! page auto-advances to Final after a short linger.

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::progress::{m3e_circular_indicator, m3e_linear_indicator};
use folamc_ui_kit::gui::widgets::m3_type;

use crate::install::Phase;
use crate::installer::InstallerView;
use crate::pages::{page_body, page_enter, page_header};

pub fn render(view: &mut InstallerView, cx: &mut Context<InstallerView>) -> AnyElement {
    let Some(state) = view.install_state.as_ref() else {
        return page_body(
            div().w_full().h_full().flex().items_center().justify_center(),
        )
        .into_any_element();
    };
    let snapshot = state.lock().unwrap().clone();
    let now_ms = view.now_ms();

    // Failure: an M3 error card with a Retry — the wizard never dead-ends.
    if snapshot.phase == Phase::Failed {
        return page_body(
            div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(page_enter(
                    "progress-error-enter",
                    page_header("Something went wrong", "The install stopped before finishing."),
                ))
                .child(
                    div()
                        .w_full()
                        .rounded(px(12.0))
                        .bg(color(ColorRole::ERROR_CONTAINER))
                        .p(px(12.0))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                                .child(snapshot.error.clone().unwrap_or_else(|| {
                                    "The install failed.".to_string()
                                })),
                        ),
                )
                .child(
                    material_button("installer-retry", ButtonVariant::Tonal)
                        .child("Retry")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let pending = this.pending_install.clone();
                            if let Some(pending) = pending {
                                this.start_install(pending, cx);
                            }
                            cx.notify();
                        })),
                ),
        )
        .into_any_element();
    }

    // The two spec rows: Download then Installing. The active phase sits at
    // full strength; the other is dimmed but stays visible with its bar.
    let installing = snapshot.phase == Phase::Installing || snapshot.phase == Phase::Done;
    let download_fraction = fraction(snapshot.phase == Phase::Downloading, snapshot.done, snapshot.total);
    let install_fraction = fraction(installing, snapshot.done, snapshot.total);

    let download_row = phase_row(
        format!("Download {}", snapshot.version),
        bytes_label(snapshot.done, snapshot.total, snapshot.phase == Phase::Downloading),
        download_fraction,
        !installing,
        now_ms,
    );
    let install_row = phase_row(
        format!("Installing {}", snapshot.version),
        percent_label(install_fraction, installing),
        install_fraction,
        installing,
        now_ms,
    );

    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(download_row)
        .child(install_row);

    // A quiet "finishing up" beat while Done lingers before the auto-
    // advance fires (tick_progress owns the timing).
    if snapshot.phase == Phase::Done {
        column = column.child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("Both steps finished — opening the last page…"),
        );
    }

    page_body(
        div()
            .id("installer-progress-scroll")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(page_enter(
                "progress-enter",
                page_header(
                    "Installing FolaMC",
                    "Downloading the release, then placing it on this device.",
                ),
            ))
            .child(page_enter("progress-rows-enter", column)),
    )
    .into_any_element()
}

/// One phase block: the M3E circular Loading Circle + title + byte/percent
/// line, over the M3E linear Progressbar (the spec's wave profile).
fn phase_row(
    title: String,
    sublabel: String,
    fraction: Option<f32>,
    active: bool,
    now_ms: f64,
) -> AnyElement {
    // The wavy circle is honoured at the spec sizes (>=48dp): 52 it is —
    // the sheet's 8dp-stroke size, the launcher's big-indicator look.
    let circle = m3e_circular_indicator(52.0, now_ms, fraction, true);
    let bar = m3e_linear_indicator(now_ms, fraction.unwrap_or(0.0), true);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .opacity(if active { 1.0 } else { 0.45 })
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(circle)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(title),
                        )
                        .child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(sublabel),
                        ),
                ),
        )
        .child(bar)
        .into_any_element()
}

/// The phase fraction for the indicators: `None` keeps them indeterminate
/// while the total is unknown.
fn fraction(active: bool, done: u64, total: u64) -> Option<f32> {
    if !active || total == 0 {
        return if active { None } else { Some(0.0) };
    }
    Some((done as f32 / total as f32).clamp(0.0, 1.0))
}

/// "(file size in byte)" — raw byte counts, the spec's wording.
fn bytes_label(done: u64, total: u64, active: bool) -> String {
    if !active {
        return "Waiting for the download…".to_string();
    }
    if total == 0 {
        return format!("{done} bytes");
    }
    format!("{done} / {total} bytes")
}

/// "(progress)" — the Installing row's percent.
fn percent_label(fraction: Option<f32>, active: bool) -> String {
    if !active {
        return "Waiting for the download to finish…".to_string();
    }
    match fraction {
        Some(f) => format!("{}%", (f * 100.0).round() as u32),
        None => "Working…".to_string(),
    }
}
