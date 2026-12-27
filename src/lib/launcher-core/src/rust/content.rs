//! Installing mods, shaders and packs from the index into an instance.
//!
//! An instance is addressed by its folder relative to `rust/instances/`
//! (`"<name>"` or `"<group>/<name>"`); its game folder is
//! `<instance>/minecraft`. Files go where Horizon reads them:
//!
//! | Kind | Folder | Switch |
//! | :--- | :--- | :--- |
//! | Mod | `horizon-mods/<id>.hmod` | `horizon-mods.txt` |
//! | Native mod | `horizon-native-mods/<id>.hmod` | `horizon-mods.txt` |
//! | Shader pack | `shaderpacks/` | `horizon-graphics.txt` |
//! | Resource pack | `resourcepacks/` | `options.txt` |
//! | Data pack | `saves/<world>/datapacks/` | in the game |
//!
//! Everything here blocks: call it from a background executor. Change an
//! instance only while its game is closed.

use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::config;
use crate::java::instances::InstanceConfig;
use crate::java::modinstall;
use crate::rust::index::semver::SemVer;
use crate::rust::index::{
    download_file, names, write_atomic, ContentKind, Index, Pick, Project, Provider, Version,
};

mod catalog;
pub(crate) mod installed;
mod local;
mod needs;
pub(crate) mod package;
pub(crate) mod switches;

pub use installed::InstalledContent;
use installed::{Entry, Record};
pub use catalog::{
    find_catalog_updates_blocking, install_catalog_pack_blocking, pack_games,
    update_catalog_pack_blocking, CatalogUpdate,
};
pub use local::add_file_blocking;
pub use needs::{dependents_blocking, plan_blocking, PlannedContent};

/// Show this before a native mod is allowed to run.
pub const NATIVE_MOD_WARNING: &str = "Native mods run with full access to your computer. \
    Only turn on native mods from authors you trust.";

/// `(what, bytes done, bytes in total)`.
pub type Progress<'a> = &'a dyn Fn(&str, u64, u64);

/// What to install.
#[derive(Clone, Copy, Debug, Default)]
pub struct InstallRequest<'a> {
    pub id: &'a str,
    /// None: the newest version for the instance's Minecraft version.
    pub version: Option<&'a str>,
    /// The folder of the world a data pack goes into.
    pub world: Option<&'a str>,
    /// The player accepted [`NATIVE_MOD_WARNING`]. Without it native mods
    /// are installed turned off.
    pub allow_native: bool,
    /// Set it to stop the downloads; nothing is installed then.
    pub cancel: Option<&'a AtomicBool>,
}

/// For actions that can't be cancelled.
pub(crate) static NEVER: AtomicBool = AtomicBool::new(false);

/// A newer version of installed content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentUpdate {
    /// [`InstalledContent::file`].
    pub file: String,
    pub id: String,
    pub name: String,
    pub installed: String,
    pub newest: String,
    pub native: bool,
}

/// `<rust instances>/<rel>`, refused when it leaves the instances folder.
pub(crate) fn instance_dir(rel: &str) -> Result<PathBuf> {
    let dir = config::rust_instances_dir()?.join(names::relative_path(rel)?);
    ensure!(dir.join("instance.json").is_file(), "The instance {rel} no longer exists.");
    Ok(dir)
}

/// The folder Horizon plays in, its `--game-dir`.
pub fn game_dir(rel: &str) -> Result<PathBuf> {
    Ok(instance_dir(rel)?.join("minecraft"))
}

pub(crate) fn instance_config(instance: &Path) -> Result<InstanceConfig> {
    let raw = std::fs::read(instance.join("instance.json")).context("reading instance.json")?;
    serde_json::from_slice(&raw).context("instance.json could not be read")
}

/// One change to installed content at a time.
fn lock() -> MutexGuard<'static, ()> {
    static CHANGES: Mutex<()> = Mutex::new(());
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Installs a project and the mods it needs, and returns what was put in
/// place, the requested one last. A new mod is turned on (a native one only
/// with `allow_native`); an updated one keeps its switch; packs stay off
/// until [`set_enabled_blocking`].
pub fn install_blocking(
    index: &Index,
    rel: &str,
    request: &InstallRequest,
    progress: Progress,
) -> Result<Vec<InstalledContent>> {
    let instance = instance_dir(rel)?;
    let game_version = instance_config(&instance)?.game_version;
    let project = index
        .project(request.id)
        .with_context(|| format!("{} is not in the Horizon index.", request.id))?;
    ensure!(
        project.kind != ContentKind::Modpack,
        "A modpack is installed as an instance of its own."
    );
    let version = pick_version(index, project, request.version, &game_version)?;
    let plan = || plan_install(index, &instance, project, version, &game_version, request);

    // Everything is downloaded and checked before the instance changes.
    // Other changes may happen meanwhile, so the plan is made again after.
    let cancel = request.cancel.unwrap_or(&NEVER);
    let mut checked = Vec::new();
    for (project, version) in plan()? {
        checked.push(Checked::download(index, project, version, progress, cancel)?);
    }
    let _changes = lock();
    let again = plan()?;
    let same = again.len() == checked.len()
        && again.iter().zip(&checked).all(|((project, version), item)| {
            project.id == item.project.id && version.version == item.version.version
        });
    ensure!(same, "The instance changed during the download. Try again.");
    let mut placed = Vec::new();
    for item in &checked {
        let world = world_for(item.project, request);
        placed.push(item.place(&instance, world, None, None, request.allow_native)?);
    }
    Ok(placed)
}

fn world_for<'a>(project: &Project, request: &InstallRequest<'a>) -> Option<&'a str> {
    request.world.filter(|_| project.kind == ContentKind::DataPack)
}

/// What an install would place, once nothing stands in the way of any of it.
fn plan_install<'a>(
    index: &'a Index,
    instance: &Path,
    project: &'a Project,
    version: &'a Version,
    game_version: &str,
    request: &InstallRequest,
) -> Result<Vec<Pick<'a>>> {
    let game = instance.join("minecraft");
    let record = Record::load(instance)?;
    let present = |id: &str| {
        let entry = record.find(id, None)?;
        game.join(&entry.file).is_file().then(|| entry.version.clone())
    };
    let plan = index.install_plan(project, version, game_version, &present)?;
    for (project, version) in &plan {
        ensure_no_step_back(&record, project, version, project.id == request.id)?;
        let file = destination(project, version, &game, world_for(project, request))?;
        ensure_free(project, &game, &record, &file)?;
    }
    Ok(plan)
}

fn pick_version<'a>(
    index: &'a Index,
    project: &'a Project,
    wanted: Option<&str>,
    game_version: &str,
) -> Result<&'a Version> {
    if let Some(wanted) = wanted {
        return project
            .version(wanted)
            .with_context(|| format!("{} {wanted} is not in the Horizon index.", project.name));
    }
    index.newest_for(project, game_version).with_context(|| {
        project
            .versions
            .first()
            .and_then(|newest| index.blocked(project, newest, game_version))
            .unwrap_or_else(|| {
                format!("{} has no version for Minecraft {game_version}.", project.name)
            })
    })
}

/// Replacing a dependency with an older version can lose what worlds hold.
fn ensure_no_step_back(record: &Record, project: &Project, version: &Version, asked: bool) -> Result<()> {
    let Some(entry) = record.find(&project.id, None).filter(|_| !asked) else {
        return Ok(());
    };
    ensure!(
        !is_newer(project, &entry.version, &version.version),
        "This needs {} {}, but the newer {} is installed.",
        project.name,
        version.version,
        entry.version
    );
    Ok(())
}

/// Whether version `a` of the project is newer than `b`.
fn is_newer(project: &Project, a: &str, b: &str) -> bool {
    if let (Some(a), Some(b)) = (SemVer::parse(a), SemVer::parse(b)) {
        return a > b;
    }
    let place = |wanted: &str| project.versions.iter().position(|v| v.version == wanted);
    matches!((place(a), place(b)), (Some(a), Some(b)) if a < b)
}

/// A downloaded file that passed every check.
pub(crate) struct Checked<'a> {
    pub project: &'a Project,
    pub version: &'a Version,
    pub bytes: Vec<u8>,
}

impl<'a> Checked<'a> {
    pub(crate) fn download(
        index: &Index,
        project: &'a Project,
        version: &'a Version,
        progress: Progress,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let total = version.file.size;
        progress(&project.name, 0, total);
        let report = |done| progress(&project.name, done, total);
        let bytes = download_file(&index.endpoints, &version.file, &report, cancel)?;
        package::check(index, project, version, &bytes)?;
        Ok(Self { project, version, bytes })
    }

    /// Puts the file into the instance and records it. `on` overrides the
    /// switch a new mod gets.
    pub(crate) fn place(
        &self,
        instance: &Path,
        world: Option<&str>,
        pack: Option<&str>,
        on: Option<bool>,
        allow_native: bool,
    ) -> Result<InstalledContent> {
        let game = instance.join("minecraft");
        let record = Record::load(instance)?;
        let file = destination(self.project, self.version, &game, world)?;
        let old = record.find(&self.project.id, world).cloned();
        ensure_free(self.project, &game, &record, &file)?;
        let was_on = match &old {
            Some(old) => installed::from_entry(&game, old)?.enabled,
            None => None,
        };

        let kind = self.project.kind;
        let entry = self.entry(&file, pack);
        let on = on.or(was_on).unwrap_or(kind.is_mod()) && (allow_native || !self.project.is_native());
        if !on {
            // First, so new native code is never there and still switched on.
            installed::switch(&game, kind, Some(&entry.id), &file, false)?;
        }
        write_atomic(&game.join(names::relative_path(&file)?), &self.bytes)?;
        record.with(entry.clone()).save(instance)?;
        if let Some(old) = old.filter(|old| old.file != file) {
            installed::switch(&game, old.kind, Some(&old.id), &old.file, false)?;
            remove_file(&game.join(&old.file))?;
        }
        if on {
            installed::switch(&game, kind, Some(&entry.id), &file, true)?;
        }
        installed::from_entry(&game, &entry)
    }

    /// Whether the settings already there turn it on.
    pub(crate) fn is_switched_on(&self, game: &Path) -> Result<bool> {
        let file = destination(self.project, self.version, game, None)?;
        let entry = self.entry(&file, None);
        Ok(installed::from_entry(game, &entry)?.enabled == Some(true))
    }

    fn entry(&self, file: &str, pack: Option<&str>) -> Entry {
        Entry {
            file: file.to_owned(),
            provider: Provider::Horizon,
            id: self.project.id.clone(),
            kind: self.project.kind,
            name: self.project.name.clone(),
            version: self.version.version.clone(),
            sha256: self.version.file.sha256.clone(),
            signed: self.project.is_signed(),
            pack: pack.map(str::to_owned),
            revoked: None,
        }
    }
}

fn destination(
    project: &Project,
    version: &Version,
    game: &Path,
    world: Option<&str>,
) -> Result<String> {
    let (id, name) = (&project.id, &version.file.name);
    Ok(match project.kind {
        ContentKind::Mod => format!("{}/{id}.hmod", installed::MODS_DIR),
        ContentKind::NativeMod => format!("{}/{id}.hmod", installed::NATIVE_DIR),
        ContentKind::ResourcePack => format!("{}/{name}", installed::RESOURCE_PACKS_DIR),
        ContentKind::Shader | ContentKind::ShaderPack => {
            format!("{}/{name}", installed::SHADERS_DIR)
        }
        ContentKind::DataPack => {
            let world = world.context("Pick the world this data pack goes into.")?;
            let safe = names::is_segment(world) && game.join("saves").join(world).is_dir();
            ensure!(safe, "The world {world:?} is not in this instance.");
            format!("{}/{name}", installed::data_pack_dir(world))
        }
        ContentKind::Modpack => bail!("A modpack is installed as an instance of its own."),
    })
}

/// Never writes over a file someone else put there, and never adds a mod
/// the player already has by hand.
fn ensure_free(project: &Project, game: &Path, record: &Record, file: &str) -> Result<()> {
    let ours = record.at(file).filter(|entry| entry.id == project.id);
    let is_there = std::fs::symlink_metadata(game.join(file)).is_ok();
    ensure!(
        ours.is_some() || !is_there,
        "{file} already exists and was not installed from Horizon. Remove or rename it first."
    );
    ensure!(
        !is_there || ours.is_some_and(|entry| entry.is_unchanged(game)),
        "{file} was changed by hand. Delete it first to install it again."
    );
    if !project.kind.is_mod() {
        return Ok(());
    }
    let twin = installed::local_files(game)?
        .into_iter()
        .filter(|(other, kind)| kind.is_mod() && record.at(other).is_none())
        .find(|(other, _)| {
            installed::read_mod(&game.join(other)).is_ok_and(|info| info.id == project.id)
        });
    if let Some((other, _)) = twin {
        bail!("{} is already there as {other}. Remove that file first.", project.name);
    }
    Ok(())
}

fn remove_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Every mod and pack in the instance, the ones added by hand included.
pub fn list_installed_blocking(rel: &str) -> Result<Vec<InstalledContent>> {
    installed::list(&instance_dir(rel)?)
}

fn find_installed(instance: &Path, file: &str) -> Result<InstalledContent> {
    installed::list(instance)?
        .into_iter()
        .find(|item| item.file == file)
        .with_context(|| format!("{file} is no longer in this instance."))
}

/// Turns content on or off. Ask with [`NATIVE_MOD_WARNING`] before turning
/// on a native mod.
pub fn set_enabled_blocking(rel: &str, file: &str, on: bool) -> Result<()> {
    let instance = instance_dir(rel)?;
    let _changes = lock();
    let item = find_installed(&instance, file)?;
    if let Some(reason) = item.revoked.as_ref().filter(|_| on) {
        bail!("{} was taken down: {reason}", item.name);
    }
    let game = instance.join("minecraft");
    let switched = installed::switch(&game, item.kind, item.id.as_deref(), &item.file, on)?;
    ensure!(switched, "{} can't be turned on or off here.", item.name);
    Ok(())
}

/// Turns content off and deletes it, whoever added it. Mods it needed stay.
pub fn remove_blocking(rel: &str, file: &str) -> Result<()> {
    let instance = instance_dir(rel)?;
    let _changes = lock();
    let item = find_installed(&instance, file)?;
    let game = instance.join("minecraft");
    if item.enabled == Some(true) {
        installed::switch(&game, item.kind, item.id.as_deref(), &item.file, false)?;
    }
    let path = game.join(&item.file);
    let is_folder = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
    if is_folder {
        std::fs::remove_dir_all(&path).with_context(|| format!("removing {}", path.display()))?;
    } else {
        remove_file(&path)?;
    }
    if item.kind == ContentKind::ResourcePack && item.provider.is_none() {
        modinstall::forget_origin_blocking(&instance, installed::file_name(&item.file))?;
    }
    let record = Record::load(&instance)?;
    match record.at(&item.file) {
        Some(entry) => record.without(&entry.id, entry.world()).save(&instance),
        None => Ok(()),
    }
}

/// Newer versions for the instance's Minecraft version. Leaves out what a
/// modpack pins and files changed by hand.
pub fn find_updates_blocking(index: &Index, rel: &str) -> Result<Vec<ContentUpdate>> {
    let instance = instance_dir(rel)?;
    let game = instance.join("minecraft");
    let game_version = instance_config(&instance)?.game_version;
    let record = Record::load(&instance)?;
    let updates = record.entries.iter().filter(|entry| entry.pack.is_none()).filter_map(|entry| {
        let project = index.project(&entry.id)?;
        let newest = index.newest_for(project, &game_version)?;
        let newer = is_newer(project, &newest.version, &entry.version);
        (newer && entry.is_unchanged(&game)).then(|| ContentUpdate {
            file: entry.file.clone(),
            id: entry.id.clone(),
            name: project.name.clone(),
            installed: entry.version.clone(),
            newest: newest.version.clone(),
            native: project.is_native(),
        })
    });
    Ok(updates.collect())
}

/// Installs an update found by [`find_updates_blocking`], keeping the
/// switch. `allow_native` as in [`InstallRequest`]: the new version of a
/// native mod is new code.
pub fn update_blocking(
    index: &Index,
    rel: &str,
    update: &ContentUpdate,
    allow_native: bool,
    progress: Progress,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<InstalledContent>> {
    let instance = instance_dir(rel)?;
    let record = Record::load(&instance)?;
    let entry = record
        .at(&update.file)
        .with_context(|| format!("{} is no longer in this instance.", update.name))?;
    ensure!(
        entry.is_unchanged(&instance.join("minecraft")),
        "{} was changed by hand, so it was not updated.",
        update.name
    );
    let request = InstallRequest {
        id: &update.id,
        version: Some(&update.newest),
        world: entry.world(),
        allow_native,
        cancel,
    };
    install_blocking(index, rel, &request, progress)
}

/// Turns off installed content the index took down and returns it with the
/// reasons, for the player to see. Data packs are only named: they are
/// switched in the game. Call it after loading the index and before playing.
pub fn turn_off_revoked_blocking(index: &Index, rel: &str) -> Result<Vec<InstalledContent>> {
    let instance = instance_dir(rel)?;
    let game = instance.join("minecraft");
    let _changes = lock();
    let record = Record::load(&instance)?;
    let entries: Vec<Entry> = record
        .entries
        .iter()
        .map(|entry| Entry {
            revoked: index.revoked_reason(&entry.id, &entry.sha256).map(str::to_owned),
            ..entry.clone()
        })
        .collect();
    let mut turned_off = Vec::new();
    for entry in entries.iter().filter(|entry| entry.revoked.is_some()) {
        installed::switch(&game, entry.kind, Some(&entry.id), &entry.file, false)?;
        turned_off.push(installed::from_entry(&game, entry)?);
    }
    if entries != record.entries {
        Record { entries }.save(&instance)?;
    }
    Ok(turned_off)
}
