//! The hosting menu's server process: start, console commands, a clean
//! stop, and noticing when the server ends on its own.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

const MAX_LOG_LINES: usize = 500;
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// How long a server may take to save its world before it is ended.
const STOP_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_COMMAND: &str = "stop";
const CONSOLE_TAB: u8 = 1;

/// The console's lines, and how many ever arrived (the redraw signal: the
/// buffer itself stays at its cap).
#[derive(Default)]
pub(super) struct ServerLog {
    pub lines: VecDeque<String>,
    pub received: usize,
}

impl ServerLog {
    /// The newest `count` lines and the index the first of them has had
    /// since the server started (the console keys its lines by it). Only
    /// those lines are copied — not the whole buffer, every frame.
    pub(super) fn tail(&self, count: usize) -> (u64, Vec<String>) {
        let start = self.received.saturating_sub(self.lines.len()) as u64;
        let skip = self.lines.len().saturating_sub(count);
        (
            start + skip as u64,
            self.lines.iter().skip(skip).cloned().collect(),
        )
    }
}

/// A server process + its console. It stays after the server ended, so
/// its last lines can still be read.
pub(super) struct ServerProc {
    /// The host this process belongs to.
    pub host: String,
    pub logs: Arc<Mutex<ServerLog>>,
    child: Child,
    stdin: Option<ChildStdin>,
    stop_requested: Option<Instant>,
    ended: bool,
}

impl ServerProc {
    pub(super) fn spawn(host: String, mut command: std::process::Command) -> std::io::Result<Self> {
        launcher_core::server::launch::hide_console(&mut command);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let logs = Arc::new(Mutex::new(ServerLog::default()));
        if let Some(stdout) = child.stdout.take() {
            tail(stdout, logs.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            tail(stderr, logs.clone());
        }
        Ok(Self {
            host,
            logs,
            stdin: child.stdin.take(),
            child,
            stop_requested: None,
            ended: false,
        })
    }

    pub(super) fn is_running(&self) -> bool {
        !self.ended
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.is_running() && self.stop_requested.is_some()
    }

    pub(super) fn send(&mut self, command: &str) -> std::io::Result<()> {
        let stdin = self.stdin.as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?;
        writeln!(stdin, "{command}")?;
        stdin.flush()
    }

    /// Ask the server to save and stop. One that no longer reads its
    /// console is ended.
    pub(super) fn request_stop(&mut self) {
        if !self.is_running() || self.stop_requested.is_some() {
            return;
        }
        self.stop_requested = Some(Instant::now());
        if self.send(STOP_COMMAND).is_err() {
            let _ = self.child.kill();
        }
    }

    /// Check on the process; `true` on the call that sees it end.
    pub(super) fn poll(&mut self) -> bool {
        if self.ended {
            return false;
        }
        if self.stop_requested.is_some_and(|at| at.elapsed() > STOP_TIMEOUT) {
            let _ = self.child.kill();
        }
        match self.child.try_wait() {
            Ok(None) => false,
            Ok(Some(status)) => {
                self.ended = true;
                push_line(&self.logs, &format!("The server ended ({status})"));
                true
            }
            Err(err) => {
                self.ended = true;
                push_line(&self.logs, &format!("The server could not be watched: {err}"));
                true
            }
        }
    }

    pub(super) fn received(&self) -> usize {
        self.logs.lock().map(|log| log.received).unwrap_or_default()
    }
}

fn tail(stream: impl Read + Send + 'static, logs: Arc<Mutex<ServerLog>>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut bytes = Vec::new();
        // Read raw lines: a console may write text that is not UTF-8.
        while reader.read_until(b'\n', &mut bytes).is_ok_and(|read| read > 0) {
            push_line(&logs, String::from_utf8_lossy(&bytes).trim_end());
            bytes.clear();
        }
    });
}

/// Drop the colour codes a server writes into its lines, so the console
/// shows plain text: terminal control sequences (`ESC [ … letter`, which
/// the native engines write even when no terminal reads them) and
/// Minecraft's own section-sign codes (`§a`, `§l`, …).
fn strip_control_sequences(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
            // The sequence ends with its first character from `@` to `~`.
            chars.by_ref().find(|c| ('@'..='~').contains(c));
        } else if c == '§' {
            // A section code is the sign and one letter or digit (§a, §l,
            // §1); a sign before anything else — punctuation, whitespace,
            // the line's end — is text, and stays.
            if chars.peek().is_some_and(|next| next.is_ascii_alphanumeric()) {
                chars.next();
            } else {
                plain.push(c);
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

/// Every line lands as `[07:33:55] [SERVER] : message`.
fn push_line(logs: &Mutex<ServerLog>, line: &str) {
    let Ok(mut log) = logs.lock() else {
        return;
    };
    if log.lines.len() >= MAX_LOG_LINES {
        log.lines.pop_front();
    }
    let line = strip_control_sequences(line);
    let time = chrono::Local::now().format("%H:%M:%S");
    log.lines.push_back(format!("[{time}] [SERVER] : {line}"));
    log.received += 1;
}

impl JavaClientView {
    /// The process of one host, running or ended.
    pub(super) fn server_process(&self, host: &str) -> Option<&ServerProc> {
        self.server_proc.as_ref().filter(|proc| proc.host == host)
    }

    pub(super) fn server_running(&self, host: &str) -> bool {
        self.server_process(host).is_some_and(ServerProc::is_running)
    }

    /// Start the open host's engine in the host's own folder.
    pub(super) fn start_server(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.open_server.clone() else {
            return;
        };
        if let Some(running) = self.server_proc.as_ref().filter(|proc| proc.is_running()) {
            let line = format!("{} is still running — stop it first.", running.host);
            self.set_notice(line, true, cx);
            return;
        }
        if self.server_starting {
            return;
        }
        self.server_starting = true;
        cx.notify();
        // Finding the right Java runs every candidate once, so it stays
        // off the UI thread.
        let started = cx.background_executor().spawn({
            let name = name.clone();
            async move {
                let host = launcher_core::server::host::load(&name)?;
                let command = launcher_core::server::launch::command(&host)?;
                anyhow::Ok(ServerProc::spawn(name, command)?)
            }
        });
        cx.spawn(async move |this, cx| {
            let started = started.await;
            let _ = this.update(cx, |this, cx| {
                this.server_starting = false;
                match started {
                    Ok(proc) => {
                        this.server_proc = Some(proc);
                        if this.open_server.as_deref() == Some(name.as_str()) {
                            this.server_host_tab = CONSOLE_TAB;
                        }
                        this.set_notice(format!("Started — {name}"), false, cx);
                        this.watch_server(cx);
                    }
                    Err(err) => {
                        this.set_notice(format!("The server did not start — {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Redraw on new console lines, and notice the end of the server.
    fn watch_server(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut seen = 0;
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let watching = this.update(cx, |this, cx| {
                    let Some(proc) = this.server_proc.as_mut() else {
                        return false;
                    };
                    let ended = proc.poll();
                    let received = proc.received();
                    let host = proc.host.clone();
                    if ended {
                        this.set_notice(format!("Stopped — {host}"), false, cx);
                    }
                    if ended || received != seen {
                        seen = received;
                        cx.notify();
                    }
                    !ended
                });
                if !matches!(watching, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn stop_server(&mut self, cx: &mut Context<Self>) {
        if let Some(proc) = self.server_proc.as_mut() {
            proc.request_stop();
        }
        cx.notify();
    }

    /// Send a typed line to the open host's console.
    pub(super) fn send_server_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let command = command.trim();
        let Some(proc) = self.server_proc.as_mut().filter(|proc| proc.is_running()) else {
            return;
        };
        if command.is_empty() {
            return;
        }
        if let Err(err) = proc.send(command) {
            self.set_notice(format!("The command was not sent — {err}"), true, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{push_line, strip_control_sequences, ServerLog, ServerProc, MAX_LOG_LINES};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// A stand-in server: prints a line, then waits for one on its console.
    fn fake_server() -> std::process::Command {
        let mut command;
        if cfg!(windows) {
            command = std::process::Command::new("cmd");
            command.args(["/V:ON", "/C", "echo ready& set /p line=& echo got !line!"]);
        } else {
            command = std::process::Command::new("sh");
            command.args(["-c", "echo ready; read line; echo got $line"]);
        }
        command
    }

    fn wait_until(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn logged(proc: &ServerProc, text: &str) -> bool {
        proc.logs.lock().unwrap().lines.iter().any(|line| line.contains(text))
    }

    #[test]
    fn stopping_asks_the_server_through_its_console() {
        let mut proc = ServerProc::spawn("Test".to_string(), fake_server()).unwrap();
        wait_until(|| logged(&proc, "ready"));
        assert!(proc.is_running() && !proc.is_stopping());
        proc.request_stop();
        assert!(proc.is_stopping());
        wait_until(|| proc.poll());
        assert!(!proc.is_running() && !proc.is_stopping());
        wait_until(|| logged(&proc, "got stop"));
        assert!(!proc.poll(), "the end is reported once");
    }

    #[test]
    fn colored_lines_are_shown_as_plain_text() {
        assert_eq!(
            strip_control_sequences("\u{1b}[2m20:18:48\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m Done"),
            "20:18:48  INFO Done"
        );
        assert_eq!(
            strip_control_sequences(" 10.02s [\u{1b}[0;1;34mInfo\u{1b}[0m] Saving"),
            " 10.02s [Info] Saving"
        );
        assert_eq!(strip_control_sequences("[12:00] é [Server]"), "[12:00] é [Server]");
        assert_eq!(strip_control_sequences("cut \u{1b}[3"), "cut ");
    }

    #[test]
    fn minecraft_section_codes_are_shown_as_plain_text() {
        assert_eq!(strip_control_sequences("§aWelcome§r to the §6server"), "Welcome to the server");
        assert_eq!(strip_control_sequences("§lBold§r: §cRED"), "Bold: RED");
        assert_eq!(strip_control_sequences("price: 5§, then §"), "price: 5§, then §");
    }

    #[test]
    fn the_tail_copies_only_the_newest_lines_with_their_first_index() {
        let logs = Mutex::new(ServerLog::default());
        for number in 0..10 {
            push_line(&logs, &format!("line {number}"));
        }
        let log = logs.lock().unwrap();
        let (first, tail) = log.tail(3);
        assert_eq!(first, 7, "the newest three start at the seventh line");
        assert!(tail[0].ends_with("line 7") && tail[2].ends_with("line 9"));
        // Asking for more than there is gives everything, from the first.
        let (first, all) = log.tail(500);
        assert_eq!(first, 0);
        assert_eq!(all.len(), 10);
    }

    #[test]
    fn the_console_keeps_its_newest_lines() {
        let logs = Mutex::new(ServerLog::default());
        for number in 0..MAX_LOG_LINES + 10 {
            push_line(&logs, &format!("line {number}"));
        }
        let log = logs.lock().unwrap();
        assert_eq!(log.lines.len(), MAX_LOG_LINES);
        assert_eq!(log.received, MAX_LOG_LINES + 10);
        assert!(log.lines[0].ends_with("line 10"));
    }
}
