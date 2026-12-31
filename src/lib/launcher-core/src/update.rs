//! The updater's source — the GitHub RELEASE PAGE of the channel's own repo.
//!
//! The update source is not any index or config file: it is the GitHub
//! release page of the repo that IS the channel. A release page never
//! loses a version: every published build is a release whose TAG carries
//! its ID, so a channel's whole history is readable from one endpoint.
//!
//! - **Release channel → `Fola-Org/FolaAssets`**
//!   (<https://github.com/Fola-Org/FolaAssets/releases>).
//! - **Beta channel → `Fola-Org/FolaAssets-BETA`**
//!   (<https://github.com/Fola-Org/FolaAssets-BETA/releases>).
//! - **The repo is the channel.** GitHub's `prerelease` flag selects
//!   nothing anymore: BOTH repos serve full releases only
//!   (`prerelease: false`). A pre-release is skipped wherever it sits —
//!   a Beta build is a normal release on the Beta repo.
//! - **The tag's NUMBER is the version ID**: `r1` → 1, `b12` → 12. The
//!   letter is a flavor (`r<N>` on FolaAssets, `b<N>` on FolaAssets-BETA);
//!   the number is what the launcher compares against its build `verid()`
//!   (src/version.rs). A higher id than the running build means an update
//!   exists; the release's own name (or its tag) is the display label.
//!   Each channel's ids only ever move forward.
//!
//! The artifacts are the release's ASSETS, one per platform target
//! (`folamc-windows-universal.zip`, `folamc-windows-arm.zip`,
//! `folamc-linux-universal.zip`, `folamc-linux-arm.zip`, `folamc-mac.dmg`,
//! `folamc-android-armv7.apk`, `folamc-android-arm.apk` — see
//! [`artifact_for`]). Dates and download URLs ride along with the release
//! itself, so nothing has to be cross-referenced. The launcher's "Get
//! Beta Release" switch (and the installer wizard's Release/Beta target)
//! picks the channel — which is the repo — and everything else is read
//! off that repo's releases list.
//!
//! A release's Patch Notes are the `patches.md` FILE its tag points at in
//! the channel's repo ([`UpdateChannel::patches_notes_tag_url_for`]), read
//! as raw content — the document as that version left it. The release's
//! `patches.md` ASSET ([`UpdateChannel::patches_notes_url_for`]) is the
//! second try.
//!
//! ```text
//! FolaAssets/releases                       what the launcher reads
//! ┌────────────────────────────────┐
//! │ tag r1  prerelease=false       │ → Release channel, id 1
//! │   folamc-windows-universal.zip │ → the Windows x86 artifact
//! │   folamc-mac.dmg               │ → the macOS artifact
//! └────────────────────────────────┘
//! FolaAssets-BETA/releases
//! ┌────────────────────────────────┐
//! │ tag b1  prerelease=false       │ → Beta channel, id 1
//! │   folamc-android-arm.apk       │ → the Android arm64 artifact
//! └────────────────────────────────┘
//! ```

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;

/// The repo whose release page IS the Release channel.
pub const RELEASE_REPO: &str = "Fola-Org/FolaAssets";

/// The repo whose release page IS the Beta channel.
pub const BETA_REPO: &str = "Fola-Org/FolaAssets-BETA";

/// The repository's `NOTICE` file — the third-party components and their
/// licences, as plain text. The update popup's Notice reads THIS, never a
/// release page's own body.
pub const NOTICE_URL: &str = "https://raw.githubusercontent.com/Fola-Org/FolaMC/main/NOTICE";

/// The repo base the LEGACY repo-relative artifact paths are relative to.
/// Release assets carry absolute `browser_download_url`s today; the base
/// stays as the fallback for a caller still holding a repo-relative path
/// — those only ever came from the old FolaAssets index, so they stay
/// grounded there.
pub const ASSETS_BASE_URL: &str = "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/";

/// Which channel a caller reads — which repo's release page.
///
/// The channel is the repo: [`UpdateChannel::Release`] reads
/// [`RELEASE_REPO`], [`UpdateChannel::Beta`] reads [`BETA_REPO`]. The
/// launcher's "Get Beta Release" switch and the installer wizard's
/// target selector pick the channel; version ids are compared exactly
/// the same way on both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateChannel {
    /// The Release channel — [`RELEASE_REPO`]'s published full releases.
    #[default]
    Release,
    /// The Beta channel — [`BETA_REPO`]'s published full releases.
    Beta,
}

impl UpdateChannel {
    /// The channel's key (`release` / `beta`) — the `update.info`
    /// `CHANNEL` leaf and the settings' channel key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Beta => "beta",
        }
    }

    /// The display label ("Release" / "Beta").
    pub fn label(self) -> &'static str {
        match self {
            Self::Release => "Release",
            Self::Beta => "Beta",
        }
    }

    /// Whether this is the Beta channel (the "Get Beta Release" switch
    /// is on).
    pub fn is_beta(self) -> bool {
        matches!(self, Self::Beta)
    }

    /// The GitHub repo (`owner/name`) whose release page IS this channel.
    pub const fn repo(self) -> &'static str {
        match self {
            Self::Release => RELEASE_REPO,
            Self::Beta => BETA_REPO,
        }
    }

    /// The repo's short name — "FolaAssets" / "FolaAssets-BETA" — the way
    /// the UI names the source it reads.
    pub const fn repo_name(self) -> &'static str {
        match self {
            Self::Release => "FolaAssets",
            Self::Beta => "FolaAssets-BETA",
        }
    }

    /// The releases API endpoint of the channel's own repo — the ONE
    /// source a channel reads.
    pub fn releases_api_url(self) -> String {
        format!("https://api.github.com/repos/{}/releases", self.repo())
    }

    /// The human-facing release page of the channel's own repo.
    pub fn releases_page_url(self) -> String {
        format!("https://github.com/{}/releases", self.repo())
    }

    /// The raw-content base of the channel's own repo (the fallback for a
    /// repo-relative artifact path on this channel).
    pub fn assets_base_url(self) -> String {
        format!("https://raw.githubusercontent.com/{}/main/", self.repo())
    }

    /// The channel a build belongs to: Beta for a Beta build, Release for
    /// every other — the line whose `patches.md` the running build's notes
    /// download from when its release is not in the loaded list.
    pub fn of_build(beta: bool) -> Self {
        if beta {
            Self::Beta
        } else {
            Self::Release
        }
    }

    /// The tag a channel publishes release number `verid` under — `r7` on
    /// FolaAssets, `b7` on FolaAssets-BETA: the letter names the channel,
    /// the NUMBER is the id [`parse_tag_id`] reads back.
    pub fn release_tag(self, verid: u64) -> String {
        format!("{}{verid}", if self.is_beta() { 'b' } else { 'r' })
    }

    /// Where a channel's release `verid` keeps its patch notes: the
    /// `patches.md` FILE at the release's tag ([`Self::release_tag`]) in the
    /// channel's own repo, as raw content. This is the FIRST address a
    /// version's notes are read from; the release's asset
    /// ([`Self::patches_notes_url_for`]) is the second try.
    pub fn patches_notes_tag_url_for(self, verid: u64) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{PATCHES_ASSET}",
            self.repo(),
            self.release_tag(verid)
        )
    }

    /// Where a channel's release `verid` publishes its patch notes as a
    /// release ASSET ([`PATCHES_ASSET`]) when the release itself is not in
    /// hand — the tag-based asset URL, the same address
    /// [`UpdateRelease::patches_notes_url`] falls back to for a listed
    /// release. It is the SECOND try: the file at the tag
    /// ([`Self::patches_notes_tag_url_for`]) is read first.
    pub fn patches_notes_url_for(self, verid: u64) -> String {
        format!(
            "https://github.com/{}/releases/download/{}/{PATCHES_ASSET}",
            self.repo(),
            self.release_tag(verid)
        )
    }

    /// From a channel name anywhere (update.info's `CHANNEL` leaf) —
    /// anything unknown reads as [`UpdateChannel::Release`].
    pub fn parse(name: &str) -> Self {
        if name.eq_ignore_ascii_case("beta") {
            Self::Beta
        } else {
            Self::Release
        }
    }
}

/// The version id a release tag carries: `r1` → 1, `b12` → 12. The
/// letter is a flavor (r = release, b = beta); the NUMBER is the id the
/// outdated comparison counts by. A tag with no digit tail (`v0.1.0`) is
/// not part of the scheme → `None` (the release is skipped).
pub fn parse_tag_id(tag: &str) -> Option<u64> {
    let digits = tag.trim_start_matches(|c: char| !c.is_ascii_digit());
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// One published release of a channel.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateRelease {
    /// The release's version id — the number in its tag (`r1` → 1,
    /// `b3` → 3). This is the ONLY thing compared against the build's
    /// `verid()` when deciding outdated vs latest.
    pub verid: u64,
    /// The release's display label — its tag (`r1`, `b1`), or the
    /// release's own `name` when GitHub carries one. Never used for
    /// ordering.
    pub version: String,
    /// The release's Git tag (`r4`, `b6`) — the identity its assets
    /// download under (`releases/download/<tag>/<asset>`).
    pub tag: String,
    /// When GitHub published the release, as `yyyy-mm-dd` (display
    /// only). `None` for a release GitHub dates as unknown.
    pub date_added: Option<String>,
    /// The release's notes as written on its GitHub page (the release's
    /// `body`) — GitHub's own text, kept for anyone who wants it. It is
    /// NOT the launcher's Notice, which is the repository's `NOTICE`
    /// ([`NOTICE_URL`]). Empty when none were written.
    pub body: String,
    /// The release's assets, in file order: `(asset name,
    /// browser_download_url)`. [`artifact_for`] picks THIS platform's
    /// asset out of the family.
    pub artifacts: Vec<(String, String)>,
}

/// The file name of a release's patch notes asset — the Markdown the
/// update popup renders as "Patch Notes".
pub const PATCHES_ASSET: &str = "patches.md";

impl UpdateRelease {
    /// The download URL of the release's `patches.md` asset, when the
    /// release published one.
    pub fn asset_url(&self, name: &str) -> Option<&str> {
        self.artifacts
            .iter()
            .find(|(asset, _)| asset.eq_ignore_ascii_case(name))
            .map(|(_, url)| url.as_str())
    }

    /// Where the release's patch notes live first: the `patches.md` FILE
    /// at the release's own tag in the channel's repo, as raw content —
    /// see [`UpdateChannel::patches_notes_tag_url_for`]. The release's
    /// asset ([`Self::patches_notes_url`]) is the second try.
    pub fn patches_notes_tag_url(&self, channel: UpdateChannel) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{PATCHES_ASSET}",
            channel.repo(),
            self.tag
        )
    }

    /// Where the release's patch notes ([`PATCHES_ASSET`]) download from as
    /// a release ASSET: the asset's own URL when the release lists it, else
    /// the tag-based URL GitHub serves any release asset under — a release
    /// published before the workflow attached the file answers 404 there,
    /// which the popup reports as "no patch notes published for this
    /// version". The SECOND try, after the file at the tag
    /// ([`Self::patches_notes_tag_url`]).
    pub fn patches_notes_url(&self, channel: UpdateChannel) -> String {
        match self.asset_url(PATCHES_ASSET) {
            Some(url) => url.to_string(),
            None => format!(
                "https://github.com/{}/releases/download/{}/{PATCHES_ASSET}",
                channel.repo(),
                self.tag
            ),
        }
    }
}

/// The parsed releases list: every release the requested channel
/// publishes, in API order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateIndex {
    pub releases: Vec<UpdateRelease>,
}

impl UpdateIndex {
    /// The newest release — the highest verid the channel publishes.
    pub fn latest(&self) -> Option<&UpdateRelease> {
        self.releases.iter().fold(None::<&UpdateRelease>, |best, release| {
            match best {
                Some(b) if b.verid >= release.verid => Some(b),
                _ => Some(release),
            }
        })
    }

    /// Whether the build identified by `current_verid` is outdated: the
    /// channel publishes a HIGHER verid than the build's. Equal or lower
    /// (or an empty list) → the build is the latest there is.
    pub fn is_outdated(&self, current_verid: u64) -> bool {
        self.latest().is_some_and(|latest| latest.verid > current_verid)
    }

    pub fn find(&self, verid: u64) -> Option<&UpdateRelease> {
        self.releases.iter().find(|r| r.verid == verid)
    }
}

/// Parse one repo's releases API JSON into that channel's version list.
/// A release joins the list when:
/// - it is not a draft (drafts are unpublished staging),
/// - it is not a pre-release (both channels serve full releases only —
///   the repo already names the channel, so the `prerelease` flag selects
///   nothing),
/// - its tag carries a version id (`r1` / `b1` — the NUMBER is the id).
///
/// Malformed entries are skipped, not fatal — the rest of the list still
/// installs.
pub fn parse_releases(json: &str) -> UpdateIndex {
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Array(list)) => collect_releases(&list),
        _ => UpdateIndex::default(),
    }
}

/// The list-walking half of [`parse_releases`], shared with the live
/// fetch (which parses into a `Value` directly).
fn collect_releases(list: &[Value]) -> UpdateIndex {
    let mut releases: Vec<UpdateRelease> = Vec::new();
    for entry in list {
        // Drafts are unpublished staging — never a version.
        if entry.get("draft").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        // A pre-release is never served: the channel is the REPO this list
        // came from, so the flag would only hide a build from its own
        // channel (a Beta is a normal release on FolaAssets-BETA).
        if entry
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let Some(tag) = entry.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(verid) = parse_tag_id(tag) else {
            continue;
        };
        // The release's own name wins when GitHub carries one; the tag
        // (`r1` / `b1`) is the display fallback.
        let version = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| tag.to_string());
        // GitHub dates the release itself — `yyyy-mm-dd` for display.
        let date_added = entry
            .get("published_at")
            .and_then(Value::as_str)
            .map(|iso| iso.chars().take(10).collect::<String>());
        // The assets ARE the artifacts: name + absolute download URL.
        let artifacts = entry
            .get("assets")
            .and_then(Value::as_array)
            .map(|assets| {
                assets
                    .iter()
                    .filter_map(|asset| {
                        let name = asset.get("name")?.as_str()?.to_string();
                        let url = asset.get("browser_download_url")?.as_str()?.to_string();
                        Some((name, url))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // The release's own notes, kept as GitHub carries them. The
        // launcher shows none of them as a notice — its Notice is the
        // repository's NOTICE file (NOTICE_URL).
        let body = entry
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        releases.push(UpdateRelease {
            verid,
            version,
            tag: tag.to_string(),
            date_added,
            body,
            artifacts,
        });
    }
    UpdateIndex { releases }
}

// ─── Artifact resolution — the release asset for THIS platform ──────────────

/// Whether a release asset name belongs to `platform_key`'s target.
///
/// The published asset family follows `folamc-<platform>.<ext>` —
/// `folamc-windows-universal.zip`, `folamc-windows-arm.zip`,
/// `folamc-linux-universal.zip`, `folamc-linux-arm.zip`, `folamc-mac.dmg`,
/// `folamc-android-armv7.apk`, `folamc-android-arm.apk` — and the match
/// is on the platform words, case-insensitively. The trap the rules
/// exist for: `android-armv7` CONTAINS `android-arm`, so the plain
/// Android arm key must refuse any asset naming v7.
fn asset_matches_platform(name: &str, platform_key: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('_', "-");
    let key = platform_key.to_ascii_lowercase();
    match key.as_str() {
        "windows_universal" => name.contains("windows") && !name.contains("arm"),
        "windows_arm" => name.contains("windows") && name.contains("arm"),
        "linux_universal" => name.contains("linux") && !name.contains("arm"),
        "linux_arm" => name.contains("linux") && name.contains("arm"),
        "mac_aarch64" => name.contains("mac"),
        "android_armv7" => {
            name.contains("android") && (name.contains("v7") || name.contains("armeabi"))
        }
        "android_arm" => {
            name.contains("android")
                && name.contains("arm")
                && !name.contains("v7")
                && !name.contains("armeabi")
        }
        _ => false,
    }
}

/// The artifact file extension this platform installs (`.zip` archives
/// on Windows/Linux, the `.dmg` image on macOS, the `.apk` on Android).
fn platform_artifact_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        ".dmg"
    } else if cfg!(target_os = "android") {
        ".apk"
    } else {
        ".zip"
    }
}

/// The platform target key this build resolves artifacts with — one of
/// the release asset family's targets.
///
/// The build's own flavor tag wins: `FOLAMC_ARCH_TAG` (`universal` /
/// `arm64`) is exported per CI leg by the build scripts, so a universal
/// build knows it installs the `windows-universal` / `linux-universal`
/// asset and an arm64 build the `_arm` assets. The retired pre-universal
/// tags (`amd64` / `intel64`) read as universal — the universal asset IS
/// the x86 flavor now. Local, untagged builds resolve by their own
/// target architecture instead of probing CPU features (there is no
/// per-tuning split to detect anymore).
pub fn platform_config_key() -> &'static str {
    // Android: the two APK flavors — 32-bit `armeabi-v7a` and 64-bit
    // `arm64-v8a`.
    #[cfg(target_os = "android")]
    {
        if cfg!(target_arch = "arm") {
            return "Android_ARMv7";
        }
        return "Android_ARM";
    }
    // macOS: the workflow ships one arm64 flavor (Apple Silicon).
    #[cfg(target_os = "macos")]
    {
        return "mac_aarch64";
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let (universal, arm): (&'static str, &'static str) = if cfg!(target_os = "windows") {
            ("windows_universal", "windows_arm")
        } else {
            ("linux_universal", "linux_arm")
        };
        match option_env!("FOLAMC_ARCH_TAG") {
            Some(tag) if tag.eq_ignore_ascii_case("universal") => return universal,
            Some(tag) if tag.eq_ignore_ascii_case("arm64") => return arm,
            // The retired pre-universal tags: both x86 tunings collapsed
            // into the one universal asset.
            Some(tag)
                if tag.eq_ignore_ascii_case("amd64") || tag.eq_ignore_ascii_case("intel64") =>
            {
                return universal
            }
            // An untagged build resolves by its own target architecture.
            _ => {}
        }
        if cfg!(target_arch = "aarch64") {
            return arm;
        }
        return universal;
    }
    // Any other platform never ships today; the universal baseline key.
    #[allow(unreachable_code)]
    {
        "windows_universal"
    }
}

/// Resolve `release`'s artifact for THIS platform — one of the release's
/// own assets, by download URL. The match order:
/// 1. the asset named for this platform (`folamc-<platform>.<ext>`);
/// 2. the release's only asset of this platform's extension, when the
///    family is small enough for that to be unambiguous;
/// 3. the release's single asset, whatever it is named.
/// `None` when the release carries no asset this platform can install.
pub fn artifact_for(release: &UpdateRelease) -> Option<String> {
    let key = platform_config_key();
    if let Some((_, url)) = release
        .artifacts
        .iter()
        .find(|(name, _)| asset_matches_platform(name, key))
    {
        return Some(url.clone());
    }
    let ext = platform_artifact_ext();
    let ext_hits: Vec<&(String, String)> = release
        .artifacts
        .iter()
        .filter(|(name, _)| name.to_ascii_lowercase().ends_with(ext))
        .collect();
    if ext_hits.len() == 1 {
        return Some(ext_hits[0].1.clone());
    }
    if release.artifacts.len() == 1 {
        return Some(release.artifacts[0].1.clone());
    }
    None
}

// ─── Fetching ────────────────────────────────────────────────────────────────

/// Fetch and parse a channel's release page over HTTPS: one GET of the
/// channel's OWN repo's releases endpoint, full releases only. The API's
/// error body (rate limits) surfaces as the error rather than an empty
/// list — "no versions yet" and "GitHub refused us" must not look alike.
///
/// The user's network drops whole batches of connections mid-flight
/// (the same flakiness `get_json`'s retry loop absorbs for the
/// catalogs), and a transient drop must not read as "the check failed":
/// the fetch tries three times with linear backoff before giving up.
pub async fn fetch_index(channel: UpdateChannel) -> Result<UpdateIndex> {
    let client = crate::java::catalog::http_client()?;
    let mut last_error: Option<anyhow::Error> = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
        }
        match fetch_index_once(&client, channel).await {
            Ok(value) => {
                return match &value {
                    Value::Array(list) => Ok(collect_releases(list)),
                    Value::Object(map) => {
                        let message = map
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown API error");
                        Err(anyhow!(
                            "the {} releases API answered: {message}",
                            channel.repo()
                        ))
                    }
                    _ => Err(anyhow!(
                        "the {} releases API answered an unexpected shape",
                        channel.repo()
                    )),
                };
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error
        .unwrap_or_else(|| anyhow!("the {} releases request failed", channel.repo())))
}

/// One attempt of [`fetch_index`]'s releases GET — against the channel's
/// own repo.
async fn fetch_index_once(client: &reqwest::Client, channel: UpdateChannel) -> Result<Value> {
    let response = client
        .get(channel.releases_api_url())
        .query(&[("per_page", "100")])
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("requesting the {} releases", channel.repo()))?;
    let status = response.status();
    let body = response
        .bytes()
        .await
        .with_context(|| format!("reading the {} releases", channel.repo()))?;
    if !status.is_success() {
        return Err(anyhow!(
            "the {} releases request failed: HTTP {status}",
            channel.repo()
        ));
    }
    // Parse locally off the buffered bytes so a truncated stream
    // surfaces as this attempt's error — the retry loop absorbs it.
    serde_json::from_slice(&body).with_context(|| format!("reading the {} releases", channel.repo()))
}

/// Blocking wrapper of [`fetch_index`] for GPUI's background executor —
/// the channel to read (`Release` → FolaAssets, `Beta` →
/// FolaAssets-BETA) decides which repo's release page is fetched.
pub fn fetch_index_blocking(channel: UpdateChannel) -> Result<UpdateIndex> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the releases runtime")?;
    rt.block_on(fetch_index(channel))
}

// ─── Blocking wrappers (GPUI callers) ──────────────────────────────────────
//
// reqwest's futures need a live Tokio reactor at poll time, but GPUI's
// executors are smol-based — awaiting these async helpers directly on them
// panics with "there is no reactor running" (the foreground executor IS the
// main thread, so the startup auto-check took the whole launcher down).
// Every network helper in launcher-core therefore has a `_blocking` twin
// (see `elyby::authenticate_blocking`): it builds a private current-thread
// runtime with `.enable_all()` and `block_on`s the async form. Callers run
// the twin on `cx.background_executor()`; feature-unified tokio (reqwest
// pulls `net`/`time`) supplies the IO + timer drivers.

/// Blocking wrapper of [`download_update`] for GPUI's background executor.
pub fn download_update_blocking(
    url_or_path: &str,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the update download runtime")?;
    rt.block_on(download_update(url_or_path, progress))
}

/// Blocking wrapper of [`fetch_text`] for GPUI's background executor.
pub fn fetch_text_blocking(url: &str) -> Result<String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the text fetch runtime")?;
    rt.block_on(fetch_text(url))
}

/// Fetch a small UTF-8 text document (a release's patch notes — the file at
/// its tag, or its asset). A 404 — the release published no such file — is
/// reported as it is, so the caller can say "no patch notes for this
/// version" instead of "the network failed".
async fn fetch_text(url: &str) -> Result<String> {
    let response = artifact_client()?
        .get(url)
        .header("Accept", "text/plain, text/markdown, */*")
        .send()
        .await
        .with_context(|| format!("requesting {url}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(anyhow!("the document at {url} answered HTTP {status}"));
    }
    let bytes = response
        .bytes()
        .await
        .with_context(|| format!("reading {url}"))?;
    String::from_utf8(bytes.to_vec()).with_context(|| format!("reading {url} as text"))
}

/// `.../launcher/update` — where downloaded update artifacts land.
pub fn update_dir() -> Result<PathBuf> {
    let dir = crate::config::launcher_root()?.join("update");
    std::fs::create_dir_all(&dir).context("creating the update folder")?;
    Ok(dir)
}

/// A launcher payload is tens of MiB — the artifact download is
/// resilience-tuned, unlike the 22 s JSON client: a total timeout that
/// small kills any link slower than ~28 Mbit/s mid-stream (the installer
/// wizard's "operation timed out"). The artifact client therefore has a
/// connect timeout and a per-read stall timeout instead — a slow link
/// keeps downloading, a dead one is abandoned — and [`download_update`]
/// retries with an HTTP Range resume.
const ARTIFACT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const ARTIFACT_STALL_TIMEOUT: Duration = Duration::from_secs(45);
/// One download = up to this many connections (a fresh connection or a
/// Range resume each time).
const ARTIFACT_ATTEMPTS: u32 = 5;

/// The artifact download client — see the constants above for why it is
/// not the 22 s JSON client.
fn artifact_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(ARTIFACT_CONNECT_TIMEOUT)
        .read_timeout(ARTIFACT_STALL_TIMEOUT)
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building the artifact download client")
}

/// The absolute URL an artifact reference downloads from. A release
/// asset's absolute `browser_download_url` (what [`artifact_for`]
/// resolves) passes through unchanged; a legacy repo-relative path is
/// grounded on [`ASSETS_BASE_URL`] — those paths only ever came from the
/// old FolaAssets index.
pub fn artifact_url(url_or_path: &str) -> String {
    if url_or_path.starts_with("http://") || url_or_path.starts_with("https://") {
        url_or_path.to_string()
    } else {
        format!(
            "{ASSETS_BASE_URL}{}",
            url_or_path.trim_start_matches('/')
        )
    }
}

/// Download an update artifact into the update folder and return the
/// local file. `url_or_path` is a release asset's absolute
/// `browser_download_url` (what [`artifact_for`] resolves) — a legacy
/// repo-relative path is still accepted and grounded by
/// [`artifact_url`]. `progress(done, total)` fires per chunk; `total`
/// is 0 when the server sends no length.
///
/// A payload is tens of MiB, so the download survives bad moments on the
/// wire: each attempt streams until the connection stalls, and a stalled
/// attempt is retried with an HTTP `Range` request that resumes from the
/// bytes already on disk (GitHub's asset CDN honours Range) instead of
/// starting the ~72 MiB over. The file only counts as complete when the
/// byte count matches the length the server declared.
pub async fn download_update(
    url_or_path: &str,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf> {
    let url = artifact_url(url_or_path);
    let client = artifact_client()?;
    let file_name = url
        .split(['?', '#'])
        .next()
        .and_then(|path| path.rsplit('/').next())
        .filter(|n| !n.is_empty())
        .unwrap_or("folamc-update");
    let dest = update_dir()?.join(file_name);

    let mut done: u64 = 0;
    let mut total: u64 = 0;
    let mut last_error: Option<anyhow::Error> = None;

    for attempt in 1..=ARTIFACT_ATTEMPTS {
        if attempt > 1 {
            // A short breath before the retrying connection.
            tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt - 1))).await;
        }
        match stream_attempt(&client, &url, &dest, &mut done, &mut total, progress).await {
            Ok(()) => {
                // total == 0: the server declared no length — a clean end
                // of stream is all the proof there is.
                if total == 0 || done >= total {
                    return Ok(dest);
                }
                last_error = Some(anyhow!(
                    "the update artifact arrived incomplete: {done} of {total} bytes"
                ));
            }
            Err(error) => {
                // The bytes that landed stay counted in `done` — the next
                // attempt resumes from them instead of starting over.
                last_error = Some(error);
            }
        }
        progress(done, total);
    }
    Err(last_error.unwrap_or_else(|| anyhow!("the update artifact download failed")))
}

/// One streaming attempt of [`download_update`]. Resumes from `done`
/// bytes when the server answers `206 Partial Content` (the file is
/// appended); a server that ignores `Range` answers `200` and the file
/// restarts from zero. `done` keeps counting the bytes on disk even when
/// the attempt fails, so the caller can resume.
async fn stream_attempt(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    done: &mut u64,
    total: &mut u64,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<()> {
    let from = *done;
    let mut request = client.get(url);
    if from > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
    }
    let response = request
        .send()
        .await
        .context("requesting the update artifact")?;
    if from > 0 && response.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Everything is already on disk — the range starts past the end.
        return Ok(());
    }
    let response = response
        .error_for_status()
        .context("the update artifact request failed")?;

    let resumed = from > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut file = if resumed {
        std::fs::OpenOptions::new().append(true).open(dest)
    } else {
        std::fs::File::create(dest)
    }
    .context("creating the update file")?;

    let mut attempt_done = if resumed { from } else { 0 };
    let content_length = response.content_length().unwrap_or(0);
    // A 206 carries the REMAINING length; the file's total is what is on
    // disk plus what is still coming. No length at all means "unknown".
    *total = if content_length == 0 {
        0
    } else if resumed {
        from.saturating_add(content_length)
    } else {
        content_length
    };

    let mut stream = response.bytes_stream();
    loop {
        let chunk = match stream.next().await {
            Some(Ok(chunk)) => chunk,
            Some(Err(error)) => {
                // `done` still holds every byte written before the stall.
                return Err(error).context("reading the update artifact stream");
            }
            None => break,
        };
        std::io::Write::write_all(&mut file, &chunk).context("writing the update file")?;
        attempt_done += chunk.len() as u64;
        *done = attempt_done;
        progress(attempt_done, *total);
    }
    std::io::Write::flush(&mut file).context("flushing the update file")?;
    Ok(())
}

/// Launch a downloaded update artifact:
/// - Windows `.msi` → `msiexec /i`;
/// - macOS `.dmg` → `open` (mounts it; the installer app takes over);
/// - Linux `.zip` → extracted next to the download and the folder opened;
/// - anything else → the containing folder is opened so the user can run
///   the installer themselves.
pub fn run_update_installer(path: &Path) -> Result<String> {
    #[cfg_attr(
        not(any(target_os = "windows", target_os = "macos", target_os = "linux")),
        allow(unused_variables)
    )]
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "windows")]
    {
        let is_msi = path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("msi"))
            .unwrap_or(false);
        if is_msi {
            std::process::Command::new("msiexec")
                .arg("/i")
                .arg(&path)
                .spawn()
                .context("launching msiexec")?;
            return Ok("Installer running — it will restart the launcher.".into());
        }
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(&path)
            .spawn()
            .context("opening the installer")?;
        return Ok("Installer running — it will restart the launcher.".into());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .context("opening the update disk image")?;
        return Ok("Disk image opened — drag the new launcher over the old one.".into());
    }
    #[cfg(target_os = "linux")]
    {
        let is_zip = path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
        if is_zip {
            let dir = path
                .parent()
                .unwrap_or(Path::new("."))
                .join("extracted");
            let _ = std::fs::create_dir_all(&dir);
            let unzip = std::process::Command::new("unzip")
                .arg("-o")
                .arg(&path)
                .arg("-d")
                .arg(&dir)
                .status();
            if let Ok(status) = unzip {
                if status.success() {
                    std::process::Command::new("xdg-open")
                        .arg(&dir)
                        .spawn()
                        .context("opening the extracted update")?;
                    return Ok("Update extracted — run it from the opened folder.".into());
                }
            }
            // unzip missing or failed: still open the folder with the zip.
            tracing::warn!("unzip failed for {path:?} — opening the folder instead");
        }
        std::process::Command::new("xdg-open")
            .arg(path.parent().unwrap_or(Path::new(".")))
            .spawn()
            .context("opening the update folder")?;
        return Ok("Opened the update folder — run the installer from there.".into());
    }
    #[allow(unreachable_code)]
    Err(anyhow::anyhow!(
        "This platform has no in-app updater — download the installer from the channel's release page ({} on Release, {} on Beta).",
        RELEASE_REPO,
        BETA_REPO
    ))
}

// ─── update.info — the hand-off file between the launcher and the updater ──
//
// When the user accepts an update, the launcher writes this plain-text file
// next to the updater binary and starts it; the updater reads the current
// and target identities, resolves the target release off the release page
// (the channel named by CHANNEL — release by default) and replaces the
// install:
//
// ```text
// # UPDATE INFO
// CURR_VERSION_ID = 1
// CURR_VERSION = 0.1.0
// INSTALLED_DATE = 23/12/2026
//
// # UPGRADE INFO
// UPDATE_VERSION_ID = 2
// UPDATE_VERSION = 0.1.1
// CHANNEL = beta
// ```

/// What the launcher writes into (and the updater reads out of)
/// `update.info`.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateInfo {
    /// The running build's verid (`src/version.rs`'s `verid()`).
    pub curr_version_id: u64,
    /// The running build's display version.
    pub curr_version: String,
    /// When this install first started (the settings' `installed_date`).
    pub installed_date: String,
    /// The target release's verid (the tag's number).
    pub update_version_id: u64,
    /// The target release's display version (its tag).
    pub update_version: String,
    /// Which channel of the release page the target lives in —
    /// `UpdateChannel::key()` ("release" / "beta"). Older files carry no
    /// CHANNEL leaf and read as release.
    pub channel: UpdateChannel,
    /// The update payload, already downloaded and verified by the
    /// launcher (the update popup's download page) — the updater then
    /// swaps it in without fetching anything. `None` (and every older
    /// hand-off file) means the updater resolves and downloads the
    /// artifact itself.
    pub payload_path: Option<PathBuf>,
}

impl UpdateInfo {
    /// Serialize into the documented plain-text shape.
    pub fn to_text(&self) -> String {
        format!(
            "# UPDATE INFO\n\
             CURR_VERSION_ID = {}\n\
             CURR_VERSION = {}\n\
             INSTALLED_DATE = {}\n\
             \n\
             # UPGRADE INFO\n\
             UPDATE_VERSION_ID = {}\n\
             UPDATE_VERSION = {}\n\
             CHANNEL = {}\n",
            self.curr_version_id,
            self.curr_version,
            self.installed_date,
            self.update_version_id,
            self.update_version,
            self.channel.key(),
        ) + &match &self.payload_path {
            Some(path) => format!("PAYLOAD_PATH = {}\n", path.display()),
            None => String::new(),
        }
    }

    /// Parse the documented shape (comments `# …`, blank lines and
    /// `KEY = VALUE` leaves). `UPDATE_VERSION` is preferred under the
    /// UPGRADE header, but a second `CURR_VERSION` there is accepted too
    /// (the hand-written spec sheet names it that way). `CHANNEL` names
    /// the target's channel; missing files read as release.
    pub fn parse(text: &str) -> Option<Self> {
        let mut curr_id: Option<u64> = None;
        let mut curr_version: Option<String> = None;
        let mut installed: Option<String> = None;
        let mut update_id: Option<u64> = None;
        let mut update_version: Option<String> = None;
        let mut channel = UpdateChannel::Release;
        let mut payload_path: Option<PathBuf> = None;
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix('#') {
                section = rest.trim().to_ascii_uppercase();
                continue;
            }
            let Some(eq) = line.find('=') else { continue };
            let key = line[..eq].trim().to_ascii_uppercase();
            let value = line[eq + 1..].trim().to_string();
            match (section.as_str(), key.as_str()) {
                ("UPDATE INFO", "CURR_VERSION_ID") => {
                    curr_id = value.parse().ok();
                }
                ("UPDATE INFO", "CURR_VERSION") => curr_version = Some(value),
                ("UPDATE INFO", "INSTALLED_DATE") => installed = Some(value),
                ("UPGRADE INFO", "UPDATE_VERSION_ID") => update_id = value.parse().ok(),
                ("UPGRADE INFO", "UPDATE_VERSION") => update_version = Some(value),
                // The spec sheet's typo: a CURR_VERSION under UPGRADE INFO
                // means the target version.
                ("UPGRADE INFO", "CURR_VERSION") => update_version = Some(value),
                // Which channel of the release page the target lives in.
                ("UPGRADE INFO", "CHANNEL") => channel = UpdateChannel::parse(&value),
                // The payload the launcher already downloaded, when it did.
                ("UPGRADE INFO", "PAYLOAD_PATH") => payload_path = Some(value.into()),
                _ => {}
            }
        }
        Some(UpdateInfo {
            curr_version_id: curr_id?,
            curr_version: curr_version?,
            installed_date: installed.unwrap_or_default(),
            update_version_id: update_id?,
            update_version: update_version?,
            channel,
            payload_path,
        })
    }
}

/// The folder the launcher is INSTALLED in — where its AppImage/binary
/// and the bundled updater live, and where `update.info` belongs.
///
/// `std::env::current_exe()` is NOT that folder when the launcher runs
/// as an AppImage: there the process image is the read-only squashfs
/// mount (`/tmp/.mount_…/usr/bin/folamc`), and writing `update.info`
/// next to it dies with "Read-only file system (os error 30)". The
/// AppImage runtime exports `APPIMAGE` — the absolute path of the
/// `.appimage` file the user launched — so its parent is the real,
/// writable install folder. Everything else (a plain binary from the
/// platform zip, a dev build) falls back to the exe's own folder.
pub fn install_dir() -> Result<PathBuf> {
    // The AppImage runtime exports APPIMAGE — the .appimage file's own
    // path. Only a non-empty, absolute, really-existing path counts
    // (a dev's stray env var cannot redirect the updater).
    let appimage = std::env::var("APPIMAGE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .filter(|path| path.is_file());
    if let Some(parent) = appimage.as_deref().and_then(Path::parent) {
        return Ok(parent.to_path_buf());
    }
    std::env::current_exe()
        .context("resolving this launcher process's binary")
        .and_then(|exe| {
            exe.parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| anyhow!("the launcher binary has no parent folder"))
        })
}

/// Write `update.info` to `dir` for the updater the launcher is about to
/// start.
pub fn write_update_info(
    dir: &Path,
    info: &UpdateInfo,
) -> Result<()> {
    std::fs::write(dir.join("update.info"), info.to_text())
        .context("writing update.info for the updater")
}

/// Read `update.info` from `dir` (the updater's entry point).
pub fn read_update_info(dir: &Path) -> Result<UpdateInfo> {
    let text = std::fs::read_to_string(dir.join("update.info"))
        .context("reading update.info")?;
    UpdateInfo::parse(&text).context("parsing update.info")
}

/// Move `from` onto `to`, surviving a filesystem boundary. `rename` is
/// the atomic fast path but it never crosses devices — staging on tmpfs
/// (a /tmp default) and installing into `~/.local` dies with EXDEV
/// ("Invalid cross-device link", os error 18), which is exactly where
/// the updater's swap tripped. The fallback is the standard cross-device
/// dance: copy byte-for-byte, then drop the source.
pub fn move_into_place(from: &Path, to: &Path) -> Result<()> {
    if let Err(error) = std::fs::rename(from, to) {
        // Any refusal (EXDEV, a mount flag, a locked target on Windows)
        // falls back to the copy — the move still lands.
        tracing::warn!(
            "renaming {} onto {} refused ({error}) — copying across the boundary instead",
            from.display(),
            to.display()
        );
        std::fs::copy(from, to)
            .with_context(|| format!("copying {} onto {}", from.display(), to.display()))?;
        std::fs::remove_file(from)
            .with_context(|| format!("removing the moved-away source {}", from.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ─── Live: the real release pages of both repos ─────────────────────
    //
    // cargo test -p launcher-core --lib -- --ignored live --nocapture
    //
    // Fetches BOTH repos' actual releases lists over HTTPS and runs the
    // whole resolve chain the installer wizard and the Settings ▸ Update
    // menu use — the contract between FolaMC, FolaAssets and
    // FolaAssets-BETA, checked against the real release pages instead of
    // a fixture.
    #[test]
    #[ignore = "network: parses the live release pages of both repos"]
    fn live_release_pages_parse() {
        let release = fetch_index_blocking(UpdateChannel::Release)
            .expect("the live Release channel (FolaAssets) parses");
        assert!(
            !release.releases.is_empty(),
            "FolaAssets publishes at least one full release"
        );
        for entry in &release.releases {
            assert!(entry.verid >= 1, "tags carry a version id: {entry:?}");
            assert!(
                !entry.version.is_empty(),
                "the release carries its display label: {entry:?}"
            );
        }
        println!(
            "live {RELEASE_REPO}: {} full releases, latest {:?} dated {:?}",
            release.releases.len(),
            release.latest().map(|r| &r.version),
            release.latest().and_then(|r| r.date_added.clone())
        );

        // The Beta repo may be brand new (no releases yet) — its page must
        // still parse, as an empty list rather than an error.
        let beta = fetch_index_blocking(UpdateChannel::Beta)
            .expect("the live Beta channel (FolaAssets-BETA) parses");
        println!(
            "live {BETA_REPO}: {} full releases, latest {:?}",
            beta.releases.len(),
            beta.latest().map(|r| &r.version)
        );
    }

    /// A releases page saved from the API
    /// (`curl https://api.github.com/repos/<repo>/releases > page.json`) —
    /// set `FOLAMC_RELEASES_FIXTURE=<file>` to parse it offline and see
    /// which entries count as versions.
    #[test]
    #[ignore = "set FOLAMC_RELEASES_FIXTURE to a saved releases JSON file"]
    fn saved_releases_page_parses() {
        let path = std::env::var("FOLAMC_RELEASES_FIXTURE")
            .expect("FOLAMC_RELEASES_FIXTURE=<a saved releases page>");
        let json = std::fs::read_to_string(&path).expect("read the saved releases page");
        let index = parse_releases(&json);
        for entry in &index.releases {
            println!(
                "{:?} (id {}) dated {:?} — {} assets",
                entry.version,
                entry.verid,
                entry.date_added,
                entry.artifacts.len()
            );
        }
        println!("{} full releases on the saved page", index.releases.len());
    }

    /// One repo's releases API payload: two full releases (r1, r2), one
    /// pre-release (b1), one draft, and one full release whose tag is not
    /// part of the r/b scheme (skipped). The pre-release used to BE the
    /// Beta channel — now it is simply never served.
    const RELEASES: &str = r#"[
  {
    "tag_name": "r1",
    "name": "r1",
    "draft": false,
    "prerelease": false,
    "published_at": "2026-12-24T10:00:00Z",
    "assets": [
      {"name": "folamc-windows-universal.zip", "browser_download_url": "https://github.com/Fola-Org/FolaAssets/releases/download/r1/folamc-windows-universal.zip"},
      {"name": "folamc-mac.dmg", "browser_download_url": "https://github.com/Fola-Org/FolaAssets/releases/download/r1/folamc-mac.dmg"}
    ]
  },
  {
    "tag_name": "r2",
    "name": "",
    "draft": false,
    "prerelease": false,
    "published_at": "2026-12-25T12:00:00Z",
    "assets": []
  },
  {
    "tag_name": "b1",
    "name": "b1",
    "draft": false,
    "prerelease": true,
    "published_at": "2026-12-25T13:00:00Z",
    "assets": [
      {"name": "folamc-android-armv7.apk", "browser_download_url": "https://github.com/Fola-Org/FolaAssets/releases/download/b1/folamc-android-armv7.apk"},
      {"name": "folamc-android-arm.apk", "browser_download_url": "https://github.com/Fola-Org/FolaAssets/releases/download/b1/folamc-android-arm.apk"}
    ]
  },
  {
    "tag_name": "draft-r3",
    "name": "",
    "draft": true,
    "prerelease": false,
    "published_at": "2026-12-26T00:00:00Z",
    "assets": []
  },
  {
    "tag_name": "v9.9.9",
    "name": "",
    "draft": false,
    "prerelease": false,
    "published_at": "2026-12-20T00:00:00Z",
    "assets": []
  }
]"#;

    #[test]
    fn tags_carry_the_version_id_after_the_channel_letter() {
        assert_eq!(parse_tag_id("r1"), Some(1));
        assert_eq!(parse_tag_id("b12"), Some(12));
        // GitHub tags are case-sensitive in practice; a capitalized one
        // still counts.
        assert_eq!(parse_tag_id("R3"), Some(3));
        assert_eq!(parse_tag_id("B2"), Some(2));
        // A bare number is tolerated (a release tagged just `1`).
        assert_eq!(parse_tag_id("1"), Some(1));
        // Anything outside the scheme is skipped, not guessed.
        assert_eq!(parse_tag_id("v1.2.3"), None);
        assert_eq!(parse_tag_id("beta"), None);
        assert_eq!(parse_tag_id(""), None);
    }

    #[test]
    fn each_channel_reads_its_own_repo() {
        // The repo IS the channel: Release reads FolaAssets, Beta reads
        // FolaAssets-BETA — one endpoint per channel, never the same one.
        assert_eq!(UpdateChannel::Release.repo(), "Fola-Org/FolaAssets");
        assert_eq!(UpdateChannel::Beta.repo(), "Fola-Org/FolaAssets-BETA");
        // …and the short name the UI prints is the repo's own.
        assert_eq!(UpdateChannel::Release.repo_name(), "FolaAssets");
        assert_eq!(UpdateChannel::Beta.repo_name(), "FolaAssets-BETA");
        assert_eq!(
            UpdateChannel::Release.releases_api_url(),
            "https://api.github.com/repos/Fola-Org/FolaAssets/releases"
        );
        assert_eq!(
            UpdateChannel::Beta.releases_api_url(),
            "https://api.github.com/repos/Fola-Org/FolaAssets-BETA/releases"
        );
        assert_eq!(
            UpdateChannel::Beta.releases_page_url(),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases"
        );
        assert_eq!(
            UpdateChannel::Release.assets_base_url(),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/"
        );
        // The keys the update.info hand-off and the settings carry are
        // unchanged — an older updater still reads a newer launcher's
        // file.
        assert_eq!(UpdateChannel::parse("beta"), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::parse("BETA"), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::parse(""), UpdateChannel::Release);
        assert_eq!(UpdateChannel::default(), UpdateChannel::Release);
        assert_eq!(UpdateChannel::Beta.key(), "beta");
        assert_eq!(UpdateChannel::Release.key(), "release");
    }

    #[test]
    fn full_releases_only_a_pre_release_is_never_served() {
        let index = parse_releases(RELEASES);
        // r1 + r2 only: the pre-release (b1) stays out — it used to BE
        // the Beta channel — the draft stays out, and the off-scheme tag
        // (v9.9.9) is skipped.
        assert_eq!(
            index.releases.iter().map(|r| r.verid).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    /// A FolaAssets-BETA releases page: Beta builds are ordinary releases
    /// there — a pre-release on the Beta repo is skipped exactly like one
    /// on FolaAssets, and so is a draft.
    const BETA_REPO_RELEASES: &str = r#"[
  {
    "tag_name": "b3",
    "name": "0.1.1 (3) Beta",
    "draft": false,
    "prerelease": false,
    "published_at": "2026-12-27T10:00:00Z",
    "assets": [
      {"name": "folamc-linux-universal.zip", "browser_download_url": "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b3/folamc-linux-universal.zip"}
    ]
  },
  {
    "tag_name": "b4",
    "name": "0.1.1 (4) Beta",
    "draft": false,
    "prerelease": true,
    "published_at": "2026-12-28T10:00:00Z",
    "assets": []
  },
  {
    "tag_name": "b5",
    "name": "",
    "draft": true,
    "prerelease": false,
    "published_at": null,
    "assets": []
  }
]"#;

    #[test]
    fn a_beta_repo_page_serves_its_full_releases_only() {
        let index = parse_releases(BETA_REPO_RELEASES);
        // b4 is a pre-release (never served) and b5 a draft (unpublished):
        // only b3 is a version, and its asset URLs point at the Beta repo.
        assert_eq!(index.latest().map(|r| r.verid), Some(3));
        let b3 = index.find(3).unwrap();
        assert_eq!(b3.version, "0.1.1 (3) Beta");
        assert_eq!(b3.date_added.as_deref(), Some("2026-12-27"));
        assert_eq!(
            b3.artifacts[0].1,
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b3/folamc-linux-universal.zip"
        );
        assert!(
            index.find(4).is_none(),
            "a pre-release on the Beta repo is never a version"
        );
        assert!(index.find(5).is_none(), "a draft is never a version");
    }

    #[test]
    fn artifact_urls_pass_through_and_ground_legacy_paths_on_folaassets() {
        // A release asset's absolute URL (what artifact_for resolves)
        // downloads from wherever it points — the Beta repo included.
        let beta_asset = "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b3/folamc-linux-universal.zip";
        assert_eq!(artifact_url(beta_asset), beta_asset);
        // A legacy repo-relative path only ever came from the old
        // FolaAssets index — it stays grounded there.
        assert_eq!(
            artifact_url("Binary/Release/WINDOWS_UNIVERSAL/1/folamc.zip"),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/Binary/Release/WINDOWS_UNIVERSAL/1/folamc.zip"
        );
        assert_eq!(
            artifact_url("/Binary/Release/WINDOWS_UNIVERSAL/1/folamc.zip"),
            format!(
                "{ASSETS_BASE_URL}Binary/Release/WINDOWS_UNIVERSAL/1/folamc.zip"
            )
        );
    }

    #[test]
    fn releases_carry_their_own_date_and_display_tag() {
        let index = parse_releases(RELEASES);
        let r1 = index.find(1).unwrap();
        // GitHub's published_at, trimmed to the display date.
        assert_eq!(r1.date_added.as_deref(), Some("2026-12-24"));
        assert_eq!(r1.version, "r1");
        // A release with no name falls back to its tag for display.
        let r2 = index.find(2).unwrap();
        assert_eq!(r2.version, "r2");
        assert_eq!(r2.date_added.as_deref(), Some("2026-12-25"));
    }

    #[test]
    fn release_assets_arrive_as_name_and_download_url_pairs() {
        let index = parse_releases(RELEASES);
        let r1 = index.find(1).unwrap();
        assert_eq!(r1.artifacts.len(), 2);
        assert_eq!(
            r1.artifacts[0],
            (
                "folamc-windows-universal.zip".to_string(),
                "https://github.com/Fola-Org/FolaAssets/releases/download/r1/folamc-windows-universal.zip"
                    .to_string()
            )
        );
        // r2 shipped no assets — its rows resolve to None, not a crash.
        assert!(index.find(2).unwrap().artifacts.is_empty());
    }

    #[test]
    fn outdated_is_verid_comparison_not_version_strings() {
        let index = parse_releases(RELEASES);
        // The release channel tops out at r2: only a build on r1 is outdated.
        assert!(index.is_outdated(1));
        // Equal verid → latest (even though the display strings differ).
        assert!(!index.is_outdated(2));
        // A build newer than the channel → latest.
        assert!(!index.is_outdated(3));
        // An empty channel publishes nothing → nothing to be outdated by.
        assert!(!UpdateIndex::default().is_outdated(1));
    }

    #[test]
    fn latest_is_highest_verid_regardless_of_api_order() {
        let shuffled = r#"[
            {"tag_name": "r7", "name": "", "draft": false, "prerelease": false, "published_at": "2026-12-01T00:00:00Z", "assets": []},
            {"tag_name": "r3", "name": "", "draft": false, "prerelease": false, "published_at": "2026-12-02T00:00:00Z", "assets": []}
        ]"#;
        let index = parse_releases(shuffled);
        let latest = index.latest().unwrap();
        assert_eq!(latest.verid, 7);
        assert_eq!(latest.version, "r7");
        assert_eq!(index.find(3).unwrap().verid, 3);
    }

    #[test]
    fn garbage_input_yields_no_releases() {
        assert!(parse_releases("").releases.is_empty());
        assert!(parse_releases("not json at all").releases.is_empty());
        // The API's error object (rate limits) is not an array — no panic.
        assert!(parse_releases(r#"{"message": "API rate limit exceeded"}"#)
            .releases
            .is_empty());
    }

    // ─── Asset matching — the per-platform artifact ───────────────────────

    /// The published asset family: one asset per platform target. The
    /// runtime key must find its own asset — and NEVER a sibling's.
    const PLATFORM_ASSETS: &[(&str, &str)] = &[
        ("windows_universal", "folamc-windows-universal.zip"),
        ("windows_arm", "folamc-windows-arm.zip"),
        ("linux_universal", "folamc-linux-universal.zip"),
        ("linux_arm", "folamc-linux-arm.zip"),
        ("mac_aarch64", "folamc-mac.dmg"),
        ("Android_ARMv7", "folamc-android-armv7.apk"),
        ("Android_ARM", "folamc-android-arm.apk"),
    ];

    #[test]
    fn every_platform_matches_its_asset_and_only_its_asset() {
        for (key, asset) in PLATFORM_ASSETS {
            assert!(
                asset_matches_platform(asset, key),
                "{key} must match its own asset {asset}"
            );
            for (other_key, _) in PLATFORM_ASSETS {
                if other_key == key {
                    continue;
                }
                // The real trap: `android-armv7` CONTAINS `android-arm`,
                // and `windows-arm` shares `windows` with the universal
                // leg. No sibling may ever grab another's asset.
                assert!(
                    !asset_matches_platform(asset, other_key),
                    "{other_key} must not grab {asset}"
                );
            }
        }
    }

    #[test]
    fn asset_matching_tolerates_case_and_underscores() {
        assert!(asset_matches_platform("FolaMC-Windows-Universal.zip", "WINDOWS_UNIVERSAL"));
        assert!(asset_matches_platform("folamc_windows_arm.zip", "windows_arm"));
        assert!(asset_matches_platform("folamc-macOS.dmg", "mac_aarch64"));
        assert!(asset_matches_platform("folamc-android-arm64.apk", "android_arm"));
        assert!(asset_matches_platform("folamc-android-armeabi-v7a.apk", "android_armv7"));
    }

    #[test]
    fn artifact_for_picks_this_platforms_asset_out_of_the_full_family() {
        let assets = PLATFORM_ASSETS
            .iter()
            .map(|(_, name)| {
                (
                    name.to_string(),
                    format!("https://github.com/Fola-Org/FolaAssets/releases/download/r1/{name}"),
                )
            })
            .collect();
        let release = UpdateRelease {
            verid: 1,
            version: "r1".into(),
            tag: "r1".into(),
            date_added: None,
            body: String::new(),
            artifacts: assets,
        };
        let (expected_key, expected_asset) = PLATFORM_ASSETS
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(platform_config_key()))
            .expect("the runtime key is one of the published targets");
        assert_eq!(
            artifact_for(&release).as_deref(),
            Some(
                format!(
                    "https://github.com/Fola-Org/FolaAssets/releases/download/r1/{expected_asset}"
                )
                .as_str()
            ),
            "the runtime platform ({expected_key}) must resolve its own asset"
        );
    }

    #[test]
    fn artifact_for_falls_back_to_the_only_asset_of_the_platforms_extension() {
        // A release that ships just one archive — no platform word at
        // all — still installs: exactly one asset of this platform's
        // extension is unambiguous.
        let ext = platform_artifact_ext();
        let release = UpdateRelease {
            verid: 1,
            version: "r1".into(),
            tag: "r1".into(),
            date_added: None,
            body: String::new(),
            artifacts: vec![(
                format!("folamc{ext}"),
                "https://example.test/folamc".to_string() + ext,
            )],
        };
        assert_eq!(
            artifact_for(&release).as_deref(),
            Some(format!("https://example.test/folamc{ext}").as_str())
        );
    }

    #[test]
    fn artifact_for_falls_back_to_a_lone_asset_of_any_name() {
        let release = UpdateRelease {
            verid: 1,
            version: "r1".into(),
            tag: "r1".into(),
            date_added: None,
            body: String::new(),
            artifacts: vec![(
                "payload.bin".to_string(),
                "https://example.test/payload.bin".to_string(),
            )],
        };
        assert_eq!(
            artifact_for(&release).as_deref(),
            Some("https://example.test/payload.bin")
        );
    }

    #[test]
    fn artifact_for_is_none_without_any_usable_asset() {
        let release = UpdateRelease {
            verid: 1,
            version: "r1".into(),
            tag: "r1".into(),
            date_added: None,
            body: String::new(),
            artifacts: Vec::new(),
        };
        assert_eq!(artifact_for(&release), None);
    }

    #[test]
    fn platform_config_key_names_a_published_target_shape() {
        // Whatever this build is, the key it resolves with is one of the
        // documented shapes.
        let key = platform_config_key();
        assert!(matches!(
            key,
            "windows_universal"
                | "windows_arm"
                | "linux_universal"
                | "linux_arm"
                | "mac_aarch64"
                | "Android_ARMv7"
                | "Android_ARM"
        ));
    }

    // ─── update.info — the hand-off file ──────────────────────────────────

    #[test]
    fn update_info_round_trips_the_documented_shape() {
        let info = UpdateInfo {
            payload_path: None,
            curr_version_id: 1,
            curr_version: "0.1.0".into(),
            installed_date: "23/12/2026".into(),
            update_version_id: 2,
            update_version: "0.1.1".into(),
            channel: UpdateChannel::Beta,
        };
        let text = info.to_text();
        assert_eq!(
            text,
            "# UPDATE INFO\n\
             CURR_VERSION_ID = 1\n\
             CURR_VERSION = 0.1.0\n\
             INSTALLED_DATE = 23/12/2026\n\
             \n\
             # UPGRADE INFO\n\
             UPDATE_VERSION_ID = 2\n\
             UPDATE_VERSION = 0.1.1\n\
             CHANNEL = beta\n"
        );
        assert_eq!(UpdateInfo::parse(&text), Some(info));
    }

    /// A hand-off written before the popup downloaded the payload itself
    /// carries no PAYLOAD_PATH — the updater then fetches the artifact.
    #[test]
    fn update_info_without_a_payload_path_still_parses() {
        let text = "# UPDATE INFO\n\
                    CURR_VERSION_ID = 1\n\
                    CURR_VERSION = 0.1.0\n\
                    INSTALLED_DATE = 23/12/2026\n\
                    \n\
                    # UPGRADE INFO\n\
                    UPDATE_VERSION_ID = 2\n\
                    UPDATE_VERSION = 0.1.1\n\
                    CHANNEL = beta\n";
        let info = UpdateInfo::parse(text).expect("parses");
        assert_eq!(info.payload_path, None);
    }

    /// The update popup downloads the payload itself and hands the
    /// updater the ready file: the leaf round-trips, and a path with
    /// spaces or an `=` in it survives (the parser takes everything
    /// after the first `=`).
    #[test]
    fn update_info_carries_a_ready_payload_path() {
        let info = UpdateInfo {
            payload_path: Some(PathBuf::from("/data/FolaMC Files/update/folamc=dmg.zip")),
            curr_version_id: 1,
            curr_version: "0.1.0".into(),
            installed_date: "23/12/2026".into(),
            update_version_id: 2,
            update_version: "0.1.1 Beta 2".into(),
            channel: UpdateChannel::Beta,
        };
        let text = info.to_text();
        assert!(
            text.ends_with("PAYLOAD_PATH = /data/FolaMC Files/update/folamc=dmg.zip\n"),
            "{text}"
        );
        assert_eq!(UpdateInfo::parse(&text), Some(info));
    }

    #[test]
    fn releases_keep_their_tag_and_resolve_their_patch_notes() {
        let page = r###"[
          {
            "tag_name": "b6",
            "name": "0.1.2 Beta 3",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-29T10:00:00Z",
            "body": "## What changed\n\n- the running line\n",
            "assets": [
              {"name": "patches.md", "browser_download_url": "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b6/patches.md"}
            ]
          },
          {
            "tag_name": "b5",
            "name": "0.1.2 Beta 2",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-28T10:00:00Z",
            "assets": []
          }
        ]"###;
        let index = parse_releases(page);
        let b6 = index.find(6).expect("b6");
        assert_eq!(b6.tag, "b6");
        // The body rides along as GitHub wrote it — it is never the
        // launcher's Notice (that is NOTICE_URL).
        assert_eq!(b6.body, "## What changed\n\n- the running line\n");
        // The notes are read from the file at the release's own tag first…
        assert_eq!(
            b6.patches_notes_tag_url(UpdateChannel::Beta),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets-BETA/b6/patches.md"
        );
        // …and from the listed asset second.
        assert_eq!(
            b6.patches_notes_url(UpdateChannel::Beta),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b6/patches.md"
        );
        // b5 published no patches.md asset: its second try is the
        // tag-based asset URL, where GitHub answers 404 — "no patch notes
        // published". Its first try is still the file at the tag.
        let b5 = index.find(5).expect("b5");
        assert_eq!(b5.tag, "b5");
        assert_eq!(
            b5.patches_notes_tag_url(UpdateChannel::Beta),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets-BETA/b5/patches.md"
        );
        assert_eq!(
            b5.patches_notes_url(UpdateChannel::Beta),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b5/patches.md"
        );
    }

    #[test]
    fn a_release_without_a_patches_md_asset_has_no_asset_url() {
        let release = UpdateRelease {
            verid: 7,
            version: "0.1.2 Beta 4".into(),
            tag: "b7".into(),
            date_added: None,
            body: "  \n\t".into(),
            artifacts: Vec::new(),
        };
        assert!(release.asset_url(PATCHES_ASSET).is_none());
    }

    /// A channel's release number names its tag (the letter is the
    /// channel, the number the id) and so the address its `patches.md`
    /// is served under — the same address a listed release resolves to.
    #[test]
    fn a_channel_s_release_number_names_its_tag_and_its_patches_url() {
        assert_eq!(UpdateChannel::release_tag(UpdateChannel::Release, 7), "r7");
        assert_eq!(UpdateChannel::release_tag(UpdateChannel::Beta, 12), "b12");
        assert_eq!(parse_tag_id("r7"), Some(7));
        assert_eq!(parse_tag_id("b12"), Some(12));
        assert_eq!(
            UpdateChannel::patches_notes_url_for(UpdateChannel::Release, 7),
            "https://github.com/Fola-Org/FolaAssets/releases/download/r7/patches.md"
        );
        assert_eq!(
            UpdateChannel::patches_notes_url_for(UpdateChannel::Beta, 12),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b12/patches.md"
        );
        let listed = UpdateRelease {
            verid: 7,
            version: "0.1.1".into(),
            tag: "r7".into(),
            date_added: None,
            body: String::new(),
            artifacts: Vec::new(),
        };
        assert_eq!(
            listed.patches_notes_url(UpdateChannel::Release),
            UpdateChannel::patches_notes_url_for(UpdateChannel::Release, 7)
        );
        // The build's channel follows its Beta flag.
        assert_eq!(UpdateChannel::of_build(true), UpdateChannel::Beta);
        assert_eq!(UpdateChannel::of_build(false), UpdateChannel::Release);
        assert_eq!(
            NOTICE_URL,
            "https://raw.githubusercontent.com/Fola-Org/FolaMC/main/NOTICE"
        );
    }

    /// A version's patch notes are the FILE at its tag: the same number
    /// names the tag (`r3` / `b3`) in the channel's own repo, read as raw
    /// content — for a release the list carries and for one it does not.
    #[test]
    fn a_version_s_patch_notes_are_the_file_at_its_tag() {
        assert_eq!(
            UpdateChannel::patches_notes_tag_url_for(UpdateChannel::Release, 3),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r3/patches.md"
        );
        assert_eq!(
            UpdateChannel::patches_notes_tag_url_for(UpdateChannel::Beta, 3),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets-BETA/b3/patches.md"
        );
        let listed = UpdateRelease {
            verid: 3,
            version: "0.1.1 (3) Beta".into(),
            tag: "b3".into(),
            date_added: None,
            body: String::new(),
            artifacts: Vec::new(),
        };
        assert_eq!(
            listed.patches_notes_tag_url(UpdateChannel::Beta),
            UpdateChannel::patches_notes_tag_url_for(UpdateChannel::Beta, 3)
        );
        // The release's asset under the same tag stays the second try.
        assert_eq!(
            listed.patches_notes_url(UpdateChannel::Beta),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b3/patches.md"
        );
    }

    #[test]
    fn update_info_defaults_to_the_release_channel() {
        // An old update.info with no CHANNEL leaf reads as release.
        let text = "# UPDATE INFO\n\
                    CURR_VERSION_ID = 1\n\
                    CURR_VERSION = 0.1.0\n\
                    INSTALLED_DATE = 23/12/2026\n\
                    \n\
                    # UPGRADE INFO\n\
                    UPDATE_VERSION_ID = 2\n\
                    UPDATE_VERSION = 0.1.1\n";
        let info = UpdateInfo::parse(text).expect("parses");
        assert_eq!(info.channel, UpdateChannel::Release);
    }

    #[test]
    fn update_info_accepts_the_spec_sheets_typo_for_the_target_version() {
        // The hand-written sheet shows a second CURR_VERSION under
        // UPGRADE INFO — parse it as the target version.
        let text = "# UPDATE INFO\n\
                    CURR_VERSION_ID = 1\n\
                    CURR_VERSION = 0.1.0\n\
                    INSTALLED_DATE = 23/12/2026\n\
                    \n\
                    # UPGRADE INFO\n\
                    UPDATE_VERSION_ID = 2\n\
                    CURR_VERSION = 0.2.0\n";
        let info = UpdateInfo::parse(text).expect("parses");
        assert_eq!(info.update_version, "0.2.0");
        assert_eq!(info.curr_version, "0.1.0");
    }

    #[test]
    fn update_info_missing_fields_do_not_parse() {
        assert!(UpdateInfo::parse("").is_none());
        assert!(UpdateInfo::parse("# UPDATE INFO\nCURR_VERSION_ID = 1\n").is_none());
    }

    // ─── move_into_place — the cross-device swap primitive ───────────────

    #[test]
    fn move_into_place_moves_the_file_and_leaves_no_source() {
        let dir = std::env::temp_dir().join(format!("folamc-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("from.appimage");
        let to = dir.join("to.appimage");
        std::fs::write(&from, b"the new launcher").unwrap();

        move_into_place(&from, &to).expect("the same-filesystem move succeeds");

        assert!(to.is_file(), "the destination exists");
        assert!(!from.exists(), "the source is gone after the move");
        assert_eq!(std::fs::read(&to).unwrap(), b"the new launcher");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_into_place_overwrites_what_already_sits_at_the_destination() {
        // The updater deletes the old binary first, but the move must
        // also survive a leftover destination (a stale swap target).
        let dir = std::env::temp_dir().join(format!("folamc-move-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("from.appimage");
        let to = dir.join("to.appimage");
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();

        move_into_place(&from, &to).expect("the move over the old file succeeds");

        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── The artifact download survives a stalled connection ───────────────
    //
    // The installer wizard's payload is ~72 MiB; the old 22 s total
    // request timeout killed it on any slower link ("operation timed
    // out"). A local two-connection server proves the fix: connection 1
    // serves 400 of the declared 1000 bytes and hangs up, connection 2
    // must arrive with `Range: bytes=400-` and serve the rest — the same
    // `stream_attempt` `download_update` loops over.
    #[test]
    fn artifact_download_resumes_after_a_stall() {
        use std::io::Write;
        use std::net::{Shutdown, TcpListener, TcpStream};
        use std::time::{Duration, Instant};

        fn read_request(socket: &mut TcpStream) -> String {
            use std::io::Read;
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                let read = socket.read(&mut buffer).expect("read the request");
                assert!(read > 0, "the request ended before its headers");
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            String::from_utf8_lossy(&request).to_lowercase()
        }

        fn accept_with_deadline(listener: &TcpListener) -> TcpStream {
            listener
                .set_nonblocking(true)
                .expect("nonblocking listener");
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match listener.accept() {
                    Ok((socket, _)) => {
                        socket.set_nonblocking(false).expect("blocking socket");
                        return socket;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "the client never connected for the resume"
                        );
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(error) => panic!("accept failed: {error}"),
                }
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the mock server");
        let addr = listener.local_addr().expect("the mock server's address");
        let server = std::thread::spawn(move || {
            // Connection 1: headers + 400 bytes, then hang up mid-body.
            let mut socket = accept_with_deadline(&listener);
            assert!(
                read_request(&mut socket).starts_with("get "),
                "the client sends a GET"
            );
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n")
                .expect("write the headers");
            socket
                .write_all(&[b'a'; 400])
                .expect("write the first 400 bytes");
            // A graceful half-close: the client sees the 400 bytes and
            // EOF, then the missing 600 surface as the body error.
            socket.shutdown(Shutdown::Both).ok();
            drop(socket);

            // Connection 2: the retry must resume from byte 400.
            let mut socket = accept_with_deadline(&listener);
            let request = read_request(&mut socket);
            assert!(
                request.contains("range: bytes=400-"),
                "the retry carries a Range header: {request}"
            );
            socket
                .write_all(
                    b"HTTP/1.1 206 Partial Content\r\nContent-Length: 600\r\nConnection: close\r\n\r\n",
                )
                .expect("write the partial headers");
            socket
                .write_all(&[b'b'; 600])
                .expect("write the remaining 600 bytes");
        });

        let client = artifact_client().expect("the artifact client builds");
        let dir = std::env::temp_dir().join(format!("folamc-resume-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the scratch folder");
        let dest = dir.join("payload.bin");
        let url = format!("http://{addr}/payload.bin");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the test runtime");

        // Attempt 1: the stall — 400 bytes land, the stream dies.
        let mut done = 0u64;
        let mut total = 0u64;
        let first = rt.block_on(stream_attempt(
            &client,
            &url,
            &dest,
            &mut done,
            &mut total,
            &|_, _| {},
        ));
        assert!(first.is_err(), "the stalled attempt fails: {first:?}");
        assert_eq!(done, 400, "the bytes that landed stay counted");
        assert_eq!(total, 1000, "the declared length survives the stall");
        assert_eq!(
            std::fs::metadata(&dest).expect("the partial file").len(),
            400
        );

        // Attempt 2: the resume — 206 + the remaining bytes.
        rt.block_on(stream_attempt(
            &client,
            &url,
            &dest,
            &mut done,
            &mut total,
            &|_, _| {},
        ))
        .expect("the resumed attempt completes");
        assert_eq!(done, 1000);
        assert_eq!(total, 1000);
        let body = std::fs::read(&dest).expect("the completed file");
        assert_eq!(body.len(), 1000);
        assert!(body[..400].iter().all(|&byte| byte == b'a'));
        assert!(body[400..].iter().all(|&byte| byte == b'b'));

        let _ = std::fs::remove_dir_all(&dir);
        server.join().expect("the mock server finished");
    }
}
