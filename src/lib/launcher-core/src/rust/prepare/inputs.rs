//! The owner's Minecraft files and Java for `horizon-prepare`, from the Java
//! side's folders. Jars it lacks are kept beside Horizon's own files.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::api::PreparerApi;
use super::{PrepareProgressFn, PrepareStep, Reporter};
use crate::java::{assets, catalog, javamanager};
use crate::rust::release::fetch::{self, check_cancelled, Checksum};
use crate::rust::release::{Cancelled, Engine, TempFolder};
use crate::{config, downloads};

/// Files only Horizon needs, kept out of `assets/download`: a Java launch
/// puts every jar in there on its classpath.
const GAME_DIR: &str = ".game";
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;
const OBJECTS_AT_ONCE: usize = 256;
const OBJECT_TRIES: usize = 3;
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// The hosts whose addresses are not in the version JSON.
#[derive(Clone, Debug)]
pub struct GameHosts {
    /// Version JSONs, at `v1/packages/<sha1>/<version>.json`.
    pub packages: String,
    /// Asset objects, at `<2-char>/<hash>`.
    pub objects: String,
}

impl Default for GameHosts {
    fn default() -> Self {
        Self {
            packages: "https://piston-meta.mojang.com".into(),
            objects: assets::OBJECT_BASE.into(),
        }
    }
}

/// Everything `horizon-prepare --prepare` reads.
pub(super) struct GameInputs {
    pub version_json: PathBuf,
    pub client_jar: PathBuf,
    pub server_jar: PathBuf,
    pub libraries_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub java_home: PathBuf,
    /// Holds `libraries_dir`.
    pub work: TempFolder,
}

pub(super) fn gather(
    hosts: &GameHosts,
    engine: &Engine,
    api: &PreparerApi,
    progress: PrepareProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<GameInputs> {
    let root = config::rust_prepared_engine_dir()?;
    let game_dir = root.join(GAME_DIR).join(&api.minecraft);
    let files = Reporter::new(PrepareStep::GameFiles, progress);

    files.report(0.0, "Reading the Minecraft version");
    let version_json = version_json(hosts, engine, &api.minecraft, &game_dir, cancel)?;
    let detail: Value = serde_json::from_slice(&std::fs::read(&version_json)?)
        .context("Minecraft's version file cannot be read")?;
    let client_jar = client_jar(&detail, &api.minecraft, &game_dir, &files.part(0.0, 0.1), cancel)?;
    let server_jar = server_jar(&detail, &game_dir, &files.part(0.1, 0.25), cancel)?;
    let work = TempFolder::new(&root)?;
    let libraries_dir = work.path().join("libraries");
    libraries(&detail, &game_dir, &libraries_dir, &files.part(0.25, 0.4), cancel)?;
    asset_store(hosts, &detail, &files.part(0.4, 1.0), cancel)?;
    let java_home = java_home(
        api.java_major,
        &Reporter::new(PrepareStep::Java, progress),
        cancel,
    )?;
    Ok(GameInputs {
        version_json,
        client_jar,
        server_jar,
        libraries_dir,
        assets_dir: config::assets_dir()?,
        java_home,
        work,
    })
}

/// Mojang's version JSON, byte for byte the one the engine pins. The Java
/// side's cached copy is written anew by FolaMC, so its checksum differs and
/// Horizon refuses it.
fn version_json(
    hosts: &GameHosts,
    engine: &Engine,
    minecraft: &str,
    game_dir: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let lock: Value = serde_json::from_slice(&std::fs::read(engine.lock_file())?)
        .context("Horizon's research-lock.json cannot be read")?;
    let sha1 = lock
        .pointer("/minecraft/manifest_sha1")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Horizon does not name its Minecraft version file"))?;
    let sha1 = fetch::hex_checksum(sha1, 40)?;
    let dest = game_dir.join(format!("{sha1}.json"));
    if std::fs::read(&dest).is_ok_and(|bytes| assets::sha1_hex(&bytes) == sha1) {
        return Ok(dest);
    }
    let url = format!("{}/v1/packages/{sha1}/{minecraft}.json", hosts.packages);
    let bytes = fetch::to_memory(&url, MAX_JSON_BYTES, cancel)
        .with_context(|| format!("Could not download Minecraft {minecraft}'s version file"))?;
    if assets::sha1_hex(&bytes) != sha1 {
        bail!("Minecraft {minecraft}'s version file does not match its checksum");
    }
    assets::write_file(&dest, &bytes)?;
    Ok(dest)
}

struct Download<'a> {
    url: &'a str,
    sha1: &'a str,
    size: u64,
}

impl<'a> Download<'a> {
    fn of(detail: &'a Value, side: &str) -> Result<Self> {
        let entry = &detail["downloads"][side];
        let text = |key: &str| {
            entry[key]
                .as_str()
                .ok_or_else(|| anyhow!("Minecraft's version file names no {side} jar"))
        };
        Ok(Self {
            url: text("url")?,
            sha1: fetch::hex_checksum(text("sha1")?, 40)?,
            size: entry["size"]
                .as_u64()
                .ok_or_else(|| anyhow!("Minecraft's version file gives the {side} jar no size"))?,
        })
    }

    fn is_at(&self, path: &Path) -> Result<bool> {
        fetch::file_matches(path, self.size, Checksum::Sha1(self.sha1))
    }

    fn fetch(
        &self,
        dest: &Path,
        what: &str,
        report: &Reporter<'_>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let message = format!("Downloading {what}");
        let progress = |done: u64, total: u64| report.bytes(done, total, &message);
        let checksum = Checksum::Sha1(self.sha1);
        fetch::to_file(self.url, dest, self.size, checksum, &progress, cancel)
            .with_context(|| format!("Could not download {what}"))
    }
}

/// The client jar the Java side keeps, else one beside Horizon's own files.
fn client_jar(
    detail: &Value,
    minecraft: &str,
    game_dir: &Path,
    report: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let download = Download::of(detail, "client")?;
    let shared = downloads::client_jar_dest(minecraft)?;
    let own = game_dir.join(format!("client-{}.jar", download.sha1));
    for path in [&shared, &own] {
        if download.is_at(path)? {
            return Ok(path.clone());
        }
    }
    download.fetch(&own, "Minecraft", report, cancel)?;
    Ok(own)
}

fn server_jar(
    detail: &Value,
    game_dir: &Path,
    report: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let download = Download::of(detail, "server")?;
    let dest = game_dir.join(format!("server-{}.jar", download.sha1));
    if !download.is_at(&dest)? {
        download.fetch(&dest, "the Minecraft server", report, cancel)?;
    }
    Ok(dest)
}

/// Give `view` the version's libraries at their Maven paths. Each file is a
/// hard link to the Java side's copy or Horizon's own, and only a real copy
/// where links do not work.
fn libraries(
    detail: &Value,
    game_dir: &Path,
    view: &Path,
    report: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    let files: Vec<downloads::LibraryFile> = detail["libraries"]
        .as_array()
        .ok_or_else(|| anyhow!("Minecraft's version file names no libraries"))?
        .iter()
        .filter(|library| downloads::library_allowed(library))
        .filter_map(downloads::artifact_file)
        .collect();
    let shared = config::assets_download_dir()?;
    let own = game_dir.join("libraries");
    let client = catalog::http_download_client()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the libraries runtime")?;
    std::fs::create_dir_all(view)?;
    for (done, file) in files.iter().enumerate() {
        check_cancelled(cancel)?;
        report.count(done, files.len(), "Checking Minecraft's libraries");
        let link = javamanager::safe_join(view, &file.rel_path)?;
        let checksum = Checksum::Sha1(&file.sha1);
        let store = match fetch::file_matches(&file.dest(&shared), file.size, checksum)? {
            true => &shared,
            false => &own,
        };
        runtime
            .block_on(downloads::fetch_library_file(&client, file, store))
            .map_err(|e| anyhow!("Could not download a Minecraft library: {e}"))?;
        link_or_copy(&file.dest(store), &link)?;
    }
    Ok(())
}

fn link_or_copy(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::hard_link(from, to)
        .or_else(|_| std::fs::copy(from, to).map(|_| ()))
        .with_context(|| format!("placing {}", to.display()))
}

/// Complete the shared asset store for this version. An index already there
/// under the same id is used as it is, as Horizon accepts republished ones.
fn asset_store(
    hosts: &GameHosts,
    detail: &Value,
    report: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    let index = asset_index(&detail["assetIndex"], cancel)?;
    let objects = index["objects"]
        .as_object()
        .ok_or_else(|| anyhow!("Minecraft's asset index lists no files"))?;
    let entries: Vec<(&String, &Value)> = objects.iter().collect();
    let mut done = 0;
    for group in entries.chunks(OBJECTS_AT_ONCE) {
        check_cancelled(cancel)?;
        report.count(done, entries.len(), "Checking Minecraft's sounds and textures");
        let part: Map<String, Value> = group
            .iter()
            .map(|(name, object)| ((*name).clone(), (*object).clone()))
            .collect();
        fetch_objects(hosts, &serde_json::json!({ "objects": part }), cancel)?;
        done += group.len();
    }
    Ok(())
}

/// Download what the store lacks of `part`. One lost connection among
/// thousands of small files must not end the preparation.
fn fetch_objects(hosts: &GameHosts, part: &Value, cancel: &AtomicBool) -> Result<()> {
    for _ in 0..OBJECT_TRIES {
        check_cancelled(cancel)?;
        if assets::missing_objects(part)?.is_empty() {
            return Ok(());
        }
        assets::download_objects_from(&hosts.objects, part, &Default::default())?;
    }
    let missing = assets::missing_objects(part)?.len();
    if missing > 0 {
        bail!(
            "Could not download {missing} of Minecraft's sounds and textures. \
             Check your connection and try again."
        );
    }
    Ok(())
}

fn asset_index(info: &Value, cancel: &AtomicBool) -> Result<Value> {
    let text = |key: &str| {
        info[key]
            .as_str()
            .ok_or_else(|| anyhow!("Minecraft's version file names no asset index"))
    };
    let id = text("id")?;
    if !assets::is_file_name(id) {
        bail!("the asset index id {id:?} is not a file name");
    }
    let path = config::asset_index_path(id)?;
    let stored = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(|index| index["objects"].is_object());
    if let Some(index) = stored {
        return Ok(index);
    }
    let bytes = fetch::to_memory(text("url")?, MAX_JSON_BYTES, cancel)
        .context("Could not download Minecraft's asset index")?;
    if assets::sha1_hex(&bytes) != text("sha1")? {
        bail!("Minecraft's asset index does not match its checksum");
    }
    assets::write_file(&path, &bytes)?;
    serde_json::from_slice(&bytes).context("Minecraft's asset index cannot be read")
}

/// The home of a managed Java `major`, installed when there is none.
fn java_home(major: u32, report: &Reporter<'_>, cancel: &AtomicBool) -> Result<PathBuf> {
    report.report(0.0, &format!("Looking for Java {major}"));
    if let Some(home) = installed_java(major)? {
        return Ok(home);
    }
    let offers = java_offers(major)?;
    let mut last_error = anyhow!("no provider offers it for this computer");
    for (provider, offer) in offers {
        check_cancelled(cancel)?;
        match install_java(provider, offer, major, report, cancel) {
            Ok(()) => {}
            Err(e) if e.is::<Cancelled>() => return Err(e),
            Err(e) => {
                tracing::warn!("Java {major} from {provider}: {e:#}");
                last_error = e;
                continue;
            }
        }
        if let Some(home) = installed_java(major)? {
            return Ok(home);
        }
    }
    Err(last_error.context(format!("Could not install Java {major}, which Horizon needs")))
}

/// The home of the managed Java `major`, able to run.
fn installed_java(major: u32) -> Result<Option<PathBuf>> {
    let Some((_, _, exe)) = javamanager::find_installed_with_major(major) else {
        return Ok(None);
    };
    let home = home_of(&exe)?;
    allow_running(&home)?;
    Ok(Some(home))
}

fn home_of(java_exe: &Path) -> Result<PathBuf> {
    java_exe
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("{} is not in a Java folder", java_exe.display()))
}

type Offer = (&'static str, javamanager::JavaSourceEntry);

/// Each provider's newest Java `major` for this computer.
fn offers_of(sources: &javamanager::JavaSources, major: u32) -> Vec<Offer> {
    let numbers = |version: &str| -> Vec<u32> {
        version
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|part| part.parse().ok())
            .collect()
    };
    javamanager::PROVIDERS
        .into_iter()
        .filter_map(|provider| {
            let newest = sources
                .java
                .source
                .get(provider)?
                .values()
                .filter(|offer| javamanager::java_major(&offer.version) == Some(major))
                .max_by_key(|offer| numbers(&offer.version))?;
            Some((provider, newest.clone()))
        })
        .collect()
}

/// The downloads of Java `major`, from the cached catalog or a fresh one.
fn java_offers(major: u32) -> Result<Vec<Offer>> {
    if let Ok(cached) = javamanager::load_sources() {
        let offers = offers_of(&cached, major);
        if !offers.is_empty() {
            return Ok(offers);
        }
    }
    let fresh = javamanager::refresh_sources_blocking()
        .with_context(|| format!("Could not find a download of Java {major}"))?;
    Ok(offers_of(&fresh, major))
}

/// One install at a time: a cancelled one may still be writing to the folder
/// the next one would use.
static INSTALLING: Mutex<()> = Mutex::new(());

/// Install one Java on a thread of its own: the installer cannot be stopped,
/// so after a cancel it finishes alone and the Java is there next time.
fn install_java(
    provider: &'static str,
    offer: javamanager::JavaSourceEntry,
    major: u32,
    report: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    let (sender, updates) = mpsc::channel();
    let bytes = Mutex::new(sender.clone());
    std::thread::spawn(move || {
        let _turn = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
        if javamanager::find_installed_with_major(major).is_some() {
            let _ = sender.send(JavaUpdate::Done(Ok(())));
            return;
        }
        let progress = move |done, total| {
            if let Ok(sender) = bytes.lock() {
                let _ = sender.send(JavaUpdate::Bytes(done, total));
            }
        };
        let result = javamanager::install_with_progress(
            provider,
            &offer.version,
            &offer.download_link,
            progress,
        )
        .map(|_| ());
        let _ = sender.send(JavaUpdate::Done(result));
    });
    let message = format!("Downloading Java {major}");
    loop {
        check_cancelled(cancel)?;
        match updates.recv_timeout(CANCEL_POLL) {
            Ok(JavaUpdate::Bytes(done, total)) => report.bytes(done, total, &message),
            Ok(JavaUpdate::Done(result)) => return result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the Java installer stopped"),
        }
    }
}

enum JavaUpdate {
    Bytes(u64, u64),
    Done(Result<()>),
}

/// The archive extractor does not keep Unix modes, and Horizon runs `java`
/// itself.
#[cfg(unix)]
fn allow_running(home: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let programs = std::fs::read_dir(home.join("bin"))?
        .flatten()
        .map(|program| program.path())
        .chain([home.join("lib/jspawnhelper")]);
    for program in programs.filter(|path| path.is_file()) {
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn allow_running(_home: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_wanted_java_is_offered_newest_first_by_number() {
        let mut sources = javamanager::JavaSources::default();
        for (provider, version) in [
            ("azul", "25.0.2"),
            ("azul", "25.0.10"),
            ("azul", "26.0.1"),
            ("mojang", "25.0.1"),
            ("adoptium", "21.0.9"),
        ] {
            let offer = javamanager::JavaSourceEntry {
                download_link: "http://x/java.zip".into(),
                version: version.into(),
                size: 0,
            };
            let offers = sources.java.source.entry(provider.into()).or_default();
            offers.insert(version.into(), offer);
        }

        let offers: Vec<(&str, String)> = offers_of(&sources, 25)
            .into_iter()
            .map(|(provider, offer)| (provider, offer.version))
            .collect();

        assert_eq!(
            offers,
            [("mojang", "25.0.1".into()), ("azul", "25.0.10".into())]
        );
    }
}
