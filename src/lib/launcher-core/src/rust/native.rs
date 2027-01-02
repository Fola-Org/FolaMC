//! Building native mods into `prepared/native`.
//!
//! Horizon's own launcher does the building: it brings the pinned Rust
//! toolchain and mod SDK and checks which mods fit the engine. FolaMC runs its
//! `native-build` command without a window, in a data folder of its own
//! (`launcher/rust/builder`), and moves the finished game to
//! `prepared/native/<name>/`. A game built this way starts with
//! `--resources` pointing at the engine's prepared files.

mod ansi;
mod helper;
mod mods;
mod process;
mod progress;
mod pty;
mod publish;
mod workspace;
mod worlds;

pub use helper::{fetch_helper, helper_asset, verify_sums, Helper, HelperSource};
pub use mods::{build_name, read_native_mods, NativeMod};
pub use publish::{find_build, remove_build};

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

/// The game's program in an engine or build folder.
pub(crate) const CLIENT: &str = if cfg!(windows) { "horizon-client.exe" } else { "horizon-client" };

/// Two builds would share the builder's folder.
static BUILDING: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub enum NativeError {
    /// The user has not agreed to run these mods' code: show them and ask.
    ConsentNeeded(Vec<NativeMod>),
    /// Worlds were saved with mods this build leaves out, and would lose what
    /// those mods added. Ask, then build again with `back_up_worlds`.
    WorldsAtStake(String),
    Cancelled,
    Failed(String),
}

impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConsentNeeded(mods) => {
                let ids: Vec<_> = mods.iter().map(|m| m.id.as_str()).collect();
                write!(f, "Native mods run with your rights and need your permission: {}", ids.join(", "))
            }
            Self::WorldsAtStake(text) | Self::Failed(text) => f.write_str(text),
            Self::Cancelled => f.write_str("Build cancelled"),
        }
    }
}

impl std::error::Error for NativeError {}

impl From<anyhow::Error> for NativeError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed(format!("{error:#}"))
    }
}

/// The user's agreement to run these exact mod files, asked for by the UI.
///
/// Native mods are not sandboxed: their code, and the build scripts and macros
/// of the crates they use, run with the user's rights while building and
/// playing. Make one only right after the user agreed, and never store it.
#[derive(Debug)]
pub struct NativeConsent(BTreeSet<String>);

impl NativeConsent {
    pub fn for_mods(mods: &[NativeMod]) -> Self {
        Self(mods.iter().map(|m| m.sha256.clone()).collect())
    }

    fn require(consent: Option<&Self>, mods: &[NativeMod]) -> Result<(), NativeError> {
        let missing: Vec<_> = mods
            .iter()
            .filter(|m| !consent.is_some_and(|given| given.0.contains(&m.sha256)))
            .cloned()
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(NativeError::ConsentNeeded(missing))
        }
    }
}

/// Where builds go and where the builder works.
#[derive(Clone, Debug)]
pub struct NativeDirs {
    /// One folder per finished build.
    pub builds: PathBuf,
    /// The builder's own folder: its program, toolchain, caches and log.
    pub tools: PathBuf,
}

impl NativeDirs {
    pub fn of_launcher() -> anyhow::Result<Self> {
        Ok(Self {
            builds: config::rust_prepared_native_dir()?,
            tools: config::launcher_root()?.join("rust").join("builder"),
        })
    }

    /// The log of the last build.
    pub fn build_log(&self) -> PathBuf {
        self.tools.join("build.log")
    }
}

pub struct BuildRequest<'a> {
    /// Horizon's own name of the engine build, in full
    /// (`nightly-2026-12-25-0342a42`): the engine — its programs, and the
    /// mod SDK pinned beside them when it was installed — is handed to the
    /// builder under it.
    pub engine_version: &'a str,
    /// The unpacked engine.
    pub engine_dir: &'a Path,
    /// The game files prepared for this engine.
    pub resources_dir: &'a Path,
    /// The instance's game folder (`--game-dir`), for its worlds.
    pub instance_dir: &'a Path,
    /// The native mods turned on in the instance.
    pub mods: &'a [NativeMod],
    pub consent: Option<&'a NativeConsent>,
    /// Back up worlds saved with a mod that is left out, and build without it.
    pub back_up_worlds: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NativeProgress {
    /// Downloading the builder.
    Download { done: u64, total: u64 },
    /// What the build is doing now.
    Line(String),
    /// How far a download the builder makes is: its name, and the numbers
    /// the builder itself prints (megabytes or percent), read from its
    /// output on the terminal.
    Bytes { label: String, done: u64, total: u64 },
}

/// A mod that is not in the build, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    pub id: String,
    pub version: String,
    pub reason: String,
}

/// A finished build.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeBuild {
    pub name: String,
    pub dir: PathBuf,
    /// The program to start.
    pub client: PathBuf,
    pub left_out: Vec<LeftOut>,
}

/// Builds the request's mods, or returns the matching finished build. Blocks
/// for minutes; `cancel` ends it with every process it started.
pub fn build_blocking(
    request: &BuildRequest,
    dirs: &NativeDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> Result<NativeBuild, NativeError> {
    if let Some(build) = reusable(request, dirs)? {
        return Ok(build);
    }
    let _building = only_build()?;
    let helper = fetch_helper(&HelperSource::horizon(), dirs, cancel, progress)?;
    build_new(&helper, request, dirs, cancel, progress)
}

/// [`build_blocking`] with a builder that is already there.
pub fn build_with(
    helper: &Helper,
    request: &BuildRequest,
    dirs: &NativeDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> Result<NativeBuild, NativeError> {
    if let Some(build) = reusable(request, dirs)? {
        return Ok(build);
    }
    let _building = only_build()?;
    build_new(helper, request, dirs, cancel, progress)
}

pub(crate) fn only_build() -> Result<MutexGuard<'static, ()>, NativeError> {
    match BUILDING.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => {
            Err(NativeError::Failed("Another native mod build is still running".into()))
        }
    }
}

fn build_new(
    helper: &Helper,
    request: &BuildRequest,
    dirs: &NativeDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> Result<NativeBuild, NativeError> {
    let name = build_name(request.engine_version, request.mods);
    publish::require_free(dirs, &name)?;
    let workspace = workspace::Workspace::prepare(request, dirs)?;
    let mut log = workspace::BuildLog::create(&dirs.build_log())?;
    // Every line goes to the build log. The lines that say how far a
    // download is move the bar; of those, only the first line of each
    // download and its last one also go to the Status Menu's log, so the
    // log does not fill with "12 of 198 MB", "13 of 198 MB", …
    let mut downloading: Option<String> = None;
    let mut line = |text: &str, replaces_last: bool| {
        log.line(text);
        match progress::parse(text) {
            Some(download) => {
                let first = downloading.as_deref() != Some(download.label.as_str());
                let last = download.done >= download.total;
                downloading = Some(download.label.clone());
                if first || last || replaces_last {
                    progress(NativeProgress::Line(text.to_owned()));
                }
                progress(NativeProgress::Bytes {
                    label: download.label,
                    done: download.done,
                    total: download.total,
                });
            }
            None => {
                downloading = None;
                progress(NativeProgress::Line(text.to_owned()));
            }
        }
    };
    let ran = process::run(command(helper, request, &workspace), cancel, &mut |output| {
        line(&output.text, output.replaces_last)
    });
    log.append(&workspace.helper_log());
    ran?;
    if cancel.load(Ordering::Relaxed) {
        return Err(NativeError::Cancelled);
    }
    let finished = publish::check(&workspace.built()?, request, helper)?;
    publish::publish(finished, dirs, &name, cancel)
}

/// The finished build of the request, if there is one.
fn reusable(request: &BuildRequest, dirs: &NativeDirs) -> Result<Option<NativeBuild>, NativeError> {
    if request.mods.is_empty() {
        return Err(NativeError::Failed("There are no native mods to build".into()));
    }
    NativeConsent::require(request.consent, request.mods)?;
    let name = build_name(request.engine_version, request.mods);
    let Some(build) = find_build(dirs, &name) else {
        return Ok(None);
    };
    worlds::guard(request.instance_dir, &build.left_out, request.back_up_worlds)?;
    Ok(Some(build))
}

fn command(helper: &Helper, request: &BuildRequest, workspace: &workspace::Workspace) -> Command {
    let mut command = Command::new(&helper.program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_ascii_uppercase().starts_with("HORIZON_") {
            command.env_remove(name);
        }
    }
    command
        .arg("native-build")
        .arg(workspace.mods())
        .args(["--version", request.engine_version])
        .arg("--trust-native-code")
        .env("HORIZON_LAUNCHER_HOME", workspace.home())
        .env("HORIZON_HOME", request.instance_dir)
        .current_dir(workspace.home());
    if request.back_up_worlds {
        command.arg("--back-up-worlds");
    }
    command
}
