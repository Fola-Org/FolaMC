//! The top bar's background preparation pill.
//!
//! Both engines' download/prepare work can be minimized to the top bar
//! ("Download in background", or the dialog's Close/X). The pill shows the
//! live title and fraction, keeps the frame loop alive through the existing
//! tick loops, and re-opens the full progress dialog when clicked.

use crate::scale::sx;
use super::*;
use super::preparing::{PreparingStep, StepStatus};
use super::rust_job::{JobKind, JobSummary, step_rows_at};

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
            // The pill needs the step and the fraction only: the summary
            // copies three small values, where the full progress copied
            // the whole build log on every frame.
            let summary = job.link.summary();
            return Some(BackgroundStatus {
                title: job.kind.title().to_string(),
                fraction: rust_fraction(job.kind, &summary),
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
                let now_ms = self.now_ms();
                if let Some(job) = self.rust_job.as_mut().filter(|job| job.running) {
                    // The popup rises out of the pill (see `rust_job::JobPhase`).
                    job.travel(false, now_ms);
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

/// How long the pill's "gulp" lasts after the popup landed in it: its
/// colour warms and its glyph turns half a round, then both settle.
pub(super) const PILL_GULP_MS: f64 = 520.0;

/// The gulp's amount at `elapsed` ms: a smooth rise and fall, 0 outside.
pub(super) fn pill_gulp(elapsed_ms: f64) -> f32 {
    if !(0.0..PILL_GULP_MS).contains(&elapsed_ms) {
        return 0.0;
    }
    let t = (elapsed_ms / PILL_GULP_MS) as f32;
    (t * std::f32::consts::PI).sin()
}

/// A compact Material 3 tonal pill with a slim progress track, centered in
/// the top bar between the brand and the account/control cluster. Its bounds
/// are recorded at paint time: the job popup's ghost travels to them when
/// "Continue in background" sinks the popup into this pill.
pub(super) fn render_background_pill(
    status: &BackgroundStatus,
    gulp: f32,
    now_ms: f64,
    pill_bounds: &Arc<Mutex<Option<Bounds<Pixels>>>>,
    cx: &mut Context<JavaClientView>,
) -> impl IntoElement {
    const TRACK_W: f32 = 180.0;
    // The gulp warms the container toward the primary one for a moment.
    let (calm, warm) = (color(ColorRole::SECONDARY_CONTAINER), color(ColorRole::PRIMARY_CONTAINER));
    let mix = |a: f32, b: f32| a + (b - a) * gulp;
    let container = Rgba {
        r: mix(calm.r, warm.r),
        g: mix(calm.g, warm.g),
        b: mix(calm.b, warm.b),
        a: calm.a,
    };
    let recording = Arc::clone(pill_bounds);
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
        .gap(sx(5.0))
        .w(sx(204.0))
        .px(rem(12.0))
        .py(sx(7.0))
        .rounded(sx(18.0))
        .bg(container)
        .hover(|el| el.bg(container.opacity(0.88)))
        // Where the pill is: the popup's ghost lands exactly here.
        .child(
            canvas(
                move |bounds, _, _| {
                    *recording.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(sx(8.0))
                .child(
                    role_icon("download", 16.0, ColorRole::ON_SECONDARY_CONTAINER)
                        .rotate(gulp * std::f32::consts::PI),
                )
                .child(
                    m3_type(div().flex_1().min_w_0().truncate(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        .child(label),
                ),
        )
        .child(
            div()
                .w_full()
                .h(sx(3.0))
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
pub(super) fn rust_fraction(kind: JobKind, summary: &JobSummary) -> f32 {
    let rows = step_rows_at(kind, summary.step, summary.fraction, &summary.message, None);
    let total = rows.len().max(1) as f32;
    let current = rows
        .iter()
        .position(|row| matches!(&row.status, StepStatus::Running(_)))
        .unwrap_or(0) as f32;
    ((current + summary.fraction.clamp(0.0, 1.0)) / total).clamp(0.0, 1.0)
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

#[cfg(test)]
mod tests {
    use super::{pill_gulp, PILL_GULP_MS};

    /// The gulp is a single smooth bump: nothing outside its window, its
    /// peak in the middle, lower on either side.
    #[test]
    fn the_pill_gulps_once_and_settles() {
        assert_eq!(pill_gulp(-1.0), 0.0);
        assert_eq!(pill_gulp(PILL_GULP_MS + 1.0), 0.0);
        let peak = pill_gulp(PILL_GULP_MS / 2.0);
        assert!((peak - 1.0).abs() < 1e-6, "{peak}");
        assert!(pill_gulp(PILL_GULP_MS * 0.25) < peak);
        assert!(pill_gulp(PILL_GULP_MS * 0.75) < peak);
    }
}
