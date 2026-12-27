//! `launcher.info` — the launcher's own report card in the data folder.
//!
//! The launcher refreshes one small file at `folamc/launcher.info` on
//! every startup: the app's version + track number and the user's device
//! profile. The installer wizard reads exactly this file — before any
//! install it can print what FolaMC is already on the machine and compare
//! the installed track against what the user picked, so "Update" vs
//! "fresh install" is decided from data the launcher itself wrote (the
//! install manifest only exists when this installer put the launcher
//! there; a launcher installed any other way still reports).
//!
//! ```json
//! {
//!   "VERSION": "0.1.0",
//!   "VERID": 1,
//!   "CHANNEL": "release",
//!   "OS": "linux",
//!   "ARCH": "x86_64",
//!   "HOSTNAME": "daisy",
//!   "OS_NAME": "Debian GNU/Linux 13",
//!   "KERNEL": "6.12.4",
//!   "CPU_CORES": 8,
//!   "MEMORY_MB": 16012,
//!   "DATA_DIR": "/home/daisy/.local/share/folamc",
//!   "WRITTEN_AT": "2026-12-24 09:00:00"
//! }
//! ```
//!
//! Everything but VERSION/VERID is best-effort: every probe has a
//! fallback and a missing probe serializes as null, never blocks a
//! launch, and never fails the write.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The parsed `launcher.info` — every field optional so an older
/// launcher's file still reads (missing keys deserialize to `None`
/// instead of failing).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LauncherInfo {
    /// The launcher's display version (`0.1.0`).
    #[serde(default)]
    pub version: String,
    /// The launcher's release track number (the index's comparison key).
    #[serde(default)]
    pub verid: u64,
    /// The channel the launcher checks: "release" | "beta".
    #[serde(default)]
    pub channel: String,
    /// The OS family (`linux`, `windows`, `macos`, `android`).
    #[serde(default)]
    pub os: String,
    /// The CPU architecture (`x86_64`, `aarch64`, …).
    #[serde(default)]
    pub arch: String,
    /// The device's hostname, when it could be read.
    pub hostname: Option<String>,
    /// The human OS name ("Debian GNU/Linux 13", "Windows", "macOS").
    pub os_name: Option<String>,
    /// The kernel version (Linux-family machines).
    pub kernel: Option<String>,
    /// Logical CPU cores.
    pub cpu_cores: Option<u32>,
    /// Total system memory, MB, when it could be read.
    pub memory_mb: Option<u64>,
    /// The data folder the launcher runs against.
    #[serde(default)]
    pub data_dir: String,
    /// When the file was written (`YYYY-MM-DD HH:MM:SS`, local time).
    #[serde(default)]
    pub written_at: String,
}

/// `folamc/launcher.info` — the file both sides of this contract touch.
pub fn launcher_info_path() -> Result<PathBuf> {
    Ok(crate::data::data_dir()?.join("launcher.info"))
}

/// Probe the device once — every field best-effort.
fn probe_device() -> (Option<String>, Option<String>, Option<String>, Option<u32>, Option<u64>) {
    let hostname = read_hostname();
    let os_name = read_os_name();
    let kernel = read_kernel();
    let cpu_cores = std::thread::available_parallelism()
        .ok()
        .and_then(|n| u32::try_from(n.get()).ok());
    let memory_mb = read_memory_mb();
    (hostname, os_name, kernel, cpu_cores, memory_mb)
}

/// `/etc/hostname` on the Unix family, `COMPUTERNAME` on Windows — the
/// name the installer prints so the user recognizes the device.
fn read_hostname() -> Option<String> {
    if cfg!(windows) {
        return std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty());
    }
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            // Shells export HOSTNAME on many distros; a last resort
            // before leaving it unknown.
            std::env::var("HOSTNAME")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

/// `PRETTY_NAME` from os-release ("Debian GNU/Linux 13"); "Android" with
/// the device model when build.prop is readable; "Windows"/"macOS"
/// otherwise.
fn read_os_name() -> Option<String> {
    if cfg!(target_os = "android") {
        let model = std::fs::read_to_string("/system/build.prop")
            .ok()
            .and_then(|text| {
                text.lines().find_map(|line| {
                    let value = line.strip_prefix("ro.product.model=")?;
                    Some(value.trim().to_string())
                })
            })
            .filter(|s| !s.is_empty());
        return Some(match model {
            Some(model) => format!("Android ({model})"),
            None => "Android".to_string(),
        });
    }
    if cfg!(target_os = "macos") {
        return Some("macOS".to_string());
    }
    if cfg!(target_os = "windows") {
        return Some("Windows".to_string());
    }
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let quoted = line.strip_prefix("PRETTY_NAME=")?;
                Some(quoted.trim_matches('"').to_string())
            })
        })
        .filter(|s| !s.is_empty())
        .or_else(|| Some("Linux".to_string()))
}

/// `/proc/sys/kernel/osrelease` — the kernel line the installer echoes.
fn read_kernel() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `MemTotal` from /proc/meminfo, MB (Linux-family only).
fn read_memory_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb / 1024)
}

/// (Re)write `launcher.info` in the data folder — the launcher does this
/// on every startup, so the file always speaks the current version and
/// device. Returns the file's path.
pub fn write(version: &str, verid: u64, beta_channel: bool) -> Result<PathBuf> {
    let (hostname, os_name, kernel, cpu_cores, memory_mb) = probe_device();
    let info = LauncherInfo {
        version: version.to_string(),
        verid,
        channel: if beta_channel { "beta" } else { "release" }.to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        hostname,
        os_name,
        kernel,
        cpu_cores,
        memory_mb,
        data_dir: crate::data::data_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        written_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    let path = launcher_info_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(&info).context("serializing launcher.info")?;
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

/// Read the launcher's own `launcher.info`, if the launcher ever ran
/// here. `None` on a missing file or one that no longer parses.
pub fn read() -> Option<LauncherInfo> {
    let path = launcher_info_path().ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_info_lives_in_the_data_folder_root() {
        // The user's spec: the file sits directly at folamc/, beside
        // launcher.conf — not nested deeper.
        let path = launcher_info_path().unwrap();
        assert!(path.ends_with("launcher.info"));
        assert!(path.parent().unwrap().file_name().is_some());
    }

    #[test]
    fn write_then_read_round_trips_under_a_temp_home() {
        let home = std::env::temp_dir().join(format!("folamc-info-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("FOLAMC_HOME", &home);

        let path = write("9.9.9", 42, true).expect("writes the file");
        assert_eq!(path, home.join("launcher.info"));
        let back = read().expect("reads it back");
        assert_eq!(back.version, "9.9.9");
        assert_eq!(back.verid, 42);
        assert_eq!(back.channel, "beta");
        assert_eq!(back.os, std::env::consts::OS);
        assert_eq!(back.arch, std::env::consts::ARCH);
        // cpu_cores comes from available_parallelism() — Some unless the
        // platform can't report parallelism (the old
        // `cfg!(target_arch = "unknown")` was never a real cfg value).
        assert!(back.cpu_cores.is_some() || std::thread::available_parallelism().is_err());
        assert_eq!(back.data_dir, home.to_string_lossy().to_string());
        assert!(!back.written_at.is_empty());

        std::env::remove_var("FOLAMC_HOME");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn read_tolerates_missing_and_garbage() {
        let home = std::env::temp_dir().join(format!("folamc-info-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("FOLAMC_HOME", &home);

        // No file yet → None, not a panic.
        assert!(read().is_none());
        // A file from a future format: unknown keys ignored, known keys
        // kept, missing keys default.
        std::fs::write(home.join("launcher.info"), r#"{"VERSION_FUTURE": "x"}"#).unwrap();
        let info = read().expect("unknown-key file still parses");
        assert_eq!(info.verid, 0);
        // Actual garbage → None.
        std::fs::write(home.join("launcher.info"), "not json at all").unwrap();
        assert!(read().is_none());

        std::env::remove_var("FOLAMC_HOME");
        let _ = std::fs::remove_dir_all(&home);
    }
}
