//! The FolaAssets updater — the Settings ▸ Update menu's engine.
//!
//! The launcher reads `Binary/index.json` from the assets repo
//! (<https://github.com/Fola-Org/FolaAssets>) and offers the artifact the
//! `{OS}_UPDATE` key points at. Releases live under **numeric verids**, not
//! version strings — every key under `launcher > folamc` is a track number
//! (`1`, `2`, `3`…) and the version users see is that key's `VERSION_STR`:
//!
//! ```text
//! {
//!     launcher{
//!         folamc{
//!             1{
//!                 VERSION_STR=0.1.0
//!                 DATE_ADDED=23/12/2026
//!                 ANDROID=Binary/APKS/1/folamc.apk
//!                 WINDOWS_UPDATE=Binary/WINDOWS/1/Update/folamc.zip
//!                 WINDOWS=Binary/WINDOWS/1/folamc.zip
//!                 LINUX_UPDATE=Binary/LINUX/1/Update/folamc.zip
//!                 LINUX=Binary/LINUX/1/folamc.zip
//!                 MACOS_UPDATE=Binary/MACOS/1/Update/folamc.dmg
//!                 MACOS=Binary/MACOS/1/folamc.dmg
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! Key semantics (per the assets repo README discussion):
//! - The build's own verid lives in `src/version.rs` (`VERID`). A newer
//!   verid in the index than `VERID` → the launcher is outdated; equal or
//!   lower → latest. `VERSION_STR` is only ever a display label, never a
//!   comparison input — bumping the verid is what marks a release.
//! - `_UPDATE` entries are what the launcher's Update menu downloads and
//!   installs on top of the running install.
//! - The bare OS names (`WINDOWS` / `LINUX` / `MACOS`) are installer
//!   downloads for fresh installs; the launcher never installs those.
//! - `ANDROID` (the APKS folder) is the exception: an update IS the newer
//!   APK installed over the old one, so the Android build uses it.
//!
//! The file is authored by hand and is NOT strict JSON (bare keys,
//! `KEY=VALUE` leaves), so [`parse_index`] reads it with a small
//! brace-stack parser instead of serde_json.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use futures_util::StreamExt;

/// The index file the Update menu polls (the repo's default branch).
pub const ASSETS_INDEX_URL: &str =
    "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/Binary/index.json";

/// The repo base the artifact paths are relative to.
pub const ASSETS_BASE_URL: &str = "https://raw.githubusercontent.com/Fola-Org/FolaAssets/main/";

/// The last commit touching the index — the "release date" the menu shows
/// (the index format carries no dates of its own).
const ASSETS_COMMIT_DATE_URL: &str =
    "https://api.github.com/repos/Fola-Org/FolaAssets/commits?path=Binary/index.json&per_page=1";

/// One published release and its downloadable artifacts.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateRelease {
    /// The release's track number — the numeric key it lives under in
    /// the index (`launcher > folamc > <verid>`). This is the ONLY thing
    /// compared against the build's `VERID` when deciding outdated vs
    /// latest.
    pub verid: u64,
    /// The release's display label — its `VERSION_STR` leaf (or the key
    /// itself for legacy version-string keys). Never used for ordering.
    pub version: String,
    /// The release's `DATE_ADDED` leaf, verbatim (`23/12/2026` — the
    /// index's own date format, display only). `None` when the index
    /// carries no date; callers fall back to the assets repo's commit
    /// timestamps.
    pub date_added: Option<String>,
    /// The `{OS}_UPDATE` artifact for THIS platform (the repo-relative
    /// path), or `ANDROID` on Android. `None` when the version publishes
    /// no update artifact for this OS — the menu can only tell the user to
    /// install manually then.
    pub update_artifact: Option<String>,
    /// Every `KEY=VALUE` artifact of the version, in file order.
    pub artifacts: Vec<(String, String)>,
}

/// The parsed index: every release the assets repo currently publishes,
/// in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateIndex {
    pub releases: Vec<UpdateRelease>,
}

impl UpdateIndex {
    /// The newest release — the highest verid the index publishes.
    pub fn latest(&self) -> Option<&UpdateRelease> {
        self.releases.iter().fold(None::<&UpdateRelease>, |best, release| {
            match best {
                Some(b) if b.verid >= release.verid => Some(b),
                _ => Some(release),
            }
        })
    }

    /// Whether the build identified by `current_verid` is outdated: the
    /// index publishes a HIGHER verid than the build's. Equal or lower
    /// (or an empty index) → the build is the latest there is.
    pub fn is_outdated(&self, current_verid: u64) -> bool {
        self.latest().is_some_and(|latest| latest.verid > current_verid)
    }

    pub fn find(&self, verid: u64) -> Option<&UpdateRelease> {
        self.releases.iter().find(|r| r.verid == verid)
    }
}

/// The `{OS}_UPDATE` key for the platform this build targets (`ANDROID` is
/// the APKS exception: updating means installing the newer APK on top).
pub fn platform_update_key() -> &'static str {
    if cfg!(target_os = "windows") {
        "WINDOWS_UPDATE"
    } else if cfg!(target_os = "macos") {
        "MACOS_UPDATE"
    } else if cfg!(target_os = "android") {
        "ANDROID"
    } else {
        "LINUX_UPDATE"
    }
}

/// Parse the assets repo's hand-written index (bare keys, `KEY=VALUE`
/// leaves, brace blocks). Only the `launcher > folamc > <verid>` subtree
/// is collected; anything else is skipped.
///
/// Each release key is a numeric verid (`1`, `2`, `3`…). A key that is
/// not a number is kept as a verid-0 legacy entry (its display version
/// falls back to the key text), so an old index still parses — it simply
/// never wins an outdated comparison against a real verid.
pub fn parse_index(text: &str) -> UpdateIndex {
    let mut releases: Vec<UpdateRelease> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    // The release block currently being filled: (raw index key, position
    // in `releases`). Valid only while `stack[2]` still names that key —
    // the key check makes stale entries self-invalidating.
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
            let line = rest;
            handle_line(line, &mut stack, &mut open, &mut releases);
            continue;
        }
        handle_line(line, &mut stack, &mut open, &mut releases);
    }
    UpdateIndex { releases }
}

/// One line of the index: a `name{` section opener, a `KEY=VALUE` leaf, or
/// an inline opener/closer combination.
fn handle_line(
    line: &str,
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
            handle_line(rest, stack, open, releases);
        }
        return;
    }
    // A leaf line: KEY=VALUE. Only artifacts under launcher>folamc>release.
    if let Some(eq) = line.find('=') {
        let key = line[..eq].trim().trim_end_matches(':').to_string();
        let value = line[eq + 1..].trim().to_string();
        let in_tree = stack.len() >= 3
            && stack[0].eq_ignore_ascii_case("launcher")
            && stack[1].eq_ignore_ascii_case("folamc");
        if !in_tree || key.is_empty() || value.is_empty() {
            return;
        }
        let raw_key = stack[2].clone();
        // Same block as the previous leaf → keep filling that release.
        let index = match open.as_ref() {
            Some((key, idx)) if *key == raw_key => *idx,
            _ => {
                // Numeric keys are verids; anything else (a legacy dotted
                // version key) becomes verid 0 so it never outranks a real
                // track number.
                releases.push(UpdateRelease {
                    verid: raw_key.parse::<u64>().unwrap_or(0),
                    // Display fallback for indexes without VERSION_STR:
                    // the key itself (legacy format) — VERSION_STR replaces
                    // it below.
                    version: raw_key.clone(),
                    date_added: None,
                    update_artifact: None,
                    artifacts: Vec::new(),
                });
                let idx = releases.len() - 1;
                *open = Some((raw_key, idx));
                idx
            }
        };
        let release = &mut releases[index];
        if key.eq_ignore_ascii_case("VERSION_STR") {
            // The version users see — display only, never an ordering input.
            release.version = value.clone();
        } else if key.eq_ignore_ascii_case("DATE_ADDED") {
            // The release's own date, display only (e.g. 23/12/2026) —
            // not an artifact.
            release.date_added = Some(value.clone());
        } else {
            release.artifacts.push((key.clone(), value.clone()));
        }
        let update_key = platform_update_key();
        if key.eq_ignore_ascii_case(update_key) {
            release.update_artifact = Some(value);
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

/// Fetch and parse the assets index over HTTPS.
pub async fn fetch_index() -> Result<UpdateIndex> {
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
    Ok(parse_index(&text))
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

/// Blocking wrapper of [`fetch_index`] for GPUI's background executor.
pub fn fetch_index_blocking() -> Result<UpdateIndex> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the FolaAssets index runtime")?;
    rt.block_on(fetch_index())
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
// and target identities, fetches the target release's `{OS}_UPDATE`
// artifact from the index, and replaces the install:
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
             UPDATE_VERSION = {}\n",
            self.curr_version_id,
            self.curr_version,
            self.installed_date,
            self.update_version_id,
            self.update_version,
        )
    }

    /// Parse the documented shape (comments `# …`, blank lines and
    /// `KEY = VALUE` leaves). `UPDATE_VERSION` is preferred under the
    /// UPGRADE header, but a second `CURR_VERSION` there is accepted too
    /// (the hand-written spec sheet names it that way).
    pub fn parse(text: &str) -> Option<Self> {
        let mut curr_id: Option<u64> = None;
        let mut curr_version: Option<String> = None;
        let mut installed: Option<String> = None;
        let mut update_id: Option<u64> = None;
        let mut update_version: Option<String> = None;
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
                _ => {}
            }
        }
        Some(UpdateInfo {
            curr_version_id: curr_id?,
            curr_version: curr_version?,
            installed_date: installed.unwrap_or_default(),
            update_version_id: update_id?,
            update_version: update_version?,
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

    const SAMPLE: &str = r#"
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
            2{
                VERSION_STR=0.2.0
                ANDROID=Binary/APKS/2/folamc.apk
                WINDOWS_UPDATE=Binary/WINDOWS/2/Update/folamc.zip
                WINDOWS=Binary/WINDOWS/2/folamc.zip
                LINUX_UPDATE=Binary/LINUX/2/Update/folamc.zip
                LINUX=Binary/LINUX/2/folamc.zip
                MACOS_UPDATE=Binary/MACOS/2/Update/folamc.dmg
                MACOS=Binary/MACOS/2/folamc.dmg
            }
        }
    }
}
"#;

    #[test]
    fn parses_the_documented_index_shape() {
        let index = parse_index(SAMPLE);
        assert_eq!(index.releases.len(), 2);
        assert_eq!(index.releases[0].verid, 1);
        assert_eq!(index.releases[0].version, "0.1.0");
        // The release's own DATE_ADDED leaf, verbatim — and it is not an
        // artifact.
        assert_eq!(
            index.releases[0].date_added.as_deref(),
            Some("23/12/2026")
        );
        assert_eq!(index.releases[1].date_added, None);
        assert_eq!(index.releases[0].artifacts.len(), 7);
        let latest = index.latest().unwrap();
        assert_eq!(latest.verid, 2);
        // The display version comes from VERSION_STR, never the key.
        assert_eq!(latest.version, "0.2.0");
        // The key that matters depends on the host platform; every OS has
        // its _UPDATE entry in the sample, so the artifact is found.
        assert!(latest.update_artifact.is_some());
        assert!(latest
            .update_artifact
            .as_deref()
            .unwrap()
            .contains("/2/"));
    }

    #[test]
    fn outdated_is_verid_comparison_not_version_strings() {
        let index = parse_index(SAMPLE);
        // Index tops out at verid 2: only a build on verid 1 is outdated.
        assert!(index.is_outdated(1));
        // Equal verid → latest (even though the display strings differ).
        assert!(!index.is_outdated(2));
        // A build newer than the index → latest.
        assert!(!index.is_outdated(3));
        // An empty index publishes nothing → nothing to be outdated by.
        assert!(!UpdateIndex::default().is_outdated(1));
    }

    #[test]
    fn latest_is_highest_verid_regardless_of_file_order() {
        let shuffled = r#"
            launcher{
                folamc{
                    7{
                        VERSION_STR=0.1.0
                    }
                    3{
                        VERSION_STR=9.9.9
                    }
                }
            }
        "#;
        let index = parse_index(shuffled);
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
        let index = parse_index(legacy);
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
        assert!(parse_index("").releases.is_empty());
        assert!(parse_index("not an index at all").releases.is_empty());
    }

    #[test]
    fn update_info_round_trips_the_documented_shape() {
        let info = UpdateInfo {
            curr_version_id: 1,
            curr_version: "0.1.0".into(),
            installed_date: "23/12/2026".into(),
            update_version_id: 2,
            update_version: "0.1.1".into(),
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
             UPDATE_VERSION = 0.1.1\n"
        );
        assert_eq!(UpdateInfo::parse(&text), Some(info));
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
