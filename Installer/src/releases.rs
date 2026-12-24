//! The FolaAssets release index, read the way the new system publishes it.
//!
//! TWO files in the assets repo's `Binary/` folder
//! (<https://github.com/Fola-Org/FolaAssets>):
//! `index.json` maps ONLY the versions, per channel — `release` (the stable
//! line) and `beta` (preview builds ahead of it) — and `Config.json` maps
//! EVERYTHING: each platform target's artifact template,
//! `Binary/<OS>/<VERSIONID>/folamc.zip`, with `<VERSIONID>` substituted by
//! the release's track number at resolve time. The wizard reads the
//! channel the user picks on the version page (Release by default) and
//! resolves every track's artifact through the SAME
//! `launcher_core::update` helpers the launcher's updater uses, so the
//! wizard never disagrees with the launcher about what exists.
//!
//! The picker table wants Date | Version | Size, which the index does not
//! fully carry, so the wizard asks GitHub for the rest, once per version:
//! - **Date** — the index's own `DATE_ADDED` leaf wins; the fallback is the
//!   commit that touched the track's Binary folder (`commits?path=`), as
//!   yyyy-mm-dd;
//! - **Size** — a HEAD request on the raw artifact URL's Content-Length.
//!
//! Both are best-effort: an unreachable API leaves the cell as "…" and the
//! row still installs.

use anyhow::{Context, Result};
use launcher_core::update::{
    artifact_for, binary_folder_for, fetch_config_blocking, fetch_index_blocking,
    platform_config_key, UpdateChannel, UpdateRelease, ASSETS_BASE_URL,
};
use serde_json::Value;

/// One picker row: a published FolaMC version of the chosen channel.
#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseRow {
    /// The index track number (the verid the launcher's updater compares).
    pub verid: u64,
    /// The display version (the index's `VERSION_STR` leaf).
    pub version: String,
    /// This platform's resolved artifact (repo-relative path) — the
    /// Config.json template with the track number substituted.
    pub artifact: Option<String>,
    /// The version's release date, yyyy-mm-dd (None while loading or when
    /// the API is unreachable).
    pub date: Option<String>,
    /// The artifact size in bytes (None while loading or unknown).
    pub size: Option<u64>,
}

impl ReleaseRow {
    fn from_release(release: &UpdateRelease, artifact: Option<String>) -> Self {
        Self {
            verid: release.verid,
            version: release.version.clone(),
            artifact,
            // The index's own DATE_ADDED (e.g. 24/12/2026) wins when it is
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

/// Every published version of `channel`, newest verid first, with
/// Date/Size still unloaded (the picker fills them row by row).
pub fn rows_from_index(
    index: &launcher_core::update::UpdateIndex,
    config: &launcher_core::update::ArtifactsConfig,
) -> Vec<ReleaseRow> {
    let mut rows: Vec<ReleaseRow> = index
        .releases
        .iter()
        .map(|release| ReleaseRow::from_release(release, artifact_for(config, release)))
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.verid));
    rows
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("FolaMC-Installer/0.1.0 (github.com/Fola-Org/FolaMC)")
        .build()
        .context("building the release index client")
}

/// Fetch the chosen channel's versions + the platform map and resolve the
/// rows for THIS platform — through launcher-core's blocking twins so
/// the wizard reads EXACTLY what the launcher's updater reads (one
/// reactor per call, same as the Settings ▸ Update menu).
pub fn fetch_rows_blocking(channel: UpdateChannel) -> Result<Vec<ReleaseRow>> {
    let index = fetch_index_blocking(channel)?;
    let config = fetch_config_blocking()?;
    Ok(rows_from_index(&index, &config))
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
        // releases the index carries no date for — the track's Binary
        // folder, derived from the artifact path.
        if row.date.is_none() && row.verid > 0 {
            let path = row
                .artifact
                .as_deref()
                .and_then(|artifact| {
                    // Binary/WINDOWS_UNIVERSAL/7/folamc.zip -> Binary/WINDOWS_UNIVERSAL/7
                    artifact
                        .rsplit_once('/')
                        .map(|(folder, _)| folder.to_string())
                })
                .unwrap_or_else(|| {
                    // The GitHub API path is CASE-SENSITIVE — the config
                    // key (windows_universal) is not the folder
                    // (WINDOWS_UNIVERSAL), so map it to the real one.
                    format!("Binary/{}", binary_folder_for(platform_config_key()))
                });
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
