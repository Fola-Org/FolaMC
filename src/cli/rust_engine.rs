//! Rust/Horizon engine CLI handlers.
//!
//! Horizon ships its own `horizon-client` and `horizon-prepare` binaries.
//! FolaMC manages their folders, verifies and unpacks releases, downloads
//! the Mojang files Horizon pins, and drives the Launch API
//! (`--launch-api`, `--check`, `--prepare`, `--session-stdin`).

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use super::output::Printer;
use super::shared;
use super::{Action, Command as CliCommand, EngineMode};
use crate::launcher::config;
use crate::launcher::data;
use crate::launcher::horizon::{self, HorizonRelease};
use crate::launcher::java::assets;
use crate::launcher::java::javamanager;

const CRASH_REPORT_LINE: &str = "Horizon: crash report saved to ";

pub fn handle(command: &CliCommand) -> Result<()> {
    match command.action {
        Action::ShowInstances => show_instances(command.json),
        Action::Install => install(&command.args, command.json),
        Action::Prepare => prepare(&command.args, command.json),
        Action::Play => play(&command.args, command.json),
        Action::Update => update_cmd(&command.args, command.json),
        Action::Server => shared::handle_server(command.mode, &command.args, command.json),
        Action::Account => shared::handle_account(&command.args, command.json),
        Action::Settings => shared::handle_settings(&command.args, command.json),
        Action::Skin => shared::handle_skin(&command.args, command.json),
        Action::Logs => shared::handle_logs(command.mode, &command.args, command.json, false),
        Action::ShareLog => shared::handle_logs(command.mode, &command.args, command.json, true),
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

fn rust_root() -> Result<PathBuf> {
    Ok(config::launcher_root()?.join("rust"))
}

/// `launcher/rust/horizon` - one folder per unpacked build plus `active.json`.
fn builds_dir() -> Result<PathBuf> {
    Ok(rust_root()?.join("horizon"))
}

/// `launcher/rust/resources` - horizon-prepare's shared output.
fn resources_dir() -> Result<PathBuf> {
    Ok(rust_root()?.join("resources"))
}

fn active_pointer_path() -> Result<PathBuf> {
    Ok(builds_dir()?.join("active.json"))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct ActiveBuild {
    folder: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    release_id: u64,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    minecraft: Option<String>,
    #[serde(default)]
    installed_at: String,
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && !value.contains('/')
        && !value.contains('\\')
        && !value.contains("..")
}

fn load_active_build() -> Option<ActiveBuild> {
    let path = active_pointer_path().ok()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let active = serde_json::from_str::<ActiveBuild>(&raw).ok()?;
    if !safe_component(&active.folder) {
        return None;
    }
    Some(active)
}

fn active_build_dir(active: &ActiveBuild) -> Result<PathBuf> {
    if !safe_component(&active.folder) {
        bail!(
            "the active Horizon build folder '{}' is invalid",
            active.folder
        );
    }
    Ok(builds_dir()?.join(&active.folder))
}

fn save_active_build(active: &ActiveBuild) -> Result<()> {
    let path = active_pointer_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let pretty = serde_json::to_string_pretty(active)?;
    std::fs::write(&tmp, format!("{pretty}\n"))
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Instances
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
struct HorizonInstance {
    name: String,
    #[serde(default = "default_engine")]
    engine: String,
    #[serde(default)]
    game_version: String,
    #[serde(default)]
    build: String,
    #[serde(default)]
    prepared: bool,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    icon_seed: u32,
}

fn default_engine() -> String {
    "rust".to_string()
}

#[derive(Clone, Debug)]
struct RustInstance {
    slug: String,
    dir: PathBuf,
    cfg: HorizonInstance,
}

fn scan_instances() -> Vec<RustInstance> {
    let Ok(base) = config::rust_instances_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest = dir.join("instance.json");
        if !manifest.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let Ok(cfg) = serde_json::from_str::<HorizonInstance>(&raw) else {
            continue;
        };
        let Some(slug) = dir
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        out.push(RustInstance { slug, dir, cfg });
    }
    out.sort_by(|a, b| {
        b.cfg
            .created_at
            .cmp(&a.cfg.created_at)
            .then(a.slug.cmp(&b.slug))
    });
    out
}

fn find_instance(selector: Option<&str>) -> Result<RustInstance> {
    let all = scan_instances();
    if all.is_empty() {
        bail!("no Rust instances found; create one with 'folamc --rust --install latest'");
    }
    let Some(selector) = selector.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(all.into_iter().next().expect("non-empty"));
    };
    all.into_iter()
        .find(|instance| {
            instance.slug.eq_ignore_ascii_case(selector)
                || instance.cfg.name.eq_ignore_ascii_case(selector)
        })
        .ok_or_else(|| {
            anyhow!(
                "no Rust instance matches '{}' (try 'folamc --rust --show-instances')",
                selector
            )
        })
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "horizon".to_string()
    } else {
        trimmed
    }
}

fn write_instance(dir: &Path, cfg: &HorizonInstance) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("instance.json");
    let tmp = dir.join("instance.json.tmp");
    let pretty = serde_json::to_string_pretty(cfg)?;
    std::fs::write(&tmp, format!("{pretty}\n"))
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

fn create_instance(
    name: &str,
    game_version: &str,
    build: &str,
    prepared: bool,
) -> Result<RustInstance> {
    let base = config::rust_instances_dir()?;
    std::fs::create_dir_all(&base)?;
    let stem = slugify(name);
    let mut dir = base.join(&stem);
    let mut suffix = 2u32;
    while dir.exists() {
        dir = base.join(format!("{stem}-{suffix}"));
        suffix += 1;
    }
    let slug = dir
        .file_name()
        .and_then(|value| value.to_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("could not name the new Rust instance folder"))?;
    let seed = name.bytes().fold(17u32, |acc, byte| {
        acc.wrapping_mul(31).wrapping_add(byte as u32)
    });
    let cfg = HorizonInstance {
        name: name.to_string(),
        engine: "rust".to_string(),
        game_version: game_version.trim().to_string(),
        build: build.to_string(),
        prepared,
        created_at: chrono::Utc::now().to_rfc3339(),
        icon_seed: seed,
    };
    write_instance(&dir, &cfg).context("creating the Rust instance")?;
    Ok(RustInstance { slug, dir, cfg })
}

fn instance_json(instance: &RustInstance, prepared_override: Option<bool>) -> Value {
    let prepared = prepared_override.unwrap_or(instance.cfg.prepared);
    json!({
        "slug": instance.slug,
        "name": instance.cfg.name,
        "engine": "rust",
        "game_version": instance.cfg.game_version,
        "build": instance.cfg.build,
        "prepared": prepared,
        "path": instance.dir.display().to_string(),
        "game_dir": instance.dir.display().to_string(),
        "home": instance.dir.display().to_string(),
        "created_at": instance.cfg.created_at,
    })
}

// ---------------------------------------------------------------------------
// Horizon binaries
// ---------------------------------------------------------------------------

fn exe_name(base: &str) -> String {
    format!("{base}{}", std::env::consts::EXE_SUFFIX)
}

fn candidate_names(base: &str) -> [String; 2] {
    [exe_name(base), base.to_string()]
}

fn find_binary_in_dir(dir: &Path, base: &str) -> Option<PathBuf> {
    for name in candidate_names(base) {
        let path = dir.join(&name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Breadth-first search for a binary inside an unpacked Horizon build.
/// Releases may keep the binaries at the archive root or inside one
/// top-level folder; either way the shallowest match wins.
fn find_binary_in_tree(root: &Path, base: &str) -> Option<PathBuf> {
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));
    while let Some((dir, depth)) = queue.pop_front() {
        if let Some(found) = find_binary_in_dir(&dir, base) {
            return Some(found);
        }
        if depth >= 5 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| {
                        !name.starts_with('.')
                            && name != "target"
                            && name != "node_modules"
                            && name != "src"
                    })
                    .unwrap_or(false)
            })
            .collect();
        children.sort();
        for child in children {
            queue.push_back((child, depth + 1));
        }
    }
    None
}

fn find_in_path(base: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if let Some(found) = find_binary_in_dir(&dir, base) {
            return Some(found);
        }
    }
    None
}

fn env_binary_path(var: &str) -> Result<Option<PathBuf>> {
    let Ok(raw) = std::env::var(var) else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(trimmed);
    if !path.is_file() {
        bail!("{var} points to '{}', which is not a file", path.display());
    }
    Ok(Some(path))
}

fn newest_build_folder() -> Option<PathBuf> {
    let builds = builds_dir().ok()?;
    let entries = std::fs::read_dir(&builds).ok()?;
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && entry.path().is_dir()
        })
        .filter_map(|entry| {
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, entry.path()))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.into_iter().next().map(|(_, path)| path)
}

#[derive(Clone, Debug)]
struct Binaries {
    client: PathBuf,
    prepare: PathBuf,
}

fn locate_binaries() -> Result<Binaries> {
    let explicit_client = env_binary_path("HORIZON_CLIENT")?;
    let explicit_prepare = env_binary_path("HORIZON_PREPARE")?;

    let env_build_dir = std::env::var("FOLAMC_HORIZON_BUILD")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|path| {
            if path.is_dir() {
                Ok(path)
            } else {
                Err(anyhow!(
                    "FOLAMC_HORIZON_BUILD points to '{}', which is not a directory",
                    path.display()
                ))
            }
        })
        .transpose()?;

    let active_dir = load_active_build()
        .map(|active| active_build_dir(&active))
        .transpose()
        .ok()
        .flatten()
        .filter(|path| path.is_dir());

    let managed_dir = active_dir
        .filter(|dir| {
            find_binary_in_tree(dir, "horizon-client").is_some()
                || find_binary_in_tree(dir, "horizon-prepare").is_some()
        })
        .or_else(|| {
            newest_build_folder().filter(|dir| {
                find_binary_in_tree(dir, "horizon-client").is_some()
                    || find_binary_in_tree(dir, "horizon-prepare").is_some()
            })
        });

    let resolve = |base: &str, explicit: Option<PathBuf>| -> Result<PathBuf> {
        if let Some(path) = explicit {
            return Ok(path);
        }
        if let Some(dir) = &env_build_dir {
            let found = find_binary_in_tree(dir, base).ok_or_else(|| {
                anyhow!(
                    "FOLAMC_HORIZON_BUILD ({}) does not contain {}",
                    dir.display(),
                    exe_name(base)
                )
            })?;
            return Ok(found);
        }
        if let Some(dir) = &managed_dir {
            if let Some(found) = find_binary_in_tree(dir, base) {
                return Ok(found);
            }
        }
        if let Some(found) = find_in_path(base) {
            return Ok(found);
        }
        bail!(
            "could not find {}; install a Horizon build with 'folamc --rust --install latest' or set FOLAMC_HORIZON_BUILD / HORIZON_CLIENT / HORIZON_PREPARE",
            exe_name(base)
        )
    };

    let client = resolve("horizon-client", explicit_client)?;
    let prepare = resolve("horizon-prepare", explicit_prepare)?;
    Ok(Binaries { client, prepare })
}

fn binary_cwd(binary: &Path) -> PathBuf {
    binary
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---------------------------------------------------------------------------
// Launch API
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct LaunchApi {
    minecraft: Option<String>,
    options: HashSet<String>,
    crash_report_line: Option<String>,
}

impl LaunchApi {
    fn parse(value: &Value) -> Self {
        let string_field = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        let options = value
            .get("options")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            minecraft: string_field("minecraft"),
            options,
            crash_report_line: string_field("crash_report_line"),
        }
    }

    fn require_option(&self, name: &str) -> Result<()> {
        if self.options.contains(name) {
            return Ok(());
        }
        let mut listed: Vec<&str> = self.options.iter().map(String::as_str).collect();
        listed.sort();
        bail!(
            "this Horizon build does not accept the '{}' option (it lists: {})",
            name,
            listed.join(", ")
        );
    }
}

fn query_launch_api(binary: &Path) -> Result<LaunchApi> {
    let output = Command::new(binary)
        .arg("--launch-api")
        .current_dir(binary_cwd(binary))
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {} --launch-api", binary.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        bail!(
            "{} --launch-api failed ({}): {}",
            binary.display(),
            output.status,
            detail
        );
    }
    let value: Value = serde_json::from_slice(&output.stdout).with_context(|| {
        format!(
            "parsing the --launch-api JSON printed by {}",
            binary.display()
        )
    })?;
    if !value.is_object() {
        bail!(
            "{} --launch-api did not print a JSON object",
            binary.display()
        );
    }
    Ok(LaunchApi::parse(&value))
}

// ---------------------------------------------------------------------------
// Resource checks / preparation helpers
// ---------------------------------------------------------------------------

struct CheckResult {
    current: bool,
    detail: String,
}

fn check_resources(prepare: &Path, resources: &Path) -> Result<CheckResult> {
    let output = Command::new(prepare)
        .arg("--check")
        .arg("--output")
        .arg(resources)
        .current_dir(binary_cwd(prepare))
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {} --check", prepare.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    match output.status.code() {
        Some(0) => Ok(CheckResult {
            current: true,
            detail: stdout,
        }),
        Some(1) => Ok(CheckResult {
            current: false,
            detail: if !stdout.is_empty() { stdout } else { stderr },
        }),
        _ => {
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            bail!(
                "{} --check failed ({}): {}",
                prepare.display(),
                output.status,
                detail
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Downloading / unpacking Horizon builds
// ---------------------------------------------------------------------------

struct InstalledBuild {
    release_tag: String,
    folder: String,
    build_dir: PathBuf,
    reused: bool,
    checksum_verified: Option<bool>,
    minecraft: Option<String>,
    active: ActiveBuild,
}

struct TempDownloadDir {
    path: PathBuf,
}

impl TempDownloadDir {
    fn new(prefix: &str) -> Result<Self> {
        let base = std::env::temp_dir();
        let path = base.join(format!("folamc-{prefix}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).with_context(|| format!("creating {}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for TempDownloadDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn release_json(release: &HorizonRelease) -> Value {
    json!({
        "tag": release.tag,
        "display_tag": release.display_tag(),
        "id": release.id,
        "published_at": release.published_at,
        "folder": release.folder_name(),
        "assets": release.assets.iter().map(|asset| json!({
            "name": asset.name,
            "url": asset.browser_download_url,
            "size": asset.size,
        })).collect::<Vec<_>>(),
    })
}

fn inspect_build(build_dir: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    (
        find_binary_in_tree(build_dir, "horizon-client"),
        find_binary_in_tree(build_dir, "horizon-prepare"),
    )
}

fn read_build_minecraft(build_dir: &Path) -> Result<Option<String>> {
    let (client, prepare) = inspect_build(build_dir);
    let mut last_error: Option<anyhow::Error> = None;
    for binary in [prepare, client].into_iter().flatten() {
        match query_launch_api(&binary) {
            Ok(api) => {
                if let Some(version) = api.minecraft {
                    return Ok(Some(version));
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) => Err(error),
        None => Ok(None),
    }
}

fn install_release(
    release: &HorizonRelease,
    printer: &Printer,
    json_output: bool,
) -> Result<InstalledBuild> {
    let builds = builds_dir()?;
    std::fs::create_dir_all(&builds)?;
    let folder = release.folder_name();
    if !safe_component(&folder) {
        bail!(
            "Horizon release tag '{}' does not form a safe folder name",
            release.tag
        );
    }
    let build_dir = builds.join(&folder);
    let existing_active = load_active_build();

    let reusable = build_dir.is_dir() && {
        let (client, prepare) = inspect_build(&build_dir);
        client.is_some() && prepare.is_some()
    };
    let (reused, checksum_verified, minecraft) = if reusable {
        printer.status(format!(
            "Horizon build '{}' is already unpacked at {}; reusing it.",
            release.display_tag(),
            build_dir.display()
        ));
        let minecraft = read_build_minecraft(&build_dir).ok().flatten().or_else(|| {
            existing_active
                .as_ref()
                .filter(|active| active.folder == folder)
                .and_then(|active| active.minecraft.clone())
        });
        (true, None, minecraft)
    } else {
        let asset = release.platform_asset()?;
        let safe_name = Path::new(&asset.name)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| anyhow!("Horizon asset name '{}' is not a file name", asset.name))?;
        let temp = TempDownloadDir::new("horizon-download")?;
        let archive_path = temp.path.join(&safe_name);

        // Fetch and parse SHA256SUMS first so a corrupt download is never
        // unpacked. Older/synthetic releases may have no checksum asset.
        let expected_hash = match release.checksums_asset() {
            Some(checksums) => {
                let sums_path = temp.path.join("SHA256SUMS");
                let mut discard = |_: u64, _: u64| {};
                horizon::download_file_blocking(
                    &checksums.browser_download_url,
                    &sums_path,
                    &mut discard,
                )
                .with_context(|| "downloading Horizon's SHA256SUMS")?;
                let list = std::fs::read_to_string(&sums_path)
                    .with_context(|| format!("reading {}", sums_path.display()))?;
                let expected = horizon::parse_checksum_for(&list, &asset.name).ok_or_else(|| {
                    anyhow!(
                        "Horizon's SHA256SUMS has no entry for '{}'; refusing to unpack an unverified archive",
                        asset.name
                    )
                })?;
                Some(expected)
            }
            None => {
                printer.status(format!(
                    "warning: Horizon release {} does not publish SHA256SUMS; skipping checksum verification",
                    release.display_tag()
                ));
                None
            }
        };

        printer.status(format!(
            "Downloading Horizon {} ({})...",
            release.display_tag(),
            asset.name
        ));
        let mut last_percent = 0u64;
        let mut progress = |done: u64, total: u64| {
            if total > 0 {
                let percent = done.saturating_mul(100) / total;
                if percent >= last_percent + 10 || (done >= total && last_percent < 100) {
                    last_percent = percent;
                    if !json_output {
                        eprintln!("  downloading... {percent}%");
                    }
                }
            }
        };
        horizon::download_file_blocking(&asset.browser_download_url, &archive_path, &mut progress)
            .with_context(|| format!("downloading Horizon {}", release.display_tag()))?;

        let checksum_verified = match expected_hash {
            Some(expected) => {
                let actual = horizon::sha256_file(&archive_path)?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    bail!(
                        "checksum mismatch for {}: expected {expected}, got {actual}",
                        asset.name
                    );
                }
                Some(true)
            }
            None => Some(false),
        };

        let staging = builds.join(format!(".staging-{}-{}", std::process::id(), folder));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .with_context(|| format!("creating {}", staging.display()))?;
        if let Err(error) = javamanager::extract_archive(&archive_path, &staging) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error).with_context(|| {
                format!(
                    "unpacking Horizon {} from {}",
                    release.display_tag(),
                    archive_path.display()
                )
            });
        }
        let (client, prepare) = inspect_build(&staging);
        if client.is_none() || prepare.is_none() {
            let _ = std::fs::remove_dir_all(&staging);
            let mut found = Vec::new();
            if client.is_some() {
                found.push("horizon-client");
            }
            if prepare.is_some() {
                found.push("horizon-prepare");
            }
            bail!(
                "the Horizon archive '{}' did not contain both horizon-client and horizon-prepare (found: {})",
                asset.name,
                if found.is_empty() {
                    "neither".to_string()
                } else {
                    found.join(", ")
                }
            );
        }
        if build_dir.exists() {
            std::fs::remove_dir_all(&build_dir)
                .with_context(|| format!("replacing the old {}", build_dir.display()))?;
        }
        if let Err(error) = std::fs::rename(&staging, &build_dir) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error).with_context(|| {
                format!(
                    "moving the unpacked Horizon build into {}",
                    build_dir.display()
                )
            });
        }
        drop(temp);

        let minecraft = match read_build_minecraft(&build_dir) {
            Ok(version) => version,
            Err(error) => {
                printer.status(format!(
                    "warning: could not read the Horizon launch API after unpacking: {error:#}"
                ));
                existing_active
                    .as_ref()
                    .filter(|active| active.folder == folder)
                    .and_then(|active| active.minecraft.clone())
            }
        };
        (false, checksum_verified, minecraft)
    };

    let active = ActiveBuild {
        folder: folder.clone(),
        tag: release.tag.clone(),
        release_id: release.id,
        published_at: release.published_at.clone(),
        minecraft: minecraft.clone(),
        installed_at: chrono::Utc::now().to_rfc3339(),
    };
    save_active_build(&active).context("recording the active Horizon build")?;

    Ok(InstalledBuild {
        release_tag: release.tag.clone(),
        folder,
        build_dir,
        reused,
        checksum_verified,
        minecraft,
        active,
    })
}

fn active_build_json(active: &ActiveBuild) -> Value {
    let dir = active_build_dir(active).ok();
    let binaries_found = dir
        .as_deref()
        .map(|dir| inspect_build(dir).0.is_some())
        .unwrap_or(false);
    json!({
        "folder": active.folder,
        "tag": active.tag,
        "release_id": active.release_id,
        "published_at": active.published_at,
        "minecraft": active.minecraft,
        "installed_at": active.installed_at,
        "path": dir.as_ref().map(|path| path.display().to_string()),
        "binaries_found": binaries_found,
    })
}

// ---------------------------------------------------------------------------
// show-instances
// ---------------------------------------------------------------------------

fn show_instances(json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let instances = scan_instances();
    let base = config::rust_instances_dir()?;
    let resources = resources_dir()?;
    let active = load_active_build();

    let resources_ready: Option<bool> = locate_binaries()
        .ok()
        .and_then(|binaries| check_resources(&binaries.prepare, &resources).ok())
        .map(|check| check.current);

    let value = json!({
        "engine": "rust",
        "instances_dir": base.display().to_string(),
        "resources_dir": resources.display().to_string(),
        "resources_prepared": resources_ready,
        "active_build": active.as_ref().map(active_build_json),
        "instances": instances
            .iter()
            .map(|instance| instance_json(instance, resources_ready))
            .collect::<Vec<_>>(),
    });
    if json_output {
        printer.json_value(&value)?;
        return Ok(());
    }

    match &active {
        Some(active) => {
            printer.line(format!(
                "Active Horizon build: {} ({})",
                if active.tag.is_empty() {
                    &active.folder
                } else {
                    &active.tag
                },
                active.folder
            ));
        }
        None => printer.line("Active Horizon build: none"),
    }
    match resources_ready {
        Some(true) => printer.line(format!("Resources: prepared ({})", resources.display())),
        Some(false) => printer.line(format!(
            "Resources: not prepared ({}) - run 'folamc --rust --prepare'",
            resources.display()
        )),
        None => printer.line(format!(
            "Resources: {} (prepare state unknown)",
            resources.display()
        )),
    }
    if instances.is_empty() {
        printer.line("No Rust instances.");
        return Ok(());
    }
    printer.line("NAME\tSLUG\tMINECRAFT\tBUILD\tPREPARED");
    for instance in &instances {
        let prepared = resources_ready.unwrap_or(instance.cfg.prepared);
        let game_version = if instance.cfg.game_version.trim().is_empty() {
            "-"
        } else {
            instance.cfg.game_version.trim()
        };
        let build = if instance.cfg.build.trim().is_empty() {
            "-"
        } else {
            instance.cfg.build.trim()
        };
        printer.line(format!(
            "{}\t{}\t{}\t{}\t{}",
            instance.cfg.name,
            instance.slug,
            game_version,
            build,
            if prepared { "yes" } else { "no" }
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// install
// ---------------------------------------------------------------------------

fn install(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(args, &["--name"], &["--no-instance"])?;
    let Some(tag_arg) = parsed.positionals.first().cloned() else {
        bail!(
            "missing Horizon build tag\n{}",
            super::help::usage_line(EngineMode::Rust, Action::Install)
        );
    };
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    let lowered = tag_arg.trim().to_ascii_lowercase();
    let release = if matches!(lowered.as_str(), "latest" | "nightly") {
        horizon::fetch_release_blocking(None)
            .context("resolving the newest Horizon nightly release")?
    } else {
        horizon::fetch_release_blocking(Some(tag_arg.trim()))
            .with_context(|| format!("resolving Horizon release '{}'", tag_arg.trim()))?
    };
    printer.status(format!(
        "Resolved Horizon {} ({})",
        release.display_tag(),
        release.tag
    ));
    let installed = install_release(&release, &printer, json_output)?;

    let instance = if parsed.has(&["--no-instance"]) {
        None
    } else {
        let game_version = installed.minecraft.clone().unwrap_or_default();
        let default_name = if game_version.trim().is_empty() {
            format!("Horizon {}", release.display_tag())
        } else {
            format!("Horizon {game_version}")
        };
        let name = parsed
            .value(&["--name"])
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or(default_name);
        Some(create_instance(
            &name,
            &game_version,
            &installed.folder,
            false,
        )?)
    };

    let value = json!({
        "engine": "rust",
        "release": release_json(&release),
        "tag": installed.release_tag,
        "folder": installed.folder,
        "build_dir": installed.build_dir.display().to_string(),
        "reused": installed.reused,
        "checksum_verified": installed.checksum_verified,
        "minecraft": installed.minecraft,
        "active_build": active_build_json(&installed.active),
        "instance": instance.as_ref().map(|instance| instance_json(instance, None)),
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        if installed.reused {
            printer.line(format!(
                "Horizon {} was already installed at {}",
                release.display_tag(),
                installed.build_dir.display()
            ));
        } else {
            printer.line(format!(
                "Installed Horizon {} into {}",
                release.display_tag(),
                installed.build_dir.display()
            ));
        }
        if let Some(minecraft) = &installed.minecraft {
            printer.line(format!("  Minecraft: {minecraft}"));
        }
        match &instance {
            Some(instance) => {
                printer.line(format!(
                    "Created Rust instance '{}' ({})",
                    instance.cfg.name, instance.slug
                ));
                printer.line(format!("  Path: {}", instance.dir.display()));
                printer.line(format!(
                    "  Next: folamc --rust --prepare --instance {}",
                    instance.slug
                ));
            }
            None => {
                printer.line("No instance was created (--no-instance).");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// prepare
// ---------------------------------------------------------------------------

fn sync_prepared(version: &str, build: &str) {
    for instance in scan_instances() {
        let mut cfg = instance.cfg.clone();
        let changed = !cfg.prepared || cfg.game_version != version || cfg.build != build;
        if changed {
            cfg.prepared = true;
            cfg.game_version = version.to_string();
            cfg.build = build.to_string();
            let _ = write_instance(&instance.dir, &cfg);
        }
    }
}

fn sync_unprepared() -> usize {
    let mut marked = 0usize;
    for instance in scan_instances() {
        if instance.cfg.prepared {
            let mut cfg = instance.cfg.clone();
            cfg.prepared = false;
            if write_instance(&instance.dir, &cfg).is_ok() {
                marked += 1;
            }
        }
    }
    marked
}

fn prepare(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(
        args,
        &[
            "--instance",
            "--server-jar",
            "--java-home",
            "--minecraft-dir",
            "--version-json",
            "--client-jar",
            "--libraries-dir",
            "--assets-dir",
            "--root",
        ],
        &["--force"],
    )?;
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    if parsed.value(&["--instance"]).is_some() && !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let selector = parsed
        .value(&["--instance"])
        .map(str::to_string)
        .or_else(|| parsed.positionals.first().cloned());
    let instance = find_instance(selector.as_deref())?;
    let binaries = locate_binaries()?;
    let resources = resources_dir()?;
    std::fs::create_dir_all(&resources)?;
    let active = load_active_build();

    let api = query_launch_api(&binaries.prepare)
        .context("querying horizon-prepare --launch-api for the pinned Minecraft version")?;
    let version = api
        .minecraft
        .clone()
        .filter(|version| !version.trim().is_empty())
        .or_else(|| {
            (!instance.cfg.game_version.trim().is_empty())
                .then(|| instance.cfg.game_version.trim().to_string())
        })
        .ok_or_else(|| {
            anyhow!(
                "could not determine the Minecraft version Horizon needs (horizon-prepare --launch-api did not report 'minecraft')"
            )
        })?;
    let build_folder = active
        .as_ref()
        .map(|active| active.folder.clone())
        .unwrap_or_else(|| instance.cfg.build.clone());

    let force = parsed.has(&["--force"]);
    if !force {
        let check = check_resources(&binaries.prepare, &resources)?;
        if check.current {
            sync_prepared(&version, &build_folder);
            let value = json!({
                "engine": "rust",
                "prepared": true,
                "already_prepared": true,
                "resources": resources.display().to_string(),
                "game_version": version,
                "build": build_folder,
                "instance": instance.slug,
            });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!(
                    "Horizon resources for Minecraft {version} are already prepared at {}",
                    resources.display()
                ));
            }
            return Ok(());
        }
    }

    // Ensure the server jar and the Minecraft files horizon-prepare pins.
    let server_jar: PathBuf = match parsed.value(&["--server-jar"]) {
        Some(path) => {
            let path = PathBuf::from(path);
            if !path.is_file() {
                bail!("the --server-jar file '{}' does not exist", path.display());
            }
            path
        }
        None => {
            printer.status(format!(
                "Ensuring the Minecraft {version} server jar (needed once by horizon-prepare)..."
            ));
            horizon::ensure_server_jar_blocking(&version)
                .with_context(|| format!("ensuring the Minecraft {version} server jar"))?
        }
    };

    let minecraft_dir = parsed.value(&["--minecraft-dir"]);
    let mut layout_args: Vec<String> = Vec::new();
    if let Some(dir) = minecraft_dir {
        let path = PathBuf::from(dir);
        if !path.is_dir() {
            bail!(
                "the --minecraft-dir folder '{}' does not exist",
                path.display()
            );
        }
        layout_args.push("--minecraft-dir".to_string());
        layout_args.push(path.display().to_string());
        for flag in [
            "--version-json",
            "--client-jar",
            "--libraries-dir",
            "--assets-dir",
        ] {
            if let Some(value) = parsed.value(&[flag]) {
                layout_args.push(flag.to_string());
                layout_args.push(value.to_string());
            }
        }
    } else {
        // Populate the launcher's shared Mojang cache (client jar,
        // libraries, asset index and objects) unless the caller supplied
        // every piece of a custom layout.
        let custom = parsed.value(&["--version-json"]).is_some()
            && parsed.value(&["--client-jar"]).is_some()
            && parsed.value(&["--libraries-dir"]).is_some()
            && parsed.value(&["--assets-dir"]).is_some();
        let shared_prepare = if custom {
            None
        } else {
            printer.status(format!(
                "Ensuring Minecraft {version} client files for Horizon..."
            ));
            let progress = assets::ProgressHandle::new();
            Some(
                assets::prepare_vanilla_blocking(&version, true, &progress)
                    .with_context(|| format!("preparing Minecraft {version} client files"))?,
            )
        };
        let version_json = parsed
            .value(&["--version-json"])
            .map(str::to_string)
            .unwrap_or_else(|| {
                config::version_json_path(&version)
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            });
        let client_jar = parsed
            .value(&["--client-jar"])
            .map(str::to_string)
            .or_else(|| {
                shared_prepare
                    .as_ref()
                    .map(|report| report.jar_path.display().to_string())
            })
            .unwrap_or_default();
        let libraries_dir = parsed
            .value(&["--libraries-dir"])
            .map(str::to_string)
            .unwrap_or_else(|| {
                config::assets_download_dir()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            });
        let assets_dir = parsed
            .value(&["--assets-dir"])
            .map(str::to_string)
            .unwrap_or_else(|| {
                config::assets_dir()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            });
        for (flag, value) in [
            ("--version-json", version_json),
            ("--client-jar", client_jar),
            ("--libraries-dir", libraries_dir),
            ("--assets-dir", assets_dir),
        ] {
            if !value.is_empty() {
                layout_args.push(flag.to_string());
                layout_args.push(value);
            }
        }
    }

    let mut command = Command::new(&binaries.prepare);
    command
        .arg("--prepare")
        .arg("--output")
        .arg(&resources)
        .arg("--complete")
        .arg("--progress")
        .arg("json")
        .arg("--server-jar")
        .arg(&server_jar);
    for arg in &layout_args {
        command.arg(arg);
    }
    if let Some(home) = parsed.value(&["--java-home"]) {
        command.arg("--java-home").arg(home);
    }
    if let Some(root) = parsed.value(&["--root"]) {
        command.arg("--root").arg(root);
    }
    command
        .current_dir(binary_cwd(&binaries.prepare))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    printer.status(format!(
        "Preparing Horizon resources for Minecraft {version} with {}...",
        binaries.prepare.display()
    ));
    let mut child = command
        .spawn()
        .with_context(|| format!("starting {}", binaries.prepare.display()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("horizon-prepare stdout was not captured"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("horizon-prepare stderr was not captured"))?;
    let stderr_thread = std::thread::spawn(move || {
        let reader = BufReader::new(&mut stderr);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                eprintln!("{line}");
            }
        }
    });

    let mut prepare_error: Option<String> = None;
    let mut last_percent = -1i32;
    let mut message_count = 0usize;
    {
        let reader = BufReader::new(&mut stdout);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(value) => {
                    if let Some(message) = value.get("message").and_then(Value::as_str) {
                        if !message.trim().is_empty() {
                            message_count += 1;
                            eprintln!("{}", message.trim());
                        }
                    }
                    if let Some(fraction) = value.get("fraction").and_then(Value::as_f64) {
                        let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as i32;
                        if percent >= last_percent + 5 || (percent >= 100 && last_percent < 100) {
                            last_percent = percent;
                            eprintln!("  preparing... {percent}%");
                        }
                    }
                    if let Some(error) = value.get("error").and_then(Value::as_str) {
                        prepare_error = Some(error.to_string());
                    }
                }
                Err(_) => {
                    eprintln!("{trimmed}");
                }
            }
        }
    }
    let status = child.wait().context("waiting for horizon-prepare")?;
    let _ = stderr_thread.join();
    if !status.success() {
        let reason = prepare_error.unwrap_or_else(|| "see the output above".to_string());
        bail!("horizon-prepare failed ({status}): {reason}");
    }

    sync_prepared(&version, &build_folder);
    let value = json!({
        "engine": "rust",
        "prepared": true,
        "already_prepared": false,
        "resources": resources.display().to_string(),
        "game_version": version,
        "build": build_folder,
        "instance": instance.slug,
        "messages": message_count,
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        printer.line(format!(
            "Prepared Horizon resources for Minecraft {version} at {}",
            resources.display()
        ));
        if let Some(active) = &active {
            printer.line(format!("  Build: {}", active.folder));
        }
        printer.line("  You can now launch with 'folamc --rust --play'.");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// play
// ---------------------------------------------------------------------------

fn play_session_payload() -> Result<Value> {
    let active_name = data::active_username();
    let active_kind = data::active_account_kind();
    match (active_name.as_deref(), active_kind) {
        (Some(name), Some("microsoft")) => {
            let _ = name;
        }
        (Some(name), Some(kind)) => bail!(
            "Horizon requires a Microsoft account that owns Minecraft: Java Edition, but the active account '{name}' is {kind}; run 'folamc --account sign-in' or switch accounts with 'folamc --account switch <name>'"
        ),
        (Some(name), None) => bail!(
            "the active account '{name}' has no usable login session; run 'folamc --account sign-in'"
        ),
        (None, _) => bail!(
            "no active account; Horizon needs a signed-in Microsoft account (run 'folamc --account sign-in')"
        ),
    }
    let mut session = crate::launcher::auth::load_session().context(
        "loading the active Microsoft session (session.json); sign in with 'folamc --account sign-in'",
    )?;
    let now = chrono::Utc::now().timestamp();
    if session.expires_at <= now + 60 {
        let refreshed = crate::launcher::auth::refresh_session_blocking(&session.ms_refresh_token)
            .context("refreshing the Microsoft session")?;
        crate::launcher::auth::save_session(&refreshed).context("saving the refreshed session")?;
        session = refreshed;
    }
    if session.username.trim().is_empty() || session.mc_access_token.trim().is_empty() {
        bail!("the saved Microsoft session is incomplete; sign in again with 'folamc --account sign-in'");
    }
    Ok(json!({
        "name": session.username,
        "uuid": session.uuid,
        "access_token": session.mc_access_token,
        "user_type": "msa",
    }))
}

fn push_value_option(
    api: &LaunchApi,
    args: &mut Vec<String>,
    flag: &str,
    value: &str,
) -> Result<()> {
    api.require_option(flag)?;
    args.push(flag.to_string());
    args.push(value.to_string());
    Ok(())
}

fn push_flag_option(api: &LaunchApi, args: &mut Vec<String>, flag: &str) -> Result<()> {
    api.require_option(flag)?;
    args.push(flag.to_string());
    Ok(())
}

fn parse_positive_u32(raw: &str, flag: &str) -> Result<u32> {
    raw.trim()
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| anyhow!("invalid {flag} value '{raw}': expected a positive number"))
}

#[allow(clippy::too_many_arguments)]
fn stream_process_output<R: Read + Send + 'static>(
    reader: R,
    to_stderr: bool,
    json_output: bool,
    crash_marker: String,
    crash_slot: Arc<Mutex<Option<String>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let buffered = BufReader::new(reader);
        for line in buffered.lines() {
            let Ok(line) = line else { break };
            if let Some(index) = line.find(&crash_marker) {
                let path = line[index + crash_marker.len()..].trim().to_string();
                if !path.is_empty() {
                    if let Ok(mut slot) = crash_slot.lock() {
                        *slot = Some(path);
                    }
                }
            }
            if to_stderr || json_output {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
        }
    })
}

fn exit_meaning(code: i32, crash: Option<&str>) -> String {
    let crash_suffix = crash
        .map(|path| format!("; crash report: {path}"))
        .unwrap_or_default();
    match code {
        1 => format!("Horizon stopped on an error (exit code 1){crash_suffix}"),
        2 => "Horizon refused the command line (exit code 2)".to_string(),
        75 => "Horizon requested a server restart (exit code 75)".to_string(),
        101 => format!("Horizon panicked (exit code 101){crash_suffix}"),
        other => format!("Horizon exited with code {other}{crash_suffix}"),
    }
}

fn play(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(
        args,
        &[
            "--instance",
            "--width",
            "--height",
            "--quick-play-singleplayer",
            "--quick-play-multiplayer",
            "--player-dir",
        ],
        &["--fullscreen", "--developer-single-player"],
    )?;
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    if parsed.value(&["--instance"]).is_some() && !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let selector = parsed
        .value(&["--instance"])
        .map(str::to_string)
        .or_else(|| parsed.positionals.first().cloned());
    let instance = find_instance(selector.as_deref())?;
    let binaries = locate_binaries()?;
    let api = query_launch_api(&binaries.client).context("querying horizon-client --launch-api")?;

    let resources = resources_dir()?;
    let check = check_resources(&binaries.prepare, &resources)?;
    if !check.current {
        let detail = if check.detail.is_empty() {
            String::new()
        } else {
            format!("\n{detail}", detail = check.detail)
        };
        bail!(
            "Horizon resources are not prepared for the active build; run 'folamc --rust --prepare --instance {}' first{detail}",
            instance.slug
        );
    }

    let developer_single_player = parsed.has(&["--developer-single-player"]);
    let session_payload = if developer_single_player {
        None
    } else {
        Some(play_session_payload()?)
    };

    let settings = data::load_settings().unwrap_or_default();
    let default_width = if settings.java.window_width > 0 {
        settings.java.window_width
    } else {
        1280
    };
    let default_height = if settings.java.window_height > 0 {
        settings.java.window_height
    } else {
        720
    };
    let width = match parsed.value(&["--width"]) {
        Some(raw) => parse_positive_u32(raw, "--width")?,
        None => default_width,
    };
    let height = match parsed.value(&["--height"]) {
        Some(raw) => parse_positive_u32(raw, "--height")?,
        None => default_height,
    };
    let fullscreen = parsed.has(&["--fullscreen"]);
    let player_dir = parsed.value(&["--player-dir"]);
    let quick_single = parsed.value(&["--quick-play-singleplayer"]);
    let quick_multi = parsed.value(&["--quick-play-multiplayer"]);
    if let Some(world) = quick_single {
        if world.contains('/') || world.contains('\\') || world == "." || world == ".." {
            bail!("invalid --quick-play-singleplayer world '{world}': expected one folder name");
        }
    }

    let mut launch_args: Vec<String> = Vec::new();
    push_value_option(
        &api,
        &mut launch_args,
        "--resources",
        &resources.display().to_string(),
    )?;
    push_value_option(
        &api,
        &mut launch_args,
        "--game-dir",
        &instance.dir.display().to_string(),
    )?;
    push_value_option(
        &api,
        &mut launch_args,
        "--home",
        &instance.dir.display().to_string(),
    )?;
    if let Some(dir) = player_dir {
        push_value_option(&api, &mut launch_args, "--player-dir", dir)?;
    }
    push_value_option(&api, &mut launch_args, "--width", &width.to_string())?;
    push_value_option(&api, &mut launch_args, "--height", &height.to_string())?;
    if fullscreen {
        push_flag_option(&api, &mut launch_args, "--fullscreen")?;
    }
    if let Some(world) = quick_single {
        push_value_option(&api, &mut launch_args, "--quickPlaySingleplayer", world)?;
    }
    if let Some(server) = quick_multi {
        if server.trim().is_empty() {
            bail!("--quick-play-multiplayer cannot be empty");
        }
        push_value_option(
            &api,
            &mut launch_args,
            "--quickPlayMultiplayer",
            server.trim(),
        )?;
    }
    if developer_single_player {
        push_flag_option(&api, &mut launch_args, "--developer-single-player")?;
    }
    if session_payload.is_some() {
        push_flag_option(&api, &mut launch_args, "--session-stdin")?;
    }

    let mut command = Command::new(&binaries.client);
    command
        .args(&launch_args)
        .current_dir(&instance.dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if session_payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let account_label = session_payload
        .as_ref()
        .and_then(|payload| payload.get("name").and_then(Value::as_str))
        .unwrap_or("local single-player");
    printer.status(format!(
        "Launching Horizon for '{}' ({}) with {}...",
        instance.cfg.name, instance.slug, account_label
    ));
    let mut child = command
        .spawn()
        .with_context(|| format!("starting {}", binaries.client.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        if let Some(payload) = &session_payload {
            let text = serde_json::to_string(payload)?;
            let _ = stdin.write_all(text.as_bytes());
            let _ = stdin.write_all(b"\n");
            let _ = stdin.flush();
        }
        // Dropping stdin closes the pipe, which the game expects after it
        // has read the session JSON.
    }

    let crash_marker = api
        .crash_report_line
        .clone()
        .unwrap_or_else(|| CRASH_REPORT_LINE.to_string());
    let crash_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stdout_thread = child.stdout.take().map(|stdout| {
        stream_process_output(
            stdout,
            false,
            json_output,
            crash_marker.clone(),
            Arc::clone(&crash_slot),
        )
    });
    let stderr_thread = child.stderr.take().map(|stderr| {
        stream_process_output(
            stderr,
            true,
            json_output,
            crash_marker.clone(),
            Arc::clone(&crash_slot),
        )
    });
    let status = child.wait().context("waiting for horizon-client")?;
    if let Some(thread) = stdout_thread {
        let _ = thread.join();
    }
    if let Some(thread) = stderr_thread {
        let _ = thread.join();
    }
    let crash_report = crash_slot.lock().ok().and_then(|slot| slot.clone());
    let code = status.code();
    let success = matches!(code, Some(0));
    let value = json!({
        "engine": "rust",
        "instance": instance.slug,
        "name": instance.cfg.name,
        "account": session_payload.as_ref().and_then(|payload| payload.get("name").and_then(Value::as_str)),
        "developer_single_player": developer_single_player,
        "exit_code": code,
        "success": success,
        "crash_report": crash_report,
    });
    if success {
        if json_output {
            printer.json_value(&value)?;
        } else {
            printer.line("Horizon exited with code 0.");
        }
        return Ok(());
    }
    if json_output {
        printer.json_value(&value)?;
    }
    match code {
        Some(code) => bail!("{}", exit_meaning(code, crash_report.as_deref())),
        None => bail!(
            "Horizon was terminated by a signal{}",
            crash_report
                .map(|path| format!("; crash report: {path}"))
                .unwrap_or_default()
        ),
    }
}

// ---------------------------------------------------------------------------
// update
// ---------------------------------------------------------------------------

fn update_cmd(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(args, &[], &[])?;
    if !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    printer.status("Checking the newest Horizon nightly release...");
    let release = horizon::fetch_release_blocking(None)
        .context("checking the newest Horizon nightly release (horizon-rust/horizon)")?;
    let active = load_active_build();
    let target_folder = release.folder_name();

    let up_to_date = active
        .as_ref()
        .map(|active| {
            (active.release_id == release.id || active.folder == target_folder)
                && active_build_dir(active)
                    .ok()
                    .map(|dir| {
                        let (client, prepare) = inspect_build(&dir);
                        client.is_some() && prepare.is_some()
                    })
                    .unwrap_or(false)
        })
        .unwrap_or(false);

    if up_to_date {
        let active = active.expect("checked above");
        let value = json!({
            "engine": "rust",
            "updated": false,
            "up_to_date": true,
            "release": release_json(&release),
            "active_build": active_build_json(&active),
            "previous_build": null,
            "instances_marked": 0,
        });
        if json_output {
            printer.json_value(&value)?;
        } else {
            printer.line(format!(
                "Horizon is up to date: {} ({})",
                if active.tag.is_empty() {
                    &active.folder
                } else {
                    &active.tag
                },
                active.folder
            ));
        }
        return Ok(());
    }

    let previous = active.as_ref().map(active_build_json);
    printer.status(format!(
        "New Horizon release found: {} ({})",
        release.display_tag(),
        release.tag
    ));
    let installed = install_release(&release, &printer, json_output)?;
    let marked = sync_unprepared();
    let value = json!({
        "engine": "rust",
        "updated": true,
        "up_to_date": false,
        "release": release_json(&release),
        "folder": installed.folder,
        "build_dir": installed.build_dir.display().to_string(),
        "reused": installed.reused,
        "checksum_verified": installed.checksum_verified,
        "minecraft": installed.minecraft,
        "active_build": active_build_json(&installed.active),
        "previous_build": previous,
        "instances_marked": marked,
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        if installed.reused {
            printer.line(format!(
                "Activated the existing Horizon build at {}",
                installed.build_dir.display()
            ));
        } else {
            printer.line(format!(
                "Updated Horizon to {} at {}",
                release.display_tag(),
                installed.build_dir.display()
            ));
        }
        if let Some(previous) = active.as_ref() {
            printer.line(format!(
                "  Previous build kept at {}",
                active_build_dir(previous)
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_else(|_| previous.folder.clone())
            ));
        }
        if let Some(minecraft) = &installed.minecraft {
            printer.line(format!("  Minecraft: {minecraft}"));
        }
        if marked > 0 {
            printer.line(format!(
                "  Marked {marked} instance(s) for re-preparation; run 'folamc --rust --prepare'."
            ));
        } else {
            printer.line("  Run 'folamc --rust --prepare' before playing.");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// logs (used by shared::handle_logs)
// ---------------------------------------------------------------------------

fn instance_log_candidate(instance: &RustInstance, crash: bool) -> Option<PathBuf> {
    if crash {
        shared::newest_crash_report(&instance.dir.join("crash-reports"))
    } else {
        let latest = instance.dir.join("logs").join("latest.log");
        if latest.is_file() {
            Some(latest)
        } else {
            None
        }
    }
}

pub(crate) fn resolve_log(selector: Option<&str>, crash: bool) -> Result<PathBuf> {
    if let Some(selector) = selector {
        let instance = find_instance(Some(selector))?;
        return instance_log_candidate(&instance, crash).ok_or_else(|| {
            if crash {
                anyhow!(
                    "no crash reports found for Rust instance '{}' ({})",
                    instance.cfg.name,
                    instance.slug
                )
            } else {
                anyhow!(
                    "no log found for Rust instance '{}' ({}) - expected {}",
                    instance.cfg.name,
                    instance.slug,
                    instance.dir.join("logs").join("latest.log").display()
                )
            }
        });
    }
    let base = config::rust_instances_dir()?;
    let instances = scan_instances();
    if instances.is_empty() {
        bail!("no Rust instances found under {}", base.display());
    }
    for instance in &instances {
        if let Some(path) = instance_log_candidate(instance, crash) {
            return Ok(path);
        }
    }
    if crash {
        bail!(
            "no crash reports found for Rust instances under {}",
            base.display()
        );
    }
    bail!(
        "no Horizon game logs found under {} (run a game first)",
        base.display()
    )
}
