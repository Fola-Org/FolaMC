//! A running Rust game: its output on the way to the Console tab, and what
//! the player is told when it ends.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::launch::{push_capped, ConsoleLines};
use crate::launcher::rust::launch::{sign_in_warning, HorizonExit};

/// How long the end waits for the last lines the game wrote.
const LAST_LINES_WAIT: Duration = Duration::from_secs(2);
const KEPT_ERRORS: usize = 200;
const HIDDEN: &str = "<hidden>";

#[derive(Default)]
pub(super) struct RustGame {
    errors: Mutex<VecDeque<String>>,
    errors_done: AtomicBool,
    stopped: AtomicBool,
    ended: Mutex<Option<Instant>>,
    warning: Mutex<Option<String>>,
}

impl RustGame {
    /// Stream the game's output to `lines`, with `token` blacked out.
    pub(super) fn follow(
        self: &Arc<Self>,
        out: Option<impl Read + Send + 'static>,
        err: Option<impl Read + Send + 'static>,
        token: &str,
        lines: &Arc<Mutex<ConsoleLines>>,
    ) {
        if let Some(out) = out {
            let (lines, token) = (lines.clone(), token.to_string());
            std::thread::spawn(move || {
                each_line(out, &token, |line| push_capped(&lines, line));
            });
        }
        let Some(err) = err else {
            self.errors_done.store(true, Ordering::Release);
            return;
        };
        let (game, lines, token) = (self.clone(), lines.clone(), token.to_string());
        std::thread::spawn(move || {
            each_line(err, &token, |line| game.error_line(line, &lines));
            game.errors_done.store(true, Ordering::Release);
        });
    }

    fn error_line(&self, line: String, lines: &Arc<Mutex<ConsoleLines>>) {
        if let Ok(mut errors) = self.errors.lock() {
            if errors.len() == KEPT_ERRORS {
                errors.pop_front();
            }
            errors.push_back(line.clone());
        }
        let warning = sign_in_warning(&line);
        push_capped(lines, line);
        if let Some(warning) = warning {
            push_capped(lines, format!("[FolaMC] {warning}"));
            if let Ok(mut open) = self.warning.lock() {
                *open = Some(warning);
            }
        }
    }

    /// The sign-in warning, once.
    pub(super) fn take_warning(&self) -> Option<String> {
        self.warning.lock().ok()?.take()
    }

    /// The player pressed Stop: the end is no crash.
    pub(super) fn set_stopped(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// Is everything the game wrote before it ended here, or overdue?
    pub(super) fn has_last_lines(&self) -> bool {
        if self.errors_done.load(Ordering::Acquire) {
            return true;
        }
        let Ok(mut ended) = self.ended.lock() else {
            return true;
        };
        ended.get_or_insert_with(Instant::now).elapsed() > LAST_LINES_WAIT
    }

    /// What to tell the player about the end; `None` when they ended it.
    pub(super) fn exit_message(&self, code: Option<i32>) -> Option<String> {
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        let errors: Vec<String> = self.errors.lock().ok()?.iter().cloned().collect();
        HorizonExit::new(code, &errors).message()
    }
}

fn each_line(stream: impl Read, token: &str, mut on_line: impl FnMut(String)) {
    let mut reader = BufReader::new(stream);
    let mut bytes = Vec::new();
    while matches!(reader.read_until(b'\n', &mut bytes), Ok(read) if read > 0) {
        let line = String::from_utf8_lossy(&bytes);
        let line = line.trim_end_matches(['\r', '\n']);
        if !line.trim().is_empty() {
            on_line(without_token(line, token));
        }
        bytes.clear();
    }
}

fn without_token(line: &str, token: &str) -> String {
    if token.is_empty() {
        return line.to_string();
    }
    line.replace(token, HIDDEN)
}

#[cfg(test)]
mod tests {
    use super::{ConsoleLines, RustGame};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    fn run(out: &[u8], err: &[u8]) -> (Arc<RustGame>, Vec<String>) {
        let game = Arc::new(RustGame::default());
        let lines = Arc::new(Mutex::new(ConsoleLines::default()));
        let streams = (Cursor::new(out.to_vec()), Cursor::new(err.to_vec()));
        game.follow(Some(streams.0), Some(streams.1), "secret-token", &lines);
        // Both readers drop their handle on the lines when they are through.
        while Arc::strong_count(&lines) > 1 {
            std::thread::yield_now();
        }
        assert!(game.has_last_lines());
        let lines = lines.lock().unwrap().snapshot(usize::MAX);
        (game, lines)
    }

    #[test]
    fn the_token_reaches_neither_the_console_nor_the_exit_message() {
        let (game, lines) = run(
            b"token=secret-token.\n",
            b"Horizon: --x: secret-token is odd\n",
        );

        assert!(lines.contains(&"token=<hidden>.".to_string()), "{lines:?}");
        assert!(!lines.iter().any(|line| line.contains("secret")));
        let message = game.exit_message(Some(2)).unwrap();
        assert!(message.contains("<hidden> is odd"), "{message}");
    }

    #[test]
    fn broken_letters_do_not_end_the_console() {
        let (_, lines) = run(b"one\r\n\xff\xfe\n\nthree", b"");

        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0].as_str(), lines[2].as_str()), ("one", "three"));
    }

    #[test]
    fn a_failed_sign_in_is_told_once() {
        let (game, lines) = run(b"", b"Horizon: not signed in: expired\n");

        assert_eq!(lines.len(), 2);
        assert!(game.take_warning().unwrap().contains("expired"));
        assert_eq!(game.take_warning(), None);
    }

    #[test]
    fn a_crash_is_told_but_not_a_stop() {
        let (game, _) = run(b"", b"Horizon: crash report saved to /x/crash.txt\n");

        assert!(game.exit_message(Some(1)).unwrap().contains("crash.txt"));
        assert_eq!(game.exit_message(Some(0)), None);
        game.set_stopped();
        assert_eq!(game.exit_message(Some(1)), None);
    }
}
