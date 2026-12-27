//! The per-software work a fresh host folder needs before its first
//! start: Forge, NeoForge and Quilt run their installer in it, SteelMC
//! gets its own configuration files.

use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};

use super::{launch, settings, sources, store, ServerHost, ServerSoftware};

/// Where an installer's output lands, inside the host folder.
const INSTALLER_LOG: &str = "logs/installer.log";

/// Finish a host folder. Blocking, and it may use the network.
pub(crate) fn prepare(dir: &Path, host: &ServerHost) -> Result<()> {
    if host.software == ServerSoftware::Steel {
        fetch_steel_defaults(dir, host)?;
        settings::write(dir, host)?;
    }
    if host.software.installs_into_host() {
        run_installer(dir, host)?;
    }
    Ok(())
}

/// SteelMC refuses a configuration with missing fields, so the wizard's
/// answers are laid over the defaults of the exact release.
fn fetch_steel_defaults(dir: &Path, host: &ServerHost) -> Result<()> {
    let config = dir.join("config");
    fs::create_dir_all(&config)?;
    let tag = host.engine_version.replace('+', "%2B");
    for file in settings::STEEL_FILES {
        let body = sources::http_get_text(&format!(
            "https://raw.githubusercontent.com/Steel-Foundation/SteelMC/{tag}/package-content/{file}"
        ))?;
        fs::write(config.join(file), body)?;
    }
    Ok(())
}

fn run_installer(dir: &Path, host: &ServerHost) -> Result<()> {
    let installer = store::engine_path(host.software, &host.engine_version, &host.engine_file)?;
    let log = File::create(dir.join(INSTALLER_LOG))?;
    let mut command = Command::new(launch::java_for(&host.mc_version)?);
    command
        .arg("-jar")
        .arg(installer)
        .args(installer_args(host)?)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    launch::hide_console(&mut command);
    let status = command
        .status()
        .with_context(|| format!("running the {} installer", host.software.label()))?;
    if !status.success() {
        let output = fs::read_to_string(dir.join(INSTALLER_LOG)).unwrap_or_default();
        let last_line = output.lines().rev().find(|line| !line.trim().is_empty());
        bail!(
            "the {} installer failed: {}",
            host.software.label(),
            last_line.unwrap_or("it wrote no output")
        );
    }
    Ok(())
}

fn installer_args(host: &ServerHost) -> Result<Vec<String>> {
    if host.software != ServerSoftware::Quilt {
        return Ok(vec!["--installServer".to_string()]);
    }
    let loader = host
        .loader_version
        .as_deref()
        .context("Quilt needs a modloader version")?;
    Ok([
        "install",
        "server",
        &host.mc_version,
        loader,
        "--install-dir=.",
        "--download-server",
    ]
    .map(str::to_string)
    .to_vec())
}
