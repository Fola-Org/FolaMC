//! The FolaAssets updater — the Settings ▸ Update menu's engine.
//!
//! The launcher reads `Binary/index.json` from the assets repo
//! (<https://github.com/Fola-Org/FolaAssets>) and offers the artifact the
//! `{OS}_UPDATE` key points at:
//!
//! ```text
//! {
//!     launcher{
//!         folamc{
//!             0.1.0{
//!                 ANDROID=Binary/APKS/0.1.0/folamc.apk
//!                 WINDOWS_UPDATE=Binary/WINDOWS/0.1.0/Update/folamc.msi
//!                 WINDOWS=Binary/WINDOWS/0.1.0/folamc.msi
//!                 LINUX_UPDATE=Binary/LINUX/0.1.0/Update/folamc.zip
//!                 LINUX=Binary/LINUX/0.1.0/folamc.zip
//!                 MACOS_UPDATE=Binary/MACOS/0.1.0/Update/folamc.dmg
//!                 MACOS=Binary/MACOS/0.1.0/folamc.dmg
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! Key semantics (per the assets repo README discussion):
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

/// One published version and its downloadable artifacts.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateRelease {
    pub version: String,
    /// The `{OS}_UPDATE` artifact for THIS platform (the repo-relative
    /// path), or `ANDROID` on Android. `None` when the version publishes
    /// no update artifact for this OS — the menu can only tell the user to
    /// install manually then.
    pub update_artifact: Option<String>,
    /// Every `KEY=VALUE` artifact of the version, in file order.
    pub artifacts: Vec<(String, String)>,
}

/// The parsed index: every version the assets repo currently publishes,
/// in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateIndex {
    pub versions: Vec<UpdateRelease>,
}

impl UpdateIndex {
    /// The newest version, by [`is_newer`].
    pub fn latest(&self) -> Option<&UpdateRelease> {
        self.versions
            .iter()
            .fold(None::<&UpdateRelease>, |best, release| match best {
                Some(b) if !is_newer(&b.version, &release.version) => Some(b),
                _ => Some(release),
            })
    }

    pub fn find(&self, version: &str) -> Option<&UpdateRelease> {
        self.versions.iter().find(|r| r.version == version)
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

/// Whether `candidate` is a newer release than `current`. Both are dotted
/// numeric versions with an optional build tag (`0.1.0`, `0.1.0_03a`).
/// Numeric segments compare numerically; on a tie, the higher numeric
/// build tag wins (an in-dev `_03a` build is newer than a bare `0.1.0`).
pub fn is_newer(current: &str, candidate: &str) -> bool {
    fn parts(v: &str) -> (Vec<u64>, u64) {
        let mut base: Vec<u64> = Vec::new();
        let mut build = 0u64;
        for seg in v.split(['.', '_']) {
            let seg = seg.trim();
            let parsed = seg.parse::<u64>().ok().or_else(|| {
                let digits: String =
                    seg.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().ok()
            });
            match (parsed, base.len() < 3) {
                (Some(n), true) => base.push(n),
                (Some(n), false) => build = build.saturating_mul(100).saturating_add(n.min(99)),
                (None, _) => {}
            }
        }
        (base, build)
    }
    let (current_base, current_build) = parts(current);
    let (candidate_base, candidate_build) = parts(candidate);
    if candidate_base != current_base {
        return candidate_base > current_base;
    }
    candidate_build > current_build
}

/// Parse the assets repo's hand-written index (bare keys, `KEY=VALUE`
/// leaves, brace blocks). Only the `launcher > folamc > <version>` subtree
/// is collected; anything else is skipped.
pub fn parse_index(text: &str) -> UpdateIndex {
    let mut versions: Vec<UpdateRelease> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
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
            handle_line(line, &mut stack, &mut versions);
            continue;
        }
        handle_line(line, &mut stack, &mut versions);
    }
    UpdateIndex { versions }
}

/// One line of the index: a `name{` section opener, a `KEY=VALUE` leaf, or
/// an inline opener/closer combination.
fn handle_line(line: &str, stack: &mut Vec<String>, versions: &mut Vec<UpdateRelease>) {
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
            handle_line(rest, stack, versions);
        }
        return;
    }
    // A leaf line: KEY=VALUE. Only artifacts under launcher>folamc>version.
    if let Some(eq) = line.find('=') {
        let key = line[..eq].trim().trim_end_matches(':').to_string();
        let value = line[eq + 1..].trim().to_string();
        let in_tree = stack.len() >= 3
            && stack[0].eq_ignore_ascii_case("launcher")
            && stack[1].eq_ignore_ascii_case("folamc");
        if !in_tree || key.is_empty() || value.is_empty() {
            return;
        }
        let version = stack[2].clone();
        let release = if let Some(existing) = versions.iter_mut().find(|r| r.version == version) {
            existing
        } else {
            versions.push(UpdateRelease {
                version: version.clone(),
                update_artifact: None,
                artifacts: Vec::new(),
            });
            versions.last_mut().expect("just pushed")
        };
        release.artifacts.push((key.clone(), value.clone()));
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

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
{
    launcher{
        folamc{
            0.1.0{
                ANDROID=Binary/APKS/0.1.0/folamc.apk
                WINDOWS_UPDATE=Binary/WINDOWS/0.1.0/Update/folamc.msi
                WINDOWS=Binary/WINDOWS/0.1.0/folamc.msi
                LINUX_UPDATE=Binary/LINUX/0.1.0/Update/folamc.zip
                LINUX=Binary/LINUX/0.1.0/folamc.zip
                MACOS_UPDATE=Binary/MACOS/0.1.0/Update/folamc.dmg
                MACOS=Binary/MACOS/0.1.0/folamc.dmg
            }
            0.1.1{
                ANDROID=Binary/APKS/0.1.1/folamc.apk
                WINDOWS_UPDATE=Binary/WINDOWS/0.1.1/Update/folamc.msi
                WINDOWS=Binary/WINDOWS/0.1.1/folamc.msi
                LINUX_UPDATE=Binary/LINUX/0.1.1/Update/folamc.zip
                LINUX=Binary/LINUX/0.1.1/folamc.zip
                MACOS_UPDATE=Binary/MACOS/0.1.1/Update/folamc.dmg
                MACOS=Binary/MACOS/0.1.1/folamc.dmg
            }
        }
    }
}
"#;

    #[test]
    fn parses_the_documented_index_shape() {
        let index = parse_index(SAMPLE);
        assert_eq!(index.versions.len(), 2);
        assert_eq!(index.versions[0].version, "0.1.0");
        assert_eq!(index.versions[0].artifacts.len(), 7);
        let latest = index.latest().unwrap();
        assert_eq!(latest.version, "0.1.1");
        // The key that matters depends on the host platform; every OS has
        // its _UPDATE entry in the sample, so the artifact is found.
        assert!(latest.update_artifact.is_some());
        assert!(latest
            .update_artifact
            .as_deref()
            .unwrap()
            .contains("/Update/"));
    }

    #[test]
    fn version_comparison_is_numeric_with_build_ties() {
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("0.1.0", "0.2.0"));
        assert!(is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("0.1.1", "0.1.0"));
        assert!(!is_newer("0.1.0_03a", "0.1.0"));
        assert!(is_newer("0.1.0", "0.1.0_04a"));
        assert!(!is_newer("0.1.0_04a", "0.1.0_04a"));
    }

    #[test]
    fn garbage_input_yields_no_versions() {
        assert!(parse_index("").versions.is_empty());
        assert!(parse_index("not an index at all").versions.is_empty());
    }
}
