#![recursion_limit = "1024"]
// src/lib/ is the shared-component tree; the `special_module_name` lint
// dislikes a module named `lib` (clashes with a library target's lib.rs).
#![allow(special_module_name)]
//! FolaMC launcher entry point.
//!
//! Log format: `[HH:MM:SS] [LEVEL] [module] : message`
//!
//! Default filter:
//!   `warn,dayz_horizon_m3=info`  — only our launcher's INFO/WARN/ERROR,
//!   plus any WARN/ERROR from gpui/wgpu/etc. UI/component chatter is dropped.
//!
//! Env tags (DAYZ_MC_LOG):
//!   - unset / empty        : quiet (default)
//!   - verbose | debug      : our crate at debug  ([DETAIL] lines)
//!   - trace | all          : our crate at trace  ([BACKEND] lines)
//!   - everything           : all crates at trace (gpui, wgpu, winit, …)
//!   - gpui                 : gpui + gpui_kit at debug (for animation debugging)
//!   - any EnvFilter string : passed through verbatim
//!
//! RUST_LOG takes priority over DAYZ_MC_LOG if both are set.

use anyhow::Result;
use tracing_subscriber::prelude::*;

mod app;
mod cli;
mod launcher;
mod lib;
mod ui;
mod version;

/// Structured log formatter: `[HH:MM:SS] [LEVEL] [process] : message`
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
        use std::time::{SystemTime, UNIX_EPOCH};

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let secs_of_day = now % 86_400;
        let hh = (secs_of_day / 3600) % 24;
        let mm = (secs_of_day / 60) % 60;
        let ss = secs_of_day % 60;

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
            "[{:02}:{:02}:{:02}] [{}] [{}] : ",
            hh, mm, ss, level_tag, process
        )?;

        ctx.field_format().format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

fn resolve_filter() -> String {
    let default_filter = "warn,dayz_horizon_m3=info";

    let from_tag = match std::env::var("DAYZ_MC_LOG").as_deref() {
        Ok("verbose") | Ok("debug") | Ok("DETAIL") => {
            Some("warn,dayz_horizon_m3=debug".to_string())
        }
        Ok("trace") | Ok("all") | Ok("BACKEND") => Some("warn,dayz_horizon_m3=trace".to_string()),
        Ok("everything") => Some("trace".to_string()),
        Ok("gpui") => Some("warn,gpui=debug,gpui_kit=debug".to_string()),
        Ok(other) if !other.is_empty() => Some(other.to_string()),
        _ => None,
    };

    // Settings ▸ Advanced ▸ Verbose launcher logging (Settings writes this
    // into settings.json; the env tags above still take priority).
    let from_settings = if launcher::data::load_settings()
        .map(|s| s.advanced.verbose_logging)
        .unwrap_or(false)
    {
        Some("warn,dayz_horizon_m3=debug".to_string())
    } else {
        None
    };

    std::env::var("RUST_LOG")
        .ok()
        .or(from_tag)
        .or(from_settings)
        .unwrap_or_else(|| default_filter.to_string())
}

fn main() -> Result<()> {
    // CLI first: with arguments, run the command and exit before tracing
    // or the GUI starts so terminal output stays clean. No arguments keeps
    // the normal graphical launcher.
    if let Some(code) = cli::run_from_env() {
        std::process::exit(code);
    }

    let filter = resolve_filter();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_new(&filter).unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("warn,dayz_horizon_m3=info")
            }),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .with_level(false)
                .event_format(LauncherFormat),
        )
        .init();

    tracing::info!(
        "Starting FolaMC launcher v{} (update track {}{})",
        version::version(),
        version::verid(),
        if version::is_beta() { ", Beta build" } else { "" }
    );
    tracing::debug!("Log filter active: {}", filter);

    // Ensure the folamc data folder tree exists before UI starts.
    match launcher::data::ensure_initialized() {
        Ok(()) => {
            if let Ok(dir) = launcher::data::data_dir() {
                tracing::info!("Data folder ready: {}", dir.display());
            }
        }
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
