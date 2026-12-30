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
//! Env tags (FOLAMC_LOG — the launcher's old name DAYZ_MC_LOG still works
//! for one more release and logs a deprecation line):
//!   - unset / empty        : quiet (default)
//!   - verbose | debug      : our crate at debug  ([DETAIL] lines)
//!   - trace | all          : our crate at trace  ([BACKEND] lines)
//!   - everything           : all crates at trace (gpui, wgpu, winit, …)
//!   - gpui                 : gpui + gpui_kit at debug (for animation debugging)
//!   - any EnvFilter string : passed through verbatim
//!
//! RUST_LOG takes priority over FOLAMC_LOG if both are set.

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

/// Composes the filter: `RUST_LOG` first, then the tag, then Settings ▸
/// Advanced ▸ Verbose launcher logging (Settings writes this into
/// settings.json; the env tags above still take priority), then the
/// default. Pure, so the order is unit-tested without an environment.
fn filter_from(rust_log: Option<String>, tag: &Option<LogTag>, verbose_logging: bool) -> String {
    let default_filter = "warn,dayz_horizon_m3=info";

    let from_tag = match tag.as_ref().map(|t| t.value.as_str()) {
        Some("verbose") | Some("debug") | Some("DETAIL") => {
            Some("warn,dayz_horizon_m3=debug".to_string())
        }
        Some("trace") | Some("all") | Some("BACKEND") => Some("warn,dayz_horizon_m3=trace".to_string()),
        Some("everything") => Some("trace".to_string()),
        Some("gpui") => Some("warn,gpui=debug,gpui_kit=debug".to_string()),
        Some(other) => Some(other.to_string()),
        None => None,
    };

    let from_settings = if verbose_logging {
        Some("warn,dayz_horizon_m3=debug".to_string())
    } else {
        None
    };

    rust_log
        .or(from_tag)
        .or(from_settings)
        .unwrap_or_else(|| default_filter.to_string())
}

fn resolve_filter(tag: &Option<LogTag>) -> String {
    // Settings ▸ Advanced ▸ Verbose launcher logging.
    let verbose_logging = launcher::data::load_settings()
        .map(|s| s.advanced.verbose_logging)
        .unwrap_or(false);

    filter_from(std::env::var("RUST_LOG").ok(), tag, verbose_logging)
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
        assert_eq!(filter_from(None, &None, false), "warn,dayz_horizon_m3=info");
    }

    #[test]
    fn the_known_tags_map_to_their_filters_under_either_name() {
        for (value, filter) in [
            ("verbose", "warn,dayz_horizon_m3=debug"),
            ("trace", "warn,dayz_horizon_m3=trace"),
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
    fn rust_log_then_the_tag_then_the_verbose_setting_then_the_default() {
        let verbose = log_tag_from(tag("verbose"), None);
        assert_eq!(filter_from(tag("info"), &verbose, true), "info", "RUST_LOG wins");
        assert_eq!(filter_from(None, &verbose, true), "warn,dayz_horizon_m3=debug", "the tag wins over the setting");
        assert_eq!(filter_from(None, &None, true), "warn,dayz_horizon_m3=debug", "the setting beats the default");
        assert_eq!(filter_from(None, &None, false), "warn,dayz_horizon_m3=info");
    }
}
