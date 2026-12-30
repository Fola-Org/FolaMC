//! Finding, checking and downloading Horizon engine builds.
//!
//! Horizon publishes one build a night on GitHub: the newest under the moving
//! tag `nightly`, the last week's under `nightly-<date>`. FolaMC names a build
//! `nightly-<date>-<commit>`, so the name stays the same when the tag moves on.
//! Every call here blocks: use a background executor.
//!
//! Android runs no program that was downloaded, so there the engine is an app
//! the launcher installs: a build is its APK, listed from
//! [`ANDROID_REPOSITORY`] under the same names and signatures, and kept in the
//! launcher's own storage (see [`Engine::android_apk`]).

pub(crate) mod fetch;
pub(crate) mod signature;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::config;
use crate::java::javamanager::{self, ProgressFn};
use fetch::{check_cancelled, Checksum};

const GITHUB_API: &str = "https://api.github.com";
const REPOSITORY: &str = "horizon-rust/horizon";
/// Where FolaMC publishes Horizon's Android builds until Horizon publishes
/// its own: the same nightlies, titles and signatures, with the engine app's
/// APK in place of the archive.
pub const ANDROID_REPOSITORY: &str = "Fola-Org/horizon-android";
/// One more release key, in the format of [`signature::RELEASE_KEYS`], named
/// by the environment. It exists so that a Fola-Org-published Android build
/// can be signed with a Fola-Org key until Horizon publishes Android builds
/// itself.
const EXTRA_KEY: &str = "FOLAMC_HORIZON_EXTRA_KEY";
/// The engine app's APK: the build Android installs.
const ANDROID_APK: &str = "horizon-android-arm64.apk";
/// Is this the Android build of the launcher? Its engine is an installed app
/// and not a set of programs.
const IS_ANDROID: bool = cfg!(target_os = "android");
const CHANNEL: &str = "nightly";
const RELEASES_PER_PAGE: usize = 100;
/// Launcher and SDK releases sit between the nightlies: a week of them fits.
const MAX_PAGES: usize = 3;
const MAX_LIST_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 1024 * 1024;
const SUMS: &str = "SHA256SUMS";
const CHANNEL_SIGNATURE: &str = "SHA256SUMS.sig";
const VERSION_SIGNATURE: &str = "SHA256SUMS.v2.sig";
const LOCK_FILE: &str = "research-lock.json";
/// Where the repository keeps a commit's lock file.
const LOCK_URL: &str = "https://raw.githubusercontent.com/{REPOSITORY}/{commit}/{LOCK_FILE}";
/// A lock file is a few hundred bytes; never read more than this.
const MAX_LOCK_BYTES: u64 = 64 * 1024;
/// The remembered Minecraft versions of builds, by build name.
const LOCK_CACHE: &str = "lock-cache.json";

/// The error of an action the user cancelled (`error.is::<Cancelled>()`).
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// One file of a release.
#[derive(Clone, Debug, PartialEq)]
struct Asset {
    name: String,
    url: String,
    size: u64,
}

/// A Horizon build that can be downloaded for this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineRelease {
    /// Horizon's full name for the build (`nightly-<date>-<commit>`), also the
    /// name of its folder. The build's signed mod SDK is found by it.
    pub version: String,
    /// `2026-12-25`.
    pub date: String,
    /// The short commit it was built from.
    pub commit: String,
    /// When it was published, as GitHub writes it (RFC 3339).
    pub published_at: String,
    /// The download's size in bytes.
    pub size: u64,
    archive: Asset,
    sums: Option<Asset>,
    channel_signature: Option<Asset>,
    version_signature: Option<Asset>,
}

/// An installed Horizon build.
#[derive(Clone, Debug, PartialEq)]
pub struct Engine {
    pub version: String,
    pub dir: PathBuf,
}

impl Engine {
    /// The game. Android has no such program — its engine is an installed
    /// app ([`Self::android_apk`]) that Android runs, not a file the launcher
    /// starts — so the path named here is never a file there.
    pub fn client(&self) -> PathBuf {
        self.program("horizon-client")
    }

    /// The program that prepares the game's resources. Like [`Self::client`],
    /// it is not a file on Android, where the app does that work.
    pub fn preparer(&self) -> PathBuf {
        self.program("horizon-prepare")
    }

    /// The APK of the engine's app, when this is a whole Android build (its
    /// APK and the build's lock file are both there); `None` for a desktop
    /// build. Android runs no downloaded program, so the engine is an app the
    /// launcher installs from this file.
    pub fn android_apk(&self) -> Option<PathBuf> {
        self.is_whole_as(true).then(|| self.dir.join(ANDROID_APK))
    }

    /// The Minecraft version the build plays, from its lock file.
    pub fn minecraft_version(&self) -> Result<String> {
        let unreadable = || format!("Horizon {}'s {LOCK_FILE} cannot be read", self.version);
        let lock = std::fs::read(self.lock_file()).with_context(unreadable)?;
        let lock: Value = serde_json::from_slice(&lock).with_context(unreadable)?;
        minecraft_version_in_lock(&lock).with_context(unreadable)
    }

    /// The Minecraft files the build is made for.
    pub(crate) fn lock_file(&self) -> PathBuf {
        self.dir.join(LOCK_FILE)
    }

    fn program(&self, name: &str) -> PathBuf {
        self.dir
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// The files a whole build is made of: the lock file and, on Android,
    /// the engine app's APK, elsewhere the two programs.
    fn parts(&self, android: bool) -> Vec<PathBuf> {
        let mut parts = vec![self.lock_file()];
        if android {
            parts.push(self.dir.join(ANDROID_APK));
        } else {
            parts.extend([self.client(), self.preparer()]);
        }
        parts
    }

    /// Are all the files of a build there, for Android (`android`) or for a
    /// desktop?
    fn is_whole_as(&self, android: bool) -> bool {
        self.parts(android).iter().all(|path| path.is_file())
    }

    fn is_whole(&self) -> bool {
        self.is_whole_as(IS_ANDROID)
    }
}

impl EngineRelease {
    /// The Minecraft version this build plays, read from the lock file the
    /// Horizon repository keeps at the build's commit — so it is known
    /// before the build is downloaded. (`Engine::minecraft_version` reads
    /// the same file once the build is installed.)
    pub fn lock_url(&self) -> String {
        lock_url(&self.commit)
    }
}

/// Where the repository keeps the lock file of the build at `commit`.
pub fn lock_url(commit: &str) -> String {
    LOCK_URL
        .replace("{REPOSITORY}", REPOSITORY)
        .replace("{commit}", commit)
        .replace("{LOCK_FILE}", LOCK_FILE)
}

/// The Minecraft version a lock file names, when it names a usable one.
pub fn minecraft_version_in_lock(lock: &Value) -> Option<String> {
    lock.pointer("/minecraft/version")
        .and_then(Value::as_str)
        .filter(|version| is_folder_name(version))
        .map(str::to_string)
}

/// The lock file of the build at `commit`, read from the repository: its
/// bytes, for a build that is installed without being unpacked, and the
/// Minecraft version it names.
fn fetch_lock(commit: &str, cancel: &AtomicBool) -> Result<(Vec<u8>, String)> {
    if !is_folder_name(commit) {
        bail!("not a commit: {commit:?}");
    }
    let unreadable = || format!("the {LOCK_FILE} of {commit}");
    let bytes = fetch::to_memory(&lock_url(commit), MAX_LOCK_BYTES, cancel)?;
    let lock: Value =
        serde_json::from_slice(&bytes).with_context(|| format!("{} is not JSON", unreadable()))?;
    let minecraft = minecraft_version_in_lock(&lock)
        .with_context(|| format!("{} names no Minecraft version", unreadable()))?;
    Ok((bytes, minecraft))
}

/// Read the lock file of the build at `commit` from the repository and
/// name the Minecraft version it plays. Blocks: use a background executor.
pub fn fetch_minecraft_version(commit: &str, cancel: &AtomicBool) -> Result<String> {
    fetch_lock(commit, cancel).map(|(_, minecraft)| minecraft)
}

/// `.../launcher/rust/html/horizon/lock-cache.json` — the Minecraft versions
/// read from the repository, by build name, so a build's version is known
/// offline and without a request per open.
pub(crate) fn lock_cache_file() -> Result<PathBuf> {
    Ok(config::horizon_dir()?.join(LOCK_CACHE))
}

/// The remembered versions in `path` (an empty map when there is none).
pub(crate) fn read_lock_cache(path: &Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&bytes).ok())
        .unwrap_or_default()
}

/// Remember `cache` in `path` (its folder made when missing).
pub(crate) fn write_lock_cache(
    path: &Path,
    cache: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let json = serde_json::to_vec_pretty(cache)?;
    std::fs::write(path, json).with_context(|| format!("writing {}", path.display()))
}

/// The Minecraft version of each build in `releases`, in their order: the
/// remembered one, else the repository's at the build's commit (then
/// remembered). A build whose version could not be read is `None` and is
/// asked for again next time. Blocks: use a background executor.
pub fn minecraft_versions(releases: &[EngineRelease], cancel: &AtomicBool) -> Vec<Option<String>> {
    let cache_path = lock_cache_file().ok();
    let mut cache = cache_path.as_deref().map(read_lock_cache).unwrap_or_default();
    let mut learned = false;
    let versions = releases
        .iter()
        .map(|release| {
            if let Some(known) = cache.get(&release.version) {
                return Some(known.clone());
            }
            let learned_now = fetch_minecraft_version(&release.commit, cancel).ok();
            if let Some(version) = &learned_now {
                cache.insert(release.version.clone(), version.clone());
                learned = true;
            }
            learned_now
        })
        .collect();
    if learned {
        if let Some(path) = cache_path.as_deref() {
            let _ = write_lock_cache(path, &cache);
        }
    }
    versions
}

/// Where builds come from and whose signatures count.
#[derive(Clone, Debug)]
pub struct ReleaseSource {
    api: String,
    keys: Vec<String>,
}

impl Default for ReleaseSource {
    fn default() -> Self {
        Self {
            api: GITHUB_API.to_string(),
            keys: release_keys(std::env::var(EXTRA_KEY).ok().as_deref()),
        }
    }
}

/// Horizon's release keys and, when it is a key, the extra one named by
/// `extra` ([`EXTRA_KEY`]); one that is not a key is not trusted.
fn release_keys(extra: Option<&str>) -> Vec<String> {
    let mut keys: Vec<String> = signature::RELEASE_KEYS.iter().map(|key| key.to_string()).collect();
    match extra {
        Some(extra) if signature::is_key(extra) => keys.push(extra.to_string()),
        Some(_) => tracing::warn!("{EXTRA_KEY} is not a release key, so it is not trusted."),
        None => {}
    }
    keys
}

/// The repository the default source lists: Horizon's, or on Android the one
/// FolaMC publishes Android builds in.
fn repository() -> &'static str {
    if IS_ANDROID {
        ANDROID_REPOSITORY
    } else {
        REPOSITORY
    }
}

/// The folder of the installed builds, one folder per version. Android
/// installs an app only from the launcher's own storage, so there the builds
/// are not in the public download folder.
pub(crate) fn engine_root() -> Result<PathBuf> {
    if IS_ANDROID {
        config::android_engine_root()
    } else {
        config::horizon_download_dir()
    }
}

/// The builds this computer can download, newest first.
pub fn list_engine_releases(cancel: &AtomicBool) -> Result<Vec<EngineRelease>> {
    ReleaseSource::default().list(cancel)
}

/// Download, check and install `release`; `progress` gets the bytes done and
/// in total. An installed build is returned as it is, without a download.
pub fn install_engine(
    release: &EngineRelease,
    progress: ProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<Engine> {
    ReleaseSource::default().install(release, progress, cancel)
}

/// Every installed build, newest first.
pub fn installed_engines() -> Result<Vec<Engine>> {
    let root = engine_root()?;
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", root.display())),
    };
    let mut engines: Vec<Engine> = entries
        .flatten()
        .filter_map(|entry| installed_in(&root, &entry.file_name().to_string_lossy()))
        .collect();
    engines.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(engines)
}

/// The build a new instance gets when nothing names one: the newest that can
/// be downloaded, or without a connection the newest installed.
pub fn default_engine_version(cancel: &AtomicBool) -> Result<String> {
    let installed = installed_engines()?.into_iter().next().map(|engine| engine.version);
    let listed = list_engine_releases(cancel)
        .map(|releases| releases.into_iter().next().map(|release| release.version));
    default_version(listed, installed)
}

fn default_version(listed: Result<Option<String>>, installed: Option<String>) -> Result<String> {
    match (listed, installed) {
        (Ok(Some(version)), _) | (_, Some(version)) => Ok(version),
        (Ok(None), None) => bail!("Horizon has no version for this computer yet."),
        (Err(e), None) => Err(e),
    }
}

/// The installed build named `version`, if there is one.
pub fn installed_engine(version: &str) -> Result<Option<Engine>> {
    Ok(installed_in(&engine_root()?, version))
}

fn installed_in(root: &Path, version: &str) -> Option<Engine> {
    let engine = Engine {
        version: version.to_string(),
        dir: root.join(version),
    };
    (is_folder_name(version) && engine.is_whole()).then_some(engine)
}

/// Is `name` one visible folder name, on every system?
pub(crate) fn is_folder_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The release archive for a platform, as `std::env::consts` names it. On
/// Android it is the engine app's APK.
fn archive_name(os: &str, arch: &str) -> Result<&'static str> {
    Ok(match (os, arch) {
        ("windows", "x86_64") => "horizon-windows-x64.zip",
        ("windows", "aarch64") => "horizon-windows-arm64.zip",
        ("linux", "x86_64") => "horizon-linux-x86_64.tar.gz",
        ("macos", "aarch64") => "horizon-macos-arm64.zip",
        ("macos", "x86_64") => "horizon-macos-x64.zip",
        ("android", "aarch64") => ANDROID_APK,
        _ => bail!("Horizon has no build for this computer ({os} {arch})."),
    })
}

/// The date and commit in a nightly's title: `Nightly 2026-12-25 · 0342a42`.
fn parse_title(title: &str) -> Option<(&str, &str)> {
    let (date, commit) = title.strip_prefix("Nightly ")?.split_once(" · ")?;
    let is_date =
        date.len() == 10 && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok();
    let is_commit = (7..=40).contains(&commit.len())
        && commit
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (is_date && is_commit).then_some((date, commit))
}

fn parse_release(release: &Value, archive: &str) -> Option<EngineRelease> {
    let text = |key: &str| release.get(key).and_then(Value::as_str);
    let (date, commit) = parse_title(text("name")?)?;
    let tag = text("tag_name")?;
    let is_engine = tag == CHANNEL || tag == format!("{CHANNEL}-{date}");
    if !is_engine || release.get("draft").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let assets = release.get("assets")?.as_array()?;
    let asset = |name: &str| {
        let asset = assets
            .iter()
            .find(|a| a.get("name").and_then(Value::as_str) == Some(name))?;
        Some(Asset {
            name: name.to_string(),
            url: asset.get("browser_download_url")?.as_str()?.to_string(),
            size: asset.get("size")?.as_u64()?,
        })
    };
    let archive = asset(archive)?;
    Some(EngineRelease {
        version: format!("{CHANNEL}-{date}-{commit}"),
        date: date.to_string(),
        commit: commit.to_string(),
        published_at: text("published_at").unwrap_or_default().to_string(),
        size: archive.size,
        archive,
        sums: asset(SUMS),
        channel_signature: asset(CHANNEL_SIGNATURE),
        version_signature: asset(VERSION_SIGNATURE),
    })
}

/// The engine builds among GitHub's releases, newest first, each once.
fn parse_releases(releases: &[Value], archive: &str) -> Vec<EngineRelease> {
    let mut found: Vec<EngineRelease> = Vec::new();
    for release in releases.iter().filter_map(|r| parse_release(r, archive)) {
        if !found.iter().any(|known| known.version == release.version) {
            found.push(release);
        }
    }
    found.sort_by(|a, b| (&b.date, &b.published_at).cmp(&(&a.date, &a.published_at)));
    found
}

impl ReleaseSource {
    /// A source at another address with other keys, for tests.
    #[doc(hidden)]
    pub fn custom(api: &str, keys: &[&str]) -> Self {
        Self {
            api: api.trim_end_matches('/').to_string(),
            keys: keys.iter().map(|key| key.to_string()).collect(),
        }
    }

    /// [`list_engine_releases`] from this source.
    pub fn list(&self, cancel: &AtomicBool) -> Result<Vec<EngineRelease>> {
        let archive = archive_name(std::env::consts::OS, std::env::consts::ARCH)?;
        let repository = repository();
        let mut releases: Vec<Value> = Vec::new();
        for page in 1..=MAX_PAGES {
            let url = format!(
                "{}/repos/{repository}/releases?per_page={RELEASES_PER_PAGE}&page={page}",
                self.api
            );
            let body = fetch::to_memory(&url, MAX_LIST_BYTES, cancel)
                .context("Could not read the list of Horizon versions")?;
            let listed: Vec<Value> = serde_json::from_slice(&body)
                .context("GitHub sent a list of Horizon versions FolaMC cannot read")?;
            let is_last = listed.len() < RELEASES_PER_PAGE;
            releases.extend(listed);
            if is_last {
                break;
            }
        }
        Ok(parse_releases(&releases, archive))
    }

    /// [`install_engine`] from this source.
    pub fn install(
        &self,
        release: &EngineRelease,
        progress: ProgressFn<'_>,
        cancel: &AtomicBool,
    ) -> Result<Engine> {
        if !is_folder_name(&release.version) {
            bail!("{:?} is not a Horizon version.", release.version);
        }
        if let Some(engine) = installed_engine(&release.version)? {
            return Ok(engine);
        }
        let sha256 = self.signed_sha256(release, cancel)?;
        let root = engine_root()?;
        let staging = TempFolder::new(&root)?;
        let archive = staging.path().join(&release.archive.name);
        fetch::to_file(
            &release.archive.url,
            &archive,
            release.archive.size,
            Checksum::Sha256(&sha256),
            progress,
            cancel,
        )
        .with_context(|| format!("Could not download Horizon {}", release.version))?;
        let unpacked = staging.path().join("unpacked");
        if IS_ANDROID {
            stage_android(release, &archive, &unpacked, cancel).with_context(|| {
                format!("Could not prepare Horizon {} for installation", release.version)
            })?;
        } else {
            unpack(&archive, &unpacked)
                .with_context(|| format!("Could not unpack Horizon {}", release.version))?;
        }
        check_cancelled(cancel)?;
        publish(&root, &release.version, &unpacked)
    }

    /// The archive's SHA-256, from a checksum list Horizon signed.
    fn signed_sha256(&self, release: &EngineRelease, cancel: &AtomicBool) -> Result<String> {
        let unsigned = || {
            anyhow!(
                "Horizon {} is not signed, so FolaMC will not install it.",
                release.version
            )
        };
        let download = |asset: &Asset| {
            fetch::to_memory(&asset.url, MAX_SUMS_BYTES, cancel)
                .with_context(|| format!("Could not check Horizon {}", release.version))
        };
        let signatures = [
            (&release.channel_signature, CHANNEL),
            (&release.version_signature, release.version.as_str()),
        ];
        let sums = release.sums.as_ref().ok_or_else(unsigned)?;
        // The channel's signature alone would let an old build pass as a new one.
        if release.version_signature.is_none() {
            return Err(unsigned());
        }
        let sums = download(sums)?;
        for (asset, tag) in signatures {
            let Some(asset) = asset else { continue };
            if !signature::is_signed(&sums, &download(asset)?, tag, &self.keys) {
                bail!(
                    "The signature of Horizon {} is not valid, so FolaMC will not install it. \
                     If a new version just came out, refresh the list and try again.",
                    release.version
                );
            }
        }
        signature::listed_sha256(&sums, &release.archive.name)
    }
}

/// Unpack `archive` into `dir`; returns the folder that holds the programs
/// (the archives wrap everything in one folder).
fn unpack(archive: &Path, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    javamanager::extract_archive(archive, dir)?;
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    let top = match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_path_buf(),
    };
    make_programs_executable(&top)?;
    Ok(top)
}

/// The extractor does not keep Unix modes.
#[cfg(unix)]
fn make_programs_executable(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("horizon-") && !name.contains('.') && entry.path().is_file() {
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_programs_executable(_dir: &Path) -> Result<()> {
    Ok(())
}

/// Put a verified Android build in `dir`: the APK as it was downloaded and
/// the build's lock file, read from the repository at the build's commit
/// since the APK is not unpacked. Nothing is made executable — Android runs
/// no downloaded program; it installs the app from the APK.
fn stage_android(
    release: &EngineRelease,
    archive: &Path,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let unreadable = || format!("Could not read the {LOCK_FILE} of Horizon {}", release.version);
    let (lock, _) = fetch_lock(&release.commit, cancel).with_context(unreadable)?;
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(LOCK_FILE), lock)?;
    rename(archive, &dir.join(ANDROID_APK))
}

/// Move a finished `unpacked` build to its place under `root`.
fn publish(root: &Path, version: &str, unpacked: &Path) -> Result<Engine> {
    let staged = Engine {
        version: version.to_string(),
        dir: unpacked.to_path_buf(),
    };
    if !staged.is_whole() {
        let missing = if IS_ANDROID { "the app it needs" } else { "programs it needs" };
        bail!("The download of Horizon {version} lacks {missing}.");
    }
    if let Some(engine) = installed_in(root, version) {
        return Ok(engine);
    }
    let dir = root.join(version);
    if dir.exists() {
        // Damaged: a file of the build is gone, so it no longer counts as installed.
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("removing the damaged {}", dir.display()))?;
    }
    rename(unpacked, &dir)?;
    Ok(Engine {
        version: version.to_string(),
        dir,
    })
}

/// Rename with a few tries: on Windows a virus scanner may still hold a new
/// file for a moment.
pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    const TRIES: u32 = 10;
    const PAUSE: Duration = Duration::from_millis(200);
    let mut tries = 0;
    loop {
        tries += 1;
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if tries < TRIES && e.kind() == std::io::ErrorKind::PermissionDenied => {
                std::thread::sleep(PAUSE);
            }
            Err(e) => return Err(anyhow!("moving {} into place: {e}", to.display())),
        }
    }
}

/// A hidden folder of its own, removed when dropped.
pub(crate) struct TempFolder(PathBuf);

impl TempFolder {
    pub(crate) const PREFIX: &'static str = ".tmp-";
    /// A leftover this old belongs to a launcher that was closed.
    const STALE: Duration = Duration::from_secs(24 * 60 * 60);

    pub(crate) fn new(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        Self::sweep(root);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = root.join(format!("{}{}", Self::PREFIX, &id[..8]));
        std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn sweep(root: &Path) {
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let is_stale = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > Self::STALE));
            if is_stale && entry.file_name().to_string_lossy().starts_with(Self::PREFIX) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!("could not remove {}: {e}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ARCHIVE: &str = "horizon-linux-x86_64.tar.gz";

    fn release(tag: &str, title: &str, published_at: &str) -> Value {
        json!({
            "tag_name": tag,
            "name": title,
            "draft": false,
            "published_at": published_at,
            "assets": [{"name": ARCHIVE, "size": 5, "browser_download_url": format!("http://x/{tag}")}],
        })
    }

    #[test]
    fn every_platform_has_its_archive() {
        let names = [
            ("windows", "x86_64", "horizon-windows-x64.zip"),
            ("windows", "aarch64", "horizon-windows-arm64.zip"),
            ("linux", "x86_64", "horizon-linux-x86_64.tar.gz"),
            ("macos", "aarch64", "horizon-macos-arm64.zip"),
            ("macos", "x86_64", "horizon-macos-x64.zip"),
            ("android", "aarch64", "horizon-android-arm64.apk"),
        ];
        for (os, arch, name) in names {
            assert_eq!(archive_name(os, arch).unwrap(), name);
        }
        for (os, arch) in [("linux", "aarch64"), ("android", "arm"), ("windows", "x86")] {
            let error = archive_name(os, arch).unwrap_err().to_string();
            assert!(error.contains("no build for this computer"), "{error}");
        }
    }

    /// An Android build is whole with the engine app's APK and the lock
    /// file, and with nothing less; the desktop's programs make none.
    #[test]
    fn an_android_build_is_whole_with_its_apk_and_its_lock() {
        let dir = std::env::temp_dir().join(format!("folamc-android-engine-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_dir_all(&dir);
        let engine = Engine {
            version: "nightly-2026-12-25-0342a42".to_string(),
            dir: dir.clone(),
        };
        let (apk, lock) = (dir.join(ANDROID_APK), dir.join(LOCK_FILE));

        assert!(!engine.is_whole_as(true));
        assert_eq!(engine.android_apk(), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("horizon-client"), b"client").unwrap();
        std::fs::write(dir.join("horizon-prepare"), b"prepare").unwrap();
        assert!(!engine.is_whole_as(true), "the desktop's programs are no Android build");
        std::fs::write(&lock, b"{}").unwrap();
        assert!(!engine.is_whole_as(true));
        assert_eq!(engine.android_apk(), None);

        std::fs::write(&apk, b"apk").unwrap();

        assert!(engine.is_whole_as(true));
        assert_eq!(engine.android_apk(), Some(apk.clone()));
        assert_eq!(engine.lock_file(), lock);
        assert!(engine.is_whole_as(false), "the desktop's files are all there as well");

        std::fs::remove_file(&apk).unwrap();
        assert!(!engine.is_whole_as(true));
        assert_eq!(engine.android_apk(), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The extra key joins Horizon's keys when it is a key, and is left out
    /// when it is not one.
    #[test]
    fn the_extra_key_joins_horizons_keys_when_it_is_a_key() {
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine as _;
        use ed25519_dalek::SigningKey;

        let horizon: Vec<String> =
            signature::RELEASE_KEYS.iter().map(|key| key.to_string()).collect();
        assert_eq!(release_keys(None), horizon);
        assert_eq!(release_keys(Some("not a key")), horizon);

        let key = STANDARD.encode(SigningKey::from_bytes(&[5; 32]).verifying_key().to_bytes());
        let mut with_extra = horizon.clone();
        with_extra.push(key.clone());
        assert_eq!(release_keys(Some(key.as_str())), with_extra);
        let short = &key[..key.len() - 4];
        assert_eq!(release_keys(Some(short)), horizon, "a key is 32 bytes, no less");
    }

    #[test]
    fn titles_are_read_strictly() {
        assert_eq!(
            parse_title("Nightly 2026-12-25 · 0342a42"),
            Some(("2026-12-25", "0342a42"))
        );
        for title in [
            "",
            "Nightly 2026-12-25",
            "Nightly 2026-13-25 · 0342a42",
            "Nightly 2026-1-5 · 0342a42",
            "Nightly 2026-12-25 · ../../x",
            "Nightly 2026-12-25 · 0342A42",
            "Horizon launcher 0.2.139",
        ] {
            assert_eq!(parse_title(title), None, "{title}");
        }
    }

    #[test]
    fn only_engine_builds_are_listed_newest_first() {
        let releases = [
            release("launcher@0.2.139", "Horizon launcher 0.2.139", "2026-12-26T00:00:00Z"),
            release("nightly-2026-12-23", "Nightly 2026-12-23 · aaaaaaa", "2026-12-23T00:00:00Z"),
            release("nightly", "Nightly 2026-12-25 · 0342a42", "2026-12-25T00:00:00Z"),
            release("nightly-2026-12-24", "Nightly 2026-12-22 · bbbbbbb", "2026-12-24T00:00:00Z"),
            release("nightly-2026-12-25", "Nightly 2026-12-25 · 0342a42", "2026-12-25T00:00:00Z"),
        ];

        let versions: Vec<String> = parse_releases(&releases, ARCHIVE)
            .into_iter()
            .map(|r| r.version)
            .collect();

        assert_eq!(
            versions,
            ["nightly-2026-12-25-0342a42", "nightly-2026-12-23-aaaaaaa"]
        );
        assert!(parse_releases(&releases, "horizon-windows-x64.zip").is_empty());
    }

    #[test]
    fn the_default_is_the_newest_and_works_offline() {
        let named = |name: &str| Some(name.to_string());
        let chosen = |listed, installed| default_version(listed, installed).unwrap();

        assert_eq!(chosen(Ok(named("new")), named("old")), "new");
        assert_eq!(chosen(Err(anyhow!("offline")), named("old")), "old");
        assert_eq!(chosen(Ok(None), named("old")), "old");
        assert!(default_version(Ok(None), None).is_err());
        let error = default_version(Err(anyhow!("offline")), None).unwrap_err();
        assert_eq!(error.to_string(), "offline");
    }

    #[test]
    fn folder_names_stay_in_their_folder() {
        assert!(is_folder_name("nightly-2026-12-25-0342a42"));
        for name in ["", ".", "..", ".tmp-1", "a/b", "a\\b", "C:", "a.", "é"] {
            assert!(!is_folder_name(name), "{name}");
        }
    }

    /// A lock file names its Minecraft version under /minecraft/version,
    /// and only a usable folder name counts.
    #[test]
    fn a_lock_file_names_its_minecraft_version() {
        use super::minecraft_version_in_lock;
        let lock: Value = serde_json::json!({
            "minecraft": { "version": "26.4.1", "manifest_sha1": "abc" },
            "java_major": 25
        });
        assert_eq!(minecraft_version_in_lock(&lock).as_deref(), Some("26.4.1"));
        let empty: Value = serde_json::json!({});
        assert_eq!(minecraft_version_in_lock(&empty), None);
        let not_a_name: Value = serde_json::json!({ "minecraft": { "version": "../x" } });
        assert_eq!(minecraft_version_in_lock(&not_a_name), None);
        let not_a_string: Value = serde_json::json!({ "minecraft": { "version": 26 } });
        assert_eq!(minecraft_version_in_lock(&not_a_string), None);
    }

    /// Against the real repository: the build of 2026-12-29 plays 26.4.1
    /// (its lock file says so), and one from before 2026-12-20 plays 26.3.
    /// Needs the network, so it only runs when asked: `-- --ignored`.
    #[test]
    #[ignore = "reads the Horizon repository over the network"]
    fn the_repository_names_each_builds_minecraft_version() {
        use super::fetch_minecraft_version;
        let cancel = AtomicBool::new(false);
        assert_eq!(
            fetch_minecraft_version("fbf1ec3", &cancel).unwrap(),
            "26.4.1",
            "the nightly of 2026-12-29"
        );
        assert_eq!(
            fetch_minecraft_version("a397cae", &cancel).unwrap(),
            "26.4.1",
            "the nightly of 2026-12-28"
        );
    }

    /// The lock file's address is the repository's, at the build's commit.
    #[test]
    fn the_lock_file_is_read_at_the_builds_commit() {
        use super::{REPOSITORY, lock_url};
        assert_eq!(
            lock_url("fbf1ec3"),
            format!("https://raw.githubusercontent.com/{REPOSITORY}/fbf1ec3/research-lock.json")
        );
    }

    /// The remembered versions round-trip through the file; a missing or
    /// damaged file reads as nothing remembered.
    #[test]
    fn remembered_versions_round_trip_through_their_file() {
        use super::{read_lock_cache, write_lock_cache};
        use std::collections::BTreeMap;
        let path = std::env::temp_dir().join(format!(
            "folamc-lock-cache-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_file(&path);
        assert!(read_lock_cache(&path).is_empty());
        let mut cache = BTreeMap::new();
        cache.insert("nightly-2026-12-29-fbf1ec3".to_string(), "26.4.1".to_string());
        cache.insert("nightly-2026-12-19-0000000".to_string(), "26.3".to_string());
        write_lock_cache(&path, &cache).unwrap();
        assert_eq!(read_lock_cache(&path), cache);
        std::fs::write(&path, b"{not json").unwrap();
        assert!(read_lock_cache(&path).is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
