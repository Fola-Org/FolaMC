//! Horizon modpacks: `.hpack` from the index and FolaMC's `.hfmc`.
//!
//! A modpack always becomes an instance of its own, in a free folder. It is
//! put together in a staging folder and moved into place when complete, so
//! a failed install leaves nothing behind.
//!
//! `.sfmc`, the same for Sunrise, answers [`SUNRISE_NOT_YET`].
//!
//! Everything here blocks: call it from a background executor.

use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::config;
use crate::java::instances::{slugify, unique_instance_dir, InstanceConfig};
use crate::java::modpack::{write_zip, OutEntry};
use crate::rust::content::installed::{self, Entry, Record};
use crate::rust::content::package::{Archive, ModInfo, MOD_MANIFEST};
use crate::rust::content::{instance_config, instance_dir, switches, Checked, Progress, NEVER};
use crate::rust::instances;
use crate::rust::release::fetch::check_cancelled;
use crate::rust::release::TempFolder;
use crate::rust::index::{names, ContentKind, Index, Version, SUNRISE_NOT_YET};

mod files;
mod hfmc;
pub(crate) mod hpack;

use files::Role;

const MAX_ARCHIVE_BYTES: u64 = 640 << 20;

/// The modpack files a Rust instance deals with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackFormat {
    /// Horizon's own, as the index lists them.
    Hpack,
    /// FolaMC's, for Horizon.
    Hfmc,
    /// FolaMC's, for Sunrise.
    Sfmc,
}

impl PackFormat {
    /// From a file's extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "hpack" => Some(Self::Hpack),
            "hfmc" => Some(Self::Hfmc),
            "sfmc" => Some(Self::Sfmc),
            _ => None,
        }
    }

    fn of(path: &Path) -> Result<Self> {
        match Self::from_path(path) {
            Some(Self::Sfmc) => bail!(SUNRISE_NOT_YET),
            Some(format) => Ok(format),
            None => bail!("This is not a Horizon modpack (.hfmc or .hpack)."),
        }
    }
}

/// How to install a modpack.
#[derive(Clone, Copy, Debug, Default)]
pub struct PackOptions<'a> {
    /// None: the modpack's own name.
    pub name: Option<&'a str>,
    /// The instance group (folder) to create it in.
    pub group: Option<&'a str>,
    /// The Horizon version for a modpack that names none.
    pub engine_version: &'a str,
    /// The player accepted `content::NATIVE_MOD_WARNING` for the native
    /// mods the preview named. Without it they are installed turned off.
    pub allow_native: bool,
    /// Set it to stop the downloads; no instance is created then.
    pub cancel: Option<&'a AtomicBool>,
}

/// What a modpack file holds, to show before importing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackPreview {
    pub format: PackFormat,
    pub name: String,
    /// Empty for `.hfmc`.
    pub version: String,
    pub description: String,
    pub game_version: String,
    /// Empty when it names none.
    pub engine_version: String,
    /// How many mods and packs come from the index.
    pub from_index: usize,
    /// How many files are bundled.
    pub bundled: usize,
    /// The native mods in it: warn before `allow_native`.
    pub native_mods: Vec<String>,
}

/// The new instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackReport {
    /// Its folder relative to `rust/instances/`.
    pub rel: String,
    pub name: String,
    /// Native mods the pack wanted on, waiting for the player's permission.
    pub native_left_off: Vec<String>,
    /// `.hfmc` content that could not be installed, with the reason.
    pub missing: Vec<String>,
}

/// What an export takes along besides mods and packs.
#[derive(Clone, Copy, Debug)]
pub struct ExportOptions {
    pub mods: bool,
    pub resource_packs: bool,
    pub shader_packs: bool,
    /// Game and shader settings, and key binds.
    pub settings: bool,
    /// What mods saved (`config/`, `horizon-mods/.horizon-mod-data/`). Off
    /// by default: a login mod may keep a password there.
    pub mod_data: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mods: true,
            resource_packs: true,
            shader_packs: true,
            settings: true,
            mod_data: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportReport {
    pub path: PathBuf,
    /// Mods and packs that importing downloads from the index.
    pub referenced: usize,
    /// Files in the modpack itself.
    pub bundled: usize,
    /// Files that could not go in: taken down, too big, badly named, or a
    /// mod that can't be read.
    pub left_out: Vec<String>,
}

impl ExportOptions {
    /// Whether mods and packs of this kind go along.
    fn takes(&self, kind: ContentKind) -> bool {
        match kind {
            ContentKind::Mod | ContentKind::NativeMod => self.mods,
            ContentKind::ResourcePack => self.resource_packs,
            ContentKind::Shader | ContentKind::ShaderPack => self.shader_packs,
            ContentKind::DataPack | ContentKind::Modpack => false,
        }
    }

    fn takes_file(&self, path: &str) -> bool {
        match path.split('/').next() {
            Some(installed::RESOURCE_PACKS_DIR) => self.resource_packs,
            Some(installed::SHADERS_DIR) => self.shader_packs,
            _ => self.mods,
        }
    }
}

/// The native mods a modpack version of the index installs.
pub fn native_mods_of<'a>(index: &'a Index, version: &Version) -> Vec<&'a str> {
    version
        .requires
        .iter()
        .filter_map(|need| index.project(&need.id))
        .filter(|project| project.is_native())
        .map(|project| project.name.as_str())
        .collect()
}

/// Installs a modpack of the index as a new instance.
pub fn install_pack_blocking(
    index: &Index,
    id: &str,
    version: Option<&str>,
    game_version: &str,
    options: &PackOptions,
    progress: Progress,
) -> Result<PackReport> {
    let project = index
        .project(id)
        .filter(|project| project.kind == ContentKind::Modpack)
        .with_context(|| format!("The modpack {id} is not in the Horizon index."))?;
    let version = match version {
        Some(version) => project.version(version),
        None => index.newest_for(project, game_version),
    };
    let version = version
        .with_context(|| format!("{} has no version for Minecraft {game_version}.", project.name))?;
    if let Some(reason) = index.blocked(project, version, &version.game) {
        bail!(reason);
    }
    let cancel = options.cancel.unwrap_or(&NEVER);
    let pack = Checked::download(index, project, version, progress, cancel)?;
    install_hpack(index, &Archive::open(&pack.bytes)?, options, progress)
}

/// Reads a modpack file without installing anything.
pub fn preview_pack_blocking(index: &Index, path: &Path) -> Result<PackPreview> {
    let format = PackFormat::of(path)?;
    let bytes = read_archive(path)?;
    let archive = Archive::open(&bytes)?;
    if format == PackFormat::Hpack {
        let manifest = hpack::Manifest::read(&archive)?;
        let ids: Vec<&str> = manifest.mods.iter().map(|entry| entry.id.as_str()).collect();
        return Ok(PackPreview {
            format,
            version: manifest.version.clone(),
            description: manifest.description.clone(),
            game_version: manifest.game.clone(),
            engine_version: String::new(),
            from_index: ids.len(),
            bundled: hpack_overrides(&archive, &manifest)?.len(),
            native_mods: native_names(index, &ids),
            name: manifest.name,
        });
    }
    let manifest = hfmc::Manifest::read(&archive)?;
    let overrides = files::overrides(&archive, hfmc::MANIFEST)?;
    let ids: Vec<&str> = manifest.content.iter().map(|item| item.id.as_str()).collect();
    let mut native_mods = native_names(index, &ids);
    let bundled = bundled_mods(&archive, &overrides)?;
    native_mods.extend(bundled.into_iter().filter(|info| info.native).map(|info| info.name));
    Ok(PackPreview {
        format,
        version: String::new(),
        description: String::new(),
        from_index: ids.len(),
        bundled: overrides.len(),
        native_mods,
        name: manifest.name,
        game_version: manifest.game_version,
        engine_version: manifest.engine_version,
    })
}

fn native_names(index: &Index, ids: &[&str]) -> Vec<String> {
    ids.iter()
        .filter_map(|id| index.project(id))
        .filter(|project| project.is_native())
        .map(|project| project.name.clone())
        .collect()
}

/// Imports a `.hfmc` or `.hpack` file as a new instance.
pub fn import_pack_blocking(
    index: &Index,
    path: &Path,
    options: &PackOptions,
    progress: Progress,
) -> Result<PackReport> {
    let format = PackFormat::of(path)?;
    let bytes = read_archive(path)?;
    let archive = Archive::open(&bytes)?;
    match format {
        PackFormat::Hpack => install_hpack(index, &archive, options, progress),
        _ => install_hfmc(index, &archive, options, progress),
    }
}

fn read_archive(path: &Path) -> Result<Vec<u8>> {
    let shown = path.display();
    let size = std::fs::metadata(path).with_context(|| format!("reading {shown}"))?.len();
    ensure!(size <= MAX_ARCHIVE_BYTES, "The modpack is too big.");
    std::fs::read(path).with_context(|| format!("reading {shown}"))
}

fn hpack_overrides<'a>(archive: &'a Archive, manifest: &hpack::Manifest) -> Result<Vec<&'a str>> {
    let overrides = files::overrides(archive, hpack::MANIFEST)?;
    match overrides.iter().find(|path| !manifest.allows(path)) {
        Some(path) => bail!("The modpack holds {path:?}, which a modpack may not contain."),
        None => Ok(overrides),
    }
}

/// Every mod is pinned: one that is gone or taken down refuses the pack.
fn install_hpack(
    index: &Index,
    archive: &Archive,
    options: &PackOptions,
    progress: Progress,
) -> Result<PackReport> {
    let manifest = hpack::Manifest::read(archive)?;
    let overrides = hpack_overrides(archive, &manifest)?;
    let mut picks = Vec::new();
    for entry in &manifest.mods {
        let pick = find_pinned(index, &entry.id, &entry.version, &entry.sha256, &manifest.game)
            .map_err(|reason| anyhow::anyhow!("{} can't be installed. {reason}", manifest.name))?;
        ensure!(pick.0.kind.is_mod(), "{} lists {}, which is not a mod.", manifest.name, entry.id);
        picks.push(pick);
    }

    let staging = Staging::new()?;
    files::unpack(archive, &overrides, &staging.game(), hpack::MAX_OVERRIDE, hpack::MAX_OVERRIDES)?;
    for (project, version) in picks {
        let cancel = options.cancel.unwrap_or(&NEVER);
        let checked = Checked::download(index, project, version, progress, cancel)?;
        checked.place(&staging.0, None, Some(&manifest.id), Some(false), false)?;
    }
    let on = manifest.mods.iter().filter(|entry| entry.on).map(|entry| entry.id.clone()).collect();
    let native_left_off = switch_mods(&staging.0, &on, options.allow_native)?;
    let name = options.name.unwrap_or(&manifest.name);
    let config = new_config(name, &manifest.game, options.engine_version, &hfmc::Icon::default());
    check_cancelled(options.cancel.unwrap_or(&NEVER))?;
    let rel = staging.publish(&config, options.group)?;
    Ok(PackReport { rel, name: config.name, native_left_off, missing: Vec::new() })
}

/// Content that is no longer in the index is reported and left out: the
/// rest of the instance is still worth having.
fn install_hfmc(
    index: &Index,
    archive: &Archive,
    options: &PackOptions,
    progress: Progress,
) -> Result<PackReport> {
    let manifest = hfmc::Manifest::read(archive)?;
    let overrides = files::overrides(archive, hfmc::MANIFEST)?;
    // A mod this launcher can't read could be a native one in disguise.
    bundled_mods(archive, &overrides)?;

    let staging = Staging::new()?;
    files::unpack(archive, &overrides, &staging.game(), files::MAX_FILE, files::MAX_TOTAL)?;
    let mut missing = Vec::new();
    for item in &manifest.content {
        match find_pinned(index, &item.id, &item.version, &item.sha256, &manifest.game_version) {
            Ok((project, version)) => {
                let cancel = options.cancel.unwrap_or(&NEVER);
                let checked = Checked::download(index, project, version, progress, cancel)?;
                // The unpacked settings say which packs are on.
                let on = checked.is_switched_on(&staging.game())?;
                checked.place(&staging.0, None, None, Some(on), false)?;
            }
            Err(reason) => missing.push(reason),
        }
    }
    let on = manifest.enabled_mods.iter().cloned().collect();
    let native_left_off = switch_mods(&staging.0, &on, options.allow_native)?;
    let engine = match manifest.engine_version.as_str() {
        "" => options.engine_version,
        version => version,
    };
    let name = options.name.unwrap_or(&manifest.name);
    let config = new_config(name, &manifest.game_version, engine, &manifest.icon);
    check_cancelled(options.cancel.unwrap_or(&NEVER))?;
    let rel = staging.publish(&config, options.group)?;
    Ok(PackReport { rel, name: config.name, native_left_off, missing })
}

type Pinned<'a> = (&'a crate::rust::index::Project, &'a Version);

/// The version a modpack pins, or why it can't be had.
fn find_pinned<'a>(
    index: &'a Index,
    id: &str,
    version: &str,
    sha256: &str,
    game: &str,
) -> std::result::Result<Pinned<'a>, String> {
    if let Some(reason) = index.revoked_reason(id, sha256) {
        return Err(format!("{id} {version} was taken down: {reason}"));
    }
    let project = index.project(id);
    let found = project
        .and_then(|project| Some((project, project.version(version)?)))
        .filter(|(_, found)| found.file.sha256 == sha256)
        .ok_or_else(|| format!("{id} {version} is no longer in the Horizon index."))?;
    match index.blocked(found.0, found.1, game) {
        Some(reason) => Err(reason),
        None => Ok(found),
    }
}

/// The mods bundled under `overrides/`; every one must be readable.
fn bundled_mods(archive: &Archive, overrides: &[&str]) -> Result<Vec<ModInfo>> {
    let mut found = Vec::new();
    for path in overrides {
        let parts: Vec<&str> = path.split('/').collect();
        let full = format!("{}{path}", files::OVERRIDES);
        let info = match parts.as_slice() {
            [installed::MODS_DIR | installed::NATIVE_DIR, name]
                if name.to_ascii_lowercase().ends_with(".hmod") =>
            {
                ModInfo::from_package(&archive.read(&full, files::MAX_FILE)?)
            }
            [installed::MODS_DIR | installed::NATIVE_DIR, _, MOD_MANIFEST] => {
                String::from_utf8(archive.read(&full, files::MAX_FILE)?)
                    .map_err(Into::into)
                    .and_then(|text| ModInfo::parse(&text))
            }
            _ => continue,
        };
        found.push(info.with_context(|| format!("The modpack holds a mod that can't be read: {path}"))?);
    }
    Ok(found)
}

/// Gives every mod of a staged instance its switch and returns the native
/// ones that were wanted on but not allowed.
fn switch_mods(instance: &Path, wanted: &HashSet<String>, allow_native: bool) -> Result<Vec<String>> {
    let game = instance.join("minecraft");
    let mods = installed::list(instance)?.into_iter().filter(|item| item.kind.is_mod());
    let mods: Vec<(String, String, bool)> =
        mods.filter_map(|item| Some((item.id?, item.name, item.native))).collect();
    let native: HashSet<&str> =
        mods.iter().filter(|(_, _, native)| *native).map(|(id, _, _)| id.as_str()).collect();
    let mut left_off = Vec::new();
    for (id, name, is_native) in &mods {
        let held = !allow_native && native.contains(id.as_str());
        let on = wanted.contains(id);
        switches::set_mod(&game, id, on && !held)?;
        if on && held && *is_native {
            left_off.push(name.clone());
        }
    }
    Ok(left_off)
}

fn new_config(name: &str, game: &str, engine: &str, icon: &hfmc::Icon) -> InstanceConfig {
    InstanceConfig {
        icon_bg: icon.background.clone(),
        icon_symbol: icon.symbol.clone(),
        ..instances::new_config(name, game, engine, icon.seed)
    }
}

/// An instance being put together, deleted unless it is published.
struct Staging(PathBuf);

impl Staging {
    fn new() -> Result<Self> {
        let root = config::horizon_dir()?.join("staging");
        TempFolder::sweep(&root);
        let staging = Self(root.join(format!("{}{}", TempFolder::PREFIX, uuid::Uuid::new_v4())));
        std::fs::create_dir_all(staging.game()).context("creating the instance")?;
        Ok(staging)
    }

    fn game(&self) -> PathBuf {
        self.0.join("minecraft")
    }

    /// Moves it to a free folder and returns that folder's relative path.
    fn publish(self, config: &InstanceConfig, group: Option<&str>) -> Result<String> {
        let json = serde_json::to_string_pretty(config)?;
        std::fs::write(self.0.join("instance.json"), format!("{json}\n"))
            .context("writing instance.json")?;
        let base = config::rust_instances_dir()?;
        let root = match group.map(str::trim).filter(|group| !group.is_empty()) {
            Some(group) => {
                let root = base.join(group);
                let usable = names::is_segment(group) && !root.join("instance.json").exists();
                ensure!(usable, "{group:?} can't be used as a group.");
                root
            }
            None => base.clone(),
        };
        std::fs::create_dir_all(&root)?;
        let dir = self.move_into(&root, &folder_name(&config.name))?;
        let rel = dir.strip_prefix(&base)?.to_string_lossy().replace('\\', "/");
        tracing::info!("Created Rust instance '{}' at {rel}", config.name);
        Ok(rel)
    }

    /// Another import can take the name first, and Windows can briefly hold
    /// new files open: both pass on a later try.
    fn move_into(&self, root: &Path, name: &str) -> Result<PathBuf> {
        const TRIES: u32 = 10;
        let mut tries = 0;
        loop {
            let dir = unique_instance_dir(root, name);
            match std::fs::rename(&self.0, &dir) {
                Ok(()) => return Ok(dir),
                Err(e) if tries == TRIES => return Err(e).context("moving the instance into place"),
                Err(_) => tries += 1,
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder_name(name: &str) -> String {
    slugify(name).chars().take(60).collect()
}

/// Exports an instance as `.hfmc`. Content of the index is only referenced;
/// settings and files added by hand go in. Worlds (and the data packs in
/// them), servers, logs, screenshots and account data never do.
pub fn export_pack_blocking(rel: &str, dest: &Path, options: &ExportOptions) -> Result<ExportReport> {
    match PackFormat::of(dest)? {
        PackFormat::Hfmc => {}
        _ => bail!("A Horizon instance is exported as .hfmc."),
    }
    let instance = instance_dir(rel)?;
    let game = instance.join("minecraft");
    let record = Record::load(&instance)?;
    let packable = |entry: &&Entry| options.takes(entry.kind) && entry.is_unchanged(&game);
    let (taken_down, kept): (Vec<&Entry>, Vec<&Entry>) =
        record.entries.iter().filter(packable).partition(|entry| entry.revoked.is_some());

    let skip: HashSet<&str> =
        taken_down.iter().chain(&kept).map(|entry| entry.file.as_str()).collect();
    let unreadable = if options.mods { unreadable_mods(&game)? } else { Vec::new() };
    let mut collected = files::collect(&game, &|path, role| match role {
        Role::Settings => options.settings,
        Role::ModData => options.mod_data,
        Role::Content => {
            options.takes_file(path)
                && !skip.contains(path)
                && !unreadable.iter().any(|item| is_in(path, item))
        }
    })?;
    collected.left_out.extend(unreadable.iter().cloned());
    collected.left_out.extend(taken_down.iter().map(|entry| entry.file.clone()));

    let manifest = manifest_of(&instance, &kept, options.mods)?;
    let bundled = collected.entries.len();
    let mut entries = vec![OutEntry {
        name: hfmc::MANIFEST.to_owned(),
        bytes: serde_json::to_vec_pretty(&manifest)?,
    }];
    entries.append(&mut collected.entries);
    save_zip(&entries, dest)?;
    Ok(ExportReport {
        path: dest.to_path_buf(),
        referenced: kept.len(),
        bundled,
        left_out: collected.left_out,
    })
}

/// Mods an import could not check for native code, so it refuses them.
fn unreadable_mods(game: &Path) -> Result<Vec<String>> {
    let mods = installed::local_files(game)?.into_iter().filter(|(_, kind)| kind.is_mod());
    Ok(mods.map(|(file, _)| file).filter(|file| installed::read_mod(&game.join(file)).is_err()).collect())
}

fn is_in(path: &str, item: &str) -> bool {
    path.strip_prefix(item).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn manifest_of(instance: &Path, kept: &[&Entry], mods: bool) -> Result<hfmc::Manifest> {
    let content = kept
        .iter()
        .map(|entry| hfmc::Reference {
            id: entry.id.clone(),
            kind: entry.kind,
            version: entry.version.clone(),
            sha256: entry.sha256.clone(),
        })
        .collect();
    let enabled = installed::list(instance)?
        .into_iter()
        .filter(|item| mods && item.kind.is_mod() && item.enabled == Some(true) && item.revoked.is_none())
        .filter_map(|item| item.id)
        .collect();
    Ok(hfmc::Manifest::of(&instance_config(instance)?, content, enabled))
}

/// Writes beside `dest` first, so a failed export never replaces a file.
fn save_zip(entries: &[OutEntry], dest: &Path) -> Result<()> {
    let part = dest.with_file_name(format!(".{}.part", uuid::Uuid::new_v4()));
    let saved = write_zip(entries, &part).and_then(|()| {
        std::fs::rename(&part, dest).with_context(|| format!("saving {}", dest.display()))
    });
    if saved.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    saved
}
