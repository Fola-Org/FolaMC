//! FTB (Feed The Beast) modpacks, through modpacks.ch's public API —
//! the key-less one every third-party launcher reads.
//!
//! The API has three documents:
//!
//! | Request | Document |
//! | :-- | :-- |
//! | `GET /public/modpack/all` | every pack's id (`{"packs":[…],"status":"success"}`) |
//! | `GET /public/modpack/{id}` | a pack page: name, synopsis, description, authors, tags, art, `installs`, `plays`, `versions[]` |
//! | `GET /public/modpack/{id}/{version}` | a version manifest: `files[]` with `url`/`sha1`/`path`, and `targets` |
//!
//! There is no search endpoint, so FTB search is a local index over the
//! pack pages: every page is fetched once, kept as one file under the
//! catalog's data folder and searched in memory (see `search_ftb_blocking`).
//! Each version carries its `targets` — the game, the modloader and the
//! Java runtime it wants — which is how a pack names its game version and
//! loader.
//!
//! The pure half comes first — the constants and the parsers, which a
//! fixture pins field by field without the network. Below them lives the
//! index: the fetch (every pack page, eight at a time, in one 90 s run),
//! the cache file it is kept as, and the local search over it.

use anyhow::{bail, Context, Result};
use futures_util::future::join_all;
use serde_json::Value;
use std::cmp::Ordering;
use std::time::Duration;

use super::catalog::{
    self, CatalogItem, CatalogKind, CatalogSource, LiveSearchResult, FTB_INDEX_MAX_AGE,
    FTB_MODPACKS_FILE,
};

/// The public API's base URL.
pub const FTB_API: &str = "https://api.modpacks.ch/public";

/// Every pack's id, in the API's order (newest first).
pub fn ftb_all_url() -> String {
    format!("{FTB_API}/modpack/all")
}

/// A pack page.
pub fn ftb_pack_url_api(id: u64) -> String {
    format!("{FTB_API}/modpack/{id}")
}

/// A version manifest.
pub fn ftb_version_url_api(pack_id: u64, version_id: u64) -> String {
    format!("{FTB_API}/modpack/{pack_id}/{version_id}")
}

/// A pack's page on the web — where "Open project" goes.
pub fn ftb_pack_page(pack_id: u64) -> String {
    format!("https://www.feed-the-beast.com/modpacks/{pack_id}")
}

/// The file a pack's version manifest is kept as while the install runs:
/// the manifest's own JSON, named so the installer can tell it apart.
pub const FTB_PACK_EXTENSION: &str = "ftbpack";

/// What a version targets: the game, the modloader and the Java runtime
/// it wants, plus the memory its specs ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FtbTargets {
    /// The Minecraft version, as the target names it ("1.21.1").
    pub game_version: String,
    /// The modloader's name as the API spells it ("neoforge", "forge",
    /// "fabric", "quilt"); empty for a pack without one.
    pub loader_name: String,
    /// The modloader's version ("21.1.51").
    pub loader_version: String,
    /// The Java runtime the pack wants ("21.0.4+7-LTS"); empty when the
    /// pack does not say.
    pub java_version: String,
    pub min_memory_mb: u64,
    pub recommended_memory_mb: u64,
}

impl FtbTargets {
    /// Read the targets out of a version's `targets` array (each entry
    /// has `name`, `version` and `type`: `game`, `modloader` or
    /// `runtime`) and the memory out of its `specs`.
    pub fn parse(targets: Option<&Value>, specs: Option<&Value>) -> Self {
        let mut out = Self::default();
        if let Some(list) = targets.and_then(Value::as_array) {
            for target in list {
                let name = str_field(target, "name");
                let version = str_field(target, "version");
                match name.as_str() {
                    "minecraft" => out.game_version = version,
                    "neoforge" | "forge" | "fabric" | "quilt" => {
                        out.loader_name = name;
                        out.loader_version = version;
                    }
                    "java" => out.java_version = version,
                    _ => {}
                }
            }
        }
        if let Some(specs) = specs {
            out.min_memory_mb = u64_field(specs, "minimum");
            out.recommended_memory_mb = u64_field(specs, "recommended");
        }
        out
    }

    /// The modloader in the instance's labels ("NeoForge", "Forge",
    /// "Fabric", "Quilt"); empty when the pack has none.
    pub fn loader_label(&self) -> &str {
        ftb_loader_label(&self.loader_name)
    }
}

/// The instance's label for a modloader the API names; empty for none.
pub fn ftb_loader_label(api_name: &str) -> &str {
    match api_name {
        "neoforge" => "NeoForge",
        "forge" => "Forge",
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        _ => "",
    }
}

/// One file of a version manifest. A directory is an entry with no `url`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtbFile {
    /// The folder the file goes under, as the API writes it ("./mods",
    /// "./config/Mekanism"); a file whose path is its whole name carries
    /// that here instead. The destination is [`ftb_file_dest`] of this and
    /// `name`.
    pub path: String,
    /// The file's own name ("jei-1.21-19.8.2.99.jar"); empty for a
    /// directory entry.
    pub name: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
    pub optional: bool,
    pub clientonly: bool,
    pub serveronly: bool,
}

/// A version manifest: what `GET /modpack/{id}/{version}` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtbVersionManifest {
    /// The version's own id (the `{version}` in the request).
    pub id: u64,
    /// The pack it belongs to.
    pub parent: u64,
    pub name: String,
    pub targets: FtbTargets,
    pub files: Vec<FtbFile>,
}

impl FtbVersionManifest {
    /// The files a player's instance needs: not server-only, and not a
    /// directory (an entry with no url — the files inside it name their
    /// own paths). Optional files stay in: the installer offers them the
    /// way the FTB app does, by installing them unless the player says
    /// otherwise.
    pub fn client_files(&self) -> Vec<&FtbFile> {
        self.files
            .iter()
            .filter(|file| !file.serveronly && !file.url.is_empty())
            .collect()
    }
}

/// One version of a pack, as the pack page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtbVersion {
    pub id: u64,
    pub name: String,
    /// "release", "beta" or "alpha" as the API names it.
    pub kind: String,
    pub targets: FtbTargets,
    /// Epoch seconds.
    pub updated: u64,
}

/// The pack list: `/modpack/all`'s `packs` array.
pub fn parse_ftb_all(value: &Value) -> Vec<u64> {
    value
        .get("packs")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|id| {
                    id.as_u64()
                        .or_else(|| id.as_str().and_then(|s| s.parse().ok()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A pack page as a catalog item. `None` when the page is not a pack the
/// launcher may show: a private one, or an error document.
pub fn parse_ftb_pack(value: &Value) -> Option<CatalogItem> {
    if value.get("status").and_then(Value::as_str) == Some("error") {
        return None;
    }
    if value.get("private").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = value.get("id").and_then(Value::as_u64)?;
    let title = str_field(value, "name");
    if title.is_empty() {
        return None;
    }
    let author = value
        .get("authors")
        .and_then(Value::as_array)
        .map(|authors| {
            authors
                .iter()
                .map(|a| str_field(a, "name"))
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let categories = value
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .map(|tag| str_field(tag, "name"))
                .filter(|name| !name.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // The square art is the icon; the splash is the page's backdrop.
    let icon_url = value
        .get("art")
        .and_then(Value::as_array)
        .and_then(|art| {
            art.iter()
                .find(|piece| str_field(piece, "type") == "square")
                .or_else(|| art.first())
        })
        .map(|piece| str_field(piece, "url"))
        .filter(|url| !url.is_empty());
    // Every version names its game version; the distinct ones, newest
    // version first, are what the version pickers offer.
    let mut versions: Vec<String> = Vec::new();
    for version in parse_ftb_versions(value) {
        if !version.targets.game_version.is_empty()
            && !versions.contains(&version.targets.game_version)
        {
            versions.push(version.targets.game_version);
        }
    }
    Some(CatalogItem {
        id: id.to_string(),
        source: CatalogSource::Ftb,
        kind: CatalogKind::Modpack,
        title,
        author,
        description: str_field(value, "synopsis"),
        icon_url,
        downloads: u64_field(value, "installs"),
        follows: u64_field(value, "plays"),
        categories,
        versions,
        url: ftb_pack_page(id),
        created_at: epoch_seconds_field(value, "released"),
        updated_at: epoch_seconds_field(value, "updated"),
        accent: None,
    })
}

/// The pack page's `versions` array, newest first by `updated`.
pub fn parse_ftb_versions(value: &Value) -> Vec<FtbVersion> {
    let mut out: Vec<FtbVersion> = value
        .get("versions")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|version| {
                    let id = version.get("id").and_then(Value::as_u64)?;
                    Some(FtbVersion {
                        id,
                        name: str_field(version, "name"),
                        kind: str_field(version, "type"),
                        targets: FtbTargets::parse(version.get("targets"), version.get("specs")),
                        updated: u64_field(version, "updated"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
    out
}

/// A version manifest. Errors when the document is not a manifest (an
/// error page, or a version the pack does not have).
pub fn parse_ftb_version(value: &Value) -> Result<FtbVersionManifest> {
    if value.get("status").and_then(Value::as_str) == Some("error") {
        bail!("modpacks.ch: {}", str_field(value, "message"));
    }
    let id = value
        .get("id")
        .and_then(Value::as_u64)
        .context("the version manifest has no id")?;
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|file| FtbFile {
                    path: str_field(file, "path"),
                    name: str_field(file, "name"),
                    url: str_field(file, "url"),
                    sha1: str_field(file, "sha1"),
                    size: u64_field(file, "size"),
                    optional: flag_field(file, "optional"),
                    clientonly: flag_field(file, "clientonly"),
                    serveronly: flag_field(file, "serveronly"),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(FtbVersionManifest {
        id,
        parent: u64_field(value, "parent"),
        name: str_field(value, "name"),
        targets: FtbTargets::parse(value.get("targets"), value.get("specs")),
        files,
    })
}

/// A manifest path as the instance's game folder wants it: no leading
/// `./`, no leading slash, and no `..` segment (such a path is kept as it
/// is so the installer's own safe-join refuses it, never rewritten).
pub fn ftb_file_path(path: &str) -> String {
    let trimmed = path.trim();
    let trimmed = trimmed
        .strip_prefix("./")
        .or_else(|| trimmed.strip_prefix('/'))
        .unwrap_or(trimmed);
    let mut out = String::new();
    for (index, segment) in trimmed.split('/').enumerate() {
        if segment.is_empty() {
            continue;
        }
        if index > 0 {
            out.push('/');
        }
        out.push_str(segment);
    }
    out
}

/// Where a manifest row lands under the instance's game folder. The API
/// names the folder in `path` and the file in `name`
/// (`"./config/Mekanism"` + `"generators.toml"`); a row whose path already
/// ends in its own name is taken as it is, and a row with no name keeps its
/// path (a directory, which the installer never downloads). Both halves are
/// normalised by [`ftb_file_path`], and the installer's safe-join still
/// refuses a `..` that survives here.
pub fn ftb_file_dest(path: &str, name: &str) -> String {
    let folder = ftb_file_path(path);
    let file = ftb_file_path(name);
    if file.is_empty() || folder == file || folder.ends_with(&format!("/{file}")) {
        return folder;
    }
    if folder.is_empty() {
        return file;
    }
    format!("{folder}/{file}")
}

fn str_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn u64_field(value: &Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0)
}

fn flag_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// modpacks.ch writes epoch seconds; the catalog sorts and displays
/// RFC-3339, the same as the other two sources.
fn epoch_seconds_field(value: &Value, key: &str) -> String {
    let seconds = value
        .get(key)
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0);
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

/// Every page that parses as a public pack, as catalog items; the rest
/// (a private pack, an error document) is left out.
pub fn parse_ftb_packs(pages: &[Value]) -> Vec<CatalogItem> {
    pages.iter().filter_map(parse_ftb_pack).collect()
}

// ─── The index ─────────────────────────────────────────────────────────────
//
// The API has no search, so the launcher keeps every pack page in one
// file under the catalog's data folder and searches that. Building it is
// one run: the pack list, then every page, eight at a time.

/// How many pack pages are asked for at once. The API is public and
/// key-less; eight at a time finishes its ninety-odd packs in a dozen
/// rounds without pressing on it.
const PAGES_AT_ONCE: usize = 8;

/// The whole run — the pack list and every page — gives up after this, so
/// a connection that stalls never holds the startup fetch (or a search
/// refreshing the index) for longer.
const INDEX_TIMEOUT: Duration = Duration::from_secs(90);

/// Every pack page, in the API's order. The pack list has to arrive; a
/// page that does not — a failed request, a private pack, an error
/// document — is left out with a warning, because one missing pack must
/// not cost the launcher the other ninety.
pub async fn fetch_ftb_index_with(client: &reqwest::Client, base: &str) -> Result<Vec<Value>> {
    let run = async {
        let list = catalog::get_json(client, &format!("{base}/modpack/all"), &[])
            .await
            .map_err(anyhow::Error::msg)
            .context("the FTB pack list could not be fetched")?;
        let ids = parse_ftb_all(&list);
        let mut pages = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(PAGES_AT_ONCE) {
            let fetched = join_all(chunk.iter().map(|id| async move {
                let page = catalog::get_json(client, &format!("{base}/modpack/{id}"), &[]).await;
                (*id, page)
            }))
            .await;
            for (id, outcome) in fetched {
                // Only a page that parses as a public pack is kept.
                let kept = outcome.and_then(|page| match parse_ftb_pack(&page) {
                    Some(_) => Ok(page),
                    None => Err("the page is private or not a pack".to_string()),
                });
                match kept {
                    Ok(page) => pages.push(page),
                    Err(reason) => {
                        tracing::warn!("FTB pack {id} left out of the index: {reason}")
                    }
                }
            }
        }
        Ok(pages)
    };
    match tokio::time::timeout(INDEX_TIMEOUT, run).await {
        Ok(pages) => pages,
        Err(_) => bail!(
            "the FTB index did not finish in {} s",
            INDEX_TIMEOUT.as_secs()
        ),
    }
}

/// The live index from modpacks.ch: every pack page. Blocking, on a
/// runtime of its own — call it from a worker thread.
pub fn fetch_ftb_index() -> Result<Vec<Value>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building the FTB index runtime")?;
    rt.block_on(async {
        let client = catalog::http_client()?;
        fetch_ftb_index_with(&client, FTB_API).await
    })
}

/// The cached index: its pack pages and the moment they were indexed
/// (epoch ms). `None` when no index has been written yet, or the file is
/// not one — a search then fetches a fresh index instead.
pub fn load_ftb_index() -> Option<(Vec<Value>, u64)> {
    let value = catalog::read_json(FTB_MODPACKS_FILE)?;
    let pages = value.get("packs")?.as_array()?.clone();
    let indexed_at = value
        .get("indexed_at")
        .and_then(Value::as_u64)
        // A file without a stamp counts as the oldest there is.
        .unwrap_or(0);
    Some((pages, indexed_at))
}

/// Keep `pages` as the index, stamped with the current time. The file is
/// written whole: the document lands beside the index under a temporary
/// name and is renamed over it, so a reader never sees half of it.
pub fn write_ftb_index(pages: &[Value]) -> Result<()> {
    let value = serde_json::json!({
        "indexed_at": now_ms(),
        "packs": pages,
    });
    let path = catalog::html_file(FTB_MODPACKS_FILE)?;
    let body = format!("{}\n", serde_json::to_string_pretty(&value)?);
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path)
        .with_context(|| format!("moving {} over {}", tmp.display(), path.display()))?;
    Ok(())
}

/// The cache when it is fresh — younger than [`FTB_INDEX_MAX_AGE`] — and
/// `None` when there is none or it has grown stale.
pub fn fresh_ftb_index() -> Option<Vec<Value>> {
    let (pages, indexed_at) = load_ftb_index()?;
    (!ftb_index_is_stale(indexed_at, now_ms())).then_some(pages)
}

/// One index build at a time. The startup job and a first search can both
/// want the index, and two builds would fetch the same ninety pages and
/// write the same file at once.
static INDEX_BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Hold the index build: call before reading the cache with the thought of
/// fetching, and keep the guard until the new index is written.
pub(crate) fn lock_index_build() -> std::sync::MutexGuard<'static, ()> {
    INDEX_BUILD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Set by an explicit "Fetch again": the next startup job refreshes the
/// index even when the cache is fresh.
static REFRESH_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ask for the index to be fetched again on the next catalog job,
/// whatever the cache's age.
pub fn request_ftb_refresh() {
    REFRESH_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn take_refresh_request() -> bool {
    REFRESH_REQUESTED.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Whether an index indexed at `indexed_at` (epoch ms) is older than
/// [`FTB_INDEX_MAX_AGE`] at `now`. A stamp from the future — the clock
/// moved back — counts as fresh.
fn ftb_index_is_stale(indexed_at: u64, now: u64) -> bool {
    now.saturating_sub(indexed_at) > FTB_INDEX_MAX_AGE.as_millis() as u64
}

fn now_ms() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0)
}

/// The index a search reads. A fresh cache is the index; a missing or
/// stale one is fetched again and becomes the new cache. When that fetch
/// fails, a stale cache is still searched (with a warning — an offline
/// launcher keeps listing its packs); with no cache at all, the fetch's
/// error is the search's.
fn ftb_index_to_search() -> Result<(Vec<Value>, u64)> {
    // Held through the decision and the fetch, so a second search that
    // arrives meanwhile finds the index the first one wrote.
    let _build = lock_index_build();
    match load_ftb_index() {
        Some(cached) if !ftb_index_is_stale(cached.1, now_ms()) => Ok(cached),
        cached => match fetch_ftb_index() {
            Ok(pages) => {
                // The pages are in hand either way; a cache that cannot be
                // written only costs the next search a fresh fetch.
                if let Err(err) = write_ftb_index(&pages) {
                    tracing::warn!("the FTB index could not be cached: {err:#}");
                }
                Ok((pages, now_ms()))
            }
            Err(err) => match cached {
                Some(stale) => {
                    tracing::warn!(
                        "the FTB index could not be refreshed; searching the stale one: {err:#}"
                    );
                    Ok(stale)
                }
                None => {
                    Err(err.context("FTB's pack index is not cached yet and could not be fetched"))
                }
            },
        },
    }
}

/// The order an empty FTB query lists the packs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtbSort {
    /// Most installed first.
    Installs,
    /// Most played first.
    Plays,
    /// Most recently updated first.
    Updated,
    /// By name.
    Name,
}

/// Search FTB's packs in the local index. Blocking, and meant for a worker
/// thread: a missing or day-old index is fetched again here.
///
/// A pack matches when every word of the query is found somewhere on its
/// page, and the packs are returned best first: each word scores 4 at the
/// start of the pack's name, 2 elsewhere in the name, 1 in a tag or an
/// author and 0 in the synopsis alone, the scores are summed, and equal
/// scores go by plays, then name. An empty query lists every pack in
/// `sort` order instead. `total` counts the matches before `limit`
/// truncates them.
pub fn search_ftb_blocking(query: &str, limit: usize, sort: FtbSort) -> Result<LiveSearchResult> {
    let (pages, _) = ftb_index_to_search()?;
    let words = ftb_words(query);
    let mut ranked = rank_ftb_packs(&pages, &words);
    // A query has ranked the packs; only the plain listing follows the sort.
    if words.is_empty() {
        ranked.sort_by(|a, b| ftb_sort_cmp(&a.2, &b.2, sort));
    }
    let total = ranked.len();
    let items = ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect();
    Ok(LiveSearchResult { items, total })
}

/// The query's words, lowercased; the index is searched for each of them.
fn ftb_words(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|word| word.to_lowercase())
        .collect()
}

/// The packs matching every word, best first — `search_ftb_blocking` has
/// the score. The tuple is `(score, plays, item)`; `plays` breaks ties.
/// With no words every public pack is returned, scored 0.
fn rank_ftb_packs(pages: &[Value], words: &[String]) -> Vec<(u64, u64, CatalogItem)> {
    let mut ranked: Vec<(u64, u64, CatalogItem)> = pages
        .iter()
        .filter_map(parse_ftb_pack)
        .filter_map(|item| {
            let mut score = 0;
            for word in words {
                score += ftb_word_score(&item, word)?;
            }
            Some((score, item.follows, item))
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| ftb_name_cmp(&a.2.title, &b.2.title))
    });
    ranked
}

/// Where a word matches a pack, as its score: the start of the name, the
/// name, a tag or an author, the synopsis — the best match alone counts.
/// `None` when the word matches nowhere.
fn ftb_word_score(item: &CatalogItem, word: &str) -> Option<u64> {
    let name = item.title.to_lowercase();
    if name.starts_with(word) {
        return Some(4);
    }
    if name.contains(word) {
        return Some(2);
    }
    if item
        .categories
        .iter()
        .any(|tag| tag.to_lowercase().contains(word))
        || item.author.to_lowercase().contains(word)
    {
        return Some(1);
    }
    item.description.to_lowercase().contains(word).then_some(0)
}

/// Names in list order: case-insensitively, then exactly, so two names
/// that differ only in case still have a stable order.
fn ftb_name_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// The order `sort` lists two packs in; every order but `Name` falls back
/// to the name.
fn ftb_sort_cmp(a: &CatalogItem, b: &CatalogItem, sort: FtbSort) -> Ordering {
    let by_name = || ftb_name_cmp(&a.title, &b.title);
    match sort {
        FtbSort::Installs => b.downloads.cmp(&a.downloads).then_with(by_name),
        FtbSort::Plays => b.follows.cmp(&a.follows).then_with(by_name),
        FtbSort::Updated => ftb_updated_ts(&b.updated_at)
            .cmp(&ftb_updated_ts(&a.updated_at))
            .then_with(by_name),
        FtbSort::Name => ftb_name_cmp(&a.title, &b.title),
    }
}

/// An RFC-3339 date as epoch seconds; a date the source left empty (or
/// wrote oddly) sorts as the oldest.
fn ftb_updated_ts(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|date| date.timestamp())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALL: &str = include_str!("../../tests/fixtures/ftb/all.json");
    const PACK: &str = include_str!("../../tests/fixtures/ftb/pack-126.json");
    const FORGE_PACK: &str = include_str!("../../tests/fixtures/ftb/pack-forge-122.json");
    const VERSION: &str = include_str!("../../tests/fixtures/ftb/version-126-12482.json");

    #[test]
    fn the_pack_list_is_every_id() {
        let value: Value = serde_json::from_str(ALL).unwrap();
        assert_eq!(
            parse_ftb_all(&value),
            vec![126, 125, 124, 123, 122, 121, 105, 104, 103, 102, 101, 100]
        );
        assert_eq!(parse_ftb_all(&json!({})), Vec::<u64>::new());
    }

    #[test]
    fn a_pack_page_becomes_a_catalog_item_with_every_field() {
        let value: Value = serde_json::from_str(PACK).unwrap();
        let item = parse_ftb_pack(&value).expect("a public pack page parses");
        assert_eq!(item.id, "126");
        assert_eq!(item.source, CatalogSource::Ftb);
        assert_eq!(item.kind, CatalogKind::Modpack);
        assert_eq!(item.title, "FTB Presents Direwolf20 1.21");
        assert_eq!(item.author, "FTB Team");
        assert_eq!(
            item.description,
            "Join Direwolf20 for an immersive Minecraft journey set in the minecraft 1.21 mod ecosystem. Brought to you by an FTB and Direwolf20 collaboration!"
        );
        assert_eq!(
            item.icon_url.as_deref(),
            Some("https://apps.modpacks.ch/modpacks/art/115/logo.png")
        );
        assert_eq!(item.url, "https://www.feed-the-beast.com/modpacks/126");
        assert_eq!(item.downloads, 47175);
        assert_eq!(item.follows, 239118);
        assert_eq!(
            item.categories,
            [
                "Magic",
                "Exploration",
                "Tech",
                "Kitchen",
                "Sink",
                "NeoForge",
                "1.21",
                "FTB"
            ]
        );
        // Every version of this pack is 1.21.1, so the picker offers one.
        assert_eq!(item.versions, ["1.21.1"]);
        assert_eq!(item.created_at, "2024-08-29T22:51:08+00:00");
        assert_eq!(item.updated_at, "2024-08-29T21:51:08+00:00");
    }

    #[test]
    fn a_forge_pack_names_forge_and_its_game_version() {
        let value: Value = serde_json::from_str(FORGE_PACK).unwrap();
        let item = parse_ftb_pack(&value).expect("a public pack page parses");
        assert_eq!(item.id, "122");
        assert_eq!(item.title, "FTB Builders Paradise 2");
        let newest = parse_ftb_versions(&value).remove(0);
        assert_eq!(newest.targets.game_version, "1.20.1");
        assert_eq!(newest.targets.loader_name, "forge");
        assert_eq!(newest.targets.loader_version, "47.2.23");
        assert_eq!(newest.targets.loader_label(), "Forge");
        assert_eq!(newest.targets.java_version, "17.0.10+7");
    }

    #[test]
    fn a_private_pack_or_an_error_page_is_no_item() {
        assert!(
            parse_ftb_pack(&json!({"status": "error", "message": "Modpack id not valid."}))
                .is_none()
        );
        let mut private: Value = serde_json::from_str(PACK).unwrap();
        private["private"] = json!(true);
        assert!(parse_ftb_pack(&private).is_none());
        assert!(parse_ftb_pack(&json!({"name": "no id"})).is_none());
    }

    #[test]
    fn the_versions_are_newest_first_with_their_targets() {
        let value: Value = serde_json::from_str(PACK).unwrap();
        let versions = parse_ftb_versions(&value);
        assert_eq!(versions.len(), 8);
        assert_eq!(versions[0].name, "1.4.1");
        assert_eq!(versions[0].id, 12599);
        assert_eq!(versions[0].kind, "release");
        assert_eq!(versions[0].targets.game_version, "1.21.1");
        assert_eq!(versions[0].targets.loader_label(), "NeoForge");
        assert_eq!(versions[0].targets.recommended_memory_mb, 6144);
        assert_eq!(versions[0].targets.min_memory_mb, 4096);
        assert_eq!(versions[7].name, "1.0.0");
    }

    #[test]
    fn a_version_manifest_lists_the_client_files() {
        let value: Value = serde_json::from_str(VERSION).unwrap();
        let manifest = parse_ftb_version(&value).expect("a manifest parses");
        assert_eq!(manifest.id, 12482);
        assert_eq!(manifest.parent, 126);
        assert_eq!(manifest.name, "1.0.0");
        assert_eq!(manifest.targets.game_version, "1.21.1");
        assert_eq!(manifest.targets.loader_label(), "NeoForge");
        assert_eq!(manifest.targets.loader_version, "21.1.51");
        assert_eq!(manifest.files.len(), 6);
        let client: Vec<&FtbFile> = manifest.client_files();
        // The directory (no url) and the server-only file are out; the
        // optional file stays in.
        assert_eq!(client.len(), 4);
        assert!(client
            .iter()
            .all(|file| !file.url.is_empty() && !file.serveronly));
        assert!(client.iter().any(|file| file.optional));
        assert!(!manifest.files.iter().any(|file| file.clientonly));
        let first = &client[0];
        assert_eq!(first.path, "./config/CoroUtil");
        assert_eq!(first.name, "General.toml");
        assert_eq!(
            ftb_file_dest(&first.path, &first.name),
            "config/CoroUtil/General.toml"
        );
        assert_eq!(first.sha1, "3bd7d98616d2c4ff4ee7c8e12257bf7e5891d955");
        assert_eq!(first.size, 121);
    }

    #[test]
    fn an_error_document_is_not_a_manifest() {
        let err =
            parse_ftb_version(&json!({"status": "error", "message": "Modpack id not valid."}))
                .expect_err("an error page is refused");
        assert!(err.to_string().contains("Modpack id not valid."));
        assert!(parse_ftb_version(&json!({"name": "1.0.0"})).is_err());
    }

    #[test]
    fn manifest_paths_lose_the_dot_slash_and_keep_their_shape() {
        assert_eq!(ftb_file_path("./config/CoroUtil"), "config/CoroUtil");
        assert_eq!(ftb_file_path("./mods/jei.jar"), "mods/jei.jar");
        assert_eq!(ftb_file_path("/mods//jei.jar"), "mods/jei.jar");
        assert_eq!(ftb_file_path("./"), "");
        assert_eq!(ftb_file_path("./../escape"), "../escape");
    }

    #[test]
    fn a_manifest_row_lands_in_its_folder_under_its_own_name() {
        // The API's real shape: the folder in `path`, the file in `name`.
        assert_eq!(
            ftb_file_dest("./config/Mekanism", "generators.toml"),
            "config/Mekanism/generators.toml"
        );
        assert_eq!(ftb_file_dest("./mods", "jei-1.21.jar"), "mods/jei-1.21.jar");
        // A row whose path already is the file, with or without the name repeated.
        assert_eq!(ftb_file_dest("./mods/jei.jar", "jei.jar"), "mods/jei.jar");
        assert_eq!(ftb_file_dest("./mods/jei.jar", ""), "mods/jei.jar");
        // A file at the root, and a directory entry.
        assert_eq!(
            ftb_file_dest("./", "server.properties"),
            "server.properties"
        );
        assert_eq!(ftb_file_dest("./config/", ""), "config");
        // A name that tries to climb stays visible for the installer's safe-join to refuse.
        assert_eq!(
            ftb_file_dest("./mods", "../escape.jar"),
            "mods/../escape.jar"
        );
    }

    #[test]
    fn the_loader_labels_and_the_urls() {
        assert_eq!(ftb_loader_label("neoforge"), "NeoForge");
        assert_eq!(ftb_loader_label("fabric"), "Fabric");
        assert_eq!(ftb_loader_label("quilt"), "Quilt");
        assert_eq!(ftb_loader_label("something"), "");
        assert_eq!(ftb_all_url(), "https://api.modpacks.ch/public/modpack/all");
        assert_eq!(
            ftb_pack_url_api(126),
            "https://api.modpacks.ch/public/modpack/126"
        );
        assert_eq!(
            ftb_version_url_api(126, 12482),
            "https://api.modpacks.ch/public/modpack/126/12482"
        );
        assert_eq!(
            ftb_pack_page(126),
            "https://www.feed-the-beast.com/modpacks/126"
        );
    }

    // ── The index's search ──

    /// The fixture's page under another name and play count: packs that
    /// differ only where the ranking looks.
    fn pack_named(name: &str, plays: u64) -> Value {
        let mut page: Value = serde_json::from_str(PACK).unwrap();
        page["name"] = json!(name);
        page["plays"] = json!(plays);
        page
    }

    fn three_packs() -> Vec<Value> {
        vec![
            pack_named("FTB Inter Actions", 100),
            // The most played of the three: only its name can keep it last.
            pack_named("Sky Factory 5", 900),
            pack_named("FTB Presents Direwolf20 1.21", 300),
        ]
    }

    fn words(query: &str) -> Vec<String> {
        ftb_words(query)
    }

    fn titles(ranked: &[(u64, u64, CatalogItem)]) -> Vec<&str> {
        ranked
            .iter()
            .map(|(_, _, item)| item.title.as_str())
            .collect()
    }

    #[test]
    fn the_query_ftb_ranks_the_ftb_packs_above_sky_factory() {
        let ranked = rank_ftb_packs(&three_packs(), &words("ftb"));
        assert_eq!(
            titles(&ranked),
            [
                "FTB Presents Direwolf20 1.21",
                "FTB Inter Actions",
                "Sky Factory 5"
            ]
        );
        // Both FTB names start with the word; the more played one leads.
        assert_eq!((ranked[0].0, ranked[0].1), (4, 300));
        assert_eq!((ranked[1].0, ranked[1].1), (4, 100));
        // Sky Factory matches only through the fixture's "FTB" tag, and
        // its plays cannot lift a tag above a name.
        assert_eq!((ranked[2].0, ranked[2].1), (1, 900));
    }

    #[test]
    fn a_name_that_starts_with_the_word_outranks_one_that_merely_contains_it() {
        let pages = vec![
            pack_named("Sky Factory 5 FTB", 900),
            pack_named("FTB Inter Actions", 100),
        ];
        let ranked = rank_ftb_packs(&pages, &words("FTB"));
        assert_eq!(titles(&ranked), ["FTB Inter Actions", "Sky Factory 5 FTB"]);
        assert_eq!(ranked[0].0, 4);
        assert_eq!(ranked[1].0, 2);
    }

    #[test]
    fn one_word_matches_through_the_name_and_another_through_a_tag() {
        let ranked = rank_ftb_packs(&three_packs(), &words("Sky  NeoForge"));
        assert_eq!(titles(&ranked), ["Sky Factory 5"]);
        assert_eq!(ranked[0].0, 4 + 1);
    }

    #[test]
    fn a_word_that_matches_nowhere_leaves_no_pack() {
        assert!(rank_ftb_packs(&three_packs(), &words("sky zilch")).is_empty());
        assert!(rank_ftb_packs(&three_packs(), &words("zilch")).is_empty());
    }

    #[test]
    fn the_synopsis_and_an_author_match_without_outranking_a_name() {
        // "direwolf" is in every page's synopsis (the fixture's) and in
        // one name; the synopsis-only packs go by plays.
        let ranked = rank_ftb_packs(&three_packs(), &words("direwolf"));
        assert_eq!(
            titles(&ranked),
            [
                "FTB Presents Direwolf20 1.21",
                "Sky Factory 5",
                "FTB Inter Actions"
            ]
        );
        assert_eq!(ranked[0].0, 2);
        assert_eq!((ranked[1].0, ranked[1].1), (0, 900));
        assert_eq!((ranked[2].0, ranked[2].1), (0, 100));
        // Every page's author is "FTB Team": a tag-level match all round.
        let ranked = rank_ftb_packs(&three_packs(), &words("team"));
        assert_eq!(
            titles(&ranked),
            [
                "Sky Factory 5",
                "FTB Presents Direwolf20 1.21",
                "FTB Inter Actions"
            ]
        );
        assert!(ranked.iter().all(|(score, _, _)| *score == 1));
    }

    #[test]
    fn an_empty_query_ranks_every_pack_by_plays() {
        let ranked = rank_ftb_packs(&three_packs(), &[]);
        assert_eq!(
            titles(&ranked),
            [
                "Sky Factory 5",
                "FTB Presents Direwolf20 1.21",
                "FTB Inter Actions"
            ]
        );
        assert!(ranked.iter().all(|(score, _, _)| *score == 0));
        // A private page is never a result.
        let mut pages = three_packs();
        let mut private = pack_named("FTB Private Pack", 9_000);
        private["private"] = json!(true);
        pages.push(private);
        assert_eq!(rank_ftb_packs(&pages, &words("private")).len(), 0);
    }

    #[test]
    fn the_sort_orders_the_listing() {
        let mut pages = three_packs();
        // One pack updated a day later than the fixture's date.
        pages[2]["updated"] = json!(pages[2]["updated"].as_u64().unwrap() + 86_400);
        let mut items = parse_ftb_packs(&pages);

        items.sort_by(|a, b| ftb_sort_cmp(a, b, FtbSort::Name));
        assert_eq!(
            titles_of(&items),
            [
                "FTB Inter Actions",
                "FTB Presents Direwolf20 1.21",
                "Sky Factory 5"
            ]
        );
        // Every page has the fixture's installs: a tie, broken by name.
        items.sort_by(|a, b| ftb_sort_cmp(a, b, FtbSort::Installs));
        assert_eq!(
            titles_of(&items),
            [
                "FTB Inter Actions",
                "FTB Presents Direwolf20 1.21",
                "Sky Factory 5"
            ]
        );
        items.sort_by(|a, b| ftb_sort_cmp(a, b, FtbSort::Plays));
        assert_eq!(
            titles_of(&items),
            [
                "Sky Factory 5",
                "FTB Presents Direwolf20 1.21",
                "FTB Inter Actions"
            ]
        );
        items.sort_by(|a, b| ftb_sort_cmp(a, b, FtbSort::Updated));
        assert_eq!(
            titles_of(&items),
            [
                "FTB Presents Direwolf20 1.21",
                "FTB Inter Actions",
                "Sky Factory 5"
            ]
        );
    }

    fn titles_of(items: &[CatalogItem]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    #[test]
    fn the_query_splits_into_lowercased_words() {
        assert_eq!(ftb_words("  Sky   Factory\t5 "), ["sky", "factory", "5"]);
        assert!(ftb_words(" \n\t ").is_empty());
    }

    #[test]
    fn an_index_a_day_old_is_stale() {
        let hour = 60 * 60 * 1000;
        let now = 1_800_000_000_000;
        assert!(!ftb_index_is_stale(now - 23 * hour, now));
        assert!(ftb_index_is_stale(now - 25 * hour, now));
        assert!(!ftb_index_is_stale(now, now));
        // A stamp ahead of the clock (the clock moved back) is not stale.
        assert!(!ftb_index_is_stale(now + hour, now));
        assert_eq!(FTB_INDEX_MAX_AGE.as_secs(), 24 * 60 * 60);
    }
}
