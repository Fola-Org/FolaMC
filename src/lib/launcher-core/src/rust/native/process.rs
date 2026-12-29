//! Running the builder: its output line by line, and ending it with
//! everything it started.

use super::ansi;
use super::NativeError;
use anyhow::Context;
use std::io::{BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);
/// How long output is read after the builder ended, should something it
/// started keep the pipes open.
const LAST_OUTPUT: Duration = Duration::from_secs(2);
const MAX_ERROR_LINES: usize = 200;
/// Only in the error that asks about worlds, whatever its language.
const WORLDS_FLAG: &str = "--back-up-worlds";

/// Killed whole when dropped early.
struct Running {
    child: super::pty::Started,
    ended: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.ended {
            kill_tree(self.child.id());
            let _ = self.child.kill();
            // Reap it, but never wait on a process that refuses to end.
            for _ in 0..50 {
                if self.child.try_wait().ok().flatten().is_some() {
                    break;
                }
                std::thread::sleep(POLL);
            }
        }
    }
}

/// One line of the builder's output, as the UI reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    pub text: String,
    /// The line was written over the one before it (see `ansi`): the same
    /// message, further along.
    pub replaces_last: bool,
}

pub(super) fn run(
    mut command: Command,
    cancel: &AtomicBool,
    on_output: &mut dyn FnMut(Output),
) -> Result<(), NativeError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(NativeError::Cancelled);
    }
    // The builder runs on a terminal when one can be made (it shows live
    // progress only there), and on plain pipes otherwise.
    let (child, reader, close_terminal): (
        super::pty::Started,
        Option<Box<dyn Read + Send>>,
        Box<dyn FnOnce() + Send>,
    ) = match super::pty::spawn(&mut command) {
        Some((child, terminal)) => (child, Some(terminal.reader), terminal.close),
        None => {
            command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            hide_console(&mut command);
            let child = command.spawn().context("Could not start the native mod builder")?;
            (super::pty::Started::Child(child), None, Box::new(|| {}))
        }
    };
    let mut running = Running { child, ended: false };
    let (sender, lines) = channel();
    match reader {
        // The terminal carries stdout and stderr as one stream.
        Some(reader) => read_lines(reader, sender),
        None => {
            if let Some(out) = running.child.stdout() {
                read_lines(Box::new(out), sender.clone());
            }
            if let Some(err) = running.child.stderr() {
                read_lines(Box::new(err), sender);
            }
        }
    }

    let mut error = Vec::new();
    let mut status = None;
    let mut until = None;
    loop {
        match lines.recv_timeout(POLL) {
            Ok(line) => {
                keep_error(&mut error, &line.text);
                on_output(Output { text: line.text, replaces_last: line.replaces_last });
            }
            Err(RecvTimeoutError::Disconnected) if status.is_some() => break,
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(POLL),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if status.is_none() {
            if cancel.load(Ordering::Relaxed) {
                return Err(NativeError::Cancelled);
            }
            status = running.child.try_wait().context("Lost the native mod builder")?;
            running.ended = status.is_some();
            until = status.map(|_| Instant::now() + LAST_OUTPUT);
        }
        if until.is_some_and(|until| Instant::now() > until) {
            break;
        }
    }
    // The terminal ends once the builder's output was read: its last
    // writes come with the closing.
    close_terminal();
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(failure(&error, &status.to_string())),
        None => Err(NativeError::Failed("The native mod builder was lost".into())),
    }
}

/// One stream of the builder's output as clean lines (escape sequences
/// removed, redrawn lines marked), each on its own thread.
fn read_lines(reader: Box<dyn Read + Send>, lines: Sender<ansi::CleanLine>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut cleaner = ansi::LineCleaner::new();
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let mut whole = Vec::new();
                    cleaner.push(&chunk[..read], &mut |line| whole.push(line));
                    for line in whole {
                        if lines.send(line).is_err() {
                            return;
                        }
                    }
                }
            }
        }
        let mut rest = Vec::new();
        cleaner.finish(&mut |line| rest.push(line));
        for line in rest {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
}

/// The builder ends with `error: ` and its reason, often over several lines.
fn keep_error(error: &mut Vec<String>, line: &str) {
    if let Some(reason) = line.strip_prefix("error: ") {
        *error = vec![reason.to_owned()];
    } else if !error.is_empty() && error.len() < MAX_ERROR_LINES {
        error.push(line.to_owned());
    }
}

fn failure(error: &[String], status: &str) -> NativeError {
    if error.is_empty() {
        return NativeError::Failed(format!("The native mod builder stopped ({status})"));
    }
    if !error.iter().any(|line| line.contains(WORLDS_FLAG)) {
        return NativeError::Failed(error.join("\n"));
    }
    let said: Vec<_> = error.iter().filter(|line| !line.contains(WORLDS_FLAG)).cloned().collect();
    NativeError::WorldsAtStake(said.join("\n"))
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

#[cfg(windows)]
fn kill_tree(pid: u32) {
    let mut kill = Command::new("taskkill");
    kill.args(["/T", "/F", "/PID", &pid.to_string()]);
    kill.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_console(&mut kill);
    if let Err(error) = kill.status() {
        tracing::warn!("Could not end the native mod builder: {error}");
    }
}

/// The builder gives the compiler a process group of its own, so every
/// descendant is looked up. Each is stopped first, or it could start another
/// one meanwhile.
#[cfg(not(windows))]
fn kill_tree(pid: u32) {
    let mut found = vec![pid];
    signal("-STOP", &found);
    loop {
        let new: Vec<u32> = processes()
            .into_iter()
            .filter(|(child, parent)| found.contains(parent) && !found.contains(child))
            .map(|(child, _)| child)
            .collect();
        if new.is_empty() {
            break;
        }
        signal("-STOP", &new);
        found.extend(new);
    }
    signal("-KILL", &found);
}

#[cfg(not(windows))]
fn signal(signal: &str, pids: &[u32]) {
    let pids = pids.iter().map(u32::to_string);
    let _ = Command::new("kill").arg(signal).args(pids).stderr(Stdio::null()).status();
}

/// Every process with its parent.
#[cfg(not(windows))]
fn processes() -> Vec<(u32, u32)> {
    let Ok(output) = Command::new("ps").args(["-A", "-o", "pid=", "-o", "ppid="]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut ids = line.split_whitespace().map(str::parse);
            Some((ids.next()?.ok()?, ids.next()?.ok()?))
        })
        .collect()
}
