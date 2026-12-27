//! The top bar's background preparation pill.
//!
//! Both engines' download/prepare work can be minimized to the top bar
//! ("Download in background", or the dialog's Close/X). The pill shows the
//! live title and fraction, keeps the frame loop alive through the existing
//! tick loops, and re-opens the full progress dialog when clicked.

use super::*;
use super::preparing::{PreparingStep, StepStatus};
use super::rust_job::{JobKind, JobProgress, step_rows};

/// Which flow the pill belongs to, so a click re-opens its dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackgroundKind {
    Rust,
    Java,
}

#[derive(Clone, Debug)]
pub(super) struct BackgroundStatus {
    pub title: String,
    pub fraction: f32,
    pub kind: BackgroundKind,
}

impl JavaClientView {
    /// The running background job to show in the top bar, if any.
    pub(super) fn background_status(&self) -> Option<BackgroundStatus> {
        if let Some(job) = self.rust_job.as_ref().filter(|job| job.running) {
            let progress = job.link.progress();
            return Some(BackgroundStatus {
                title: job.kind.title().to_string(),
                fraction: rust_fraction(job.kind, &progress),
                kind: BackgroundKind::Rust,
            });
        }
        let prep = &self.dialogs.preparing;
        if prep.running {
            return Some(BackgroundStatus {
                title: prep.flow.title(),
                fraction: preparing_fraction(&prep.steps),
                kind: BackgroundKind::Java,
            });
        }
        None
    }

    /// Bring the background job's full progress dialog back, switching to its
    /// engine first so the modal is not hidden behind the other mode's jobs.
    pub(super) fn reopen_background(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.background_status() else {
            return;
        };
        match status.kind {
            BackgroundKind::Rust => {
                if self.engine != Engine::Rust {
                    self.switch_engine(cx);
                }
                if let Some(job) = self.rust_job.as_mut().filter(|job| job.running) {
                    job.open = true;
                }
            }
            BackgroundKind::Java => {
                if self.engine != Engine::Java {
                    self.switch_engine(cx);
                }
                if self.dialogs.preparing.running {
                    self.dialogs.preparing.open = true;
                }
            }
        }
        cx.notify();
    }
}

/// A compact Material 3 tonal pill with a slim progress track, centered in
/// the top bar between the brand and the account/control cluster.
pub(super) fn render_background_pill(
    status: &BackgroundStatus,
    now_ms: f64,
    cx: &mut Context<JavaClientView>,
) -> impl IntoElement {
    const TRACK_W: f32 = 180.0;
    let fraction = status.fraction.clamp(0.0, 1.0);
    let pct = (fraction * 100.0).floor() as u32;
    let label = if fraction > 0.005 {
        format!("{} · {pct}%", status.title)
    } else {
        status.title.clone()
    };
    // Before the first byte lands, a short bar travels along the track so
    // the pill still reads as live work.
    let (left, width) = if fraction > 0.005 {
        (0.0, fraction)
    } else {
        ((now_ms % 1800.0 / 1800.0) as f32 * 0.82, 0.18)
    };
    let view = cx.entity().downgrade();
    div()
        .id("java-background-progress-pill")
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| this.reopen_background(cx));
        })
        .flex()
        .flex_col()
        .gap(px(5.0))
        .w(px(204.0))
        .px(rem(12.0))
        .py(px(7.0))
        .rounded(px(18.0))
        .bg(color(ColorRole::SECONDARY_CONTAINER))
        .hover(|el| el.bg(color(ColorRole::SECONDARY_CONTAINER).opacity(0.88)))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(role_icon("download", 16.0, ColorRole::ON_SECONDARY_CONTAINER))
                .child(
                    m3_type(div().flex_1().min_w_0().truncate(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        .child(label),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(3.0))
                .rounded_full()
                .bg(color(ColorRole::ON_SECONDARY_CONTAINER).opacity(0.22))
                .child(
                    div()
                        .ml(px(TRACK_W * left))
                        .w(px((TRACK_W * width).max(2.0)))
                        .h_full()
                        .rounded_full()
                        .bg(color(ColorRole::ON_SECONDARY_CONTAINER)),
                ),
        )
}

/// Overall progress across a Rust job's steps (done steps + active fraction).
fn rust_fraction(kind: JobKind, progress: &JobProgress) -> f32 {
    let rows = step_rows(kind, progress, None);
    let total = rows.len().max(1) as f32;
    let current = rows
        .iter()
        .position(|row| matches!(&row.status, StepStatus::Running(_)))
        .unwrap_or(0) as f32;
    ((current + progress.fraction.clamp(0.0, 1.0)) / total).clamp(0.0, 1.0)
}

/// Overall progress across a Java preparing flow's steps.
fn preparing_fraction(steps: &[PreparingStep]) -> f32 {
    if steps.is_empty() {
        return 0.0;
    }
    let sum: f32 = steps
        .iter()
        .map(|step| match &step.status {
            StepStatus::Done => 1.0,
            StepStatus::Running(frac) => frac.clamp(0.0, 1.0),
            StepStatus::Pending | StepStatus::Failed(_) => 0.0,
        })
        .sum();
    (sum / steps.len() as f32).clamp(0.0, 1.0)
}
