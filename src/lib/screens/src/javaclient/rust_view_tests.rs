//! The Rust screens drawn without a window: no account, no connection.

use crate::scale::sx;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::{point, px, size, Bounds, Entity, Modifiers, TestAppContext, VisualTestContext};

use super::dialogs::CreatePage;
use super::modpack_groupselect::DestinationPending;
use super::modpage::empty_item;
use super::launch::LiveGame;
use super::rust_job::{JobKind, JobPhase, JobProgress, JobStep, Question, RustJob};
use super::rust_job::ActivityKind as JobActivity;
use super::rust_play::Started;
use super::update_popup::DownloadState;
use super::{engine, JavaClientView};
use crate::launcher::java::catalog::CatalogItem;
use crate::launcher::rust::index::{Index, IndexOrigin, LoadedIndex};
use crate::launcher::rust::instances;
use crate::launcher::rust::release::ReleaseChannel;
use crate::nav::RootNav;
use folamc_ui_kit::assets::Engine;

/// The view in Rust mode, on data of its own.
fn open_rust(cx: &mut TestAppContext) -> (Entity<JavaClientView>, &mut VisualTestContext) {
    static HOME: std::sync::Once = std::sync::Once::new();
    HOME.call_once(|| {
        let home = std::env::temp_dir().join(format!("folamc-rust-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::env::set_var("FOLAMC_HOME", &home);
        let mut settings = crate::launcher::data::load_settings().unwrap_or_default();
        settings.engine = Some("rust".into());
        settings.advanced.work_offline = true;
        settings.updater.auto_check = false;
        crate::launcher::data::save_settings(&settings).unwrap();
    });
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| JavaClientView::new(nowhere(), cx));
    cx.simulate_resize(size(sx(1100.0), sx(720.0)));
    view.update(cx, |view, _| {
        assert!(view.engine == Engine::Rust);
        // As if the list were on its way: nothing is fetched here.
        view.dialogs.rust.is_loading = true;
    });
    draw(cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// One frame as the platform delivers it: the next-frame callbacks run (the
/// theme's one chain steps there), then the window draws. The test platform
/// never delivers a frame by itself and `draw` goes straight to the window.
fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.simulate_next_frame(cx));
    draw(cx);
}

/// The plain layer's own entrance (`dialog_layer_beside` in preparing.rs:
/// the surface mounts 28 px low and rises into place over 300 ms) is a gpui
/// animation, and in a test it reads the executor's clock: real frames and
/// `thread::sleep` never advance it, so a surface read after its travel
/// rests exactly where the entrance had got to — half risen, 14 px low.
/// (The launcher's springs are not animations: they read real time, so
/// they do settle in a test.) Move the clock past the entrance, let the
/// frame it asks for arrive, and draw.
fn settle_entrance(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    draw(cx);
}

/// Where a travelling window is on its way, read from the frame itself:
/// each of its edges is `a + (b - a) · u` (`window_at`), so its size says
/// `u` on the axis where `from` and `to` differ most. The spring sampled
/// after the frame is further along than the window was painted — its clock
/// is real time and the frame is 16 ms old by the time the test reads it (a
/// window painted at u = 0.08 was checked against 0.28). `None` when the two
/// rects are nearly the same size on both axes: then no size says `u`.
fn travelled(from: Bounds<gpui_kit::Pixels>, to: Bounds<gpui_kit::Pixels>, window: Bounds<gpui_kit::Pixels>) -> Option<f32> {
    let axes = [
        (f32::from(to.size.width - from.size.width), f32::from(window.size.width - from.size.width)),
        (f32::from(to.size.height - from.size.height), f32::from(window.size.height - from.size.height)),
    ];
    let (span, gone) = axes.iter().copied().max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
    (span.abs() > 40.0).then(|| gone / span)
}

/// Whether `at` lies on the segment from `a` to `b` (within a pixel and a
/// half): for a window whose two rects share their size, which is all
/// `travelled` can say of it — its origin is still on the line between them.
fn on_line(a: gpui_kit::Point<gpui_kit::Pixels>, b: gpui_kit::Point<gpui_kit::Pixels>, at: gpui_kit::Point<gpui_kit::Pixels>) -> bool {
    let (ax, ay, bx, by, px_, py) = (
        f32::from(a.x), f32::from(a.y), f32::from(b.x), f32::from(b.y), f32::from(at.x), f32::from(at.y),
    );
    let (dx, dy) = (bx - ax, by - ay);
    let length = (dx * dx + dy * dy).sqrt();
    if length < 1.0 {
        return (px_ - ax).abs() <= 1.5 && (py - ay).abs() <= 1.5;
    }
    ((px_ - ax) * dy - (py - ay) * dx).abs() / length <= 1.5
        && px_ >= ax.min(bx) - 1.5 && px_ <= ax.max(bx) + 1.5 && py >= ay.min(by) - 1.5 && py <= ay.max(by) + 1.5
}

/// One frame of a travel as the launcher would have it: the test clock
/// moves with the real one. The launcher's springs read real time, but
/// every gpui animation — the plain layer's entrance, and the entrances of
/// the content a window carries, which start again when the content moves
/// from the window into the layer (`with_animation` state belongs to an
/// element's place in the tree) — reads the executor's clock, which nothing
/// moves unless the test does. Unmoved, a carried dialog stayed at the height
/// its half-played entrance gave it (484 against the 427.5 it rests at) and
/// the hand-over looked a jump.
fn step(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    draw(cx);
}

fn started(child: std::process::Child) -> Started {
    Started { child, token: "secret-token".into(), intro: vec!["Launching".into()] }
}

fn new_instance(name: &str) -> String {
    let cfg = instances::new_config(name, "26.4.1", "nightly-2026-12-25-0342a42", 3);
    instances::create_in_group(&cfg, None).unwrap()
}

#[gpui_kit::test]
fn the_create_dialog_offers_both_providers_but_no_sunrise(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| view.open_create_dialog(cx));
    draw(cx);
    view.update(cx, |view, cx| view.set_create_page(CreatePage::Custom, cx));
    draw(cx);

    view.update(cx, |view, cx| view.submit_rust_instance(cx));
    draw(cx);

    view.read_with(cx, |view, _| {
        assert!(view.dialogs.status_error);
        assert!(!view.dialogs.group_select.open);
    });
    view.update(cx, |view, cx| {
        view.dialogs.version_picker_open = true;
        cx.notify();
    });
    draw(cx);
}

#[gpui_kit::test]
fn a_hidden_job_comes_back_with_its_question(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
    let link = job.link.clone();
    link.enter(JobStep::Mods);
    view.update(cx, |view, cx| {
        view.rust_job = Some(job);
        view.close_rust_job(cx);
        // Closing a running job sinks its popup into the pill: it is on its
        // way there — still mounted, travelling itself — and still running.
        let job = view.rust_job.as_ref().unwrap();
        assert_eq!(job.phase, JobPhase::Sinking, "it runs on, sinking into the pill");
        assert!(job.dialog_shown(), "the popup itself travels into the pill");
        assert!(job.running);
    });
    let worker = link.clone();
    let asked = std::thread::spawn(move || {
        worker.ask(Question {
            title: "Allow?",
            text: "They run code.".into(),
            items: vec!["wings 1.0".into()],
            confirm: "Allow",
        })
    });
    while link.question().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }

    draw(cx);
    draw(cx);
    // A waiting question raises the popup out of the pill.
    let phase = view.read_with(cx, |view, _| view.rust_job.as_ref().unwrap().phase);
    assert!(matches!(phase, JobPhase::Rising | JobPhase::Open), "{phase:?}");
    view.update(cx, |view, cx| view.close_rust_job(cx));

    assert!(!asked.join().unwrap(), "closing a question is a no");
    assert!(!link.is_cancelled());
}

/// The popup rises out of the pill: after "Continue in background" sank
/// it, a click on the pill mounts the popup from the first frame and
/// reveals it through a window that starts no smaller than the pill and
/// ends as the popup itself.
/// The Build Status panel is for every job. A job that builds nothing
/// still opens it, and it shows the journal of what the launcher did.
#[gpui_kit::test]
fn the_build_panel_shows_the_journal_for_a_job_that_builds_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let job = RustJob::new(JobKind::Prepare, "pack", "Pack", 0.0);
    job.link.enter(JobStep::Engine);
    job.link.note("Playing as Alex with a Microsoft account".into(), JobActivity::Detail);
    view.update(cx, |view, cx| {
        view.rust_job = Some(job);
        view.toggle_rust_build(cx);
    });
    for _ in 0..60 {
        frame(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let activity = cx.debug_bounds("rust-job-activity-pane").expect("the journal's pane");
    let output = cx.debug_bounds("rust-job-build-log-pane").expect("the builder output's pane");
    assert!(activity.origin.y < output.origin.y, "the journal sits above the output");
    view.read_with(cx, |view, _| {
        let journal = view.rust_job.as_ref().unwrap().link.activity();
        assert_eq!(journal[0].text, "Downloading Horizon", "the step the worker entered");
        assert!(journal.iter().any(|entry| entry.text.starts_with("Playing as Alex")));
    });
}

#[gpui_kit::test]
fn a_popup_rises_out_of_the_pill_mounted_from_the_first_frame(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, _| view.rust_job = Some(RustJob::new(JobKind::Play, "pack", "Pack", 0.0)));
    draw(cx);
    draw(cx);
    view.update(cx, |view, cx| view.close_rust_job(cx));
    // The sink plays out.
    for _ in 0..80 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let (pill, popup) = view.read_with(cx, |view, _| {
        assert_eq!(view.rust_job.as_ref().unwrap().phase, JobPhase::Background);
        (
            *view.job_pill_bounds.lock().unwrap(),
            *view.job_dialog_bounds.lock().unwrap(),
        )
    });
    let (pill, popup) = (pill.expect("the pill was painted"), popup.expect("the popup was painted"));

    view.update(cx, |view, cx| view.reopen_background(cx));
    view.read_with(cx, |view, _| {
        let job = view.rust_job.as_ref().unwrap();
        assert_eq!(job.phase, JobPhase::Rising);
        assert!(job.dialog_shown(), "the popup is mounted from the first frame of the rise");
    });
    draw(cx);
    let reveal = cx.debug_bounds("dialog-reveal").expect("the revealing window is on screen");
    let grew = f32::from(reveal.size.width) >= f32::from(pill.size.width);
    let not_yet = f32::from(reveal.size.width) <= f32::from(popup.size.width) + 48.0;
    assert!(grew && not_yet, "the window {reveal:?} between the pill {pill:?} and the popup {popup:?}");
    // The window is where the travel says, in window coordinates: on the
    // line from the pill's origin to the popup's, at the spring's value.
    // (It used to land at the window's centre plus that offset.)
    let mut checked = 0;
    for _ in 0..120 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        let u = view.read_with(cx, |view, _| 1.0 - view.rust_job.as_ref().unwrap().phase_t.value);
        if !(0.1..0.9).contains(&u) {
            continue;
        }
        let Some(reveal) = cx.debug_bounds("dialog-reveal") else {
            continue;
        };
        let expected = point(
            pill.origin.x + (popup.origin.x - pill.origin.x) * u,
            pill.origin.y + (popup.origin.y - pill.origin.y) * u,
        );
        let (dx, dy) = (f32::from(reveal.origin.x - expected.x).abs(), f32::from(reveal.origin.y - expected.y).abs());
        let off = dx.max(dy);
        assert!(off <= 1.0, "u {u}: the window {reveal:?} is {off} px off its place {expected:?}");
        checked += 1;
    }
    assert!(checked >= 3, "the rise was followed mid-flight ({checked} frames)");
    view.read_with(cx, |view, _| {
        let job = view.rust_job.as_ref().unwrap();
        assert_eq!(job.phase, JobPhase::Open, "the rise came home");
        assert!(job.dialog_shown());
    });
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the plain popup took over");
}

/// The suck-out. A click on the pill grows the popup out of the pill's own
/// rect, and the rise lands where the plain layer puts the popup — the
/// popup's last travelling bounds are its resting bounds, so the hand-over
/// has no jump — even when the Build Status panel was asked for while the
/// popup sat in the pill: the popup comes back on its own, at its own
/// width, and the panel grows out of its button only once the popup has
/// landed. Closing it sinks it back the same way, the popup itself
/// travelling into the pill.
#[gpui_kit::test]
fn a_click_on_the_pill_sucks_the_popup_out_of_it_and_it_lands_in_place(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, _| view.rust_job = Some(RustJob::new(JobKind::Play, "pack", "Pack", 0.0)));
    draw(cx);
    draw(cx);
    view.update(cx, |view, cx| view.close_rust_job(cx));
    for _ in 0..80 {
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let (sunk, pill) = view.read_with(cx, |view, _| {
        assert_eq!(view.rust_job.as_ref().unwrap().phase, JobPhase::Background);
        (
            *view.job_dialog_bounds.lock().unwrap(),
            *view.job_pill_bounds.lock().unwrap(),
        )
    });
    let (sunk, pill) = (sunk.expect("the popup was painted"), pill.expect("the pill was painted"));
    // The Build Status panel is asked for while the popup sits in the pill.
    view.update(cx, |view, cx| view.toggle_rust_build(cx));
    for _ in 0..80 {
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let near = |a, b| f32::from(a - b).abs() <= 1.0;

    view.update(cx, |view, cx| view.reopen_background(cx));
    draw(cx);
    // The first frame of the rise is the pill: the window starts there (the
    // spring has barely moved) and grows towards the popup as it is now.
    let (u, target) = view.read_with(cx, |view, _| {
        let job = view.rust_job.as_ref().unwrap();
        (1.0 - job.phase_t.value, *view.job_dialog_bounds.lock().unwrap())
    });
    let target = target.expect("the popup is laid out on the first frame");
    let reveal = cx.debug_bounds("dialog-reveal").expect("the window is on screen from the first frame");
    assert!(u < 0.25, "the first frame is still at the pill: u {u}");
    assert!(
        near(target.size.width, sunk.size.width),
        "the popup comes back on its own width: {target:?} against {sunk:?}"
    );
    assert!(
        cx.debug_bounds("rust-build-status-surface").is_none(),
        "asked for or not, the panel waits for the popup to land"
    );
    let at = point(
        pill.origin.x + (target.origin.x - pill.origin.x) * u,
        pill.origin.y + (target.origin.y - pill.origin.y) * u,
    );
    assert!(
        near(reveal.origin.x, at.x) && near(reveal.origin.y, at.y),
        "the window {reveal:?} starts at the pill {pill:?} (u {u})"
    );
    // The rise lands where the plain layer puts the popup: the popup's
    // bounds on its last travelling frame are its bounds at rest.
    let mut travelling = None;
    for _ in 0..120 {
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
        let (phase, bounds) = view.read_with(cx, |view, _| {
            (view.rust_job.as_ref().unwrap().phase, *view.job_dialog_bounds.lock().unwrap())
        });
        if phase == JobPhase::Rising {
            travelling = bounds;
        }
    }
    view.read_with(cx, |view, _| assert_eq!(view.rust_job.as_ref().unwrap().phase, JobPhase::Open, "the rise came home"));
    // Asked for while the popup sat in the pill, the Build Status panel grows
    // out of its own button from the frame the popup comes to rest. Since
    // f5daa9c1 it is a window of its own (`render_rust_build_status`: the
    // same `container_transform`, so the same "dialog-reveal" selector, and
    // it stays a window at rest). The popup's window and the panel's share
    // the selector, so "the popup's window is gone" is seen once the panel
    // is: close it, and wait for it to shrink back into its button.
    assert!(cx.debug_bounds("rust-build-status-surface").is_some(), "the panel grows out of its button once the popup has landed");
    view.update(cx, |view, cx| view.close_rust_build(cx));
    let give_up = Instant::now() + Duration::from_secs(5);
    while !view.read_with(cx, |view, _| view.rust_job.as_ref().unwrap().build_panel.is_settled()) {
        assert!(Instant::now() < give_up, "the panel shrinks back into its button");
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    draw(cx);
    assert!(cx.debug_bounds("rust-build-status-surface").is_none(), "the panel left");
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the plain popup took over");
    // The popup's own layer mounted when the rise came home; its entrance
    // has to settle before its surface is where it rests.
    settle_entrance(cx);
    let (travelling, resting) = (
        travelling.expect("the rise was followed"),
        cx.debug_bounds("rust-job-surface").expect("the popup is on screen"),
    );
    // The window's target is the menu's size as the window carries it; the
    // plain layer lays the same menu 4 px taller (428 against 432), so the
    // hand-over moves the popup's bottom edge by that much and no more.
    assert!(
        near(travelling.origin.x, resting.origin.x)
            && near(travelling.center().y, resting.center().y)
            && near(travelling.size.width, resting.size.width)
            && f32::from(travelling.size.height - resting.size.height).abs() <= 5.0,
        "the popup's last travelling bounds {travelling:?} are its resting bounds {resting:?}: no jump"
    );
    // Resting is centred by the popup's real size, the plain layer's rule.
    // The surface used to be absolute inside the layer's centred wrapper,
    // which gave the wrapper nothing to size it: a 0×0 point at the window's
    // centre with the popup hung off it towards the bottom-right, and a
    // window that travelled to that dot instead of the popup.
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(
        f32::from(resting.size.width) > 100.0 && f32::from(resting.size.height) > 100.0,
        "the popup has its own size: {resting:?}"
    );
    assert!(
        near(resting.origin.x, px((f32::from(viewport.width) - f32::from(resting.size.width)) / 2.0))
            && near(
                resting.origin.y,
                px((f32::from(viewport.height) - f32::from(resting.size.height)) / 2.0)
            ),
        "the popup rests centred in the window: {resting:?} in {viewport:?}"
    );
    // Closing it again sinks it back: the popup's own window leaves the
    // popup's bounds for the pill, carrying the popup's content.
    // The close's own update paints the first frame of the sink (gpui draws
    // the dirty window while flushing the update), and the window is read
    // there. How far it has left the popup is taken from the frame itself
    // (`travelled`): the spring's value read after the frame is not the one
    // the frame was painted at — the tick samples it again as the update's
    // effects flush, and on a loaded harness that is a good part of the way.
    // The way back starts with a start (`M3Motion::depart`), so the first
    // frame is the window still at the popup's end of the way, not the
    // popup's rect itself: no further than a fifth of it.
    view.update(cx, |view, cx| view.close_rust_job(cx));
    view.read_with(cx, |view, _| assert!(view.rust_job.as_ref().unwrap().dialog_shown(), "the popup stays mounted while it sinks"));
    let window = cx.debug_bounds("dialog-reveal").expect("the popup's window is on screen from the first frame of the sink");
    // The popup's rect the window leaves from is the one it arrived at.
    let popup = view.read_with(cx, |view, _| *view.job_dialog_bounds.lock().unwrap())
        .expect("the popup's rect is recorded while it rests");
    let gone = travelled(popup, pill, window).unwrap_or(0.0);
    assert!(gone <= 0.2, "the first frame of the sink is still at the popup: {window:?} has left {popup:?} by {gone}");
    let at = point(
        popup.origin.x + (pill.origin.x - popup.origin.x) * gone,
        popup.origin.y + (pill.origin.y - popup.origin.y) * gone,
    );
    let size = size(
        popup.size.width + (pill.size.width - popup.size.width) * gone,
        popup.size.height + (pill.size.height - popup.size.height) * gone,
    );
    assert!(
        near(window.size.width, size.width)
            && near(window.size.height, size.height)
            && near(window.origin.x, at.x)
            && near(window.origin.y, at.y),
        "the window {window:?} leaves the popup {popup:?} for the pill {pill:?} (u {gone})"
    );
    for _ in 0..80 {
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    view.read_with(cx, |view, _| assert_eq!(view.rust_job.as_ref().unwrap().phase, JobPhase::Background));
    assert!(
        cx.debug_bounds("dialog-reveal").is_none() && cx.debug_bounds("rust-job-surface").is_none(),
        "in the pill nothing of the popup is on screen"
    );
}

/// The Icon editor grows out of the Create dialog's big icon and shrinks
/// back into it. Customize mounts the editor from the first frame, seen
/// through a window that starts at the icon's rect and ends at the editor's
/// own — where the plain layer then takes over, with no jump. Cancel runs
/// the same window back down to the icon before the editor leaves.
#[gpui_kit::test]
fn the_icon_editor_grows_out_of_the_icon_and_shrinks_back_into_it(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.open_create_dialog(cx);
        view.set_create_page(CreatePage::Custom, cx);
    });
    // The dialog's rise and the page's slide play out: the icon is read at rest.
    for _ in 0..50 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    settle_entrance(cx);
    let icon = view.read_with(cx, |view, _| *view.dialogs.icon_preview_bounds.lock().unwrap())
        .expect("the Create dialog's icon was painted");
    let near = |a, b| f32::from(a - b).abs() <= 1.0;
    let editor_bounds = |view: &JavaClientView, _: &gpui_kit::App| {
        (view.dialogs.icon_editor_t.value, *view.dialogs.icon_editor_bounds.lock().unwrap())
    };

    view.update(cx, |view, cx| view.open_icon_editor(cx));
    view.read_with(cx, |view, _| {
        assert!(view.dialogs.icon_editor_open && view.dialogs.icon_editor_shown(), "mounted from the first frame");
    });
    // The open's own update paints the first frame: in test mode gpui draws
    // a window an update left dirty as it flushes the update's effects, and
    // the open notifies. That frame — not the test's next `draw`, which is
    // the second frame — is the one before the travel. The editor has never
    // been laid out: it is laid out where the plain layer puts it, unseen,
    // and records how big it is; the window runs from the next frame. There
    // is no window yet; the icon is still the Create dialog's own. (The
    // test used to look for this frame in its own `draw`, and found the
    // window already running.)
    assert!(
        cx.debug_bounds("dialog-reveal").is_none(),
        "no window before the editor's rect is known"
    );
    let first = view.read_with(cx, editor_bounds)
        .1
        .expect("the editor's rect is recorded by the first frame");
    draw(cx);
    cx.debug_bounds("dialog-reveal").expect("the window runs from the next frame");
    // The window's origin is on the line from the icon's to the editor's,
    // at the place the frame was painted, until the plain layer takes over.
    // The window's target is the editor's recorded size where the plain layer
    // centres it (`resting_rect`); the rect the canvas records while the
    // window carries the editor is where it was carried, not where it rests.
    let viewport = cx.update(|window, _| window.viewport_size());
    let (mut checked, mut travelling) = (0, None);
    for _ in 0..200 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        let rest = view.read_with(cx, editor_bounds).1;
        let Some(reveal) = cx.debug_bounds("dialog-reveal") else {
            break;
        };
        if let Some(rest) = rest {
            let rest = super::dialogs::resting_rect(rest.size, viewport);
            // A frame of this harness costs the spring a good part of its
            // way when the set runs in parallel, so the flight is a few
            // frames long: every frame with the window off both ends counts,
            // the bounce's included — the place is checked against the value
            // the frame itself was painted at.
            if let Some(u) = travelled(icon, rest, reveal).filter(|u| (0.02..1.15).contains(u)) {
            let expected = point(
                icon.origin.x + (rest.origin.x - icon.origin.x) * u,
                icon.origin.y + (rest.origin.y - icon.origin.y) * u,
            );
            assert!(
                near(reveal.origin.x, expected.x) && near(reveal.origin.y, expected.y),
                "u {u}: the window {reveal:?} is off its place {expected:?}"
            );
            checked += 1;
            }
        }
        travelling = Some(reveal);
    }
    assert!(checked >= 3, "the growth was followed mid-flight ({checked} frames)");
    view.read_with(cx, |view, _| {
        assert!(view.dialogs.icon_editor_open && !view.dialogs.icon_editor_closing);
        assert!(view.dialogs.icon_editor_t.is_settled(), "the spring came home");
    });
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the plain layer took over");
    // The plain layer mounted as the window left: its entrance settles first.
    settle_entrance(cx);
    let (rest, surface) = (
        view.read_with(cx, |view, _| *view.dialogs.icon_editor_bounds.lock().unwrap())
            .expect("the editor's rect was recorded"),
        cx.debug_bounds("icon-editor-surface").expect("the editor is on screen at rest"),
    );
    let travelling = travelling.expect("the growth was followed");
    assert!(
        near(travelling.origin.x, rest.origin.x)
            && near(travelling.origin.y, rest.origin.y)
            && near(travelling.size.width, rest.size.width)
            && near(travelling.size.height, rest.size.height)
            && near(surface.origin.x, rest.origin.x)
            && near(surface.size.height, rest.size.height),
        "the window's last bounds {travelling:?} are the editor's {rest:?} (the plain layer's {surface:?}): no jump"
    );
    assert!(
        near(first.origin.x, rest.origin.x)
            && near(first.origin.y, rest.origin.y)
            && near(first.size.width, rest.size.width)
            && near(first.size.height, rest.size.height),
        "the first frame's rect {first:?} is where the plain layer puts the editor {rest:?}"
    );

    // Cancel: the window leaves the editor's rect and shrinks into the
    // icon's; the editor stays mounted until it has arrived.
    view.update(cx, |view, cx| view.close_icon_editor(cx));
    view.read_with(cx, |view, _| {
        assert!(!view.dialogs.icon_editor_open);
        assert!(view.dialogs.icon_editor_closing && view.dialogs.icon_editor_shown(), "still mounted while it shrinks");
    });
    // The close's own update paints the first frame of the shrink (gpui
    // draws the dirty window while flushing the update), and the window is
    // read there. How far it has left the editor is taken from the frame
    // itself (`travelled`): the spring's value read after the frame is not
    // the one the frame was painted at — the tick samples it again as the
    // update's effects flush, and on a loaded harness that is a good part
    // of the way. The way back starts with a start (`M3Motion::depart`), so
    // the first frame is the window still at the editor's end of the way,
    // not the editor's rect itself: no further than a fifth of it.
    let reveal = cx.debug_bounds("dialog-reveal").expect("the window is back from the first frame of the shrink");
    let gone = travelled(rest, icon, reveal).unwrap_or(0.0);
    assert!(gone <= 0.2, "the first frame of the shrink is still at the editor: {reveal:?} has left {rest:?} by {gone}");
    let at = point(
        rest.origin.x + (icon.origin.x - rest.origin.x) * gone,
        rest.origin.y + (icon.origin.y - rest.origin.y) * gone,
    );
    let size = size(
        rest.size.width + (icon.size.width - rest.size.width) * gone,
        rest.size.height + (icon.size.height - rest.size.height) * gone,
    );
    assert!(
        near(reveal.origin.x, at.x)
            && near(reveal.origin.y, at.y)
            && near(reveal.size.width, size.width)
            && near(reveal.size.height, size.height),
        "the window {reveal:?} leaves the editor's rect {rest:?} for the icon's {icon:?} (u {gone})"
    );
    let mut last = None;
    for _ in 0..200 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        match cx.debug_bounds("dialog-reveal") {
            Some(reveal) => last = Some(reveal),
            None => break,
        }
    }
    view.read_with(cx, |view, _| assert!(!view.dialogs.icon_editor_shown(), "the editor left once it had shrunk into the icon"));
    assert!(cx.debug_bounds("icon-editor-surface").is_none(), "nothing of the editor is on screen");
    let last = last.expect("the shrink was followed");
    assert!(
        near(last.origin.x, icon.origin.x)
            && near(last.origin.y, icon.origin.y)
            && near(last.size.width, icon.size.width)
            && near(last.size.height, icon.size.height),
        "the window's last bounds {last:?} are the icon's {icon:?}"
    );
}

#[gpui_kit::test]
fn a_job_in_the_pill_wakes_the_client_only_when_it_moved(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
    let link = job.link.clone();
    link.report(JobProgress {
        step: JobStep::Native,
        fraction: 0.4,
        message: "Compiling".into(),
        lines: Default::default(),
        line_count: 0,
    });
    view.update(cx, |view, cx| {
        view.rust_job = Some(job);
        view.close_rust_job(cx);
    });
    draw(cx);
    // The popup travels into the pill before the job sits there. Since
    // f5daa9c1 it stays mounted while it sinks and the travelling frames
    // draw it, so the slow clock leaves a sinking job alone; one draw used
    // to be enough here, when a closing popup left the screen at once.
    for _ in 0..80 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        let landed = view.read_with(cx, |view, _| view.rust_job.as_ref().unwrap().phase == JobPhase::Background);
        if landed {
            break;
        }
    }
    view.read_with(cx, |view, _| assert_eq!(view.rust_job.as_ref().unwrap().phase, JobPhase::Background));
    // Steady progress in the pill: the slow clock finds nothing to draw.
    assert!(!view.update(cx, |view, cx| view.slow_tick(cx)));
    // A new build line, then: one frame.
    link.push_line("   Compiling horizon v1.0.0");
    assert!(view.update(cx, |view, cx| view.slow_tick(cx)));
    draw(cx);
    assert!(!view.update(cx, |view, cx| view.slow_tick(cx)));
    // A question of the job's wakes the client too, and raises the popup.
    let worker = link.clone();
    let asked = std::thread::spawn(move || {
        worker.ask(Question { title: "Allow?", text: "They run code.".into(), items: vec![], confirm: "Allow" })
    });
    while link.question().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(view.update(cx, |view, cx| view.slow_tick(cx)));
    draw(cx);
    draw(cx);
    let phase = view.read_with(cx, |view, _| view.rust_job.as_ref().unwrap().phase);
    assert!(matches!(phase, JobPhase::Rising | JobPhase::Open), "{phase:?}");
    view.update(cx, |view, cx| view.close_rust_job(cx));
    assert!(!asked.join().unwrap());
}

/// A Discover project opens as a popup, not a page: Discover stays on
/// screen beneath it, the popup grows out of the Install button that was
/// clicked, and Close shrinks it back into that button — leaving only once
/// it is home.
#[gpui_kit::test]
fn a_project_popup_grows_out_of_its_install_button_and_back_into_it(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    // What the card's canvas records: its Install button's rect.
    let install = Bounds::new(point(sx(860.0), sx(420.0)), size(sx(96.0), sx(40.0)));
    let item = Rc::new(CatalogItem { id: "zoom".into(), title: "Zoom".into(), ..empty_item() });
    view.update(cx, |view, cx| {
        view.catalog_install_bounds.lock().unwrap().insert("zoom".into(), install);
        view.open_mod_page(item, cx);
    });
    draw(cx);
    view.read_with(cx, |view, _| {
        let page = &view.mod_page;
        assert!(page.motion.open && !page.motion.closing, "the popup is up, on its way out of the button");
        assert_eq!(page.origin, Some(install), "it grows out of the button that was clicked");
    });
    // Follow the window: it starts as the button and its origin stays on
    // the line from the button's to the popup's rect, at the spring's
    // value, until the plain layer takes over where it arrived.
    let near = |a, b| f32::from(a - b).abs() <= 1.5;
    let first = cx.debug_bounds("dialog-reveal").expect("the window is on screen from the first frame");
    assert!(f32::from(first.size.width - install.size.width) < f32::from(sx(720.0) - install.size.width) / 4.0, "{first:?} starts as the button {install:?}");
    // The popup's rect is its recorded size where the plain layer centres it
    // (`resting_rect`, the rule the travel's target follows): the kit draws
    // this Large dialog 823 wide here, not the 720 the travel names before
    // anything was recorded.
    let viewport = cx.update(|window, _| window.viewport_size());
    let (mut checked, mut last) = (0, first);
    for _ in 0..200 {
        step(cx);
        std::thread::sleep(Duration::from_millis(16));
        assert!(cx.debug_bounds("java-client-rail").is_some(), "Discover stays mounted under the popup");
        let Some(reveal) = cx.debug_bounds("dialog-reveal") else {
            break;
        };
        let rest = view.read_with(cx, |view, _| *view.mod_page.rest_bounds.lock().unwrap())
            .map(|rest| super::dialogs::resting_rect(rest.size, viewport));
        // A frame of this harness costs the spring a tenth of its way or
        // more (the test binary is unoptimized), so the flight is a few
        // frames long and few of them fall in the middle of it: every frame
        // with the window off both ends counts, the bounce's included — the
        // place is checked against the value the frame itself was painted at.
        if let Some(u) = rest.and_then(|rest| travelled(install, rest, reveal)).filter(|u| (0.02..1.15).contains(u)) {
            let rest = rest.expect("the popup is laid out while it travels");
            let expected = point(
                install.origin.x + (rest.origin.x - install.origin.x) * u,
                install.origin.y + (rest.origin.y - install.origin.y) * u,
            );
            assert!(near(reveal.origin.x, expected.x) && near(reveal.origin.y, expected.y), "u {u}: the window {reveal:?} is off its place {expected:?}");
            checked += 1;
        }
        last = reveal;
    }
    assert!(checked >= 3, "the growth was followed mid-flight ({checked} frames)");
    // The plain layer mounted as the window left: its entrance settles first.
    settle_entrance(cx);
    let rest = cx.debug_bounds("mod-page-surface").expect("the plain layer took over");
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the travel is over");
    assert!(near(last.origin.x, rest.origin.x) && near(last.origin.y, rest.origin.y) && near(last.size.height, rest.size.height), "{last:?} lands on {rest:?}");
    assert!(near(rest.origin.x, (sx(1100.0) - rest.size.width) / 2.0), "the popup rests centred: {rest:?}");
    // Close: the popup is still mounted while it shrinks back, Discover is
    // under it the whole way, and it leaves once it is back in the button.
    view.update(cx, |view, cx| view.close_mod_page(cx));
    assert!(view.read_with(cx, |view, _| view.mod_page.motion.open && view.mod_page.motion.closing));
    let give_up = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |view, _| view.mod_page.motion.open) {
        assert!(Instant::now() < give_up, "the popup leaves once it is back in the button");
        step(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(cx.debug_bounds("mod-page-surface").is_none(), "the popup left the tree");
}

/// A Horizon project opens the same way: a popup out of its Install button,
/// over Discover, and Close shrinks it back into it before it leaves.
#[gpui_kit::test]
fn a_horizon_project_popup_grows_out_of_its_install_button_and_back_into_it(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let index = Index::parse(
        &serde_json::json!({
            "schema": 1, "generated": "2026-12-27T00:00:00Z", "revoked": [],
            "projects": [{
                "id": "zoom", "kind": "mod", "name": "Zoom", "summary": "One line.",
                "authors": ["Someone"], "license": "MIT", "source": "https://x",
                "versions": [{
                    "version": "1.0.0", "game": "26.4.1", "api": "0.2",
                    "file": {
                        // What the index reader accepts (parse.rs): the file
                        // lives at the registry's own release of the project's
                        // version, and has a SHA-256. With an empty hash and an
                        // address of its own the version was skipped, the
                        // project with it, and `open_rust_page` found nothing
                        // to open: "the popup is up" failed on the first frame.
                        "url": "https://github.com/horizon-rust/horizon-mods/releases/download/zoom-1.0.0/z.hmod",
                        "name": "z.hmod", "size": 1,
                        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                    }
                }]
            }]
        })
        .to_string(),
    )
    .unwrap();
    let install = Bounds::new(point(sx(860.0), sx(420.0)), size(sx(96.0), sx(40.0)));
    view.update(cx, |view, cx| {
        view.rust_content.index = Some(Arc::new(LoadedIndex {
            index,
            origin: IndexOrigin::Online,
            checked_at: String::new(),
        }));
        view.catalog_install_bounds.lock().unwrap().insert("zoom".into(), install);
        view.open_rust_page("zoom".into(), cx);
    });
    draw(cx);
    view.read_with(cx, |view, _| {
        let page = view.rust_content.page.as_ref().expect("the popup is up");
        assert!(page.motion.open && !page.motion.closing, "on its way out of the button");
        assert_eq!(page.origin, Some(install), "it grows out of the button that was clicked");
    });
    let first = cx.debug_bounds("dialog-reveal").expect("the window is on screen from the first frame");
    assert!(cx.debug_bounds("java-client-rail").is_some(), "Discover stays mounted under the popup");
    // It lands where the plain layer then shows it.
    let mut last = first;
    for _ in 0..200 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        if let Some(reveal) = cx.debug_bounds("dialog-reveal") {
            last = reveal;
        }
    }
    let rest = cx.debug_bounds("rust-page-surface").expect("the plain layer took over");
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the travel is over");
    let near = |a, b| f32::from(a - b).abs() <= 1.5;
    assert!(near(last.origin.x, rest.origin.x) && near(last.size.height, rest.size.height), "{last:?} lands on {rest:?}");
    // Close: still mounted while it shrinks back, gone once it is home.
    view.update(cx, |view, cx| view.close_rust_page(cx));
    assert!(view.read_with(cx, |view, _| view.rust_content.page.as_ref().is_some_and(|page| page.motion.closing)));
    let give_up = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |view, _| view.rust_content.page.is_some()) {
        assert!(Instant::now() < give_up, "the popup leaves once it is back in the button");
        draw(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(cx.debug_bounds("rust-page-surface").is_none(), "the popup left the tree");
}

/// FTB's cached index fills the Modpacks tab in the chosen sort (Downloads
/// by installs, Relevance by name), and a tab FTB cannot serve lists
/// nothing and asks the search worker for nothing — its note says so.
#[gpui_kit::test]
fn ftb_lists_its_packs_and_its_other_tabs_list_nothing(cx: &mut TestAppContext) {
    use crate::launcher::java::catalog::{CatalogItem, CatalogKind, CatalogSource};
    let (view, cx) = open_rust(cx);
    view.update_in(cx, |view, window, cx| {
        view.engine = Engine::Java;
        view.discover_source = CatalogSource::Ftb;
        let pack = |id: &str, title: &str, installs: u64| CatalogItem {
            id: id.into(),
            source: CatalogSource::Ftb,
            kind: CatalogKind::Modpack,
            title: title.into(),
            downloads: installs,
            ..empty_item()
        };
        view.catalog.ftb_modpacks = vec![
            pack("126", "FTB Presents Direwolf20 1.21", 47_175),
            pack("7", "Sky Factory 5", 9_000),
            pack("3", "direwolf20", 12_000),
        ];
        // Downloads: the pack's installs.
        view.discover_sort = 1;
        view.discover_items_dirty = true;
        let _ = view.render_discover(0.0, window, cx);
        let titles = |view: &JavaClientView| {
            view.discover_rows
                .iter()
                .map(|row| row.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(view),
            ["FTB Presents Direwolf20 1.21", "direwolf20", "Sky Factory 5"]
        );
        assert_eq!(view.discover_total, 3);
        // Relevance has nothing to rank without a query: the names.
        view.discover_sort = 0;
        view.discover_items_dirty = true;
        let _ = view.render_discover(0.0, window, cx);
        assert_eq!(titles(view), ["direwolf20", "FTB Presents Direwolf20 1.21", "Sky Factory 5"]);
        // The Mods tab, even with a query in the box.
        view.discover_tab = 1;
        view.discover_query = "sky".into();
        view.discover_filtered_query = "sky".into();
        view.discover_items_dirty = true;
        let _ = view.render_discover(0.0, window, cx);
        assert!(view.discover_rows.is_empty());
        assert_eq!(view.discover_total, 0);
        assert!(view.live_search.key.is_none(), "nothing was searched for");
    });
}

/// An FTB pack opens the same popup out of its Install button, and its
/// versions — the manifests the provider's file list maps to files — fill
/// the pickers: the picked file is the version's `.ftbpack`, on the game
/// version and loader that version targets.
#[gpui_kit::test]
fn an_ftb_pack_opens_its_page_and_picks_its_versions_ftbpack(cx: &mut TestAppContext) {
    use crate::launcher::java::catalog::{CatalogItem, CatalogKind, CatalogSource};
    use crate::launcher::java::modinstall::{ModFile, ModFiles};
    let (view, cx) = open_rust(cx);
    let item = Rc::new(CatalogItem {
        id: "126".into(),
        source: CatalogSource::Ftb,
        kind: CatalogKind::Modpack,
        title: "FTB Presents Direwolf20 1.21".into(),
        categories: vec!["NeoForge".into()],
        ..empty_item()
    });
    let install = Bounds::new(point(sx(860.0), sx(420.0)), size(sx(96.0), sx(40.0)));
    view.update(cx, |view, cx| {
        view.catalog_install_bounds.lock().unwrap().insert("126".into(), install);
        view.open_mod_page(item, cx);
    });
    view.read_with(cx, |view, _| {
        let page = &view.mod_page;
        assert!(page.motion.open && !page.motion.closing, "the popup is up, on its way out of the button");
        assert_eq!(page.origin, Some(install), "it grows out of the button that was clicked");
        assert_eq!(page.item.source.label(), "FTB");
    });
    // The pack's versions as `fetch_mod_files_blocking` maps them.
    let version = |name: &str, id: u64| ModFile {
        label: name.into(),
        filename: format!("126-{name}.ftbpack"),
        url: format!("https://api.modpacks.ch/public/modpack/126/{id}"),
        size: 0,
        game_versions: vec!["1.21.1".into()],
        loaders: vec!["NeoForge".into()],
        date_published: String::new(),
        downloads: 0,
    };
    let files = ModFiles {
        files: vec![version("1.0.0", 12482), version("0.9.5", 12000)],
        game_versions: vec!["1.21.1".into()],
        loaders: vec!["NeoForge".into()],
    };
    view.update_in(cx, |view, window, cx| {
        view.engine = Engine::Java;
        view.mod_page.files = Some(files);
        let _ = view.render_mod_page(window, cx);
        assert_eq!(
            view.mod_page.picked_target(),
            Some(("1.21.1".into(), "NeoForge".into())),
            "the version's own game and loader are the pick"
        );
        let picked = view.mod_page.picked_file().expect("a version is picked");
        assert_eq!(picked.label, "1.0.0", "the newest version first");
        assert_eq!(picked.filename, "126-1.0.0.ftbpack");
        assert!(picked.url.ends_with("/126/12482"), "the version manifest's own URL");
    });
}

/// Create instance and Choose a destination are one window with two
/// shapes: it grows out of the Create dialog's rect into the picker's — the
/// Create dialog stays mounted under it — and Cancel shrinks it back; the
/// picker leaves only once it is home.
#[gpui_kit::test]
fn create_instance_and_choose_a_destination_are_one_window_with_two_shapes(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.open_create_dialog(cx);
        view.set_create_page(CreatePage::Custom, cx);
    });
    for _ in 0..50 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    // The Create dialog's layer has an entrance of its own: settle it, so
    // the rect recorded for the dialog is where it rests.
    settle_entrance(cx);
    let create = view.read_with(cx, |view, _| *view.dialogs.create_dialog_bounds.lock().unwrap())
        .expect("the Create dialog was painted");
    view.update(cx, |view, cx| {
        view.dialogs.group_select.pending = Some(DestinationPending {
            cfg: instances::new_config("Pack", "26.4.1", "nightly-2026-12-25-0342a42", 3),
            modpack: None,
        });
        view.open_destination_dialog(cx);
    });
    let near = |a, b| f32::from(a - b).abs() <= 1.0;
    let viewport = cx.update(|window, _| window.viewport_size());
    // The picker has never been laid out: the first frame lays it out where
    // the plain layer puts it, unseen, and records how big it is — the size
    // the window grows towards. There is no window yet; the Create dialog is
    // still drawn by its own layer. That first frame is the one the open's
    // own update paints (in test mode gpui draws a window an update left
    // dirty as it flushes the update's effects); the test's next `draw` is
    // the second frame, where the window already runs.
    assert!(
        cx.debug_bounds("dialog-reveal").is_none(),
        "no window before the picker's rect is known"
    );
    assert!(
        cx.debug_bounds("java-create-surface").is_some(),
        "the Create dialog is its own layer's until the window runs"
    );
    view.read_with(cx, |view, _| {
        assert!(
            view.dialogs.destination_bounds.lock().unwrap().is_some(),
            "the picker's rect is recorded by the first frame"
        );
    });
    // The picker's content has kit animations of its own, started on that
    // first frame: they read the executor's clock, so settle it before the
    // window carries the picker — carried at half their way it is not the
    // height it rests at (399 against 381).
    settle_entrance(cx);
    // Follows the window while it is on screen: its origin must stay on the
    // line between the Create dialog's rect and the picker's, at the
    // spring's value. Returns how many mid-flight frames were checked and
    // the window's last bounds before the plain layer took over.
    let follow = |cx: &mut VisualTestContext, create: Bounds<gpui_kit::Pixels>| {
        let (mut checked, mut last) = (0, None);
        for _ in 0..200 {
            draw(cx);
            std::thread::sleep(Duration::from_millis(16));
            let Some(reveal) = cx.debug_bounds("dialog-reveal") else { break };
            let rest = view.read_with(cx, |view, _| *view.dialogs.destination_bounds.lock().unwrap())
                .expect("the picker is laid out while it travels");
            // The window's target is the picker's recorded size where the
            // plain layer centres it (`resting_rect`); where the window is on
            // its way is read from the frame itself (`travelled`).
            let rest = super::dialogs::resting_rect(rest.size, viewport);
            match travelled(create, rest, reveal) {
                Some(u) if (0.1..0.9).contains(&u) => {
                    let at = point(
                        create.origin.x + (rest.origin.x - create.origin.x) * u,
                        create.origin.y + (rest.origin.y - create.origin.y) * u,
                    );
                    assert!(near(reveal.origin.x, at.x) && near(reveal.origin.y, at.y), "u {u}: {reveal:?} vs {at:?}");
                    checked += 1;
                }
                // The two rects share their size: no size says where the
                // window is, but its origin is on the line between them
                // while it is off both ends.
                None if !near(reveal.origin.x, create.origin.x)
                    && !near(reveal.origin.x, rest.origin.x) =>
                {
                    assert!(on_line(create.origin, rest.origin, reveal.origin), "{reveal:?} is off the line from {create:?} to {rest:?}");
                    checked += 1;
                }
                _ => {}
            }
            last = Some(reveal);
        }
        (checked, last)
    };
    let (checked, last) = follow(cx, create);
    assert!(checked >= 3, "the growth was followed mid-flight ({checked} frames)");
    view.read_with(cx, |view, _| {
        let select = &view.dialogs.group_select;
        assert!(select.is_open_for(view.engine) && !select.closing && select.t.is_settled());
    });
    assert!(cx.debug_bounds("dialog-reveal").is_none(), "the plain picker took over");
    // The picker's plain layer mounted as the window left: its entrance
    // settles first.
    settle_entrance(cx);
    assert!(cx.debug_bounds("java-create-surface").is_some(), "the Create dialog stays mounted under the picker");
    let rest = view.read_with(cx, |view, _| *view.dialogs.destination_bounds.lock().unwrap()).expect("the picker's rect");
    let last = last.expect("the growth was followed");
    assert!(near(last.origin.x, rest.origin.x) && near(last.size.width, rest.size.width) && near(last.size.height, rest.size.height), "{last:?} vs {rest:?}");
    // Cancel: the window shrinks back into the Create dialog's rect; the
    // picker is still mounted while it travels and leaves once it is home.
    view.update(cx, |view, cx| view.close_destination_dialog(cx));
    assert!(view.read_with(cx, |view, _| view.dialogs.group_select.is_open_for(view.engine) && view.dialogs.group_select.closing), "still mounted while it shrinks");
    let (_, last) = follow(cx, create);
    assert!(!view.read_with(cx, |view, _| view.dialogs.group_select.open), "the picker left once home");
    let last = last.expect("the shrink was followed");
    assert!(near(last.origin.x, create.origin.x) && near(last.origin.y, create.origin.y) && near(last.size.width, create.size.width) && near(last.size.height, create.size.height), "{last:?} vs {create:?}");
}

/// The Update menu is a popup, not a page: the launcher stays on screen
/// beneath it (the rail is exactly where it was), it sinks back when
/// closed, and forgets what it held once it has left.
/// The Horizon version control is two fields, "Game version" over "Engine
/// version". The engine field waits until a game version is chosen, and
/// the dialog draws in both states.
#[gpui_kit::test]
fn the_horizon_control_draws_two_fields_and_the_engine_waits_for_a_game_version(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.dialogs.rust.builds = vec![super::rust_create::Build {
            channel: ReleaseChannel::Nightly,
            version: "nightly-2026-12-25-a".to_string(),
            size: 5,
            is_installed: false,
            minecraft: Some("26.4.1".to_string()),
        }];
        view.dialogs.rust.is_loading = false;
        view.open_create_dialog(cx);
        view.set_create_page(CreatePage::Custom, cx);
    });
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(view.dialogs.rust.step() == super::rust_create::VersionStep::Minecraft);
    });

    view.update(cx, |view, _| view.dialogs.rust.pick_minecraft("26.4.1"));
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(view.dialogs.rust.step() == super::rust_create::VersionStep::Build);
        assert!(view.dialogs.rust.build_label().starts_with("nightly-2026-12-25-a"));
    });
}

/// The Create server dialog's software cards. On the selected card the
/// kit draws its check-circle at the top-end corner; the label stays
/// inside the card and clear of that corner, on one line.
#[gpui_kit::test]
fn a_selected_server_software_card_keeps_its_label_clear_of_its_check(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        // The wizard is painted from the Servers tab.
        view.selected_nav = 5;
        view.open_server_wizard(cx);
    });
    draw(cx);
    view.read_with(cx, |view, _| {
        let wizard = view.server_wizard.as_ref().unwrap();
        assert!(wizard.software == crate::launcher::server::ServerSoftware::Vanilla);
    });
    let label = cx.debug_bounds("java-server-sw-label-vanilla");
    let card = cx.debug_bounds("java-server-sw-card-vanilla");
    assert!(label.is_some() && card.is_some(), "label {label:?} card {card:?}");
    let (label, card) = (label.unwrap(), card.unwrap());
    // The kit draws the selected card's check-circle in the 32 px nearest
    // the card's top-end corner (24 px, 8 px from the edge): the label
    // ends clear of that corner, starts inside the card, and fits its height.
    let free = f32::from(card.right() - label.right());
    assert!(free >= 36.0, "only {free} px between the label and the check's corner: {label:?} in {card:?}");
    assert!(label.left() >= card.left(), "the label starts outside the card: {label:?} in {card:?}");
    assert!(label.bottom() <= card.bottom(), "the label leaves the card: {label:?} in {card:?}");
}

/// On a short window the Create server card fits: its body scrolls inside
/// Create instance's cap instead of running past the window, and the card —
/// headline, body and the action row with the gated Create button — stays
/// on screen. Page 1 is the taller page; the EULA gate sits at its bottom.
#[gpui_kit::test]
fn the_server_wizard_fits_a_short_window(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let short = 560.0;
    cx.simulate_resize(size(sx(1100.0), px(short)));
    view.update(cx, |view, cx| {
        view.selected_nav = 5;
        view.open_server_wizard(cx);
        view.server_wizard.as_mut().unwrap().page = 1;
    });
    // The surface rises for 300 ms; let it come to rest.
    for _ in 0..40 {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let vh = f32::from(cx.update(|window, _| window.viewport_size()).height);
    let cap = (vh - 300.0).max(320.0);
    let body = cx.debug_bounds("java-server-wizard-body").expect("the wizard's body is on screen");
    let surface = cx.debug_bounds("java-server-wizard-surface").expect("the wizard's card is on screen");
    let create = cx.debug_bounds("java-server-wizard-create-action").expect("the Create button is on screen");
    assert!(vh <= short, "the window is short: {vh}");
    let body_h = f32::from(body.size.height);
    assert!(body_h <= cap + 0.5, "the body is {body_h} px tall, over the {cap} px cap: {body:?}");
    assert!(f32::from(surface.size.height) <= vh, "the card runs past the window: {surface:?}");
    assert!(f32::from(create.bottom()) <= vh, "the Create button leaves the window: {create:?}");
    assert!(f32::from(create.top()) >= f32::from(surface.top()), "the button is off the card");
}

#[gpui_kit::test]
fn the_update_popup_floats_over_the_launcher_and_forgets_what_it_held(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let rail_before = cx.debug_bounds("java-client-rail").expect("the rail is on screen");
    view.update(cx, |view, cx| view.open_update_popup(cx));
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(view.update_popup.motion.open && !view.update_popup.motion.closing);
    });
    let rail_under = cx
        .debug_bounds("java-client-rail")
        .expect("the launcher stays mounted under the popup");
    assert_eq!(rail_before, rail_under);

    view.update(cx, |view, cx| view.close_update_popup(cx));
    let give_up = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |view, _| view.update_popup.motion.open) {
        assert!(Instant::now() < give_up, "the popup leaves once its exit has played");
        draw(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    view.read_with(cx, |view, _| {
        assert!(view.update_popup.notes.is_none());
        assert!(matches!(view.update_popup.download, DownloadState::Idle));
        assert!(!view.suck_menu_open(super::update_popup::UPDATE_MENU));
    });
}

/// The Update menu's action is one split button: it draws with the menu
/// closed and open, and the caret's menu follows the toggle.
#[gpui_kit::test]
fn the_update_popup_draws_its_split_button_with_the_menu_closed_and_open(cx: &mut TestAppContext) {
    use crate::launcher::update::UpdateRelease;
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.open_update_popup(cx);
        view.update_popup.releases = vec![
            UpdateRelease {
                verid: 99,
                version: "0.1.2 Beta 9".into(),
                tag: "b99".into(),
                date_added: None,
                body: String::new(),
                artifacts: Vec::new(),
            },
        ];
        view.update_popup.enter(super::update_popup::Page::List, view.now_ms());
        cx.notify();
    });
    draw(cx);
    view.read_with(cx, |view, _| assert!(!view.suck_menu_open(super::update_popup::UPDATE_MENU)));

    view.update(cx, |view, cx| view.update_popup_toggle_menu(true, cx));
    draw(cx);
    view.read_with(cx, |view, _| assert!(view.suck_menu_open(super::update_popup::UPDATE_MENU)));

    view.update(cx, |view, cx| view.update_popup_toggle_menu(false, cx));
    draw(cx);
    view.read_with(cx, |view, _| assert!(!view.suck_menu_open(super::update_popup::UPDATE_MENU)));
}

#[gpui_kit::test]
fn a_failed_job_shows_its_error_until_it_is_closed(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let mut job = RustJob::new(JobKind::Prepare, "pack", "Pack", 0.0);
    job.running = false;
    job.error = Some("no space left".into());
    view.update(cx, |view, _| view.rust_job = Some(job));
    draw(cx);

    view.update(cx, |view, cx| view.close_rust_job(cx));

    assert!(view.read_with(cx, |view, _| view.rust_job.is_none()));
}

#[gpui_kit::test]
fn preparing_without_an_account_says_so(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let rel = new_instance("No account");
    view.update(cx, |view, cx| {
        view.refresh_instances();
        let entry = view.instance_entries.iter().find(|e| e.slug == rel).unwrap();
        let cfg = entry.cfg.clone();
        view.prepare_new_instance(rel.clone(), &cfg, cx);
    });
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |view, _| {
        let job = view.rust_job.as_ref().expect("the popup stays");
        assert_eq!(job.name, "No account");
        // Any account may prepare Horizon (Microsoft, Ely.By or offline);
        // only nobody at all is refused.
        assert!(job.error.as_ref().unwrap().contains("Sign in"), "{:?}", job.error);
    });
}

#[gpui_kit::test]
fn a_crash_is_told_and_other_games_are_watched_too(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let run = |argument: &str| {
        Command::new(std::env::current_exe().unwrap())
            .arg(argument)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    view.update(cx, |view, cx| {
        for (rel, argument) in [("crashes", "--no-such-option"), ("quits", "--list")] {
            view.show_rust_game(rel, rel, started(run(argument)), cx);
        }
    });

    // The poll says whether something changed, not whether a game still
    // runs: wait for both games to be gone.
    let give_up = Instant::now() + Duration::from_secs(20);
    while view.update(cx, |view, cx| {
        view.poll_live_games(cx);
        view.live_games.of(Engine::Rust).values().any(LiveGame::is_running)
    }) {
        assert!(Instant::now() < give_up, "the games ended long ago");
        std::thread::sleep(Duration::from_millis(20));
    }

    view.read_with(cx, |view, _| {
        let told: Vec<&str> = view.notices.iter().map(|n| n.msg.as_ref()).collect();
        assert!(told.iter().any(|msg| msg.starts_with("crashes: Horizon stopped")), "{told:?}");
        assert!(!told.iter().any(|msg| msg.starts_with("quits: ")), "{told:?}");
        let games = view.live_games.of(Engine::Rust);
        let lines = Arc::clone(&games["quits"].lines);
        let last = lines.lock().unwrap().snapshot(1).pop().unwrap();
        assert!(last.contains("exited (code 0)"), "{last}");
        assert!(view.live_games.of(engine::other(Engine::Rust)).is_empty());
    });
}

/// A program that runs until its input closes.
fn waiting_program() -> std::process::Child {
    let (program, args): (&str, &[&str]) =
        if cfg!(windows) { ("cmd", &["/Q", "/K"]) } else { ("cat", &[]) };
    Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[gpui_kit::test]
fn a_java_game_of_the_same_name_is_left_alone(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.show_rust_game("survival", "Survival", started(waiting_program()), cx);
        let java = LiveGame {
            rel: "survival".into(),
            name: "Java survival".into(),
            pid: 0,
            child: Arc::new(Mutex::new(Some(waiting_program()))),
            lines: Default::default(),
            gateway: None,
            rust: None,
        };
        view.live_games.of_mut(Engine::Java).insert("survival".into(), java);
        assert_eq!(view.live_games.get("survival").unwrap().name, "Survival");
        assert_eq!(view.busy_rust_instances(), ["survival"]);

        view.stop_live_game("survival", cx);
    });
    let give_up = Instant::now() + Duration::from_secs(20);
    let is_running = |view: &JavaClientView, engine| view.live_games.of(engine)["survival"].is_running();
    while view.update(cx, |view, cx| {
        view.poll_live_games(cx);
        is_running(view, Engine::Rust)
    }) {
        assert!(Instant::now() < give_up, "Stop ends the game");
        std::thread::sleep(Duration::from_millis(20));
    }

    view.update(cx, |view, cx| {
        assert!(is_running(view, Engine::Java), "only the Rust game was stopped");
        assert!(view.busy_rust_instances().is_empty());
        view.live_games.show(Engine::Java);
        view.stop_live_game("survival", cx);
        assert!(view.rust_job.is_none() && !view.launches.is_open());
        let told: Vec<&str> = view.notices.iter().map(|n| n.msg.as_ref()).collect();
        assert!(!told.iter().any(|msg| msg.contains("Horizon")), "a stop is no crash: {told:?}");
    });
}

#[gpui_kit::test]
fn a_java_launch_of_the_same_name_does_not_block_play(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        assert!(view.launches.begin("twin"));
        assert!(view.busy_rust_instances().is_empty());

        let mut other = RustJob::new(JobKind::Prepare, "twin", "Twin", 0.0);
        other.running = false;
        view.rust_job = Some(other);
        view.start_launch("twin", cx);

        let job = view.rust_job.as_ref().unwrap();
        assert!(job.running && job.kind == JobKind::Play);
        assert_eq!(view.busy_rust_instances(), ["twin"]);
        // No account is asked for and no connection is made here.
        job.link.cancel();
        view.rust_job = None;
    });
}

#[gpui_kit::test]
fn a_busy_instance_keeps_its_folder_and_version(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let cfg = instances::new_config("Busy", "26.4.1", "one", 3);
    let rel = instances::create_in_group(&cfg, Some("Busy group")).unwrap();
    view.update(cx, |view, cx| {
        view.refresh_instances();
        view.rust_job = Some(RustJob::new(JobKind::Prepare, &rel, "Busy", 0.0));

        view.move_instance_to_group(&rel, None, cx);
        view.delete_instance_tile(&rel, cx);
        view.delete_instance_group("Busy group", cx);
        view.profile_editor.rel = rel.clone();
        view.submit_rust_editor("two".into(), cx);

        assert!(instances::dir_of(&rel).unwrap().join("instance.json").is_file());
        assert_eq!(crate::launcher::rust::play::engine_version(&rel).unwrap(), "one");

        view.rust_job = None;
        view.move_instance_to_group(&rel, None, cx);
        assert!(!instances::dir_of(&rel).unwrap().exists());
    });
}

#[gpui_kit::test]
fn a_rust_instance_is_renamed_in_the_editor(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    let rel = new_instance("Before");
    view.update_in(cx, |view, window, cx| {
        view.refresh_instances();
        let cfg = view.instance_entries.iter().find(|e| e.slug == rel).unwrap().cfg.clone();
        view.open_instance = Some(super::details::OpenInstance {
            rel: rel.clone(),
            cfg,
            tab: 0,
            tab_changed_ms: 0.0,
            entries: Vec::new(),
            console: None,
            importing: false,
        });
        view.open_profile_editor(&rel, window, cx);
        let input = view.profile_editor.name_input.clone().unwrap();
        input.update(cx, |input, cx| input.set_value("After", window, cx));
    });
    draw(cx);

    view.update(cx, |view, cx| view.submit_profile_editor(cx));

    view.read_with(cx, |view, _| {
        assert!(!view.profile_editor.open);
        let entry = view.instance_entries.iter().find(|e| e.slug == rel).unwrap();
        assert_eq!(entry.cfg.name, "After");
        assert_eq!(entry.cfg.game_version, "26.4.1");
    });
}

/// The server console follows its output. As lines arrive the view stays
/// on the very last one; scrolling up stops the following and offers
/// "Latest", which brings the view back and resumes following.
#[gpui_kit::test]
fn the_console_follows_its_output_until_the_player_scrolls_up(cx: &mut TestAppContext) {
    use super::server_process::ServerProc;
    const LINES: usize = 150;
    let (view, cx) = open_rust(cx);
    let mut command = std::process::Command::new("sh");
    command.args([
        "-c",
        &format!("for i in $(seq 1 {LINES}); do echo \"line $i\"; done; read line"),
    ]);
    let proc = ServerProc::spawn("console-host".into(), command).expect("the stand-in server");
    view.update(cx, |view, cx| {
        view.selected_nav = 5;
        view.server_proc = Some(proc);
        view.open_server_host("console-host", cx);
        view.server_host_tab = 1;
    });

    // Let the lines land, drawing as they do.
    let give_up = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        let received = view.read_with(cx, |view, _| {
            view.server_proc.as_ref().map_or(0, |proc| proc.received())
        });
        assert!(received <= LINES);
        if received == LINES {
            break;
        }
        assert!(Instant::now() < give_up, "only {received} lines arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    view.update(cx, |view, _| {
        let _ = view.server_proc.as_mut().map(|proc| proc.poll());
    });
    for _ in 0..4 {
        draw(cx);
    }
    view.read_with(cx, |view, _| {
        assert!(view.server_console_follow, "the view follows the output");
        let scroll = &view.server_console_scroll;
        let at_end = scroll.offset().y <= super::servers::CONSOLE_FOLLOW_SLACK - scroll.max_offset().y;
        assert!(at_end, "the view sits on the last line: {:?} of {:?}", scroll.offset(), scroll.max_offset());
        assert!(scroll.max_offset().y > sx(0.0), "the console really overflows: {:?}", scroll.max_offset());
    });

    // Scrolled up: following stops and "Latest" is offered.
    view.update(cx, |view, _| {
        view.server_console_scroll.set_offset(point(sx(0.0), sx(0.0)));
    });
    draw(cx);
    draw(cx);
    view.read_with(cx, |view, _| assert!(!view.server_console_follow));
    let jump = cx.debug_bounds("java-server-console-jump").expect("the way back to the newest output");

    cx.simulate_click(jump.center(), Modifiers::none());
    for _ in 0..4 {
        draw(cx);
    }
    view.read_with(cx, |view, _| {
        assert!(view.server_console_follow, "following resumes");
        let scroll = &view.server_console_scroll;
        assert!(scroll.offset().y <= super::servers::CONSOLE_FOLLOW_SLACK - scroll.max_offset().y);
    });
}

#[gpui_kit::test]
fn the_server_screens_draw(cx: &mut TestAppContext) {
    use launcher_core::server::{host, ServerSoftware};
    let (view, cx) = open_rust(cx);
    let name = format!("Draw {}", std::process::id());
    let manifest: launcher_core::server::ServerHost = serde_json::from_value(serde_json::json!({
        "name": name,
        "software": ServerSoftware::Paper,
        "mc_version": "1.21.4"
    }))
    .unwrap();
    let dir = launcher_core::server::host_dir(&name).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    host::save(&manifest).unwrap();

    view.update_in(cx, |view, window, cx| {
        view.server_wizard = Some(Default::default());
        for page in 0..2 {
            view.server_wizard.as_mut().unwrap().page = page;
            let _ = view.render_server_wizard(window, cx);
        }
        view.server_wizard = None;
        view.open_server_host(&name, cx);
        for tab in 0..4 {
            view.server_host_tab = tab;
            let _ = view.render_server_host_view(0.0, window, cx);
        }
        assert!(!view.server_running(&name));
    });
}

fn nowhere() -> RootNav {
    RootNav {
        open_mode_select: Arc::new(|_| {}),
        open_login: Arc::new(|_| {}),
        open_java_client: Arc::new(|_| {}),
    }
}

/// The Settings page mounts in two frames: the frame of the click holds
/// the shell (the top row and the navigation), and the section's body
/// follows on the next frame, while the page is still invisible at the
/// start of its slide in.
#[gpui_kit::test]
fn settings_mounts_its_body_one_frame_after_its_shell(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    for _ in 0..3 {
        draw(cx);
    }
    // The click's own update ends with GPUI drawing the window once: that
    // is the shell's frame, which flags the body for the frame after it.
    view.update(cx, |view, cx| view.open_settings(1, cx));
    view.read_with(cx, |view, _| {
        assert!(view.settings.motion.open && view.settings.body_mounted);
    });
    // The click's frame drew the shell; the section's body is not in it.
    assert!(
        cx.debug_bounds("java-set-theme-swatch-0").is_none(),
        "the body waits one frame"
    );
    draw(cx);
    assert!(
        cx.debug_bounds("java-set-theme-swatch-0").is_some(),
        "the body is there on the next frame"
    );
}

#[gpui_kit::test]
fn a_colour_of_your_own_paints_the_palette_from_the_picker(cx: &mut TestAppContext) {
    use crate::launcher::palette;
    let (view, cx) = open_rust(cx);
    for _ in 0..3 {
        draw(cx);
    }
    view.update(cx, |view, cx| view.open_settings(1, cx));
    draw(cx);

    // Choosing "A colour" keeps the colour the palette already has —
    // there is nothing to read this time; the user picks.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.settings.data.appearance.background_palettes = true;
            view.settings.data.appearance.background_seed = "#3366cc".into();
            view.set_background_source("color", window, cx);
        })
    });
    draw(cx);
    view.read_with(cx, |view, _| {
        let appearance = &view.settings.data.appearance;
        assert_eq!(appearance.background_source, "color");
        assert_eq!(appearance.background_seed, "#3366cc");
        assert_eq!(view.settings.color_hsv, palette::seed_hsv(0x3366cc));
    });
    // Nothing was ever generated: the picker opens on the launcher's own
    // colour rather than on an empty palette.
    view.update(cx, |view, _| {
        view.settings.data.appearance.background_source = "wallpaper".into();
        view.settings.data.appearance.background_seed = String::new();
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_background_source("color", window, cx))
    });
    view.read_with(cx, |view, _| {
        let seed = palette::parse_seed(&view.settings.data.appearance.background_seed).unwrap();
        assert_eq!(seed, super::settings::DEFAULT_BACKGROUND_SEED);
        assert_eq!(view.settings.color_hsv, palette::seed_hsv(seed));
    });

    // The picker is on the page, closed on its first frame: the spring
    // then unfolds it, and the pad inside is revealed, never squashed.
    let first = cx.debug_bounds("java-set-color-picker").expect("the picker");
    let pad_first = cx.debug_bounds("java-set-color-pad").expect("the pad");
    assert!(
        first.size.height < sx(24.0),
        "closed on its first frame: {:?}",
        first.size
    );
    assert!(cx.debug_bounds("java-set-hue-dot-0").is_some());
    // The spring reads the executor's clock, which a test turns by hand.
    cx.executor().advance_clock(Duration::from_millis(700));
    cx.run_until_parked();
    draw(cx);
    draw(cx);
    let open = cx.debug_bounds("java-set-color-picker").expect("the picker");
    let pad_open = cx.debug_bounds("java-set-color-pad").expect("the pad");
    assert!(
        open.size.height > sx(200.0),
        "unfolded once the spring lands: {:?}",
        open.size
    );
    assert_eq!(pad_first.size.height, pad_open.size.height);
    assert_eq!(pad_open.size.height, sx(148.0));

    // A press on the pad's top-right corner is the pure hue at full
    // brightness: painted at once, the pointer still held.
    let hue = view.read_with(cx, |view, _| view.settings.color_hsv.0);
    let pure = palette::seed_hex(palette::hsv_seed(hue, 1.0, 1.0));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            *view.settings.color_pad_bounds.lock().unwrap() = Some(Bounds {
                origin: point(sx(10.0), sx(10.0)),
                size: size(sx(200.0), sx(100.0)),
            });
            view.settings.color_picking = true;
            view.pick_color_at(point(sx(210.0), sx(10.0)), window, cx);
        })
    });
    view.read_with(cx, |view, cx| {
        assert_eq!(view.settings.data.appearance.background_seed, pure);
        assert_eq!(view.settings.color_hsv, (hue, 1.0, 1.0));
        assert!(view.settings.color_picking, "the pointer is still down");
        let hex = view.settings.color_hex_input.as_ref().expect("the hex field");
        assert_eq!(hex.read(cx).value(), pure.as_str(), "the hex field follows");
    });
    // The release ends the drag.
    view.update(cx, |view, cx| view.end_color_pick(cx));
    view.read_with(cx, |view, _| assert!(!view.settings.color_picking));

    // A hue keeps the pad's point; a typed colour moves both; a colour
    // still being typed changes nothing.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_background_color((120.0, 0.5, 0.75), false, window, cx);
            view.set_color_hue(300.0, window, cx);
        })
    });
    view.read_with(cx, |view, _| assert_eq!(view.settings.color_hsv, (300.0, 0.5, 0.75)));
    view.update(cx, |view, cx| {
        view.set_background_color_text("#00ff00", cx);
        assert_eq!(view.settings.color_hsv, (120.0, 1.0, 1.0));
        assert_eq!(view.settings.data.appearance.background_seed, "#00ff00");
        view.set_background_color_text("#12", cx);
        view.set_background_color_text("not a colour", cx);
        assert_eq!(view.settings.data.appearance.background_seed, "#00ff00");
    });

    // Back to a picture: the picker leaves the page.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_background_source("picture", window, cx))
    });
    draw(cx);
    assert!(cx.debug_bounds("java-set-color-pad").is_none());
    view.read_with(cx, |view, _| {
        assert_eq!(view.settings.data.appearance.background_source, "picture");
    });
}

/// Video 1: swatches clicked in quick succession. The one chain retargets a
/// blend in flight once, from the colour on screen, and lands on the LAST
/// swatch clicked. The per-click chains it replaced undid each other every
/// frame, so the paint froze mid-blend while the setting was saved.
#[gpui_kit::test]
fn swatches_clicked_in_quick_succession_land_on_the_last_one(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    for _ in 0..3 {
        draw(cx);
    }
    view.update(cx, |view, cx| view.open_settings(1, cx));
    draw(cx);
    draw(cx);
    // The palette swatches are off while Background palettes is on: a click
    // on one then returns at once. Opening Settings loads settings.json anew,
    // and under the home `open_rust` shares by process that file holds what
    // a_colour_of_your_own_paints_the_palette_from_the_picker saved — the
    // switch on, with its colour — so in the suite this test's clicks did
    // nothing and the paint stayed where it was. The swatches' own state is
    // set after that reload and before the clicks.
    view.update(cx, |view, _| view.settings.data.appearance.background_palettes = false);
    let scheme_of = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| super::settings::theme_scheme_of(&view.settings.data))
    };
    let click = |cx: &mut VisualTestContext, swatch: &'static str| {
        let bounds = cx.debug_bounds(swatch).expect(swatch);
        cx.simulate_click(bounds.center(), Modifiers::none());
    };

    // On a test thread of its own the paint has no palette yet: the first
    // swatch is painted at once and its chain ends on the same frame. The
    // clock is moved past any blend all the same, should the paint not be
    // fresh; that costs nothing when there was none.
    click(cx, "java-set-theme-swatch-0");
    frame(cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    for _ in 0..4 {
        frame(cx);
    }
    let first = scheme_of(cx);
    assert_eq!(gpui_kit_material::theme::scheme(), first);

    // A second swatch starts a blend there; a third lands while it is in
    // flight — the frame that used to start a second, fighting chain.
    // The fourth swatch's scheme, as a click on it paints it at rest.
    let fourth = view.read_with(cx, |view, _| {
        let mut settings = view.settings.data.clone();
        settings.appearance.theme = super::settings::THEME_CHOICES[4].1.to_ascii_lowercase();
        super::settings::theme_scheme_of(&settings)
    });
    click(cx, "java-set-theme-swatch-4");
    frame(cx);
    cx.executor().advance_clock(Duration::from_millis(30));
    frame(cx);
    click(cx, "java-set-theme-swatch-7");
    let third = scheme_of(cx);
    // The kit's blend runs on the clock, so 30 ms in the paint has left the
    // first swatch's colours and not arrived at the fourth's: the third click
    // lands mid-flight. A click only stores its target, so its own paint is
    // a frame away. (This read "the blend has only started" and asserted the
    // paint was still exactly the first's; the kit had moved it a fifth of
    // the way by then, as its curve says.)
    let paint = gpui_kit_material::theme::scheme();
    assert_ne!(paint, first, "the blend has left the first swatch's paint");
    assert_ne!(paint, fourth, "the blend has not arrived at the fourth's");
    assert_ne!(paint, third, "the third click's own paint is a frame away");

    // Past the transition: the paint is the third swatch's, and the chain
    // has ended (a further frame steps nothing). The kit restarts the blend's
    // clock on the frame that first steps toward a new target, and the test
    // clock moves only when told — so the time is advanced after that frame.
    // (It used to be advanced before it: the blend toward the third click
    // then restarted from zero on the next frame and never moved.)
    frame(cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    for _ in 0..4 {
        frame(cx);
    }
    assert_eq!(gpui_kit_material::theme::scheme(), third, "the paint follows the last click");
    assert_ne!(gpui_kit_material::theme::scheme(), first);
}

#[gpui_kit::test]
fn compact_ui_draws_the_whole_launcher_smaller_on_a_spring(cx: &mut TestAppContext) {
    use crate::scale::ui_scale;
    let (view, cx) = open_rust(cx);
    for _ in 0..3 {
        draw(cx);
    }
    view.update(cx, |view, cx| view.open_settings(1, cx));
    draw(cx);
    draw(cx);
    // The plain launcher: a theme swatch is 52 design pixels, and there is
    // no size slider while Compact UI is off.
    let plain = cx.debug_bounds("java-set-theme-swatch-0").expect("the swatches");
    assert_eq!(plain.size, size(px(52.0), px(52.0)));
    assert_eq!(ui_scale(), 1.0);
    assert!(cx.debug_bounds("java-set-ui-scale-slider").is_none());

    // On: the launcher springs to its saved size, 75% — still nearly
    // full size on the first frame, settled some frames later.
    view.update(cx, |view, cx| {
        assert!(!view.settings.data.appearance.compact_ui);
        view.set_compact_ui(true, cx);
        assert!(view.settings.data.appearance.compact_ui);
    });
    let first = cx.debug_bounds("java-set-theme-swatch-0").unwrap();
    assert!(
        first.size.width > px(45.0) && first.size.width <= px(52.0),
        "the spring has only started: {:?}",
        first.size
    );
    assert!(cx.debug_bounds("java-set-ui-scale-slider").is_some());
    assert!(cx.debug_bounds("java-set-ui-scale-value").is_some());
    for _ in 0..60 {
        frame(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    let compact = cx.debug_bounds("java-set-theme-swatch-0").unwrap();
    assert_eq!(compact.size.width, px(39.0), "52 design pixels at 75%");
    assert_eq!(compact.size.height, px(39.0));
    assert_eq!(ui_scale(), 0.75);
    // The rem follows too, so every Material control shrinks with it.
    cx.update(|window, _| assert_eq!(window.rem_size(), px(10.5)));

    // The size slider keeps to its range and saves on release only.
    view.update(cx, |view, cx| {
        view.set_ui_scale_percent(500, false, cx);
        assert_eq!(view.settings.data.appearance.ui_scale, 200);
        view.set_ui_scale_percent(0, false, cx);
        assert_eq!(view.settings.data.appearance.ui_scale, 25);
        view.set_ui_scale_percent(130, true, cx);
        assert_eq!(view.settings.data.appearance.ui_scale, 130, "live: the target moves");
        view.set_ui_scale_percent(130, false, cx);
    });
    for _ in 0..60 {
        frame(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    assert_eq!(ui_scale(), 1.3);
    let larger = cx.debug_bounds("java-set-theme-swatch-0").unwrap().size.width;
    assert!(
        (f32::from(larger) - 67.6).abs() < 0.5,
        "52 design pixels at 130%: {larger:?}"
    );

    // Off: back to the plain launcher.
    view.update(cx, |view, cx| view.set_compact_ui(false, cx));
    for _ in 0..60 {
        frame(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    assert_eq!(ui_scale(), 1.0);
    assert_eq!(
        cx.debug_bounds("java-set-theme-swatch-0").unwrap().size.width,
        px(52.0)
    );
    cx.update(|window, _| assert_eq!(window.rem_size(), px(14.0)));
    assert!(cx.debug_bounds("java-set-ui-scale-slider").is_none());
}

/// Diagnostic, not a gate: how long opening Settings takes — the click
/// itself and the first frame — printed with `--nocapture`.
#[gpui_kit::test]
#[ignore]
fn timing_opening_settings(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    for _ in 0..3 {
        draw(cx);
    }
    let idle = Instant::now();
    for _ in 0..10 {
        draw(cx);
    }
    eprintln!("idle frame: {:.2} ms", idle.elapsed().as_secs_f64() * 100.0 / 10.0);
    for section in 0..8 {
        let click = Instant::now();
        view.update(cx, |view, cx| view.open_settings(section, cx));
        let after_click = click.elapsed();
        let first = Instant::now();
        draw(cx);
        let first_frame = first.elapsed();
        let more = Instant::now();
        for _ in 0..5 {
            draw(cx);
        }
        let steady = more.elapsed().as_secs_f64() * 1000.0 / 5.0;
        view.update(cx, |view, cx| view.close_settings(cx));
        for _ in 0..40 {
            draw(cx);
        }
        eprintln!(
            "section {section}: click {:.2} ms | first frame {:.2} ms | steady {:.2} ms",
            after_click.as_secs_f64() * 1000.0,
            first_frame.as_secs_f64() * 1000.0,
            steady
        );
    }
}

/// Diagnostic, not a gate: the two things the Settings click and the
/// Appearance frames spend time on.
#[gpui_kit::test]
#[ignore]
fn timing_settings_suspects(cx: &mut TestAppContext) {
    let _ = open_rust(cx);
    let t = Instant::now();
    for _ in 0..10 {
        let _ = crate::launcher::data::load_settings();
    }
    eprintln!("load_settings: {:.2} ms", t.elapsed().as_secs_f64() * 100.0 / 10.0);

    use gpui_kit_material::color::ColorRole;
    use super::settings::{parse_theme_contrast, parse_theme_mode, THEME_CHOICES};
    let mode = parse_theme_mode("dark");
    let contrast = parse_theme_contrast("standard");
    let t = Instant::now();
    for _ in 0..10 {
        for (id, _) in THEME_CHOICES.iter() {
            let scheme = id.scheme(mode, contrast);
            std::hint::black_box(scheme.get(ColorRole::PRIMARY));
        }
    }
    eprintln!(
        "{} swatch schemes: {:.2} ms per frame",
        THEME_CHOICES.len(),
        t.elapsed().as_secs_f64() * 100.0 / 10.0
    );
    let seed = 0x6750_a4;
    let t = Instant::now();
    for _ in 0..10 {
        let scheme = gpui_kit_material::color::dynamic::SeedScheme::new(seed)
            .dark(true)
            .scheme();
        std::hint::black_box(scheme.get(ColorRole::PRIMARY));
    }
    eprintln!("one seed scheme: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 10.0);
}


/// The Create server wizard is a layer of the client's root: it rests centred
/// in the window, and its window sinks back into the Create server button it
/// grew out of — in window coordinates, where the button is drawn. Mounted
/// from inside the Servers tab, the layer was drawn at the tab's origin
/// instead (right of the rail, under the top bar): the wizard rested
/// off-centre and its window stuck beside the button before it left.
#[gpui_kit::test]
fn the_server_wizard_rests_centred_and_sinks_back_into_its_button(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, _| view.selected_nav = 5);
    draw(cx);
    let trigger = view.read_with(cx, |view, _| {
        view.dialogs
            .travel_origins
            .get("java-servers-create")
            .and_then(|slot| *slot.lock().unwrap())
            .expect("the Create server button records its rect")
    });
    view.update(cx, |view, cx| view.open_server_wizard(cx));
    draw(cx);
    assert!(cx.debug_bounds("dialog-reveal").is_some(), "the window is on screen from the first frame");
    let near = |a, b| f32::from(a - b).abs() <= 1.5;
    let give_up = Instant::now() + Duration::from_secs(5);
    while cx.debug_bounds("dialog-reveal").is_some() {
        assert!(Instant::now() < give_up, "the wizard comes to rest");
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    // The wizard's plain layer mounted as its window left: the layer's own
    // entrance (a 28 px rise) has to settle before the wizard is where it
    // rests — read on the hand-over frame it was 14 px low, half risen.
    settle_entrance(cx);
    let rest = cx.debug_bounds("java-server-wizard-surface").expect("the plain layer took over");
    assert!(
        near(rest.origin.x, (sx(1100.0) - rest.size.width) / 2.0),
        "the wizard rests centred in the window: {rest:?}"
    );
    assert!(
        near(rest.origin.y, (sx(720.0) - rest.size.height) / 2.0),
        "the wizard rests centred in the window: {rest:?}"
    );
    // Close: the window shrinks back and, before it leaves, sits on the
    // button — the button's own rect, where the button is drawn.
    view.update(cx, |view, cx| view.close_server_wizard(cx));
    let give_up = Instant::now() + Duration::from_secs(5);
    let mut last = None;
    while view.read_with(cx, |view, _| view.server_wizard.is_some()) {
        assert!(Instant::now() < give_up, "the wizard leaves once its window is home");
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        if let Some(reveal) = cx.debug_bounds("dialog-reveal") {
            last = Some(reveal);
        }
    }
    let last = last.expect("the window shrank back before it left");
    assert!(
        near(last.origin.x, trigger.origin.x) && near(last.origin.y, trigger.origin.y),
        "the window lands beside the button, not in it: {last:?} against {trigger:?}"
    );
}

/// Draws a popup's opening travel to its end and returns the window's rect
/// on the last frame it carried the popup, before the plain layer took
/// over. The frame before the window (the popup laid out unseen, so its
/// rect is recorded) may already be painted by the update that opened the
/// popup; the loop waits for the window to appear and then to leave.
fn carried_to_rest(cx: &mut VisualTestContext) -> Bounds<gpui_kit::Pixels> {
    let give_up = Instant::now() + Duration::from_secs(5);
    let (mut seen, mut last) = (false, None);
    loop {
        assert!(Instant::now() < give_up, "the popup comes to rest");
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
        match cx.debug_bounds("dialog-reveal") {
            Some(reveal) => {
                seen = true;
                last = Some(reveal);
            }
            None if seen => return last.unwrap(),
            None => {}
        }
    }
}

/// The first time a popup opens its window has no recorded rect to grow
/// towards. The popup is laid out unseen for one frame, and from the next
/// the window grows towards the popup's own recorded rect — so the window
/// it lands on is the popup's. It used to grow towards the width the
/// caller named (the Create server wizard names 620 for a 560 dialog,
/// Create group names 440 for its 380 one), and because the carried popup
/// stretched to the window's width, that named width was what got
/// recorded: the first travel carried the dialog beside a margin of
/// window, its own shadow showing inside it (the owner's "first time I
/// open these"). Every later opening was right, from the dialog's rest.
#[gpui_kit::test]
fn a_popup_s_first_window_lands_on_the_popup_s_own_rect(cx: &mut TestAppContext) {
    let near = |a, b| f32::from(a - b).abs() <= 1.0;
    let lands_on = |carried: Bounds<gpui_kit::Pixels>, rest: Bounds<gpui_kit::Pixels>, what: &str| {
        assert!(
            near(carried.origin.x, rest.origin.x)
                && near(carried.origin.y, rest.origin.y)
                && near(carried.size.width, rest.size.width)
                && near(carried.size.height, rest.size.height),
            "{what}: the window that carries the popup on its last frame is the popup's own rect — carried {carried:?}, resting {rest:?}"
        );
    };

    // The Create server wizard, first opened from the Servers page's button.
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, _| view.selected_nav = 5);
    frames(cx, 3);
    view.update(cx, |view, cx| view.open_server_wizard(cx));
    let carried = carried_to_rest(cx);
    settle_entrance(cx);
    let rest = cx.debug_bounds("java-server-wizard-surface").expect("the plain layer took over");
    lands_on(carried, rest, "the Create server wizard");

    // Create group, first opened from the Instances page's button, once the
    // wizard has left.
    let give_up = Instant::now() + Duration::from_secs(5);
    view.update(cx, |view, cx| view.close_server_wizard(cx));
    while view.read_with(cx, |view, _| view.server_wizard.is_some()) {
        assert!(Instant::now() < give_up, "the wizard leaves once its window is home");
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
    view.update(cx, |view, _| view.selected_nav = 1);
    frames(cx, 10);
    view.update(cx, |view, cx| view.open_create_group_dialog(cx));
    let carried = carried_to_rest(cx);
    settle_entrance(cx);
    let rest = cx.debug_bounds(CREATE_GROUP).expect("the plain layer took over");
    lands_on(carried, rest, "Create group");
}

/// Frames at the platform's pace: the launcher's springs read real time.
fn frames(cx: &mut VisualTestContext, count: usize) {
    for _ in 0..count {
        draw(cx);
        std::thread::sleep(Duration::from_millis(16));
    }
}

const CREATE_GROUP: &str = "java-create-group-dialog";

/// The Instances page's dialogs mount above the client root's dialog
/// layers (`render` in mod.rs: `render_instance_overlays` is a later child
/// of the root than `render_create_dialog`), so a Create group dialog still
/// on screen when Create instance opens would sit on top of it — the
/// owner's "Create instance shows the Create group dialog, then flickers
/// into its form". Opening Create instance while Create group is shrinking
/// back into its button drops the Create group layer at once: from its
/// first painted frame on, the Create instance dialog is the only dialog
/// surface, and it stays the only one once it rests.
#[gpui_kit::test]
fn create_instance_never_shows_the_create_group_dialog(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, cx| {
        view.selected_nav = 1;
        view.open_create_group_dialog(cx);
    });
    frames(cx, 40);
    let group = cx.debug_bounds(CREATE_GROUP).expect("Create group is on screen");
    assert!(
        f32::from(group.size.width) > 0.0 && f32::from(group.size.height) > 0.0,
        "the dialog was laid out: {group:?}"
    );
    view.update(cx, |view, cx| view.close_create_group_dialog(cx));
    view.read_with(cx, |view, _| {
        assert!(!view.create_group_open, "no longer asked for");
        assert!(view.travel_mounted(CREATE_GROUP), "still mounted: on its way back");
    });
    // The rail's button, while the Create group window is still shrinking.
    view.update(cx, |view, cx| view.open_create_dialog(cx));
    for frame in 0..40 {
        draw(cx);
        assert!(
            cx.debug_bounds("java-create-surface").is_some(),
            "Create instance is painted from its first frame (frame {frame})"
        );
        assert!(
            cx.debug_bounds(CREATE_GROUP).is_none(),
            "the Create group dialog is painted over Create instance (frame {frame})"
        );
        std::thread::sleep(Duration::from_millis(16));
    }
    view.read_with(cx, |view, _| {
        assert!(view.dialogs.create_open && !view.dialogs.create_travel.motion.closing);
        assert!(view.dialogs.create_travel.motion.is_settled(), "Create instance rests");
        assert!(!view.create_group_open && !view.travel_mounted(CREATE_GROUP), "nothing of Create group is left");
    });
}

/// The Create instance dialog is one of the client root's layers, and it
/// occludes the launcher page: the Instances page's Create group button is
/// under its scrim, and a press there is the scrim's own — it opens no
/// group dialog. The quick-create key needs no button: like every other
/// open dialog, the Instances page's dialogs make it do nothing, so Create
/// instance never opens beneath one of them.
#[gpui_kit::test]
fn create_group_stays_shut_while_create_instance_is_open(cx: &mut TestAppContext) {
    let (view, cx) = open_rust(cx);
    view.update(cx, |view, _| view.selected_nav = 1);
    frames(cx, 10);
    // The button's rect, as its dialog's trigger records it every frame it
    // paints (`travel_trigger`).
    let button = view
        .read_with(cx, |view, _| *view.dialogs.travel_origins.get(CREATE_GROUP).expect("the trigger's slot").lock().unwrap())
        .expect("the Create group button is on screen");
    // Quick-create while Create group is open: nothing opens under it.
    view.update(cx, |view, cx| view.open_create_group_dialog(cx));
    frames(cx, 40);
    cx.dispatch_action(super::CreateInstanceQuick);
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(view.create_group_shown(), "Create group is still the dialog on screen");
        assert!(!view.dialogs.create_open, "quick-create leaves the Create group dialog be");
    });
    assert!(cx.debug_bounds("java-create-surface").is_none());
    // Create instance open: its layer takes every press in the window.
    view.update(cx, |view, cx| {
        view.drop_create_group_dialog();
        view.open_create_dialog(cx);
    });
    frames(cx, 40);
    assert!(cx.debug_bounds("java-create-surface").is_some(), "Create instance is on screen");
    assert!(cx.debug_bounds(CREATE_GROUP).is_none());
    cx.simulate_click(button.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(
            !view.create_group_open && !view.travel_mounted(CREATE_GROUP),
            "the press on the Create group button opened nothing"
        );
        assert!(view.dialogs.create_dialog_shown(), "Create instance is still mounted");
        assert!(view.dialogs.create_travel.motion.closing, "the press was its scrim's");
    });
    assert!(cx.debug_bounds(CREATE_GROUP).is_none());
}
