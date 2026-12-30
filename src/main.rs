#![recursion_limit = "1024"]
// src/lib/ is the shared-component tree; the `special_module_name` lint
// dislikes a module named `lib` (clashes with a library target's lib.rs).
#![allow(special_module_name)]
//! FolaMC launcher entry point.
//!
//! Log format: `[YYYY-MM-DD HH:MM:SS] [LEVEL] [module] : message` (local
//! time), on the terminal and — once the data folder exists — appended to
//! `<data folder>/logs/launcher.log`.
//!
//! Default filter:
//!   `warn,dayz_horizon_m3=info,launcher_core=info,folamc_screens=info` —
//!   INFO/WARN/ERROR from the launcher's own three crates (this binary and
//!   its two libraries), plus any WARN/ERROR from gpui/wgpu/etc. The
//!   libraries' DEBUG lines and the UI's chatter are dropped.
//!
//! Env tags (FOLAMC_LOG — the launcher's old name DAYZ_MC_LOG still works
//! for one more release and logs a deprecation line):
//!   - unset / empty        : quiet (default)
//!   - verbose | debug      : our three crates at debug  ([DETAIL] lines)
//!   - trace | all          : our three crates at trace  ([BACKEND] lines)
//!   - everything           : all crates at trace (gpui, wgpu, winit, …)
//!   - gpui                 : gpui + gpui_kit at debug (for animation debugging)
//!   - any EnvFilter string : passed through verbatim
//!
//! RUST_LOG takes priority over FOLAMC_LOG if both are set.

use anyhow::Result;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tracing_subscriber::prelude::*;

mod app;
mod cli;
mod launcher;
mod lib;
mod ui;
mod version;

/// Structured log formatter: `[YYYY-MM-DD HH:MM:SS] [LEVEL] [process] : message`
struct LauncherFormat;

impl<S, N> tracing_subscriber::fmt::FormatEvent<S, N> for LauncherFormat
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    N: for<'a> tracing_subscriber::fmt::FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &tracing_subscriber::fmt::FmtContext<'_, S, N>,
        mut writer: tracing_subscriber::fmt::format::Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> std::fmt::Result {
        // Local time, the way the launcher stamps everything else it
        // writes for the owner (launcher.info's written_at, the update
        // page's "last check"): a date and a clock the reader can match
        // against their own.
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");

        let target = event.metadata().target();
        let process = target.split("::").last().unwrap_or(target);

        let level_tag = match *event.metadata().level() {
            tracing::Level::ERROR => "ERROR  ",
            tracing::Level::WARN => "WARN   ",
            tracing::Level::INFO => "INFO   ",
            tracing::Level::DEBUG => "DETAIL ",
            tracing::Level::TRACE => "BACKEND",
        };

        write!(
            writer,
            "[{}] [{}] [{}] : ",
            now, level_tag, process
        )?;

        ctx.field_format().format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// The log tag the launcher was started with. `legacy` is set when it came
/// from the launcher's old `DAYZ_MC_LOG` name, so the deprecation line is
/// written once tracing is up (a tag read before the subscriber exists
/// cannot warn yet).
struct LogTag {
    value: String,
    legacy: bool,
}

/// Picks the tag from the two names the launcher answers to: `FOLAMC_LOG`
/// wins; `DAYZ_MC_LOG` is honoured only when the new name is absent or
/// empty. An empty value counts as unset under either name.
fn log_tag_from(folamc_log: Option<String>, dayz_mc_log: Option<String>) -> Option<LogTag> {
    if let Some(value) = folamc_log.filter(|v| !v.is_empty()) {
        return Some(LogTag {
            value,
            legacy: false,
        });
    }
    dayz_mc_log
        .filter(|v| !v.is_empty())
        .map(|value| LogTag {
            value,
            legacy: true,
        })
}

fn log_tag() -> Option<LogTag> {
    log_tag_from(
        std::env::var("FOLAMC_LOG").ok(),
        std::env::var("DAYZ_MC_LOG").ok(),
    )
}

/// The filter the launcher starts with: everything else at WARN, the
/// launcher's own three crates (this binary and its two libraries — the
/// launcher's INFO lines live in all of them) at INFO.
const DEFAULT_FILTER: &str = "warn,dayz_horizon_m3=info,launcher_core=info,folamc_screens=info";

/// `warn` for everyone else and the launcher's three crates at `level`.
/// The level tags below are built from it so verbose and trace raise all
/// three together, never the binary alone.
fn launcher_at(level: &str) -> String {
    format!("warn,dayz_horizon_m3={level},launcher_core={level},folamc_screens={level}")
}

/// Composes the filter: `RUST_LOG` first, then the tag, then Settings ▸
/// Advanced ▸ Verbose launcher logging (Settings writes this into
/// settings.json; the env tags above still take priority), then the
/// default. Pure, so the order is unit-tested without an environment.
fn filter_from(rust_log: Option<String>, tag: &Option<LogTag>, verbose_logging: bool) -> String {
    let from_tag = match tag.as_ref().map(|t| t.value.as_str()) {
        Some("verbose") | Some("debug") | Some("DETAIL") => Some(launcher_at("debug")),
        Some("trace") | Some("all") | Some("BACKEND") => Some(launcher_at("trace")),
        Some("everything") => Some("trace".to_string()),
        Some("gpui") => Some("warn,gpui=debug,gpui_kit=debug".to_string()),
        Some(other) => Some(other.to_string()),
        None => None,
    };

    let from_settings = if verbose_logging {
        Some(launcher_at("debug"))
    } else {
        None
    };

    rust_log
        .or(from_tag)
        .or(from_settings)
        .unwrap_or_else(|| DEFAULT_FILTER.to_string())
}

fn resolve_filter(tag: &Option<LogTag>) -> String {
    // Settings ▸ Advanced ▸ Verbose launcher logging.
    let verbose_logging = launcher::data::load_settings()
        .map(|s| s.advanced.verbose_logging)
        .unwrap_or(false);

    filter_from(std::env::var("RUST_LOG").ok(), tag, verbose_logging)
}

// ─── The log file ───────────────────────────────────────────────────────────

/// The log file's name under the data folder's `logs/`.
const LOG_FILE: &str = "logs/launcher.log";

/// Where the log file layer writes. The file is not opened when the
/// subscriber is built: `ensure_initialized` may still rename the legacy
/// `dayz-mc` data folder to `folamc`, and it only moves over an *empty*
/// `folamc` — a log file created inside first would make the launcher
/// start on a fresh folder and leave the owner's data behind. So the
/// lines logged until then are parked in memory and written the moment
/// [`LogFile::open`] runs, and the file starts with the launcher's first
/// line all the same.
#[derive(Default)]
struct LogFile {
    state: Mutex<LogFileState>,
}

enum LogFileState {
    /// Not opened yet: everything logged so far, kept for the file.
    Parking(Vec<u8>),
    /// Appending to the open file.
    Open(Arc<std::fs::File>),
    /// The file could not be made (said once, on the terminal): the log
    /// stays there, and this layer writes nothing.
    Failed,
}

impl Default for LogFileState {
    fn default() -> Self {
        LogFileState::Parking(Vec::new())
    }
}

impl LogFile {
    fn lock(&self) -> MutexGuard<'_, LogFileState> {
        // A panic while holding the lock must not take the log down with
        // it: the state is a plain buffer / handle, safe to keep using.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Make the folder, open `path` for appending and write what was
    /// parked. `Err` means the file layer is off for this run.
    fn open(&self, path: &std::path::Path) -> io::Result<()> {
        // The file is made before the lock is taken, so the other threads
        // keep logging while the folder is created.
        let opened = open_appending(path).and_then(|file| {
            let mut state = self.lock();
            match &mut *state {
                // `&File` writes too, so the handle stays shared.
                LogFileState::Parking(parked) => (&*file).write_all(parked)?,
                LogFileState::Failed => return Err(io::Error::other("the log file failed before")),
                // Opened twice: the newer handle wins nothing; this one is
                // simply dropped.
                LogFileState::Open(_) => {}
            }
            *state = LogFileState::Open(file);
            Ok(())
        });
        if opened.is_err() {
            *self.lock() = LogFileState::Failed;
        }
        opened
    }
}

/// `logs/` created on demand; the file appended to, never truncated.
fn open_appending(path: &std::path::Path) -> io::Result<Arc<std::fs::File>> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    Ok(Arc::new(file))
}

/// The layer's writer factory: every event gets its own handle on the
/// one shared [`LogFile`]. (`MakeWriter` cannot be implemented on `Arc`
/// itself — the orphan rule — so the handle is this crate's own type.)
#[derive(Clone, Default)]
struct LogFileHandle(Arc<LogFile>);

impl LogFileHandle {
    fn open(&self, path: &std::path::Path) -> io::Result<()> {
        self.0.open(path)
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogFileHandle {
    type Writer = LogFileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LogFileWriter(Arc::clone(&self.0))
    }
}

struct LogFileWriter(Arc<LogFile>);

impl io::Write for LogFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.0.lock();
        match &mut *state {
            LogFileState::Parking(parked) => {
                parked.extend_from_slice(buf);
                Ok(buf.len())
            }
            LogFileState::Open(file) => file.write(buf),
            // Swallow, like `/dev/null`: the layer stays mounted, the
            // lines simply do not reach a file.
            LogFileState::Failed => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut *self.0.lock() {
            LogFileState::Open(file) => file.flush(),
            _ => Ok(()),
        }
    }
}

fn main() -> Result<()> {
    // CLI first: with arguments, run the command and exit before tracing
    // or the GUI starts so terminal output stays clean. No arguments keeps
    // the normal graphical launcher.
    if let Some(code) = cli::run_from_env() {
        std::process::exit(code);
    }

    let tag = log_tag();
    let filter = resolve_filter(&tag);

    // The log file layer: parked until the data folder is ready (see
    // `LogFile`), then every line the terminal gets goes to the file too.
    let log_file = LogFileHandle::default();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_new(&filter)
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_FILTER)),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .with_level(false)
                .event_format(LauncherFormat),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .with_level(false)
                .event_format(LauncherFormat)
                .with_writer(log_file.clone()),
        )
        .init();

    tracing::info!(
        "Starting FolaMC launcher v{} ({}){}",
        version::version(),
        version::verid(),
        if version::is_beta() { ", Beta build" } else { "" }
    );
    tracing::debug!("Log filter active: {}", filter);

    // The old tag name still works; say so once, now that someone is
    // listening.
    if tag.as_ref().is_some_and(|t| t.legacy) {
        tracing::warn!(
            "DAYZ_MC_LOG is deprecated — set FOLAMC_LOG instead (the old name keeps working for now)"
        );
    }

    // Ensure the folamc data folder tree exists before UI starts.
    match launcher::data::ensure_initialized() {
        Ok(()) => match launcher::data::data_dir() {
            Ok(dir) => {
                tracing::info!("Data folder ready: {}", dir.display());
                // Now the folder is final (any legacy rename is done):
                // start the log file. One that cannot be made costs a
                // line on the terminal and nothing else.
                let path = dir.join(LOG_FILE);
                if let Err(e) = log_file.open(&path) {
                    tracing::warn!(
                        "No log file at {} — the log stays on the terminal: {e}",
                        path.display()
                    );
                } else {
                    tracing::debug!("Log file: {}", path.display());
                }
            }
            Err(e) => tracing::warn!("No log file — the data folder is unknown: {e:#}"),
        },
        Err(e) => {
            tracing::error!("Data folder init failed: {e}");
        }
    }

    // Ensure launcher/{java,rust}/instances and shared assets layout.
    match launcher::config::ensure_layout() {
        Ok(()) => {
            if let Ok(dir) = launcher::config::launcher_root() {
                tracing::info!("Launcher folder ready: {}", dir.display());
            }
        }
        Err(e) => tracing::error!("Launcher layout init failed: {e}"),
    }

    // launcher.info — the launcher's report card in the data folder: the
    // app's version + track and the device profile, rewritten on every
    // startup. The installer wizard reads it to print what is installed
    // here and compare versions against what it offers. Best-effort —
    // a failed write only warns.
    // The window title follows the build's channel: a Release build is
    // "FolaMC", a Beta build (the workflow's Release/Beta choice — the
    // version string carries the beta word) is "FolaMC (Beta)". The
    // launcher_info CHANNEL leaf names the BUILD's channel (Beta build
    // vs Release build — fixed at compile time), while the updater's own
    // "Get Beta Release" switch (updater.beta_channel) picks which
    // channel the launcher CHECKS for updates: a Release build with the
    // switch on still checks the Beta channel without becoming a Beta.
    let build_is_beta = version::is_beta();
    match launcher::launcher_info::write(
        &version::version(),
        version::verid(),
        build_is_beta,
    ) {
        Ok(path) => tracing::info!("launcher.info refreshed at {}", path.display()),
        Err(e) => tracing::warn!("launcher.info could not be written: {e:#}"),
    }

    app::run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(value: &str) -> Option<String> {
        Some(value.to_string())
    }

    #[test]
    fn the_new_log_name_wins_over_the_old_one() {
        let picked = log_tag_from(tag("trace"), tag("verbose")).expect("a tag");
        assert_eq!(picked.value, "trace");
        assert!(!picked.legacy, "FOLAMC_LOG is the current name");
    }

    #[test]
    fn the_old_log_name_still_answers_and_says_so() {
        let picked = log_tag_from(None, tag("verbose")).expect("the old name is honoured");
        assert_eq!(picked.value, "verbose");
        assert!(picked.legacy, "DAYZ_MC_LOG is the deprecated name");
    }

    #[test]
    fn an_empty_new_name_falls_back_to_the_old_one() {
        let picked = log_tag_from(tag(""), tag("gpui")).expect("an empty FOLAMC_LOG is unset");
        assert_eq!(picked.value, "gpui");
        assert!(picked.legacy);
    }

    #[test]
    fn no_log_name_gives_the_default_filter() {
        assert!(log_tag_from(None, None).is_none());
        assert!(log_tag_from(tag(""), tag("")).is_none());
        assert_eq!(filter_from(None, &None, false), DEFAULT_FILTER);
    }

    #[test]
    fn the_default_filter_covers_the_libraries_the_launcher_logs_from() {
        assert_eq!(
            DEFAULT_FILTER,
            "warn,dayz_horizon_m3=info,launcher_core=info,folamc_screens=info"
        );
    }

    #[test]
    fn the_known_tags_map_to_their_filters_under_either_name() {
        for (value, filter) in [
            ("verbose", launcher_at("debug").as_str()),
            ("trace", launcher_at("trace").as_str()),
            ("everything", "trace"),
            ("gpui", "warn,gpui=debug,gpui_kit=debug"),
        ] {
            let new = log_tag_from(tag(value), None);
            let old = log_tag_from(None, tag(value));
            assert_eq!(filter_from(None, &new, false), filter, "FOLAMC_LOG={value}");
            assert_eq!(filter_from(None, &old, false), filter, "DAYZ_MC_LOG={value}");
        }
    }

    #[test]
    fn verbose_and_trace_raise_all_three_crates_together() {
        for (value, level) in [("verbose", "debug"), ("trace", "trace")] {
            let picked = log_tag_from(tag(value), None);
            let filter = filter_from(None, &picked, false);
            for name in ["dayz_horizon_m3", "launcher_core", "folamc_screens"] {
                assert!(
                    filter.split(',').any(|directive| directive == format!("{name}={level}")),
                    "{value} must cover {name}: {filter}"
                );
            }
        }
    }

    #[test]
    fn rust_log_then_the_tag_then_the_verbose_setting_then_the_default() {
        let verbose = log_tag_from(tag("verbose"), None);
        assert_eq!(filter_from(tag("info"), &verbose, true), "info", "RUST_LOG wins");
        assert_eq!(filter_from(None, &verbose, true), launcher_at("debug"), "the tag wins over the setting");
        assert_eq!(filter_from(None, &None, true), launcher_at("debug"), "the setting beats the default");
        assert_eq!(filter_from(None, &None, false), DEFAULT_FILTER);
    }

    // ─── The log file ─────────────────────────────────────────────────────

    use tracing_subscriber::fmt::MakeWriter as _;

    /// A log file in its own temporary folder; the folder goes away with it.
    fn scratch(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("folamc-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("logs").join("launcher.log");
        (dir, path)
    }

    #[test]
    fn lines_logged_before_the_file_opens_start_the_file() {
        let (dir, path) = scratch("parked");
        let log_file = LogFileHandle::default();
        let mut early = log_file.make_writer();
        early.write_all(b"first\n").unwrap();
        early.write_all(b"second\n").unwrap();
        assert!(!path.exists(), "nothing is on disk until the data folder is final");

        log_file.open(&path).unwrap();
        let mut later = log_file.make_writer();
        later.write_all(b"third\n").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\nthird\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_again_appends_and_keeps_what_is_there() {
        let (dir, path) = scratch("append");
        let log_file = LogFileHandle::default();
        log_file.open(&path).unwrap();
        log_file.make_writer().write_all(b"run one\n").unwrap();
        drop(log_file);

        let log_file = LogFileHandle::default();
        log_file.open(&path).unwrap();
        log_file.make_writer().write_all(b"run two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "run one\nrun two\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cannot_be_made_turns_the_layer_off_without_a_panic() {
        // The parent is a file, so `logs/` cannot exist under it.
        let (dir, _) = scratch("failed");
        std::fs::create_dir_all(&dir).unwrap();
        let blocked = dir.join("not-a-folder");
        std::fs::write(&blocked, b"").unwrap();

        let log_file = LogFileHandle::default();
        let mut parked = log_file.make_writer();
        parked.write_all(b"parked\n").unwrap();
        assert!(log_file.open(&blocked.join("logs").join("launcher.log")).is_err());

        // The layer stays mounted: the write is accepted and dropped.
        let mut after = log_file.make_writer();
        after.write_all(b"gone\n").unwrap();
        assert!(!blocked.join("logs").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
