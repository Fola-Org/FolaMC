//! A terminal for the builder. The helper prints live progress only when
//! its stderr is a terminal (its `cli/progress.rs` prints just the first
//! and the last line of a download otherwise), and there is no switch to
//! force the detailed mode — so the builder runs on a pseudo-console and
//! sees one: ConPTY on Windows, a pty on Unix. When neither can be made,
//! the caller falls back to plain pipes.
//!
//! The terminal is wide (no line wraps, so a label never breaks in two)
//! and its input is closed at once (the builder never reads stdin).

use std::io::Read;
use std::process::{Child, Command};

/// What a started builder reads and writes its terminal through.
pub(super) struct Terminal {
    /// Everything the builder wrote, stdout and stderr alike, as bytes
    /// with the terminal's escape sequences still in them (see `ansi`).
    pub reader: Box<dyn Read + Send>,
    /// Ends the terminal once the builder is done and its output has been
    /// read. Never blocks the caller.
    pub close: Box<dyn FnOnce() + Send>,
}

/// A started builder: started by the standard library (pipes, and the pty
/// on Unix), or — on Windows, on a pseudo console — by `CreateProcessW`
/// with a process handle of its own.
pub(super) enum Started {
    Child(Child),
    #[cfg(windows)]
    Handle(windows::Process),
}

impl Started {
    pub(super) fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self {
            Self::Child(child) => child.try_wait(),
            #[cfg(windows)]
            Self::Handle(process) => process.try_wait(),
        }
    }

    pub(super) fn kill(&mut self) -> std::io::Result<()> {
        match self {
            Self::Child(child) => child.kill(),
            #[cfg(windows)]
            Self::Handle(process) => process.kill(),
        }
    }

    pub(super) fn id(&self) -> u32 {
        match self {
            Self::Child(child) => child.id(),
            #[cfg(windows)]
            Self::Handle(process) => process.id,
        }
    }

    /// The builder's stdout, when the standard library started it on pipes.
    pub(super) fn stdout(&mut self) -> Option<std::process::ChildStdout> {
        match self {
            Self::Child(child) => child.stdout.take(),
            #[cfg(windows)]
            Self::Handle(_) => None,
        }
    }

    /// The builder's stderr, when the standard library started it on pipes.
    pub(super) fn stderr(&mut self) -> Option<std::process::ChildStderr> {
        match self {
            Self::Child(child) => child.stderr.take(),
            #[cfg(windows)]
            Self::Handle(_) => None,
        }
    }
}

/// The terminal's size: very wide, so nothing the builder says wraps.
#[cfg(unix)]
const COLUMNS: u16 = 4_096;
#[cfg(unix)]
const ROWS: u16 = 50;

/// Start `command` on a terminal. `None` when no terminal could be made
/// (the caller then uses pipes); the command is left untouched.
pub(super) fn spawn(command: &mut Command) -> Option<(Started, Terminal)> {
    #[cfg(windows)]
    {
        windows::spawn(command)
    }
    #[cfg(unix)]
    {
        unix::spawn(command)
    }
}

#[cfg(unix)]
mod unix {
    use super::{COLUMNS, ROWS, Started, Terminal};
    use std::fs::File;
    #[cfg(test)]
    use std::io::Read;
    use std::os::fd::{FromRawFd, RawFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    #[cfg(test)]
    use std::sync::mpsc::channel;

    pub(super) fn spawn(command: &mut Command) -> Option<(Started, Terminal)> {
        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        // SAFETY: out-pointers to two descriptors; a wide window. Apple's
        // openpty wants the termios and winsize as `*mut`, Linux's as
        // `*const` — the mutable forms coerce to either.
        let opened = unsafe {
            let mut size = libc::winsize { ws_row: ROWS, ws_col: COLUMNS, ws_xpixel: 0, ws_ypixel: 0 };
            libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
        };
        if opened != 0 {
            return None;
        }
        // The child gets its own session with the slave as its controlling
        // terminal — that is what makes `is_terminal()` true in the helper.
        // The slave reaches the child's stdin, stdout and stderr inside
        // the child (`pre_exec`): nothing in this process keeps a copy
        // open, so the reader sees the end of the output once the builder
        // and everything it started have gone.
        // SAFETY: one more copy of the slave for the child to use.
        let controlling = unsafe { libc::dup(slave) };
        // SAFETY: the slave is closed here in the parent.
        unsafe { libc::close(slave) };
        if controlling < 0 {
            // SAFETY: the master has no use without a slave.
            unsafe { libc::close(master) };
            return None;
        }
        let prepared = unsafe {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .pre_exec(move || {
                    libc::setsid();
                    // Apple's TIOCSCTTY is a c_uint, Linux's a c_ulong, and
                    // ioctl takes the request as c_ulong on both.
                    libc::ioctl(controlling, libc::TIOCSCTTY as libc::c_ulong, 0);
                    for fd in [0, 1, 2] {
                        libc::dup2(controlling, fd);
                    }
                    if controlling > 2 {
                        libc::close(controlling);
                    }
                    Ok(())
                })
        };
        let spawned = prepared.spawn();
        // The copy made for the child was inherited by it at the fork; this
        // process closes its own, so the slave is open in the child alone
        // and the reader sees the end of the output.
        // SAFETY: a descriptor this process made.
        unsafe { libc::close(controlling) };
        let child = match spawned {
            Ok(child) => child,
            Err(_) => {
                // SAFETY: nothing will read the master now.
                unsafe { libc::close(master) };
                return None;
            }
        };
        let child = Started::Child(child);
        let reader = unsafe { File::from_raw_fd(master) };
        Some((
            child,
            Terminal { reader: Box::new(reader), close: Box::new(|| {}) },
        ))
    }

    /// Read to the end of a reader on its own thread (a test helper).
    #[cfg(test)]
    pub(super) fn read_all(mut reader: Box<dyn Read + Send>) -> Vec<u8> {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = reader.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
        receiver.recv().unwrap_or_default()
    }
}

#[cfg(windows)]
mod windows {
    use super::{Started, Terminal};
    use std::ffi::{c_void, OsStr};
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::os::windows::process::ExitStatusExt;
    use std::process::{Command, ExitStatus};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Console::{COORD, HPCON};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
        InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute,
        WaitForSingleObject, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTUPINFOEXW,
    };

    /// A builder started by `CreateProcessW`: its process handle. As
    /// visible as the `Started` that holds it.
    pub(in crate::rust::native) struct Process {
        handle: HANDLE,
        pub id: u32,
    }

    impl Process {
        pub(in crate::rust::native) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
            // SAFETY: a live process handle, queried without waiting.
            let waiting = unsafe { WaitForSingleObject(self.handle, 0) };
            if waiting != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0u32;
            // SAFETY: the process ended; its exit code is written to `code`.
            if unsafe { GetExitCodeProcess(self.handle, &mut code) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Some(ExitStatus::from_raw(code)))
        }

        pub(in crate::rust::native) fn kill(&mut self) -> std::io::Result<()> {
            // SAFETY: a live process handle.
            if unsafe { TerminateProcess(self.handle, 1) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle this process owns.
            unsafe { CloseHandle(self.handle) };
        }
    }

    type CreatePseudoConsoleFn =
        unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
    type ClosePseudoConsoleFn = unsafe extern "system" fn(HPCON);

    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    /// `name` in kernel32, when this Windows has it (ConPTY is Windows 10
    /// 1809 and later); the launcher itself must still start on older ones,
    /// so the two functions are looked up, never linked.
    fn kernel32(name: &str) -> Option<*mut c_void> {
        let proc: Vec<u8> = format!("{name}\0").into_bytes();
        // SAFETY: both names are NUL-terminated.
        let address = unsafe { GetProcAddress(module_handle(), proc.as_ptr()) };
        (!address.is_null()).then_some(address)
    }

    fn module_handle() -> *mut c_void {
        let module: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated name.
        unsafe { GetModuleHandleW(module.as_ptr()) }
    }

    /// Whether two UTF-16 names are the same, ignoring case: Windows'
    /// environment is case-insensitive.
    fn same_name(a: &[u16], b: &[u16]) -> bool {
        let lower = |unit: u16| if (b'A' as u16..=b'Z' as u16).contains(&unit) { unit + 32 } else { unit };
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| lower(*a) == lower(*b))
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// One argument as `CommandLineToArgvW` reads it (the rules the C
    /// runtime's argv follows): wrapped in quotes, with backslashes before
    /// a quote doubled and the quotes themselves escaped.
    fn quote(arg: &OsStr) -> Vec<u16> {
        let mut out = vec![b'"' as u16];
        let mut backslashes = 0usize;
        for unit in arg.encode_wide() {
            if unit == b'\\' as u16 {
                backslashes += 1;
                continue;
            }
            if unit == b'"' as u16 {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push(b'\\' as u16);
                }
                out.push(unit);
            } else {
                for _ in 0..backslashes {
                    out.push(b'\\' as u16);
                }
                out.push(unit);
            }
            backslashes = 0;
        }
        for _ in 0..(backslashes * 2) {
            out.push(b'\\' as u16);
        }
        out.push(b'"' as u16);
        out
    }

    /// The environment block the builder runs with: this process's, with
    /// the command's own additions and removals applied.
    fn environment(command: &Command) -> Vec<u16> {
        let mut vars: Vec<(Vec<u16>, Vec<u16>)> = std::env::vars_os()
            .map(|(name, value)| (wide(&name), wide(&value)))
            .collect();
        for (name, value) in command.get_envs() {
            let removed = wide(&name);
            vars.retain(|(kept, _)| !same_name(kept, &removed));
            if let Some(value) = value {
                vars.push((wide(&name), wide(&value)));
            }
        }
        let mut block = Vec::new();
        for (name, value) in &vars {
            block.extend(name.iter().take(name.len() - 1));
            block.push(b'=' as u16);
            block.extend(value.iter().take(value.len() - 1));
            block.push(0);
        }
        block.push(0);
        block
    }

    pub(super) fn spawn(command: &mut Command) -> Option<(Started, Terminal)> {
        let create: CreatePseudoConsoleFn =
            unsafe { std::mem::transmute(kernel32("CreatePseudoConsole")?) };
        let close_console: ClosePseudoConsoleFn =
            unsafe { std::mem::transmute(kernel32("ClosePseudoConsole")?) };

        // SAFETY: every handle below is checked before it is used, and the
        // attribute list is sized by its own first call.
        unsafe {
            let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
            let (mut input_read, mut input_write) = (INVALID_HANDLE_VALUE, INVALID_HANDLE_VALUE);
            let (mut output_read, mut output_write) = (INVALID_HANDLE_VALUE, INVALID_HANDLE_VALUE);
            if CreatePipe(&mut input_read, &mut input_write, &sa, 0) == 0
                || CreatePipe(&mut output_read, &mut output_write, &sa, 0) == 0
            {
                return None;
            }
            let size = COORD { X: 4_096, Y: 50 };
            let mut console: HPCON = 0;
            if create(size, input_read, output_write, 0, &mut console) != 0 {
                return None;
            }
            // The pseudo console owns these ends now.
            CloseHandle(input_read);
            CloseHandle(output_write);
            // The builder never reads stdin: closed at once.
            CloseHandle(input_write);

            let mut attribute_bytes = 0usize;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attribute_bytes);
            // Pointers inside: keep the alignment.
            let mut attributes = vec![0u64; attribute_bytes.div_ceil(8)];
            let list: LPPROC_THREAD_ATTRIBUTE_LIST = attributes.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(list, 1, 0, &mut attribute_bytes) == 0 {
                CloseHandle(output_read);
                std::thread::spawn(move || close_console(console));
                return None;
            }
            let updated = UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                // The value is the pseudo console's handle itself.
                console as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null_mut(),
            );
            let mut startup: STARTUPINFOEXW = std::mem::zeroed();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            let mut line = quote(command.get_program());
            for arg in command.get_args() {
                line.push(b' ' as u16);
                line.extend(quote(arg));
            }
            let mut environment = environment(command);
            let directory = command.get_current_dir().map(|directory| wide(directory.as_os_str()));
            let mut info: PROCESS_INFORMATION = std::mem::zeroed();
            let started = updated != 0
                && CreateProcessW(
                    null(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    // No handles are inherited: the builder's console is
                    // the pseudo console the attribute list names.
                    0,
                    EXTENDED_STARTUPINFO_PRESENT,
                    environment.as_mut_ptr().cast(),
                    directory.as_ref().map_or(null(), |directory| directory.as_ptr()),
                    &startup.StartupInfo,
                    &mut info,
                ) != 0;
            DeleteProcThreadAttributeList(list);
            if !started {
                CloseHandle(output_read);
                return None;
            }
            // The thread handle is not needed; the process handle is the
            // builder.
            CloseHandle(info.hThread);
            let child = Started::Handle(Process { handle: info.hProcess, id: info.dwProcessId });
            // Closing the pseudo console writes the last output and ends
            // the pipe; it can wait for that output to be read, so it runs
            // on its own thread, after the builder has been read.
            let close = Box::new(move || {
                std::thread::spawn(move || close_console(console));
            });
            Some((
                child,
                Terminal { reader: Box::new(File::from_raw_handle(output_read)), close },
            ))
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::spawn;
    use std::process::Command;

    /// A program started on the terminal has a terminal: that is what makes
    /// the helper print its live progress.
    #[test]
    fn a_program_on_the_terminal_sees_a_terminal() {
        let mut command = Command::new("sh");
        command.args(["-c", "if [ -t 1 ] && [ -t 2 ]; then echo terminal; else echo pipe; fi"]);
        let Some((child, terminal)) = spawn(&mut command) else {
            return; // no pty on this machine: nothing to show
        };
        let mut child = child;
        let bytes = super::unix::read_all(terminal.reader);
        (terminal.close)();
        while child.try_wait().expect("the program ends").is_none() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("terminal"), "{text:?}");
    }
}
