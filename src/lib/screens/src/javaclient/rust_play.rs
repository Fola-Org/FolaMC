//! Preparing and starting Rust instances: the work behind the Rust popup,
//! from the account check to the running game.

use anyhow::{bail, Context as _, Result};
use std::future::Future;
use std::process::Child;
use std::sync::{Arc, Mutex};

use super::details::{detail_tabs, DetailTab};
use super::launch::{push_capped, ConsoleLines, LiveGame};
use super::rust_console::RustGame;
use super::rust_job::{ActivityKind, JobKind, JobLink, JobPhase, JobProgress, JobStep, Question, RustJob};
use super::*;
use crate::launcher::java::launch::{self, LaunchAccount};
use crate::launcher::rust::launch::{plan_launch, require_account, spawn_horizon};
use crate::launcher::rust::native::{
    NativeBuild, NativeConsent, NativeDirs, NativeError, NativeMod, NativeProgress,
};
use crate::launcher::rust::options::horizon_options;
use crate::launcher::rust::play::{self, Ready, SetupProgress};
use crate::launcher::rust::release::Cancelled;

const OFFLINE_WITHOUT_ACCOUNT: &str =
    "You are offline and no account is signed in — the launch was cancelled.";

const QUIT_POLL: Duration = Duration::from_millis(10);

/// What a finished job leaves behind.
enum JobEnd {
    Prepared,
    Started(Box<Started>),
    Cancelled,
}

pub(super) struct Started {
    pub child: Child,
    pub token: String,
    /// What the console says first; all but the first line are warnings.
    pub intro: Vec<String>,
}

// ─── The work (on a background thread) ──────────────────────────────────────

fn run_job(kind: JobKind, rel: &str, name: &str, link: &JobLink) -> Result<JobEnd> {
    if link.is_cancelled() {
        return Ok(JobEnd::Cancelled);
    }
    let done = match kind {
        JobKind::Prepare => prepare(rel, link).map(|_| JobEnd::Prepared),
        JobKind::Play => start(rel, name, link),
    };
    match done {
        Err(error) if link.is_cancelled() || error.is::<Cancelled>() => Ok(JobEnd::Cancelled),
        done => done,
    }
}

fn prepare(rel: &str, link: &JobLink) -> Result<Ready> {
    link.enter(JobStep::Account);
    let account = play::signed_in_account()?;
    note_account(&account, link);
    set_up(rel, &account, link)
}

/// Say in the journal whose account the job runs as, and how it signs in.
fn note_account(account: &LaunchAccount, link: &JobLink) {
    let how = match (account.offline, account.user_type) {
        (true, _) => "an offline profile",
        (false, "msa") => "a Microsoft account",
        (false, _) => "an Ely.By account",
    };
    link.note(
        format!("Playing as {} with {}", account.username, how),
        ActivityKind::Detail,
    );
}

fn set_up(rel: &str, account: &LaunchAccount, link: &JobLink) -> Result<Ready> {
    let progress = |update: SetupProgress| link.report(JobProgress::from(update));
    play::set_up(rel, account, &progress, &link.cancel)
}

fn start(rel: &str, name: &str, link: &JobLink) -> Result<JobEnd> {
    link.enter(JobStep::Account);
    let online = launch::internet_online();
    link.note(
        if online {
            "Online — checking the account with its service".to_string()
        } else {
            "Offline — no connection; using the saved account".to_string()
        },
        ActivityKind::Detail,
    );
    let account = if online {
        // Says what to do when nobody is signed in.
        play::signed_in_account()?;
        launch::refresh_active_account_blocking()?
    } else {
        launch::active_launch_account(true).context(OFFLINE_WITHOUT_ACCOUNT)?
    };
    require_account(&account)?;
    note_account(&account, link);

    link.enter(JobStep::Mods);
    let mut intro: Vec<String> = play::turn_off_taken_down(rel, online)?
        .into_iter()
        .map(|item| {
            let reason = item.revoked.unwrap_or_default();
            format!("{} was taken down and is turned off now. {reason}", item.name)
        })
        .collect();
    for line in &intro {
        link.note(line.clone(), ActivityKind::Detail);
    }
    let mods = play::enabled_native_mods(rel)?;
    link.note(
        if mods.is_empty() {
            "No native mods to build in".to_string()
        } else {
            format!("{} native mod{} to build in", mods.len(), if mods.len() == 1 { "" } else { "s" })
        },
        ActivityKind::Detail,
    );
    let Some(consent) = consent_for(rel, &mods, link)? else {
        return Ok(JobEnd::Cancelled);
    };

    let ready = set_up(rel, &account, link)?;
    let client = if mods.is_empty() {
        ready.engine.client()
    } else {
        let Some(build) = build(&ready, rel, &mods, &consent, link)? else {
            return Ok(JobEnd::Cancelled);
        };
        link.note(
            format!("Built {} native mod{}", mods.len(), if mods.len() == 1 { "" } else { "s" }),
            ActivityKind::Done,
        );
        intro.extend(build.left_out.iter().map(|left| {
            format!("{} {} is not in the game: {}", left.id, left.version, left.reason)
        }));
        build.client
    };

    link.enter(JobStep::Start);
    link.note(
        format!("Launching Horizon {}", ready.engine.version),
        ActivityKind::Detail,
    );
    let settings = crate::launcher::data::load_settings().unwrap_or_default();
    let options = horizon_options(&settings.horizon);
    let plan = plan_launch(&client, &ready.resources, rel, &options, &link.cancel)?;
    if link.is_cancelled() {
        bail!(Cancelled);
    }
    let child = spawn_horizon(&plan, &account)?;
    tracing::info!(
        "Horizon launched — {name} (Horizon {}, {rel}) — pid {}",
        ready.engine.version,
        child.id()
    );
    // The session travels over stdin, never the command line.
    let command = std::iter::once(plan.program.to_string_lossy().into_owned())
        .chain(plan.args.iter().map(|arg| arg.to_string_lossy().into_owned()))
        .collect::<Vec<_>>()
        .join(" ");
    tracing::debug!("Horizon command line: {command}");
    intro.insert(0, format!("Launching {name} — Horizon {}", ready.engine.version));
    Ok(JobEnd::Started(Box::new(Started { child, token: account.access_token, intro })))
}

/// The player's permission to build in `mods`: given before for exactly these
/// files, or asked for now. `None`: they said no.
fn consent_for(rel: &str, mods: &[NativeMod], link: &JobLink) -> Result<Option<NativeConsent>> {
    if mods.is_empty() {
        return Ok(Some(NativeConsent::for_mods(mods)));
    }
    let dirs = NativeDirs::of_launcher()?;
    let agreed = play::allowed_before(&dirs, &play::engine_version(rel)?, mods)
        || link.ask(consent_question(mods));
    Ok(agreed.then(|| NativeConsent::for_mods(mods)))
}

fn consent_question(mods: &[NativeMod]) -> Question {
    Question {
        title: "Allow these native mods?",
        text: "To play with these mods, FolaMC compiles their code into the game. That code \
               then runs on this computer with all your rights and can read and change your \
               files, while it is built and while you play. This includes the build scripts and \
               macros of everything the mods depend on. Allow it only if you trust the authors. \
               To play without them, turn them off on the Mods tab."
            .into(),
        items: mods.iter().map(|m| format!("{} {}", m.id, m.version)).collect(),
        confirm: "Allow and build",
    }
}

fn worlds_question(text: String) -> Question {
    Question {
        title: "Back up your worlds first?",
        text: format!(
            "{text}\n\nFolaMC can copy these worlds to the instance's backups folder and then \
             start the game without the missing mods."
        ),
        items: Vec::new(),
        confirm: "Back up and play",
    }
}

/// `None`: the player kept their worlds away from this build.
fn build(
    ready: &Ready,
    rel: &str,
    mods: &[NativeMod],
    consent: &NativeConsent,
    link: &JobLink,
) -> Result<Option<NativeBuild>> {
    link.enter(JobStep::Native);
    link.push_line("[FolaMC] Building native mods…");
    let mut progress = |update: NativeProgress| {
        if let NativeProgress::Line(line) = &update {
            link.push_line(line);
        }
        link.report(native_progress(update));
    };
    let mut backs_up = false;
    loop {
        let built = play::build_native(
            ready, rel, mods, consent, backs_up, &link.cancel, &mut progress,
        );
        match built {
            Ok(build) => return Ok(Some(build)),
            Err(NativeError::WorldsAtStake(text)) if !backs_up => {
                if !link.ask(worlds_question(text)) {
                    return Ok(None);
                }
                backs_up = true;
            }
            Err(NativeError::Cancelled) => bail!(Cancelled),
            Err(error) => return Err(error.into()),
        }
    }
}

fn native_progress(update: NativeProgress) -> JobProgress {
    let (fraction, message) = match update {
        NativeProgress::Download { done, total } => (
            (done as f32 / total.max(1) as f32).clamp(0.0, 1.0),
            "Downloading the builder".to_string(),
        ),
        NativeProgress::Line(line) => (0.0, line.trim().to_string()),
        // A download the builder makes, by its own numbers: the bar moves
        // with them, and the row says them as the builder does.
        NativeProgress::Bytes { label, done, total } => {
            let fraction = (done as f32 / total.max(1) as f32).clamp(0.0, 1.0);
            let message = if total == 100 {
                format!("{label}: {done}%")
            } else {
                format!("{label}: {done} of {total} MB")
            };
            (fraction, message)
        }
    };
    JobProgress {
        step: JobStep::Native,
        fraction,
        message,
        lines: Default::default(),
        line_count: 0,
    }
}

// ─── The view's side ────────────────────────────────────────────────────────

impl JavaClientView {
    /// Prepare or play the Rust instance at `rel`. One job runs at a time:
    /// another request brings the running one back.
    pub(super) fn start_rust_job(&mut self, kind: JobKind, rel: &str, cx: &mut Context<Self>) {
        let now_ms = self.now_ms();
        if let Some(job) = self.rust_job.as_mut().filter(|job| job.running) {
            // Bring the popup back; from the pill it rises.
            if job.phase != JobPhase::Open {
                job.travel(false, now_ms);
            }
            if job.rel != rel || job.kind != kind {
                let busy = format!("{} has to finish or be cancelled first.", job.name);
                self.set_notice(busy, true, cx);
            }
            cx.notify();
            return;
        }
        if let Some(removing) = &self.settings.rust.removing {
            let busy = format!("{removing} is still being removed. Try again in a moment.");
            self.set_notice(busy, true, cx);
            return;
        }
        let games = self.live_games.of(Engine::Rust);
        if let Some(live) = games.get(rel).filter(|live| live.is_running()) {
            let running = format!(
                "{} is already running — its console is on the Console tab.",
                live.name
            );
            self.set_notice(running, true, cx);
            return;
        }
        let name = self
            .instance_entries
            .iter()
            .find(|entry| entry.slug == rel)
            .map_or_else(|| rel.to_string(), |entry| entry.cfg.name.clone());
        let job = RustJob::new(kind, rel, &name, now_ms);
        let link = job.link.clone();
        self.rust_job = Some(job);
        cx.notify();

        let rel = rel.to_string();
        cx.spawn(async move |this, cx| {
            let work = {
                let (rel, link) = (rel.clone(), link.clone());
                cx.background_executor().spawn(async move {
                    let end = run_job(kind, &rel, &name, &link);
                    link.set_finished();
                    end
                })
            };
            let end = work.await;
            let _ = this.update(cx, |this, cx| this.end_rust_job(&rel, end, cx));
        })
        .detach();
    }

    fn end_rust_job(&mut self, rel: &str, end: Result<JobEnd>, cx: &mut Context<Self>) {
        let Some(mut job) = self.rust_job.take() else {
            return;
        };
        match end {
            Ok(JobEnd::Prepared) => {
                job.link.note("The instance is ready to play".to_string(), ActivityKind::Done);
                self.set_notice(format!("{} is ready to play.", job.name), false, cx);
            }
            Ok(JobEnd::Started(started)) => {
                job.link.note("The game started".to_string(), ActivityKind::Done);
                self.show_rust_game(rel, &job.name, *started, cx)
            }
            Ok(JobEnd::Cancelled) => {
                if !job.link.activity().iter().any(|entry| entry.text.starts_with("Cancelled")) {
                    job.link.note("Cancelled".to_string(), ActivityKind::Error);
                }
                self.set_notice(format!("{}: cancelled.", job.name), false, cx);
            }
            Err(error) => {
                let error = format!("{error:#}");
                job.link.note(error.clone(), ActivityKind::Error);
                tracing::error!("Rust instance {rel}: {error}");
                // The popup shows the error when it is up or coming up.
                let shown = matches!(job.phase, JobPhase::Open | JobPhase::Rising);
                if !shown || self.engine != Engine::Rust {
                    let what = match job.kind {
                        JobKind::Prepare => "could not be prepared",
                        JobKind::Play => "could not start",
                    };
                    self.set_notice(format!("{} {what}: {error}", job.name), true, cx);
                }
                if shown {
                    job.link.push_line(&format!("[FolaMC] {error}"));
                    job.running = false;
                    job.error = Some(error);
                    job.phase = JobPhase::Open;
                    self.rust_job = Some(job);
                }
            }
        }
        if self.engine == Engine::Rust {
            self.refresh_instances();
        }
        cx.notify();
    }

    pub(super) fn show_rust_game(
        &mut self,
        rel: &str,
        name: &str,
        mut started: Started,
        cx: &mut Context<Self>,
    ) {
        let lines = Arc::new(Mutex::new(ConsoleLines::default()));
        for line in &started.intro {
            push_capped(&lines, format!("[FolaMC] {line}"));
        }
        for warning in started.intro.iter().skip(1) {
            self.set_notice(warning.clone(), true, cx);
        }
        let game = Arc::new(RustGame::default());
        let (out, err) = (started.child.stdout.take(), started.child.stderr.take());
        game.follow(out, err, &started.token, &lines);
        let live = LiveGame {
            rel: rel.to_string(),
            name: name.to_string(),
            pid: started.child.id(),
            child: Arc::new(Mutex::new(Some(started.child))),
            lines,
            gateway: None,
            rust: Some(game),
        };
        self.live_games.of_mut(Engine::Rust).insert(rel.to_string(), live);
        self.show_console_of(Engine::Rust, rel, cx);
        self.set_notice(
            format!("{name} is starting — its output streams on the Console tab."),
            false,
            cx,
        );
    }

    /// The Rust instances that play, start or are being prepared, in either
    /// mode. Java instances with the same folder name are not among them.
    pub(super) fn busy_rust_instances(&self) -> Vec<String> {
        let games = self.live_games.of(Engine::Rust).values();
        let playing = games.filter(|game| game.is_running()).map(|game| game.rel.clone());
        let job = self.rust_job.iter().filter(|job| job.running);
        playing.chain(job.map(|job| job.rel.clone())).collect()
    }

    /// True, after saying so, when the Rust instance or group at `rel` has to
    /// stay as it is: the running game or job counts on its folder and build.
    pub(super) fn is_busy_rust(&mut self, rel: &str, cx: &mut Context<Self>) -> bool {
        let in_group = format!("{rel}/");
        let busy = self.engine == Engine::Rust
            && self
                .busy_rust_instances()
                .iter()
                .any(|busy| busy == rel || busy.starts_with(&in_group));
        if busy {
            let message = format!("{rel} is in use. Stop the game or cancel its preparation first.");
            self.set_notice(message, true, cx);
        }
        busy
    }

    /// Switch to the Console tab when `rel` of `engine` is open.
    pub(super) fn show_console_of(&mut self, engine: Engine, rel: &str, cx: &mut Context<Self>) {
        let open = self.open_instance.as_ref().filter(|det| det.rel == rel);
        let Some(det) = open.filter(|_| self.engine == engine) else {
            return;
        };
        let console = detail_tabs(&det.cfg)
            .iter()
            .position(|tab| *tab == DetailTab::Console);
        if let Some(console) = console {
            self.set_details_tab(console, cx);
        }
    }

    /// Bring the popup back for a question; true while the job works.
    pub(super) fn tick_rust_job(&mut self, cx: &mut Context<Self>) -> bool {
        let now_ms = self.now_ms();
        let Some(job) = self.rust_job.as_mut().filter(|job| job.running) else {
            return false;
        };
        if job.link.question().is_none() {
            job.told = false;
            return Self::job_needs_frames(job);
        }
        // A question waits: the popup comes back, rising from the pill.
        if job.phase != JobPhase::Open {
            job.travel(false, now_ms);
        }
        if self.engine != Engine::Rust && !job.told {
            job.told = true;
            let waits = format!("{} needs an answer from you in Rust mode.", job.name);
            self.set_notice(waits, true, cx);
        }
        true
    }

    /// Whether a running job is worth a frame now. The whole client
    /// re-renders on every frame, so a job asks for one only while
    /// something moves: its popup is up (the running step's indicator
    /// turns), or the pill's bar still travels before the first byte. A
    /// job in the pill with a steady progress asks for nothing: the slow
    /// clock (`JavaClientView::slow_tick`) wakes the client when its
    /// progress or its log changes, or when it asks a question.
    fn job_needs_frames(job: &mut RustJob) -> bool {
        // What this frame shows; the slow clock compares the next change
        // against it.
        job.seen_revision = job.link.revision();
        job.dialog_shown()
            || background_progress::rust_fraction(job.kind, &job.link.summary()) <= 0.005
    }

    /// The launcher quits: stop the job, and give it a moment to end the
    /// programs it runs.
    pub(super) fn end_rust_job_on_quit(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = ()> + 'static {
        let link = self.rust_job.as_ref().filter(|job| job.running).map(|job| job.link.clone());
        let executor = cx.background_executor().clone();
        async move {
            let Some(link) = link else {
                return;
            };
            link.cancel();
            while !link.is_finished() {
                executor.timer(QUIT_POLL).await;
            }
        }
    }

    /// Close the popup. A running job goes on; an open question means no.
    pub(super) fn close_rust_job(&mut self, cx: &mut Context<Self>) {
        let now_ms = self.now_ms();
        let Some(job) = self.rust_job.as_mut() else {
            return;
        };
        if !job.running {
            self.rust_job = None;
        } else if let Some(question) = job.link.question() {
            job.link.answer(&question, false);
        } else if job.phase == JobPhase::Open {
            // Not just hidden: the popup sinks into the top bar's pill. One
            // already on its way is left to its travel — sinking it again
            // would send it back to its own bounds first.
            job.travel(true, now_ms);
        }
        cx.notify();
    }

    pub(super) fn retry_rust_job(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.rust_job.take_if(|job| !job.running) {
            self.start_rust_job(job.kind, &job.rel, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{consent_question, native_progress, worlds_question, NativeMod, NativeProgress};
    use crate::javaclient::rust_job::JobStep;

    fn native_mod(id: &str) -> NativeMod {
        NativeMod {
            id: id.into(),
            version: "1.0".into(),
            path: Default::default(),
            sha256: String::new(),
        }
    }

    /// The builder's own download numbers drive the row: a fraction and
    /// the line as the builder says it.
    #[test]
    fn the_builders_download_numbers_move_the_row() {
        let progress = native_progress(NativeProgress::Bytes {
            label: "Getting the mod tools for the Dec 28 update".into(),
            done: 99,
            total: 198,
        });
        assert_eq!(progress.step, JobStep::Native);
        assert!((progress.fraction - 0.5).abs() < 1e-6);
        assert_eq!(progress.message, "Getting the mod tools for the Dec 28 update: 99 of 198 MB");
        let percent = native_progress(NativeProgress::Bytes {
            label: "Downloading Rust 1.90.0 (once)".into(),
            done: 37,
            total: 100,
        });
        assert_eq!(percent.message, "Downloading Rust 1.90.0 (once): 37%");
        assert!((percent.fraction - 0.37).abs() < 1e-6);
    }

    #[test]
    fn the_consent_question_names_every_mod_and_the_danger() {
        let mods = ["wings", "hats"].map(native_mod);

        let question = consent_question(&mods);

        assert_eq!(question.items, ["wings 1.0", "hats 1.0"]);
        for part in ["compiles", "on this computer", "build scripts and macros"] {
            assert!(question.text.contains(part), "{part}");
        }
    }

    #[test]
    fn the_worlds_question_keeps_the_names() {
        assert!(worlds_question("Home (wings)".into()).text.starts_with("Home (wings)\n"));
    }

    #[test]
    fn a_builder_of_unknown_size_has_no_percentage_error() {
        let progress = native_progress(NativeProgress::Download { done: 0, total: 0 });
        assert_eq!(progress.fraction, 0.0);
    }
}
