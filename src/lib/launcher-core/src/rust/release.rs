//! Finding, checking and downloading Horizon engine builds.
//!
//! Horizon publishes one build a night on GitHub: the newest under the moving
//! tag `nightly`, the last week's under `nightly-<date>`, and now and then a
//! stable one under `v<version>`. FolaMC names a build `nightly-<date>-<commit>`
//! (a stable keeps its tag), so the name stays the same when the tag moves on.
//! Each build also carries its mod SDK — `sdk.json` and the engine's own
//! source — which is pinned beside the programs, so mods build against a
//! build even once its release has left the list. Every call here blocks:
//! use a background executor.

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
const CHANNEL: &str = "nightly";
/// The name of the stable line, as the nightly's is `nightly`.
const STABLE_CHANNEL: &str = "stable";
const RELEASES_PER_PAGE: usize = 100;
/// Launcher and SDK releases sit between the nightlies: a week of them fits.
const MAX_PAGES: usize = 3;
/// How far past the list a named build is still looked for: enough pages to
/// reach months back, without reading the repository whole.
const DEEP_PAGES: usize = 10;
const MAX_LIST_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 1024 * 1024;
const SUMS: &str = "SHA256SUMS";
const CHANNEL_SIGNATURE: &str = "SHA256SUMS.sig";
const VERSION_SIGNATURE: &str = "SHA256SUMS.v2.sig";
/// The mod SDK's `sdk.json` and the engine's own source: the files the
/// builder builds native mods against, downloaded beside the programs so
/// a build's mods can be made without its release still being listed.
const SDK_FILE: &str = "sdk.json";
const SOURCE_ARCHIVE: &str = "horizon-source.tar.gz";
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

/// Which of Horizon's two lines a build is from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReleaseChannel {
    /// The nightly line: a build every night, the moving `nightly` and
    /// the last week's `nightly-<date>` tags.
    #[default]
    Nightly,
    /// The stable line: a numbered release, tagged `v<version>`.
    Stable,
}

/// A Horizon build that can be downloaded for this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineRelease {
    /// Which of Horizon's lines the build is from.
    pub channel: ReleaseChannel,
    /// Horizon's full name for the build (`nightly-<date>-<commit>`; a
    /// stable keeps its tag, `v0.2.97`), also the name of its folder. The
    /// build's signed mod SDK is pinned under it.
    pub version: String,
    /// `2026-12-25`; for a stable, the day it was published.
    pub date: String,
    /// The short commit it was built from — a stable's tag names the same
    /// tree in the repository, so it stands in for one.
    pub commit: String,
    /// When it was published, as GitHub writes it (RFC 3339).
    pub published_at: String,
    /// The download's size in bytes.
    pub size: u64,
    archive: Asset,
    sums: Option<Asset>,
    channel_signature: Option<Asset>,
    version_signature: Option<Asset>,
    /// The release's `sdk.json`: what the builder reads to build native
    /// mods against the build. Present on the newer releases.
    sdk: Option<Asset>,
    /// The release's `horizon-source.tar.gz`: the engine's own source,
    /// for the same builder.
    source: Option<Asset>,
}

/// An installed Horizon build.
#[derive(Clone, Debug, PartialEq)]
pub struct Engine {
    pub version: String,
    pub dir: PathBuf,
}

impl Engine {
    /// The game.
    pub fn client(&self) -> PathBuf {
        self.program("horizon-client")
    }

    /// The program that prepares the game's resources.
    pub fn preparer(&self) -> PathBuf {
        self.program("horizon-prepare")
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

    fn is_whole(&self) -> bool {
        [self.client(), self.preparer(), self.lock_file()]
            .iter()
            .all(|path| path.is_file())
    }
}

impl EngineRelease {
    /// The Minecraft version this build plays, read from the lock file the
    /// Horizon repository keeps at the build's commit — a stable's tag
    /// names the same place — so it is known before the build is
    /// downloaded. (`Engine::minecraft_version` reads the same file once
    /// the build is installed.)
    pub fn lock_url(&self) -> String {
        lock_url(&self.commit)
    }
}

/// Which of Horizon's lines the build named `version` is from — also once
/// it is only a folder on this computer and its release is gone. What
/// names no line is taken for a nightly's.
pub fn channel_of(version: &str) -> ReleaseChannel {
    let stable = version
        .strip_prefix('v')
        .is_some_and(|rest| rest.starts_with(|digit: char| digit.is_ascii_digit()));
    if stable {
        ReleaseChannel::Stable
    } else {
        ReleaseChannel::Nightly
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

/// Read the lock file of the build at `commit` — a stable's tag names one
/// too — from the repository and name the Minecraft version it plays.
/// Blocks: use a background executor.
pub fn fetch_minecraft_version(commit: &str, cancel: &AtomicBool) -> Result<String> {
    if !is_folder_name(commit) {
        bail!("not a commit: {commit:?}");
    }
    let bytes = fetch::to_memory(&lock_url(commit), MAX_LOCK_BYTES, cancel)?;
    let lock: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("the {LOCK_FILE} of {commit} is not JSON"))?;
    minecraft_version_in_lock(&lock)
        .with_context(|| format!("the {LOCK_FILE} of {commit} names no Minecraft version"))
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
        Self::custom(GITHUB_API, &signature::RELEASE_KEYS)
    }
}

/// The builds this computer can download, newest first.
pub fn list_engine_releases(cancel: &AtomicBool) -> Result<Vec<EngineRelease>> {
    ReleaseSource::default().list(cancel)
}

/// The release of the build named `version`, however far back among the
/// repository's releases it sits: the list [`list_engine_releases`] covers
/// only the days every build is kept for, but an instance can still name
/// one older than that, so the pages are read on — to a bound — until its
/// build turns up. `None` when none of them names it. Blocks: use a
/// background executor.
pub fn find_engine_release(version: &str, cancel: &AtomicBool) -> Result<Option<EngineRelease>> {
    ReleaseSource::default().find(version, cancel)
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
    let root = config::horizon_download_dir()?;
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", root.display())),
    };
    let mut engines: Vec<Engine> = entries
        .flatten()
        .filter_map(|entry| installed_in(&root, &entry.file_name().to_string_lossy()))
        .collect();
    // The nightly line moves ahead of the stable one, so its builds are
    // the newer ones; within a line, the name says when a build was made.
    engines.sort_by(|a, b| {
        channel_of(&a.version)
            .cmp(&channel_of(&b.version))
            .then_with(|| b.version.cmp(&a.version))
    });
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
    Ok(installed_in(&config::horizon_download_dir()?, version))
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

/// The release archive for a platform, as `std::env::consts` names it.
fn archive_name(os: &str, arch: &str) -> Result<&'static str> {
    Ok(match (os, arch) {
        ("windows", "x86_64") => "horizon-windows-x64.zip",
        ("windows", "aarch64") => "horizon-windows-arm64.zip",
        ("linux", "x86_64") => "horizon-linux-x86_64.tar.gz",
        ("macos", "aarch64") => "horizon-macos-arm64.zip",
        ("macos", "x86_64") => "horizon-macos-x64.zip",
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

/// The date and commit a nightly's tag and title name it by, when both
/// say nightly: the tag is the channel's own (`nightly`) or the dated one
/// (`nightly-2026-12-25`), the title `Nightly 2026-12-25 · 0342a42`.
fn parse_nightly<'a>(tag: &str, title: Option<&'a str>) -> Option<(&'a str, &'a str)> {
    let (date, commit) = parse_title(title?)?;
    (tag == CHANNEL || tag == format!("{CHANNEL}-{date}")).then_some((date, commit))
}

/// A stable release's tag: `v` and numbers (`v0.2.97`). No tag of the
/// repository's other releases reads like one.
fn is_stable_tag(tag: &str) -> bool {
    tag.strip_prefix('v')
        .is_some_and(|rest| rest.starts_with(|digit: char| digit.is_ascii_digit()))
        && !tag.contains('/')
}

/// The repository's other releases, which are no engine builds: the
/// launcher's (`launcher@…`), the Mod SDK's (`sdk-…`) and the indexes'
/// (`mod-index-…`, `game-…`). Naming them here keeps them out whatever a
/// title beside them says.
fn is_other_release(tag: &str) -> bool {
    tag.starts_with("launcher@")
        || tag.starts_with("sdk-")
        || tag.starts_with("mod-index-")
        || tag.starts_with("game-")
}

/// The day a release was published (`2026-10-28T…` → `2026-10-28`), or
/// nothing when even that is not a date.
fn published_date(published_at: &str) -> &str {
    published_at
        .get(..10)
        .filter(|date| chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok())
        .unwrap_or("")
}

fn parse_release(release: &Value, archive: &str) -> Option<EngineRelease> {
    let text = |key: &str| release.get(key).and_then(Value::as_str);
    let tag = text("tag_name")?;
    if is_other_release(tag) || release.get("draft").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let published_at = text("published_at").unwrap_or_default();
    let (channel, version, date, commit) = match parse_nightly(tag, text("name")) {
        Some((date, commit)) => (
            ReleaseChannel::Nightly,
            format!("{CHANNEL}-{date}-{commit}"),
            date.to_string(),
            commit.to_string(),
        ),
        // A stable release keeps its tag for its name, and its title is
        // whatever it is: the tag alone says which one it is.
        None if is_stable_tag(tag) => (
            ReleaseChannel::Stable,
            tag.to_string(),
            published_date(published_at).to_string(),
            tag.to_string(),
        ),
        None => return None,
    };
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
        channel,
        version,
        date,
        commit,
        published_at: published_at.to_string(),
        size: archive.size,
        archive,
        sums: asset(SUMS),
        channel_signature: asset(CHANNEL_SIGNATURE),
        version_signature: asset(VERSION_SIGNATURE),
        sdk: asset(SDK_FILE),
        source: asset(SOURCE_ARCHIVE),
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

    /// One page of the repository's releases, newest first, as GitHub's
    /// API gives it.
    fn page(&self, page: usize, cancel: &AtomicBool) -> Result<Vec<Value>> {
        let url = format!(
            "{}/repos/{REPOSITORY}/releases?per_page={RELEASES_PER_PAGE}&page={page}",
            self.api
        );
        let body = fetch::to_memory(&url, MAX_LIST_BYTES, cancel)
            .context("Could not read the list of Horizon versions")?;
        serde_json::from_slice(&body)
            .context("GitHub sent a list of Horizon versions FolaMC cannot read")
    }

    /// [`list_engine_releases`] from this source.
    pub fn list(&self, cancel: &AtomicBool) -> Result<Vec<EngineRelease>> {
        let archive = archive_name(std::env::consts::OS, std::env::consts::ARCH)?;
        let mut releases: Vec<Value> = Vec::new();
        for page in 1..=MAX_PAGES {
            let listed = self.page(page, cancel)?;
            let is_last = listed.len() < RELEASES_PER_PAGE;
            releases.extend(listed);
            if is_last {
                break;
            }
        }
        Ok(parse_releases(&releases, archive))
    }

    /// [`find_engine_release`] from this source: the pages are read one
    /// after another until one names `version`, or until [`DEEP_PAGES`]
    /// of them — further than [`ReleaseSource::list`] goes, for a build
    /// an instance still names after the list has moved past it.
    pub fn find(&self, version: &str, cancel: &AtomicBool) -> Result<Option<EngineRelease>> {
        let archive = archive_name(std::env::consts::OS, std::env::consts::ARCH)?;
        for page in 1..=DEEP_PAGES {
            let listed = self.page(page, cancel)?;
            let is_last = listed.len() < RELEASES_PER_PAGE;
            let found = parse_releases(&listed, archive)
                .into_iter()
                .find(|release| release.version == version);
            if found.is_some() || is_last {
                return Ok(found);
            }
        }
        Ok(None)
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
        let sums = self.signed_sums(release, cancel)?;
        let sha256 = signature::listed_sha256(&sums, &release.archive.name)?;
        let root = config::horizon_download_dir()?;
        let staging = TempFolder::new(&root)?;
        let archive = staging.path().join(&release.archive.name);
        tracing::debug!("Downloading Horizon {} ({} bytes) from {}", release.version, release.archive.size, release.archive.url);
        fetch::to_file(
            &release.archive.url,
            &archive,
            release.archive.size,
            Checksum::Sha256(&sha256),
            progress,
            cancel,
        )
        .with_context(|| format!("Could not download Horizon {}", release.version))?;
        tracing::info!("Downloaded Horizon {} ({} bytes)", release.version, release.archive.size);
        let unpacked = unpack(&archive, &staging.path().join("unpacked"))
            .with_context(|| format!("Could not unpack Horizon {}", release.version))?;
        check_cancelled(cancel)?;
        pin_mod_sdk(release, &sums, &unpacked, progress, cancel)?;
        publish(&root, &release.version, &unpacked)
    }

    /// The checksum list Horizon signed, with its signatures checked: the
    /// channel's (when the release carries one) and the version's — the
    /// channel's alone would let an old build pass as a new one.
    fn signed_sums(&self, release: &EngineRelease, cancel: &AtomicBool) -> Result<Vec<u8>> {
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
        let sums = release.sums.as_ref().ok_or_else(unsigned)?;
        // The channel's signature alone would let an old build pass as a new one.
        let version_signature = release.version_signature.as_ref().ok_or_else(unsigned)?;
        let sums = download(sums)?;
        // The channel's signature is signed for the build's line — a
        // stable's may be signed for its line or for the release itself:
        // both name it, and neither names any other build.
        let channel_names: Vec<&str> = match release.channel {
            ReleaseChannel::Nightly => vec![CHANNEL],
            ReleaseChannel::Stable => vec![STABLE_CHANNEL, release.version.as_str()],
        };
        if let Some(asset) = &release.channel_signature {
            let signatures = download(asset)?;
            let signed = channel_names
                .iter()
                .any(|tag| signature::is_signed(&sums, &signatures, tag, &self.keys));
            if !signed {
                bail!(
                    "The signature of Horizon {} is not valid, so FolaMC will not install it. \
                     If a new version just came out, refresh the list and try again.",
                    release.version
                );
            }
        }
        if !signature::is_signed(&sums, &download(version_signature)?, &release.version, &self.keys)
        {
            bail!(
                "The signature of Horizon {} is not valid, so FolaMC will not install it. \
                 If a new version just came out, refresh the list and try again.",
                release.version
            );
        }
        Ok(sums)
    }
}

/// Download the release's pinned mod SDK — `sdk.json` and the engine's own
/// source, when it carries them — beside the unpacked programs, each checked
/// against the same signed sums the install checked. They ride with the
/// engine into every builder workspace, so a native mod builds against the
/// build without its GitHub release still being listed.
fn pin_mod_sdk(
    release: &EngineRelease,
    sums: &[u8],
    unpacked: &Path,
    progress: ProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<()> {
    for asset in [&release.sdk, &release.source].into_iter().flatten() {
        let sha256 = signature::listed_sha256(sums, &asset.name)?;
        fetch::to_file(
            &asset.url,
            &unpacked.join(&asset.name),
            asset.size,
            Checksum::Sha256(&sha256),
            progress,
            cancel,
        )
        .with_context(|| format!("Could not download Horizon {}", release.version))?;
    }
    Ok(())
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

/// Move a finished `unpacked` build to its place under `root`.
fn publish(root: &Path, version: &str, unpacked: &Path) -> Result<Engine> {
    let staged = Engine {
        version: version.to_string(),
        dir: unpacked.to_path_buf(),
    };
    if !staged.is_whole() {
        bail!("The download of Horizon {version} lacks programs it needs.");
    }
    if let Some(engine) = installed_in(root, version) {
        return Ok(engine);
    }
    let dir = root.join(version);
    if dir.exists() {
        // Damaged: a program is gone, so it no longer counts as installed.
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

    /// A release carrying `assets`, by name only.
    fn release_of(tag: &str, title: &str, published_at: &str, assets: &[&str]) -> Value {
        json!({
            "tag_name": tag,
            "name": title,
            "draft": false,
            "published_at": published_at,
            "assets": assets.iter().map(|name| json!({
                "name": name,
                "size": 5,
                "browser_download_url": format!("http://x/{tag}/{name}"),
            })).collect::<Vec<_>>(),
        })
    }

    fn release(tag: &str, title: &str, published_at: &str) -> Value {
        release_of(tag, title, published_at, &[ARCHIVE])
    }

    #[test]
    fn every_platform_has_its_archive() {
        let names = [
            ("windows", "x86_64", "horizon-windows-x64.zip"),
            ("windows", "aarch64", "horizon-windows-arm64.zip"),
            ("linux", "x86_64", "horizon-linux-x86_64.tar.gz"),
            ("macos", "aarch64", "horizon-macos-arm64.zip"),
            ("macos", "x86_64", "horizon-macos-x64.zip"),
        ];
        for (os, arch, name) in names {
            assert_eq!(archive_name(os, arch).unwrap(), name);
        }
        for (os, arch) in [("linux", "aarch64"), ("android", "aarch64"), ("windows", "x86")] {
            let error = archive_name(os, arch).unwrap_err().to_string();
            assert!(error.contains("no build for this computer"), "{error}");
        }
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

    /// A stable release is listed beside the nightlies: its tag is its
    /// name, its title is whatever it is, and its lock file is read at its
    /// tag like at a commit. The repository's other releases — the
    /// launcher's, the Mod SDK's, the indexes' — are no engine builds,
    /// whatever their tags or titles say.
    #[test]
    fn stable_releases_are_listed_beside_the_nightlies() {
        let assets = [
            ARCHIVE,
            "horizon-windows-x64.zip",
            "horizon-server-linux-x86_64.tar.gz",
            SUMS,
            CHANNEL_SIGNATURE,
            VERSION_SIGNATURE,
        ];
        let releases = [
            release("launcher@0.2.139", "Horizon launcher 0.2.139", "2026-12-26T00:00:00Z"),
            release_of("mod-index-2", "Mods", "2026-12-25T00:00:00Z", &assets),
            release_of("game-26.4", "Game files", "2026-12-25T00:00:00Z", &assets),
            release_of("sdk-0342a42", "Mod SDK", "2026-12-24T00:00:00Z", &assets),
            release_of(
                "v0.2.97",
                "Horizon 0.2.97: Prepare, signs and 16 more fixes",
                "2026-10-28T00:00:00Z",
                &assets,
            ),
            release("nightly", "Nightly 2026-12-25 · 0342a42", "2026-12-25T00:00:00Z"),
        ];
        let listed = parse_releases(&releases, ARCHIVE);
        let versions: Vec<&str> = listed.iter().map(|release| release.version.as_str()).collect();
        assert_eq!(versions, ["nightly-2026-12-25-0342a42", "v0.2.97"]);

        let stable = &listed[1];
        assert_eq!(stable.channel, ReleaseChannel::Stable);
        assert_eq!(stable.date, "2026-10-28");
        assert_eq!(stable.commit, "v0.2.97");
        assert_eq!(stable.channel, channel_of(&stable.version));
        assert_eq!(
            stable.lock_url(),
            format!("https://raw.githubusercontent.com/{REPOSITORY}/v0.2.97/research-lock.json")
        );

        // A stable needs no title: its tag alone says which one it is.
        let untitled = json!({
            "tag_name": "v0.2.98",
            "draft": false,
            "published_at": "2026-11-01T00:00:00Z",
            "assets": [{"name": ARCHIVE, "size": 5, "browser_download_url": "http://x/v0.2.98"}],
        });
        assert_eq!(parse_release(&untitled, ARCHIVE).unwrap().version, "v0.2.98");
    }

    /// A stable tag is a `v` and numbers — and nothing else is one.
    #[test]
    fn only_a_v_and_numbers_make_a_stable_tag() {
        for tag in ["v0.2.97", "v1", "v0.2.97-rc.1"] {
            assert!(is_stable_tag(tag), "{tag}");
        }
        for tag in [
            "",
            "nightly",
            "nightly-2026-12-25",
            "launcher@0.2.139",
            "sdk-0342a42",
            "mod-index-2",
            "game-26.4",
            "version",
            "v1/2",
            "V0.2.97",
        ] {
            assert!(!is_stable_tag(tag), "{tag}");
        }
    }

    /// A build's name says which line it is from — also once it is only a
    /// folder on this computer, and its release is gone.
    #[test]
    fn a_builds_name_names_its_channel() {
        assert_eq!(channel_of("nightly-2026-12-25-0342a42"), ReleaseChannel::Nightly);
        assert_eq!(channel_of("v0.2.97"), ReleaseChannel::Stable);
        assert_eq!(
            channel_of("custom"),
            ReleaseChannel::Nightly,
            "what names no line is a nightly's"
        );
    }

    /// `sdk.json` and the engine's own source are pin assets: a release
    /// that carries them offers them to be pinned beside the programs, and
    /// one without them installs without them.
    #[test]
    fn the_mod_sdk_files_pin_with_the_engine() {
        let with = release_of(
            "nightly-2026-12-25",
            "Nightly 2026-12-25 · 0342a42",
            "2026-12-25T00:00:00Z",
            &[ARCHIVE, SUMS, CHANNEL_SIGNATURE, VERSION_SIGNATURE, SDK_FILE, SOURCE_ARCHIVE],
        );
        let pinned = parse_release(&with, ARCHIVE).unwrap();
        assert_eq!(pinned.channel, ReleaseChannel::Nightly);
        assert_eq!(pinned.sdk.as_ref().unwrap().name, "sdk.json");
        assert_eq!(pinned.source.as_ref().unwrap().name, "horizon-source.tar.gz");

        let without = release("nightly-2026-12-25", "Nightly 2026-12-25 · 0342a42", "2026-12-25T00:00:00Z");
        let pinned = parse_release(&without, ARCHIVE).unwrap();
        assert!(pinned.sdk.is_none() && pinned.source.is_none());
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
