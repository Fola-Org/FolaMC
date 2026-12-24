//! The FolaAssets updater — the Settings ▸ Update menu's engine.
//!
//! The new assets system is TWO files inside the `Binary/` folder
//! (<https://github.com/Fola-Org/FolaAssets>):
//!
//! - **`index.json` maps only the versions.** Under `launcher > folamc` sit
//!   two channel blocks — `release` and `beta` — and inside each, numbered
//!   track keys (`1`, `2`, `3`…) whose leaves are `VERSION_STR` (the
//!   version users see) and `DATE_ADDED` (the display date). The track
//!   number is the ONLY comparison input: a higher track than the build's
//!   `VERID` (src/version.rs) means an update exists; `VERSION_STR` is
//!   never an ordering input. The launcher's "Get Beta Release" switch
//!   (and the installer wizard's Release/Beta target) picks the channel.
//! - **`Config.json` maps everything else**: one key per platform target
//!   (`windows_universal`, `windows_arm`, `linux_universal`, `linux_arm`,
//!   `mac_aarch64`, `Android_ARMv7`, `Android_ARM`) whose value is that
//!   platform's artifact template, `Binary/<OS>/<VERSIONID>/folamc.zip`
//!   (`.dmg` on macOS ARM, `.apk` on Android). `<VERSIONID>` is
//!   substituted with the release's track number at resolve time — ONE
//!   artifact per platform serves both fresh installs and in-place
//!   updates.
//!
//! ```text
//! index.json                        Config.json
//! launcher{                         launcher{
//!     folamc{                           folamc{
//!         release{                         config{
//!             1{                               windows_universal{
//!                 VERSION_STR=0.1.0            Binary/WINDOWS_UNIVERSAL/<VERSIONID>/folamc.zip
//!                 DATE_ADDED=24/12/2026     }
//!             }                               windows_arm{
//!         }                                     Binary/WINDOWS_ARM/<VERSIONID>/folamc.zip
//!         beta{                               }
//!             2{                               …
//!                 VERSION_STR=0.1.1            Android_ARM{
//!                 DATE_ADDED=25/12/2026            Binary/ANDROID_ARM/<VERSIONID>/folamc.apk
//!             }                               }
//!         }                               }
//!     }                               }
//! }                             }
//! ```
//!
//! Both files are authored by hand and are NOT strict JSON (bare keys,
//! `KEY=VALUE` leaves, brace blocks), so [`parse_index`] and
//! [`parse_config`] read them with a small brace-stack parser instead of
//! serde_json. The OLD single-file shape (track keys
//! directly under `folamc`, inline artifact leaves) still parses — it lands
//! in the Release channel and its inline artifacts act as the fallback
//! when `Config.json` publishes no template for this platform.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};

use futures_util::StreamExt;

/// The index file the Update menu polls (the repo's default branch) —
/// **inside `Binary/`**, per the new system.
pub const ASSETS_INDEX_URL: &str =
    "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/Binary/index.json";

/// The platform-artifact map (the `Binary/` folder's `config.json`) — the
/// new system's "maps everything" half.
///
/// The URL spells the file exactly as the repo has it: raw.githubusercontent
/// is CASE-SENSITIVE, so asking for `Config.json` against a repo file named
/// `config.json` is a 404 — which is how the installer wizard and the
/// Settings ▸ Update menu lost the whole platform map (every install/update
/// resolved no artifact). [`ASSETS_CONFIG_URL_ALT`] is the capital-C
/// spelling, kept as the fallback in case the repo file is ever renamed the
/// other way.
pub const ASSETS_CONFIG_URL: &str =
    "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/Binary/config.json";

/// The same request against the `Config.json` spelling — the fallback
/// [`fetch_config`] tries when the lowercase name 404s.
pub const ASSETS_CONFIG_URL_ALT: &str =
    "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/Binary/Config.json";

/// The repo base the artifact paths are relative to.
pub const ASSETS_BASE_URL: &str = "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/";

/// The last commit touching the index — the "release date" the menu shows
/// (the index format carries no dates of its own).
const ASSETS_COMMIT_DATE_URL: &str =
    "https://api.github.com/repos/Fola-Org/FolaAssets/commits?path=Binary/index.json&per_page=1";

/// Which channel of the assets index a caller reads.
///
/// `index.json` publishes the tracks under two blocks — `release` (the
/// stable line) and `beta` (preview builds ahead of it). The launcher's
/// "Get Beta Release" switch and the installer wizard's target selector
/// pick the channel; the track numbers inside are compared against the
/// build's `VERID` exactly the same way either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateChannel {
    /// The `release` block.
    #[default]
    Release,
    /// The `beta` block.
    Beta,
}

impl UpdateChannel {
    /// The block key in `index.json` (`release` / `beta`).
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

    /// The block key lookup: `None` when `name` names neither channel
    /// (a track key or anything else).
    pub fn from_block_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("release") {
            Some(Self::Release)
        } else if name.eq_ignore_ascii_case("beta") {
            Some(Self::Beta)
        } else {
            None
        }
    }

    /// From a channel name anywhere (update.info's `CHANNEL` leaf) —
    /// anything unknown reads as [`UpdateChannel::Release`].
    pub fn parse(name: &str) -> Self {
        Self::from_block_name(name).unwrap_or_default()
    }
}

/// One published release of a channel.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateRelease {
    /// The release's track number — the numeric key it lives under in
    /// the index (`launcher > folamc > {release|beta} > <track>`). This is
    /// the ONLY thing compared against the build's `VERID` when deciding
    /// outdated vs latest, and the only thing substituted into
    /// `Config.json`'s `<VERSIONID>`.
    pub verid: u64,
    /// The release's display label — its `VERSION_STR` leaf (or the key
    /// itself for legacy version-string keys). Never used for ordering.
    pub version: String,
    /// The release's `DATE_ADDED` leaf, verbatim (`24/12/2026` — the
    /// index's own date format, display only). `None` when the index
    /// carries no date; callers fall back to the assets repo's commit
    /// timestamps.
    pub date_added: Option<String>,
    /// The legacy inline artifacts of the OLD `Binary/index.json` shape
    /// (`KEY=VALUE` leaves) — the new index carries none, and the new
    /// system resolves artifacts through [`Config.json`](parse_config)
    /// instead. Kept as the [`artifact_for`] fallback so an old-shape
    /// index still installs.
    pub artifacts: Vec<(String, String)>,
}

/// The parsed index: every release the requested channel publishes, in
/// file order.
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
    /// (or an empty index) → the build is the latest there is.
    pub fn is_outdated(&self, current_verid: u64) -> bool {
        self.latest().is_some_and(|latest| latest.verid > current_verid)
    }

    pub fn find(&self, verid: u64) -> Option<&UpdateRelease> {
        self.releases.iter().find(|r| r.verid == verid)
    }
}

/// Which release block the stack currently sits in:
/// `(channel, raw track key)`. The NEW shape is
/// `launcher > folamc > {release|beta} > <track>`; the OLD shape
/// (`launcher > folamc > <track>` with inline artifacts) has no channel
/// block and lands in the Release channel.
fn release_block(stack: &[String]) -> Option<(UpdateChannel, String)> {
    if stack.len() < 3
        || !stack[0].eq_ignore_ascii_case("launcher")
        || !stack[1].eq_ignore_ascii_case("folamc")
    {
        return None;
    }
    if stack.len() >= 4 {
        if let Some(channel) = UpdateChannel::from_block_name(&stack[2]) {
            return Some((channel, stack[3].clone()));
        }
    }
    // The legacy single-channel shape.
    Some((UpdateChannel::Release, stack[2].clone()))
}

/// Parse the assets repo's hand-written index (bare keys, `KEY=VALUE`
/// leaves, brace blocks). Only the requested channel's
/// `launcher > folamc` subtree is collected; everything else is skipped.
///
/// Each release key is a numeric track (`1`, `2`, `3`…). A key that is
/// not a number is kept as a verid-0 legacy entry (its display version
/// falls back to the key text), so a hand-mistyped index still parses —
/// it simply never wins an outdated comparison against a real track.
pub fn parse_index(text: &str, channel: UpdateChannel) -> UpdateIndex {
    let mut releases: Vec<UpdateRelease> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    // The release block currently being filled: (channel + "/" + raw key,
    // position in `releases`). Valid only while the stack still names
    // that block — the key check makes stale entries self-invalidating.
    let mut open: Option<(String, usize)> = None;
    for raw in text.lines() {
        let line = raw.trim();
        // Closing braces: `}`, `} }`, or a section that opened and closed
        // on one line (`name{ }`).
        if line.starts_with('}') {
            let mut rest = line;
            while let Some(after) = rest.strip_prefix('}') {
                stack.pop();
                rest = after.trim_start();
            }
            if rest.is_empty() {
                continue;
            }
            // A line like `}` followed by more content is rare; hand it to
            // the normal handling below.
            handle_line(rest, channel, &mut stack, &mut open, &mut releases);
            continue;
        }
        handle_line(line, channel, &mut stack, &mut open, &mut releases);
    }
    UpdateIndex { releases }
}

/// One line of the index: a `name{` section opener, a `KEY=VALUE` leaf, or
/// an inline opener/closer combination.
fn handle_line(
    line: &str,
    channel: UpdateChannel,
    stack: &mut Vec<String>,
    open: &mut Option<(String, usize)>,
    releases: &mut Vec<UpdateRelease>,
) {
    // Split the line at its first brace: everything before may be one or
    // more section names (`launcher{`), everything after is the next
    // line-equivalent (rare inline content) — recurse on it.
    let (head, tail) = match line.find('{') {
        Some(i) => (&line[..i], Some(&line[i + 1..])),
        None => (line, None),
    };
    if let Some(rest) = tail {
        // Every whitespace-separated token before the brace opens a block.
        // The file uses one name per opener; tolerate `launcher folamc{`.
        for name in head.split_whitespace() {
            stack.push(name.trim_end_matches(':').to_string());
        }
        if !rest.trim().is_empty() {
            handle_line(rest, channel, stack, open, releases);
        }
        return;
    }
    // A leaf line: KEY=VALUE. Only leaves of the REQUESTED channel's
    // `launcher > folamc > …` subtree are collected.
    if let Some(eq) = line.find('=') {
        let key = line[..eq].trim().trim_end_matches(':').to_string();
        let value = line[eq + 1..].trim().to_string();
        let Some((leaf_channel, raw_key)) = release_block(stack) else {
            return;
        };
        if leaf_channel != channel || key.is_empty() || value.is_empty() {
            return;
        }
        let block_key = format!("{}/{}", leaf_channel.key(), raw_key);
        // Same block as the previous leaf → keep filling that release.
        let index = match open.as_ref() {
            Some((key, idx)) if *key == block_key => *idx,
            _ => {
                // Numeric keys are tracks; anything else (a legacy dotted
                // version key) becomes verid 0 so it never outranks a real
                // track number.
                releases.push(UpdateRelease {
                    verid: raw_key.parse::<u64>().unwrap_or(0),
                    // Display fallback for indexes without VERSION_STR:
                    // the key itself (legacy format) — VERSION_STR replaces
                    // it below.
                    version: raw_key.clone(),
                    date_added: None,
                    artifacts: Vec::new(),
                });
                let idx = releases.len() - 1;
                *open = Some((block_key, idx));
                idx
            }
        };
        let release = &mut releases[index];
        if key.eq_ignore_ascii_case("VERSION_STR") {
            // The version users see — display only, never an ordering input.
            release.version = value.clone();
        } else if key.eq_ignore_ascii_case("DATE_ADDED") {
            // The release's own date, display only (e.g. 24/12/2026) —
            // not an artifact.
            release.date_added = Some(value.clone());
        } else {
            release.artifacts.push((key.clone(), value.clone()));
        }
        return;
    }
    // A bare name with no brace on this line: the file always puts the
    // brace on the same line, so a bare token is treated as a section only
    // when a brace follows anywhere — skip otherwise (comment lines etc.).
    let name = line.trim_end_matches(':').trim();
    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        stack.push(name.to_string());
    }
}

// ─── Config.json — the "maps everything" half ────────────────────────────────

/// The parsed `Config.json`: each platform target's artifact template, in
/// file order (`(key, Binary/…/<VERSIONID>/folamc.zip)`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtifactsConfig {
    pub platforms: Vec<(String, String)>,
}

impl ArtifactsConfig {
    /// One platform's template, matched case-insensitively (the file
    /// mixes `windows_universal` with `Android_ARM`).
    pub fn template(&self, platform_key: &str) -> Option<&str> {
        self.platforms
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(platform_key))
            .map(|(_, template)| template.as_str())
    }
}

/// Parse the assets repo's hand-written `Config.json` (bare keys, brace
/// blocks, bare value leaves). Only the
/// `launcher > folamc > config > <platform>` blocks are collected; a
/// platform's single bare-value line (no `=`) is its artifact template.
///
/// The text is first normalized so every brace sits on its own line —
/// that makes inline blocks (`windows_universal{ Binary/… }`) and the
/// file's one-per-line layout parse identically.
pub fn parse_config(text: &str) -> ArtifactsConfig {
    let mut platforms: Vec<(String, String)> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    for line in text.replace('{', "\n{\n").replace('}', "\n}\n").lines() {
        let line = line.trim();
        if line.is_empty() || line == "{" {
            continue;
        }
        if line == "}" {
            stack.pop();
            continue;
        }
        // A section NAME is one bare word; a VALUE (the artifact
        // template) always carries `/` or `<` — the two never collide.
        let is_name = line.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
        if is_name {
            stack.push(line.to_string());
            continue;
        }
        // A value line: the artifact template of the platform block the
        // stack sits in (`launcher > folamc > config > <platform>`).
        let in_config = stack.len() >= 4
            && stack[0].eq_ignore_ascii_case("launcher")
            && stack[1].eq_ignore_ascii_case("folamc")
            && stack[2].eq_ignore_ascii_case("config");
        if !in_config {
            continue;
        }
        let platform = stack[3].clone();
        let template = line.trim_matches('"').trim_start_matches('/');
        if template.is_empty() {
            continue;
        }
        // The file publishes one template per platform key; keep the first.
        if !platforms.iter().any(|(key, _)| key.eq_ignore_ascii_case(&platform)) {
            platforms.push((platform, template.to_string()));
        }
    }
    ArtifactsConfig { platforms }
}

/// The platform target key this build resolves artifacts with — one of
/// `Config.json`'s `launcher > folamc > config` keys.
///
/// The build's own flavor tag wins: `FOLAMC_ARCH_TAG` (`universal` /
/// `arm64`) is exported per CI leg by the build scripts, so a universal
/// build knows it installs `windows_universal` / `linux_universal` and
/// an arm64 build the `_arm` artifacts. The retired pre-universal tags
/// (`amd64` / `intel64`) read as universal — the universal artifact IS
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
            // into the one universal artifact.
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

/// The `Binary/` subfolder a config key's artifacts publish into — the
/// real, case-sensitive folder name (`windows_universal` →
/// `WINDOWS_UNIVERSAL`). The installer's commit-date fallback needs this
/// because the GitHub API path matches case-sensitively while the config
/// keys match case-insensitively. An unknown key falls back to the
/// universal folder: the query then simply misses, which is fine — the
/// date is best-effort decoration.
pub fn binary_folder_for(platform_key: &str) -> &'static str {
    match platform_key.to_ascii_lowercase().as_str() {
        "windows_universal" => "WINDOWS_UNIVERSAL",
        "windows_arm" => "WINDOWS_ARM",
        "linux_universal" => "LINUX_UNIVERSAL",
        "linux_arm" => "LINUX_ARM",
        "mac_aarch64" => "MAC_ARM",
        "android_armv7" => "ANDROIDv7",
        "android_arm" => "ANDROID_ARM",
        _ => "WINDOWS_UNIVERSAL",
    }
}

/// The legacy inline artifact keys of the OLD `Binary/index.json` shape
/// for this platform, best first — the [`artifact_for`] fallback.
fn legacy_platform_keys() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["WINDOWS_UPDATE", "WINDOWS"]
    } else if cfg!(target_os = "macos") {
        &["MACOS_UPDATE", "MACOS"]
    } else if cfg!(target_os = "android") {
        &["ANDROID"]
    } else {
        &["LINUX_UPDATE", "LINUX"]
    }
}

/// Resolve `release`'s artifact for THIS platform: the `Config.json`
/// template with `<VERSIONID>` substituted by the release's track number;
/// the legacy inline `{OS}`/`{OS}_UPDATE` leaves are the fallback for
/// old-shape indexes. `None` when neither side publishes one.
pub fn artifact_for(config: &ArtifactsConfig, release: &UpdateRelease) -> Option<String> {
    if let Some(template) = config.template(platform_config_key()) {
        let path = template.replace("<VERSIONID>", &release.verid.to_string());
        if !path.is_empty() {
            return Some(path);
        }
    }
    let legacy_keys = legacy_platform_keys();
    release
        .artifacts
        .iter()
        .find(|(key, _)| legacy_keys.iter().any(|k| key.eq_ignore_ascii_case(k)))
        .map(|(_, value)| value.trim_start_matches('/').to_string())
}

/// Fetch and parse the assets index over HTTPS.
pub async fn fetch_index(channel: UpdateChannel) -> Result<UpdateIndex> {
    let client = crate::java::catalog::http_client()?;
    let text = client
        .get(ASSETS_INDEX_URL)
        .send()
        .await
        .context("requesting the FolaAssets index")?
        .error_for_status()
        .context("the FolaAssets index request failed")?
        .text()
        .await
        .context("reading the FolaAssets index")?;
    Ok(parse_index(&text, channel))
}

/// Fetch and parse the assets `config.json` over HTTPS. The repo's file is
/// all-lowercase `config.json`; the capital-C `Config.json` spelling is tried
/// second so a renamed file still loads. Both spellings 404 → the error is
/// the LAST failure (the lowercase one is logged first when it fails).
pub async fn fetch_config() -> Result<ArtifactsConfig> {
    let client = crate::java::catalog::http_client()?;
    let mut last_err: Option<anyhow::Error> = None;
    for url in [ASSETS_CONFIG_URL, ASSETS_CONFIG_URL_ALT] {
        // Send → status → body, each fallible; a failure falls through to
        // the next candidate spelling (a 404 on `config.json` is normally
        // terminal — the repo file is lowercase — but the alt is tried
        // rather than assuming the repo's naming).
        let outcome = async {
            let response = client
                .get(url)
                .send()
                .await
                .context("requesting the FolaAssets config")?
                .error_for_status()
                .context("the FolaAssets config request failed")?;
            response
                .text()
                .await
                .context("reading the FolaAssets config")
        }
        .await;
        match outcome {
            Ok(text) => return Ok(parse_config(&text)),
            Err(e) => {
                tracing::warn!("the FolaAssets config fetch failed at {url}: {e:#}");
                last_err = Some(e);
            }
        }
    }
    Err(last_err
        .unwrap_or_else(|| anyhow!("the FolaAssets config could not be fetched")))
}

/// The "release date" the Update menu shows: the assets repo's last commit
/// touching `Binary/index.json`, as the GitHub API reports it (ISO 8601).
/// `None` when the API is unreachable or rate-limited — the menu just
/// leaves the line out.
pub async fn fetch_release_date() -> Option<String> {
    let client = crate::java::catalog::http_client().ok()?;
    let value: serde_json::Value = client
        .get(ASSETS_COMMIT_DATE_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let date = value
        .get(0)?
        .get("commit")?
        .get("committer")?
        .get("date")?
        .as_str()?
        .to_string();
    Some(date)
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

/// Blocking wrapper of [`fetch_index`] for GPUI's background executor —
/// the channel to read (`Release` or `Beta`) decides which block of
/// `Binary/index.json` is collected.
pub fn fetch_index_blocking(channel: UpdateChannel) -> Result<UpdateIndex> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the FolaAssets index runtime")?;
    rt.block_on(fetch_index(channel))
}

/// Blocking wrapper of [`fetch_config`] for GPUI's background executor.
pub fn fetch_config_blocking() -> Result<ArtifactsConfig> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the FolaAssets config runtime")?;
    rt.block_on(fetch_config())
}

/// Blocking wrapper of [`fetch_release_date`] for GPUI's background
/// executor. `None` when even the runtime could not be built (the menu then
/// just leaves the line out, same as an unreachable API).
pub fn fetch_release_date_blocking() -> Option<String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(fetch_release_date())
}

/// Blocking wrapper of [`download_update`] for GPUI's background executor.
pub fn download_update_blocking(
    rel_path: &str,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the update download runtime")?;
    rt.block_on(download_update(rel_path, progress))
}

/// `.../launcher/update` — where downloaded update artifacts land.
pub fn update_dir() -> Result<PathBuf> {
    let dir = crate::config::launcher_root()?.join("update");
    std::fs::create_dir_all(&dir).context("creating the update folder")?;
    Ok(dir)
}

/// Download the repo-relative artifact path into the update folder and
/// return the local file. `progress(done, total)` fires per chunk; `total`
/// is 0 when the server sends no length.
pub async fn download_update(
    rel_path: &str,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf> {
    let url = format!("{ASSETS_BASE_URL}{}", rel_path.trim_start_matches('/'));
    let client = crate::java::catalog::http_client()?;
    let response = client
        .get(&url)
        .send()
        .await
        .context("requesting the update artifact")?
        .error_for_status()
        .context("the update artifact request failed")?;
    let total = response.content_length().unwrap_or(0);
    let file_name = rel_path
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("folamc-update");
    let dest = update_dir()?.join(file_name);
    let mut file = std::fs::File::create(&dest).context("creating the update file")?;
    let mut stream = response.bytes_stream();
    let mut done: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("reading the update artifact stream")?;
        std::io::Write::write_all(&mut file, &chunk).context("writing the update file")?;
        done += chunk.len() as u64;
        progress(done, total);
    }
    std::io::Write::flush(&mut file).context("flushing the update file")?;
    Ok(dest)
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
        "This platform has no in-app updater — download the installer from the FolaAssets page."
    ))
}

// ─── update.info — the hand-off file between the launcher and the updater ──
//
// When the user accepts an update, the launcher writes this plain-text file
// next to the updater binary and starts it; the updater reads the current
// and target identities, fetches the target release from the index (the
// channel block named by CHANNEL — release by default) and the artifact
// from Config.json, and replaces the install:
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
    /// The running build's verid (`src/version.rs`'s `VERID`).
    pub curr_version_id: u64,
    /// The running build's display version.
    pub curr_version: String,
    /// When this install first started (the settings' `installed_date`).
    pub installed_date: String,
    /// The target release's verid (the index's numeric key).
    pub update_version_id: u64,
    /// The target release's display version (its `VERSION_STR`).
    pub update_version: String,
    /// Which channel block of `index.json` the target lives in —
    /// `UpdateChannel::key()` ("release" / "beta"). Older files carry no
    /// CHANNEL leaf and read as release.
    pub channel: UpdateChannel,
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
        )
    }

    /// Parse the documented shape (comments `# …`, blank lines and
    /// `KEY = VALUE` leaves). `UPDATE_VERSION` is preferred under the
    /// UPGRADE header, but a second `CURR_VERSION` there is accepted too
    /// (the hand-written spec sheet names it that way). `CHANNEL` names
    /// the target's index block; missing files read as release.
    pub fn parse(text: &str) -> Option<Self> {
        let mut curr_id: Option<u64> = None;
        let mut curr_version: Option<String> = None;
        let mut installed: Option<String> = None;
        let mut update_id: Option<u64> = None;
        let mut update_version: Option<String> = None;
        let mut channel = UpdateChannel::Release;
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
                // Which channel block the target release lives in.
                ("UPGRADE INFO", "CHANNEL") => channel = UpdateChannel::parse(&value),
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
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    // ─── Live: the real FolaAssets root files ─────────────────────────────
    //
    // cargo test -p launcher-core --lib -- --ignored live --nocapture
    //
    // Fetches the repo's ACTUAL index.json + config.json over HTTPS and
    // runs the whole resolve chain the installer wizard and the Settings >
    // Update menu use — the contract between FolaMC and FolaAssets, checked
    // against the real files instead of a fixture.
    #[test]
    #[ignore = "network: parses the live FolaAssets index.json + config.json"]
    fn live_folaassets_index_and_config_parse() {
        let index = fetch_index_blocking(UpdateChannel::Release)
            .expect("the live release channel parses");
        assert!(
            !index.releases.is_empty(),
            "the release channel publishes at least one track"
        );
        let track_1 = index
            .find(1)
            .expect("release track 1 is published");
        assert_eq!(track_1.verid, 1);
        assert!(
            !track_1.version.is_empty(),
            "the track carries its VERSION_STR: {track_1:?}"
        );
        assert!(
            track_1.date_added.is_some(),
            "the release carries its DATE_ADDED: {track_1:?}"
        );

        let beta = fetch_index_blocking(UpdateChannel::Beta)
            .expect("the live beta channel parses");
        assert!(
            !beta.releases.is_empty(),
            "the beta channel publishes at least one track"
        );

        let config = fetch_config_blocking().expect("the live config.json parses");
        let key = platform_config_key();
        assert!(
            config.template(key).is_some(),
            "the config maps this platform ({key}): {:?}",
            config.platforms
        );
        let artifact = artifact_for(&config, track_1)
            .expect("the newest release resolves an artifact for this platform");
        assert!(
            artifact.contains("Binary/") && artifact.contains("<VERSIONID>") || artifact.contains("/1/"),
            "the artifact template substitutes or templates the track: {artifact}"
        );
        println!(
            "live FolaAssets: release {}/{:?} -> artifact {artifact}",
            track_1.version,
            track_1.date_added
        );
    }


    /// The NEW two-channel root index (versions only — artifacts live in
    /// Config.json).
    const SAMPLE: &str = r#"
{
    launcher{
        folamc{
            release{
                1{
                    VERSION_STR=0.1.0
                    DATE_ADDED=24/12/2026
                }
                2{
                    VERSION_STR=0.1.1
                    DATE_ADDED=25/12/2026
                }
            }
            beta{
                3{
                    VERSION_STR=0.2.0-beta.1
                    DATE_ADDED=25/12/2026
                }
            }
        }
    }
}
"#;

    /// The OLD single-file Binary/index.json shape (tracks directly under
    /// folamc, inline artifacts) — still parses, into the Release channel.
    const LEGACY: &str = r#"
{
    launcher{
        folamc{
            1{
                VERSION_STR=0.1.0
                DATE_ADDED=23/12/2026
                ANDROID=Binary/APKS/1/folamc.apk
                WINDOWS_UPDATE=Binary/WINDOWS/1/Update/folamc.zip
                WINDOWS=Binary/WINDOWS/1/folamc.zip
                LINUX_UPDATE=Binary/LINUX/1/Update/folamc.zip
                LINUX=Binary/LINUX/1/folamc.zip
                MACOS_UPDATE=Binary/MACOS/1/Update/folamc.dmg
                MACOS=Binary/MACOS/1/folamc.dmg
            }
        }
    }
}
"#;

    #[test]
    fn parses_the_release_channel_of_the_new_index() {
        let index = parse_index(SAMPLE, UpdateChannel::Release);
        assert_eq!(index.releases.len(), 2);
        assert_eq!(index.releases[0].verid, 1);
        assert_eq!(index.releases[0].version, "0.1.0");
        // The release's own DATE_ADDED leaf, verbatim — and it is not an
        // artifact.
        assert_eq!(
            index.releases[0].date_added.as_deref(),
            Some("24/12/2026")
        );
        assert_eq!(index.releases[1].date_added.as_deref(), Some("25/12/2026"));
        // The new index maps ONLY versions: no inline artifacts.
        assert!(index.releases[0].artifacts.is_empty());
        let latest = index.latest().unwrap();
        assert_eq!(latest.verid, 2);
        // The display version comes from VERSION_STR, never the key.
        assert_eq!(latest.version, "0.1.1");
    }

    #[test]
    fn parses_the_beta_channel_of_the_new_index() {
        let index = parse_index(SAMPLE, UpdateChannel::Beta);
        assert_eq!(index.releases.len(), 1);
        let latest = index.latest().unwrap();
        assert_eq!(latest.verid, 3);
        assert_eq!(latest.version, "0.2.0-beta.1");
        // The release channel's tracks never leak into the beta channel
        // (and vice versa: the beta track 3 does not make the release
        // channel outdated).
        let release = parse_index(SAMPLE, UpdateChannel::Release);
        assert!(!release.is_outdated(2));
        assert!(index.is_outdated(2));
    }

    #[test]
    fn the_old_single_file_shape_lands_in_the_release_channel() {
        let index = parse_index(LEGACY, UpdateChannel::Release);
        assert_eq!(index.releases.len(), 1);
        let release = &index.releases[0];
        assert_eq!(release.verid, 1);
        assert_eq!(release.version, "0.1.0");
        // The inline leaves stay as the legacy artifact fallback.
        assert_eq!(release.artifacts.len(), 7);
        assert!(artifact_for(&ArtifactsConfig::default(), release).is_some());
        // The old shape has no beta block — the beta channel is empty.
        assert!(parse_index(LEGACY, UpdateChannel::Beta)
            .releases
            .is_empty());
    }

    #[test]
    fn outdated_is_verid_comparison_not_version_strings() {
        let index = parse_index(SAMPLE, UpdateChannel::Release);
        // Release tops out at track 2: only a build on track 1 is outdated.
        assert!(index.is_outdated(1));
        // Equal verid → latest (even though the display strings differ).
        assert!(!index.is_outdated(2));
        // A build newer than the channel → latest.
        assert!(!index.is_outdated(3));
        // An empty channel publishes nothing → nothing to be outdated by.
        assert!(!UpdateIndex::default().is_outdated(1));
    }

    #[test]
    fn latest_is_highest_verid_regardless_of_file_order() {
        let shuffled = r#"
            launcher{
                folamc{
                    release{
                        7{
                            VERSION_STR=0.1.0
                        }
                        3{
                            VERSION_STR=9.9.9
                        }
                    }
                }
            }
        "#;
        let index = parse_index(shuffled, UpdateChannel::Release);
        let latest = index.latest().unwrap();
        assert_eq!(latest.verid, 7);
        assert_eq!(latest.version, "0.1.0");
        assert_eq!(index.find(3).unwrap().version, "9.9.9");
    }

    #[test]
    fn legacy_version_keys_still_parse_as_verid_zero() {
        let legacy = r#"
            launcher{
                folamc{
                    0.1.0{
                        LINUX_UPDATE=Binary/LINUX/0.1.0/Update/folamc.zip
                    }
                }
            }
        "#;
        let index = parse_index(legacy, UpdateChannel::Release);
        let release = index.latest().unwrap();
        assert_eq!(release.verid, 0);
        assert_eq!(release.version, "0.1.0");
        // A real verid build always outranks the legacy entry, and a
        // verid-0 build against a verid-0 index is equal, not outdated.
        assert!(!index.is_outdated(1));
        assert!(!index.is_outdated(0));
    }

    #[test]
    fn garbage_input_yields_no_releases() {
        assert!(parse_index("", UpdateChannel::Release).releases.is_empty());
        assert!(parse_index("not an index at all", UpdateChannel::Beta)
            .releases
            .is_empty());
    }

    #[test]
    fn parses_the_config_platform_map() {
        let config = parse_config(
            r#"
{
    launcher{
        folamc{
            config{
                windows_universal{
                        Binary/WINDOWS_UNIVERSAL/<VERSIONID>/folamc.zip
                }
                windows_arm{
                        Binary/WINDOWS_ARM/<VERSIONID>/folamc.zip
                }
                linux_universal{
                        Binary/LINUX_UNIVERSAL/<VERSIONID>/folamc.zip
                }
                linux_arm{
                        Binary/LINUX_ARM/<VERSIONID>/folamc.zip
                }
                mac_aarch64{
                        Binary/MAC_ARM/<VERSIONID>/folamc.dmg
                }
                Android_ARMv7{
                        Binary/ANDROIDv7/<VERSIONID>/folamc.apk
                }
                Android_ARM{
                        Binary/ANDROID_ARM/<VERSIONID>/folamc.apk
                }
            }
        }
    }
}
            "#,
        );
        assert_eq!(config.platforms.len(), 7);
        // The keys match case-insensitively (the file mixes cases).
        assert_eq!(
            config.template("android_arm"),
            Some("Binary/ANDROID_ARM/<VERSIONID>/folamc.apk")
        );
        assert_eq!(config.template("MAC_AARCH64").unwrap().ends_with(".dmg"), true);
        assert_eq!(
            config.template("WINDOWS_UNIVERSAL"),
            Some("Binary/WINDOWS_UNIVERSAL/<VERSIONID>/folamc.zip")
        );
        assert!(config.template("windows_phone").is_none());
    }

    #[test]
    fn artifact_resolution_substitutes_the_track_number() {
        // The platform key is whatever THIS build resolves with — the
        // test seeds the template for the runtime key, not a hardcoded OS.
        let key = platform_config_key();
        let config_text = format!(
            "launcher{{\n folamc{{\n  config{{\n   {key}{{\n    \
             Binary/LINUX_UNIVERSAL/<VERSIONID>/folamc.zip\n   }}\n  }}\n }}\n}}\n"
        );
        let config = parse_config(&config_text);
        let release = UpdateRelease {
            verid: 4,
            version: "0.4.0".into(),
            date_added: None,
            artifacts: Vec::new(),
        };
        // <VERSIONID> is the release's TRACK number, not its display string.
        assert_eq!(
            artifact_for(&config, &release).as_deref(),
            Some("Binary/LINUX_UNIVERSAL/4/folamc.zip")
        );
    }

    #[test]
    fn artifact_resolution_falls_back_to_legacy_inline_leaves() {
        let config = parse_config("launcher{ folamc{ config{ } } }");
        let legacy_release = parse_index(LEGACY, UpdateChannel::Release)
            .latest()
            .unwrap()
            .clone();
        // With no Config.json template for this platform, the legacy
        // inline `{OS}_UPDATE` twin wins over the bare `{OS}`.
        let expected = if cfg!(target_os = "windows") {
            "Binary/WINDOWS/1/Update/folamc.zip"
        } else if cfg!(target_os = "macos") {
            "Binary/MACOS/1/Update/folamc.dmg"
        } else {
            "Binary/LINUX/1/Update/folamc.zip"
        };
        assert_eq!(
            artifact_for(&config, &legacy_release).as_deref(),
            Some(expected)
        );
    }

    #[test]
    fn platform_config_key_names_a_published_key_shape() {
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

    #[test]
    fn binary_folder_for_maps_every_config_key_to_its_published_folder() {
        // The commit-date fallback queries GitHub by the REAL folder name —
        // each config key must map to the folder Binary/ actually publishes.
        assert_eq!(binary_folder_for("windows_universal"), "WINDOWS_UNIVERSAL");
        assert_eq!(binary_folder_for("WINDOWS_ARM"), "WINDOWS_ARM");
        assert_eq!(binary_folder_for("linux_universal"), "LINUX_UNIVERSAL");
        assert_eq!(binary_folder_for("LINUX_ARM"), "LINUX_ARM");
        assert_eq!(binary_folder_for("mac_aarch64"), "MAC_ARM");
        assert_eq!(binary_folder_for("Android_ARMv7"), "ANDROIDv7");
        assert_eq!(binary_folder_for("Android_ARM"), "ANDROID_ARM");
    }

    #[test]
    fn update_info_round_trips_the_documented_shape() {
        let info = UpdateInfo {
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
}
