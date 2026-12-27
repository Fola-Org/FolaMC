//! Reading, searching and caching Horizon's index.

mod horizon_index_support;

use horizon_index_support::*;
use launcher_core::java::catalog::CatalogKind;
use launcher_core::rust::index::{
    load_index_blocking, load_index_from, Index, IndexOrigin, Provider, SearchQuery, SortBy,
    SUNRISE_NOT_YET,
};
use serde_json::{json, Value};

fn simple(id: &str, kind: &str) -> Value {
    project(id, kind, vec![version(id, "1.0.0", kind, b"file")])
}

fn parse(value: &Value) -> Index {
    Index::parse(&value.to_string()).unwrap()
}

fn ids(index: &Index) -> Vec<&str> {
    index.projects.iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn sunrise_is_coming_in_0_1_3() {
    let error = load_index_blocking(Provider::Sunrise, true).unwrap_err();
    assert_eq!(error.to_string(), "Sunrise is coming in 0.1.3.");
    assert_eq!(SUNRISE_NOT_YET, error.to_string());
}

#[test]
fn a_newer_schema_asks_for_an_update() {
    let error = Index::parse(r#"{"schema":2,"projects":"changed"}"#).unwrap_err();
    assert!(error.to_string().contains("Update FolaMC"), "{error}");
    assert!(Index::parse(r#"{"projects":[]}"#).is_err());
    assert!(Index::parse("<html>").is_err());
}

#[test]
fn a_bad_entry_leaves_the_good_ones() {
    let bad_version = |field: &str, value: Value| {
        let mut entry = version("half", "2.0.0", "mod", b"file");
        entry["file"][field] = value;
        entry
    };
    let mut versions = vec![
        bad_version("url", json!("http://github.com/x")),
        bad_version("url", json!("https://evil.example/half-2.0.0.hmod")),
        bad_version("url", json!("https://github.com/other/repo/releases/download/v2/half-2.0.0.hmod")),
        bad_version("name", json!("../half.hmod")),
        bad_version("name", json!("half-2.0.0.exe")),
        bad_version("sha256", json!("ABC")),
        bad_version("size", json!(0)),
        bad_version("size", json!((64 << 20) + 1)),
        bad_version("size", json!("big")),
        bad_version("signature", json!("signed without a key")),
    ];
    let broken = versions.len();
    versions.push(version("half", "1.0.0", "mod", b"file"));
    let index = parse(&index(vec![
        with(simple("good", "mod"), "unknown_field", json!({"a": 1})),
        project("half", "mod", versions),
        json!({"id": "broken", "kind": "mod", "versions": []}),
        json!("not an object"),
        simple("Bad-Id", "mod"),
        simple("con", "mod"),
        simple("twice", "mod"),
        simple("twice", "mod"),
        simple("world", "world"),
        with(simple("plain_icon", "mod"), "icon", json!("http://x/y.png")),
    ]));
    assert_eq!(ids(&index), ["good", "half"]);
    assert_eq!(index.project("half").unwrap().versions.len(), 1);
    // Unknown kinds are ignored quietly.
    assert!(!index.skipped.iter().any(|s| s.id == "world"));
    assert_eq!(index.skipped.len(), broken + 7);
}

#[test]
fn a_release_of_the_projects_own_repository_is_accepted() {
    let mut entry = version("own", "1.0.0", "mod", b"file");
    entry["file"]["url"] =
        json!("https://github.com/Someone/thing/releases/download/v1/own-1.0.0.hmod");
    assert_eq!(ids(&parse(&index(vec![project("own", "mod", vec![entry])]))), ["own"]);
}

#[test]
fn versions_with_unmet_requirements_are_left_out_in_a_chain() {
    let needs = |id: &str, on: &str, range: &str| {
        let entry = version(id, "1.0.0", "mod", b"file");
        project(id, "mod", vec![with(entry, "dependencies", json!([{"id": on, "version": range, "sha256": ""}]))])
    };
    let index = parse(&index(vec![
        needs("top", "middle", "^1"),
        needs("middle", "bottom", "^2"),
        simple("bottom", "mod"),
        needs("fine", "bottom", ">=1.0.0"),
    ]));
    assert_eq!(ids(&index), ["bottom", "fine"]);
    assert_eq!(index.skipped.len(), 2);
}

#[test]
fn search_filters_sorts_and_pages() {
    let listed = |id: &str, kind: &str, downloads: u64, day: &str| {
        let entry = with(version(id, "1.0.0", kind, b"file"), "published", json!(day));
        with(project(id, kind, vec![entry]), "downloads", json!(downloads))
    };
    let index = parse(&index(vec![
        listed("alpha", "mod", 5, "2026-12-03"),
        with(listed("beta", "native-mod", 50, "2026-12-01"), "tags", json!(["minimap"])),
        with(listed("gamma", "mod", 20, "2026-12-02"), "categories", json!(["magic"])),
        listed("glow", "shader", 1, "2026-12-02"),
        listed("folder", "shaderpack", 2, "2026-12-02"),
    ]));
    let titles = |query: &SearchQuery| -> Vec<String> {
        index.search(query).items.into_iter().map(|item| item.id).collect()
    };
    let mods = SearchQuery::new(CatalogKind::Mod);
    assert_eq!(titles(&mods), ["beta", "gamma", "alpha"]);
    assert_eq!(titles(&SearchQuery { sort: SortBy::Updated, ..mods.clone() }), ["alpha", "gamma", "beta"]);
    assert_eq!(titles(&SearchQuery { sort: SortBy::Name, ..mods.clone() }), ["alpha", "beta", "gamma"]);
    assert_eq!(titles(&SearchQuery { text: "MiniMap one".into(), ..mods.clone() }), ["beta"]);
    assert_eq!(titles(&SearchQuery { category: Some("magic".into()), ..mods.clone() }), ["gamma"]);
    assert_eq!(titles(&SearchQuery::new(CatalogKind::Shader)), ["folder", "glow"]);
    assert_eq!(index.categories(CatalogKind::Mod), [("magic".into(), 1), ("utility".into(), 2)]);

    let page = index.search(&SearchQuery { limit: 2, ..mods.clone() });
    assert_eq!((page.total, page.next_offset), (3, Some(2)));
    assert!(page.items[0].native && !page.items[1].native);
    let last = index.search(&SearchQuery { limit: 2, offset: 2, ..mods });
    assert_eq!((last.items.len(), last.next_offset), (1, None));
}

#[test]
fn the_newest_version_that_fits_is_picked() {
    let made_for = |id: &str, name: &str, kind: &str, game: &str| {
        with(version(id, name, kind, b"file"), "game", json!(game))
    };
    let mut denied = made_for("coords", "4.0.0", "mod", GAME);
    denied["wasm"] = json!({"denied_calls": ["A::b"]});
    let mut index_json = index(vec![
        project("coords", "mod", vec![
            made_for("coords", "6.0.0", "mod", "27.1"),
            with(made_for("coords", "5.0.0", "mod", GAME), "capabilities", json!(["network"])),
            denied,
            made_for("coords", "3.0.0", "mod", GAME),
            made_for("coords", "2.0.0", "mod", "26.4"),
            made_for("coords", "1.0.0", "mod", "26.2"),
        ]),
        project("old_native", "native-mod", vec![made_for("old_native", "1.0.0", "native-mod", "26.3")]),
        project("old_pack", "modpack", vec![made_for("old_pack", "1.0.0", "modpack", "26.4")]),
        project("old_shader", "shader", vec![with(made_for("old_shader", "1.0.0", "shader", GAME), "api", json!("0.1"))]),
        project("needy", "mod", vec![with(version("needy", "1.0.0", "mod", b"file"),
            "dependencies", json!([{"id": "coords", "version": "=1.0.0", "sha256": ""}]))]),
    ]);
    let newest = |value: &Value, id: &str| {
        let index = parse(value);
        let project = index.project(id).unwrap();
        index.newest_for(project, GAME).map(|v| v.version.clone())
    };
    assert_eq!(newest(&index_json, "coords").as_deref(), Some("3.0.0"));
    assert_eq!(newest(&index_json, "old_native").as_deref(), Some("1.0.0"));
    assert_eq!(newest(&index_json, "old_pack"), None);
    assert_eq!(newest(&index_json, "old_shader"), None);
    assert_eq!(newest(&index_json, "needy"), None);

    let hash = index_json["projects"][0]["versions"][3]["file"]["sha256"].clone();
    index_json["revoked"] = json!([{"id": "other", "sha256": hash, "reason": "x"}]);
    assert_eq!(newest(&index_json, "coords").as_deref(), Some("3.0.0"));
    index_json["revoked"] = json!([{"id": "coords", "reason": "Broke worlds."}, {"id": 5}]);
    assert_eq!(newest(&index_json, "coords"), None);
    let index = parse(&index_json);
    assert_eq!(index.revoked_reason("coords", "whatever"), Some("Broke worlds."));
}

#[test]
fn the_index_is_cached_revalidated_and_used_offline() {
    let server = FakeServer::start();
    let dir = scratch("cache");
    let load = |refresh| load_index_from(&server.endpoints(), &dir, refresh);

    server.break_with(Some(500));
    let error = load(false).unwrap_err();
    assert!(error.to_string().contains("no saved copy"), "{error}");

    server.break_with(None);
    server.put_index(&index(vec![simple("one", "mod")]));
    assert_eq!(load(false).unwrap().origin, IndexOrigin::Online);
    // Minutes old: no request at all.
    let asked = server.requests().len();
    assert_eq!(load(false).unwrap().origin, IndexOrigin::Cached);
    assert_eq!(server.requests().len(), asked);
    // Unchanged: a conditional request answered with 304.
    let again = load(true).unwrap();
    assert_eq!((again.origin, ids(&again.index)), (IndexOrigin::Online, vec!["one"]));
    assert!(server.requests().last().unwrap().contains("if-none-match"));

    server.put_index(&index(vec![simple("two", "mod")]));
    assert_eq!(ids(&load(true).unwrap().index), ["two"]);

    server.break_with(Some(503));
    let offline = load(true).unwrap();
    assert!(offline.offline_notice().unwrap().contains("Offline"));
    assert_eq!(ids(&offline.index), ["two"]);

    // A page that isn't the index never replaces the saved copy.
    server.break_with(None);
    server.put("index.json", "<html>Log in to the Wi-Fi</html>");
    assert!(load(true).unwrap().offline_notice().is_some());
    server.put("index.json", r#"{"schema": 9}"#);
    assert!(load(true).unwrap_err().to_string().contains("Update FolaMC"));
    server.break_with(Some(500));
    assert_eq!(ids(&load(true).unwrap().index), ["two"]);
}

#[test]
fn an_oversized_index_is_refused() {
    let server = FakeServer::start();
    server.put("index.json", vec![b' '; (16 << 20) + 1]);
    let error = load_index_from(&server.endpoints(), &scratch("cache"), true).unwrap_err();
    assert!(format!("{error:#}").contains("bigger"), "{error:#}");
}

/// `HORIZON_INDEX_FILE=<a saved index.json>`: how much of it loads.
#[test]
#[ignore = "needs a downloaded index"]
fn a_real_index_loads() {
    let file = std::env::var("HORIZON_INDEX_FILE").unwrap();
    let index = Index::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let versions: usize = index.projects.iter().map(|p| p.versions.len()).sum();
    println!("{} projects, {versions} versions, {} revoked", index.projects.len(), index.revoked.len());
    for skipped in &index.skipped {
        println!("skipped {skipped:?}");
    }
    for kind in [CatalogKind::Mod, CatalogKind::Shader, CatalogKind::Modpack, CatalogKind::ResourcePack, CatalogKind::DataPack] {
        let all = index.search(&SearchQuery::new(kind)).total;
        let query = SearchQuery { game_version: Some(GAME.into()), ..SearchQuery::new(kind) };
        println!("{kind:?}: {all}, for {GAME}: {}", index.search(&query).total);
    }
}
