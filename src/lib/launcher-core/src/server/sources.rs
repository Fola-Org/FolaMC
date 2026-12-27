//! The live software indexes — each software's own public API. The
//! FolaAssets `index.json` stays the fallback for every software; a live
//! source wins whenever it answers.
//!
//! | Software | Live source |
//! | --- | --- |
//! | Minecraft Vanilla | `piston-meta.mojang.com` version manifest v2 |
//! | PaperMC, Folia | `fill.papermc.io` v3 project |
//! | Purpur | `api.purpurmc.org` v2 project |
//! | Pufferfish | the project's Jenkins, `ci.pufferfish.host` |
//! | Leaf, Arclight, PumpkinMC, SteelMC | the project's GitHub releases |
//! | Forge, NeoForge | the project's maven (the engine is its installer) |
//! | Fabric, Quilt | the project's meta API |
//! | Mohist | `api.mohistmc.com` |
//!
//! `live_index` lists versions. A source that would need one request per
//! version for its download URLs leaves them empty, and `resolve_build`
//! pins the ONE exact artifact when the user actually creates a host.

use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

use super::catalog::{SoftwareBuild, SoftwareIndex};
use super::{parse_mc_version, ServerSoftware};

/// GitHub's API refuses requests without one.
pub(crate) const USER_AGENT: &str = "FolaMC/0.1 (server hosting)";

const VANILLA_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const PUFFERFISH_CI: &str = "https://ci.pufferfish.host";
const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net";
/// The oldest release Mojang publishes a server jar for.
const OLDEST_VANILLA_SERVER: (u32, u32, u32) = (1, 2, 5);
/// The oldest Minecraft version whose Forge installer can install a server.
const OLDEST_FORGE_INSTALLER: (u32, u32, u32) = (1, 6, 4);
/// SteelMC's releases for older versions only take commands from a real
/// terminal, so the launcher could not stop them cleanly.
const OLDEST_STEEL_WITH_PIPED_CONSOLE: (u32, u32, u32) = (26, 3, 0);
/// NeoForge versions carry the full Minecraft version from this year on.
const FIRST_YEAR_VERSION: u32 = 26;

/// Whether this software has a live source.
pub fn has_live(software: ServerSoftware) -> bool {
    live_source_label(software).is_some()
}

/// The software's live home (for logs and the wizard's source line).
pub fn live_source_label(software: ServerSoftware) -> Option<&'static str> {
    match software {
        ServerSoftware::Vanilla => Some("Mojang piston-meta"),
        ServerSoftware::Paper | ServerSoftware::Folia => Some("PaperMC fill API"),
        ServerSoftware::Purpur => Some("Purpur API"),
        ServerSoftware::Pufferfish => Some("Pufferfish CI"),
        ServerSoftware::Leaf => Some("Leaf releases"),
        ServerSoftware::Forge => Some("Forge maven"),
        ServerSoftware::NeoForge => Some("NeoForge maven"),
        ServerSoftware::Fabric => Some("Fabric meta"),
        ServerSoftware::Quilt => Some("Quilt meta"),
        ServerSoftware::Arclight => Some("Arclight releases"),
        ServerSoftware::Mohist => Some("Mohist API"),
        ServerSoftware::Pumpkin => Some("Pumpkin releases"),
        ServerSoftware::Steel => Some("SteelMC releases"),
        ServerSoftware::Bedrock
        | ServerSoftware::CraftBukkit
        | ServerSoftware::Spigot
        | ServerSoftware::Cardboard
        | ServerSoftware::Horizon
        | ServerSoftware::Sunrise => None,
    }
}

/// Fetch the software's live version list as an index.
pub fn live_index(software: ServerSoftware) -> Result<SoftwareIndex> {
    let (builds, loader_versions) = match software {
        ServerSoftware::Vanilla => (vanilla_builds(&http_get_json(VANILLA_MANIFEST)?), vec![]),
        ServerSoftware::Paper | ServerSoftware::Folia => {
            let slug = software.slug();
            let project = http_get_json(&format!("https://fill.papermc.io/v3/projects/{slug}"))?;
            (fill_builds(slug, &project), vec![])
        }
        ServerSoftware::Purpur => {
            let project = http_get_json("https://api.purpurmc.org/v2/purpur")?;
            (purpur_builds(&project), vec![])
        }
        ServerSoftware::Pufferfish => {
            let jobs = http_get_json(&format!(
                "{PUFFERFISH_CI}/api/json?tree=jobs%5Bname,lastSuccessfulBuild%5Bnumber,artifacts%5BfileName,relativePath%5D%5D%5D"
            ))?;
            (pufferfish_builds(&jobs), vec![])
        }
        ServerSoftware::Leaf => (leaf_builds(&releases("Winds-Studio/Leaf")?), vec![]),
        ServerSoftware::Arclight => (arclight_builds(&releases("IzzelAliz/Arclight")?), vec![]),
        ServerSoftware::Pumpkin => (
            native_builds(&releases("Pumpkin-MC/Pumpkin")?, "+", pumpkin_asset()?),
            vec![],
        ),
        ServerSoftware::Steel => (
            steel_builds(&releases("Steel-Foundation/SteelMC")?, steel_asset()?),
            vec![],
        ),
        ServerSoftware::Forge => {
            let versions = http_get_json(
                "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json",
            )?;
            (forge_builds(&versions), vec![])
        }
        ServerSoftware::NeoForge => {
            let versions = http_get_json(&format!(
                "{NEOFORGE_MAVEN}/api/maven/versions/releases/net/neoforged/neoforge"
            ))?;
            (neoforge_builds(&versions), vec![])
        }
        ServerSoftware::Fabric => meta_index("https://meta.fabricmc.net/v2", "fabric-server")?,
        ServerSoftware::Quilt => meta_index("https://meta.quiltmc.org/v3", "quilt-installer")?,
        ServerSoftware::Mohist => (mohist_builds()?, vec![]),
        other => bail!("{} has no live source", other.label()),
    };
    if builds.is_empty() {
        bail!("the {} source listed no versions", software.label());
    }
    Ok(SoftwareIndex {
        software: software.slug().to_string(),
        updated_unix: unix_now(),
        builds,
        loader_versions,
    })
}

/// Pin ONE exact artifact for a picked (mc, loader) pair. The build's
/// `version` names the artifact too, so two builds never share a store
/// folder.
pub fn resolve_build(
    software: ServerSoftware,
    mc_version: &str,
    loader_version: Option<&str>,
) -> Result<SoftwareBuild> {
    match software {
        ServerSoftware::Vanilla => {
            let manifest: Manifest = http_get_json(VANILLA_MANIFEST)?;
            let url = manifest
                .versions
                .iter()
                .find(|v| v.id == mc_version)
                .map(|v| v.url.clone())
                .with_context(|| format!("Minecraft {mc_version} is not in Mojang's manifest"))?;
            let version: Value = http_get_json(&url)?;
            let server = &version["downloads"]["server"];
            let url = text(server, "url")
                .with_context(|| format!("Minecraft {mc_version} has no server jar"))?;
            Ok(SoftwareBuild {
                url,
                size: server["size"].as_u64().unwrap_or(0),
                ..listed(mc_version, format!("vanilla-{mc_version}.jar"))
            })
        }
        ServerSoftware::Paper | ServerSoftware::Folia => {
            let slug = software.slug();
            let latest: Value = http_get_json(&format!(
                "https://fill.papermc.io/v3/projects/{slug}/versions/{mc_version}/builds/latest"
            ))?;
            fill_build(slug, mc_version, &latest)
        }
        ServerSoftware::Purpur => {
            let info: Value =
                http_get_json(&format!("https://api.purpurmc.org/v2/purpur/{mc_version}"))?;
            let latest = text(&info["builds"], "latest")
                .with_context(|| format!("Purpur {mc_version} has no builds"))?;
            Ok(SoftwareBuild {
                version: format!("{mc_version}-{latest}"),
                url: format!("https://api.purpurmc.org/v2/purpur/{mc_version}/{latest}/download"),
                ..listed(mc_version, format!("purpur-{mc_version}-{latest}.jar"))
            })
        }
        ServerSoftware::Fabric => {
            let loader = required_loader(software, loader_version)?;
            let (installer, _) = newest_installer("https://meta.fabricmc.net/v2")?;
            Ok(SoftwareBuild {
                version: format!("{mc_version}-{loader}"),
                loader_version: Some(loader.to_string()),
                url: format!(
                    "https://meta.fabricmc.net/v2/versions/loader/{mc_version}/{loader}/{installer}/server/jar"
                ),
                ..listed(mc_version, format!("fabric-server-{mc_version}-{loader}.jar"))
            })
        }
        ServerSoftware::Quilt => {
            let loader = required_loader(software, loader_version)?;
            let (installer, url) = newest_installer("https://meta.quiltmc.org/v3")?;
            Ok(SoftwareBuild {
                version: format!("installer-{installer}"),
                loader_version: Some(loader.to_string()),
                url,
                ..listed(mc_version, format!("quilt-installer-{installer}.jar"))
            })
        }
        other => bail!("{} pins its downloads in its index", other.label()),
    }
}

fn required_loader(software: ServerSoftware, loader: Option<&str>) -> Result<&str> {
    loader.with_context(|| format!("{} needs a modloader version", software.label()))
}

/// A build known only by its Minecraft version so far.
fn listed(mc_version: &str, filename: String) -> SoftwareBuild {
    SoftwareBuild {
        version: mc_version.to_string(),
        mc_version: mc_version.to_string(),
        loader_version: None,
        url: String::new(),
        sha256: String::new(),
        size: 0,
        filename,
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

// ─── Vanilla ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Manifest {
    versions: Vec<ManifestVersion>,
}

#[derive(Deserialize)]
struct ManifestVersion {
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
    url: String,
}

fn vanilla_builds(manifest: &Manifest) -> Vec<SoftwareBuild> {
    manifest
        .versions
        .iter()
        .filter(|v| v.kind == "release")
        .filter(|v| parse_mc_version(&v.id).is_some_and(|id| id >= OLDEST_VANILLA_SERVER))
        .map(|v| listed(&v.id, format!("vanilla-{}.jar", v.id)))
        .collect()
}

// ─── Paper, Folia (fill v3) ────────────────────────────────────────────────

/// `versions` maps each family to its versions: `{"1.21": ["1.21.4", …]}`.
#[derive(Deserialize)]
struct FillProject {
    versions: BTreeMap<String, Vec<String>>,
}

fn fill_builds(slug: &str, project: &FillProject) -> Vec<SoftwareBuild> {
    project
        .versions
        .values()
        .flatten()
        .filter(|version| !version.contains('-'))
        .map(|version| listed(version, format!("{slug}-{version}.jar")))
        .collect()
}

/// The downloads map's key varies (`application`, `server:default`…), so
/// the first entry that carries a URL wins.
fn fill_build(slug: &str, mc_version: &str, latest: &Value) -> Result<SoftwareBuild> {
    let id = latest["id"].as_u64().context("the build has no id")?;
    let download = latest["downloads"]
        .as_object()
        .into_iter()
        .flat_map(|map| map.values())
        .find(|download| text(download, "url").is_some())
        .context("the build carries no download URL")?;
    Ok(SoftwareBuild {
        version: format!("{mc_version}-{id}"),
        url: text(download, "url").unwrap_or_default(),
        sha256: text(&download["checksums"], "sha256").context("the build has no checksum")?,
        size: download["size"].as_u64().unwrap_or(0),
        ..listed(mc_version, format!("{slug}-{mc_version}-{id}.jar"))
    })
}

// ─── Purpur ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct PurpurProject {
    versions: Vec<String>,
}

fn purpur_builds(project: &PurpurProject) -> Vec<SoftwareBuild> {
    project
        .versions
        .iter()
        .map(|version| listed(version, format!("purpur-{version}.jar")))
        .collect()
}

// ─── Pufferfish (Jenkins) ──────────────────────────────────────────────────

fn pufferfish_builds(jobs: &Value) -> Vec<SoftwareBuild> {
    let jobs = jobs["jobs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    jobs.iter()
        .filter_map(|job| {
            let name = text(job, "name")?;
            // `Pufferfish-Purpur-*` is the discontinued Purpur variant.
            if !name.strip_prefix("Pufferfish-")?.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let build = &job["lastSuccessfulBuild"];
            let number = build["number"].as_u64()?;
            let artifact = build["artifacts"].as_array()?.first()?;
            let filename = text(artifact, "fileName")?;
            let path = text(artifact, "relativePath")?;
            let mc_version = filename
                .split('-')
                .find(|part| parse_mc_version(part).is_some() && part.contains('.'))?
                .to_string();
            Some(SoftwareBuild {
                version: format!("{mc_version}-{number}"),
                url: format!("{PUFFERFISH_CI}/job/{name}/{number}/artifact/{path}"),
                ..listed(&mc_version, filename)
            })
        })
        .collect()
}

// ─── GitHub releases ───────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    /// `sha256:<hex>`; older assets have none.
    #[serde(default)]
    digest: Option<String>,
}

impl Asset {
    fn build(&self, version: String, mc_version: &str) -> SoftwareBuild {
        SoftwareBuild {
            version,
            url: self.browser_download_url.clone(),
            sha256: self
                .digest
                .as_deref()
                .and_then(|digest| digest.strip_prefix("sha256:"))
                .unwrap_or_default()
                .to_string(),
            size: self.size,
            ..listed(mc_version, self.name.clone())
        }
    }
}

fn releases(repository: &str) -> Result<Vec<Release>> {
    http_get_json(&format!(
        "https://api.github.com/repos/{repository}/releases?per_page=100"
    ))
}

/// Leaf tags one release per Minecraft version: `ver-1.21.4`.
fn leaf_builds(releases: &[Release]) -> Vec<SoftwareBuild> {
    releases
        .iter()
        .filter_map(|release| {
            let mc_version = release.tag_name.strip_prefix("ver-")?;
            let jar = release.assets.iter().find(|a| a.name.ends_with(".jar"))?;
            let version = jar.name.trim_end_matches(".jar").to_string();
            Some(jar.build(version, mc_version))
        })
        .collect()
}

/// Arclight ships one jar per loader:
/// `arclight-<loader>-<minecraft>-<version>.jar`.
fn arclight_builds(releases: &[Release]) -> Vec<SoftwareBuild> {
    releases
        .iter()
        .flat_map(|release| &release.assets)
        .filter_map(|asset| {
            let rest = asset.name.strip_prefix("arclight-")?.strip_suffix(".jar")?;
            let mut parts = rest.splitn(3, '-');
            let (loader, mc_version, version) = (parts.next()?, parts.next()?, parts.next()?);
            parse_mc_version(mc_version)?;
            Some(SoftwareBuild {
                loader_version: Some(format!("{loader}-{version}")),
                ..asset.build(rest.to_string(), mc_version)
            })
        })
        .collect()
}

/// The Rust engines tag `<version><separator><minecraft>[-<bedrock>]`.
fn native_builds(releases: &[Release], separator: &str, asset: &str) -> Vec<SoftwareBuild> {
    releases
        .iter()
        .filter(|release| !release.prerelease)
        .filter_map(|release| {
            let (_, game) = release.tag_name.split_once(separator)?;
            let mc_version = game.split('-').next()?;
            parse_mc_version(mc_version)?;
            let binary = release.assets.iter().find(|a| a.name == asset)?;
            Some(binary.build(release.tag_name.clone(), mc_version))
        })
        .collect()
}

fn steel_builds(releases: &[Release], asset: &str) -> Vec<SoftwareBuild> {
    native_builds(releases, "+mc", asset)
        .into_iter()
        .filter(|build| {
            parse_mc_version(&build.mc_version)
                .is_some_and(|mc| mc >= OLDEST_STEEL_WITH_PIPED_CONSOLE)
        })
        .collect()
}

fn pumpkin_asset() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("pumpkin-X64-Windows.exe"),
        ("windows", "aarch64") => Ok("pumpkin-ARM64-Windows.exe"),
        ("linux", "x86_64") => Ok("pumpkin-X64-Linux"),
        ("linux", "aarch64") => Ok("pumpkin-ARM64-Linux"),
        ("macos", "aarch64") => Ok("pumpkin-ARM64-macOS"),
        (os, arch) => Err(anyhow!("PumpkinMC has no build for {os} on {arch}")),
    }
}

fn steel_asset() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("steel-windows.exe"),
        ("linux", "x86_64") => Ok("steel-linux"),
        ("macos", "aarch64") => Ok("steel-macos"),
        (os, arch) => Err(anyhow!("SteelMC has no build for {os} on {arch}")),
    }
}

// ─── Forge, NeoForge (the installer is the engine) ─────────────────────────

fn forge_builds(versions: &BTreeMap<String, Vec<String>>) -> Vec<SoftwareBuild> {
    versions
        .iter()
        .filter(|(mc, _)| parse_mc_version(mc).is_some_and(|mc| mc >= OLDEST_FORGE_INSTALLER))
        .flat_map(|(mc_version, fulls)| fulls.iter().rev().map(move |full| (mc_version, full)))
        .filter_map(|(mc_version, full)| {
            let loader = full.strip_prefix(&format!("{mc_version}-"))?;
            let filename = format!("forge-{full}-installer.jar");
            Some(SoftwareBuild {
                version: full.clone(),
                loader_version: Some(loader.to_string()),
                url: format!(
                    "https://maven.minecraftforge.net/net/minecraftforge/forge/{full}/{filename}"
                ),
                ..listed(mc_version, filename)
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct MavenVersions {
    versions: Vec<String>,
}

fn neoforge_builds(maven: &MavenVersions) -> Vec<SoftwareBuild> {
    maven
        .versions
        .iter()
        .rev()
        .filter_map(|version| {
            let mc_version = neoforge_mc_version(version)?;
            let filename = format!("neoforge-{version}-installer.jar");
            Some(SoftwareBuild {
                version: version.clone(),
                loader_version: Some(version.clone()),
                url: format!(
                    "{NEOFORGE_MAVEN}/releases/net/neoforged/neoforge/{version}/{filename}"
                ),
                ..listed(&mc_version, filename)
            })
        })
        .collect()
}

/// `21.4.156` serves 1.21.4, `21.0.10` serves 1.21 and `26.1.2.7` serves
/// 26.1.2. Snapshot builds (`0.25w14…`, `…-alpha.1+snapshot-1`) are left out.
fn neoforge_mc_version(version: &str) -> Option<String> {
    if version.contains('+') || version.contains("alpha") {
        return None;
    }
    let release = version.split('-').next()?;
    let numbers: Vec<u32> = release
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let trimmed = |family: String, patch: u32| match patch {
        0 => family,
        patch => format!("{family}.{patch}"),
    };
    match numbers[..] {
        [year, drop, patch, _] if year >= FIRST_YEAR_VERSION => {
            Some(trimmed(format!("{year}.{drop}"), patch))
        }
        [minor, patch, _] if (20..FIRST_YEAR_VERSION).contains(&minor) => {
            Some(trimmed(format!("1.{minor}"), patch))
        }
        _ => None,
    }
}

// ─── Fabric, Quilt (meta) ──────────────────────────────────────────────────

#[derive(Deserialize)]
struct MetaVersion {
    version: String,
    #[serde(default)]
    stable: bool,
    #[serde(default)]
    url: String,
}

/// The loaders pair with every game version, so they ride beside the
/// builds instead of inside them.
fn meta_index(base: &str, file_prefix: &str) -> Result<(Vec<SoftwareBuild>, Vec<String>)> {
    let games: Vec<MetaVersion> = http_get_json(&format!("{base}/versions/game"))?;
    let loaders: Vec<MetaVersion> = http_get_json(&format!("{base}/versions/loader"))?;
    let builds = games
        .iter()
        .filter(|game| game.stable)
        .map(|game| listed(&game.version, format!("{file_prefix}-{}.jar", game.version)))
        .collect();
    Ok((builds, release_loaders(&loaders)))
}

/// `stable` marks only Fabric's newest loader and is missing on Quilt's,
/// so releases are told from betas by their version.
fn release_loaders(loaders: &[MetaVersion]) -> Vec<String> {
    loaders
        .iter()
        .map(|loader| loader.version.clone())
        .filter(|version| !version.contains('-') && !version.contains('+'))
        .collect()
}

fn newest_installer(base: &str) -> Result<(String, String)> {
    let installers: Vec<MetaVersion> = http_get_json(&format!("{base}/versions/installer"))?;
    installers
        .into_iter()
        .find(|installer| !installer.version.contains('-'))
        .map(|installer| (installer.version, installer.url))
        .context("the meta API lists no installer")
}

// ─── Mohist ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct MohistVersion {
    name: String,
}

#[derive(Deserialize)]
struct MohistBuild {
    id: u64,
    #[serde(default)]
    file_sha256: String,
}

fn mohist_builds() -> Result<Vec<SoftwareBuild>> {
    const PROJECT: &str = "https://api.mohistmc.com/project/mohist";
    let versions: Vec<MohistVersion> = http_get_json(&format!("{PROJECT}/versions"))?;
    let mut builds = Vec::new();
    for version in &versions {
        let mc_version = &version.name;
        match http_get_json::<Vec<MohistBuild>>(&format!("{PROJECT}/{mc_version}/builds")) {
            Ok(listed) => builds.extend(listed.iter().map(|b| mohist_build(PROJECT, mc_version, b))),
            Err(err) => tracing::warn!("Mohist {mc_version} did not list its builds: {err}"),
        }
    }
    Ok(builds)
}

fn mohist_build(project: &str, mc_version: &str, build: &MohistBuild) -> SoftwareBuild {
    let id = build.id;
    SoftwareBuild {
        version: format!("{mc_version}-{id}"),
        loader_version: Some(id.to_string()),
        url: format!("{project}/{mc_version}/builds/{id}/download"),
        sha256: build.file_sha256.clone(),
        ..listed(mc_version, format!("mohist-{mc_version}-{id}.jar"))
    }
}

// ─── Shared plumbing ──────────────────────────────────────────────────────

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn http_get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    let body = http_get_text(url)?;
    serde_json::from_str(&body).with_context(|| format!("reading the answer of {url}"))
}

/// A small blocking GET → text. Call it off the UI thread.
pub(crate) fn http_get_text(url: &str) -> Result<String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(30))
            .build()?;
        let response = client.get(url).send().await?;
        let status = response.status();
        if !status.is_success() {
            bail!("HTTP {status} for {url}");
        }
        Ok(response.text().await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse<T: DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn mc_versions(builds: &[SoftwareBuild]) -> Vec<&str> {
        builds.iter().map(|b| b.mc_version.as_str()).collect()
    }

    #[test]
    fn every_software_is_either_live_or_marked_unavailable() {
        for software in ServerSoftware::ALL {
            assert_eq!(
                has_live(software),
                software.unavailable_reason().is_none(),
                "{}",
                software.slug()
            );
        }
    }

    #[test]
    fn vanilla_keeps_releases_that_have_a_server() {
        let manifest: Manifest = parse(json!({"versions": [
            {"id": "26.4.1", "type": "release", "url": "https://x/a.json"},
            {"id": "25w01a", "type": "snapshot", "url": "https://x/b.json"},
            {"id": "1.21.3", "type": "release", "url": "https://x/c.json"},
            {"id": "1.0", "type": "release", "url": "https://x/d.json"}
        ]}));
        assert_eq!(mc_versions(&vanilla_builds(&manifest)), ["26.4.1", "1.21.3"]);
    }

    #[test]
    fn fill_versions_are_a_map_of_families() {
        let project: FillProject = parse(json!({
            "project": {"id": "paper", "name": "Paper"},
            "versions": {"1.21": ["1.21.11", "1.21.11-rc3", "1.21.4"], "26.4": ["26.4.1", "26.4-rc-2"]}
        }));
        assert_eq!(
            mc_versions(&fill_builds("paper", &project)),
            ["1.21.11", "1.21.4", "26.4.1"]
        );
    }

    #[test]
    fn a_fill_build_carries_its_id_and_checksum() {
        let latest = json!({
            "id": 6,
            "downloads": {"server:default": {
                "name": "folia-1.21.4-6.jar",
                "checksums": {"sha256": "dcf2"},
                "size": 12,
                "url": "https://x/folia.jar"
            }}
        });
        let build = fill_build("folia", "1.21.4", &latest).unwrap();
        assert_eq!(build.version, "1.21.4-6");
        assert_eq!(build.url, "https://x/folia.jar");
        assert_eq!(build.sha256, "dcf2");
        assert_eq!(build.size, 12);
        assert!(fill_build("folia", "1.21.4", &json!({"id": 6, "downloads": {}})).is_err());
    }

    #[test]
    fn purpur_versions_are_plain_strings() {
        let project: PurpurProject =
            parse(json!({"project": "purpur", "versions": ["1.21.4", "26.4.1"]}));
        assert_eq!(mc_versions(&purpur_builds(&project)), ["1.21.4", "26.4.1"]);
    }

    #[test]
    fn pufferfish_reads_the_minecraft_version_off_the_artifact() {
        let builds = pufferfish_builds(&json!({"jobs": [
            {"name": "Pufferfish-1.21", "lastSuccessfulBuild": {"number": 39, "artifacts": [
                {"fileName": "pufferfish-paperclip-1.21.10-R0.1-SNAPSHOT-mojmap.jar", "relativePath": "a/p.jar"}]}},
            {"name": "Pufferfish-Purpur-1.18", "lastSuccessfulBuild": {"number": 17, "artifacts": [
                {"fileName": "pufferfish-paperclip-1.18.1-R0.1-SNAPSHOT-reobf.jar", "relativePath": "b.jar"}]}},
            {"name": "Pufferfish-1.22", "lastSuccessfulBuild": null}
        ]}));
        assert_eq!(builds.len(), 1);
        assert_eq!(builds[0].version, "1.21.10-39");
        assert_eq!(
            builds[0].url,
            "https://ci.pufferfish.host/job/Pufferfish-1.21/39/artifact/a/p.jar"
        );
    }

    fn release(tag: &str, prerelease: bool, assets: &[&str]) -> Release {
        parse(json!({
            "tag_name": tag,
            "prerelease": prerelease,
            "assets": assets.iter().map(|name| json!({
                "name": name,
                "browser_download_url": format!("https://x/{name}"),
                "size": 5,
                "digest": "sha256:abcd"
            })).collect::<Vec<_>>()
        }))
    }

    #[test]
    fn leaf_tags_name_the_minecraft_version() {
        let builds = leaf_builds(&[
            release("ver-1.21.11", false, &["leaf-1.21.11-188.jar"]),
            release("purpur-1.19.3", false, &["old.jar"]),
        ]);
        assert_eq!(mc_versions(&builds), ["1.21.11"]);
        assert_eq!(builds[0].version, "leaf-1.21.11-188");
        assert_eq!(builds[0].sha256, "abcd");
    }

    #[test]
    fn arclight_pairs_a_loader_with_each_jar() {
        let builds = arclight_builds(&[release(
            "FeudalKings/1.0.1",
            false,
            &["arclight-neoforge-1.21.1-1.0.1-8ec9529.jar", "notes.txt"],
        )]);
        assert_eq!(builds.len(), 1);
        assert_eq!(builds[0].mc_version, "1.21.1");
        assert_eq!(
            builds[0].loader_version.as_deref(),
            Some("neoforge-1.0.1-8ec9529")
        );
    }

    #[test]
    fn the_rust_engines_read_the_minecraft_version_off_the_tag() {
        let pumpkin = native_builds(
            &[
                release("nightly", true, &["pumpkin"]),
                release("0.3.1+26.4.1-26.70", false, &["pumpkin"]),
                release("0.3.0+26.4-26.70", false, &["another-platform"]),
            ],
            "+",
            "pumpkin",
        );
        assert_eq!(mc_versions(&pumpkin), ["26.4.1"]);
        let steel = steel_builds(
            &[
                release("v0.17.3+mc26.3", false, &["steel"]),
                release("v0.15.5+mc26.2", false, &["steel"]),
            ],
            "steel",
        );
        assert_eq!(mc_versions(&steel), ["26.3"]);
        assert_eq!(steel[0].version, "v0.17.3+mc26.3");
    }

    #[test]
    fn forge_lists_newest_first_and_skips_versions_without_an_installer() {
        let versions: BTreeMap<String, Vec<String>> = parse(json!({
            "1.1": ["1.1-1.3.2.1"],
            "1.21.4": ["1.21.4-54.0.1", "1.21.4-54.1.0"]
        }));
        let builds = forge_builds(&versions);
        assert_eq!(builds.len(), 2);
        assert_eq!(builds[0].loader_version.as_deref(), Some("54.1.0"));
        assert!(builds[0]
            .url
            .ends_with("/1.21.4-54.1.0/forge-1.21.4-54.1.0-installer.jar"));
    }

    #[test]
    fn neoforge_versions_map_to_minecraft_versions() {
        let mc = |version| neoforge_mc_version(version);
        assert_eq!(mc("21.4.156").as_deref(), Some("1.21.4"));
        assert_eq!(mc("20.2.3-beta").as_deref(), Some("1.20.2"));
        assert_eq!(mc("21.0.10").as_deref(), Some("1.21"));
        assert_eq!(mc("26.1.2.7").as_deref(), Some("26.1.2"));
        assert_eq!(mc("26.4.0.1-beta").as_deref(), Some("26.4"));
        assert_eq!(mc("0.25w14craftmine.3-beta"), None);
        assert_eq!(mc("26.1.0.0-alpha.1+snapshot-1"), None);
    }

    #[test]
    fn beta_loaders_are_left_out() {
        let loaders: Vec<MetaVersion> = parse(json!([
            {"version": "0.31.0-beta.9"}, {"version": "0.30.0"}, {"version": "0.29.2"}
        ]));
        assert_eq!(release_loaders(&loaders), ["0.30.0", "0.29.2"]);
    }

    /// Asks every real source. Run it with
    /// `cargo test -p launcher-core live_sources -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_sources_list_versions_and_pin_a_download() {
        let mut failures = Vec::new();
        for software in ServerSoftware::ALL.into_iter().filter(|s| has_live(*s)) {
            let outcome = live_index(software).and_then(|index| {
                let mc_version = index.mc_versions()[0].clone();
                let loader = index.loader_versions_for_picker(&mc_version).first().cloned();
                let build = index
                    .find(&mc_version, loader.as_deref())
                    .context("the newest version has no build")?
                    .clone();
                let build = if build.url.is_empty() {
                    resolve_build(software, &mc_version, loader.as_deref())?
                } else {
                    build
                };
                let status = head_status(&build.url)?;
                println!(
                    "{:<11} {:>4} versions, {mc_version} {loader:?} -> {status} {}",
                    software.slug(),
                    index.mc_versions().len(),
                    build.url
                );
                if status >= 400 {
                    bail!("HTTP {status} for {}", build.url);
                }
                Ok(())
            });
            if let Err(err) = outcome {
                failures.push(format!("{}: {err:#}", software.slug()));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    fn head_status(url: &str) -> Result<u16> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let client = reqwest::Client::builder().user_agent(USER_AGENT).build()?;
            Ok(client.head(url).send().await?.status().as_u16())
        })
    }
}
