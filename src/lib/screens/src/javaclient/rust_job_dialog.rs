//! The popup of a Rust job: the steps with Cancel, a question, or what went
//! wrong with Retry. While a build-capable job is running, its Status Menu can
//! sit beside a live Build Status panel with the builder's own output.

use crate::scale::sx;
use super::rust_job::{step_rows_at, ActivityKind, JobKind, JobPhase, JobProgress, JobStep, Question, RustJob};
use super::*;
use gpui_kit::component::scroll::ScrollableElement;


/// How close the log's scroll position must be to the bottom to keep
/// following new lines (GPUI's scroll offset is negative going down).
const BUILD_LOG_FOLLOW_SLACK: Pixels = px(24.0);
/// Width of each panel in the side-by-side build view.
const SPLIT_PANEL_WIDTH: f32 = 440.0;
/// How far the Build Status panel travels as it pushes in from the right.
const BUILD_PANEL_TRAVEL: f32 = 48.0;
/// How many build log lines the panel lays out; the newest ones.
const BUILD_LOG_SHOWN: usize = 100;
/// The Build Status panel is taller than the Status Menu beside it.
const BUILD_PANEL_HEIGHT: f32 = 520.0;

impl JavaClientView {
    pub(super) fn render_rust_job_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now_ms = self.now_ms();
        let Some(job) = self.rust_job.as_ref() else {
            return div().into_any_element();
        };
        let question = job.link.question().filter(|_| job.running);
        let (headline, body) = match &question {
            Some(question) => (question.title.to_string(), question_body(question)),
            None => (job_title(job), job_body(job, now_ms)),
        };
        let is_running = job.running;
        let is_cancelling = job.link.is_cancelled();
        // On its way up out of the pill the popup is revealed through a
        // window that grows from the pill's bounds (see `rising_surface`).
        let rising = job.phase == JobPhase::Rising;
        // The panel is asked for (`show_build`) and reveals on the bouncy
        // spring: while the spring is between its ends the panel is on its
        // way in or out, so it stays mounted until it has fully left. The
        // spring's raw value places the panel — it travels past its resting
        // width as it lands (the bounce) and a touch past closed on its way
        // out — and only its fade is held between 0 and 1.
        let build_t = job.build_panel.value;
        let build_fade = build_t.clamp(0.0, 1.0);
        let show_build = job.show_build;
        let panel_mounted = show_build || build_t > 0.01;
        let view = cx.entity().downgrade();
        // Where the popup is: its ghost starts from these bounds when the
        // popup sinks into the top bar's pill.
        let dialog_bounds = Arc::clone(&self.job_dialog_bounds);
        let mut dialog = MaterialDialog::new("rust-job-dialog")
            .size(DialogSize::Medium)
            .width(if panel_mounted { SPLIT_PANEL_WIDTH } else { 480.0 })
            .headline(headline)
            .close_button("Close")
            .content(dialog_content(body))
            .dismiss_on_scrim(!is_running)
            .on_dismiss(move |_, cx| {
                let _ = view.update(cx, |this, cx| this.close_rust_job(cx));
            });
        dialog = match question {
            Some(question) => dialog
                .action(text_action("rust-job-no", "Cancel", cx, Self::close_rust_job))
                .action(
                    material_button("rust-job-yes", ButtonVariant::Filled)
                        .child(question.confirm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(job) = &this.rust_job {
                                job.link.answer(&question, true);
                            }
                            cx.notify();
                        })),
                ),
            None if is_running => {
                // The Build Status panel is for every job: its journal says
                // what the launcher did, and the builder's output joins it
                // when the job builds.
                dialog = dialog.action(text_action(
                    "rust-job-build",
                    if show_build { "Hide build" } else { "Show build" },
                    cx,
                    Self::toggle_rust_build,
                ));
                dialog
                    // Sinks the popup into the top bar's pill; the job itself
                    // keeps running there.
                    .action(text_action(
                        "rust-job-background",
                        if job.kind == JobKind::Prepare {
                            "Download in background"
                        } else {
                            "Continue in background"
                        },
                        cx,
                        Self::close_rust_job,
                    ))
                    .action(text_action(
                        "rust-job-cancel",
                        if is_cancelling { "Cancelling…" } else { "Cancel" },
                        cx,
                        |this, cx| {
                            if let Some(job) = &this.rust_job {
                                job.link.cancel();
                            }
                            cx.notify();
                        },
                    ))
            }
            None => {
                // A job that stopped keeps its panel if it was open: the
                // journal is how the player reads what went wrong.
                if show_build {
                    dialog = dialog.action(text_action(
                        "rust-job-build",
                        "Hide build",
                        cx,
                        Self::toggle_rust_build,
                    ));
                }
                dialog
                    .action(text_action("rust-job-close", "Close", cx, Self::close_rust_job))
                    .action(
                        material_button("rust-job-retry", ButtonVariant::Filled)
                            .icon(button_icon("refresh"))
                            .child("Retry")
                            .on_click(cx.listener(|this, _, _, cx| this.retry_rust_job(cx))),
                    )
            }
        };
        let surface = if panel_mounted {
            // The Build Status panel pushes in from the right: its width
            // grows on the spring (the Status Menu is pushed left by the
            // same amount), its content slides the last stretch, and it
            // fades up — never a one-frame appear.
            let panel = div()
                .w(px((SPLIT_PANEL_WIDTH * build_t).max(0.0)))
                .overflow_hidden()
                .opacity(build_fade)
                .ml(px((18.0 * build_t).max(0.0)))
                .child(
                    div()
                        .w(px(SPLIT_PANEL_WIDTH))
                        .ml(px(BUILD_PANEL_TRAVEL * (1.0 - build_t)))
                        .child(self.build_status_panel()),
                );
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(dialog)
                .child(panel)
                .into_any_element()
        } else {
            dialog.into_any_element()
        };
        // The wrapper is exactly the surface's size, so the canvas inside
        // records the popup's bounds for the sinking ghost.
        let tracked = div()
            .relative()
            .child(surface)
            .child(canvas(
                move |bounds, _, _| {
                    *dialog_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0());
        let tracked: AnyElement = tracked.into_any_element();
        // The layer's own entrance stays out of the reveal (the reveal is
        // the motion).
        let surface = if rising {
            self.rising_surface(tracked, window.viewport_size())
        } else {
            tracked
        };
        self.dialog_layer_with("rust-job-dialog", surface, Self::close_rust_job, !rising, cx)
    }

    /// The popup on its way out of the pill. The popup is laid out once,
    /// at its own place and size; what travels is the window it is seen
    /// through, which grows from the pill's bounds to the popup's on the
    /// bouncy spring (its corners rounding from the pill's to the
    /// popup's), carrying the popup's surface colour and edge. The popup's
    /// content fades in over the last stretch of the travel, so the window
    /// reads as the pill unfolding into the popup, not as a dialog sliding
    /// down from the top bar. When the spring settles the window is the
    /// popup's own bounds and the plain layer takes over without a seam.
    fn rising_surface(&self, popup: AnyElement, viewport: Size<Pixels>) -> AnyElement {
        let Some(job) = self.rust_job.as_ref() else {
            return popup;
        };
        let (dialog, pill) = match (
            self.job_dialog_bounds.lock().ok().and_then(|b| *b),
            self.job_pill_bounds.lock().ok().and_then(|b| *b),
        ) {
            (Some(dialog), Some(pill)) => (dialog, pill),
            // Never drawn at its own bounds in this session: nothing to
            // grow towards; the popup is simply there.
            _ => return popup,
        };
        // The spring's raw value: it travels past 0 as it lands (the
        // bounce), and the window grows a touch past the popup then.
        let u = job.phase_t.value;
        let between = |a: f32, b: f32| a + (b - a) * u;
        let (x, y) = (
            between(f32::from(dialog.origin.x), f32::from(pill.origin.x)),
            between(f32::from(dialog.origin.y), f32::from(pill.origin.y)),
        );
        let (w, h) = (
            between(f32::from(dialog.size.width), f32::from(pill.size.width)).max(0.0),
            between(f32::from(dialog.size.height), f32::from(pill.size.height)).max(0.0),
        );
        let radius = between(28.0f32, 18.0f32).max(0.0);
        let shown = ((1.0 - u) / 0.5).clamp(0.0, 1.0);
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .rounded(px(radius))
            .overflow_hidden()
            .debug_selector(|| "rust-job-reveal".into())
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .child(
                // The popup, placed exactly where the plain layer places it
                // (centred in the window): the window-sized box is offset
                // back by the reveal window's own position.
                div()
                    .absolute()
                    .left(px(-x))
                    .top(px(-y))
                    .w(viewport.width)
                    .h(viewport.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(shown)
                    .child(popup),
            )
            .into_any_element()
    }

    /// Toggle the right-hand Build Status panel for the active job. The
    /// panel's spring (`build_panel`) follows this target in the tick.
    pub(super) fn toggle_rust_build(&mut self, cx: &mut Context<Self>) {
        let opened = self
            .rust_job
            .as_mut()
            .is_some_and(|job| {
                job.show_build = !job.show_build;
                job.show_build
            });
        if opened {
            // A newly opened panel starts at the latest compiler line.
            self.rust_build_scroll = ScrollHandle::new();
            self.rust_build_seen = 0;
            self.rust_activity_scroll = ScrollHandle::new();
            self.rust_activity_seen = 0;
        }
        cx.notify();
    }

    /// The popup's ghost while it sinks into the top bar's pill: a surface
    /// that moves, shrinks and rounds from the popup's bounds to the
    /// pill's on the spatial spring. It keeps the popup's colour until the
    /// last stretch, then fades into the pill; the scrim fades with it.
    /// (On the way back up the mounted popup itself travels — see
    /// `rising_surface`.)
    pub(super) fn render_rust_job_ghost(&self) -> AnyElement {
        let empty = || div().into_any_element();
        let Some(job) = self.rust_job.as_ref().filter(|job| job.ghost_shown()) else {
            return empty();
        };
        let (dialog, pill) = match (
            self.job_dialog_bounds.lock().ok().and_then(|b| *b),
            self.job_pill_bounds.lock().ok().and_then(|b| *b),
        ) {
            (Some(dialog), Some(pill)) => (dialog, pill),
            _ => return empty(),
        };
        let u = job.phase_t.value.clamp(0.0, 1.0);
        let between = |a: f32, b: f32| a + (b - a) * u;
        let x = between(f32::from(dialog.origin.x), f32::from(pill.origin.x));
        let y = between(f32::from(dialog.origin.y), f32::from(pill.origin.y));
        let w = between(f32::from(dialog.size.width), f32::from(pill.size.width));
        let h = between(f32::from(dialog.size.height), f32::from(pill.size.height));
        // The popup's 28 px corners become the pill's 18 px.
        let radius = between(28.0f32, 18.0f32);
        // Sinking: solid until the last stretch, then into the pill.
        let (opacity, scrim) = (1.0 - ((u - 0.65) / 0.35).clamp(0.0, 1.0), 1.0 - u);
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(color(ColorRole::SCRIM).opacity(0.32 * scrim)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(radius))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .border_1()
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .opacity(opacity),
            )
            .into_any_element()
    }

    /// The Material 3 card beside the Status Menu: the live status line,
    /// then the journal — everything the launcher did for this job, each
    /// line stamped with the seconds since the job began — and under it
    /// the builder's own stdout/stderr in a scrollable monospace log when
    /// the job builds. Both lists follow their newest lines unless the
    /// player scrolled up to read earlier ones.
    fn build_status_panel(&mut self) -> AnyElement {
        let (lines, count, journal, builds, status, status_role) = {
            let Some(job) = self.rust_job.as_ref() else {
                return div().into_any_element();
            };
            let progress = job.link.progress();
            // The panel shows the last hundred lines, not all three
            // hundred it keeps: a frame lays out and paints every line it
            // is given, and the lines above are scrolled out of view.
            let lines = progress.lines.iter().rev().take(BUILD_LOG_SHOWN).rev().cloned().collect::<Vec<_>>();
            let journal = job.link.activity();
            let status = build_status_line(job, &progress);
            let builds = job.involves_build();
            (lines, progress.line_count, journal, builds, status, status_ink(job, &progress))
        };
        // Follow new lines unless the player scrolled up to read earlier ones.
        let scroll = &self.rust_build_scroll;
        let at_bottom = scroll.offset().y <= BUILD_LOG_FOLLOW_SLACK - scroll.max_offset().y;
        if count != self.rust_build_seen && (at_bottom || self.rust_build_seen == 0) {
            scroll.scroll_to_bottom();
        }
        self.rust_build_seen = count;
        let scroll = &self.rust_activity_scroll;
        let at_bottom = scroll.offset().y <= BUILD_LOG_FOLLOW_SLACK - scroll.max_offset().y;
        if journal.len() != self.rust_activity_seen && (at_bottom || self.rust_activity_seen == 0) {
            scroll.scroll_to_bottom();
        }
        self.rust_activity_seen = journal.len();

        let mut activity = div().flex().flex_col().gap(sx(4.0));
        if journal.is_empty() {
            activity = activity.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Nothing done yet."),
            );
        }
        for entry in &journal {
            let (ink, weight, mark) = match entry.kind {
                ActivityKind::Step => (ColorRole::ON_SURFACE, FontWeight::MEDIUM, ""),
                ActivityKind::Detail => (ColorRole::ON_SURFACE_VARIANT, FontWeight::NORMAL, ""),
                ActivityKind::Done => (ColorRole::PRIMARY, FontWeight::MEDIUM, "\u{2713} "),
                ActivityKind::Asked => (ColorRole::TERTIARY, FontWeight::MEDIUM, "? "),
                ActivityKind::Answered => (ColorRole::TERTIARY, FontWeight::NORMAL, "  "),
                ActivityKind::Error => (ColorRole::ERROR, FontWeight::MEDIUM, "! "),
            };
            let indent = if matches!(entry.kind, ActivityKind::Detail | ActivityKind::Answered) {
                sx(12.0)
            } else {
                sx(0.0)
            };
            activity = activity.child(
                div()
                    .pl(indent)
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(sx(8.0))
                    .child(
                        m3_type(div(), TypeRole::LabelSmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("+{:.1}s", entry.at_s)),
                    )
                    .child(
                        m3_type(div().min_w_0(), TypeRole::BodySmall)
                            .font_weight(weight)
                            .text_color(color(ink))
                            .child(format!("{mark}{}", entry.text)),
                    ),
            );
        }

        let mut log = div().flex().flex_col().gap(sx(2.0));
        if lines.is_empty() {
            log = log.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(if builds {
                        "Waiting for the builder's first line…"
                    } else {
                        "This job builds nothing — the activity above is all it does."
                    }),
            );
        } else {
            for line in &lines {
                log = log.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .font_family(if cfg!(windows) { "Consolas" } else { "monospace" })
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(line.clone()),
                );
            }
        }
        let section = |title: &'static str| {
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(title)
        };
        let pane = |id: &'static str, scroll: &ScrollHandle, body: AnyElement| {
            div()
                .id(id)
                .debug_selector(move || format!("{id}-pane"))
                .flex_1()
                .min_h(sx(150.0))
                .w_full()
                .rounded(sx(18.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .p(rem(12.0))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(body)
        };

        MaterialCard::new("rust-job-build-status", CardVariant::Filled)
            .w(px(SPLIT_PANEL_WIDTH))
            .h(px(BUILD_PANEL_HEIGHT))
            .rounded(sx(28.0))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(rem(10.0))
                    .p(rem(20.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(10.0))
                            .child(role_icon("terminal", 20.0, ColorRole::PRIMARY))
                            .child(
                                m3_type(div(), TypeRole::TitleMedium)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Build Status"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .child(
                                div()
                                    .size(sx(8.0))
                                    .rounded_full()
                                    .bg(color(status_role))
                                    .flex_shrink_0(),
                            )
                            .child(
                                m3_type(div().min_w_0(), TypeRole::BodySmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(status),
                            ),
                    )
                    .child(section("Activity \u{2014} what the launcher did"))
                    .child(pane(
                        "rust-job-activity",
                        &self.rust_activity_scroll,
                        activity.into_any_element(),
                    ))
                    .child(section("Builder output"))
                    .child(pane(
                        "rust-job-build-log",
                        &self.rust_build_scroll,
                        log.into_any_element(),
                    )),
            )
            .into_any_element()
    }
}

fn build_status_line(job: &RustJob, progress: &JobProgress) -> String {
    if let Some(error) = &job.error {
        let first = error.lines().next().unwrap_or(error);
        return format!("Stopped: {first}");
    }
    if job.link.is_cancelled() {
        return "Cancelling the build…".to_string();
    }
    if progress.step == JobStep::Native {
        return if progress.message.is_empty() {
            "Building native mods…".to_string()
        } else {
            progress.message.clone()
        };
    }
    if progress.step == JobStep::Start {
        return "Build finished — starting the game…".to_string();
    }
    if progress.step == JobStep::Mods {
        return "Checking the mods…".to_string();
    }
    "Waiting for the native build…".to_string()
}

fn status_ink(job: &RustJob, progress: &JobProgress) -> ColorRole {
    if job.error.is_some() {
        ColorRole::ERROR
    } else if progress.step == JobStep::Start && job.running {
        ColorRole::PRIMARY
    } else {
        ColorRole::ON_SURFACE_VARIANT
    }
}

fn text_action(
    id: &'static str,
    label: &'static str,
    cx: &mut Context<JavaClientView>,
    action: impl Fn(&mut JavaClientView, &mut Context<JavaClientView>) + 'static,
) -> impl IntoElement {
    dialogs::hover_text_button(
        material_button(id, ButtonVariant::Text)
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| action(this, cx))),
    )
}

fn job_title(job: &RustJob) -> String {
    let title = job.kind.title();
    match job.error {
        Some(_) => format!("{title} — something went wrong"),
        None => title.to_string(),
    }
}

fn job_body(job: &RustJob, now_ms: f64) -> Div {
    // The step, its fraction and its message — not the whole progress,
    // which would copy every build line the job has kept, each frame.
    let summary = job.link.summary();
    let steps = step_rows_at(job.kind, summary.step, summary.fraction, &summary.message, job.error.as_deref());
    div()
        .flex()
        .flex_col()
        .gap(rem(14.0))
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(job.name.clone()),
        )
        .child(preparing::render_steps(&steps, now_ms))
}

fn question_body(question: &Question) -> Div {
    let items = question.items.iter().map(|item| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(10.0))
            .child(role_icon("extension", 18.0, ColorRole::PRIMARY))
            .child(
                m3_type(div().flex_1().min_w_0(), TypeRole::TitleSmall)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(item.clone()),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap(rem(14.0))
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(question.text.clone()),
        )
        .when(!question.items.is_empty(), |body| {
            body.child(
                div()
                    .id("rust-job-question-items")
                    .max_h(sx(220.0))
                    .overflow_y_scrollbar()
                    .p(rem(12.0))
                    .rounded(sx(18.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .children(items),
            )
        })
}
