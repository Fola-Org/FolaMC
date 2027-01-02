//! ATLauncher's public packs, through `api.atlauncher.com`'s v1 API.
//!
//! The source's shape follows FTB's (`java::ftb`): the API has no search,
//! so the whole pack list — one request, every version on every pack —
//! is kept as one cached file under the catalog's data folder and
//! searched in memory. Installing is a different road: an ATLauncher
//! pack version's files live in a `Configs.json` on the download server
//! (Prism's `ATL_DOWNLOAD_SERVER_URL`, `download.nodecdn.net`), which
//! names the game, the loader, the mods (most with absolute URLs) and
//! the `Configs.zip` of overrides. The launcher keeps that document as
//! an `.atlpack` pointer — the JSON it arrived as, plus the one
//! `_folamcPack` object that says where it came from — and installs it
//! like an `.ftbpack` installs: manifest downloads + the overrides zip.
//!
//! References: the v1 API docs (wiki.atlauncher.com/api-docs/v1) and
//! ATLauncher's own GPL client.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::java::catalog::{
    self, CatalogItem, CatalogKind, CatalogSource, LiveSearchResult,
    ATL_MODPACKS_FILE, ATL_INDEX_MAX_AGE,
};

/// The API base (the pack page URL builder and the pack logo URLs sit
/// on it; the index itself is the `PACKS_URL` below).
const ATL_API: &str = "https://api.atlauncher.com/v1";

/// The files' host — where a pack version's `Configs.json`, its
/// `Configs.zip` and every `server`-downloaded mod live.
pub const ATL_DOWNLOAD_BASE: &str = "https://download.nodecdn.net/containers/atl/";

/// The extension of the pointer a version's `Configs.json` is kept as.
pub const ATL_PACK_EXTENSION: &str = "atlpack";

/// The one request the index is: every public pack, each with every
/// published version (the API's own page, `GET /packs/full/public`).
const PACKS_URL: &str = "https://api.atlauncher.com/v1/packs/full/public";

/// One build at a time, like FTB's index: a first search may be
/// building the same list.
pub(crate) fn lock_index_build() -> std::sync::MutexGuard<'static, ()> {
    static BUILD: Mutex<()> = Mutex::new(());
    BUILD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An explicit "Fetch again" flips this before the next search.
static REFRESH: OnceLock<Mutex<bool>> = OnceLock::new();

fn refresh_flag() -> &'static Mutex<bool> {
    REFRESH.get_or_init(|| Mutex::new(false))
}

pub fn request_refresh() {
    *refresh_flag().lock().unwrap() = true;
}

pub(crate) fn take_refresh_request() -> bool {
    let mut flag = refresh_flag().lock().unwrap();
    std::mem::replace(&mut *flag, false)
}

/// The cached index when it is fresh — younger than
/// [`ATL_INDEX_MAX_AGE`] — and parseable.
pub fn fresh_atl_index() -> Option<Value> {
    fresh_atl_index_at(std::time::SystemTime::now())
}

pub(crate) fn fresh_atl_index_at(now: std::time::SystemTime) -> Option<Value> {
    let raw = catalog::read_text(ATL_MODPACKS_FILE)?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let indexed_at = value
        .pointer("/_folamcIndexedAt")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    // A stamp from the future — the clock moved — still counts as fresh.
    if (now
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64)
        < indexed_at.saturating_add(ATL_INDEX_MAX_AGE.as_millis() as u64)
    {
        Some(value)
    } else {
        None
    }
}

/// The live index, as the API's own page, stamped for the cache.
/// Blocking, on a runtime of its own — call it from a worker thread.
pub fn fetch_atl_index() -> Result<Value> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the ATLauncher runtime")?;
    let value = rt.block_on(fetch_atl_index_with(&catalog::http_client()?, PACKS_URL))?;
    let mut value = value;
    let indexed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|t| t.as_millis() as u64)
        .unwrap_or(0);
    if let Some(object) = value.as_object_mut() {
        object.insert("_folamcIndexedAt".into(), Value::from(indexed_at));
    }
    Ok(value)
}

/// The request with a pluggable URL, for tests: the page is the index.
pub async fn fetch_atl_index_with(
    client: &reqwest::Client,
    url: &str,
) -> Result<Value> {
    let run = async {
        catalog::get_json(client, url, &[])
            .await
            .map_err(anyhow::Error::msg)
    };
    match tokio::time::timeout(Duration::from_secs(45), run).await {
        Ok(value) => value,
        Err(_) => bail!("the ATLauncher pack list did not arrive in 45 s"),
    }
}

pub fn write_atl_index(value: &Value) -> Result<()> {
    catalog::write_json(ATL_MODPACKS_FILE, value)
}

/// The API's pack array into catalog rows. A pack with no versions or no
/// name is left out (the API promises at least one published version,
/// but the answer is read the way it comes).
pub fn parse_atl_packs(value: &Value) -> Vec<CatalogItem> {
    value
        .get("data")
        .and_then(Value::as_array)
        .map(|packs| packs.iter().filter_map(parse_atl_pack).collect())
        .unwrap_or_default()
}

fn parse_atl_pack(pack: &Value) -> Option<CatalogItem> {
    let name = pack.get("name").and_then(Value::as_str)?;
    let safe_name = pack
        .get("safeName")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| safe_name_of(name));
    let safe_name_for_icon = safe_name.clone();
    // The newest version's game version reads as the pack's. A pack the
    // API lists with no published version is left out, the way the
    // endpoint's own filter would leave it.
    let versions = pack.get("versions").and_then(Value::as_array)?;
    if versions.is_empty() {
        return None;
    }
    let updated_at = versions
        .iter()
        .max_by_key(|v| v.get("published").and_then(Value::as_i64).unwrap_or(0))
        .and_then(|v| {
            let seconds = v.get("published").and_then(Value::as_i64).unwrap_or(0);
            (!unix_to_rfc3339(seconds).is_empty()).then(|| unix_to_rfc3339(seconds))
        })
        .unwrap_or_default();
    let downloads: u64 = versions
        .iter()
        .map(|v| v.get("downloads").and_then(Value::as_u64).unwrap_or(0))
        .sum();
    Some(CatalogItem {
        id: safe_name,
        source: CatalogSource::AtLauncher,
        kind: CatalogKind::Modpack,
        title: name.to_string(),
        author: pack
            .get("leaderName")
            .and_then(Value::as_str)
            .unwrap_or("ATLauncher")
            .to_string(),
        description: pack
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        icon_url: pack
            .get("platformUrl")
            .and_then(Value::as_str)
            .map(|_| format!("{ATL_API}/packs/{safe_name_for_icon}/logo")),
        downloads,
        follows: 0,
        categories: Vec::new(),
        // Every version's label, newest first.
        versions: versions
            .iter()
            .map(|v| v.get("version").and_then(Value::as_str).unwrap_or_default())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect(),
        url: format!("https://atlauncher.com/pack/{safe_name_for_icon}"),
        created_at: String::new(),
        updated_at,
        accent: None,
    })
}

/// The API's rule for a pack's safe name: alphanumeric only. The
/// download server's paths are built from it (`packs/<safeName>/…`).
pub fn safe_name_of(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// A unix time in seconds to RFC-3339 ("" for 0 and negatives).
fn unix_to_rfc3339(seconds: i64) -> String {
    use chrono::TimeZone;
    if seconds <= 0 {
        return String::new();
    }
    chrono::Utc
        .timestamp_opt(seconds, 0)
        .single()
        .map(|t| t.to_rfc3339())
        .unwrap_or_default()
}

/// Search the cached index in memory, like FTB's. The sort orders the
/// empty query (the Discover tab's first paint); a query ranks by
/// name, then description.
pub fn search_atl_blocking(query: &str, limit: usize) -> Result<LiveSearchResult> {
    let pages = fresh_atl_index().or_else(|| {
        // An explicit refresh was asked for, or the cache is stale: one
        // build at a time rebuilds it (a failed build leaves the stale
        // cache in place — better an old list than none).
        let _build = lock_index_build();
        if take_refresh_request() || fresh_atl_index().is_none() {
            match fetch_atl_index() {
                Ok(value) => {
                    let _ = write_atl_index(&value);
                    return Some(value);
                }
                Err(e) => {
                    tracing::warn!("the ATLauncher pack list could not be fetched: {e}");
                    return None;
                }
            }
        }
        None
    });
    let items = parse_atl_packs(pages.as_ref().unwrap_or(&Value::Null));
    let total = items.len();
    let ranked = if query.trim().is_empty() {
        items
    } else {
        let needle = query.to_lowercase();
        let mut ranked: Vec<CatalogItem> = items
            .into_iter()
            .filter(|item| {
                item.title.to_lowercase().contains(&needle)
                    || item.description.to_lowercase().contains(&needle)
            })
            .collect();
        ranked.sort_by(|a, b| {
            let hit = |item: &CatalogItem| {
                let title = item.title.to_lowercase();
                (title.contains(&needle), item.downloads)
            };
            hit(b).cmp(&hit(a))
        });
        ranked
    };
    Ok(LiveSearchResult {
        items: ranked.into_iter().take(limit).collect(),
        total,
    })
}

/// A pack's versions straight off the cached (or freshly fetched) pack
/// list: `(version label, game version)` per published version, newest
/// first. `None` when the pack is not on it.
pub fn cached_pack_versions(safe_name: &str) -> Option<Vec<(String, String)>> {
    let index = fresh_atl_index().or_else(|| {
        let _build = lock_index_build();
        if take_refresh_request() || fresh_atl_index().is_none() {
            match fetch_atl_index() {
                Ok(value) => {
                    let _ = write_atl_index(&value);
                    return Some(value);
                }
                Err(e) => {
                    tracing::warn!("the ATLauncher pack list could not be fetched: {e}");
                    return None;
                }
            }
        }
        None
    })?;
    let packs = index.get("data").and_then(Value::as_array)?;
    let pack = packs
        .iter()
        .find(|p| p.get("safeName").and_then(Value::as_str) == Some(safe_name))?;
    let mut versions: Vec<(i64, String, String)> = pack
        .get("versions")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|v| {
            let version = v.get("version").and_then(Value::as_str)?;
            let minecraft = v.get("minecraft").and_then(Value::as_str)?;
            let published = v.get("published").and_then(Value::as_i64).unwrap_or(0);
            Some((published, version.to_string(), minecraft.to_string()))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    Some(
        versions
            .into_iter()
            .map(|(_, version, minecraft)| (version, minecraft))
            .collect(),
    )
}

// ─── The version's files ────────────────────────────────────────────────────

/// Where a pack version's `Configs.json` lives on the download server.
pub fn atl_configs_url(safe_name: &str, version: &str) -> String {
    format!("{ATL_DOWNLOAD_BASE}packs/{safe_name}/versions/{version}/Configs.json")
}

/// Seal a downloaded `Configs.json` as an `.atlpack`: the document as it
/// arrived, plus the `_folamcPack` object that says where it came from
/// (the installer reads it to find the `Configs.zip` beside it and to
/// tell the user what it is when something goes wrong).
pub fn seal_atl_pack(
    raw: &[u8],
    safe_name: &str,
    version: &str,
    url: &str,
) -> Result<Vec<u8>> {
    let mut value: Value =
        serde_json::from_slice(raw).context("the ATLauncher pack did not arrive as JSON")?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| anyhow!("the ATLauncher pack is not a JSON object"))?;
    object.insert(
        "_folamcPack".into(),
        serde_json::json!({
            "safeName": safe_name,
            "version": version,
            "url": url,
        }),
    );
    serde_json::to_vec_pretty(&value).context("writing the ATLauncher pack")
}

/// One mod of a version's file list (the `mods[]` and `libraries[]` rows
/// both read through this shape).
#[derive(Clone, Debug)]
pub struct AtlFile {
    pub file: String,
    pub url: String,
    pub md5: String,
    /// The URL is relative to the download server (false: absolute).
    pub server_relative: bool,
    pub path: String,
}

/// The parsed `Configs.json`: what an `.atlpack` installs from.
#[derive(Clone, Debug, Default)]
pub struct AtlConfigs {
    pub minecraft: String,
    pub loader: String,
    pub loader_version: String,
    pub files: Vec<AtlFile>,
    /// The overrides zip's URL (`Configs.zip` beside the manifest).
    pub configs_zip: String,
}

impl AtlConfigs {
    /// Every download URL, absolute, with the path it lands on.
    pub fn downloads(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.files.iter().map(|file| {
            let url = if file.server_relative {
                // A relative URL is served from the download host's root
                // (the API's own client prefixes the same base).
                format!("{}{}", ATL_DOWNLOAD_BASE, file.url)
            } else {
                file.url.clone()
            };
            (url, file.path.clone())
        })
    }
}

/// Parse the `Configs.json` document. The `_folamcPack` object — the one
/// field this launcher adds when it writes an `.atlpack` — says where
/// the document came from, so the overrides zip beside it is found.
pub fn parse_atl_configs(value: &Value) -> Result<AtlConfigs> {
    let origin = value.get("_folamcPack");
    let manifest_url = origin
        .and_then(|o| o.get("url"))
        .and_then(Value::as_str)
        .context("the ATLauncher pack does not say where it came from")?;
    let configs_zip = manifest_url
        .strip_suffix("Configs.json")
        .map(|base| format!("{base}Configs.zip"))
        .with_context(|| format!("not a Configs.json URL: {manifest_url}"))?;

    let mut out = AtlConfigs {
        minecraft: value
            .get("minecraft")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        loader: "Vanilla".into(),
        loader_version: String::new(),
        files: Vec::new(),
        configs_zip,
    };
    // The loader: {type, metadata{version}} — "neoforge" capitalizes like
    // the launcher's own loader labels do.
    if let Some(loader) = value.get("loader") {
        let kind = loader
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let version = loader
            .pointer("/metadata/version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let label = match kind.to_ascii_lowercase().as_str() {
            "fabric" => "Fabric",
            "quilt" => "Quilt",
            "neoforge" => "NeoForge",
            "forge" => "Forge",
            _ => "",
        };
        if !label.is_empty() {
            out.loader = label.into();
            out.loader_version = version;
        }
    }
    let push = |row: &Value, default_folder: &str| {
        let file = row.get("file").and_then(Value::as_str)?; // required by the API
        let url = row
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .map(str::to_string)?;
        // `server` rows carry a relative URL; `direct` rows an absolute
        // one. Anything else the API documents is refused.
        let download = row.get("download").and_then(Value::as_str).unwrap_or("direct");
        let server_relative = match download {
            "server" => true,
            "direct" => false,
            other => {
                tracing::warn!("ATLauncher file {file} skipped: download type {other}");
                return None;
            }
        };
        let path = row
            .get("path")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(|p| p.trim_start_matches('.').trim_start_matches('/').to_string())
            .unwrap_or_else(|| format!("{default_folder}/{file}"));
        let md5 = row
            .get("md5")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        Some(AtlFile {
            file: file.to_string(),
            url,
            md5,
            server_relative,
            path,
        })
    };
    // Mods: the client's, and only the required ones — an optional mod
    // is the pack's own suggestion, not its content.
    if let Some(mods) = value.get("mods").and_then(Value::as_array) {
        for row in mods {
            if row.get("client").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            if row.get("optional").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(file) = push(row, "mods") {
                out.files.push(file);
            }
        }
    }
    // Libraries land in the game dir too (the old system packs used them
    // for loader glue).
    if let Some(libraries) = value.get("libraries").and_then(Value::as_array) {
        for row in libraries {
            if row.get("client").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            if let Some(file) = push(row, "mods") {
                out.files.push(file);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn safe_names_strip_to_alphanumeric() {
        assert_eq!(safe_name_of("All The Forge 10"), "AllTheForge10");
        assert_eq!(safe_name_of("Kingdoms Of The Valley"), "KingdomsOfTheValley");
        assert_eq!(safe_name_of("RLCraft"), "RLCraft");
    }

    #[test]
    fn a_pack_page_parses_into_a_catalog_row() {
        let page = json!({
            "data": [{
                "id": 6,
                "name": "All The Forge 10",
                "safeName": "AllTheForge10",
                "description": "A fresh, exciting pack.",
                "versions": [
                    {"version": "v11.3.0hf", "minecraft": "1.21.1",
                     "published": 1765800000, "downloads": 200},
                    {"version": "v11.2.0", "minecraft": "1.21.1",
                     "published": 1763000000, "downloads": 100}
                ]
            }]
        });
        let items = parse_atl_packs(&page);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.id, "AllTheForge10");
        assert_eq!(item.title, "All The Forge 10");
        assert_eq!(item.source, CatalogSource::AtLauncher);
        assert_eq!(item.kind, CatalogKind::Modpack);
        assert_eq!(item.downloads, 300);
        assert_eq!(item.versions, ["v11.3.0hf", "v11.2.0"]);
        assert!(!item.updated_at.is_empty());
        // A pack with no versions is left out.
        let lone = json!({"data": [{"name": "Empty", "safeName": "Empty", "versions": []}]});
        assert!(parse_atl_packs(&lone).is_empty());
    }

    #[test]
    fn a_configs_document_parses_with_its_loader_and_files() {
        let raw = json!({
            "_folamcPack": {"safeName": "PixelmonMod",
                "version": "Pixelmon-1.21.1-9.4.6",
                "url": "https://download.nodecdn.net/containers/atl/packs/PixelmonMod/versions/Pixelmon-1.21.1-9.4.6/Configs.json"},
            "minecraft": "1.21.1",
            "loader": {"type": "neoforge", "metadata": {"version": "21.1.248"}},
            "configs": {"sha1": "c6064c53", "filesize": 46067467},
            "mods": [
                {"name": "Pixelmon", "file": "Pixelmon-1.21.1-9.4.6-universal.jar",
                 "url": "https://download.nodecdn.net/containers/reforged/universal/release/Pixelmon-1.21.1-9.4.6-universal.jar",
                 "download": "direct", "client": true, "optional": false},
                {"name": "Optional", "file": "opt.jar", "url": "https://example.com/opt.jar",
                 "download": "direct", "client": true, "optional": true},
                {"name": "Serverside", "file": "server.jar", "url": "https://example.com/s.jar",
                 "download": "direct", "client": false, "optional": false},
                {"name": "Hosted", "file": "hosted.jar", "url": "fn/hosted.jar",
                 "download": "server", "client": true, "optional": false}
            ]
        });
        let configs = parse_atl_configs(&raw).unwrap();
        assert_eq!(configs.minecraft, "1.21.1");
        assert_eq!(configs.loader, "NeoForge");
        assert_eq!(configs.loader_version, "21.1.248");
        assert_eq!(
            configs.configs_zip,
            "https://download.nodecdn.net/containers/atl/packs/PixelmonMod/versions/Pixelmon-1.21.1-9.4.6/Configs.zip"
        );
        let downloads: Vec<(String, String)> = configs.downloads().collect();
        // The optional and the server-side mods are out; the hosted one
        // gained the download base.
        assert_eq!(downloads.len(), 2);
        assert_eq!(
            downloads[0].1,
            "mods/Pixelmon-1.21.1-9.4.6-universal.jar"
        );
        assert_eq!(
            downloads[0].0,
            "https://download.nodecdn.net/containers/reforged/universal/release/Pixelmon-1.21.1-9.4.6-universal.jar"
        );
        assert_eq!(downloads[1].0, "https://download.nodecdn.net/containers/atl/fn/hosted.jar");
    }

    #[test]
    fn a_configs_document_without_an_origin_is_refused() {
        let raw = json!({"minecraft": "1.21.1", "mods": []});
        assert!(parse_atl_configs(&raw).is_err());
    }
}
