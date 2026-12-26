//! The channel's release page, read the way it publishes.
//!
//! The channel IS the repo it reads: Release lists the releases of
//! <https://github.com/Fola-Org/FolaAssets>, Beta those of
//! <https://github.com/Fola-Org/FolaAssets-BETA> — and BOTH pages serve
//! full releases only (a pre-release or a draft is never offered). Each
//! release's TAG NUMBER is its version ID (`r3` = release id 3, `b4` =
//! beta id 4 — a release page never loses a version). The artifacts are
//! the release's own ASSETS; the wizard resolves every release's asset
//! through the SAME `launcher_core::update` helpers the launcher's updater
//! uses, so the wizard never disagrees with the launcher about what
//! exists.
//!
//! The picker table wants Date | Version | Size:
//! - **Date** — GitHub dates the release itself (`published_at`, trimmed
//!   to yyyy-mm-dd); it rides along with the version list.
//! - **Size** — a HEAD request on the asset's download URL's
//!   Content-Length (GitHub redirects asset downloads; the length rides
//!   the redirect).
//!
//! Size is best-effort: an unreachable API leaves the cell as "…" and
//! the row still installs.

use anyhow::{Context, Result};
use launcher_core::update::{
    artifact_for, fetch_index_blocking, UpdateChannel, UpdateIndex, UpdateRelease,
};

/// One picker row: a published FolaMC version of the chosen channel.
#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseRow {
    /// The release's version id — the number in its tag (`r1` → 1,
    /// `b3` → 3), what the launcher's updater compares.
    pub verid: u64,
    /// The display version (the release's tag, or its own name when
    /// GitHub carries one).
    pub version: String,
    /// This platform's resolved artifact — the absolute download URL of
    /// the release asset `launcher_core::update::artifact_for` picked.
    pub artifact: Option<String>,
    /// The version's release date, yyyy-mm-dd (GitHub's own
    /// `published_at`; None while loading or when GitHub left it open).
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
            // GitHub dates the release itself — no commits-API fallback
            // needed anymore.
            date: release.date_added.clone(),
            size: None,
        }
    }

    /// The download URL of the row's artifact — a release asset's
    /// absolute `browser_download_url`, ready to HEAD or GET.
    pub fn artifact_url(&self) -> Option<String> {
        self.artifact.clone()
    }
}

/// Every published version of `channel`, newest id first, with Size
/// still unloaded (the picker fills it row by row).
pub fn rows_from_releases(index: &UpdateIndex) -> Vec<ReleaseRow> {
    let mut rows: Vec<ReleaseRow> = index
        .releases
        .iter()
        .map(|release| ReleaseRow::from_release(release, artifact_for(release)))
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.verid));
    rows
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("FolaMC-Installer/0.1.0 (github.com/Fola-Org/FolaMC)")
        .build()
        .context("building the release list client")
}

/// Fetch the chosen channel's versions and resolve the rows for THIS
/// platform — through launcher-core's blocking twin so the wizard reads
/// EXACTLY what the launcher's updater reads (one reactor per call,
/// same as the Settings ▸ Update menu).
pub fn fetch_rows_blocking(channel: UpdateChannel) -> Result<Vec<ReleaseRow>> {
    let index = fetch_index_blocking(channel)?;
    Ok(rows_from_releases(&index))
}

/// Fill one row's Size, best-effort (the Date comes with the release
/// itself now). Blocking; call per row.
pub fn load_row_meta_blocking(row: &mut ReleaseRow) {
    let Some(url) = row.artifact_url() else {
        return;
    };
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
        // Size: HEAD the asset URL and read Content-Length — GitHub
        // redirects to the download host and reqwest follows, so the
        // length rides the redirect. No auth needed for a public repo.
        if let Ok(response) = client.head(&url).send().await {
            if response.status().is_success() {
                row.size = response.content_length();
            }
        }
    });
}
