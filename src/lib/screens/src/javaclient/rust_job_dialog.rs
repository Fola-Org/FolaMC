//! The popup of a Rust job: the steps with Cancel, a question, or what went
//! wrong with Retry — the Status Menu — and, in a window of its own beside
//! it, the Build Status panel with the launcher's journal and the builder's
//! own output.

use crate::scale::sx;
use gpui_kit_material::tokens::elevation;
use super::dialogs::{bounds_recorder, resting_bounds_recorder, resting_rect, RestingBounds};
use super::preparing::{Scrim, container_transform, stops_presses, window_at, Travel};
use super::rust_job::{
    build_failed, build_panel_target, compiler_line, step_rows_at, ActivityKind, JobKind, JobPhase,
    JobProgress, JobStep, Question, RustJob,
};
use super::*;
use gpui_kit::component::scroll::ScrollableElement;


/// How close the log's scroll position must be to the bottom to keep
/// following new lines (GPUI's scroll offset is negative going down).
const BUILD_LOG_FOLLOW_SLACK: Pixels = px(24.0);
/// The closest the fullscreen build log comes to the window's edge.
const LOG_FULL_MARGIN: f32 = 24.0;
/// When none of the builder's lines reads like the compiler's, the failed
/// menu shows this many of its last lines instead.
const FAILED_LOG_FALLBACK: usize = 30;
/// Width of the Build Status panel.
const SPLIT_PANEL_WIDTH: f32 = 440.0;
/// How many build log lines the panel lays out; the newest ones.
const BUILD_LOG_SHOWN: usize = 100;
/// The Build Status panel is taller than the Status Menu beside it.
const BUILD_PANEL_HEIGHT: f32 = 520.0;
/// The air between the Build Status panel and the Status Menu, beside it or
/// under it.
const BUILD_PANEL_GAP: f32 = 18.0;
/// The closest the Build Status panel comes to the window's edge.
const BUILD_PANEL_MARGIN: f32 = 16.0;
/// The Status Menu's width.
const MENU_WIDTH: f32 = 480.0;

impl JavaClientView {
    /// The Status Menu, on its own. At rest it is the plain layer's; on its
    /// way to or from the top bar's pill it is drawn through the travelling
    /// window (`travelling_menu`), scrim and all. The Build Status panel is
    /// a window of its own (`render_rust_build_status`): the menu only says
    /// where it rests and which button it comes out of.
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
        // A build that failed is said so, and shows the compiler's lines.
        let failed = build_failed(job);
        let (headline, body) = match &question {
            Some(question) => (question.title.to_string(), question_body(question)),
            None if failed => ("Build failed".to_string(), failed_body(job, window.viewport_size())),
            None => (job_title(job), job_body(job, now_ms)),
        };
        let is_running = job.running;
        let is_cancelling = job.link.is_cancelled();
        let show_build = job.show_build;
        let phase = job.phase;
        // Where the menu is on its way between the pill and its own place,
        // read off the phase's spring: 0 at the pill, 1 at the menu. It is
        // the same number both ways, so the sink is the rise run backwards.
        let travel = 1.0 - job.phase_t.value;
        let view = cx.entity().downgrade();
        // Closing the menu means something only at rest. While it travels, a
        // press on the scrim (or on its Close) would send it back to the
        // start of its travel, or answer "no" to a question that is still
        // on its way up.
        let close = |this: &mut JavaClientView, cx: &mut Context<JavaClientView>| {
            // The fullscreen log is over the menu, and the menu keeps the
            // keyboard: its Escape arrives here, and is the log's.
            if this.rust_job.as_ref().is_some_and(|job| job.log_full.value > 0.01) {
                this.close_rust_build_log(cx);
                return;
            }
            if this.rust_job.as_ref().is_some_and(|job| job.phase == JobPhase::Open) {
                this.close_rust_job(cx);
            }
        };
        let dialog_bounds = Arc::clone(&self.job_dialog_bounds);
        let build_button_bounds = Arc::clone(&self.job_build_button_bounds);
        let log_button_bounds = Arc::clone(&self.job_log_button_bounds);
        let viewport = window.viewport_size();
        let mut dialog = MaterialDialog::new("rust-job-dialog")
            .size(DialogSize::Medium)
            .width(MENU_WIDTH)
            .headline(headline)
            .close_button("Close")
            .content(dialog_content(body))
            .dismiss_on_scrim(!is_running)
            .on_dismiss(move |_, cx| {
                let _ = view.update(cx, |this, cx| close(this, cx));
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
                dialog.action(build_action(
                    "rust-job-build",
                    if show_build { "Hide build" } else { "Show build" },
                    build_button_bounds,
                    cx,
                ))
                // Sinks the menu into the top bar's pill, carrying its
                // content; the job itself keeps running there.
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
                let mut stopped = dialog;
                if show_build {
                    stopped = stopped.action(build_action(
                        "rust-job-build",
                        "Hide build",
                        build_button_bounds,
                        cx,
                    ));
                }
                if failed {
                    // Five actions do not fit the menu's row. With the panel
                    // open its own Copy is at hand, so the menu's Copy log
                    // steps aside for Hide build.
                    if !show_build {
                        stopped = stopped.action(text_action(
                            "rust-job-copy-log",
                            "Copy log",
                            cx,
                            copy_build_log,
                        ));
                    }
                    stopped = stopped.action(
                        div()
                            .relative()
                            .child(text_action(
                                "rust-job-show-log",
                                "Show log",
                                cx,
                                Self::open_rust_build_log,
                            ))
                            // The fullscreen log grows out of this button.
                            .child(bounds_recorder(log_button_bounds)),
                    );
                }
                stopped
                    .action(text_action("rust-job-close", "Close", cx, Self::close_rust_job))
                    .action(
                        material_button("rust-job-retry", ButtonVariant::Filled)
                            .icon(button_icon("refresh"))
                            .child("Retry")
                            .on_click(cx.listener(|this, _, _, cx| this.retry_rust_job(cx))),
                    )
            }
        };
        // The wrapper is exactly the menu's size, as `tracked_surface`'s is,
        // so the canvas inside measures it — and records where the menu
        // *rests*, which is another thing: the plain layer centres the menu,
        // so its resting rectangle follows from its size alone. The canvas
        // must not record where the menu was laid out this frame, because on
        // its way the window carries it at an offset, and a rectangle
        // recorded mid-flight would become the next frame's target — the
        // window would drift towards the pill and the hand-over would jump.
        // Measuring on every frame the menu is mounted keeps the target true
        // to the menu as it is now: one whose content changed while it sat in
        // the pill (a question) comes back towards the place it will really
        // land. The canvas is absolute inside the wrapper, never the wrapper
        // absolute itself: in the plain layer that left the wrapper with
        // nothing to size it — a 0×0 point at the window's centre, the menu
        // laid out from it towards the bottom-right and the window travelling
        // to a dot.
        let tracked = div()
            .relative()
            .debug_selector(|| "rust-job-surface".into())
            .child(dialog)
            .child(resting_bounds_recorder(dialog_bounds, viewport));
        let tracked: AnyElement = tracked.into_any_element();
        // The layer's own entrance stays out of the travel (the travel is
        // the motion), and the scrim travels with the window: full under
        // the menu at rest, gone when the window is the pill.
        let travelling = matches!(phase, JobPhase::Sinking | JobPhase::Rising);
        let (surface, enter, at) = if travelling {
            (self.travelling_menu(tracked, travel), false, travel)
        } else {
            (tracked, true, 1.0)
        };
        self.dialog_layer_travel("rust-job-dialog", surface, close, enter, 1.0, at, cx)
    }

    /// The two ends of the Status Menu's travel: the top bar's pill, and
    /// the menu's own resting rectangle. Neither is known before it has
    /// been laid out once.
    fn menu_travel(&self) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let menu = self.job_dialog_bounds.lock().ok().and_then(|b| *b)?;
        let pill = self.job_pill_bounds.lock().ok().and_then(|b| *b)?;
        Some((pill, menu))
    }

    /// The Status Menu on its way between the pill and its own place, drawn
    /// through the window that is the pill at `u = 0` — its bounds, its
    /// corner, its colour — and the menu at `u = 1`, carrying the menu's
    /// content: the part nearest the pill shows first, the content is gone
    /// before the window moves into the pill and appears as the window
    /// lands back on the menu. Neither hand-over has a seam: the pill's window takes
    /// over from the pill, and the plain layer takes over from a window
    /// that is already the menu. The pill's corner is scaled with the UI;
    /// the kit dialog's is a fixed 28 px.
    fn travelling_menu(&self, menu: AnyElement, u: f32) -> AnyElement {
        match self.menu_travel() {
            Some((pill, menu_bounds)) => container_transform(
                Travel::new(pill, menu_bounds, f32::from(sx(18.0)), 28.0, menu)
                    .at(u)
                    .ink(color(ColorRole::SECONDARY_CONTAINER), color(ColorRole::SURFACE_CONTAINER_HIGH)),
            ),
            // Never laid out at either end in this session: nothing to
            // travel between; the menu is simply there (a plain surface, so
            // it stops its own presses).
            None => stops_presses(div()).child(menu).into_any_element(),
        }
    }

    /// The Status Menu's window this frame: what the player sees of the
    /// menu, at rest or on its way.
    fn menu_window(&self) -> Option<Bounds<Pixels>> {
        let (pill, menu) = self.menu_travel()?;
        let Some(job) = self.rust_job.as_ref() else {
            return Some(menu);
        };
        if !matches!(job.phase, JobPhase::Sinking | JobPhase::Rising) {
            return Some(menu);
        }
        let rect = window_at(pill, menu, f32::from(sx(18.0)), 28.0, 1.0 - job.phase_t.value);
        Some(Bounds {
            origin: point(px(rect.x), px(rect.y)),
            size: size(px(rect.w), px(rect.h)),
        })
    }

    /// Show or hide the Build Status panel for the active job. The panel's
    /// spring (`build_panel`) follows the result in the tick — beside a
    /// menu at rest, that is (`build_panel_target`).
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

    /// Close the Build Status panel: it shrinks back into the Show build
    /// button. The Status Menu stays as it is.
    pub(super) fn close_rust_build(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.rust_job.as_mut() {
            job.show_build = false;
        }
        cx.notify();
    }

    /// The Build Status panel in a window of its own, grown out of the Show
    /// build button and shrunk back into it on the bouncy spring (raw
    /// value, so it lands past its resting place and springs back). It is
    /// mounted while it is on its way — in or out — and from the frame the
    /// menu comes to rest with the panel asked for, which is when it starts
    /// out of the button. Asked for while the menu is still travelling, it
    /// is not mounted at all: a window at the spring's zero would sit on the
    /// button as a blank pill over its label. The panel rests beside the
    /// Status Menu (`build_panel_rest`). Its layer sits over the menu's and
    /// leaves the menu its presses (`dialog_layer_beside`): two windows,
    /// both in use. A press anywhere else closes the panel alone — the menu
    /// beneath it stays.
    pub(super) fn render_rust_build_status(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let empty = || div().into_any_element();
        let Some(job) = self
            .rust_job
            .as_ref()
            .filter(|job| job.build_panel.value > 0.01 || build_panel_target(job.show_build, job.phase) == 1.0)
        else {
            return empty();
        };
        let u = job.build_panel.value;
        let viewport = window.viewport_size();
        let panel_size = size(sx(SPLIT_PANEL_WIDTH), sx(BUILD_PANEL_HEIGHT));
        // Where the panel rests follows the rule every frame, from the menu
        // as it rests now: a window resized or a menu that grew while the
        // panel was open moves its resting place with them. (A rectangle
        // recorded from the panel's own last frame at rest would not: at
        // rest the window is that rectangle, so it would record itself
        // forever and the panel would stay put while the menu moved.)
        // Before the menu was ever laid out there is no rule to apply, and
        // the panel waits in the middle of the window.
        let rest = self
            .job_dialog_bounds
            .lock()
            .ok()
            .and_then(|b| *b)
            .map_or_else(|| resting_rect(panel_size, viewport), |menu| build_panel_rest(menu, panel_size, viewport));
        // The menu's window this frame: the layer above it must let the
        // menu keep its presses.
        let kept = self.menu_window();
        let panel = div()
            .relative()
            .debug_selector(|| "rust-build-status-surface".into())
            .child(self.build_status_panel(cx))
            .into_any_element();
        let Some(button) = self.job_build_button_bounds.lock().ok().and_then(|b| *b) else {
            // The button was never laid out (the panel is asked for before
            // the menu's first frame): nothing to grow out of, so the panel
            // is simply at its place.
            let surface = stops_presses(div())
                .absolute()
                .left(rest.origin.x)
                .top(rest.origin.y)
                .w(rest.size.width)
                .h(rest.size.height)
                .child(panel);
            return self.dialog_layer_beside(
                "rust-build-status",
                surface,
                Self::close_rust_build,
                false,
                Scrim::Shade(0.0),
                kept,
                cx,
            );
        };
        // The button's corner is the hover pill's, scaled with the UI; the
        // panel's is the card's own. The window is the menu's colour at the
        // button and the panel's own at the panel — a filled card's
        // surface-container-highest, not a dialog's — and rests flat, as a
        // filled card does.
        let surface = container_transform(
            Travel::new(button, rest, f32::from(sx(20.0)), f32::from(sx(28.0)), panel)
                .ink(color(ColorRole::SURFACE_CONTAINER_HIGH), color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .elevation(elevation::level0())
                .at(u),
        );
        self.dialog_layer_beside(
            "rust-build-status",
            surface,
            Self::close_rust_build,
            false,
            Scrim::Shade(0.0),
            kept,
            cx,
        )
    }

    /// Show the whole builder output, grown out of the button that was
    /// pressed. A travel already under way is left to finish.
    pub(super) fn open_rust_build_log(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(job) = self.rust_job.as_mut() {
            if job.log_full.is_settled() {
                job.log_full.set_target(1.0, now);
            }
        }
        // A newly opened log starts at the latest compiler line.
        self.rust_log_full_scroll = ScrollHandle::new();
        self.rust_log_full_seen = 0;
        cx.notify();
    }

    /// Close the fullscreen log: it shrinks back into its button. While it
    /// travels — in or out — a press changes nothing, so a double press
    /// cannot turn the window around mid-flight.
    pub(super) fn close_rust_build_log(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(job) = self.rust_job.as_mut() {
            if job.log_full.is_settled() && job.log_full.value > 0.5 {
                // The way back starts at once (`M3Motion::depart`).
                job.log_full.depart(0.0, now);
            }
        }
        cx.notify();
    }

    /// The fullscreen build log in a window of its own over the menu and
    /// the panel, grown out of the button that showed it and shrunk back
    /// into it on the bouncy spring. It is mounted while it travels and
    /// while it rests open; a job that is gone takes it along. Its layer
    /// takes every press in the window: a press outside the log closes the
    /// log alone.
    pub(super) fn render_rust_build_log(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(job) = self.rust_job.as_ref().filter(|job| job.log_full.value > 0.01) else {
            return div().into_any_element();
        };
        let u = job.log_full.value;
        let rest = log_full_rest(window.viewport_size());
        let log = div()
            .relative()
            .debug_selector(|| "rust-build-log-fullscreen-surface".into())
            .child(self.build_log_view(cx))
            .into_any_element();
        let Some(button) = self.job_log_button_bounds.lock().ok().and_then(|b| *b) else {
            // The button was never laid out: nothing to grow out of, so the
            // log is simply at its place.
            let surface = stops_presses(div())
                .absolute()
                .left(rest.origin.x)
                .top(rest.origin.y)
                .w(rest.size.width)
                .h(rest.size.height)
                .child(log);
            return self.dialog_layer_travel(
                "rust-build-log-fullscreen",
                surface,
                Self::close_rust_build_log,
                false,
                1.0,
                u,
                cx,
            );
        };
        // The button's corner is the hover pill's; the log's is the card's.
        // The log is a flat surface: the window paints no shadow under it.
        let surface = container_transform(
            Travel::new(button, rest, f32::from(sx(20.0)), 28.0, log)
                .elevation(elevation::level0())
                .at(u),
        );
        self.dialog_layer_travel(
            "rust-build-log-fullscreen",
            surface,
            Self::close_rust_build_log,
            false,
            1.0,
            u,
            cx,
        )
    }

    /// The fullscreen log's content: its title with Copy and Close, the live
    /// status line, and every line the builder has kept — all of them, not
    /// the panel's newest hundred — following the newest unless the player
    /// scrolled up to read earlier ones.
    fn build_log_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (lines, count, name, status, status_role) = {
            let Some(job) = self.rust_job.as_ref() else {
                return div().into_any_element();
            };
            let progress = job.link.progress();
            let lines: Vec<String> = progress.lines.iter().cloned().collect();
            let status = build_status_line(job, &progress);
            (lines, progress.line_count, job.name.clone(), status, status_ink(job, &progress))
        };
        // Follow new lines unless the player scrolled up to read earlier ones.
        let scroll = &self.rust_log_full_scroll;
        let at_bottom = scroll.offset().y <= BUILD_LOG_FOLLOW_SLACK - scroll.max_offset().y;
        if count != self.rust_log_full_seen && (at_bottom || self.rust_log_full_seen == 0) {
            scroll.scroll_to_bottom();
        }
        self.rust_log_full_seen = count;

        let mut log = div().flex().flex_col().gap(sx(2.0));
        if lines.is_empty() {
            log = log.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Waiting for the builder's first line…"),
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
        let scroll = self.rust_log_full_scroll.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .p(rem(20.0))
            .rounded(sx(28.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(role_icon("terminal", 20.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div().min_w_0(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!("Build output \u{2014} {name}")),
                    )
                    .child(div().flex_1())
                    // The whole builder output, not only what is on
                    // screen: a copy is for a bug report.
                    .child(
                        IconButton::new(
                            "rust-job-log-full-copy",
                            button_icon("content_copy"),
                            "Copy the builder output",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| copy_build_log(this, cx))),
                    )
                    .child(
                        IconButton::new(
                            "rust-job-log-full-close",
                            button_icon("close"),
                            "Close the fullscreen build log",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| this.close_rust_build_log(cx))),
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
            .child(
                div()
                    .id("rust-job-log-full")
                    .debug_selector(|| "rust-job-log-full-pane".into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded(sx(18.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .p(rem(12.0))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(log),
            )
            .into_any_element()
    }

    /// The Material 3 card that is the Build Status panel: its title with
    /// Copy, Fullscreen and Close; then the live status line; then the
    /// journal — everything the launcher did for this job, each line
    /// stamped with the seconds since the job began — and under it the
    /// builder's own stdout/stderr in a scrollable monospace log when the
    /// job builds. Both lists follow their newest lines unless the player
    /// scrolled up to read earlier ones.
    fn build_status_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
            .w(sx(SPLIT_PANEL_WIDTH))
            .h(sx(BUILD_PANEL_HEIGHT))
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
                            )
                            .child(div().flex_1())
                            // The whole builder output, not only the lines
                            // on screen: a copy is for a bug report.
                            .child(
                                IconButton::new(
                                    "rust-job-build-copy",
                                    button_icon("content_copy"),
                                    "Copy the builder output",
                                )
                                .button_size(ButtonSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let output = this
                                        .rust_job
                                        .as_ref()
                                        .map(|job| {
                                            job.link
                                                .progress()
                                                .lines
                                                .iter()
                                                .map(String::as_str)
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        })
                                        .unwrap_or_default();
                                    cx.write_to_clipboard(ClipboardItem::new_string(output));
                                })),
                            )
                            // The fullscreen build log grows out of this
                            // button: the wrapper is exactly its size, so
                            // the canvas inside records the button's
                            // rectangle wherever the panel is laid out.
                            .child(
                                div()
                                    .relative()
                                    .child(
                                        IconButton::new(
                                            "rust-job-build-fullscreen",
                                            button_icon("fullscreen"),
                                            "Show the build log fullscreen",
                                        )
                                        .button_size(ButtonSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| this.open_rust_build_log(cx))),
                                    )
                                    .child(bounds_recorder(Arc::clone(&self.job_log_button_bounds))),
                            )
                            .child(
                                IconButton::new(
                                    "rust-job-build-close",
                                    button_icon("close"),
                                    "Close the Build Status",
                                )
                                .button_size(ButtonSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| this.close_rust_build(cx))),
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

/// The Show build / Hide build action, with the rectangle the Build Status
/// panel grows out of and shrinks back into recorded into `bounds`. The
/// wrapper is exactly the action's size (it is one item of the dialog's
/// actions row), so the canvas inside records the button's own rectangle
/// wherever the menu is laid out.
fn build_action(
    id: &'static str,
    label: &'static str,
    bounds: RestingBounds,
    cx: &mut Context<JavaClientView>,
) -> impl IntoElement {
    div()
        .relative()
        .child(text_action(id, label, cx, JavaClientView::toggle_rust_build))
        .child(bounds_recorder(bounds))
}

/// Where the Build Status panel rests, given the Status Menu's `menu`: as
/// near the menu as its own size allows. Beside it first — a gap to the
/// menu's right, centred on the menu's middle — when the window is wide
/// enough; under it otherwise, centred on the menu with the same gap, when
/// the window is tall enough; over the menu's middle when there is room for
/// neither. Whatever comes of that is then held `BUILD_PANEL_MARGIN` inside
/// the window, so the panel's Close is always reachable.
pub(super) fn build_panel_rest(
    menu: Bounds<Pixels>,
    panel: Size<Pixels>,
    viewport: Size<Pixels>,
) -> Bounds<Pixels> {
    let (gap, margin) = (
        BUILD_PANEL_GAP * crate::scale::ui_scale(),
        BUILD_PANEL_MARGIN * crate::scale::ui_scale(),
    );
    let (w, h) = (f32::from(panel.width), f32::from(panel.height));
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let middle = menu.center();
    let beside = point(f32::from(menu.right()) + gap, f32::from(middle.y) - h / 2.0);
    let below = point(f32::from(middle.x) - w / 2.0, f32::from(menu.bottom()) + gap);
    let over = point(f32::from(middle.x) - w / 2.0, f32::from(middle.y) - h / 2.0);
    let origin = if beside.x + w <= vw - margin {
        beside
    } else if below.y + h <= vh - margin {
        below
    } else {
        over
    };
    // A panel wider or taller than the window minus its margins is held to
    // the margin on its start side, and runs off the far side.
    let x = origin.x.clamp(BUILD_PANEL_MARGIN, (vw - margin - w).max(BUILD_PANEL_MARGIN));
    let y = origin.y.clamp(BUILD_PANEL_MARGIN, (vh - margin - h).max(BUILD_PANEL_MARGIN));
    Bounds { origin: point(px(x), px(y)), size: panel }
}

#[cfg(test)]
mod tests {
    use super::{
        build_panel_rest, resting_rect, BUILD_PANEL_GAP, BUILD_PANEL_HEIGHT, BUILD_PANEL_MARGIN,
        SPLIT_PANEL_WIDTH,
    };
    use gpui_kit::{point, px, size, Bounds, Pixels};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    fn near(a: Pixels, b: f32) -> bool {
        (f32::from(a) - b).abs() <= 0.01
    }

    #[test]
    fn the_centred_rest_is_the_middle_of_the_window() {
        let rest = resting_rect(size(px(480.0), px(300.0)), size(px(1100.0), px(720.0)));
        assert!(near(rest.origin.x, 310.0) && near(rest.origin.y, 210.0), "{rest:?}");
    }

    /// Room on the right: the panel sits beside the menu, a gap from its
    /// edge, centred on the menu's middle.
    #[test]
    fn the_panel_rests_beside_the_menu_when_the_right_is_free() {
        let menu = rect(560.0, 250.0, 480.0, 300.0);
        let rest = build_panel_rest(menu, size(px(SPLIT_PANEL_WIDTH), px(BUILD_PANEL_HEIGHT)), size(px(1600.0), px(800.0)));
        assert!(near(rest.origin.x, 1040.0 + BUILD_PANEL_GAP) && near(rest.origin.y, 400.0 - BUILD_PANEL_HEIGHT / 2.0), "{rest:?}");
        assert_eq!(rest.size, size(px(SPLIT_PANEL_WIDTH), px(BUILD_PANEL_HEIGHT)));
    }

    /// The panel's right edge would leave the window: it drops under the
    /// menu instead, centred on it, a gap below it.
    #[test]
    fn the_panel_drops_under_the_menu_when_the_right_is_taken() {
        let menu = rect(310.0, 150.0, 480.0, 300.0);
        let rest = build_panel_rest(menu, size(px(SPLIT_PANEL_WIDTH), px(BUILD_PANEL_HEIGHT)), size(px(1100.0), px(1200.0)));
        assert!(near(rest.origin.x, 550.0 - SPLIT_PANEL_WIDTH / 2.0) && near(rest.origin.y, 450.0 + BUILD_PANEL_GAP), "{rest:?}");
    }

    /// Under the menu it would leave the window too: the panel takes the
    /// middle of the menu, over it.
    #[test]
    fn the_panel_takes_the_menu_s_middle_when_neither_side_has_room() {
        let menu = rect(310.0, 210.0, 480.0, 300.0);
        let rest = build_panel_rest(menu, size(px(SPLIT_PANEL_WIDTH), px(BUILD_PANEL_HEIGHT)), size(px(1100.0), px(720.0)));
        assert!(near(rest.origin.x, 550.0 - SPLIT_PANEL_WIDTH / 2.0) && near(rest.origin.y, 360.0 - BUILD_PANEL_HEIGHT / 2.0), "{rest:?}");
    }

    /// Beside the menu but off the window's top or bottom edge, the panel
    /// is held inside by the margin; a window shorter than the panel holds
    /// it at the top margin and lets it run off the bottom.
    #[test]
    fn the_panel_is_held_inside_the_window() {
        let panel = size(px(SPLIT_PANEL_WIDTH), px(BUILD_PANEL_HEIGHT));
        let menu = rect(560.0, 40.0, 480.0, 200.0);
        let rest = build_panel_rest(menu, panel, size(px(1600.0), px(600.0)));
        assert!(near(rest.origin.y, BUILD_PANEL_MARGIN), "a menu high in the window: {rest:?}");
        let rest = build_panel_rest(rect(560.0, 360.0, 480.0, 200.0), panel, size(px(1600.0), px(600.0)));
        assert!(near(rest.origin.y, 600.0 - BUILD_PANEL_MARGIN - BUILD_PANEL_HEIGHT), "a menu low in the window: {rest:?}");
        let rest = build_panel_rest(menu, panel, size(px(1600.0), px(400.0)));
        assert!(near(rest.origin.y, BUILD_PANEL_MARGIN), "shorter than the panel: {rest:?}");
        // Under the menu, a menu so far right that the panel centred on it
        // would leave the window: held by the margin on that side.
        let rest = build_panel_rest(rect(700.0, 40.0, 480.0, 200.0), panel, size(px(1100.0), px(1200.0)));
        assert!(near(rest.origin.x, 1100.0 - BUILD_PANEL_MARGIN - SPLIT_PANEL_WIDTH), "{rest:?}");
    }
}

/// The whole builder output on the clipboard, oldest line first.
fn copy_build_log(this: &mut JavaClientView, cx: &mut Context<JavaClientView>) {
    let output = this
        .rust_job
        .as_ref()
        .map(|job| {
            job.link
                .progress()
                .lines
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    cx.write_to_clipboard(ClipboardItem::new_string(output));
}

/// Where the fullscreen build log rests: the window, less a margin all
/// round, so its Close is always inside the window.
fn log_full_rest(viewport: Size<Pixels>) -> Bounds<Pixels> {
    let inner = |edge: Pixels| px((f32::from(edge) - LOG_FULL_MARGIN * 2.0).max(0.0));
    resting_rect(size(inner(viewport.width), inner(viewport.height)), viewport)
}

/// The body of a failed build's menu: the first line of the error, then the
/// compiler's lines — what it complained about, and where — or the builder's
/// last lines when none of them reads that way, in a pane the window can
/// hold however short it is.
fn failed_body(job: &RustJob, viewport: Size<Pixels>) -> Div {
    let progress = job.link.progress();
    let mut lines: Vec<String> =
        progress.lines.iter().filter(|line| compiler_line(line)).cloned().collect();
    if lines.is_empty() {
        lines = progress.lines.iter().rev().take(FAILED_LOG_FALLBACK).rev().cloned().collect();
    }
    let first = job.error.as_deref().and_then(|error| error.lines().next()).unwrap_or_default();
    let cap = px((f32::from(viewport.height) - 400.0).max(160.0));
    let mut log = div().flex().flex_col().gap(sx(2.0));
    if lines.is_empty() {
        log = log.child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("The builder said nothing before it stopped."),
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
    div()
        .flex()
        .flex_col()
        .gap(rem(14.0))
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(job.name.clone()),
        )
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ERROR))
                .child(first.to_string()),
        )
        .child(
            div()
                .id("rust-job-failed-log")
                .max_h(cap)
                .overflow_y_scrollbar()
                .p(rem(12.0))
                .rounded(sx(18.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(log),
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
