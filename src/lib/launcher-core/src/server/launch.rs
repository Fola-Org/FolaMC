//! How a host's engine is started — one place for the hosting menu, the
//! CLI and the generated start scripts.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{host_dir, store, ServerHost, ServerSoftware};
use crate::java::catalog::java_major_for_version;
use crate::java::javamanager::{detect_java_at_least, detect_java_for_major};

const MEMORY_ARGS: [&str; 2] = ["-Xms1G", "-Xmx2G"];
/// Engines from the Java 8 days break on newer runtimes.
const LEGACY_JAVA_MAJOR: u32 = 8;
/// What Quilt's installer names the server it writes.
const QUILT_LAUNCHER: &str = "quilt-server-launch.jar";

/// The command that starts `host` in its own folder, console piped by the
/// caller. The shared engine must already be in the store.
pub fn command(host: &ServerHost) -> Result<Command> {
    let dir = host_dir(&host.name)?;
    let engine = store::engine_path(host.software, &host.engine_version, &host.engine_file)?;
    if !engine.is_file() {
        bail!("the shared engine is missing — recreate the server to download it");
    }
    let mut command = if host.software.java_based() {
        let mut command = Command::new(java_for(&host.mc_version)?);
        command.args(java_args(host, &dir)?);
        command
    } else {
        Command::new(engine)
    };
    command.current_dir(&dir);
    Ok(command)
}

/// Everything after `java`, with paths relative to the host folder.
pub(crate) fn java_args(host: &ServerHost, dir: &Path) -> Result<Vec<String>> {
    let target = if host.software.installs_into_host() {
        installed_target(host.software, dir)?
    } else {
        vec!["-jar".to_string(), engine_relative_path(host)]
    };
    Ok(MEMORY_ARGS
        .iter()
        .map(|arg| arg.to_string())
        .chain(target)
        .chain(["nogui".to_string()])
        .collect())
}

/// `../../html/download/<software>/<build>/<file>` — from a host folder
/// to the shared store.
pub(crate) fn engine_relative_path(host: &ServerHost) -> String {
    format!(
        "../../html/download/{}/{}/{}",
        host.software.slug(),
        host.engine_version,
        host.engine_file
    )
}

/// What the installer left in the host folder: Quilt's launcher jar, the
/// argument file of Forge 1.17+ and NeoForge, or older Forge's own jar.
fn installed_target(software: ServerSoftware, dir: &Path) -> Result<Vec<String>> {
    if software == ServerSoftware::Quilt {
        if dir.join(QUILT_LAUNCHER).is_file() {
            return Ok(vec!["-jar".to_string(), QUILT_LAUNCHER.to_string()]);
        }
        bail!("the Quilt installer left no {QUILT_LAUNCHER}");
    }
    if let Some(arguments) = arguments_file(dir) {
        return Ok(vec![format!("@{arguments}")]);
    }
    let jar = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|name| name.starts_with("forge-") && name.ends_with(".jar"))
        .context("the installer left nothing to start")?;
    Ok(vec!["-jar".to_string(), jar])
}

/// `libraries/net/<group>/<project>/<version>/{win,unix}_args.txt`.
fn arguments_file(dir: &Path) -> Option<String> {
    let file = if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" };
    ["minecraftforge/forge", "neoforged/neoforge"]
        .iter()
        .find_map(|project| {
            let project = format!("libraries/net/{project}");
            fs::read_dir(dir.join(&project))
                .ok()?
                .flatten()
                .find(|entry| entry.path().join(file).is_file())
                .map(|entry| format!("{project}/{}/{file}", entry.file_name().to_string_lossy()))
        })
}

/// A runtime for a Minecraft version: its exact Java major, else a newer
/// one where the game tolerates it.
pub(crate) fn java_for(mc_version: &str) -> Result<PathBuf> {
    let major = java_major_for_version(mc_version).unwrap_or(LEGACY_JAVA_MAJOR);
    detect_java_for_major(major)
        .or_else(|| (major > LEGACY_JAVA_MAJOR).then(|| detect_java_at_least(major)).flatten())
        .map(|(java, _, _)| java)
        .with_context(|| {
            format!("Minecraft {mc_version} needs Java {major} — install it in Settings")
        })
}

/// Keep a console window from flashing up behind the launcher. Not for the
/// CLI: its Ctrl+C reaches the server through their shared console.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_host(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("folamc-launch-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_modern_installer_starts_through_its_arguments_file() {
        let dir = temp_host("args");
        let version = dir.join("libraries/net/neoforged/neoforge/21.4.156");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("win_args.txt"), "").unwrap();
        fs::write(version.join("unix_args.txt"), "").unwrap();
        let target = installed_target(ServerSoftware::NeoForge, &dir).unwrap();
        assert_eq!(target.len(), 1);
        assert!(target[0].starts_with("@libraries/net/neoforged/neoforge/21.4.156/"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_old_forge_starts_its_own_jar() {
        let dir = temp_host("old-forge");
        fs::write(dir.join("minecraft_server.1.12.2.jar"), "").unwrap();
        fs::write(dir.join("forge-1.12.2-14.23.5.2860.jar"), "").unwrap();
        assert_eq!(
            installed_target(ServerSoftware::Forge, &dir).unwrap(),
            ["-jar", "forge-1.12.2-14.23.5.2860.jar"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_installer_that_wrote_nothing_is_an_error() {
        let dir = temp_host("empty");
        assert!(installed_target(ServerSoftware::Forge, &dir).is_err());
        assert!(installed_target(ServerSoftware::Quilt, &dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
