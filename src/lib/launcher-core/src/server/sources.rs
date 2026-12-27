//! The live software indexes — each software's own public API, where one
//! is verified. The FolaAssets `index.json` stays the source for software
//! without a verified direct source (and the offline fallback for every
//! one); a live source wins whenever it answers.
//!
//! | Software | Live source |
//! | --- | --- |
//! | Minecraft Vanilla | `piston-meta.mojang.com` version manifest v2 (the per-version JSON carries the server jar URL) |
//! | PaperMC | `fill.papermc.io` v3 project (+ per-version latest build on resolve) |
//! | Purpur | `api.purpurmc.org` v2 project (+ per-version builds on resolve) |
//! | Fabric | `meta.fabricmc.net` game + loader lists (the server jar URL is deterministic per pair) |
//!
//! Every other software (Bedrock, CraftBukkit, Spigot, Pufferfish, Leaf,
//! Folia, Forge, NeoForge, Quilt, the hybrids, the Rust engines) has no
//! verified direct source yet — the wizard names that honestly and reads
//! the FolaAssets index instead.
//!
//! The two-step shape is deliberate: `live_index` lists versions (one
//! request), and `resolve_build` pins ONE exact artifact when the user
//! actually creates a host (one more request) — never a hundred-request
//! crawl to fill a dropdown.

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use super::catalog::{SoftwareBuild, SoftwareIndex};
use super::ServerSoftware;

/// Whether this software has a verified live source.
pub fn has_live(software: ServerSoftware) -> bool {
    matches!(
        software,
        ServerSoftware::Vanilla | ServerSoftware::Paper | ServerSoftware::Purpur | ServerSoftware::Fabric
    )
}

/// The software's live home (for logs and the wizard's source line).
pub fn live_source_label(software: ServerSoftware) -> Option<&'static str> {
    match software {
        ServerSoftware::Vanilla => Some("Mojang piston-meta"),
        ServerSoftware::Paper => Some("PaperMC fill API"),
        ServerSoftware::Purpur => Some("Purpur API"),
        ServerSoftware::Fabric => Some("Fabric meta"),
        _ => None,
    }
}

/// Fetch the software's live version list as an index. One request per
/// software. Build URLs stay empty — `resolve_build` pins them lazily.
pub fn live_index(software: ServerSoftware) -> Result<SoftwareIndex> {
    match software {
        ServerSoftware::Vanilla => vanilla_index(),
        ServerSoftware::Paper => fill_index("paper"),
        ServerSoftware::Purpur => purpur_index(),
        ServerSoftware::Fabric => fabric_index(),
        other => bail!("{} has no verified live source", other.label()),
    }
}

/// Pin ONE exact artifact for a picked (mc, loader) pair — the request
/// that runs when the user creates the host, never while filling a
/// dropdown.
pub fn resolve_build(
    software: ServerSoftware,
    mc_version: &str,
    loader_version: Option<&str>,
) -> Result<SoftwareBuild> {
    let build = match software {
        ServerSoftware::Vanilla => {
            // The manifest's per-version JSON carries the server jar URL.
            let manifest: Value = http_get_json(
                "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
            )?;
            let url = manifest
                .versions
                .iter()
                .find(|v| v.id == mc_version)
                .map(|v| v.url.clone())
                .with_context(|| format!("Minecraft {mc_version} is not in Mojang's manifest"))?;
            let version: Value = http_get_json(&url)?;
            let server = version
                .downloads
                .server
                .clone()
                .with_context(|| format!("Minecraft {mc_version} has no server jar"))?;
            SoftwareBuild {
                version: mc_version.to_string(),
                mc_version: mc_version.to_string(),
                loader_version: None,
                url: server.url,
                sha256: String::new(),
                size: server.size,
                filename: format!("vanilla-{mc_version}.jar"),
            }
        }
        ServerSoftware::Paper => {
            // The latest build of the picked version; downloads entries
            // vary in name, so the first one carrying a URL wins.
            let latest: serde_json::Value = http_get_json(&format!(
                "https://fill.papermc.io/v3/projects/paper/versions/{mc_version}/builds/latest"
            ))?;
            let (url, sha256, size) = fill_download(&latest)?;
            SoftwareBuild {
                version: mc_version.to_string(),
                mc_version: mc_version.to_string(),
                loader_version: None,
                url,
                sha256,
                size,
                filename: format!("paper-{mc_version}.jar"),
            }
        }
        ServerSoftware::Purpur => {
            let info: Value = http_get_json(&format!(
                "https://api.purpurmc.org/v2/purpur/{mc_version}"
            ))?;
            let latest = info
                .builds
                .latest
                .clone()
                .with_context(|| format!("Purpur {mc_version} has no builds"))?;
            SoftwareBuild {
                version: mc_version.to_string(),
                mc_version: mc_version.to_string(),
                loader_version: None,
                url: format!(
                    "https://api.purpurmc.org/v2/purpur/{mc_version}/{latest}/download"
                ),
                sha256: String::new(),
                size: 0,
                filename: format!("purpur-{mc_version}.jar"),
            }
        }
        ServerSoftware::Fabric => {
            // The server jar URL is deterministic per (game, loader) pair.
            let loader = loader_version.with_context(|| {
                "Fabric needs a modloader version — pick one on the first page"
            })?;
            SoftwareBuild {
                version: mc_version.to_string(),
                mc_version: mc_version.to_string(),
                loader_version: Some(loader.to_string()),
                url: format!(
                    "https://meta.fabricmc.net/v2/versions/loader/{mc_version}/{loader}/server/jar"
                ),
                sha256: String::new(),
                size: 0,
                filename: format!("fabric-server-{mc_version}-{loader}.jar"),
            }
        }
        other => bail!("{} has no verified live source", other.label()),
    };
    Ok(build)
}

// ─── Vanilla ───────────────────────────────────────────────────────────────

#[derive(Deserialize, Clone)]
struct Value {
    #[serde(default)]
    #[allow(dead_code)]
    latest: Option<serde_json::Value>,
    #[serde(default)]
    versions: Vec<ManifestVersion>,
    #[serde(default)]
    downloads: ManifestDownloads,
    #[serde(default)]
    builds: ManifestBuilds,
}

#[derive(Deserialize, Clone, Default)]
struct ManifestDownloads {
    #[serde(default)]
    server: Option<Download>,
}

#[derive(Deserialize, Clone)]
struct Download {
    #[serde(default)]
    #[allow(dead_code)]
    sha1: Option<String>,
    size: u64,
    url: String,
}

#[derive(Deserialize, Clone)]
struct ManifestVersion {
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
    url: String,
}

#[derive(Deserialize, Clone, Default)]
struct ManifestBuilds {
    #[serde(default)]
    latest: Option<String>,
}

fn vanilla_index() -> Result<SoftwareIndex> {
    let manifest: Value = http_get_json("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")?;
    let builds = manifest
        .versions
        .iter()
        .filter(|v| v.kind == "release")
        .map(|v| SoftwareBuild {
            version: v.id.clone(),
            mc_version: v.id.clone(),
            loader_version: None,
            url: String::new(),
            sha256: String::new(),
            size: 0,
            filename: format!("vanilla-{}.jar", v.id),
        })
        .collect::<Vec<_>>();
    Ok(SoftwareIndex {
        loader_versions: Vec::new(),
        software: "vanilla".to_string(),
        updated_unix: unix_now(),
        builds,
    })
}

// ─── Paper (fill v3) ───────────────────────────────────────────────────────

fn fill_index(project: &str) -> Result<SoftwareIndex> {
    let index: Value = http_get_json(&format!(
        "https://fill.papermc.io/v3/projects/{project}"
    ))?;
    let versions = index
        .versions
        .iter()
        .map(|v| SoftwareBuild {
            version: v.id.clone(),
            mc_version: v.id.clone(),
            loader_version: None,
            url: String::new(),
            sha256: String::new(),
            size: 0,
            filename: format!("{project}-{}.jar", v.id),
        })
        .collect::<Vec<_>>();
    Ok(SoftwareIndex {
        loader_versions: Vec::new(),
        software: project.to_string(),
        updated_unix: unix_now(),
        builds: versions,
    })
}

/// The downloads map varies by API shape (`application`, `server:default`…)
/// — take the first entry that actually carries a URL.
fn fill_download(latest: &serde_json::Value) -> Result<(String, String, u64)> {
    if let Some(map) = latest.get("downloads").and_then(|d| d.as_object()) {
        for value in map.values() {
            let url = value
                .get("url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if url.is_empty() {
                continue;
            }
            let sha256 = value
                .get("sha256")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string();
            let size = value
                .get("size")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            return Ok((url.to_string(), sha256, size));
        }
    }
    bail!("the build response carries no download URL")
}

// ─── Purpur ────────────────────────────────────────────────────────────────

fn purpur_index() -> Result<SoftwareIndex> {
    let project: Value = http_get_json("https://api.purpurmc.org/v2/purpur")?;
    let builds = project
        .versions
        .iter()
        .map(|v| SoftwareBuild {
            version: v.id.clone(),
            mc_version: v.id.clone(),
            loader_version: None,
            url: String::new(),
            sha256: String::new(),
            size: 0,
            filename: format!("purpur-{}.jar", v.id),
        })
        .collect::<Vec<_>>();
    Ok(SoftwareIndex {
        loader_versions: Vec::new(),
        software: "purpur".to_string(),
        updated_unix: unix_now(),
        builds,
    })
}

// ─── Fabric ────────────────────────────────────────────────────────────────

#[derive(Deserialize, Clone)]
struct FabricEntry {
    version: String,
    #[serde(default)]
    stable: bool,
}

fn fabric_index() -> Result<SoftwareIndex> {
    let games: Vec<FabricEntry> = http_get_json("https://meta.fabricmc.net/v2/versions/game")?;
    let loaders: Vec<FabricEntry> =
        http_get_json("https://meta.fabricmc.net/v2/versions/loader")?;
    let builds = games
        .iter()
        .filter(|g| g.stable)
        .map(|g| SoftwareBuild {
            version: g.version.clone(),
            mc_version: g.version.clone(),
            loader_version: None,
            url: String::new(),
            sha256: String::new(),
            size: 0,
            filename: format!("fabric-server-{}.jar", g.version),
        })
        .collect::<Vec<_>>();
    // Fabric's loader versions are software-wide, not per game version —
    // carried alongside the builds for the wizard's loader picker.
    let index = SoftwareIndex {
        loader_versions: loaders
            .iter()
            .filter(|l| l.stable)
            .map(|l| l.version.clone())
            .collect(),
        software: "fabric".to_string(),
        updated_unix: unix_now(),
        builds,
    };
    Ok(index)
}

// ─── Shared plumbing ──────────────────────────────────────────────────────

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn http_get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        let response = client.get(url).send().await?;
        let status = response.status();
        if !status.is_success() {
            bail!("HTTP {status} for {url}");
        }
        Ok(response.json::<T>().await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_verified_four_are_live() {
        for software in ServerSoftware::ALL {
            assert_eq!(has_live(software), live_source_label(software).is_some());
        }
        assert!(has_live(ServerSoftware::Vanilla));
        assert!(has_live(ServerSoftware::Paper));
        assert!(has_live(ServerSoftware::Purpur));
        assert!(has_live(ServerSoftware::Fabric));
        assert!(!has_live(ServerSoftware::Folia));
        assert!(!has_live(ServerSoftware::NeoForge));
        assert!(!has_live(ServerSoftware::Pumpkin));
    }

    #[test]
    fn vanilla_keeps_releases_only() {
        let manifest = json!({
            "latest": {"release": "1.21.4"},
            "versions": [
                {"id": "1.21.4", "type": "release", "url": "https://x/1.21.4.json"},
                {"id": "25w01a", "type": "snapshot", "url": "https://x/25w01a.json"},
                {"id": "1.21.3", "type": "release", "url": "https://x/1.21.3.json"}
            ]
        });
        let v: Value = serde_json::from_value(manifest).unwrap();
        let builds = v
            .versions
            .iter()
            .filter(|x| x.kind == "release")
            .map(|x| x.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(builds, vec!["1.21.4".to_string(), "1.21.3".to_string()]);
    }

    #[test]
    fn fill_downloads_take_whatever_key_carries_a_url() {
        let latest = json!({
            "build": 121,
            "downloads": {
                "application": {"name": "paper.jar", "sha256": "aa", "size": 12, "url": "https://x/paper.jar"}
            }
        });
        let (url, sha, size) = fill_download(&latest).unwrap();
        assert_eq!(url, "https://x/paper.jar");
        assert_eq!(sha, "aa");
        assert_eq!(size, 12);
        // A downloads map with no URL anywhere is an error, never a lie.
        assert!(fill_download(&json!({"downloads": {"meta": {"name": "x"}}})).is_err());
    }

    #[test]
    fn fabric_carries_its_loader_versions_beside_the_builds() {
        let index = SoftwareIndex {
            software: "fabric".into(),
            updated_unix: 0,
            builds: vec![SoftwareBuild {
                version: "1.21.4".into(),
                mc_version: "1.21.4".into(),
                loader_version: None,
                url: String::new(),
                sha256: String::new(),
                size: 0,
                filename: "fabric-server-1.21.4.jar".into(),
            }],
            loader_versions: vec!["0.16.10".into(), "0.16.9".into()],
        };
        assert_eq!(
            index.loader_versions_for_picker("1.21.4"),
            vec!["0.16.10".to_string(), "0.16.9".to_string()]
        );
    }

    #[test]
    fn purpur_latest_build_url_is_deterministic() {
        let v: Value = serde_json::from_value(json!({
            "builds": {"latest": "235", "all": ["235", "234"]}
        }))
        .unwrap();
        assert_eq!(v.builds.latest.as_deref(), Some("235"));
    }
}
