//! The host's settings in its engine's own files: `server.properties`,
//! `pumpkin.toml`, or SteelMC's `config/` folder.
//!
//! Files that exist are edited, never regenerated: the engine and the
//! user keep their own keys in them.

use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use toml::{Table, Value};

use super::{Difficulty, ServerHost, ServerSoftware};

/// SteelMC's files the wizard's answers go into.
pub(crate) const STEEL_FILES: [&str; 2] = ["config.toml", "worlds.toml"];

/// Write the host's settings into its folder.
pub fn write(dir: &Path, host: &ServerHost) -> Result<()> {
    match host.software {
        ServerSoftware::Pumpkin => edit_toml(&dir.join("pumpkin.toml"), |table| {
            write_pumpkin(table, host);
        }),
        ServerSoftware::Steel => {
            let [config, worlds] = STEEL_FILES.map(|file| dir.join("config").join(file));
            edit_toml(&config, |table| write_steel_config(table, host))?;
            edit_toml(&worlds, |table| write_steel_worlds(table, host))
        }
        _ => {
            let path = dir.join("server.properties");
            let current = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(err) => {
                    return Err(err).with_context(|| format!("reading {}", path.display()))
                }
            };
            fs::write(&path, merge_properties(&current, &properties(host)))
                .with_context(|| format!("writing {}", path.display()))
        }
    }
}

/// The wizard's answers as `server.properties` pairs.
fn properties(host: &ServerHost) -> Vec<(&'static str, String)> {
    let (difficulty, hardcore) = host.difficulty.properties_pair();
    let mut pairs = vec![
        ("motd", escape_property(&host.motd)),
        ("gamemode", host.game_mode.as_str().to_string()),
        ("difficulty", difficulty.to_string()),
        ("hardcore", hardcore.to_string()),
        ("white-list", host.join.white_list().to_string()),
        ("online-mode", (!host.offline_accounts).to_string()),
    ];
    if !host.seed.trim().is_empty() {
        pairs.push(("level-seed", escape_property(host.seed.trim())));
    }
    pairs
}

fn escape_property(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
}

/// Replace the given keys where they stand and append the missing ones;
/// every other line stays as it is.
fn merge_properties(current: &str, pairs: &[(&'static str, String)]) -> String {
    let mut missing: Vec<&(&str, String)> = pairs.iter().collect();
    let mut lines: Vec<String> = current
        .lines()
        .map(|line| {
            let key = line.split('=').next().unwrap_or_default().trim();
            match missing.iter().position(|(name, _)| *name == key) {
                Some(at) => {
                    let (name, value) = missing.remove(at);
                    format!("{name}={value}")
                }
                None => line.to_string(),
            }
        })
        .collect();
    lines.extend(missing.iter().map(|(name, value)| format!("{name}={value}")));
    lines.join("\n") + "\n"
}

fn edit_toml(path: &Path, edit: impl FnOnce(&mut Table)) -> Result<()> {
    let mut table: Table = if path.is_file() {
        fs::read_to_string(path)?
            .parse()
            .with_context(|| format!("reading {}", path.display()))?
    } else {
        Table::new()
    };
    edit(&mut table);
    fs::write(path, toml::to_string(&table)?)
        .with_context(|| format!("writing {}", path.display()))
}

/// The table at `path`, created where it is missing.
fn section<'a>(table: &'a mut Table, path: &[&str]) -> Option<&'a mut Table> {
    path.iter().try_fold(table, |table, name| {
        table
            .entry(name.to_string())
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
    })
}

fn set(table: &mut Table, key: &str, value: impl Into<Value>) {
    table.insert(key.to_string(), value.into());
}

fn write_pumpkin(table: &mut Table, host: &ServerHost) {
    let friends_only = host.join.white_list();
    set(table, "default_gamemode", host.game_mode.label());
    set(table, "default_difficulty", plain_difficulty(host.difficulty).label());
    set(table, "white_list", friends_only);
    set(table, "enforce_whitelist", friends_only);
    if !host.seed.trim().is_empty() {
        set(table, "seed", host.seed.trim());
    }
    if let Some(java) = section(table, &["networking", "java"]) {
        set(java, "motd", host.motd.as_str());
        set(java, "online_mode", !host.offline_accounts);
    }
}

fn write_steel_config(table: &mut Table, host: &ServerHost) {
    if let Some(server) = section(table, &["server"]) {
        set(server, "motd", host.motd.as_str());
        set(server, "online_mode", !host.offline_accounts);
    }
}

fn write_steel_worlds(table: &mut Table, host: &ServerHost) {
    set(table, "seed", host.seed.trim());
    set(table, "default_gamemode", host.game_mode.as_str());
    set(table, "difficulty", host.difficulty.properties_pair().0);
}

/// The Rust engines have no hardcore; an old manifest may still carry it.
fn plain_difficulty(difficulty: Difficulty) -> Difficulty {
    match difficulty {
        Difficulty::Hardcore => Difficulty::Hard,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GameMode, JoinPolicy};
    use super::*;

    fn host(software: ServerSoftware) -> ServerHost {
        ServerHost {
            motd: "Hi \"all\"".to_string(),
            seed: "42".to_string(),
            game_mode: GameMode::Creative,
            difficulty: Difficulty::Hard,
            join: JoinPolicy::Friends,
            offline_accounts: true,
            ..serde_json::from_value(serde_json::json!({
                "name": "Test",
                "software": software,
                "mc_version": "26.3"
            }))
            .unwrap()
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("folamc-settings-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config")).unwrap();
        dir
    }

    fn read_toml(path: &Path) -> Table {
        fs::read_to_string(path).unwrap().parse().unwrap()
    }

    #[test]
    fn saving_keeps_the_properties_the_wizard_does_not_own() {
        let dir = temp_dir("keep");
        let path = dir.join("server.properties");
        fs::write(&path, "#Minecraft server properties\nserver-port=25570\nmotd=Old\nmax-players=5\n")
            .unwrap();
        write(&dir, &host(ServerSoftware::Paper)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("#Minecraft server properties\nserver-port=25570\nmotd=Hi \"all\"\n"));
        assert!(text.contains("max-players=5\n"));
        assert!(text.contains("white-list=true\n"));
        assert_eq!(text.matches("motd=").count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let dir = temp_dir("unreadable");
        let path = dir.join("server.properties");
        fs::write(&path, b"motd=caf\xe9\n").unwrap();
        assert!(write(&dir, &host(ServerSoftware::Paper)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"motd=caf\xe9\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_message_cannot_add_properties_of_its_own() {
        let mut host = host(ServerSoftware::Paper);
        host.motd = "Hi\nenable-rcon=true".to_string();
        let text = merge_properties("", &properties(&host));
        assert!(text.contains("motd=Hi\\nenable-rcon=true\n"));
        assert!(!text.lines().any(|line| line.starts_with("enable-rcon")));
    }

    #[test]
    fn pumpkin_gets_its_own_file() {
        let dir = temp_dir("pumpkin");
        write(&dir, &host(ServerSoftware::Pumpkin)).unwrap();
        let table = read_toml(&dir.join("pumpkin.toml"));
        assert_eq!(table["default_gamemode"].as_str(), Some("Creative"));
        assert_eq!(table["default_difficulty"].as_str(), Some("Hard"));
        assert_eq!(table["seed"].as_str(), Some("42"));
        assert_eq!(table["white_list"].as_bool(), Some(true));
        assert_eq!(table["networking"]["java"]["online_mode"].as_bool(), Some(false));
        assert!(!dir.join("server.properties").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn steel_keeps_the_rest_of_its_defaults() {
        let dir = temp_dir("steel");
        let config = dir.join("config");
        fs::write(config.join("config.toml"), "[server]\nserver_port = 25565\nmotd = \"A\"\n").unwrap();
        fs::write(config.join("worlds.toml"), "save_path = \"saves\"\nseed = \"\"\n").unwrap();
        write(&dir, &host(ServerSoftware::Steel)).unwrap();
        let server = read_toml(&config.join("config.toml"));
        assert_eq!(server["server"]["server_port"].as_integer(), Some(25565));
        assert_eq!(server["server"]["motd"].as_str(), Some("Hi \"all\""));
        let worlds = read_toml(&config.join("worlds.toml"));
        assert_eq!(worlds["save_path"].as_str(), Some("saves"));
        assert_eq!(worlds["difficulty"].as_str(), Some("hard"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
