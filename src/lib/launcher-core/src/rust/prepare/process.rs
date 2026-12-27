//! Running Horizon's helper programs: line by line, cancellable, and never
//! leaving the programs they started behind.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use crate::rust::release::fetch::check_cancelled;

const POLL: Duration = Duration::from_millis(50);
/// How long to read on after the exit, for lines still in the pipes.
const DRAIN: Duration = Duration::from_secs(2);
const MAX_LINE_BYTES: u64 = 64 * 1024;
const QUEUED_LINES: usize = 256;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stream {
    Out,
    Err,
}

/// Open no console window on Windows.
pub(crate) fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Run `command` to its end, handing over its output lines; returns the exit
/// code (`None`: ended by a signal). A cancel, `timeout` or an early return
/// ends the program and everything it started.
pub(crate) fn run(
    mut command: Command,
    timeout: Option<Duration>,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(Stream, String),
) -> Result<Option<i32>> {
    check_cancelled(cancel)?;
    hide_console(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let program = command.get_program().to_string_lossy().to_string();
    let started = Instant::now();
    let mut tree = Tree::spawn(command).with_context(|| format!("Could not start {program}"))?;
    let (sender, lines) = mpsc::sync_channel(QUEUED_LINES);
    if let Some(out) = tree.child.stdout.take() {
        read_lines(out, Stream::Out, sender.clone());
    }
    if let Some(err) = tree.child.stderr.take() {
        read_lines(err, Stream::Err, sender);
    }

    let mut ended: Option<(Option<i32>, Instant)> = None;
    loop {
        let is_done = match lines.recv_timeout(POLL) {
            Ok((stream, line)) => {
                on_line(stream, line);
                false
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(if ended.is_some() { Duration::ZERO } else { POLL });
                true
            }
        };
        if let Some((code, at)) = ended {
            if is_done || at.elapsed() > DRAIN {
                return Ok(code);
            }
            continue;
        }
        check_cancelled(cancel)?;
        if timeout.is_some_and(|limit| started.elapsed() > limit) {
            bail!("{program} does not answer");
        }
        if let Some(status) = tree.child.try_wait()? {
            tree.kill();
            ended = Some((status.code(), Instant::now()));
        }
    }
}

fn read_lines(
    stream: impl Read + Send + 'static,
    kind: Stream,
    lines: SyncSender<(Stream, String)>,
) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            let read = reader
                .by_ref()
                .take(MAX_LINE_BYTES)
                .read_until(b'\n', &mut bytes);
            if !matches!(read, Ok(n) if n > 0) {
                break;
            }
            let line = String::from_utf8_lossy(&bytes);
            let line = line.trim_end_matches(['\r', '\n']).to_string();
            if lines.send((kind, line)).is_err() {
                break;
            }
        }
    });
}

/// A child and all its descendants, killed when dropped.
struct Tree {
    child: Child,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Tree {
    #[cfg(windows)]
    fn spawn(mut command: Command) -> Result<Self> {
        let child = command.spawn()?;
        let job = job::Job::holding(&child)
            .map_err(|e| tracing::warn!("no job object for the Horizon preparer: {e}"))
            .ok();
        Ok(Self { child, job })
    }

    #[cfg(unix)]
    fn spawn(mut command: Command) -> Result<Self> {
        use std::os::unix::process::CommandExt;
        let child = command.process_group(0).spawn()?;
        Ok(Self { child })
    }

    #[cfg(windows)]
    fn kill(&mut self) {
        // Closing the job ends every process in it.
        self.job = None;
        let _ = self.child.kill();
    }

    #[cfg(unix)]
    fn kill(&mut self) {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        const SIGKILL: i32 = 9;
        if let Ok(group) = i32::try_from(self.child.id()) {
            // SAFETY: plain syscall; the group is the one `spawn` made.
            unsafe { kill(-group, SIGKILL) };
        }
        let _ = self.child.kill();
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
mod job {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
        io_counters: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            information: *const c_void,
            length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }

    /// A job object that ends its processes when it is closed, also when the
    /// launcher itself is ended.
    pub(super) struct Job {
        _handle: OwnedHandle,
    }

    impl Job {
        pub(super) fn holding(child: &Child) -> io::Result<Self> {
            let limits = ExtendedLimits {
                flags: KILL_ON_JOB_CLOSE,
                ..Default::default()
            };
            // SAFETY: the new handle is owned at once, the limits outlive the
            // call and match the declared class and size.
            unsafe {
                let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if raw.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let handle = OwnedHandle::from_raw_handle(raw);
                let is_set = SetInformationJobObject(
                    raw,
                    EXTENDED_LIMIT_INFORMATION,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of::<ExtendedLimits>() as u32,
                );
                if is_set == 0 || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self { _handle: handle })
            }
        }
    }
}

/// What [`capture`] collected.
pub(crate) struct Captured {
    pub code: Option<i32>,
    pub out: Vec<String>,
    pub err: Vec<String>,
}

/// Run a short command and collect its output.
pub(crate) fn capture(
    command: Command,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Captured> {
    const MAX_LINES: usize = 20_000;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(command, Some(timeout), cancel, &mut |stream, line| {
        let lines = match stream {
            Stream::Out => &mut out,
            Stream::Err => &mut err,
        };
        if lines.len() < MAX_LINES {
            lines.push(line);
        }
    })?;
    if out.len() == MAX_LINES {
        return Err(anyhow!("the program printed too much"));
    }
    Ok(Captured { code, out, err })
}
