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
                // The dialog rises out of the pill (see `PreparePhase`).
                if self.dialogs.preparing.running {
                    self.dialogs.preparing.rise(self.now_ms());
                }
            }
        }
        cx.notify();
    }
}

/// A compact Material 3 tonal pill with a slim progress track, centered in
/// the top bar between the brand and the account/control cluster. Its bounds
/// are recorded at paint time: the job popup's ghost travels to them when
/// "Continue in background" sinks the popup into this pill.
pub(super) fn render_background_pill(
    status: &BackgroundStatus,
    now_ms: f64,
    pill_bounds: &Arc<Mutex<Option<Bounds<Pixels>>>>,
    cx: &mut Context<JavaClientView>,
) -> impl IntoElement {
    // The pill keeps one colour. When the popup landed in it the container
    // used to warm and the glyph to turn half a round; the owner wants the
    // glyph still, so the gulp is gone altogether.
    let container = color(ColorRole::SECONDARY_CONTAINER);
    let recording = Arc::clone(pill_bounds);
    let fraction = if status.fraction.is_finite() {
        status.fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pct = (fraction * 100.0).floor() as u32;
    let label = if fraction > 0.005 {
        format!("{} · {pct}%", status.title)
    } else {
        status.title.clone()
    };
    // Before the first byte lands, a short bar travels along the track so
    // the pill still reads as live work. The fill's place is in fractions
    // of the track, which is the pill's own inner width.
    let (left, width) = fill_geom(fraction, now_ms);
    let view = cx.entity().downgrade();
    div()
        .id("java-background-progress-pill")
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| this.reopen_background(cx));
        })
        .flex()
        .flex_col()
        .gap(sx(6.0))
        .w(sx(204.0))
        .px(rem(12.0))
        .py(sx(8.0))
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
            // One line whether or not the percentage is shown: the label
            // truncates instead of wrapping, so the row keeps its height.
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(sx(8.0))
                .child(
                    // Still: the glyph does not turn when the popup lands.
                    role_icon("download", 16.0, ColorRole::ON_SECONDARY_CONTAINER),
                )
                .child(
                    m3_type(div().flex_1().min_w_0().truncate(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        .child(label),
                ),
        )
        .child(
            // The track is the pill's inner width, so it ends where the label
            // does and follows Compact UI with the pill. The fill is laid out
            // in fractions of it: placed in pixels for a track of a fixed
            // width, it began past the track's end and ran out of the pill.
            div()
                .relative()
                .w_full()
                .h(sx(4.0))
                .rounded_full()
                .bg(color(ColorRole::ON_SECONDARY_CONTAINER).opacity(0.22))
                .child(
                    div()
                        .absolute()
                        .left(relative(left))
                        .w(relative(width.max(0.02)))
                        .h_full()
                        .rounded_full()
                        .bg(color(ColorRole::ON_SECONDARY_CONTAINER)),
                ),
        )
}

/// Where the fill sits in the track, as `(left, width)`: both fractions of
/// the track's width, in `0.0..=1.0`, and together never past its end. With
/// a fraction the fill grows from the track's start. Before the first byte
/// lands a short bar, 0.18 of the track, travels from its start to its end
/// over a 1800 ms cycle and sets off again.
pub(super) fn fill_geom(fraction: f32, now_ms: f64) -> (f32, f32) {
    // A fraction that is not a number compares false: it reads as none.
    if fraction > 0.005 {
        return (0.0, fraction.clamp(0.0, 1.0));
    }
    const CYCLE_MS: f64 = 1800.0;
    const BAR: f32 = 0.18;
    let phase = (now_ms.rem_euclid(CYCLE_MS) / CYCLE_MS) as f32;
    (phase * (1.0 - BAR), BAR)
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
    // No `use super::*` — see version.rs for why.
    use super::fill_geom;

    #[test]
    fn a_fraction_grows_the_fill_from_the_track_s_start() {
        assert_eq!(fill_geom(0.75, 0.0), (0.0, 0.75));
        // The time does not move a fill that has a fraction.
        assert_eq!(fill_geom(0.75, 1234.0), (0.0, 0.75));
        // Past the end the fill is the whole track, never more.
        assert_eq!(fill_geom(2.0, 0.0), (0.0, 1.0));
    }

    #[test]
    fn before_the_first_byte_a_short_bar_travels_inside_the_track() {
        for fraction in [0.0, 0.005, -1.0] {
            for now_ms in [0.0, 900.0, 1799.0] {
                let (left, width) = fill_geom(fraction, now_ms);
                assert_eq!(width, 0.18);
                assert!(left >= 0.0);
                assert!(left + width <= 1.0);
            }
        }
        // At the top of the cycle the bar sets off from the track's start;
        // halfway through it is halfway along its travel.
        assert_eq!(fill_geom(0.0, 0.0).0, 0.0);
        assert!((fill_geom(0.0, 900.0).0 - 0.41).abs() < 1e-5);
    }

    #[test]
    fn a_fraction_that_is_not_a_number_reads_as_none() {
        for now_ms in [0.0, 900.0, 1799.0] {
            let (left, width) = fill_geom(f32::NAN, now_ms);
            assert_eq!(width, 0.18);
            assert!((0.0..=1.0).contains(&left));
            assert!((0.0..=1.0).contains(&width));
            assert!(left + width <= 1.0);
        }
    }
}
