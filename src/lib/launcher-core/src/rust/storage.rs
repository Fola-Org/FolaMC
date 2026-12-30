//! What the Rust engine keeps on disk: the downloaded engines, the game files
//! prepared for them and the native builds. Sizes, who needs them, and
//! removing them. Every call here blocks: use a background executor.

use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::config;
use crate::java::instances::InstanceConfig;
use crate::rust::release::{engine_root, is_folder_name, rename, Engine};
use crate::rust::{native, prepare};

const REMOVED: &str = ".removed";
const PARTIAL: &str = ".partial";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredKind {
    /// A downloaded engine version.
    Engine,
    /// Game files prepared for one Minecraft version.
    Prepared,
    /// A game built with native mods.
    Native,
}

/// An instance that plays with a stored folder.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    /// `<name>` or `<group>/<name>`.
    pub rel: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredFolder {
    pub kind: StoredKind,
    pub name: String,
    pub bytes: u64,
    /// When it was downloaded or made.
    pub created: Option<SystemTime>,
    pub users: Vec<User>,
    /// Nothing installed plays with it: [`clean_up`] removes it. Never set for
    /// an engine, which the player downloaded on purpose.
    pub is_leftover: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RustStorage {
    /// Newest version first.
    pub engines: Vec<StoredFolder>,
    pub prepared: Vec<StoredFolder>,
    pub natives: Vec<StoredFolder>,
    /// The native mod builder with its toolchain and caches.
    pub builder_bytes: u64,
    /// Instances whose `instance.json` cannot be read, so nobody knows what
    /// they play with.
    pub unreadable: Vec<String>,
}

/// Where everything is.
#[derive(Clone, Debug)]
pub struct StorageDirs {
    pub instances: PathBuf,
    pub engines: PathBuf,
    pub prepared: PathBuf,
    pub natives: PathBuf,
    pub builder: PathBuf,
}

impl StorageDirs {
    pub fn of_launcher() -> Result<Self> {
        let native = native::NativeDirs::of_launcher()?;
        Ok(Self {
            instances: config::rust_instances_dir()?,
            // The folder the engine is installed into — on Android the launcher's own storage.
            engines: engine_root()?,
            prepared: config::rust_prepared_engine_dir()?,
            natives: native.builds,
            builder: native.tools,
        })
    }

    fn of_kind(&self, kind: StoredKind) -> &Path {
        match kind {
            StoredKind::Engine => &self.engines,
            StoredKind::Prepared => &self.prepared,
            StoredKind::Native => &self.natives,
        }
    }
}

struct Instance {
    user: User,
    engine: String,
    minecraft: String,
}

/// Who needs what, without the sizes.
struct Usage {
    instances: Vec<Instance>,
    unreadable: Vec<String>,
    /// Each installed engine with its Minecraft version, `None` when the
    /// engine does not tell.
    engines: Vec<(String, Option<String>)>,
}

impl Usage {
    fn read(dirs: &StorageDirs) -> Result<Self> {
        let (instances, unreadable) = read_instances(&dirs.instances)?;
        let engines = folder_names(&dirs.engines)?
            .into_iter()
            .map(|version| {
                let minecraft = minecraft_of(&dirs.engines, &version);
                (version, minecraft)
            })
            .collect();
        Ok(Self { instances, unreadable, engines })
    }

    fn minecraft_of(&self, version: &str) -> Option<&str> {
        let (_, minecraft) = self.engines.iter().find(|(engine, _)| engine == version)?;
        minecraft.as_deref()
    }

    fn users(&self, kind: StoredKind, name: &str) -> Vec<User> {
        let plays_with = |instance: &Instance| match kind {
            StoredKind::Engine => instance.engine == name,
            StoredKind::Native => native_engine(name) == Some(&instance.engine),
            StoredKind::Prepared => match parse_prepared(name) {
                Some((_, Some(engine))) => instance.engine == engine,
                Some((minecraft, None)) => {
                    instance.minecraft == minecraft
                        || self.minecraft_of(&instance.engine) == Some(minecraft)
                }
                None => false,
            },
        };
        self.instances
            .iter()
            .filter(|instance| plays_with(instance))
            .map(|instance| instance.user.clone())
            .collect()
    }

    /// Is it certain that nothing plays with the folder?
    fn is_leftover(&self, kind: StoredKind, name: &str) -> bool {
        if !self.unreadable.is_empty() || !self.users(kind, name).is_empty() {
            return false;
        }
        match kind {
            StoredKind::Engine => false,
            StoredKind::Native => native_engine(name).is_some(),
            StoredKind::Prepared => match parse_prepared(name) {
                Some((_, Some(own))) => self.engines.iter().all(|(engine, _)| engine != own),
                Some((minecraft, None)) => self.engines.iter().all(|(_, plays)| {
                    plays.as_deref().is_some_and(|plays| plays != minecraft)
                }),
                None => false,
            },
        }
    }
}

/// The Minecraft version of an installed engine, from its lock file.
fn minecraft_of(engines: &Path, version: &str) -> Option<String> {
    let engine = Engine { version: version.into(), dir: engines.join(version) };
    let lock: serde_json::Value =
        serde_json::from_slice(&std::fs::read(engine.lock_file()).ok()?).ok()?;
    Some(lock.pointer("/minecraft/version")?.as_str()?.to_string())
}

/// The Minecraft version of a prepared folder and, when it is not shared, its
/// engine: `<minecraft>-s<schema>-o<output version>[-<engine>]`.
fn parse_prepared(name: &str) -> Option<(&str, Option<&str>)> {
    let number = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    name.match_indices("-s").find_map(|(at, _)| {
        let rest = &name[at + 2..];
        let schema = number(rest);
        let rest = rest[schema..].strip_prefix("-o")?;
        let output = number(rest);
        if at == 0 || schema == 0 || output == 0 {
            return None;
        }
        match &rest[output..] {
            "" => Some((&name[..at], None)),
            engine => Some((&name[..at], Some(engine.strip_prefix('-')?))),
        }
    })
}

/// The engine of a native build: `<engine>-<16 hex digits>`.
fn native_engine(name: &str) -> Option<&str> {
    let (engine, key) = name.rsplit_once('-')?;
    (key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(engine)
}

fn sub_dirs(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("reading {}", dir.display()))?;
        if entry.path().is_dir() {
            dirs.push((entry.file_name().to_string_lossy().into_owned(), entry.path()));
        }
    }
    dirs.sort();
    Ok(dirs)
}

fn folder_names(dir: &Path) -> Result<Vec<String>> {
    Ok(sub_dirs(dir)?
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| is_folder_name(name))
        .collect())
}

/// Every instance, alone or in a group, and those that cannot be read.
fn read_instances(root: &Path) -> Result<(Vec<Instance>, Vec<String>)> {
    let mut found = Vec::new();
    for (name, dir) in sub_dirs(root)? {
        if dir.join("instance.json").exists() {
            found.push((name, dir));
            continue;
        }
        for (inner, dir) in sub_dirs(&dir)? {
            if dir.join("instance.json").exists() {
                found.push((format!("{name}/{inner}"), dir));
            }
        }
    }
    let (mut instances, mut unreadable) = (Vec::new(), Vec::new());
    for (rel, dir) in found {
        let config = std::fs::read(dir.join("instance.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<InstanceConfig>(&raw).ok());
        match config {
            Some(config) => instances.push(Instance {
                user: User { rel, name: config.name },
                engine: config.loader_version,
                minecraft: config.game_version,
            }),
            None => unreadable.push(rel),
        }
    }
    Ok((instances, unreadable))
}

/// The size of everything in `dir`; 0 when it is not there. Links are not
/// followed.
pub fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut waiting = vec![dir.to_path_buf()];
    while let Some(dir) = waiting.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => waiting.push(entry.path()),
                Ok(meta) => total += meta.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Measure everything.
pub fn measure(dirs: &StorageDirs) -> Result<RustStorage> {
    let usage = Usage::read(dirs)?;
    let list = |kind: StoredKind| -> Result<Vec<StoredFolder>> {
        let root = dirs.of_kind(kind);
        Ok(folder_names(root)?
            .into_iter()
            .rev()
            .map(|name| {
                let dir = root.join(&name);
                let meta = std::fs::metadata(&dir).ok();
                StoredFolder {
                    kind,
                    bytes: folder_size(&dir),
                    created: meta.and_then(|m| m.created().or_else(|_| m.modified()).ok()),
                    users: usage.users(kind, &name),
                    is_leftover: usage.is_leftover(kind, &name),
                    name,
                }
            })
            .collect())
    };
    Ok(RustStorage {
        engines: list(StoredKind::Engine)?,
        prepared: list(StoredKind::Prepared)?,
        natives: list(StoredKind::Native)?,
        builder_bytes: folder_size(&dirs.builder),
        unreadable: usage.unreadable,
    })
}

/// Runs `change` while no preparation and no native build can run.
fn while_idle<T>(change: impl FnOnce() -> Result<T>) -> Result<T> {
    let _preparing = prepare::hold_preparations()
        .context("Horizon's game files are being prepared. Try again when that is done.")?;
    let _building = native::only_build()?;
    change()
}

/// Remove one folder. `running` are the instances (`rel`) that play or start
/// now: what they play with is never removed. What other instances play with
/// is only removed when the player accepted that (`even_if_used`).
pub fn remove(
    dirs: &StorageDirs,
    kind: StoredKind,
    name: &str,
    running: &[String],
    even_if_used: bool,
) -> Result<()> {
    ensure!(is_folder_name(name), "{name:?} is not a folder of the Rust engine.");
    while_idle(|| {
        let usage = Usage::read(dirs)?;
        let users = usage.users(kind, name);
        if let Some(user) = users.iter().find(|user| running.contains(&user.rel)) {
            bail!("{} is running and needs {name}. Close the game first.", user.name);
        }
        if !even_if_used && !users.is_empty() {
            let names: Vec<_> = users.iter().map(|user| user.name.as_str()).collect();
            bail!("{name} is used by {}.", names.join(", "));
        }
        remove_folder(dirs.of_kind(kind), name)
    })
}

/// Remove the native mod builder with its toolchain and caches. The next build
/// downloads them again.
pub fn remove_builder(dirs: &StorageDirs) -> Result<()> {
    let parent = dirs.builder.parent().context("invalid builder folder")?;
    let name = dirs.builder.file_name().context("invalid builder folder")?;
    while_idle(|| remove_folder(parent, &name.to_string_lossy()))
}

/// Remove the prepared files and native builds nothing plays with, and what
/// unfinished work left behind. Returns the bytes freed.
pub fn clean_up(dirs: &StorageDirs) -> Result<u64> {
    while_idle(|| {
        let usage = Usage::read(dirs)?;
        ensure!(
            usage.unreadable.is_empty(),
            "FolaMC cannot read these instances, so it does not know what they need: {}",
            usage.unreadable.join(", ")
        );
        let mut freed = 0;
        for kind in [StoredKind::Engine, StoredKind::Prepared, StoredKind::Native] {
            let root = dirs.of_kind(kind);
            for (name, dir) in sub_dirs(root)? {
                let unfinished = name.strip_prefix('.').and_then(|n| n.strip_suffix(PARTIAL));
                let is_leftover = is_removed(&name)
                    || usage.is_leftover(kind, unfinished.unwrap_or(&name));
                if !is_leftover {
                    continue;
                }
                let bytes = folder_size(&dir);
                if is_removed(&name) {
                    std::fs::remove_dir_all(&dir)
                        .with_context(|| format!("Could not remove {}", dir.display()))?;
                } else {
                    remove_folder(root, &name)?;
                }
                freed += bytes;
            }
        }
        Ok(freed)
    })
}

fn is_removed(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(REMOVED)
}

/// Moved first, so a folder in use stays whole.
fn remove_folder(root: &Path, name: &str) -> Result<()> {
    let dir = root.join(name);
    if !dir.exists() {
        return Ok(());
    }
    let removed = root.join(format!(".{}{REMOVED}", name.trim_start_matches('.')));
    if removed.exists() {
        std::fs::remove_dir_all(&removed)
            .with_context(|| format!("Could not remove {}", removed.display()))?;
    }
    rename(&dir, &removed)
        .with_context(|| format!("Could not remove {}: is it in use?", dir.display()))?;
    std::fs::remove_dir_all(&removed)
        .with_context(|| format!("Could not remove {}", removed.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const OLD: &str = "nightly-2026-12-20-aaaaaaa";
    const NEW: &str = "nightly-2026-12-25-0342a42";

    struct Home {
        root: PathBuf,
        dirs: StorageDirs,
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    impl Home {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("folamc-storage-{}", uuid::Uuid::new_v4()));
            let dirs = StorageDirs {
                instances: root.join("instances"),
                engines: root.join("engines"),
                prepared: root.join("prepared"),
                natives: root.join("natives"),
                builder: root.join("builder"),
            };
            Self { root, dirs }
        }

        fn folder(&self, kind: StoredKind, name: &str) -> PathBuf {
            let dir = self.dirs.of_kind(kind).join(name);
            fs::create_dir_all(dir.join("deep")).unwrap();
            fs::write(dir.join("deep").join("file"), "12345").unwrap();
            dir
        }

        fn engine(&self, version: &str, minecraft: &str) -> PathBuf {
            let dir = self.folder(StoredKind::Engine, version);
            let lock = serde_json::json!({"minecraft": {"version": minecraft}});
            fs::write(dir.join("research-lock.json"), lock.to_string()).unwrap();
            dir
        }

        fn instance(&self, rel: &str, engine: &str, minecraft: &str) {
            let config = InstanceConfig::new_java(rel, "Horizon", minecraft, engine, 0);
            let dir = self.dirs.instances.join(rel);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("instance.json"), serde_json::to_vec(&config).unwrap()).unwrap();
        }
    }

    #[test]
    fn prepared_names_are_read_back() {
        assert_eq!(parse_prepared("26.4.1-s7-o31"), Some(("26.4.1", None)));
        assert_eq!(
            parse_prepared("26.5-snapshot-1-s7-o31-nightly-a"),
            Some(("26.5-snapshot-1", Some("nightly-a")))
        );
        for other in ["", "26.4.1", "-s7-o31", "26.4.1-s-o31", "26.4.1-s7-o", "26.4.1-s7-o31x"] {
            assert_eq!(parse_prepared(other), None, "{other}");
        }
    }

    #[test]
    fn native_names_are_read_back() {
        assert_eq!(native_engine(&format!("{NEW}-0123456789abcdef")), Some(NEW));
        assert_eq!(native_engine(NEW), None);
    }

    #[test]
    fn everything_is_listed_with_its_size_and_users() {
        let home = Home::new();
        home.engine(OLD, "26.4.1");
        home.engine(NEW, "26.4.1");
        home.folder(StoredKind::Engine, ".tmp-12345678");
        home.folder(StoredKind::Prepared, "26.4.1-s7-o31");
        home.folder(StoredKind::Native, &format!("{OLD}-0123456789abcdef"));
        home.instance("solo", NEW, "26.4.1");
        home.instance("group/inner", NEW, "26.4.1");

        let storage = measure(&home.dirs).unwrap();

        let engines: Vec<_> = storage.engines.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(engines, [NEW, OLD]);
        let rels: Vec<_> = storage.engines[0].users.iter().map(|u| u.rel.as_str()).collect();
        assert_eq!(rels, ["group/inner", "solo"]);
        assert!(storage.engines[1].users.is_empty() && !storage.engines[1].is_leftover);
        assert!(storage.engines[0].created.is_some());
        assert_eq!(storage.prepared[0].bytes, 5);
        assert_eq!(storage.prepared[0].users.len(), 2);
        assert!(storage.natives[0].is_leftover);
    }

    #[test]
    fn nothing_there_is_nothing_stored() {
        assert_eq!(measure(&Home::new().dirs).unwrap(), RustStorage::default());
    }

    #[test]
    fn a_used_engine_needs_a_yes_and_a_running_one_stays() {
        let home = Home::new();
        let dir = home.engine(NEW, "26.4.1");
        home.instance("group/inner", NEW, "26.4.1");
        let running = ["group/inner".to_string()];
        let remove = |running: &[String], yes| remove(&home.dirs, StoredKind::Engine, NEW, running, yes);

        assert!(remove(&[], false).unwrap_err().to_string().contains("group/inner"));
        assert!(remove(&running, true).unwrap_err().to_string().contains("running"));
        assert!(dir.is_dir());

        remove(&[], true).unwrap();
        assert!(!dir.exists());
        assert!(sub_dirs(&home.dirs.engines).unwrap().is_empty());
    }

    #[test]
    fn only_a_folder_of_its_own_can_be_removed() {
        let home = Home::new();
        home.engine(NEW, "26.4.1");
        for name in ["", ".", "..", "../engines", "a/b", "a\\b", ".tmp-1"] {
            assert!(remove(&home.dirs, StoredKind::Engine, name, &[], true).is_err(), "{name}");
        }
        assert!(home.dirs.engines.join(NEW).is_dir());
    }

    #[test]
    fn a_clean_up_keeps_what_an_instance_or_engine_plays_with() {
        let home = Home::new();
        home.engine(OLD, "26.4.1");
        home.instance("new", NEW, "26.5");
        let kept = [
            home.folder(StoredKind::Prepared, "26.4.1-s7-o31"),
            home.folder(StoredKind::Prepared, "26.5-s7-o31"),
            home.folder(StoredKind::Prepared, ".26.5-s8-o31.partial"),
            home.folder(StoredKind::Prepared, "something else"),
            home.folder(StoredKind::Native, &format!("{NEW}-0123456789abcdef")),
        ];
        let gone = [
            home.folder(StoredKind::Prepared, "26.3-s6-o30"),
            home.folder(StoredKind::Prepared, ".26.3-s6-o30.partial"),
            home.folder(StoredKind::Prepared, ".x.removed"),
            home.folder(StoredKind::Native, &format!("{OLD}-0123456789abcdef")),
        ];

        assert_eq!(clean_up(&home.dirs).unwrap(), 4 * 5);

        assert!(kept.iter().all(|dir| dir.is_dir()));
        assert!(gone.iter().all(|dir| !dir.exists()));
        assert!(home.dirs.engines.join(OLD).is_dir());
    }

    #[test]
    fn a_clean_up_does_not_guess() {
        let home = Home::new();
        let prepared = home.folder(StoredKind::Prepared, "26.3-s6-o30");
        home.folder(StoredKind::Engine, NEW);
        clean_up(&home.dirs).unwrap();
        assert!(prepared.is_dir(), "the engine does not say what it plays");

        fs::remove_dir_all(home.dirs.engines.join(NEW)).unwrap();
        home.instance("broken", NEW, "26.4.1");
        fs::write(home.dirs.instances.join("broken/instance.json"), "{").unwrap();
        assert!(clean_up(&home.dirs).unwrap_err().to_string().contains("broken"));
        assert!(prepared.is_dir());
        assert_eq!(measure(&home.dirs).unwrap().unreadable, ["broken"]);
    }

    #[test]
    fn the_builder_can_be_removed() {
        let home = Home::new();
        fs::create_dir_all(home.dirs.builder.join("home")).unwrap();

        remove_builder(&home.dirs).unwrap();
        remove_builder(&home.dirs).unwrap();

        assert!(!home.dirs.builder.exists());
    }
}
