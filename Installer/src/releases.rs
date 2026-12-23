//! The FolaAssets release index, read the way the launcher's updater does.
//!
//! `Binary/index.json` in <https://github.com/Fola-Org/FolaAssets> lists
//! every published FolaMC under numeric track numbers (verids); each
//! version's `WINDOWS` / `LINUX` / `MACOS` leaf is the **fresh-install**
//! artifact (the `_UPDATE` twins are the in-place update payloads the
//! launcher's Update menu uses). The parsing itself is
//! `launcher_core::update::parse_index` — the same parser, so the wizard
//! never disagrees with the launcher about what exists.
//!
//! The picker table wants Date | Version | Size, which the index does not
//! carry, so the wizard asks GitHub for the rest, once per version:
//! - **Date** — the commit that touched the version's Binary folder
//!   (`commits?path=Binary/WINDOWS/<verid>`), reported as yyyy-mm-dd;
//! - **Size** — a HEAD request on the raw artifact URL's Content-Length.
//!
//! Both are best-effort: an unreachable API leaves the cell as "…" and the
//! row still installs.

use anyhow::{Context, Result};
use launcher_core::update::{
    legacy_update_artifact, parse_index, UpdateChannel, UpdateRelease, ASSETS_BASE_URL,
    ASSETS_INDEX_URL,
};
use serde_json::Value;

/// One picker row: a published FolaMC version.
#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseRow {
    /// The index track number (the verid the launcher's updater compares).
    pub verid: u64,
    /// The display version (the index's `VERSION_STR` leaf).
    pub version: String,
    /// This platform's fresh-install artifact (repo-relative path), when
    /// the version publishes one.
    pub artifact: Option<String>,
    /// The version's release date, yyyy-mm-dd (None while loading or when
    /// the API is unreachable).
    pub date: Option<String>,
    /// The artifact size in bytes (None while loading or unknown).
    pub size: Option<u64>,
}

impl ReleaseRow {
    fn from_release(release: &UpdateRelease) -> Self {
        Self {
            verid: release.verid,
            version: release.version.clone(),
            artifact: legacy_update_artifact(release).map(|p| {
                // The template-resolved path (Config.json) is the real
                // system now; the legacy inline leaf is the fallback the
                // channel/config rework below replaces.
                p.trim_start_matches('/').to_string()
            }),
            // The index's own DATE_ADDED (e.g. 23/12/2026) wins when it is
            // there — the GitHub commits API is only the fallback below.
            date: release.date_added.clone(),
            size: None,
        }
    }

    /// The raw download URL of the row's artifact.
    pub fn artifact_url(&self) -> Option<String> {
        self.artifact.as_ref().map(|path| {
            format!("{ASSETS_BASE_URL}{}", path.trim_start_matches('/'))
        })
    }
}

/// The bare `{OS}` leaf this platform installs from (the fresh-install
/// artifact — `platform_update_key()` is the launcher's `_UPDATE` twin).
pub fn platform_install_key() -> &'static str {
    if cfg!(target_os = "windows") {
        "WINDOWS"
    } else if cfg!(target_os = "macos") {
        "MACOS"
    } else if cfg!(target_os = "android") {
        "ANDROID"
    } else {
        "LINUX"
    }
}

/// Every published version, newest verid first, with Date/Size still
/// unloaded (the picker fills them row by row).
pub fn rows_from_index(index: &launcher_core::update::UpdateIndex) -> Vec<ReleaseRow> {
    let mut rows: Vec<ReleaseRow> = index.releases.iter().map(ReleaseRow::from_release).collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.verid));
    rows
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("FolaMC-Installer/0.1.0 (github.com/Fola-Org/FolaMC)")
        .build()
        .context("building the release index client")
}

/// The async form of [`fetch_rows_blocking`].
pub async fn fetch_rows() -> Result<Vec<ReleaseRow>> {
    let client = http_client()?;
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
    Ok(rows_from_index(&parse_index(&text, UpdateChannel::Release)))
}

/// Blocking twin (current-thread runtime — the same pattern every
/// launcher-core network helper uses for GPUI executors).
pub fn fetch_rows_blocking() -> Result<Vec<ReleaseRow>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the release index runtime")?;
    rt.block_on(fetch_rows())
}

/// Fill one row's Date + Size, best-effort. Blocking; call per row.
pub fn load_row_meta_blocking(row: &mut ReleaseRow) {
    let client = match http_client() {
        Ok(client) => client,
        Err(_) => return,
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return,
    };
    rt.block_on(async {
        // Date: the index's own DATE_ADDED already filled it (from
        // ReleaseRow::from_release); the commits API is the fallback for
        // releases the index carries no date for.
        if row.date.is_none() && row.verid > 0 {
            let path = format!("Binary/{}/{}", platform_install_key(), row.verid);
            if let Ok(value) = client
                .get("https://api.github.com/repos/Fola-Org/FolaAssets/commits")
                .query(&[("path", path.as_str()), ("per_page", "1")])
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
            {
                if let Ok(list) = value.json::<Value>().await {
                    row.date = list
                        .get(0)
                        .and_then(|commit| commit.pointer("/commit/committer/date"))
                        .and_then(|date| date.as_str())
                        .map(|iso| iso.chars().take(10).collect::<String>());
                }
            }
        }
        // Size: HEAD the raw artifact and read Content-Length.
        if let Some(url) = row.artifact_url() {
            if let Ok(response) = client.head(&url).send().await {
                if response.status().is_success() {
                    row.size = response.content_length();
                }
            }
        }
    });
}
