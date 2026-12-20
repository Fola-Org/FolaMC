//! Linux/OS system dependency checker for GPU acceleration & audio.
//!
//! Copyright (C) <year>  <Your Name>
//!
//! This program is free software: you can redistribute it and/or modify
//! it under the terms of the GNU General Public License as published by
//! the Free Software Foundation, either version 3 of the License, or
//! (at your option) any later version.

use std::process::Command;

fn lib_exists(name: &str) -> bool {
    let pkg_ok = Command::new("pkg-config")
        .arg("--exists")
        .arg(name)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if pkg_ok {
        return true;
    }

    let ldconfig = Command::new("ldconfig").arg("-p").output();
    if let Ok(out) = ldconfig {
        let stdout = String::from_utf8_lossy(&out.stdout);
        return stdout.contains(name);
    }
    false
}

fn detect_linux() -> (String, Vec<&'static str>) {
    let mut pm = "unknown".to_string();
    let mut pkgs = vec![
        "libfontconfig1-dev",
        "libfreetype-dev",
        "libxkbcommon-dev",
        "libxkbcommon-x11-dev",
        "libwayland-dev",
        "libx11-xcb-dev",
        "libxcb1-dev",
        "libvulkan1",
        "libasound2-dev",
        "libudev-dev",
    ];

    if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
        if content.contains("ID=ubuntu")
            || content.contains("ID=debian")
            || content.contains("ID=linuxmint")
        {
            pm = "apt".to_string();
        } else if content.contains("ID=fedora") {
            pm = "dnf".to_string();
            pkgs = vec![
                "fontconfig-devel",
                "freetype-devel",
                "libxkbcommon-devel",
                "libxkbcommon-x11-devel",
                "wayland-devel",
                "libX11-devel",
                "libxcb-devel",
                "vulkan-loader",
                "alsa-lib-devel",
                "systemd-devel",
            ];
        } else if content.contains("ID=arch") || content.contains("ID=manjaro") {
            pm = "pacman".to_string();
            pkgs = vec![
                "fontconfig",
                "freetype2",
                "libxkbcommon",
                "wayland",
                "libx11",
                "libxcb",
                "vulkan-icd-loader",
                "alsa-lib",
                "systemd-libs",
            ];
        }
    }

    (pm, pkgs)
}

pub fn check_dependencies() -> Result<(), String> {
    #[cfg(not(target_os = "linux"))]
    {
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let mut missing = Vec::new();

        if !lib_exists("fontconfig") {
            missing.push("fontconfig");
        }
        if !lib_exists("xkbcommon") {
            missing.push("xkbcommon");
        }
        if !lib_exists("wayland-client") {
            missing.push("wayland-client");
        }
        if !lib_exists("vulkan") {
            missing.push("vulkan");
        }
        if !lib_exists("libudev") {
            missing.push("libudev");
        }
        if !lib_exists("asound") {
            missing.push("asound");
        }

        if missing.is_empty() {
            return Ok(());
        }

        let (pm, pkgs) = detect_linux();

        // Build the install command for the detected distro.
        let (install_cmd, raw_cmd) = match pm.as_str() {
            "apt" => (
                format!("apt update && apt install -y {}", pkgs.join(" ")),
                format!("sudo apt update && sudo apt install -y {}", pkgs.join(" ")),
            ),
            "dnf" => (
                format!("dnf install -y {}", pkgs.join(" ")),
                format!("sudo dnf install -y {}", pkgs.join(" ")),
            ),
            "pacman" => (
                format!("pacman -S --needed --noconfirm {}", pkgs.join(" ")),
                format!("sudo pacman -S --needed {}", pkgs.join(" ")),
            ),
            _ => {
                return Err(format!(
                    "Missing system libraries: {}\n\nPlease install them manually using your distribution's package manager.",
                    missing.join(", ")
                ));
            }
        };

        // Try to install automatically via pkexec (Polkit).
        eprintln!(
            "Missing system libraries: {}\nAttempting to install with pkexec...",
            missing.join(", ")
        );
        let status = Command::new("pkexec")
            .arg("sh")
            .arg("-c")
            .arg(&install_cmd)
            .status();

        match status {
            Ok(s) if s.success() => {
                eprintln!("Installation successful. Continuing...");
                Ok(())
            }
            _ => {
                // pkexec unavailable or user cancelled — show manual command.
                Err(format!(
                    "Missing system libraries: {}\n\nAutomatic install failed.\nPlease run:\n\n{}\n\nAfter installing, restart the launcher.",
                    missing.join(", "),
                    raw_cmd
                ))
            }
        }
    }
}

/// Locate a Java runtime for the Java engine: `$JAVA_HOME/bin/java` first,
/// then `java` on `PATH`. Used by the Home page to warn when no JDK is
/// installed (the README requires JDK 17 or 21).
pub fn find_java_runtime() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;

    let exe = if cfg!(windows) { "java.exe" } else { "java" };

    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        let candidate = PathBuf::from(java_home).join("bin").join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let path = std::env::var("PATH").ok()?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(exe))
        .find(|candidate| candidate.is_file())
}

/// Run `<java> -version` and return the first banner line (Java prints its
/// version banner to stderr). Used by the Java-installation settings page.
pub fn probe_java_version(java_path: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new(java_path)
        .arg("-version")
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr.lines().next()?.trim().to_string();
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}
