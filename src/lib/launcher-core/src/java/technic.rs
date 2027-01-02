//! Technic Platform packs, through `api.technicpack.net`.
//!
//! Technic has no public pack index — its search endpoint (`/search`,
//! up to fifteen slugs a call) and its per-pack page (`/modpack/<slug>`,
//! which carries the zip URL a launcher downloads) are the whole API
//! (the same reverse-engineered contract Prism and MultiMC use, plus
//! the `build` parameter the platform still requires). So the source
//! is search-driven: Discover's Technic tab searches live, and the
//! featured list on Solder — the official solder's own response —
//! fills the tab when it arrives. A Solder pack (`solder` set on its
//! page) has no single zip; it is reported as unsupported rather than
//! half-installed.
//!
//! The zip itself is a bare instance folder (mods, config, …), which
//! the modpack reader's bare-zip path already extracts.

use anyhow::{bail, Context, Result};
use serde_json::Value;

use crate::java::catalog::{
    self, get_json, CatalogItem, CatalogKind, CatalogSource, LiveSearchResult,
    TECHNIC_INDEX_MAX_AGE, TECHNIC_MODPACKS_FILE,
};

/// The platform's API. Every call carries the `build` parameter — the
/// one from the last launcher to speak to it — or the platform answers
/// 401.
const TECHNIC_API: &str = "https://api.technicpack.net";
const BUILD_PARAM: &str = "402";
/// The official Solder's featured list (a `?include=full` answer with
/// every featured pack on it). Best effort: when it is unreachable the
/// tab still searches.
const SOLDER_FEATURED: &str = "https://solder.technicpack.net/api/modpack/?include=full";

/// The search endpoint: up to 15 slugs for a query.
fn search_url(query: &str) -> String {
    format!("{TECHNIC_API}/search?build={BUILD_PARAM}&q={}", url_escape(query))
}

/// The platform escapes spaces as `+` itself; the rest of the query's
/// characters are left as they come (the API reads them raw).
fn url_escape(query: &str) -> String {
    query.replace(' ', "+")
}

/// The pack's page.
fn pack_url(slug: &str) -> String {
    format!("{TECHNIC_API}/modpack/{slug}?build={BUILD_PARAM}")
}

/// Search the platform live. Blocking — on a runtime of its own; call it
/// from a worker thread (the catalog's live-search door does).
pub fn search_technic_blocking(
    query: &str,
    limit: usize,
) -> Result<LiveSearchResult> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the Technic runtime")?;
    rt.block_on(async {
        let client = catalog::http_client()?;
        let value = get_json(&client, &search_url(query), &[])
            .await
            .map_err(anyhow::Error::msg)?;
        let mut items = parse_technic_search(&value);
        // Search knows the slug and nothing else: the page behind it
        // fills the icon, the game version, the download URL. One page
        // per result, capped at the limit.
        let slugs: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
        for slug in slugs {
            if let Ok(page) = get_json(&client, &pack_url(&slug), &[]).await {
                if let Some(filled) = parse_technic_pack(&page) {
                    if let Some(existing) = items.iter_mut().find(|i| i.id == filled.id) {
                        *existing = filled;
                    }
                }
            }
        }
        items.truncate(limit);
        let total = items.len();
        Ok(LiveSearchResult { items, total })
    })
}

/// The search answer: `{"results": [{"id", "name", "slug", "url"}]}` —
/// the API has also been seen answering a bare array.
pub fn parse_technic_search(value: &Value) -> Vec<CatalogItem> {
    let rows = value
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let slug = row.get("slug").and_then(Value::as_str)?;
            let name = row.get("name").and_then(Value::as_str)?;
            Some(CatalogItem {
                id: slug.to_string(),
                source: CatalogSource::Technic,
                kind: CatalogKind::Modpack,
                title: name.to_string(),
                author: row
                    .get("user")
                    .and_then(Value::as_str)
                    .unwrap_or("Technic")
                    .to_string(),
                description: String::new(),
                icon_url: None,
                downloads: 0,
                follows: 0,
                categories: Vec::new(),
                versions: Vec::new(),
                url: row
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("https://www.technicpack.net/pack/{slug}")),
                created_at: String::new(),
                updated_at: String::new(),
                accent: None,
            })
        })
        .collect()
}

/// The pack's page: `{"slug", "displayName", "url" (the zip), "icon",
/// "minecraft", "version", "solder", "downloads", "runs", "description"}`.
pub fn parse_technic_pack(value: &Value) -> Option<CatalogItem> {
    let data = value.get("modpack").unwrap_or(value);
    let slug = data.get("slug").and_then(Value::as_str)?;
    let name = data
        .get("displayName")
        .and_then(Value::as_str)
        .or_else(|| data.get("name").and_then(Value::as_str))?;
    let game_version = data
        .get("minecraft")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(CatalogItem {
        id: slug.to_string(),
        source: CatalogSource::Technic,
        kind: CatalogKind::Modpack,
        title: name.to_string(),
        author: data
            .get("user")
            .and_then(Value::as_str)
            .unwrap_or("Technic")
            .to_string(),
        description: data
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        icon_url: data
            .pointer("/icon/url")
            .and_then(Value::as_str)
            .map(str::to_string),
        downloads: data.get("downloads").and_then(Value::as_u64).unwrap_or(0),
        follows: 0,
        categories: Vec::new(),
        versions: (!game_version.is_empty())
            .then(|| vec![game_version.clone()])
            .unwrap_or_default(),
        url: format!("https://www.technicpack.net/pack/{slug}"),
        created_at: String::new(),
        updated_at: String::new(),
        accent: None,
    })
}

/// The zip URL a pack installs from (the page's `url` field) — `None`
/// for a Solder pack (assembled by its own server, not downloadable as
/// one archive).
pub fn technic_zip_url(value: &Value) -> Option<String> {
    let data = value.get("modpack").unwrap_or(value);
    let solder = data
        .get("solder")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    if solder.is_some() {
        return None;
    }
    data.get("url")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
}

/// The featured list from the official Solder: every pack's page, as
/// the platform wrote them. Blocking — its own runtime; call from a
/// worker thread. A Solder list that does not arrive leaves the tab to
/// search (the caller decides what that looks like).
pub fn fetch_technic_index() -> Result<Vec<Value>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the Technic runtime")?;
    rt.block_on(fetch_technic_index_with(&catalog::http_client()?, SOLDER_FEATURED))
}

pub async fn fetch_technic_index_with(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<Value>> {
    let run = async {
        let value = get_json(client, url, &[])
            .await
            .map_err(anyhow::Error::msg)
            .context("the Technic featured list could not be fetched")?;
        let slugs: Vec<String> = value
            .get("modpacks")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.get("slug").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut pages = Vec::with_capacity(slugs.len());
        for chunk in slugs.chunks(8) {
            for slug in chunk {
                match get_json(client, &pack_url(slug), &[]).await {
                    Ok(page) => pages.push(page),
                    Err(e) => tracing::warn!("Technic pack {slug} left out: {e}"),
                }
            }
        }
        Ok(pages)
    };
    match tokio::time::timeout(std::time::Duration::from_secs(60), run).await {
        Ok(pages) => pages,
        Err(_) => bail!("the Technic featured list did not finish in 60 s"),
    }
}

/// The cache when it is fresh — younger than [`TECHNIC_INDEX_MAX_AGE`].
pub fn fresh_technic_index() -> Option<Vec<Value>> {
    let raw = catalog::read_text(TECHNIC_MODPACKS_FILE)?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let indexed_at = value
        .pointer("/_folamcIndexedAt")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    if now < indexed_at.saturating_add(TECHNIC_INDEX_MAX_AGE.as_millis() as u64) {
        value
            .get("pages")
            .and_then(Value::as_array)
            .cloned()
            .filter(|pages| !pages.is_empty())
    } else {
        None
    }
}

/// Keep the Solder run's pack pages as the index, stamped with now. The
/// pages are the platform's own answers (not our structs), so a schema
/// drift never corrupts the cache.
pub fn write_technic_index(pages: &[Value]) -> Result<()> {
    let value = serde_json::json!({
        "_folamcIndexedAt": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|t| t.as_millis() as u64)
            .unwrap_or(0),
        "pages": pages,
    });
    catalog::write_json(TECHNIC_MODPACKS_FILE, &value)
}

/// The cached pages into catalog rows.
pub fn parse_technic_packs(pages: &[Value]) -> Vec<CatalogItem> {
    pages.iter().filter_map(parse_technic_pack).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_search_answer_parses_into_rows() {
        let raw = json!({"results": [
            {"id": "559590", "name": "Tekkit", "slug": "tekkit-main", "url": "https://www.technicpack.net/pack/tekkit-main"},
            {"id": "2", "name": "Hexxit", "slug": "hexxit", "url": "https://www.technicpack.net/pack/hexxit"}
        ]});
        let items = parse_technic_search(&raw);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "tekkit-main");
        assert_eq!(items[0].title, "Tekkit");
        assert_eq!(items[0].source, CatalogSource::Technic);
        assert_eq!(items[0].kind, CatalogKind::Modpack);
        // A bare array is also an accepted shape.
        let bare = json!([{"name": "Bare", "slug": "bare", "id": "3"}]);
        assert_eq!(parse_technic_search(&bare).len(), 1);
    }

    #[test]
    fn a_pack_page_parses_and_its_zip_url_comes_through() {
        let raw = json!({"modpack": {
            "slug": "tekkit-main", "displayName": "Tekkit", "user": "Technic",
            "url": "https://servers.technicpack.net/Technic/servers/tekkitmain/ModPack.zip",
            "icon": {"url": "https://cdn.technicpack.net/1/icon.png"},
            "minecraft": "1.2.5", "version": "1.2.5", "solder": null,
            "downloads": 5000000, "runs": 2000000
        }});
        let item = parse_technic_pack(&raw).unwrap();
        assert_eq!(item.id, "tekkit-main");
        assert_eq!(item.title, "Tekkit");
        assert_eq!(item.downloads, 5_000_000);
        assert_eq!(
            technic_zip_url(&raw).as_deref(),
            Some("https://servers.technicpack.net/Technic/servers/tekkitmain/ModPack.zip")
        );
    }

    #[test]
    fn a_solder_pack_has_no_single_zip() {
        let raw = json!({"modpack": {
            "slug": "solder-pack", "displayName": "Soldered", "solder": "http://somes.solder.io/",
            "url": ""
        }});
        assert!(parse_technic_pack(&raw).is_some());
        assert_eq!(technic_zip_url(&raw), None);
    }

    #[test]
    fn spaces_escape_to_plus_for_the_search_url() {
        assert_eq!(
            search_url("attack of the b-team"),
            "https://api.technicpack.net/search?build=402&q=attack+of+the+b-team"
        );
    }
}
