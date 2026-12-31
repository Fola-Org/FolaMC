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
//! pack pages (see `search_ftb_blocking`). Each version carries its
//! `targets` — the game, the modloader and the Java runtime it wants —
//! which is how a pack names its game version and loader.
//!
//! This module is the pure half: the constants and the parsers. The
//! fetching and the cache live in the same file, below the parsers, so a
//! fixture can pin every field without the network.

use anyhow::{bail, Context, Result};
use serde_json::Value;

use super::catalog::{CatalogItem, CatalogKind, CatalogSource};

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
    /// Where the file goes under the instance's game folder ("./mods/x.jar"
    /// as the API writes it).
    pub path: String,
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
}
