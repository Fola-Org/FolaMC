//! Running the builder: its output line by line, and ending it with
//! everything it started.

use super::NativeError;
use anyhow::Context;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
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
    child: Child,
    ended: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.ended {
            kill_tree(self.child.id());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(super) fn run(
    mut command: Command,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), NativeError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(NativeError::Cancelled);
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_console(&mut command);
    let child = command.spawn().context("Could not start the native mod builder")?;
    let mut running = Running { child, ended: false };
    let (sender, lines) = channel();
    if let Some(stdout) = running.child.stdout.take() {
        read_lines(stdout, sender.clone());
    }
    if let Some(stderr) = running.child.stderr.take() {
        read_lines(stderr, sender);
    }

    let mut error = Vec::new();
    let mut status = None;
    let mut until = None;
    loop {
        match lines.recv_timeout(POLL) {
            Ok(line) => {
                on_line(&line);
                keep_error(&mut error, line);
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
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(failure(&error, &status.to_string())),
        None => Err(NativeError::Failed("The native mod builder was lost".into())),
    }
}

fn read_lines(stream: impl Read + Send + 'static, lines: Sender<String>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes).is_ok_and(|read| read > 0) {
            let line = String::from_utf8_lossy(&bytes).trim_end().to_owned();
            bytes.clear();
            if !line.is_empty() && lines.send(line).is_err() {
                return;
            }
        }
    });
}

/// The builder ends with `error: ` and its reason, often over several lines.
fn keep_error(error: &mut Vec<String>, line: String) {
    if let Some(reason) = line.strip_prefix("error: ") {
        *error = vec![reason.to_owned()];
    } else if !error.is_empty() && error.len() < MAX_ERROR_LINES {
        error.push(line);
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
