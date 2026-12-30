//! Hosts — `hosts/<name>/`: create, list, load, delete.
//!
//! A host folder holds only what is uniquely the server's: its manifest,
//! `server.properties`, `eula.txt`, the `world/` folder, logs, and the
//! start scripts. The engine itself is NEVER copied in — the scripts
//! launch the shared store's jar by a relative path
//! (`../../html/download/<software>/<build>/<file>`), so a hundred hosts
//! share one download. Deleting a host removes only its own folder.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

use super::{host_dir, hosts_dir, launch, settings, validate_host_name, ServerHost};

/// The host manifest's file name inside a host folder.
pub const HOST_MANIFEST_NAME: &str = "folamc-server.json";

/// Create a host folder from the wizard's answers. Writes the manifest,
/// `server.properties`, `eula.txt` (only when the EULA was accepted), the
/// world (a fresh empty folder, or the picked folder copied in), and the
/// start scripts referencing the shared engine. Returns the host folder.
pub fn create(host: &ServerHost) -> Result<PathBuf> {
    let dir = host_dir(&host.name)?;
    check_new(&dir, host)?;
    let created = create_in(&dir, host).and_then(|dir| {
        super::setup::prepare(&dir, host)?;
        write_start_scripts(&dir, host)?;
        Ok(dir)
    });
    if created.is_err() {
        // A half-made folder would block its name for the next try.
        let _ = fs::remove_dir_all(&dir);
    }
    created
}

/// Whether the wizard's answers can become a host — cheap, so it runs
/// before anything is downloaded.
pub fn validate(host: &ServerHost) -> Result<()> {
    check_new(&host_dir(&host.name)?, host)
}

fn check_new(dir: &Path, host: &ServerHost) -> Result<()> {
    let name = validate_host_name(&host.name)?;
    if name != host.name {
        bail!("the server name needs trimming before it becomes a folder");
    }
    if dir.exists() {
        bail!("a server named '{name}' already exists");
    }
    if host.join.white_list() && !host.software.supports_whitelist() {
        bail!(
            "{} has no whitelist — it can only be open to everyone with the address",
            host.software.label()
        );
    }
    if let super::WorldChoice::Existing { source } = &host.world {
        if !host.software.supports_existing_world() {
            bail!("{} cannot open an existing world yet", host.software.label());
        }
        if !Path::new(source).join("level.dat").is_file() {
            bail!("'{source}' is not a world folder (it has no level.dat)");
        }
    }
    Ok(())
}

/// The testable core of [`create`] — any explicit host folder.
pub(crate) fn create_in(dir: &Path, host: &ServerHost) -> Result<PathBuf> {
    check_new(dir, host)?;
    if host.engine_version.trim().is_empty() || host.engine_file.trim().is_empty() {
        bail!("the host needs the shared engine build it launches");
    }

    fs::create_dir_all(dir)?;
    write_json(&dir.join(HOST_MANIFEST_NAME), host)?;
    // SteelMC's files start from defaults that `setup` fetches.
    if host.software != super::ServerSoftware::Steel {
        settings::write(dir, host)?;
    }
    if host.eula_accepted {
        fs::write(dir.join("eula.txt"), "eula=true\n")?;
    }
    fs::create_dir_all(dir.join("logs"))?;
    match &host.world {
        super::WorldChoice::New => {
            fs::create_dir_all(dir.join("world"))?;
        }
        super::WorldChoice::Existing { source } => {
            copy_tree(Path::new(source), &dir.join("world"))?;
        }
    }
    Ok(dir.to_path_buf())
}

/// Save an edited host: its manifest and its engine's settings files.
pub fn save(host: &ServerHost) -> Result<()> {
    let dir = host_dir(&host.name)?;
    settings::write(&dir, host)?;
    write_json(&dir.join(HOST_MANIFEST_NAME), host)
}

/// The scripts that start the host without the launcher.
fn write_start_scripts(dir: &Path, host: &ServerHost) -> Result<()> {
    fs::write(dir.join("start.sh"), start_sh(host, dir)?)?;
    fs::write(dir.join("start.bat"), start_bat(host, dir)?)?;
    Ok(())
}

/// Every host under `hosts/`, newest first. A folder without a readable
/// manifest is skipped (it is not a FolaMC host).
pub fn list() -> Result<Vec<ServerHost>> {
    let root = hosts_dir()?;
    let mut hosts = Vec::new();
    let Ok(entries) = fs::read_dir(&root) else {
        return Ok(hosts);
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        if let Ok(text) = fs::read_to_string(entry.path().join(HOST_MANIFEST_NAME)) {
            if let Ok(host) = serde_json::from_str::<ServerHost>(&text) {
                hosts.push(host);
            }
        }
    }
    hosts.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then(a.name.cmp(&b.name)));
    Ok(hosts)
}

/// Load one host's manifest.
pub fn load(name: &str) -> Result<ServerHost> {
    let name = validate_host_name(name)?;
    let path = host_dir(&name)?.join(HOST_MANIFEST_NAME);
    let text = fs::read_to_string(&path)
        .with_context(|| format!("reading the manifest of '{name}'"))?;
    Ok(serde_json::from_str(&text)?)
}

/// Delete a host — its folder only. The shared engine store is never
/// touched (other hosts may share the same engine build).
pub fn delete(name: &str) -> Result<bool> {
    let name = validate_host_name(name)?;
    let dir = host_dir(&name)?;
    if !dir.is_dir() {
        return Ok(false);
    }
    fs::remove_dir_all(&dir)
        .with_context(|| format!("deleting the host '{name}'"))?;
    tracing::info!("Server deleted — {name}");
    Ok(true)
}

/// The POSIX start script — launches the SHARED engine by relative path.
fn start_sh(host: &ServerHost, dir: &Path) -> Result<String> {
    let mut out = String::new();
    out.push_str("#!/bin/sh\n");
    out.push_str(&format!(
        "# FolaMC — {} ({} {})\n",
        host.name,
        host.software.label(),
        host.mc_version
    ));
    out.push_str("cd \"$(dirname \"$0\")\"\n");
    if host.software.java_based() {
        out.push_str(&format!("exec java {}\n", quoted(&launch::java_args(host, dir)?)));
    } else {
        out.push_str(&format!("exec \"{}\"\n", launch::engine_relative_path(host)));
    }
    Ok(out)
}

/// The Windows start script — the same shared-engine reference.
fn start_bat(host: &ServerHost, dir: &Path) -> Result<String> {
    let mut out = String::new();
    out.push_str("@echo off\r\n");
    out.push_str(&format!(
        "rem FolaMC - {} ({} {})\r\n",
        host.name,
        host.software.label(),
        host.mc_version
    ));
    out.push_str("cd /d \"%~dp0\"\r\n");
    if host.software.java_based() {
        let args = quoted(&launch::java_args(host, dir)?).replace('/', "\\");
        out.push_str(&format!("java {args}\r\n"));
    } else {
        let engine = launch::engine_relative_path(host).replace('/', "\\");
        out.push_str(&format!("\"{engine}\"\r\n"));
    }
    Ok(out)
}

fn quoted(args: &[String]) -> String {
    args.iter()
        .map(|arg| format!("\"{arg}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write_json(path: &Path, value: &ServerHost) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    fs::write(path, text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

/// Copy a folder tree (an existing world) into the host.
fn copy_tree(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)
        .with_context(|| format!("reading {}", source.display()))?
    {
        let entry = entry?;
        let target = dest.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_host() -> ServerHost {
        ServerHost {
            name: "Friends SMP".to_string(),
            software: super::super::ServerSoftware::Paper,
            mc_version: "1.21.4".to_string(),
            loader_version: None,
            motd: "Welcome!".to_string(),
            world: super::super::WorldChoice::New,
            seed: "8675309".to_string(),
            game_mode: super::super::GameMode::Survival,
            difficulty: super::super::Difficulty::Hardcore,
            join: super::super::JoinPolicy::Friends,
            offline_accounts: true,
            eula_accepted: true,
            created_unix: 1_700_000_000,
            engine_version: "1.21.4-121".to_string(),
            engine_file: "paper-1.21.4-121.jar".to_string(),
        }
    }

    fn temp_hosts(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("folamc-hosts-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_writes_the_full_host_folder() {
        let root = temp_hosts("create");
        let host = sample_host();
        let dir = create_in(&root.join(&host.name), &host).unwrap();

        let back: ServerHost =
            serde_json::from_str(&fs::read_to_string(dir.join(HOST_MANIFEST_NAME)).unwrap())
                .unwrap();
        assert_eq!(back, host);

        let properties = fs::read_to_string(dir.join("server.properties")).unwrap();
        assert!(properties.contains("motd=Welcome!"));
        assert!(properties.contains("level-seed=8675309"));
        assert!(properties.contains("gamemode=survival"));
        assert!(properties.contains("difficulty=hard"));
        assert!(properties.contains("hardcore=true"));
        assert!(properties.contains("white-list=true"));
        assert!(properties.contains("online-mode=false"));

        assert_eq!(fs::read_to_string(dir.join("eula.txt")).unwrap(), "eula=true\n");
        assert!(dir.join("world").is_dir());
        assert!(dir.join("logs").is_dir());

        write_start_scripts(&dir, &host).unwrap();
        let sh = fs::read_to_string(dir.join("start.sh")).unwrap();
        assert!(sh.contains("../../html/download/paper/1.21.4-121/paper-1.21.4-121.jar"));
        assert!(sh.contains("exec java"));
        let bat = fs::read_to_string(dir.join("start.bat")).unwrap();
        assert!(bat.contains("..\\..\\html\\download\\paper\\1.21.4-121\\paper-1.21.4-121.jar"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_rust_engine_gets_a_plain_binary_launch() {
        let mut host = sample_host();
        host.software = super::super::ServerSoftware::Pumpkin;
        host.engine_file = "pumpkin".to_string();
        let dir = temp_hosts("rust");
        let created = create_in(&dir.join(&host.name), &host).unwrap();
        write_start_scripts(&created, &host).unwrap();
        let sh = fs::read_to_string(dir.join(&host.name).join("start.sh")).unwrap();
        assert!(sh.contains("exec \"../../html/download/pumpkin/"));
        assert!(!sh.contains("-jar"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_eula_means_no_eula_file() {
        let mut host = sample_host();
        host.eula_accepted = false;
        let dir = temp_hosts("no-eula");
        let created = create_in(&dir.join(&host.name), &host).unwrap();
        assert!(!created.join("eula.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_existing_world_is_copied_in() {
        let root = temp_hosts("world");
        let source = root.join("old-world");
        fs::create_dir_all(source.join("region")).unwrap();
        fs::write(source.join("level.dat"), b"dat").unwrap();
        fs::write(source.join("region").join("r.0.0.mca"), b"mca").unwrap();

        let mut host = sample_host();
        host.world = super::super::WorldChoice::Existing {
            source: source.display().to_string(),
        };
        let dir = create_in(&root.join(&host.name), &host).unwrap();
        assert_eq!(
            fs::read(dir.join("world").join("level.dat")).unwrap(),
            b"dat"
        );
        assert!(dir.join("world").join("region").join("r.0.0.mca").is_file());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_missing_world_folder_is_an_error() {
        let root = temp_hosts("bad-world");
        let mut host = sample_host();
        host.world = super::super::WorldChoice::Existing {
            source: root.join("nope").display().to_string(),
        };
        let err = create_in(&root.join(&host.name), &host).unwrap_err();
        assert!(err.to_string().contains("not a world folder"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_duplicate_name_is_refused() {
        let root = temp_hosts("dup");
        let host = sample_host();
        create_in(&root.join(&host.name), &host).unwrap();
        let err = create_in(&root.join(&host.name), &host).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_name_that_needs_trimming_is_refused() {
        let root = temp_hosts("trim");
        let mut host = sample_host();
        host.name = " Padded ".to_string();
        let err = create_in(&root.join("Padded"), &host).unwrap_err();
        assert!(err.to_string().contains("trimming"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_host_without_an_engine_build_is_refused() {
        let root = temp_hosts("no-engine");
        let mut host = sample_host();
        host.engine_file = String::new();
        let err = create_in(&root.join(&host.name), &host).unwrap_err();
        assert!(err.to_string().contains("engine build"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_server_that_cannot_keep_strangers_out_is_never_friends_only() {
        let root = temp_hosts("steel-friends");
        let mut host = sample_host();
        host.software = super::super::ServerSoftware::Steel;
        host.join = super::super::JoinPolicy::Friends;
        assert!(create_in(&root.join(&host.name), &host).is_err());
        assert!(!root.join(&host.name).exists());
        host.join = super::super::JoinPolicy::Everyone;
        create_in(&root.join(&host.name), &host).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn deleting_a_host_never_touches_the_store() {
        let root = temp_hosts("delete");
        // The host and a fake shared engine side by side.
        let host = sample_host();
        let dir = create_in(&root.join(&host.name), &host).unwrap();
        let store = root.join("html").join("download").join("paper").join("1.21.4-121");
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join("paper-1.21.4-121.jar"), b"jar").unwrap();

        fs::remove_dir_all(&dir).unwrap();
        assert!(!dir.exists());
        assert!(store.join("paper-1.21.4-121.jar").is_file());
        fs::remove_dir_all(&root).unwrap();
    }
}
