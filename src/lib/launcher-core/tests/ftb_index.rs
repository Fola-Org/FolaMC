//! FTB's index: the fetch against a local stand-in for modpacks.ch, and
//! the cache it is kept as. Nothing here touches the network.

use launcher_core::java::catalog::{self, CatalogKind, CatalogSource};
use launcher_core::java::ftb::{
    fetch_ftb_index_with, fresh_ftb_index, load_ftb_index, search_ftb_blocking, write_ftb_index,
    FtbSort,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

const ALL: &str = include_str!("fixtures/ftb/all.json");
const PACK: &str = include_str!("fixtures/ftb/pack-126.json");
const FORGE_PACK: &str = include_str!("fixtures/ftb/pack-forge-122.json");

static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Pins the data dir of this test process to a scratch folder, the way the
/// Horizon index tests do (`horizon_index_support::pin_home`): the catalog
/// cache — the FTB index included — is read and written under it.
fn pin_home() -> PathBuf {
    HOME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "folamc-ftb-index-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        launcher_core::data::set_base_dir(dir.clone());
        dir
    })
    .clone()
}

// ─── A stand-in for modpacks.ch ────────────────────────────────────────────

#[derive(Default)]
struct Served {
    /// `/public/...` path → (status, body). A path with no entry is a 404.
    routes: Vec<(String, u16, String)>,
    /// Request paths, in order.
    requests: Vec<String>,
}

struct FakeServer {
    /// The API's base as the launcher sees it: `http://127.0.0.1:<port>/public`.
    base: String,
    served: Arc<Mutex<Served>>,
}

impl FakeServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/public", listener.local_addr().unwrap());
        let served = Arc::new(Mutex::new(Served::default()));
        let shared = served.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &shared);
            }
        });
        Self { base, served }
    }

    /// Answers `GET /public/{path}` with `status` and `body`.
    fn serve(&self, path: &str, status: u16, body: impl Into<String>) {
        self.served
            .lock()
            .unwrap()
            .routes
            .push((format!("/public/{path}"), status, body.into()));
    }

    fn requests(&self) -> Vec<String> {
        self.served.lock().unwrap().requests.clone()
    }
}

fn answer(mut stream: TcpStream, served: &Mutex<Served>) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut served = served.lock().unwrap();
    served.requests.push(path.clone());
    let (status, body) = served
        .routes
        .iter()
        .find(|(route, _, _)| *route == path)
        .map(|(_, status, body)| (*status, body.as_str()))
        .unwrap_or((404, ""));
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream
        .write_all(response.as_bytes())
        .and_then(|()| stream.write_all(body.as_bytes()));
}

/// The fixture's pack list, cut to the ids a test's stand-in answers.
fn pack_list(ids: &[u64]) -> String {
    let mut list: Value = serde_json::from_str(ALL).unwrap();
    list["packs"] = json!(ids);
    list.to_string()
}

fn fetch(server: &FakeServer) -> Result<Vec<Value>, anyhow::Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(fetch_ftb_index_with(&reqwest::Client::new(), &server.base))
}

fn ids(pages: &[Value]) -> Vec<u64> {
    pages
        .iter()
        .map(|page| page["id"].as_u64().unwrap())
        .collect()
}

#[test]
fn the_index_has_every_pack_that_answers_and_skips_the_rest() {
    let server = FakeServer::start();
    server.serve("modpack/all", 200, pack_list(&[126, 122, 125]));
    server.serve("modpack/126", 200, PACK);
    server.serve("modpack/122", 200, FORGE_PACK);
    // The third id fails: the one that must not stop the index.
    server.serve("modpack/125", 500, "");

    let pages = fetch(&server).expect("two of three pages make an index");
    // The API's order is kept, with the failed page left out.
    assert_eq!(ids(&pages), [126, 122]);
    assert_eq!(pages[0]["name"], "FTB Presents Direwolf20 1.21");
    assert_eq!(pages[1]["name"], "FTB Builders Paradise 2");
    let requests = server.requests();
    assert_eq!(requests[0], "/public/modpack/all");
    assert!(requests.contains(&"/public/modpack/125".to_string()));
}

#[test]
fn an_error_document_and_a_private_pack_are_left_out_too() {
    let server = FakeServer::start();
    server.serve("modpack/all", 200, pack_list(&[126, 124, 123]));
    server.serve("modpack/126", 200, PACK);
    // The API answers an unknown id with a 200 and an error document.
    server.serve(
        "modpack/124",
        200,
        r#"{"status":"error","message":"Modpack id not valid."}"#,
    );
    let mut private: Value = serde_json::from_str(PACK).unwrap();
    private["id"] = json!(123);
    private["private"] = json!(true);
    server.serve("modpack/123", 200, private.to_string());

    let pages = fetch(&server).expect("the public page still makes an index");
    assert_eq!(ids(&pages), [126]);
}

#[test]
fn a_pack_list_that_does_not_arrive_is_an_error() {
    let server = FakeServer::start();
    // Nothing is served, so the pack list is a 404 (after its retries).
    let err = fetch(&server).expect_err("no pack list, no index");
    assert!(
        err.to_string()
            .contains("the FTB pack list could not be fetched"),
        "{err:#}"
    );
    assert_eq!(server.requests()[0], "/public/modpack/all");
}

// ─── The cache ─────────────────────────────────────────────────────────────

/// The fixture's page under another id, name and play count (more than
/// the fixture's own 239,118), beside the original.
fn two_pages() -> Vec<Value> {
    let mut other: Value = serde_json::from_str(PACK).unwrap();
    other["id"] = json!(125);
    other["name"] = json!("Sky Factory 5");
    other["plays"] = json!(900_000);
    vec![serde_json::from_str(PACK).unwrap(), other]
}

fn titles_of(items: &[launcher_core::java::catalog::CatalogItem]) -> Vec<&str> {
    items.iter().map(|item| item.title.as_str()).collect()
}

#[test]
fn the_index_is_cached_under_the_data_folder_read_back_and_searched() {
    let home = pin_home();
    write_ftb_index(&two_pages()).expect("the index is written");

    // The file has the documented shape, under the catalog's own folder.
    let file = launcher_core::config::html_dir()
        .unwrap()
        .join(catalog::FTB_MODPACKS_FILE);
    assert!(file.starts_with(&home), "{}", file.display());
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let indexed_at = raw["indexed_at"].as_u64().unwrap();
    let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap();
    assert!(
        indexed_at <= now && now - indexed_at < 60_000,
        "{indexed_at}"
    );
    assert_eq!(raw["packs"].as_array().unwrap().len(), 2);

    let (pages, stamped) = load_ftb_index().expect("the index reads back");
    assert_eq!(pages.len(), 2);
    assert_eq!(stamped, indexed_at);

    // Written whole: the temporary file is gone, and an index stamped now
    // is the fresh one the startup job keeps instead of fetching again.
    let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    assert_eq!(fresh_ftb_index().expect("just written, so fresh").len(), 2);

    // The catalog parses every page into its FTB slot, and nowhere else.
    let cache = catalog::load_cached();
    let ftb = cache.items(CatalogSource::Ftb, CatalogKind::Modpack);
    assert_eq!(
        titles_of(ftb),
        ["FTB Presents Direwolf20 1.21", "Sky Factory 5"]
    );
    assert_eq!(ftb[0].source, CatalogSource::Ftb);
    assert_eq!(ftb[1].id, "125");
    assert!(cache.items(CatalogSource::Ftb, CatalogKind::Mod).is_empty());
    assert!(cache
        .items(CatalogSource::Ftb, CatalogKind::Shader)
        .is_empty());
    assert_eq!(
        cache
            .all_projects()
            .filter(|item| item.source == CatalogSource::Ftb)
            .count(),
        2
    );

    // A fresh index is searched as it is. "direwolf" is in the synopsis of
    // both packs and the name of one, so the name leads and plays decide
    // the other two.
    let found = search_ftb_blocking("direwolf", 10, FtbSort::Name).expect("the index is searched");
    assert_eq!(found.total, 2);
    assert_eq!(
        titles_of(&found.items),
        ["FTB Presents Direwolf20 1.21", "Sky Factory 5"]
    );

    // An empty query lists every pack in the chosen order, `total`
    // counting past `limit`.
    let every = search_ftb_blocking("  ", 1, FtbSort::Name).expect("the index is listed");
    assert_eq!(every.total, 2);
    assert_eq!(titles_of(&every.items), ["FTB Presents Direwolf20 1.21"]);
    let by_plays = search_ftb_blocking("", 10, FtbSort::Plays).expect("the index is listed");
    assert_eq!(
        titles_of(&by_plays.items),
        ["Sky Factory 5", "FTB Presents Direwolf20 1.21"]
    );

    // The catalog's live search reaches the same index for modpacks, and
    // answers nothing for a kind FTB does not publish.
    let live = catalog::search_live_blocking(CatalogSource::Ftb, CatalogKind::Modpack, "sky", 10)
        .expect("FTB's live search is the local one");
    assert_eq!(live.total, 1);
    assert_eq!(titles_of(&live.items), ["Sky Factory 5"]);
    let none = catalog::search_live_blocking(CatalogSource::Ftb, CatalogKind::Mod, "sky", 10)
        .expect("an empty answer, not an error");
    assert_eq!((none.total, none.items.len()), (0, 0));
}
