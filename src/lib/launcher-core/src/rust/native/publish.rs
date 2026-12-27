//! Finished builds: checking what the builder made and giving it a folder of
//! its own, which is never written to again.

use super::mods::is_plain_name;
use super::{BuildRequest, Helper, LeftOut, NativeBuild, NativeDirs, NativeError, CLIENT};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// FolaMC's record in a build. Only a finished build has one.
const RECORD: &str = "folamc-build.json";
/// An antivirus can hold new libraries for over half a minute.
const HELD_FOR: Duration = Duration::from_secs(180);

#[derive(Serialize, Deserialize)]
struct Record {
    engine: String,
    mods: Vec<RecordedMod>,
    left_out: Vec<LeftOut>,
    /// The version of Horizon's launcher that built it.
    builder: String,
}

#[derive(Serialize, Deserialize)]
struct RecordedMod {
    id: String,
    version: String,
    sha256: String,
}

/// The builder's result, checked and with its record written.
pub(super) struct Finished(PathBuf);

/// The finished build `name`.
pub fn find_build(dirs: &NativeDirs, name: &str) -> Option<NativeBuild> {
    if !is_plain_name(name) {
        return None;
    }
    let dir = dirs.builds.join(name);
    let record: Record = serde_json::from_slice(&fs::read(dir.join(RECORD)).ok()?).ok()?;
    let client = dir.join(CLIENT);
    client.is_file().then(|| NativeBuild {
        name: name.to_owned(),
        dir,
        client,
        left_out: record.left_out,
    })
}

/// Deletes the build `name`, for a new try or for its space.
pub fn remove_build(dirs: &NativeDirs, name: &str) -> Result<()> {
    ensure!(is_plain_name(name), "{name:?} is not a build");
    let dir = dirs.builds.join(name);
    ensure!(dir.join(RECORD).is_file(), "There is no build {name}");
    // Moved first: a build that is being played stays whole.
    let removed = dirs.builds.join(format!(".{name}.removed"));
    if removed.exists() {
        fs::remove_dir_all(&removed)?;
    }
    fs::rename(&dir, &removed)
        .with_context(|| format!("Could not remove {}: is it being played?", dir.display()))?;
    fs::remove_dir_all(&removed).with_context(|| format!("Could not remove {}", removed.display()))
}

pub(super) fn require_free(dirs: &NativeDirs, name: &str) -> Result<()> {
    let dir = dirs.builds.join(name);
    ensure!(
        dir.symlink_metadata().is_err(),
        "{} is in the way and is no finished build: move or delete it",
        dir.display()
    );
    Ok(())
}

pub(super) fn check(built: &Path, request: &BuildRequest, helper: &Helper) -> Result<Finished> {
    ensure!(built.join(CLIENT).is_file(), "The build has no {CLIENT}");
    let made = fs::read(built.join("native-mods.json")).context("The build has no record")?;
    let made: Value = serde_json::from_slice(&made).context("The build's record is damaged")?;
    ensure!(made["base"] == request.engine_version, "The build is for another engine");
    let left_out = rows(&made["left_out"]).map(left_out).collect::<Option<Vec<_>>>();
    let left_out = left_out.context("The build's record is damaged")?;

    let ids = |rows: &Value| -> BTreeSet<String> {
        self::rows(rows).filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
    };
    let (compiled, missing) = (ids(&made["mods"]), ids(&made["left_out"]));
    if compiled.is_empty() {
        let reasons: Vec<_> = left_out.iter().map(|left| format!("{}: {}", left.id, left.reason)).collect();
        bail!("None of the mods can be built for this engine\n{}", reasons.join("\n"));
    }
    let asked: BTreeSet<String> = request.mods.iter().map(|m| m.id.clone()).collect();
    ensure!(
        compiled.is_disjoint(&missing) && &compiled | &missing == asked,
        "The build does not have the mods it was asked for"
    );
    let record = Record {
        engine: request.engine_version.to_owned(),
        mods: request
            .mods
            .iter()
            .map(|m| RecordedMod { id: m.id.clone(), version: m.version.clone(), sha256: m.sha256.clone() })
            .collect(),
        left_out,
        builder: helper.version.clone(),
    };
    fs::write(built.join(RECORD), serde_json::to_vec_pretty(&record)?)?;
    Ok(Finished(built.to_owned()))
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// A row of the builder's `left_out`.
fn left_out(row: &Value) -> Option<LeftOut> {
    let with = row["with"].as_str().unwrap_or_default();
    let reason = match row["why"].as_str()? {
        "clash" => format!("it clashes with {with}"),
        "needs" => format!("it needs {with}, which was left out"),
        "unfit" | "newer" | "did-not-build" if !with.is_empty() => with.to_owned(),
        "did-not-build" => "it does not compile for this engine".into(),
        _ => "it was made for another engine version".into(),
    };
    Some(LeftOut {
        id: row["id"].as_str()?.to_owned(),
        version: row["version"].as_str().unwrap_or_default().to_owned(),
        reason,
    })
}

/// Moves the build in with one rename, so its folder is either whole or not
/// there.
pub(super) fn publish(
    Finished(built): Finished,
    dirs: &NativeDirs,
    name: &str,
    cancel: &AtomicBool,
) -> Result<NativeBuild, NativeError> {
    fs::create_dir_all(&dirs.builds).context("Could not make the folder for native builds")?;
    require_free(dirs, name)?;
    let dir = dirs.builds.join(name);
    let started = Instant::now();
    while let Err(error) = fs::rename(&built, &dir) {
        if !is_held(&error) || started.elapsed() > HELD_FOR {
            let error = anyhow::Error::new(error);
            return Err(error.context(format!("Could not move the build to {}", dir.display())).into());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(NativeError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    find_build(dirs, name).ok_or_else(|| NativeError::Failed("The finished build is damaged".into()))
}

/// Whether another program has a file of the folder open.
fn is_held(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}
