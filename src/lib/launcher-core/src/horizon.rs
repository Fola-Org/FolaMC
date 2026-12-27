//! Horizon (the Rust engine) integration helpers.
//!
//! The CLI shells out to Horizon's own `horizon-client` and
//! `horizon-prepare` binaries. This module owns the parts that need the
//! launcher's network stack:
//!
//! - reading Horizon's GitHub releases (`horizon-rust/horizon`) and picking
//!   this platform's archive;
//! - streaming downloads, SHA-256 verification and `SHA256SUMS` parsing;
//! - fetching the Mojang version JSON / server jar `horizon-prepare` needs
//!   for its pinned Minecraft version;
//! - sharing a log with mclo.gs.
//!
//! Horizon's Launch API lives at `--launch-api` on both binaries; the CLI
//! runs those and reads the JSON itself.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Horizon's GitHub repository.
pub const RELEASES_REPO: &str = "horizon-rust/horizon";
/// Its releases API endpoint.
pub const RELEASES_API: &str =
    "https://api.github.com/repos/horizon-rust/horizon/releases";
/// Where a person picks a build by hand.
pub const RELEASES_PAGE: &str = "https://github.com/horizon-rust/horizon/releases";
/// Mojang's version manifest (used when the launcher cache has no copy of
/// the version Horizon pins).
const MOJANG_MANIFEST: &str =
    "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";
/// mclo.gs's upload API; `FOLAMC_PASTE_URL` overrides it for tests.
const MCLO_API: &str = "https://api.mclo.gs/1/log";
/// mclo.gs keeps at most 25,000 lines and 10 MiB; the end of a longer log is sent.
const MAX_PASTE_LINES: usize = 25_000;
const MAX_PASTE_BYTES: usize = 10 << 20;

// ---------------------------------------------------------------------------
// Releases
// ---------------------------------------------------------------------------

/// One downloadable file of a Horizon release.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HorizonAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// One Horizon GitHub release (the rolling `nightly` or a dated
/// `nightly-YYYY-MM-DD` build kept for seven days).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HorizonRelease {
    pub id: u64,
    pub tag: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub assets: Vec<HorizonAsset>,
}

impl HorizonRelease {
    /// The asset with this exact file name.
    pub fn asset(&self, name: &str) -> Option<&HorizonAsset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// The `SHA256SUMS` asset, when the release publishes one.
    pub fn checksums_asset(&self) -> Option<&HorizonAsset> {
        self.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS"))
    }

    /// The archive for the machine this process runs on.
    pub fn platform_asset(&self) -> Result<&HorizonAsset> {
        let wanted = platform_asset_name()?;
        self.asset(wanted).ok_or_else(|| {
            anyhow!(
                "Horizon release {} has no {} archive (available: {})",
                self.display_tag(),
                wanted,
                self.assets
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }

    /// A readable label: `nightly` when the tag has no date, else the tag.
    pub fn display_tag(&self) -> String {
        if self.tag == "nightly" {
            if self.published_at.len() >= 10 {
                format!("nightly ({})", &self.published_at[..10])
            } else {
                "nightly".to_string()
            }
        } else {
            self.tag.clone()
        }
    }

    /// The folder name a build is unpacked into. The rolling `nightly`
    /// tag moves, so each nightly gets its own dated folder (keeping the
    /// old build whole); dated tags use the tag itself.
    pub fn folder_name(&self) -> String {
        if self.tag != "nightly" {
            return sanitize_component(&self.tag);
        }
        let date: String = self
            .published_at
            .chars()
            .take(10)
            .filter(|c| c.is_ascii_digit())
            .collect();
        let date = if date.len() == 8 { date } else { "undated".into() };
        format!("nightly-{date}-{}", self.id)
    }

    /// The date (yyyy-mm-dd) portion of `published_at`, if any.
    pub fn date(&self) -> Option<&str> {
        let head = self.published_at.get(..10)?;
        if head.len() == 10 && head.as_bytes()[4] == b'-' && head.as_bytes()[7] == b'-' {
            Some(head)
        } else {
            None
        }
    }
}

fn sanitize_component(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('.').to_string();
    if cleaned.is_empty() {
        "nightly".to_string()
    } else {
        cleaned
    }
}

/// The Horizon archive name for this OS + architecture.
pub fn platform_asset_name() -> Result<&'static str> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    match (os, arch) {
        ("windows", "x86_64") => Ok("horizon-windows-x64.zip"),
        ("windows", "aarch64") => Ok("horizon-windows-arm64.zip"),
        ("linux", "x86_64") => Ok("horizon-linux-x86_64.tar.gz"),
        ("macos", "aarch64") => Ok("horizon-macos-arm64.zip"),
        ("macos", "x86_64") => Ok("horizon-macos-x64.zip"),
        _ => bail!(
            "Horizon publishes no build for {os}/{arch} (supported: Windows x64/ARM64, Linux x86_64, macOS ARM64/Intel)"
        ),
    }
}

fn parse_release(value: &Value) -> Option<HorizonRelease> {
    if !value.is_object() {
        return None;
    }
    let tag = value.get("tag_name")?.as_str()?.to_string();
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .map(|assets| {
            assets
                .iter()
                .filter_map(|asset| {
                    let name = asset.get("name")?.as_str()?.to_string();
                    let url = asset.get("browser_download_url")?.as_str()?.to_string();
                    Some(HorizonAsset {
                        name,
                        browser_download_url: url,
                        size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                        updated_at: asset
                            .get("updated_at")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(HorizonRelease {
        id: value.get("id").and_then(Value::as_u64).unwrap_or(0),
        tag,
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        published_at: value
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        assets,
    })
}

fn github_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("FolaMC/0.1 (Horizon CLI)")
        .build()
        .context("building the GitHub HTTP client")
}

fn github_api_error(status: reqwest::StatusCode, body: &str) -> anyhow::Error {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| body.trim().chars().take(200).collect());
    if status == reqwest::StatusCode::NOT_FOUND {
        anyhow!("Horizon release not found (HTTP 404){}", if message.is_empty() { String::new() } else { format!(": {message}") })
    } else if status == reqwest::StatusCode::FORBIDDEN
        && message.to_ascii_lowercase().contains("rate limit")
    {
        anyhow!("GitHub rate-limited the Horizon release check ({message}); try again later or download from {RELEASES_PAGE}")
    } else {
        anyhow!("the Horizon releases API answered HTTP {status}: {message}")
    }
}

async fn fetch_release_async(tag: Option<&str>) -> Result<HorizonRelease> {
    if let Some(tag) = tag {
        if !tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            bail!("invalid Horizon build tag '{tag}'");
        }
    }
    let client = github_client()?;
    let url = match tag {
        Some(tag) => format!("{RELEASES_API}/tags/{tag}"),
        None => format!("{RELEASES_API}?per_page=30"),
    };
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .with_context(|| format!("requesting Horizon releases from {url}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(github_api_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body).context("parsing the Horizon releases reply")?;
    match tag {
        Some(_) => parse_release(&value).ok_or_else(|| anyhow!("the Horizon release reply is malformed")),
        None => {
            let releases: Vec<HorizonRelease> = value
                .as_array()
                .map(|items| items.iter().filter_map(parse_release).collect())
                .unwrap_or_default();
            // The rolling `nightly` release is the newest build. Fall
            // back to the first published release so a repo without the
            // rolling tag still works.
            releases
                .iter()
                .find(|r| r.tag == "nightly")
                .or_else(|| releases.first())
                .cloned()
                .ok_or_else(|| anyhow!("horizon-rust/horizon has no published releases yet"))
        }
    }
}

/// Fetch the newest Horizon build (`tag = None`) or one exact tag.
pub fn fetch_release_blocking(tag: Option<&str>) -> Result<HorizonRelease> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the Horizon release runtime")?;
    rt.block_on(fetch_release_async(tag))
}

// ---------------------------------------------------------------------------
// Downloads + checksums
// ---------------------------------------------------------------------------

/// Streaming download to `dest` (a `.part` file is used by callers that
/// need atomic replacement). `progress` receives `(downloaded, total)`.
pub fn download_file_blocking(
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the download runtime")?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .user_agent("FolaMC/0.1 (Horizon CLI)")
            .build()
            .context("building the download client")?;
        let response = client
            .get(url)
            .send()
            .await
            .with_context(|| format!("requesting {url}"))?;
        let status = response.status();
        if !status.is_success() {
            bail!("{url} answered HTTP {status}");
        }
        let total = response.content_length().unwrap_or(0);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let mut file = std::fs::File::create(dest)
            .with_context(|| format!("creating {}", dest.display()))?;
        let mut done: u64 = 0;
        progress(done, total);
        let mut stream = response.bytes_stream();
        loop {
            let chunk = match futures_util::StreamExt::next(&mut stream).await {
                Some(Ok(chunk)) => chunk,
                Some(Err(error)) => {
                    return Err(error).with_context(|| format!("reading the download from {url}"));
                }
                None => break,
            };
            file.write_all(&chunk)
                .with_context(|| format!("writing {}", dest.display()))?;
            done += chunk.len() as u64;
            progress(done, total);
        }
        file.flush().ok();
        Ok(dest.to_path_buf())
    })
}

/// SHA-256 of a file as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

fn sha1_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hasher = sha1_smol::Sha1::new();
    hasher.update(&bytes);
    Ok(hasher.digest().to_string())
}

/// Find `asset_name`'s SHA-256 in a `SHA256SUMS` body (GNU coreutils
/// format: `<hex>  <name>` or `<hex> *<name>`).
pub fn parse_checksum_for(list: &str, asset_name: &str) -> Option<String> {
    for line in list.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(name) = parts.next() else { continue };
        let name = name.trim_start_matches('*');
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if name == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Mojang files for horizon-prepare
// ---------------------------------------------------------------------------

fn fetch_bytes_blocking(url: &str) -> Result<Vec<u8>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the HTTP runtime")?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .timeout(Duration::from_secs(120))
            .user_agent("FolaMC/0.1 (Horizon CLI)")
            .build()
            .context("building the HTTP client")?;
        let response = client
            .get(url)
            .send()
            .await
            .with_context(|| format!("requesting {url}"))?
            .error_for_status()
            .with_context(|| format!("requesting {url}"))?;
        let bytes = response
            .bytes()
            .await
            .with_context(|| format!("reading the reply from {url}"))?;
        Ok(bytes.to_vec())
    })
}

/// Make sure the version's Mojang package JSON is in the launcher's shared
/// cache (`launcher/assets/versions/<version>.json`), fetching the
/// manifest and package JSON directly when the cache has no copy (the
/// version Horizon pins can be newer than the launcher's own catalog).
pub fn resolve_vanilla_version_json_blocking(version: &str) -> Result<PathBuf> {
    let version = version.trim();
    if version.is_empty() {
        bail!("Horizon did not report a Minecraft version to prepare for");
    }
    let dest = crate::config::version_json_path(version)?;
    if let Ok(raw) = std::fs::read(&dest) {
        if serde_json::from_slice::<Value>(&raw).is_ok() {
            return Ok(dest);
        }
    }
    let manifest_bytes = fetch_bytes_blocking(MOJANG_MANIFEST)
        .context("fetching Mojang's version manifest for Horizon preparation")?;
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).context("parsing Mojang's version manifest")?;
    let url = manifest
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|versions| {
            versions.iter().find_map(|entry| {
                (entry.get("id").and_then(Value::as_str) == Some(version))
                    .then(|| entry.get("url").and_then(Value::as_str).map(str::to_string))
                    .flatten()
            })
        })
        .ok_or_else(|| anyhow!("Minecraft version {version} is not in Mojang's version manifest (needed by Horizon)"))?;
    let package_bytes = fetch_bytes_blocking(&url)
        .with_context(|| format!("fetching the Minecraft {version} version JSON"))?;
    let package: Value = serde_json::from_slice(&package_bytes)
        .with_context(|| format!("parsing the Minecraft {version} version JSON"))?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&package)?)?;
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

/// Ensure the version's server jar is on disk (`launcher/assets/versions/
/// <version>-server.jar`) and checked against the version JSON's SHA-1.
/// Horizon never downloads Mojang's files; this is the launcher's job for
/// the owner.
pub fn ensure_server_jar_blocking(version: &str) -> Result<PathBuf> {
    let version_json = resolve_vanilla_version_json_blocking(version)?;
    let detail: Value = serde_json::from_slice(
        &std::fs::read(&version_json)
            .with_context(|| format!("reading {}", version_json.display()))?,
    )
    .context("parsing the cached version JSON")?;
    let server = detail
        .pointer("/downloads/server")
        .ok_or_else(|| anyhow!("Minecraft {version}'s version JSON has no server download"))?;
    let url = server
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Minecraft {version}'s server download has no URL"))?;
    let expected_sha1 = server
        .get("sha1")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let expected_size = server.get("size").and_then(Value::as_u64).unwrap_or(0);
    let dest = crate::config::assets_versions_dir()?.join(format!("{version}-server.jar"));

    let valid_existing = dest.is_file()
        && (expected_size == 0
            || std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) == expected_size)
        && (expected_sha1.is_empty()
            || sha1_file(&dest)
                .map(|s| s.eq_ignore_ascii_case(&expected_sha1))
                .unwrap_or(false));
    if valid_existing {
        return Ok(dest);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension("jar.part");
    let _ = std::fs::remove_file(&part);
    download_file_blocking(url, &part, &mut |_, _| {})
        .with_context(|| format!("downloading the Minecraft {version} server jar"))?;
    if !expected_sha1.is_empty() {
        let actual = sha1_file(&part)?;
        if !actual.eq_ignore_ascii_case(&expected_sha1) {
            let _ = std::fs::remove_file(&part);
            bail!("the Minecraft {version} server jar does not match its version JSON checksum");
        }
    }
    if expected_size > 0
        && std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) != expected_size
    {
        let _ = std::fs::remove_file(&part);
        bail!("the Minecraft {version} server jar is incomplete");
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

// ---------------------------------------------------------------------------
// Log sharing (mclo.gs)
// ---------------------------------------------------------------------------

/// A log uploaded to mclo.gs: its page and the token that deletes it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SharedLog {
    pub url: String,
    pub id: String,
    pub token: String,
}

/// Trim a log to the end mclo.gs accepts (last 25,000 lines / 10 MiB).
pub fn fit_paste(text: &str) -> &str {
    let mut start = 0usize;
    let lines: Vec<usize> = text.match_indices('\n').map(|(i, _)| i + 1).collect();
    if lines.len() > MAX_PASTE_LINES {
        start = lines[lines.len() - MAX_PASTE_LINES - 1];
    }
    while text.len() - start > MAX_PASTE_BYTES {
        start = text[start..]
            .find('\n')
            .map_or(text.len(), |i| start + i + 1);
    }
    &text[start..]
}

/// Upload a (already scrubbed) log to mclo.gs and return its link.
pub fn share_log_blocking(text: &str) -> Result<SharedLog> {
    let api = std::env::var("FOLAMC_PASTE_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| MCLO_API.to_string());
    let body = serde_json::json!({
        "content": fit_paste(text),
        "source": "FolaMC launcher",
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the paste upload runtime")?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .user_agent("FolaMC/0.1 (Material 3 launcher)")
            .build()
            .context("building the paste upload client")?;
        let response = client
            .post(&api)
            .json(&body)
            .send()
            .await
            .context("uploading the log to mclo.gs")?;
        let status = response.status();
        let answer: Value = response
            .json()
            .await
            .context("reading mclo.gs's answer")?;
        let field = |key: &str| answer.get(key).and_then(Value::as_str).map(str::to_string);
        if answer.get("success").and_then(Value::as_bool) == Some(true) {
            if let (Some(url), Some(id), Some(token)) = (field("url"), field("id"), field("token")) {
                return Ok(SharedLog { url, id, token });
            }
        }
        let reason = field("error").unwrap_or_else(|| {
            answer
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status}"))
        });
        bail!("mclo.gs did not accept the log: {reason}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_list_finds_the_named_archive() {
        let list = "aaaa  horizon-windows-x64.zip\nBBBB *horizon-linux-x86_64.tar.gz\n";
        assert_eq!(
            parse_checksum_for(list, "horizon-linux-x86_64.tar.gz").as_deref(),
            None,
            "short hashes are ignored"
        );
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let list = format!("{hash}  horizon-windows-x64.zip\n");
        assert_eq!(
            parse_checksum_for(&list, "horizon-windows-x64.zip").as_deref(),
            Some(hash)
        );
    }

    #[test]
    fn nightly_folder_names_carry_the_date_and_release_id() {
        let release = HorizonRelease {
            id: 42,
            tag: "nightly".into(),
            name: String::new(),
            published_at: "2026-12-27T01:02:03Z".into(),
            assets: vec![],
        };
        assert_eq!(release.folder_name(), "nightly-20261227-42");
        let dated = HorizonRelease {
            tag: "nightly-2026-12-27".into(),
            ..release
        };
        assert_eq!(dated.folder_name(), "nightly-2026-12-27");
    }

    #[test]
    fn fit_paste_keeps_the_tail() {
        let text = "a\nb\nc\n";
        assert_eq!(fit_paste(text), text);
    }
}
