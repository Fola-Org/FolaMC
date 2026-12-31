//! What the launcher does for a Rust instance before it can be played, and
//! what its popup shows: the steps, the question that waits for an answer and
//! the cancel switch. The work itself is in `rust_play`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::preparing::{PreparingStep, StepStatus};
use super::M3Motion;
use crate::launcher::rust::play::{SetupProgress, SetupStep};

const ANSWER_POLL: Duration = Duration::from_millis(100);
/// Longer messages do not fit beside a step's name.
const DETAIL_CHARS: usize = 44;
/// How many build output lines the Build Status panel keeps in memory.
pub(super) const BUILD_LOG_LINES: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobKind {
    Prepare,
    Play,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobStep {
    Account,
    Mods,
    Engine,
    GameFiles,
    Java,
    Resources,
    Native,
    Start,
}

impl From<SetupStep> for JobStep {
    fn from(step: SetupStep) -> Self {
        match step {
            SetupStep::Account => Self::Account,
            SetupStep::Engine => Self::Engine,
            SetupStep::GameFiles => Self::GameFiles,
            SetupStep::Java => Self::Java,
            SetupStep::Resources => Self::Resources,
        }
    }
}

impl JobKind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Prepare => "Preparing Horizon",
            Self::Play => "Launching Horizon",
        }
    }

    /// The popup's rows and the steps each one covers.
    fn rows(self) -> &'static [(&'static str, &'static [JobStep])] {
        use JobStep::*;
        match self {
            Self::Prepare => &[
                ("Check the account", &[Account]),
                ("Download Horizon", &[Engine]),
                ("Download the Minecraft files", &[GameFiles]),
                ("Get Java for the preparation", &[Java]),
                ("Prepare the game files", &[Resources]),
            ],
            Self::Play => &[
                ("Prepare the account", &[Account]),
                ("Check the mods", &[Mods]),
                ("Check the game files", &[Engine, GameFiles, Java, Resources]),
                ("Build in the native mods", &[Native]),
                ("Start the game", &[Start]),
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct JobProgress {
    pub step: JobStep,
    pub fraction: f32,
    pub message: String,
    /// The last lines of native/Horizon build output, oldest first.
    pub lines: VecDeque<String>,
    /// Total lines received, so a full ring buffer still signals new output.
    pub line_count: u64,
}

impl JobProgress {
    /// Append one compiler/tool line, dropping the oldest past the cap.
    pub(super) fn push_line(&mut self, line: String) {
        if self.lines.len() == BUILD_LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.line_count = self.line_count.wrapping_add(1);
    }
}

impl From<SetupProgress> for JobProgress {
    fn from(update: SetupProgress) -> Self {
        Self {
            step: update.step.into(),
            fraction: update.fraction,
            message: update.message,
            lines: VecDeque::new(),
            line_count: 0,
        }
    }
}

/// The popup's rows at `progress`, or where it stopped with `error`.
/// The screens read the step, fraction and message through
/// [`step_rows_at`] instead, without copying the build log.
#[cfg(test)]
pub(super) fn step_rows(
    kind: JobKind,
    progress: &JobProgress,
    error: Option<&str>,
) -> Vec<PreparingStep> {
    step_rows_at(kind, progress.step, progress.fraction, &progress.message, error)
}

/// [`step_rows`] for a step, its fraction and its message read directly
/// (the top bar's pill reads them without the build log).
pub(super) fn step_rows_at(
    kind: JobKind,
    step: JobStep,
    fraction: f32,
    message: &str,
    error: Option<&str>,
) -> Vec<PreparingStep> {
    let progress = JobProgress {
        step,
        fraction,
        message: message.to_owned(),
        lines: VecDeque::new(),
        line_count: 0,
    };
    let rows = kind.rows();
    let current = rows
        .iter()
        .position(|(_, steps)| steps.contains(&progress.step))
        .unwrap_or(0);
    rows.iter()
        .enumerate()
        .map(|(index, (label, _))| {
            let status = match (index.cmp(&current), error) {
                (std::cmp::Ordering::Less, _) => StepStatus::Done,
                (std::cmp::Ordering::Greater, _) => StepStatus::Pending,
                (_, Some(error)) => StepStatus::Failed(error.to_string()),
                (_, None) => StepStatus::Running(progress.fraction),
            };
            let detail = match status {
                StepStatus::Running(_) => detail(&progress),
                _ => String::new(),
            };
            PreparingStep { label: label.to_string(), status, detail }
        })
        .collect()
}

fn detail(progress: &JobProgress) -> String {
    let message = match progress.message.char_indices().nth(DETAIL_CHARS) {
        Some((end, _)) => format!("{}…", progress.message[..end].trim_end()),
        None => progress.message.clone(),
    };
    let percent = (progress.fraction.clamp(0.0, 1.0) * 100.0).floor() as u32;
    match (message.is_empty(), percent) {
        (_, 0) => message,
        (true, _) => format!("{percent}%"),
        (false, _) => format!("{message} · {percent}%"),
    }
}

/// Something only the player can decide.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    pub title: &'static str,
    pub text: String,
    /// What it is about, one per line.
    pub items: Vec<String>,
    pub confirm: &'static str,
}

/// What the top bar's pill needs: the step and its fraction, without the
/// build log (the pill would otherwise copy 300 lines every frame).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct JobSummary {
    pub step: JobStep,
    pub fraction: f32,
    pub message: String,
}

/// How many activity entries the journal keeps in memory.
pub(super) const ACTIVITY_ENTRIES: usize = 200;

/// What kind of line an activity entry is — its colour in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActivityKind {
    /// A step began.
    Step,
    /// Something the launcher is doing or found, under the step.
    Detail,
    /// A step finished.
    Done,
    /// The launcher asked the player something.
    Asked,
    /// The player's answer.
    Answered,
    /// Something that went wrong.
    Error,
}

/// One line of the journal: what the launcher did, and when.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Activity {
    /// Seconds since the job began.
    pub at_s: f64,
    pub kind: ActivityKind,
    pub text: String,
}

/// What a step is called in the journal.
pub(super) fn step_title(step: JobStep) -> &'static str {
    match step {
        JobStep::Account => "Checking the account",
        JobStep::Mods => "Checking the mods",
        JobStep::Engine => "Downloading Horizon",
        JobStep::GameFiles => "Downloading the Minecraft files",
        JobStep::Java => "Getting Java",
        JobStep::Resources => "Preparing the game files",
        JobStep::Native => "Building the native mods",
        JobStep::Start => "Starting the game",
    }
}

/// A message with its numbers removed, so "1 / 2 MB" and "3 / 4 MB" count
/// as the same thing: the journal notes a progress message once for each
/// thing it says, not once per byte.
fn message_shape(message: &str) -> String {
    let mut shape = String::with_capacity(message.len());
    let mut in_number = false;
    for c in message.chars() {
        if c.is_ascii_digit() {
            in_number = true;
        } else {
            if in_number {
                shape.push('#');
                in_number = false;
            }
            shape.push(c);
        }
    }
    if in_number {
        shape.push('#');
    }
    shape.trim().to_string()
}

/// The part of a job its worker and the popup share.
pub(super) struct JobLink {
    progress: Mutex<JobProgress>,
    /// The journal: everything the launcher did for this job, oldest first.
    activity: Mutex<VecDeque<Activity>>,
    /// The shape of the progress message last noted, so a changing number
    /// does not fill the journal with the same line.
    last_shape: Mutex<String>,
    /// Which step the journal last opened.
    open_step: Mutex<Option<JobStep>>,
    started: std::time::Instant,
    question: Mutex<Option<(Question, Sender<bool>)>>,
    pub cancel: AtomicBool,
    finished: AtomicBool,
    /// Counts every change to the progress or the log, so the frame loop
    /// can ask for a frame only when something really changed.
    revision: AtomicU64,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl JobLink {
    fn new() -> Self {
        Self {
            progress: Mutex::new(JobProgress {
                step: JobStep::Account,
                fraction: 0.0,
                message: String::new(),
                lines: VecDeque::new(),
                line_count: 0,
            }),
            activity: Mutex::default(),
            last_shape: Mutex::new(String::new()),
            open_step: Mutex::new(None),
            started: std::time::Instant::now(),
            question: Mutex::default(),
            cancel: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            revision: AtomicU64::new(0),
        }
    }

    fn touched(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// How many changes the progress and the log have had.
    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Step status updates keep the build lines already collected. A
    /// progress message saying something new (a new thing, not a new
    /// number) is noted in the journal.
    pub(super) fn report(&self, progress: JobProgress) {
        let shape = message_shape(&progress.message);
        let fresh = !shape.is_empty() && {
            let mut last = locked(&self.last_shape);
            let fresh = *last != shape;
            if fresh {
                *last = shape;
            }
            fresh
        };
        {
            let mut current = locked(&self.progress);
            current.step = progress.step;
            current.fraction = progress.fraction;
            current.message = progress.message;
        }
        if fresh {
            let message = locked(&self.progress).message.trim().to_string();
            self.note(message, ActivityKind::Detail);
        }
        self.touched();
    }

    /// Begin a step: the journal closes the step that was open and opens
    /// this one.
    pub(super) fn enter(&self, step: JobStep) {
        {
            let mut open = locked(&self.open_step);
            if let Some(previous) = *open {
                self.note(format!("Finished: {}", step_title(previous)), ActivityKind::Done);
            }
            *open = Some(step);
        }
        self.note(step_title(step).to_string(), ActivityKind::Step);
        locked(&self.last_shape).clear();
        self.report(JobProgress {
            step,
            fraction: 0.0,
            message: String::new(),
            lines: VecDeque::new(),
            line_count: 0,
        });
    }

    /// Write one line to the journal.
    pub(super) fn note(&self, text: String, kind: ActivityKind) {
        let at_s = self.started.elapsed().as_secs_f64();
        let mut activity = locked(&self.activity);
        if activity.len() >= ACTIVITY_ENTRIES {
            activity.pop_front();
        }
        activity.push_back(Activity { at_s, kind, text });
        self.touched();
    }

    /// The journal, oldest first.
    pub(super) fn activity(&self) -> Vec<Activity> {
        locked(&self.activity).iter().cloned().collect()
    }

    /// Keep one live build output line (from the builder's stdout or stderr).
    pub(super) fn push_line(&self, line: &str) {
        locked(&self.progress).push_line(line.trim().to_string());
        self.touched();
    }

    pub(super) fn progress(&self) -> JobProgress {
        locked(&self.progress).clone()
    }

    /// The step and its fraction for the pill: no build log is copied.
    pub(super) fn summary(&self) -> JobSummary {
        let current = locked(&self.progress);
        JobSummary { step: current.step, fraction: current.fraction, message: current.message.clone() }
    }

    /// Ask the player and wait. A cancelled job counts as "no". Both the
    /// question and the answer are journaled.
    pub(super) fn ask(&self, question: Question) -> bool {
        let (reply, answer) = mpsc::channel();
        let asked = format!("Asked: {} — {}", question.title, question.text.trim());
        self.note(asked, ActivityKind::Asked);
        *locked(&self.question) = Some((question, reply));
        let agreed = loop {
            if self.is_cancelled() {
                break false;
            }
            match answer.recv_timeout(ANSWER_POLL) {
                Ok(agreed) => break agreed,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        locked(&self.question).take();
        self.note(
            if agreed { "You answered yes".to_string() } else { "You answered no".to_string() },
            ActivityKind::Answered,
        );
        agreed
    }

    pub(super) fn question(&self) -> Option<Question> {
        locked(&self.question).as_ref().map(|(question, _)| question.clone())
    }

    /// Answer `shown`; a question that came up since stays open.
    pub(super) fn answer(&self, shown: &Question, agreed: bool) {
        let mut question = locked(&self.question);
        if question.as_ref().is_some_and(|(open, _)| open == shown) {
            if let Some((_, reply)) = question.take() {
                let _ = reply.send(agreed);
            }
        }
    }

    pub(super) fn cancel(&self) {
        if !self.is_cancelled() {
            self.note("Cancelled — stopping what the launcher was doing".to_string(), ActivityKind::Error);
        }
        self.cancel.store(true, Ordering::Release);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub(super) fn set_finished(&self) {
        self.finished.store(true, Ordering::Release);
    }

    pub(super) fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

/// Where the job's popup is.
///
/// "Continue in background" does not just hide the popup: it *sinks* into
/// the top bar's pill. The popup stays mounted both ways and travels itself,
/// seen through a window that is the pill at one end and the popup at the
/// other (see `travelling_menu`): it shrinks into the pill carrying its
/// content, and a click on the pill grows it back out on the bouncy spring
/// — one motion each way, with no late mount and no second entrance. The
/// popup is mounted while it sinks and while it rises as well as while
/// [`JobPhase::Open`]; only in the pill is it gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobPhase {
    Open,
    /// Leaving for the pill.
    Sinking,
    /// In the pill; the job keeps running.
    Background,
    /// Coming back from the pill.
    Rising,
}

/// The job as the popup shows it. Closing the popup sinks a running job
/// into the top bar's pill.
pub(super) struct RustJob {
    pub kind: JobKind,
    pub rel: String,
    pub name: String,
    pub link: Arc<JobLink>,
    pub phase: JobPhase,
    /// How far the current phase's travel is: 0 at the dialog's bounds,
    /// 1 at the pill's (for `Sinking`), and the other way for `Rising`.
    pub phase_t: M3Motion,
    pub running: bool,
    pub error: Option<String>,
    /// The player was told, in Java mode, that a question waits.
    pub told: bool,
    /// Whether the Build Status panel is asked for beside the Status Menu.
    pub show_build: bool,
    /// The Build Status panel's travel: 0 in the Show build button, 1 at
    /// its place beside the Status Menu, on the bouncy spring — the panel
    /// grows out of the button and shrinks back into it instead of
    /// appearing, and lands past its resting place before it springs back
    /// (the bounce). Its target follows [`build_panel_target`].
    pub build_panel: M3Motion,
    /// The fullscreen build log's travel: 0 in the button that shows it (the
    /// panel's Fullscreen, or the failed menu's Show log), 1 filling the
    /// window, on the bouncy spring — the log grows out of the button and
    /// shrinks back into it. Unlike the panel's, its target is the player's
    /// alone: nothing else moves it.
    pub log_full: M3Motion,
    /// The link's revision at the last frame: a new one means something
    /// changed and a frame is worth asking for.
    pub seen_revision: u64,
}

impl RustJob {
    pub(super) fn new(kind: JobKind, rel: &str, name: &str, now_ms: f64) -> Self {
        Self {
            kind,
            rel: rel.into(),
            name: name.into(),
            link: Arc::new(JobLink::new()),
            phase: JobPhase::Open,
            phase_t: M3Motion::spatial(0.0, now_ms),
            running: true,
            error: None,
            told: false,
            show_build: false,
            build_panel: M3Motion::bouncy(0.0, now_ms),
            log_full: M3Motion::bouncy(0.0, now_ms),
            seen_revision: 0,
        }
    }

    /// The popup is mounted: open, and on its way to or from the pill — it
    /// travels itself both ways, so it is never swapped for a stand-in.
    pub(super) fn dialog_shown(&self) -> bool {
        matches!(self.phase, JobPhase::Open | JobPhase::Sinking | JobPhase::Rising)
    }

    /// Start the travel to the pill (`to_pill`) or back (`to_dialog`).
    pub(super) fn travel(&mut self, to_pill: bool, now_ms: f64) {
        self.phase = if to_pill { JobPhase::Sinking } else { JobPhase::Rising };
        // The spring starts where the popup is: at its own bounds when
        // sinking, at the pill's when rising. The sink is the smooth
        // spatial spring; the rise is the bouncy one, so the window that
        // carries the popup grows a touch past it and springs back.
        let start = if to_pill { 0.0 } else { 1.0 };
        self.phase_t = if to_pill {
            M3Motion::spatial(start, now_ms)
        } else {
            M3Motion::bouncy(start, now_ms)
        };
        if to_pill {
            // The sink starts at once (`M3Motion::depart`); the rise is an
            // entrance and leaves rest as one.
            self.phase_t.depart(1.0, now_ms);
        } else {
            self.phase_t.set_target(0.0, now_ms);
        }
    }

    /// Advance the phase by its travel. `true` when the popup's phase
    /// changes with it (the caller re-renders).
    pub(super) fn settle(&mut self, now_ms: f64) -> bool {
        let _ = self.phase_t.sample(now_ms);
        match self.phase {
            // Landed in the pill.
            JobPhase::Sinking if self.phase_t.is_settled() => {
                self.phase = JobPhase::Background;
                true
            }
            // Fully risen: the revealing window is the popup's own bounds.
            JobPhase::Rising if self.phase_t.is_settled() => {
                self.phase = JobPhase::Open;
                true
            }
            _ => false,
        }
    }

    /// This job has a native/Horizon build step whose output can be shown.
    pub(super) fn involves_build(&self) -> bool {
        self.kind == JobKind::Play || self.link.summary().step == JobStep::Native
    }
}

/// What an error says when the builder is what failed. The launcher wraps
/// the builder's last words in its own message, so the text is what tells
/// a failed build from a download that stopped.
const BUILD_ERROR_WORDS: [&str; 5] = ["cargo", "rustc", "error[", "error:", "build failed"];

/// Whether the job stopped because its build did: it failed while the
/// native step ran, or — for a job that builds — its error names the
/// builder. A download or a Java manager that failed says something else,
/// and keeps the step's own telling of it.
pub(super) fn build_failed(job: &RustJob) -> bool {
    let Some(error) = job.error.as_deref().filter(|_| !job.running) else {
        return false;
    };
    if job.link.summary().step == JobStep::Native {
        return true;
    }
    job.involves_build() && names_build(error)
}

/// The builder's lines that matter: what it complained about, and where.
pub(super) fn compiler_line(line: &str) -> bool {
    line.contains("error") || line.contains("warning:") || line.contains("-->") || line.contains('^')
}

fn names_build(error: &str) -> bool {
    let lower = error.to_lowercase();
    BUILD_ERROR_WORDS.iter().any(|word| lower.contains(word))
}

/// Where the Build Status panel's spring is headed: at its place beside the
/// Status Menu only while the player asked for it *and* the menu is at
/// rest. So a menu that sinks into the pill with the panel open takes the
/// panel with it — the panel travels back into its button at the same time
/// — and a menu that rises with the panel still asked for grows the panel
/// out of its button only once it has landed: never out of a button that is
/// itself still on its way up.
pub(super) fn build_panel_target(show_build: bool, phase: JobPhase) -> f32 {
    if show_build && phase == JobPhase::Open {
        1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_failed, build_panel_target, compiler_line, step_rows, JobKind, JobLink, JobPhase,
        JobProgress, JobStep, Question, RustJob, BUILD_LOG_LINES,
    };
    use crate::javaclient::preparing::StepStatus;
    use std::sync::Arc;
    use std::time::Duration;

    fn at(step: JobStep, fraction: f32, message: &str) -> JobProgress {
        JobProgress {
            step,
            fraction,
            message: message.into(),
            lines: Default::default(),
            line_count: 0,
        }
    }

    /// Step the clock 16 ms at a time until the job's travel settles.
    fn land(job: &mut RustJob, now: &mut f64, never: &str) {
        for _ in 0..2_000 {
            *now += 16.0;
            if job.settle(*now) {
                return;
            }
        }
        panic!("{never}");
    }

    fn question(title: &'static str) -> Question {
        Question { title, text: String::new(), items: Vec::new(), confirm: "Yes" }
    }

    #[test]
    fn the_rows_follow_the_step() {
        let rows = step_rows(JobKind::Prepare, &at(JobStep::GameFiles, 0.42, "Libraries"), None);

        assert_eq!(rows[1].status, StepStatus::Done);
        assert_eq!(rows[2].status, StepStatus::Running(0.42));
        assert_eq!(rows[2].detail, "Libraries · 42%");
        assert_eq!(rows[3].status, StepStatus::Pending);
        assert_eq!(rows[3].detail, "");
    }

    #[test]
    fn every_step_of_a_kind_has_its_row() {
        use JobStep::*;
        for (kind, steps, last) in [
            (JobKind::Prepare, vec![Account, Engine, GameFiles, Java, Resources], 4),
            (JobKind::Play, vec![Account, Mods, Engine, Java, Resources, Native, Start], 4),
        ] {
            let running: Vec<usize> = steps
                .iter()
                .map(|step| {
                    step_rows(kind, &at(*step, 0.0, ""), None)
                        .iter()
                        .position(|row| matches!(row.status, StepStatus::Running(_)))
                        .unwrap()
                })
                .collect();
            assert!(running.windows(2).all(|pair| pair[0] <= pair[1]), "{running:?}");
            assert_eq!(running.last(), Some(&last));
        }
    }

    #[test]
    fn an_error_stops_the_running_row_without_its_numbers() {
        let rows = step_rows(JobKind::Play, &at(JobStep::Engine, 0.5, "1 / 2 MB"), Some("offline"));

        assert_eq!(rows[2].status, StepStatus::Failed("offline".into()));
        assert_eq!(rows[2].detail, "");
    }

    #[test]
    fn a_long_message_is_cut_between_letters() {
        let rows = step_rows(JobKind::Play, &at(JobStep::Native, 0.0, &"é".repeat(90)), None);

        assert_eq!(rows[3].detail, format!("{}…", "é".repeat(44)));
    }

    fn ask_in_background(link: &Arc<JobLink>, title: &'static str) -> std::thread::JoinHandle<bool> {
        let worker = link.clone();
        let asked = std::thread::spawn(move || worker.ask(question(title)));
        while link.question().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        asked
    }

    #[test]
    fn only_the_shown_question_is_answered() {
        let link = Arc::new(JobLink::new());
        let asked = ask_in_background(&link, "new");

        link.answer(&question("old"), true);
        assert!(link.question().is_some());
        link.answer(&question("new"), true);

        assert!(asked.join().unwrap());
        assert!(link.question().is_none());
    }

    #[test]
    fn a_cancelled_job_does_not_agree() {
        let link = Arc::new(JobLink::new());
        let asked = ask_in_background(&link, "sure?");

        link.cancel();

        assert!(!asked.join().unwrap());
        assert!(link.question().is_none());
    }

    /// The popup's travel: closing a running job sinks it into the top
    /// bar's pill — the popup itself travels, mounted all the way and
    /// carrying its content — and a click on the pill raises it, mounted
    /// from the first frame on a bouncy spring that overshoots.
    #[test]
    fn a_closed_popup_sinks_into_the_pill_and_a_click_raises_it() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        assert!(job.dialog_shown());

        job.travel(true, 0.0);
        assert_eq!(job.phase, JobPhase::Sinking);
        assert!(job.dialog_shown(), "the popup itself sinks: it stays mounted while it travels");
        let mid = job.phase_t.sample(60.0);
        assert!(mid > 0.0 && mid < 1.0, "mid-flight the popup is between the two: {mid}");
        let mut now = 0.0;
        land(&mut job, &mut now, "the sink never landed");
        assert_eq!(job.phase, JobPhase::Background);
        assert!(!job.dialog_shown(), "in the pill the popup is gone: the pill shows the job");
        assert!(job.running, "the job itself runs on in the pill");

        job.travel(false, now);
        assert_eq!(job.phase, JobPhase::Rising);
        assert!(job.dialog_shown(), "the popup is mounted from the first frame of the rise");
        // The rise overshoots: the spring travels past its rest (below 0)
        // before it settles, which is the bounce.
        let mut lowest = 1.0f32;
        for _ in 0..40 {
            now += 16.0;
            lowest = lowest.min(job.phase_t.sample(now));
        }
        assert!(lowest < -0.01, "the rise bounces past its rest: {lowest}");
        land(&mut job, &mut now, "the rise never came home");
        assert_eq!(job.phase, JobPhase::Open);
        assert!(job.dialog_shown());
    }

    /// The Build Status panel's target is 1 only beside a menu at rest:
    /// asked for or not, a menu that is on its way to or from the pill (or
    /// in it) keeps the panel in its button.
    #[test]
    fn the_build_panel_opens_only_beside_a_menu_at_rest() {
        let every = [JobPhase::Open, JobPhase::Sinking, JobPhase::Background, JobPhase::Rising];

        assert_eq!(build_panel_target(true, JobPhase::Open), 1.0);
        for phase in every {
            assert_eq!(build_panel_target(false, phase), 0.0, "not asked for: {phase:?}");
            if phase != JobPhase::Open {
                assert_eq!(build_panel_target(true, phase), 0.0, "asked for, but the menu is not at rest: {phase:?}");
            }
        }
    }

    /// The panel follows the rule through a whole round trip on its
    /// spring. Open beside the menu, it is back in its button by the time
    /// the menu has landed in the pill; it stays there all through the rise;
    /// and it comes out again only once the menu is home.
    #[test]
    fn the_build_panel_sinks_with_the_menu_and_comes_out_once_it_has_landed() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        job.show_build = true;
        let mut now = 0.0;
        let step = |job: &mut RustJob, now: &mut f64, ms: usize| {
            for _ in 0..ms {
                *now += 16.0;
                job.build_panel.set_target(build_panel_target(job.show_build, job.phase), *now);
                let _ = job.build_panel.sample(*now);
                job.settle(*now);
            }
        };
        step(&mut job, &mut now, 60);
        assert!(job.build_panel.value > 0.99, "open beside the menu at rest: {}", job.build_panel.value);

        // The menu sinks with the panel open: both travel at once.
        job.travel(true, now);
        step(&mut job, &mut now, 4);
        let sinking = job.build_panel.value;
        assert!(sinking < 0.99 && sinking > 0.0, "the panel is on its way in while the menu sinks: {sinking}");
        step(&mut job, &mut now, 60);
        assert_eq!(job.phase, JobPhase::Background);
        assert!(job.build_panel.value.abs() < 0.01, "back in its button: {}", job.build_panel.value);

        // All through the rise the panel stays in its button, though asked for.
        job.travel(false, now);
        step(&mut job, &mut now, 8);
        assert_eq!(job.phase, JobPhase::Rising, "still rising after eight frames");
        assert!(job.build_panel.value.abs() < 0.01, "the panel waits for the menu to land: {}", job.build_panel.value);
        step(&mut job, &mut now, 60);
        assert_eq!(job.phase, JobPhase::Open);
        assert!(job.build_panel.value > 0.99, "then it grows out of its button: {}", job.build_panel.value);
    }

    /// The Build Status panel bounces: shown, its reveal travels past its
    /// resting value and settles back on it; hidden, it dips below zero
    /// on the way and rests at zero.
    #[test]
    fn the_build_panel_bounces_as_it_shows_and_hides() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        job.build_panel.set_target(1.0, 0.0);
        let mut peak = 0.0f32;
        for step in 1..=60 {
            peak = peak.max(job.build_panel.sample(step as f64 * 16.0));
        }
        assert!(peak > 1.02, "the panel overshoots its resting width: {peak}");
        assert!((job.build_panel.value - 1.0).abs() < 0.01, "it rests shown: {}", job.build_panel.value);

        job.build_panel.set_target(0.0, 1_000.0);
        let mut low = 1.0f32;
        for step in 1..=60 {
            low = low.min(job.build_panel.sample(1_000.0 + step as f64 * 16.0));
        }
        assert!(low < -0.005, "the panel tucks a touch past closed on its way out: {low}");
        assert!(job.build_panel.value.abs() < 0.01, "it rests hidden: {}", job.build_panel.value);
    }

    /// A job that stopped on its native step failed at the build, whatever
    /// the words; the compiler's lines are what the popup shows.
    #[test]
    fn a_native_step_error_is_a_failed_build() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        job.link.enter(JobStep::Native);
        job.link.push_line("error[E0432]: unresolved import `crate::foo`");
        job.running = false;
        job.error = Some("The native build stopped (exit code 101)".into());
        assert!(build_failed(&job));
        assert!(compiler_line("error[E0432]: unresolved import `crate::foo`"));
        assert!(compiler_line("  --> src/lib.rs:12:5"));
        // Not asserted: a snippet's source line (`   |     use crate::foo;`)
        // is not kept — it has none of error, warning:, --> or ^, which is
        // the rule the failed menu filters by. This test used to assert it
        // was kept; that was never true (the test had not been run).
    }

    /// A job that does not build, or one that failed before it got to the
    /// build, is not a failed build: the step says what went wrong.
    #[test]
    fn a_download_error_is_not_a_failed_build() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        job.link.enter(JobStep::Engine);
        job.running = false;
        job.error = Some("Could not download Horizon: connection reset".into());
        assert!(!build_failed(&job));

        let mut prepare = RustJob::new(JobKind::Prepare, "pack", "Pack", 0.0);
        prepare.link.enter(JobStep::Java);
        prepare.running = false;
        prepare.error = Some("No Java 21 runtime was found".into());
        assert!(!build_failed(&prepare));
    }

    /// A Java manager's failure is not the builder's, though a Play job
    /// builds; a still-running job has not failed at all.
    #[test]
    fn a_java_manager_failure_is_not_a_failed_build() {
        let mut job = RustJob::new(JobKind::Play, "pack", "Pack", 0.0);
        job.link.enter(JobStep::Java);
        job.running = false;
        job.error = Some("The Java manager could not install Java 21".into());
        assert!(!build_failed(&job));

        job.error = Some("rustc exited with a signal".into());
        assert!(build_failed(&job), "an error that names the builder is the build's");
        job.running = true;
        assert!(!build_failed(&job));
        assert!(!compiler_line("   Compiling horizon v1.0.0"));
    }

    /// The journal says what the launcher did: each step as it opens and
    /// closes, each new progress message once (a changing number is not a
    /// new message), questions and their answers, and a cancellation.
    #[test]
    fn the_journal_records_the_steps_the_messages_and_the_answers() {
        use super::{ActivityKind, step_title};
        let link = Arc::new(JobLink::new());
        link.enter(JobStep::Account);
        link.note("Signed in as Alex".into(), ActivityKind::Detail);
        link.enter(JobStep::Engine);
        link.report(at(JobStep::Engine, 0.1, "Downloading 1 / 9 MB"));
        link.report(at(JobStep::Engine, 0.5, "Downloading 5 / 9 MB"));
        link.report(at(JobStep::Engine, 0.5, "Unpacking Horizon"));
        link.enter(JobStep::GameFiles);

        let journal = link.activity();
        let texts: Vec<&str> = journal.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Checking the account",
                "Signed in as Alex",
                "Finished: Checking the account",
                "Downloading Horizon",
                "Downloading 1 / 9 MB",
                "Unpacking Horizon",
                "Finished: Downloading Horizon",
                "Downloading the Minecraft files",
            ]
        );
        assert!(journal.windows(2).all(|pair| pair[0].at_s <= pair[1].at_s));
        assert_eq!(journal[0].kind, ActivityKind::Step);
        assert_eq!(journal[2].kind, ActivityKind::Done);
        assert_eq!(step_title(JobStep::Native), "Building the native mods");

        // A question, its answer, and a cancellation.
        let asked = ask_in_background(&link, "Build them in?");
        link.answer(&question("Build them in?"), true);
        assert!(asked.join().unwrap());
        let journal = link.activity();
        assert_eq!(journal.last().unwrap().text, "You answered yes");
        assert!(journal.iter().any(|entry| {
            entry.kind == ActivityKind::Asked && entry.text.starts_with("Asked: Build them in?")
        }));
        link.cancel();
        assert!(link.activity().last().unwrap().text.starts_with("Cancelled"));
        // Cancelling again does not say it twice.
        link.cancel();
        assert_eq!(
            link.activity().iter().filter(|entry| entry.text.starts_with("Cancelled")).count(),
            1
        );
    }

    /// Numbers apart, a message that says the same thing is noted once.
    #[test]
    fn a_message_is_journaled_once_per_thing_it_says() {
        use super::{message_shape, ActivityKind};
        assert_eq!(message_shape("Downloading 1 / 9 MB"), "Downloading # / # MB");
        assert_eq!(message_shape("42%"), "#%");
        assert_eq!(message_shape("Java 21 is ready"), "Java # is ready");
        assert_eq!(message_shape(""), "");
        let link = JobLink::new();
        link.enter(JobStep::Java);
        for percent in 0..10 {
            link.report(at(JobStep::Java, percent as f32 / 10.0, &format!("Downloading Java {percent}0%")));
        }
        let journal = link.activity();
        assert_eq!(journal.iter().filter(|e| e.kind == ActivityKind::Detail).count(), 1, "one line for ten percentages");
    }

    #[test]
    fn build_lines_are_capped_to_a_small_ring_buffer() {
        let mut progress = at(JobStep::Native, 0.0, "");
        for i in 0..BUILD_LOG_LINES + 5 {
            progress.push_line(format!("line {i}"));
        }
        assert_eq!(progress.lines.len(), BUILD_LOG_LINES);
        assert_eq!(progress.lines.front().map(String::as_str), Some("line 5"));
        assert_eq!(progress.lines.back().map(String::as_str), Some("line 304"));
        assert_eq!(progress.line_count, (BUILD_LOG_LINES + 5) as u64);
    }

    #[test]
    fn step_updates_keep_the_build_lines() {
        let link = JobLink::new();
        link.push_line("  Compiling horizon v1.0.0  ");
        link.report(at(JobStep::Native, 0.5, "Compiling"));
        link.enter(JobStep::Start);

        let progress = link.progress();
        assert_eq!(progress.step, JobStep::Start);
        assert_eq!(progress.lines, ["Compiling horizon v1.0.0"]);
        assert_eq!(progress.line_count, 1);
    }
}
