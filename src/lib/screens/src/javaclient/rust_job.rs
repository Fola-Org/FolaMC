//! What the launcher does for a Rust instance before it can be played, and
//! what its popup shows: the steps, the question that waits for an answer and
//! the cancel switch. The work itself is in `rust_play`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::preparing::{PreparingStep, StepStatus};
use crate::launcher::rust::play::{SetupProgress, SetupStep};

const ANSWER_POLL: Duration = Duration::from_millis(100);
/// Longer messages do not fit beside a step's name.
const DETAIL_CHARS: usize = 44;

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
}

impl From<SetupProgress> for JobProgress {
    fn from(update: SetupProgress) -> Self {
        Self {
            step: update.step.into(),
            fraction: update.fraction,
            message: update.message,
        }
    }
}

/// The popup's rows at `progress`, or where it stopped with `error`.
pub(super) fn step_rows(
    kind: JobKind,
    progress: &JobProgress,
    error: Option<&str>,
) -> Vec<PreparingStep> {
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
                StepStatus::Running(_) => detail(progress),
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

/// The part of a job its worker and the popup share.
pub(super) struct JobLink {
    progress: Mutex<JobProgress>,
    question: Mutex<Option<(Question, Sender<bool>)>>,
    pub cancel: AtomicBool,
    finished: AtomicBool,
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
            }),
            question: Mutex::default(),
            cancel: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        }
    }

    pub(super) fn report(&self, progress: JobProgress) {
        *locked(&self.progress) = progress;
    }

    pub(super) fn enter(&self, step: JobStep) {
        self.report(JobProgress { step, fraction: 0.0, message: String::new() });
    }

    pub(super) fn progress(&self) -> JobProgress {
        locked(&self.progress).clone()
    }

    /// Ask the player and wait. A cancelled job counts as "no".
    pub(super) fn ask(&self, question: Question) -> bool {
        let (reply, answer) = mpsc::channel();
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

/// The job as the popup shows it. Closing the popup hides a running job.
pub(super) struct RustJob {
    pub kind: JobKind,
    pub rel: String,
    pub name: String,
    pub link: Arc<JobLink>,
    pub open: bool,
    pub running: bool,
    pub error: Option<String>,
    /// The player was told, in Java mode, that a question waits.
    pub told: bool,
}

impl RustJob {
    pub(super) fn new(kind: JobKind, rel: &str, name: &str) -> Self {
        Self {
            kind,
            rel: rel.into(),
            name: name.into(),
            link: Arc::new(JobLink::new()),
            open: true,
            running: true,
            error: None,
            told: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{step_rows, JobKind, JobLink, JobProgress, JobStep, Question};
    use crate::javaclient::preparing::StepStatus;
    use std::sync::Arc;
    use std::time::Duration;

    fn at(step: JobStep, fraction: f32, message: &str) -> JobProgress {
        JobProgress { step, fraction, message: message.into() }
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
}
