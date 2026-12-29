//! What the builder finds in its data folder: the engine as an installed
//! version, the prepared files it asks for, and the mods to build.
//!
//! The engine's link (about 300 MB in thousands of files) is made once and
//! kept: a later build of the same engine finds it in place and only
//! adds what changed, so the build starts at once instead of after a
//! re-link. Only the builder's own output (`versions/native-*`) and the
//! work folder are cleared between builds.

use super::mods::{is_plain_name, sha256};
use super::{BuildRequest, NativeDirs, NativeMod, CLIENT};
use crate::java::javamanager::extract_zip;
use anyhow::{ensure, Context, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Emptied again when dropped — its work folder and the builder's output
/// builds, but not the engine's link, the builder's toolchain or its
/// caches. The builder's saved settings go too: they would remember the
/// user's consent.
pub(super) struct Workspace {
    home: PathBuf,
    work: PathBuf,
}

impl Workspace {
    pub(super) fn prepare(request: &BuildRequest, dirs: &NativeDirs) -> Result<Self> {
        let version = request.engine_version;
        ensure!(is_plain_name(version), "{version:?} is not a Horizon version");
        let client = request.engine_dir.join(CLIENT);
        ensure!(client.is_file(), "The engine is not downloaded: {} is missing", client.display());

        let workspace = Self { home: dirs.tools.join("home"), work: dirs.tools.join("work") };
        workspace.clear()?;
        fs::create_dir_all(&workspace.home)?;
        let base = workspace.home.join("versions").join(version);
        // Already linked by an earlier build: only what changed is added.
        link_dir(request.engine_dir, &base).context("Could not hand the engine to the builder")?;
        copy_prepared(request.resources_dir, &base)?;
        for native_mod in request.mods {
            workspace.unpack(native_mod)?;
        }
        fs::write(base.join(".installed"), "")?;
        Ok(workspace)
    }

    pub(super) fn home(&self) -> &Path {
        &self.home
    }

    pub(super) fn mods(&self) -> PathBuf {
        self.work.join("mods")
    }

    /// The builder's own log, with the compiler's output. It is elsewhere when
    /// the path here has a space or other letters than English ones.
    pub(super) fn helper_log(&self) -> PathBuf {
        self.home.join("native").join("build.log")
    }

    /// The one finished build in the builder's versions.
    pub(super) fn built(&self) -> Result<PathBuf> {
        let versions = self.home.join("versions");
        let mut built = fs::read_dir(&versions)?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("native-"))
            .map(|entry| entry.path())
            .filter(|dir| dir.join(".installed").is_file());
        built.next().context("The builder ended without a finished build")
    }

    /// Builds the copy whose hash was checked, not a file that may still change.
    fn unpack(&self, native_mod: &NativeMod) -> Result<()> {
        let id = &native_mod.id;
        let data = fs::read(&native_mod.path).with_context(|| format!("Could not read the mod {id}"))?;
        ensure!(sha256(&data) == native_mod.sha256, "The mod {id} changed since it was checked");
        let dir = self.mods().join(id);
        fs::create_dir_all(&dir)?;
        let archive = self.work.join(format!("{id}.hmod"));
        fs::write(&archive, data)?;
        extract_zip(&archive, &dir).with_context(|| format!("Could not unpack the mod {id}"))
    }

    fn clear(&self) -> Result<()> {
        self.forget_consent()?;
        remove_dir(&self.work).with_context(|| format!("Could not clear {}", self.work.display()))?;
        // The builder's finished builds in its versions folder — never the
        // engine's own link beside them, which the next build uses again.
        let versions = self.home.join("versions");
        for entry in fs::read_dir(&versions).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("native-") {
                remove_dir(&entry.path())
                    .with_context(|| format!("Could not clear {}", entry.path().display()))?;
            }
        }
        Ok(())
    }

    fn forget_consent(&self) -> Result<()> {
        for entry in fs::read_dir(&self.home).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ["settings.json", "instances.json"].iter().any(|kept| name.contains(kept)) {
                fs::remove_file(entry.path())
                    .with_context(|| format!("Could not remove {}", entry.path().display()))?;
            }
        }
        Ok(())
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = self.clear() {
            tracing::warn!("Native mod builder: {error:#}");
        }
    }
}

/// A compiler that was just ended can hold its files a moment longer.
fn remove_dir(dir: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    while dir.exists() {
        match fs::remove_dir_all(dir) {
            Err(error) if tries == 10 => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
            Ok(()) => {}
        }
        tries += 1;
    }
    Ok(())
}

/// Copies nothing where the disk can link: an engine is about 300 MB.
/// A file already in place, as long as its source and no older, is left
/// alone — that is the whole point of keeping the link between builds.
fn link_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        // Marks and leftovers, never part of an engine.
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (source, target) = (entry.path(), to.join(name));
        if entry.file_type()?.is_dir() {
            link_dir(&source, &target)?;
        } else if is_in_place(&source, &target) {
            continue;
        } else {
            // A changed file replaces its old link or copy.
            let _ = fs::remove_file(&target);
            if fs::hard_link(&source, &target).is_err() {
                fs::copy(&source, &target).with_context(|| source.display().to_string())?;
            }
        }
    }
    Ok(())
}

/// Whether `target` already is `source`: the same length, and made no
/// earlier than it.
fn is_in_place(source: &Path, target: &Path) -> bool {
    let (Ok(source), Ok(target)) = (source.metadata(), target.metadata()) else {
        return false;
    };
    if !target.is_file() || source.len() != target.len() {
        return false;
    }
    match (source.modified(), target.modified()) {
        (Ok(source), Ok(target)) => source <= target,
        _ => false,
    }
}

/// The builder refuses an engine whose game files are not prepared. It looks
/// at the tables on top only; the build does not use the rest.
fn copy_prepared(resources: &Path, base: &Path) -> Result<()> {
    for name in ["horizon-resources.json", "registries.json"] {
        ensure!(
            resources.join(name).is_file(),
            "The game files of this engine are not ready: prepare them first"
        );
    }
    let lock = fs::read(base.join("research-lock.json")).context("The engine has no research-lock.json")?;
    let lock: serde_json::Value = serde_json::from_slice(&lock).context("research-lock.json is damaged")?;
    let version = lock["minecraft"]["version"].as_str().unwrap_or_default();
    ensure!(is_plain_name(version), "research-lock.json names no Minecraft version");
    let to = base.join(".local").join("horizon-client").join(version);
    fs::create_dir_all(&to)?;
    for entry in fs::read_dir(resources)?.flatten() {
        if entry.path().extension().is_some_and(|extension| extension == "json") {
            fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

pub(super) struct BuildLog(fs::File);

impl BuildLog {
    pub(super) fn create(path: &Path) -> Result<Self> {
        let file = fs::File::create(path).with_context(|| format!("Could not write {}", path.display()))?;
        Ok(Self(file))
    }

    pub(super) fn line(&mut self, text: &str) {
        let _ = writeln!(self.0, "{text}");
    }

    pub(super) fn append(&mut self, path: &Path) {
        if let Ok(mut other) = fs::File::open(path) {
            self.line("");
            let _ = std::io::copy(&mut other, &mut self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_in_place, link_dir};
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("folamc-link-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &std::path::Path, text: &str, ago: Duration) {
        fs::write(path, text).unwrap();
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - ago).unwrap();
    }

    /// An engine linked once is left alone the second time; a file the
    /// engine changed since (the same length, a newer time) is linked anew.
    #[test]
    fn a_kept_link_only_takes_what_changed() {
        let dir = scratch("kept");
        let (from, to) = (dir.join("engine"), dir.join("versions").join("nightly"));
        fs::create_dir_all(from.join("assets")).unwrap();
        write(&from.join("horizon-client"), "client", Duration::from_secs(100));
        write(&from.join("assets").join("index.json"), "{\"a\":1}", Duration::from_secs(100));
        link_dir(&from, &to).unwrap();
        let linked = fs::read_to_string(to.join("assets").join("index.json")).unwrap();

        // The same engine again: nothing is touched.
        link_dir(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("assets").join("index.json")).unwrap(), linked);

        // The engine changed a file in place (same length, newer).
        write(&from.join("assets").join("index.json"), "{\"b\":2}", Duration::from_secs(0));
        link_dir(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("assets").join("index.json")).unwrap(), "{\"b\":2}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_is_in_place_only_when_the_same_and_no_older() {
        let dir = scratch("place");
        let (source, target) = (dir.join("source"), dir.join("target"));
        write(&source, "same", Duration::from_secs(0));
        write(&target, "same", Duration::from_secs(100));
        assert!(!is_in_place(&source, &target), "the target is older than its source");
        write(&target, "same", Duration::from_secs(0));
        assert!(is_in_place(&source, &target));
        write(&target, "other", Duration::from_secs(0));
        assert!(!is_in_place(&source, &target), "another length is another file");
        assert!(!is_in_place(&source, &dir.join("missing")));
        let _ = fs::remove_dir_all(&dir);
    }
}
