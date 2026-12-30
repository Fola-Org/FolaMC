//! Preparing the game files a Horizon engine plays with.
//!
//! `horizon-prepare` turns the owner's Minecraft files into the resources the
//! game reads. They go to `rust/prepared/engine/<minecraft>-s<schema>-o<output
//! version>/` and every instance shares them. Those three values are all the
//! engine compares (`--check`): builds that agree on them share one folder and
//! builds that do not can never overwrite each other's.
//! Every call here blocks: use a background executor.

pub(crate) mod api;
mod inputs;
pub(crate) mod process;

use anyhow::{bail, Result};
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use crate::config;
use crate::java::launch::LaunchAccount;
use crate::rust::launch::require_account;
use crate::rust::release::fetch::check_cancelled;
use crate::rust::release::{rename, Engine};
use api::{LaunchApi, PreparerApi, ANSWER_TIMEOUT};
use inputs::GameInputs;
pub use inputs::GameHosts;
use process::Stream;

/// What a preparation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareStep {
    /// Checking and downloading Minecraft's own files.
    GameFiles,
    /// Finding or installing the Java the preparation runs.
    Java,
    /// Horizon makes its resources: minutes the first time.
    Resources,
}

/// One progress update.
#[derive(Clone, Debug, PartialEq)]
pub struct PrepareProgress {
    pub step: PrepareStep,
    /// How far `step` is, 0 to 1.
    pub fraction: f32,
    /// What happens right now, for the player to read.
    pub message: String,
}

/// Receives the updates, on the preparing thread.
pub type PrepareProgressFn<'a> = &'a (dyn Fn(PrepareProgress) + Send + Sync + 'a);

/// Reports one span of a step.
struct Reporter<'a> {
    step: PrepareStep,
    from: f32,
    to: f32,
    progress: PrepareProgressFn<'a>,
}

impl<'a> Reporter<'a> {
    fn new(step: PrepareStep, progress: PrepareProgressFn<'a>) -> Self {
        Self {
            step,
            from: 0.0,
            to: 1.0,
            progress,
        }
    }

    fn part(&self, from: f32, to: f32) -> Self {
        Self {
            from,
            to,
            ..Self::new(self.step, self.progress)
        }
    }

    fn report(&self, fraction: f32, message: &str) {
        (self.progress)(PrepareProgress {
            step: self.step,
            fraction: self.from + (self.to - self.from) * fraction.clamp(0.0, 1.0),
            message: message.to_string(),
        });
    }

    fn bytes(&self, done: u64, total: u64, message: &str) {
        self.report(done as f32 / total.max(1) as f32, message);
    }

    fn count(&self, done: usize, total: usize, message: &str) {
        self.bytes(done as u64, total as u64, message);
    }
}

/// One preparation at a time in this launcher.
static PREPARING: Mutex<()> = Mutex::new(());

/// Keeps preparations from starting; `None` while one runs.
pub(crate) fn hold_preparations() -> Option<MutexGuard<'static, ()>> {
    match PREPARING.try_lock() {
        Ok(turn) => Some(turn),
        Err(TryLockError::Poisoned(turn)) => Some(turn.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

fn wait_for_turn(cancel: &AtomicBool) -> Result<MutexGuard<'static, ()>> {
    const POLL: Duration = Duration::from_millis(100);
    loop {
        match PREPARING.try_lock() {
            Ok(turn) => return Ok(turn),
            Err(TryLockError::Poisoned(turn)) => return Ok(turn.into_inner()),
            Err(TryLockError::WouldBlock) => {
                check_cancelled(cancel)?;
                std::thread::sleep(POLL);
            }
        }
    }
}

/// The resources `engine` can start with, or `None` when they have to be
/// prepared first. Quick: call it before every start.
pub fn prepared_resources(engine: &Engine, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    let api = ask_preparer(engine, cancel)?;
    find_ready(engine, &folder_names(&api, &engine.version), cancel)
}

/// Prepare the resources `engine` plays with and return their folder. When
/// they are complete already nothing is done. Only for a Microsoft account,
/// because it downloads Minecraft's files. A cancelled or failed preparation
/// is picked up where it stopped the next time.
pub fn prepare_engine(
    engine: &Engine,
    account: &LaunchAccount,
    progress: PrepareProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    prepare_engine_from(&GameHosts::default(), engine, account, progress, cancel)
}

/// [`prepare_engine`] with other hosts, for tests.
#[doc(hidden)]
pub fn prepare_engine_from(
    hosts: &GameHosts,
    engine: &Engine,
    account: &LaunchAccount,
    progress: PrepareProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    require_account(account)?;
    let _turn = wait_for_turn(cancel)?;
    let api = ask_preparer(engine, cancel)?;
    let names = folder_names(&api, &engine.version);
    if let Some(ready) = find_ready(engine, &names, cancel)? {
        return Ok(ready);
    }
    let partial = config::rust_prepared_engine_dir()?.join(format!(".{}.partial", names[0]));
    if !is_ready(engine, &partial, cancel)? {
        let inputs = inputs::gather(hosts, engine, &api, progress, cancel)?;
        make_resources(engine, &api, &inputs, &partial, progress, cancel)?;
        if !is_ready(engine, &partial, cancel)? {
            bail!("Horizon's game files are not complete. Prepare them again.");
        }
    }
    publish(engine, &partial, &names, cancel)
}

fn ask_preparer(engine: &Engine, cancel: &AtomicBool) -> Result<PreparerApi> {
    let api = PreparerApi::from_reply(LaunchApi::ask(&engine.preparer(), cancel)?)?;
    api.api.require(&[
        "--prepare",
        "--check",
        "--complete",
        "--output",
        "--version-json",
        "--client-jar",
        "--server-jar",
        "--libraries-dir",
        "--assets-dir",
    ])?;
    Ok(api)
}

/// The folders `engine` may use, best first: the one it shares with every
/// build of the same layout, then one of its own for when the shared one is
/// complete for another build but not for this one.
fn folder_names(api: &PreparerApi, engine_version: &str) -> [String; 2] {
    let shared = format!(
        "{}-s{}-o{}",
        api.minecraft, api.schema, api.output_version
    );
    let own = format!("{shared}-{engine_version}");
    [shared, own]
}

fn find_ready(
    engine: &Engine,
    names: &[String],
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>> {
    let root = config::rust_prepared_engine_dir()?;
    for name in names {
        let dir = root.join(name);
        if is_ready(engine, &dir, cancel)? {
            return Ok(Some(dir));
        }
    }
    Ok(None)
}

fn check_args(dir: &Path) -> Vec<OsString> {
    vec!["--check".into(), "--output".into(), dir.into()]
}

/// Does the engine find `dir` complete and current?
fn is_ready(engine: &Engine, dir: &Path, cancel: &AtomicBool) -> Result<bool> {
    if !dir.is_dir() {
        return Ok(false);
    }
    let mut command = Command::new(engine.preparer());
    command.args(check_args(dir)).current_dir(&engine.dir);
    let answer = process::capture(command, ANSWER_TIMEOUT, cancel)?;
    match answer.code {
        Some(0) => Ok(true),
        Some(1) => {
            for gap in answer.out.iter().chain(&answer.err) {
                tracing::info!("Horizon resources: {gap}");
            }
            Ok(false)
        }
        code => bail!(refusal(code, &answer.err)),
    }
}

fn prepare_args(api: &LaunchApi, inputs: &GameInputs, output: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["--prepare".into()];
    for (option, path) in [
        ("--version-json", inputs.version_json.as_path()),
        ("--client-jar", &inputs.client_jar),
        ("--server-jar", &inputs.server_jar),
        ("--libraries-dir", &inputs.libraries_dir),
        ("--assets-dir", &inputs.assets_dir),
        ("--output", output),
    ] {
        args.extend([option.into(), path.into()]);
    }
    if api.accepts("--java-home") {
        args.extend(["--java-home".into(), inputs.java_home.clone().into()]);
    }
    // An empty folder, so that Horizon does not search other launchers' files.
    if api.accepts("--minecraft-dir") {
        args.extend(["--minecraft-dir".into(), inputs.work.path().into()]);
    }
    args.push("--complete".into());
    if api.accepts("--progress") {
        args.extend(["--progress".into(), "json".into()]);
    }
    args
}

/// One line of `--progress json`.
#[derive(Debug, PartialEq)]
enum ProgressLine {
    Message(String),
    Fraction(f32),
    Error(String),
}

fn parse_progress(line: &str) -> Option<ProgressLine> {
    let value: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| value.get(key)?.as_str().map(str::to_string);
    if let Some(error) = text("error") {
        return Some(ProgressLine::Error(error));
    }
    if let Some(message) = text("message") {
        return Some(ProgressLine::Message(message));
    }
    let fraction = value.get("fraction")?.as_f64()?;
    Some(ProgressLine::Fraction(fraction.clamp(0.0, 1.0) as f32))
}

fn make_resources(
    engine: &Engine,
    api: &PreparerApi,
    inputs: &GameInputs,
    output: &Path,
    progress: PrepareProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    std::fs::create_dir_all(output)?;
    let mut command = Command::new(engine.preparer());
    command
        .args(prepare_args(&api.api, inputs, output))
        // Horizon tries JAVA_HOME before the Java it is given.
        .env("JAVA_HOME", &inputs.java_home)
        .current_dir(&engine.dir);
    let report = Reporter::new(PrepareStep::Resources, progress);
    let (mut fraction, mut message) = (0.0f32, "Preparing Horizon's game files".to_string());
    let (mut error, mut stderr) = (None, Vec::new());
    report.report(fraction, &message);
    let code = process::run(command, None, cancel, &mut |stream, line| {
        if stream == Stream::Err {
            // Every line the preparer prints is detail: the journal shows
            // it, and the failure (if it comes) is logged where it fails.
            tracing::debug!("horizon-prepare: {line}");
            stderr = vec![line];
            return;
        }
        match parse_progress(&line) {
            Some(ProgressLine::Message(text)) => {
                tracing::debug!("horizon-prepare: {text}");
                message = text;
            }
            Some(ProgressLine::Fraction(value)) => fraction = fraction.max(value),
            Some(ProgressLine::Error(text)) => error = Some(text),
            None => return,
        }
        report.report(fraction, &message);
    })?;
    match (code, error) {
        (Some(0), _) => Ok(()),
        (_, Some(error)) => bail!("Horizon could not prepare the game files: {error}"),
        (code, None) => bail!(refusal(code, &stderr)),
    }
}

/// Why the preparer ended without saying it in JSON.
fn refusal(code: Option<i32>, stderr: &[String]) -> String {
    let reason = stderr
        .iter()
        .rev()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())
        .unwrap_or("it gave no reason");
    match code {
        Some(2) => format!("Horizon refused FolaMC's request, a bug in FolaMC: {reason}"),
        Some(1) => format!("Horizon could not prepare the game files: {reason}"),
        _ => format!("Horizon's preparation stopped unexpectedly: {reason}"),
    }
}

/// Give the finished `partial` its name. A complete folder is never replaced:
/// one that appeared meanwhile is used instead.
fn publish(
    engine: &Engine,
    partial: &Path,
    names: &[String; 2],
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let root = config::rust_prepared_engine_dir()?;
    for name in names {
        let dir = root.join(name);
        if !dir.exists() {
            rename(partial, &dir)?;
            return Ok(dir);
        }
        if is_ready(engine, &dir, cancel)? {
            let _ = std::fs::remove_dir_all(partial);
            return Ok(dir);
        }
    }
    // This build's own folder, and the build itself finds it incomplete.
    let own = root.join(&names[1]);
    std::fs::remove_dir_all(&own)?;
    rename(partial, &own)?;
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_are_read_as_documented() {
        let cases = [
            (r#"{"message": "Copying \"sounds\""}"#, Some(ProgressLine::Message("Copying \"sounds\"".into()))),
            (r#"{"fraction": 0.050}"#, Some(ProgressLine::Fraction(0.05))),
            (r#"{"fraction": 1}"#, Some(ProgressLine::Fraction(1.0))),
            (r#"{"fraction": 7.5}"#, Some(ProgressLine::Fraction(1.0))),
            (r#"{"error": "no Java 25"}"#, Some(ProgressLine::Error("no Java 25".into()))),
            (r#"{"message": "x", "later": true}"#, Some(ProgressLine::Message("x".into()))),
            (r#"{"later": 1}"#, None),
            (r#"{"fraction": "half"}"#, None),
            ("plain text", None),
            ("", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_progress(line), expected, "{line}");
        }
    }

    #[test]
    fn folder_names_differ_whenever_the_resources_do() {
        let api = |minecraft: &str, schema: u32, output: u32| {
            let reply = format!(
                r#"{{"launch_api": "0.1.1", "minecraft": "{minecraft}", "java_major": 25,
                     "schema": {schema}, "output_version": {output}}}"#
            );
            PreparerApi::from_reply(LaunchApi::parse(&reply).unwrap()).unwrap()
        };
        let shared = |api: PreparerApi| folder_names(&api, "nightly-a")[0].clone();

        assert_eq!(
            folder_names(&api("26.4.1", 7, 31), "nightly-a"),
            ["26.4.1-s7-o31", "26.4.1-s7-o31-nightly-a"]
        );
        let base = shared(api("26.4.1", 7, 31));
        assert_eq!(folder_names(&api("26.4.1", 7, 31), "nightly-b")[0], base);
        for other in [api("26.5", 7, 31), api("26.4.1", 8, 31), api("26.4.1", 7, 32)] {
            assert_ne!(shared(other), base);
        }
    }

    #[test]
    fn an_end_without_json_is_explained() {
        let stderr = vec!["error: disk full".to_string(), String::new()];

        assert!(refusal(Some(1), &stderr).ends_with("error: disk full"));
        assert!(refusal(Some(2), &stderr).contains("bug in FolaMC"));
        assert!(refusal(None, &[]).contains("stopped unexpectedly"));
    }
}
