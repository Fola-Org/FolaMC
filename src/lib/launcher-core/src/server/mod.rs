//! The Server tab's model — hosted Minecraft servers.
//!
//! The Server tab is a local hosting panel: the user creates a server in a
//! two-page wizard, the launcher writes the server's own files under
//! [`hosts_dir`]/`<name>/`, and the server ENGINE (the Paper jar, the
//! Fabric server jar, the Pumpkin binary…) is downloaded ONCE into the
//! shared store ([`software_store_dir`]) and referenced by every host that
//! runs the same software + version — the same disk trick the Java manager
//! plays with runtimes. Hosts spend space on worlds, not on repeated jars.
//!
//! The layout (under `folamc/launcher/`):
//!
//! ```text
//! server/
//! ├── hosts/<name>/                    — one folder per hosted server
//! │   ├── folamc-server.json           — this manifest ([`ServerHost`])
//! │   ├── server.properties            — generated from the wizard answers
//! │   ├── eula.txt                     — eula=true (only after the checkbox)
//! │   ├── world/                       — New World: empty · Existing: copied in
//! │   ├── start.sh / start.bat         — launch the SHARED engine by relative path
//! │   └── logs/
//! ├── html/<software>/index.json       — the per-software version index (cached)
//! └── html/download/<software>/<version>/  — the SHARED engine store
//! ```
//!
//! Deleting a host never touches the shared store — other hosts may share
//! the same engine folder.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod catalog;
pub mod host;
pub mod launch;
pub mod settings;
mod setup;
pub mod sources;
pub mod store;

use crate::config;

// ─── Paths ─────────────────────────────────────────────────────────────────

/// `folamc/launcher/server` — the hosting panel's root.
pub fn server_root() -> Result<PathBuf> {
    Ok(config::launcher_root()?.join("server"))
}

/// `folamc/launcher/server/hosts` — one folder per hosted server.
pub fn hosts_dir() -> Result<PathBuf> {
    Ok(server_root()?.join("hosts"))
}

/// `folamc/launcher/server/html` — the per-software version indexes.
pub fn html_dir() -> Result<PathBuf> {
    Ok(server_root()?.join("html"))
}

/// `folamc/launcher/server/html/download` — the SHARED engine store.
pub fn software_store_dir() -> Result<PathBuf> {
    Ok(html_dir()?.join("download"))
}

/// `folamc/launcher/server/html/download/<software>/<version>` — one
/// downloaded engine, shared by every host on that software + version.
pub fn software_version_dir(software: ServerSoftware, version: &str) -> Result<PathBuf> {
    Ok(software_store_dir()?.join(software.slug()).join(version))
}

/// `folamc/launcher/server/html/<software>/index.json` — the cached index.
pub fn software_index_path(software: ServerSoftware) -> Result<PathBuf> {
    Ok(html_dir()?.join(software.slug()).join("index.json"))
}

/// `folamc/launcher/server/hosts/<name>` — one host's own folder.
pub fn host_dir(name: &str) -> Result<PathBuf> {
    Ok(hosts_dir()?.join(name))
}

// ─── Software categories ───────────────────────────────────────────────────

/// The six software families the wizard's first page groups by.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SoftwareCategory {
    /// Mojang's own servers: Vanilla + Bedrock.
    Official,
    /// The classic plugin servers: CraftBukkit, Spigot.
    Plugin,
    /// The performance plugin servers: Paper, Purpur, Pufferfish, Leaf, Folia.
    OptimizedPlugin,
    /// The modded servers: Forge, NeoForge, Fabric, Quilt.
    Modded,
    /// Forge + plugin hybrids: Arclight, Mohist, CardBoard.
    Hybrid,
    /// The Rust-written engines: Pumpkin, Steel, Horizon, Sunrise.
    RustBased,
}

impl SoftwareCategory {
    /// Every category, in the wizard's display order.
    pub const ALL: [SoftwareCategory; 6] = [
        SoftwareCategory::Official,
        SoftwareCategory::Plugin,
        SoftwareCategory::OptimizedPlugin,
        SoftwareCategory::Modded,
        SoftwareCategory::Hybrid,
        SoftwareCategory::RustBased,
    ];

    /// The category's name as the wizard's chip shows it.
    pub fn label(self) -> &'static str {
        match self {
            SoftwareCategory::Official => "Official",
            SoftwareCategory::Plugin => "Plugin Server",
            SoftwareCategory::OptimizedPlugin => "Optimized Plugin Server",
            SoftwareCategory::Modded => "Modded Server",
            SoftwareCategory::Hybrid => "Hybrid Server",
            SoftwareCategory::RustBased => "Rust Based",
        }
    }
}

// ─── Software ──────────────────────────────────────────────────────────────

/// Every server software the wizard offers — 20 entries across the six
/// [`SoftwareCategory`] families. Serialized as its snake_case slug
/// (`"paper"`, `"steel"`…), so a manifest reads the same as the folders.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerSoftware {
    Vanilla,
    Bedrock,
    CraftBukkit,
    Spigot,
    Paper,
    Purpur,
    Pufferfish,
    Leaf,
    Folia,
    Forge,
    NeoForge,
    Fabric,
    Quilt,
    Arclight,
    Mohist,
    Cardboard,
    Pumpkin,
    Steel,
    Horizon,
    Sunrise,
}

impl ServerSoftware {
    /// Every software, in the catalogue's display order.
    pub const ALL: [ServerSoftware; 20] = [
        ServerSoftware::Vanilla,
        ServerSoftware::Bedrock,
        ServerSoftware::CraftBukkit,
        ServerSoftware::Spigot,
        ServerSoftware::Paper,
        ServerSoftware::Purpur,
        ServerSoftware::Pufferfish,
        ServerSoftware::Leaf,
        ServerSoftware::Folia,
        ServerSoftware::Forge,
        ServerSoftware::NeoForge,
        ServerSoftware::Fabric,
        ServerSoftware::Quilt,
        ServerSoftware::Arclight,
        ServerSoftware::Mohist,
        ServerSoftware::Cardboard,
        ServerSoftware::Pumpkin,
        ServerSoftware::Steel,
        ServerSoftware::Horizon,
        ServerSoftware::Sunrise,
    ];

    /// The software's folder / index name — lowercase, no spaces.
    pub fn slug(self) -> &'static str {
        match self {
            ServerSoftware::Vanilla => "vanilla",
            ServerSoftware::Bedrock => "bedrock",
            ServerSoftware::CraftBukkit => "craftbukkit",
            ServerSoftware::Spigot => "spigot",
            ServerSoftware::Paper => "paper",
            ServerSoftware::Purpur => "purpur",
            ServerSoftware::Pufferfish => "pufferfish",
            ServerSoftware::Leaf => "leaf",
            ServerSoftware::Folia => "folia",
            ServerSoftware::Forge => "forge",
            ServerSoftware::NeoForge => "neoforge",
            ServerSoftware::Fabric => "fabric",
            ServerSoftware::Quilt => "quilt",
            ServerSoftware::Arclight => "arclight",
            ServerSoftware::Mohist => "mohist",
            ServerSoftware::Cardboard => "cardboard",
            ServerSoftware::Pumpkin => "pumpkin",
            ServerSoftware::Steel => "steelmc",
            ServerSoftware::Horizon => "horizon",
            ServerSoftware::Sunrise => "sunrise",
        }
    }

    /// The software's name as the wizard's cards show it.
    pub fn label(self) -> &'static str {
        match self {
            ServerSoftware::Vanilla => "Minecraft Vanilla",
            ServerSoftware::Bedrock => "Minecraft Bedrock",
            ServerSoftware::CraftBukkit => "CraftBukkit",
            ServerSoftware::Spigot => "Spigot",
            ServerSoftware::Paper => "PaperMC",
            ServerSoftware::Purpur => "Purpur",
            ServerSoftware::Pufferfish => "Pufferfish",
            ServerSoftware::Leaf => "Leaf",
            ServerSoftware::Folia => "Folia",
            ServerSoftware::Forge => "Forge",
            ServerSoftware::NeoForge => "NeoForge",
            ServerSoftware::Fabric => "Fabric",
            ServerSoftware::Quilt => "Quilt",
            ServerSoftware::Arclight => "Arclight",
            ServerSoftware::Mohist => "Mohist",
            ServerSoftware::Cardboard => "CardBoard",
            ServerSoftware::Pumpkin => "PumpkinMC",
            ServerSoftware::Steel => "SteelMC",
            ServerSoftware::Horizon => "Horizon Server",
            ServerSoftware::Sunrise => "Sunrise Server",
        }
    }

    /// Which wizard family the software belongs to.
    pub fn category(self) -> SoftwareCategory {
        match self {
            ServerSoftware::Vanilla | ServerSoftware::Bedrock => SoftwareCategory::Official,
            ServerSoftware::CraftBukkit | ServerSoftware::Spigot => SoftwareCategory::Plugin,
            ServerSoftware::Paper
            | ServerSoftware::Purpur
            | ServerSoftware::Pufferfish
            | ServerSoftware::Leaf
            | ServerSoftware::Folia => SoftwareCategory::OptimizedPlugin,
            ServerSoftware::Forge
            | ServerSoftware::NeoForge
            | ServerSoftware::Fabric
            | ServerSoftware::Quilt => SoftwareCategory::Modded,
            ServerSoftware::Arclight | ServerSoftware::Mohist | ServerSoftware::Cardboard => {
                SoftwareCategory::Hybrid
            }
            ServerSoftware::Pumpkin
            | ServerSoftware::Steel
            | ServerSoftware::Horizon
            | ServerSoftware::Sunrise => SoftwareCategory::RustBased,
        }
    }

    /// Whether the engine runs on the Java edition line (a Java process
    /// with the shared jar). Bedrock and the Rust engines do not.
    pub fn java_based(self) -> bool {
        !matches!(
            self,
            ServerSoftware::Bedrock
                | ServerSoftware::Pumpkin
                | ServerSoftware::Steel
                | ServerSoftware::Horizon
                | ServerSoftware::Sunrise
        )
    }

    /// Whether the wizard shows a modloader version picker for this
    /// software — the Modded and Hybrid families pair their own build
    /// version with the Minecraft version. Official and the plugin
    /// families have no modloader to pick.
    pub fn takes_loader(self) -> bool {
        matches!(
            self.category(),
            SoftwareCategory::Modded | SoftwareCategory::Hybrid
        )
    }

    /// Why this software cannot be created yet; `None` when it can.
    pub fn unavailable_reason(self) -> Option<&'static str> {
        match self {
            ServerSoftware::Bedrock => {
                Some("Bedrock ships as an archive with its own settings format")
            }
            ServerSoftware::CraftBukkit | ServerSoftware::Spigot => {
                Some("SpigotMC offers no downloads — it has to be built with BuildTools")
            }
            ServerSoftware::Cardboard => {
                Some("CardBoard is a Fabric mod — it needs a Fabric server around it")
            }
            ServerSoftware::Horizon | ServerSoftware::Sunrise => {
                Some("this engine needs game files prepared before it can start")
            }
            _ => None,
        }
    }

    /// Whether the download is an installer that has to run in the host's
    /// own folder, instead of a jar every host can share.
    pub fn installs_into_host(self) -> bool {
        matches!(
            self,
            ServerSoftware::Forge | ServerSoftware::NeoForge | ServerSoftware::Quilt
        )
    }

    /// Whether the engine can keep strangers out ([`JoinPolicy::Friends`]).
    pub fn supports_whitelist(self) -> bool {
        self != ServerSoftware::Steel
    }

    /// Whether the engine opens a vanilla world folder.
    pub fn supports_existing_world(self) -> bool {
        self != ServerSoftware::Steel
    }

    /// Whether the Hardcore difficulty is offered for this software on
    /// this Minecraft version. Hardcore is a Java-edition feature; Bedrock
    /// and the Rust engines never offer it, and pre-1.0 Java versions
    /// predate it.
    pub fn supports_hardcore(self, mc_version: &str) -> bool {
        self.java_based() && mc_version_at_least(mc_version, 1, 0)
    }
}

/// Whether `version` (like `1.21.4`) is at least `major.minor`. An
/// unparseable version counts as "modern" — the gate stays permissive
/// rather than hiding options over a parsing quirk.
pub fn mc_version_at_least(version: &str, major: u32, minor: u32) -> bool {
    match parse_mc_version(version) {
        Some((ma, mi, _)) => (ma, mi) >= (major, minor),
        None => true,
    }
}

/// Parse `1.21.4` into `(1, 21, 4)`. Snapshots and odd strings return
/// `None` (the caller decides what that means).
pub fn parse_mc_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.trim().split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

// ─── The wizard's answers ───────────────────────────────────────────────────

/// The world a host runs: a fresh one, or an existing folder copied in.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WorldChoice {
    /// An empty `world/` folder — the engine generates one on first run.
    New,
    /// An existing world folder, copied into the host on create.
    Existing {
        /// The absolute path picked in the wizard.
        #[serde(default)]
        source: String,
    },
}

impl Default for WorldChoice {
    fn default() -> Self {
        WorldChoice::New
    }
}

/// The game mode written to `server.properties`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
}

impl GameMode {
    pub const ALL: [GameMode; 3] = [GameMode::Survival, GameMode::Creative, GameMode::Adventure];

    /// The `gamemode=` value in `server.properties`.
    pub fn as_str(self) -> &'static str {
        match self {
            GameMode::Survival => "survival",
            GameMode::Creative => "creative",
            GameMode::Adventure => "adventure",
        }
    }

    /// The name the wizard's segmented button shows.
    pub fn label(self) -> &'static str {
        match self {
            GameMode::Survival => "Survival",
            GameMode::Creative => "Creative",
            GameMode::Adventure => "Adventure",
        }
    }
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode::Survival
    }
}

/// The difficulty written to `server.properties`. The wizard offers
/// Peaceful / Easy / Hard / Hardcore — Hardcore is a Java-edition feature
/// gated by [`ServerSoftware::supports_hardcore`] and lands as
/// `difficulty=hard` + `hardcore=true`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Peaceful,
    Easy,
    Hard,
    Hardcore,
}

impl Difficulty {
    /// Every difficulty, in the wizard's order.
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Peaceful,
        Difficulty::Easy,
        Difficulty::Hard,
        Difficulty::Hardcore,
    ];

    /// The `difficulty=` value plus the `hardcore=` flag for the
    /// properties file.
    pub fn properties_pair(self) -> (&'static str, bool) {
        match self {
            Difficulty::Peaceful => ("peaceful", false),
            Difficulty::Easy => ("easy", false),
            Difficulty::Hard => ("hard", false),
            Difficulty::Hardcore => ("hard", true),
        }
    }

    /// The name the wizard's segmented button shows.
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Peaceful => "Peaceful",
            Difficulty::Easy => "Easy",
            Difficulty::Hard => "Hard",
            Difficulty::Hardcore => "Hardcore",
        }
    }
}

impl Default for Difficulty {
    fn default() -> Self {
        Difficulty::Easy
    }
}

/// Who may join the host — `white-list` in `server.properties`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinPolicy {
    /// Only whitelisted friends (`white-list=true`).
    Friends,
    /// Anyone who knows the address (`white-list=false`).
    Everyone,
}

impl JoinPolicy {
    /// The `white-list=` value in `server.properties`.
    pub fn white_list(self) -> bool {
        matches!(self, JoinPolicy::Friends)
    }

    /// The name the wizard's segmented button shows.
    pub fn label(self) -> &'static str {
        match self {
            JoinPolicy::Friends => "Friend only",
            JoinPolicy::Everyone => "Everyone with the address",
        }
    }
}

impl Default for JoinPolicy {
    fn default() -> Self {
        JoinPolicy::Friends
    }
}

// ─── The host manifest ─────────────────────────────────────────────────────

/// One hosted server — the wizard's answers, persisted as
/// `folamc-server.json` in the host's folder. Everything except the
/// identity triple (`name`, `software`, `mc_version`) is serde-defaulted,
/// so an older manifest missing a newer field still loads.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ServerHost {
    /// The display name — also the host's folder name (validated by
    /// [`validate_host_name`]).
    pub name: String,
    /// The engine this host runs.
    pub software: ServerSoftware,
    /// The Minecraft version, like `1.21.4`.
    pub mc_version: String,
    /// The modloader build version — only Modded/Hybrid software carry
    /// one (see [`ServerSoftware::takes_loader`]).
    #[serde(default)]
    pub loader_version: Option<String>,
    /// The message of the day (`motd` in `server.properties`).
    #[serde(default)]
    pub motd: String,
    /// The world the host runs.
    #[serde(default)]
    pub world: WorldChoice,
    /// `level-seed` — empty means the engine picks a random one.
    #[serde(default)]
    pub seed: String,
    /// `gamemode` in `server.properties`.
    #[serde(default)]
    pub game_mode: GameMode,
    /// `difficulty` + `hardcore` in `server.properties`.
    #[serde(default)]
    pub difficulty: Difficulty,
    /// `white-list` in `server.properties`.
    #[serde(default)]
    pub join: JoinPolicy,
    /// `online-mode=false` — allows offline/cracked accounts.
    #[serde(default)]
    pub offline_accounts: bool,
    /// The user ticked the Minecraft EULA checkbox. Hosts are only ever
    /// written with this `true`; the field keeps the manifest honest.
    #[serde(default)]
    pub eula_accepted: bool,
    /// Unix seconds the host was created.
    #[serde(default)]
    pub created_unix: u64,
    /// The shared store's build version this host references
    /// (`1.21.4-121`) — the folder under `html/download/<software>/`.
    #[serde(default)]
    pub engine_version: String,
    /// The engine's file name inside that shared folder — what the start
    /// scripts launch. Never copied into the host.
    #[serde(default)]
    pub engine_file: String,
}

/// The longest server name the wizard accepts.
pub const MAX_HOST_NAME: usize = 48;

/// Validate a server name before it becomes a folder: 1..=48 chars of
/// letters, digits, spaces, `_` or `-`. No dots, no separators — a name
/// can never escape `hosts/`.
pub fn validate_host_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("the server name cannot be empty");
    }
    if trimmed.len() > MAX_HOST_NAME {
        bail!("the server name is longer than {MAX_HOST_NAME} characters");
    }
    if let Some(bad) = trimmed
        .chars()
        .find(|c| !(c.is_alphanumeric() || *c == ' ' || *c == '_' || *c == '-'))
    {
        bail!("the server name cannot contain '{bad}'");
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_has_20_unique_entries() {
        let mut slugs = Vec::new();
        let mut labels = Vec::new();
        for software in ServerSoftware::ALL {
            slugs.push(software.slug());
            labels.push(software.label());
        }
        slugs.sort_unstable();
        labels.sort_unstable();
        slugs.dedup();
        labels.dedup();
        assert_eq!(slugs.len(), 20, "every slug is unique");
        assert_eq!(labels.len(), 20, "every label is unique");
    }

    #[test]
    fn the_categories_partition_the_catalogue() {
        let count =
            |category| ServerSoftware::ALL.iter().filter(|s| s.category() == category).count();
        assert_eq!(count(SoftwareCategory::Official), 2);
        assert_eq!(count(SoftwareCategory::Plugin), 2);
        assert_eq!(count(SoftwareCategory::OptimizedPlugin), 5);
        assert_eq!(count(SoftwareCategory::Modded), 4);
        assert_eq!(count(SoftwareCategory::Hybrid), 3);
        assert_eq!(count(SoftwareCategory::RustBased), 4);
        assert_eq!(
            ServerSoftware::ALL.len(),
            2 + 2 + 5 + 4 + 3 + 4,
            "the six families cover every entry"
        );
    }

    #[test]
    fn only_modded_and_hybrid_take_a_modloader() {
        for software in ServerSoftware::ALL {
            let expected = matches!(
                software.category(),
                SoftwareCategory::Modded | SoftwareCategory::Hybrid
            );
            assert_eq!(software.takes_loader(), expected, "{}", software.slug());
        }
    }

    #[test]
    fn hardcore_is_a_java_edition_feature() {
        assert!(ServerSoftware::Vanilla.supports_hardcore("1.21.4"));
        assert!(ServerSoftware::Paper.supports_hardcore("1.8.9"));
        assert!(!ServerSoftware::Vanilla.supports_hardcore("0.30.2"));
        assert!(!ServerSoftware::Bedrock.supports_hardcore("1.21.4"));
        assert!(!ServerSoftware::Pumpkin.supports_hardcore("1.21.4"));
    }

    #[test]
    fn version_parsing_reads_release_triples() {
        assert_eq!(parse_mc_version("1.21.4"), Some((1, 21, 4)));
        assert_eq!(parse_mc_version("1.21"), Some((1, 21, 0)));
        assert_eq!(parse_mc_version("26.1"), Some((26, 1, 0)));
        assert_eq!(parse_mc_version("snapshot"), None);
        assert!(mc_version_at_least("1.21.4", 1, 0));
        assert!(!mc_version_at_least("0.30", 1, 0));
    }

    #[test]
    fn serde_round_trips_a_full_host() {
        let host = ServerHost {
            name: "Friends SMP".to_string(),
            software: ServerSoftware::Paper,
            mc_version: "1.21.4".to_string(),
            loader_version: None,
            motd: "Welcome to the SMP".to_string(),
            world: WorldChoice::Existing {
                source: "/home/me/old-world".to_string(),
            },
            seed: "8675309".to_string(),
            game_mode: GameMode::Survival,
            difficulty: Difficulty::Hard,
            join: JoinPolicy::Friends,
            offline_accounts: false,
            eula_accepted: true,
            created_unix: 1_700_000_000,
            engine_version: "1.21.4-121".to_string(),
            engine_file: "paper-1.21.4-121.jar".to_string(),
        };
        let json = serde_json::to_string(&host).unwrap();
        let back: ServerHost = serde_json::from_str(&json).unwrap();
        assert_eq!(back, host);
    }

    #[test]
    fn an_older_manifest_loads_with_defaults() {
        let json = r#"{
            "name": "Old host",
            "software": "paper",
            "mc_version": "1.20.1"
        }"#;
        let host: ServerHost = serde_json::from_str(json).unwrap();
        assert_eq!(host.motd, "");
        assert_eq!(host.world, WorldChoice::New);
        assert_eq!(host.game_mode, GameMode::Survival);
        assert_eq!(host.difficulty, Difficulty::Easy);
        assert_eq!(host.join, JoinPolicy::Friends);
        assert!(!host.offline_accounts);
        assert!(!host.eula_accepted);
        assert_eq!(host.created_unix, 0);
    }

    #[test]
    fn world_choice_keeps_its_tagged_shape() {
        let json = serde_json::to_string(&WorldChoice::New).unwrap();
        assert_eq!(json, r#"{"mode":"new"}"#);
        let json = serde_json::to_string(&WorldChoice::Existing {
            source: "/tmp/w".to_string(),
        })
        .unwrap();
        assert_eq!(json, r#"{"mode":"existing","source":"/tmp/w"}"#);
    }

    #[test]
    fn names_cannot_escape_the_hosts_folder() {
        assert_eq!(
            validate_host_name("  My Server 2  ").unwrap(),
            "My Server 2"
        );
        assert!(validate_host_name("").is_err());
        assert!(validate_host_name("   ").is_err());
        assert!(validate_host_name("..").is_err());
        assert!(validate_host_name("a/b").is_err());
        assert!(validate_host_name("a\\b").is_err());
        assert!(validate_host_name("a.b").is_err());
        assert!(validate_host_name(&"x".repeat(49)).is_err());
        assert!(validate_host_name(&"x".repeat(48)).is_ok());
    }

    #[test]
    fn properties_values_match_vanilla() {
        assert_eq!(GameMode::Adventure.as_str(), "adventure");
        assert_eq!(Difficulty::Hardcore.properties_pair(), ("hard", true));
        assert_eq!(Difficulty::Easy.properties_pair(), ("easy", false));
        assert!(JoinPolicy::Friends.white_list());
        assert!(!JoinPolicy::Everyone.white_list());
    }
}
