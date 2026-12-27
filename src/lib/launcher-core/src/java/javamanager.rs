//! JavaManager — managed Java installations under `folamc/JavaManager/`.
//!
//! Layout:
//!
//! ```text
//! JavaManager/
//! ├── downloaded.json    what is installed (provider → version → entry)
//! ├── javasource.json    what Mojang / Azul / Adoptium offer (fetched cache)
//! └── java/
//!     ├── mojang-java-17.0.8/
//!     ├── azul-zulu17.54.21-ca-jdk17.0.9/
//!     └── adoptium-temurin-17.0.9+9/
//! ```
//!
//! `downloaded.json` entry fields are exactly the ones the spec fixes:
//! `location` (relative to `JavaManager/`, so the data folder stays
//! movable), `version` (the `java -version` number) and `size` (the
//! installed folder's total in MiB). `javasource.json` entries carry
//! `downloadlink`, `version` and `size` (download size in MiB, when the
//! provider catalog gives one).
//!
//! Archives are extracted zip-slip safe. `.zip` is unpacked by a small
//! reader over `flate2` (stored + deflate entries, no encryption);
//! `.tar.gz` by a minimal ustar reader over `flate2`. Single nested root
//! folders are flattened so `<name>/bin/java` lands directly in the
//! install folder.

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::{DeflateDecoder, GzDecoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config;

// ---------------------------------------------------------------------------
// JSON models
// ---------------------------------------------------------------------------

/// One installed Java in `downloaded.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JavaEntry {
    /// Folder of the installation, relative to `JavaManager/`.
    pub location: String,
    /// The `java -version` number, e.g. `17.0.9`.
    pub version: String,
    /// Total size of the installation folder in MiB.
    #[serde(default)]
    pub size: u64,
}

/// One provider-offered Java in `javasource.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JavaSourceEntry {
    /// The archive URL to download.
    #[serde(rename = "downloadlink")]
    pub download_link: String,
    /// The `java -version` number this archive provides.
    pub version: String,
    /// Download size in MiB when the provider exposes one (0 = unknown).
    #[serde(default)]
    pub size: u64,
}

/// provider → version → entry.
pub type JavaMap = BTreeMap<String, BTreeMap<String, JavaEntry>>;
pub type JavaSourceMap = BTreeMap<String, BTreeMap<String, JavaSourceEntry>>;

/// Root object of `downloaded.json`: `{"java": {"installed": {...}}}`.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct DownloadedJavas {
    pub java: DownloadedJavaRoot,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct DownloadedJavaRoot {
    #[serde(default)]
    pub installed: JavaMap,
}

/// Root object of `javasource.json`: `{"java": {"source": {...}}}`.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct JavaSources {
    pub java: JavaSourceRoot,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct JavaSourceRoot {
    #[serde(default)]
    pub source: JavaSourceMap,
    /// True when `source` was fetched with every available version from all
    /// three providers (older caches only held the core majors + latest).
    #[serde(default)]
    pub full_catalog: bool,
}

/// The three providers, in picker order.
pub const PROVIDERS: [&str; 3] = ["mojang", "azul", "adoptium"];

/// The Java majors the picker always offers (plus the latest feature release).
pub const CORE_JAVA_MAJORS: [u32; 5] = [8, 11, 17, 21, 25];

// ---------------------------------------------------------------------------
// Load / save
// ---------------------------------------------------------------------------

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    if !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(path)?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&raw)
        .map(Some)
        .with_context(|| format!("parsing {}", path.display()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(value)?;
    std::fs::write(&tmp, format!("{json}\n"))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// `folamc/JavaManager`.
pub fn manager_root() -> Result<PathBuf> {
    config::java_manager_dir()
}

/// `folamc/JavaManager/java`.
pub fn java_dir() -> Result<PathBuf> {
    config::java_manager_java_dir()
}

/// Load `downloaded.json`; a missing or empty file is an empty map.
pub fn load_downloaded() -> Result<DownloadedJavas> {
    Ok(read_json(&config::java_downloaded_json()?)?.unwrap_or_default())
}

/// Persist `downloaded.json`.
pub fn save_downloaded(value: &DownloadedJavas) -> Result<()> {
    write_json(&config::java_downloaded_json()?, value)
}

/// Load `javasource.json`; a missing or empty file is an empty map.
pub fn load_sources() -> Result<JavaSources> {
    Ok(read_json(&config::java_source_json()?)?.unwrap_or_default())
}

/// Persist `javasource.json`.
pub fn save_sources(value: &JavaSources) -> Result<()> {
    write_json(&config::java_source_json()?, value)
}

/// `javasource.json` older than this is refreshed when the picker opens.
const SOURCE_MAX_AGE_SECS: u64 = 24 * 60 * 60;

/// Mojang never published a Java 11 runtime manifest (its metadata jumps from
/// Java 8 to 16/17), so Java 11 is only expected from Adoptium and Azul.
fn provider_requires_core_major(provider: &str, major: u32) -> bool {
    !(provider == "mojang" && major == 11)
}

/// True when `javasource.json` covers the Java 8 / 11 / 17 / 21 / 25 choices
/// and holds the full provider catalog for the installer menu.
fn sources_cover_required_offers(value: &JavaSources) -> bool {
    if !value.java.full_catalog {
        return false;
    }
    PROVIDERS.iter().all(|provider| {
        let Some(map) = value.java.source.get(*provider) else {
            return false;
        };
        CORE_JAVA_MAJORS.iter().all(|major| {
            if !provider_requires_core_major(provider, *major) {
                return true;
            }
            map.values()
                .any(|entry| java_major(&entry.version) == Some(*major))
        })
    })
}

/// True when `javasource.json` is missing, older than 24 h, or predates the
/// full provider catalog (all available versions from all three providers).
pub fn sources_stale() -> bool {
    let path = match config::java_source_json() {
        Ok(p) => p,
        Err(_) => return true,
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    let expired = match modified.elapsed() {
        Ok(age) => age.as_secs() > SOURCE_MAX_AGE_SECS,
        Err(_) => true,
    };
    if expired {
        return true;
    }
    match read_json::<JavaSources>(&path) {
        Ok(Some(value)) => !sources_cover_required_offers(&value),
        _ => true,
    }
}

// ---------------------------------------------------------------------------
// Size + executable resolution
// ---------------------------------------------------------------------------

/// Total size of a folder tree in MiB (whole number).
pub fn dir_size_mib(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ty) = entry.file_type() else { continue };
            let p = entry.path();
            if ty.is_dir() {
                stack.push(p);
            } else if ty.is_file() {
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total / (1024 * 1024)
}

/// Find the `java` executable inside an extracted runtime folder:
/// `bin/java[.exe]`, or `Contents/Home/bin/java` inside a macOS bundle.
pub fn find_java_exe(dir: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let candidates = [
        dir.join("bin").join(exe),
        dir.join("Contents").join("Home").join("bin").join(exe),
    ];
    candidates.into_iter().find(|c| c.is_file())
}

// ---------------------------------------------------------------------------
// Install / uninstall
// ---------------------------------------------------------------------------

/// Progress callback: bytes downloaded so far, total bytes (0 = unknown).
pub type ProgressFn<'a> = &'a (dyn Fn(u64, u64) + Send + Sync + 'a);

/// Install one Java from `provider` (a [`PROVIDERS`] member) at
/// `download_link` into `JavaManager/java/<provider>-java-<version>/`,
/// then register it in `downloaded.json`. Blocking — call from a
/// background executor.
pub fn install(
    provider: &str,
    version: &str,
    download_link: &str,
    on_progress: Option<ProgressFn<'_>>,
) -> Result<JavaEntry> {
    if !PROVIDERS.contains(&provider) {
        bail!("unknown Java provider {provider}");
    }
    if version.trim().is_empty() || download_link.trim().is_empty() {
        bail!("version and download link are required");
    }

    let java_root = java_dir()?;
    std::fs::create_dir_all(&java_root)?;

    let folder_name = format!("{provider}-java-{version}");
    let dest = java_root.join(&folder_name);
    if dest.exists() {
        bail!("{folder_name} is already installed");
    }
    let tmp = java_root.join(format!(".tmp-{provider}-{version}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;

    let result = (|| {
        if provider == "mojang" && !is_archive_link(download_link) {
            // Mojang publishes a per-platform file manifest, not one zip.
            download_mojang_manifest_blocking(download_link, &tmp, on_progress)?;
        } else {
            let archive = download_archive(download_link, &tmp, on_progress)?;
            extract_archive(&archive, &tmp)?;
            std::fs::remove_file(&archive)
                .with_context(|| format!("removing {}", archive.display()))?;
            flatten_single_root(&tmp)?;
        }

        if find_java_exe(&tmp).is_none() {
            bail!("the archive does not contain a bin/java executable");
        }

        if dest.exists() {
            bail!("{folder_name} appeared while installing");
        }
        std::fs::rename(&tmp, &dest)
            .with_context(|| format!("moving {} into place", tmp.display()))?;

        let entry = JavaEntry {
            location: format!("java/{folder_name}"),
            version: version.to_string(),
            size: dir_size_mib(&dest),
        };
        let mut downloaded = load_downloaded()?;
        downloaded
            .java
            .installed
            .entry(provider.to_string())
            .or_default()
            .insert(version.to_string(), entry.clone());
        save_downloaded(&downloaded)?;
        Ok(entry)
    })();

    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

/// Remove one installed Java: delete its folder and its `downloaded.json`
/// entry. Returns false when nothing was installed under that key.
pub fn uninstall(provider: &str, version: &str) -> Result<bool> {
    let mut downloaded = load_downloaded()?;
    let Some(provider_map) = downloaded.java.installed.get_mut(provider) else {
        return Ok(false);
    };
    let Some(entry) = provider_map.remove(version) else {
        return Ok(false);
    };
    if provider_map.is_empty() {
        downloaded.java.installed.remove(provider);
    }
    save_downloaded(&downloaded)?;

    let root = manager_root()?;
    // `location` is validated: it must stay under JavaManager/java/.
    let rel = Path::new(&entry.location);
    if rel
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        bail!("invalid install location");
    }
    let dir = root.join(rel);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(true)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ty.is_symlink() {
            #[cfg(unix)]
            {
                let target = std::fs::read_link(&from)?;
                std::os::unix::fs::symlink(target, &to)?;
            }
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn safe_folder_part(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Duplicate one managed Java installation on disk and register the copy in
/// `downloaded.json` under a new key. Returns the new entry.
pub fn duplicate(provider: &str, version_key: &str) -> Result<JavaEntry> {
    if !PROVIDERS.contains(&provider) {
        bail!("unknown Java provider {provider}");
    }
    let mut downloaded = load_downloaded()?;
    let Some(entry) = downloaded
        .java
        .installed
        .get(provider)
        .and_then(|map| map.get(version_key))
        .cloned()
    else {
        bail!("Java {version_key} is not installed for {provider}");
    };
    let rel = Path::new(&entry.location);
    if rel
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        bail!("invalid install location");
    }
    let root = manager_root()?;
    let src = root.join(rel);
    if !src.is_dir() {
        bail!("Java folder is missing: {}", src.display());
    }
    let java_root = java_dir()?;
    std::fs::create_dir_all(&java_root)?;

    let mut n = 1u32;
    let (new_key, folder_name) = loop {
        let key = format!("{version_key}#copy-{n}");
        let already = downloaded
            .java
            .installed
            .get(provider)
            .map(|map| map.contains_key(&key))
            .unwrap_or(false);
        let folder = format!("{provider}-java-{}-copy-{n}", safe_folder_part(version_key));
        if !already && !java_root.join(&folder).exists() {
            break (key, folder);
        }
        n = n.saturating_add(1);
    };

    let dest = java_root.join(&folder_name);
    let tmp = java_root.join(format!(".tmp-copy-{provider}-{n}"));
    let _ = std::fs::remove_dir_all(&tmp);
    let result = (|| -> Result<JavaEntry> {
        copy_dir_recursive(&src, &tmp)?;
        if find_java_exe(&tmp).is_none() {
            bail!("the duplicated folder does not contain a Java executable");
        }
        if dest.exists() {
            bail!("{folder_name} appeared while duplicating");
        }
        std::fs::rename(&tmp, &dest)?;
        let new_entry = JavaEntry {
            location: format!("java/{folder_name}"),
            version: entry.version.clone(),
            size: dir_size_mib(&dest),
        };
        downloaded
            .java
            .installed
            .entry(provider.to_string())
            .or_default()
            .insert(new_key, new_entry.clone());
        if let Err(e) = save_downloaded(&downloaded) {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(e);
        }
        Ok(new_entry)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

/// The executable of an installed Java, resolved from `downloaded.json`.
/// `version` selects the entry; the returned path is the `java` binary.
pub fn installed_java_exe(provider: &str, version: &str) -> Option<PathBuf> {
    let downloaded = load_downloaded().ok()?;
    let entry = downloaded.java.installed.get(provider)?.get(version)?;
    let root = manager_root().ok()?;
    let dir = root.join(&entry.location);
    find_java_exe(&dir)
}

/// Pick the first installed Java whose major version matches `major`
/// (searching the providers in [`PROVIDERS`] order). Returns
/// `(provider, version, exe)`.
pub fn find_installed_with_major(major: u32) -> Option<(String, String, PathBuf)> {
    let downloaded = load_downloaded().ok()?;
    let root = manager_root().ok()?;
    for provider in PROVIDERS {
        let Some(map) = downloaded.java.installed.get(provider) else {
            continue;
        };
        for (version, entry) in map {
            let entry_major = java_major(&entry.version).or_else(|| java_major(version));
            if entry_major != Some(major) {
                continue;
            }
            if let Some(exe) = find_java_exe(&root.join(&entry.location)) {
                return Some((provider.to_string(), version.clone(), exe));
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Detection / probing
// ---------------------------------------------------------------------------

/// Build a `java -version` command for `path` without flashing a console
/// window on Windows.
fn java_version_command(path: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Parse the major version out of a `java -version` banner
/// (`openjdk version "17.0.21" …` → 17, `"1.8.0_402"` → 8).
pub fn java_major_from_banner(text: &str) -> Option<u32> {
    let start = text.find('"')?;
    let rest = &text[start + 1..];
    let end = rest.find('"')?;
    java_major(&rest[..end])
}

/// Run `java -version` for `path`, returning `(major, banner)` where the
/// banner is the first non-empty version line. `None` when the file does
/// not exist, fails to start, or answers without a parseable version.
pub fn probe_java_info(path: &Path) -> Option<(u32, String)> {
    if !path.is_file() {
        return None;
    }
    let output = java_version_command(path).output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stderr}\n{stdout}");
    let major = java_major_from_banner(&combined)?;
    let banner = combined
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string();
    if banner.is_empty() {
        return None;
    }
    Some((major, banner))
}

/// Managed runtimes under `JavaManager`, in provider/install order.
fn managed_java_candidates(out: &mut Vec<PathBuf>) {
    let Ok(downloaded) = load_downloaded() else {
        return;
    };
    let Ok(root) = manager_root() else {
        return;
    };
    let mut push = |map: &std::collections::BTreeMap<String, JavaEntry>| {
        for entry in map.values() {
            if let Some(exe) = find_java_exe(&root.join(&entry.location)) {
                if !out.contains(&exe) {
                    out.push(exe);
                }
            }
        }
    };
    for provider in PROVIDERS {
        if let Some(map) = downloaded.java.installed.get(provider) {
            push(map);
        }
    }
    for (provider, map) in &downloaded.java.installed {
        if PROVIDERS.contains(&provider.as_str()) {
            continue;
        }
        push(map);
    }
}

/// System Java candidates: `JAVA_HOME`, `PATH`, then common JDK/JRE install
/// folders (vendor folders under Program Files on Windows, `/usr/lib/jvm`
/// on Linux, `/Library/Java/JavaVirtualMachines` on macOS).
fn system_java_candidates(out: &mut Vec<PathBuf>) {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut push = |path: PathBuf| {
        if path.is_file() && !out.contains(&path) {
            out.push(path);
        }
    };

    if let Ok(home) = std::env::var("JAVA_HOME") {
        let home = home.trim();
        if !home.is_empty() {
            push(Path::new(home).join("bin").join(exe));
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.as_os_str().is_empty() {
                push(dir.join(exe));
            }
        }
    }

    #[cfg(windows)]
    {
        let roots = [
            std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string()),
            std::env::var("ProgramFiles(x86)")
                .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string()),
        ];
        let vendors = [
            "Java",
            "Eclipse Adoptium",
            "Eclipse Foundation",
            "AdoptOpenJDK",
            "Zulu",
            "Microsoft",
            "BellSoft",
            "Amazon Corretto",
            "Semeru",
            "OpenJDK",
            "Temurin",
        ];
        for root in roots {
            for vendor in vendors {
                let base = Path::new(&root).join(vendor);
                let Ok(entries) = std::fs::read_dir(&base) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let dir = entry.path();
                    push(dir.join("bin").join("java.exe"));
                    push(dir.join("Contents").join("Home").join("bin").join("java.exe"));
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for base in ["/usr/lib/jvm", "/usr/lib64/jvm", "/opt/java", "/opt/jdk"] {
            if let Ok(entries) = std::fs::read_dir(base) {
                for entry in entries.flatten() {
                    push(entry.path().join("bin").join("java"));
                }
            }
        }
        push(PathBuf::from("/usr/bin/java"));
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(entries) = std::fs::read_dir("/Library/Java/JavaVirtualMachines") {
            for entry in entries.flatten() {
                push(entry
                    .path()
                    .join("Contents")
                    .join("Home")
                    .join("bin")
                    .join("java"));
            }
        }
        push(PathBuf::from("/usr/bin/java"));
    }
}

/// Every candidate executable, managed runtimes first.
fn all_java_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    managed_java_candidates(&mut out);
    system_java_candidates(&mut out);
    out
}

/// First runnable Java found (managed runtimes first, then `JAVA_HOME`,
/// `PATH` and common JDK install folders). Returns `(exe, major, banner)`.
pub fn detect_any_java() -> Option<(PathBuf, u32, String)> {
    for candidate in all_java_candidates() {
        if let Some((major, banner)) = probe_java_info(&candidate) {
            return Some((candidate, major, banner));
        }
    }
    None
}

/// A runnable Java matching `major` (managed runtimes first). Returns
/// `(exe, major, banner)`.
pub fn detect_java_for_major(major: u32) -> Option<(PathBuf, u32, String)> {
    for candidate in all_java_candidates() {
        if let Some((found, banner)) = probe_java_info(&candidate) {
            if found == major {
                return Some((candidate, found, banner));
            }
        }
    }
    None
}

/// The runnable Java closest to `major` from above (managed runtimes win a
/// tie). Returns `(exe, major, banner)`.
pub fn detect_java_at_least(major: u32) -> Option<(PathBuf, u32, String)> {
    all_java_candidates()
        .into_iter()
        .filter_map(|path| probe_java_info(&path).map(|(found, banner)| (path, found, banner)))
        .filter(|(_, found, _)| *found >= major)
        .min_by_key(|(_, found, _)| *found)
}

/// Parse the major version out of a `java -version` string
/// (`17.0.9` → 17, `21.0.1` → 21, `1.8.0_402` → 8).
pub fn java_major(version: &str) -> Option<u32> {
    let mut it = version.trim().split('.');
    let first: &str = it.next()?.trim_start_matches('j');
    if first == "1" {
        // Old scheme: 1.8.0_x → 8
        let second: &str = it.next()?;
        return second.parse().ok();
    }
    first.parse().ok()
}

/// The offer of `provider` to preselect for a game that needs Java
/// `wanted`: that major, else the closest newer one, else the newest.
pub fn preferred_offer<'a>(
    sources: &'a JavaSources,
    provider: &str,
    wanted: Option<u32>,
) -> Option<(&'a String, &'a JavaSourceEntry)> {
    let offers = sources.java.source.get(provider)?;
    let major = |entry: &JavaSourceEntry| java_major(&entry.version).unwrap_or(0);
    wanted
        .and_then(|wanted| {
            offers
                .iter()
                .filter(|(_, entry)| major(entry) >= wanted)
                .min_by_key(|(_, entry)| major(entry))
        })
        .or_else(|| offers.iter().max_by_key(|(_, entry)| major(entry)))
}

/// Every Java major to offer: the core ones plus whatever the provider
/// catalogs list, ascending.
pub fn offered_majors(sources: Option<&JavaSources>) -> Vec<u32> {
    let listed = sources
        .into_iter()
        .flat_map(|s| s.java.source.values())
        .flat_map(|offers| offers.values())
        .filter_map(|entry| java_major(&entry.version));
    CORE_JAVA_MAJORS
        .into_iter()
        .chain(listed)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// ---------------------------------------------------------------------------
// Download + extract
// ---------------------------------------------------------------------------

/// Download `url` into `dir`, returning the archive path. Streams to disk
/// so multi-hundred-MiB JDKs never sit in RAM; reports progress when a
/// callback is given. Blocking — the crate's reqwest stack is async, so
/// this drives a current-thread tokio runtime (the same pattern as
/// `downloads::download_client_jar_blocking`).
pub(crate) fn download_archive(url: &str, dir: &Path, on_progress: Option<ProgressFn<'_>>) -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building tokio runtime")?;
    rt.block_on(async move { download_archive_async(url, dir, on_progress).await })
}

/// True when `url` points at a single `.zip` / `.tar(.gz)` archive.
fn is_archive_link(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    path.ends_with(".zip")
        || path.ends_with(".tar")
        || path.ends_with(".tar.gz")
        || path.ends_with(".tgz")
}

/// HTTP client for Java downloads. The shared catalog client has a 22 s
/// total timeout, which is far too short for multi-megabyte runtime files
/// (Mojang's `jvm.dll` alone is ~12 MiB). Here only connecting and stalled
/// reads are bounded; a file may take as long as it keeps receiving data.
fn java_download_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .read_timeout(std::time::Duration::from_secs(120))
        .user_agent("FolaMC/0.1 (Material 3 launcher)")
        .build()
        .context("building Java download HTTP client")
}

/// Download every file in a Mojang runtime manifest into `dir`.
fn download_mojang_manifest_blocking(
    manifest_url: &str,
    dir: &Path,
    on_progress: Option<ProgressFn<'_>>,
) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building tokio runtime")?;
    rt.block_on(download_mojang_manifest_async(
        manifest_url,
        dir,
        on_progress,
    ))
}

async fn download_mojang_manifest_async(
    manifest_url: &str,
    dir: &Path,
    on_progress: Option<ProgressFn<'_>>,
) -> Result<()> {
    let client = java_download_client()?;
    let doc: Value = client
        .get(manifest_url)
        .send()
        .await
        .map_err(|e| anyhow!("downloading Mojang runtime manifest: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("downloading Mojang runtime manifest: {e}"))?
        .json()
        .await
        .map_err(|e| anyhow!("parsing Mojang runtime manifest: {e}"))?;
    let files = doc
        .get("files")
        .and_then(|f| f.as_object())
        .ok_or_else(|| anyhow!("Mojang runtime manifest has no files map"))?;

    struct ManifestFile {
        name: String,
        url: String,
        sha1: Option<String>,
        size: Option<u64>,
        executable: bool,
    }

    let mut entries: Vec<ManifestFile> = Vec::new();
    let mut total: u64 = 0;
    for (name, meta) in files {
        if meta.get("type").and_then(|t| t.as_str()) != Some("file") {
            continue;
        }
        let Some(url) = meta.pointer("/downloads/raw/url").and_then(|u| u.as_str()) else {
            continue;
        };
        let executable = meta
            .get("executable")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let size = meta.pointer("/downloads/raw/size").and_then(|s| s.as_u64());
        let sha1 = meta
            .pointer("/downloads/raw/sha1")
            .and_then(|s| s.as_str())
            .map(|s| s.to_ascii_lowercase());
        total += size.unwrap_or(0);
        entries.push(ManifestFile {
            name: name.clone(),
            url: url.to_string(),
            sha1,
            size,
            executable,
        });
    }
    if entries.is_empty() {
        bail!("Mojang runtime manifest lists no files");
    }
    if let Some(cb) = on_progress {
        cb(0, total);
    }

    // Fetch a batch at a time so a runtime with 400 files doesn't spend
    // minutes serially waiting on one slow connection at a time.
    const BATCH: usize = 8;
    let mut done: u64 = 0;
    for batch in entries.chunks(BATCH) {
        let mut handles = Vec::with_capacity(batch.len());
        for item in batch {
            let client = client.clone();
            let dir = dir.to_path_buf();
            let name = item.name.clone();
            let url = item.url.clone();
            let sha1 = item.sha1.clone();
            let size = item.size;
            let executable = item.executable;
            handles.push(tokio::spawn(async move {
                const ATTEMPTS: u32 = 3;
                let mut last_err = None;
                for attempt in 0..ATTEMPTS {
                    match download_manifest_file(
                        &client,
                        &dir,
                        &name,
                        &url,
                        size,
                        sha1.as_deref(),
                        executable,
                    )
                    .await
                    {
                        Ok(bytes) => return Ok(bytes),
                        Err(e) => {
                            last_err = Some(e);
                            if attempt + 1 < ATTEMPTS {
                                tokio::time::sleep(std::time::Duration::from_millis(
                                    500 * (attempt as u64 + 1),
                                ))
                                .await;
                            }
                        }
                    }
                }
                Err(last_err.unwrap_or_else(|| anyhow!("downloading Mojang runtime file {name}")))
            }));
        }
        for handle in handles {
            let bytes = handle
                .await
                .map_err(|e| anyhow!("Mojang runtime download task failed: {e}"))??;
            done += bytes;
            if let Some(cb) = on_progress {
                cb(done, total.max(done));
            }
        }
    }
    Ok(())
}

async fn download_manifest_file(
    client: &reqwest::Client,
    dir: &Path,
    name: &str,
    url: &str,
    expected_size: Option<u64>,
    expected_sha1: Option<&str>,
    executable: bool,
) -> Result<u64> {
    use std::io::Write;

    let safe = safe_join(dir, name)?;
    if let Some(parent) = safe.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut part_os = safe.clone().into_os_string();
    part_os.push(".part");
    let part = PathBuf::from(part_os);
    let _ = std::fs::remove_file(&part);

    let mut res = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow!("downloading Mojang runtime file {name}: {e}"))?;
    let mut file =
        std::fs::File::create(&part).with_context(|| format!("creating {}", part.display()))?;
    let mut hasher = sha1_smol::Sha1::new();
    let mut written: u64 = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|e| anyhow!("reading Mojang runtime file {name}: {e}"))?
    {
        file.write_all(&chunk)
            .with_context(|| format!("writing {}", part.display()))?;
        hasher.update(&chunk);
        written += chunk.len() as u64;
    }
    file.flush()?;
    drop(file);

    if let Some(size) = expected_size {
        if written != size {
            let _ = std::fs::remove_file(&part);
            bail!("Mojang runtime file {name} has size {written}, expected {size}");
        }
    }
    if let Some(expected) = expected_sha1 {
        let actual = hasher.digest().to_string();
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = std::fs::remove_file(&part);
            bail!("Mojang runtime file {name} failed its sha1 check");
        }
    }
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    let _ = executable;
    std::fs::rename(&part, &safe).with_context(|| format!("moving {}", safe.display()))?;
    Ok(written)
}

async fn download_archive_async(
    url: &str,
    dir: &Path,
    on_progress: Option<ProgressFn<'_>>,
) -> Result<PathBuf> {
    use std::io::Write;

    let name = url.split('/').next_back().unwrap_or("java-archive");
    let name = name.split('?').next().unwrap_or("java-archive");
    let name = if name.is_empty() {
        "java-archive"
    } else {
        name
    };
    let dest = dir.join(name);

    let client = java_download_client()?;
    let mut res = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow!("downloading Java archive: {e}"))?;

    let total = res.content_length().unwrap_or(0);
    let mut file =
        std::fs::File::create(&dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut downloaded: u64 = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|e| anyhow!("reading Java archive: {e}"))?
    {
        file.write_all(&chunk)
            .with_context(|| format!("writing {}", dest.display()))?;
        downloaded += chunk.len() as u64;
        if let Some(cb) = on_progress {
            cb(downloaded, total);
        }
    }
    file.flush()?;
    Ok(dest)
}

/// Extract `archive` (`.zip` or `.tar.gz`/`.tgz`) into `dir`, refusing any
/// entry whose resolved path escapes `dir` (zip-slip). Shared by managed
/// Java archives and the CLI's Horizon build unpacker.
pub fn extract_archive(archive: &Path, dir: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.ends_with(".zip") {
        extract_zip(archive, dir)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        extract_tar_gz(archive, dir)
    } else if name.ends_with(".tar") {
        extract_tar(archive, dir)
    } else {
        bail!("unsupported Java archive format: {name}");
    }
}

/// A zip local-file-header entry, parsed by hand (the crate tree has no
/// `zip` dependency and one is not needed for provider archives: they are
/// plain stored/deflate entries without encryption or zip64 extremes).
pub(crate) struct ZipEntry {
    pub(crate) method: u16,
    pub(crate) crc: u32,
    pub(crate) compressed_size: u64,
    pub(crate) uncompressed_size: u64,
    pub(crate) name: String,
    pub(crate) data_offset: u64,
}

fn read_u16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([b[at], b[at + 1]]))
}
fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]))
}

/// Parse every entry of a zip file.
///
/// The **central directory** is the source of truth: it always carries
/// the real sizes and local-header offsets, even for streamed zips whose
/// local headers hold zeros plus a data descriptor after the data
/// (packwiz/Go writes `.mrpack` files that way — the old local-header-only
/// reader sliced an EMPTY deflate stream out of those and every Modrinth
/// modpack install died with "incomplete deflate stream"). The local
/// header at each central entry's offset only contributes the data
/// offset (its own name/extra lengths can differ from the central copy).
///
/// The old local-header scan stays as the fallback for archives without a
/// readable central directory — with the same limits as before: entries
/// with `0xFFFFFFFF` sizes (zip64) are rejected, and a data-descriptor
/// local header says `compressed_size = 0`, so those only ever worked
/// through the central directory anyway.
pub(crate) fn parse_zip_entries(data: &[u8]) -> Result<Vec<ZipEntry>> {
    match parse_central_directory(data) {
        Ok(Some(entries)) => Ok(entries),
        Ok(None) => parse_local_headers(data),
        Err(e) => Err(e),
    }
}

/// The end-of-central-directory record, found by scanning backwards from
/// the file's tail.
fn find_eocd(data: &[u8]) -> Option<usize> {
    if data.len() < 22 {
        return None;
    }
    // The record itself is 22 bytes; a trailing comment can add up to
    // 65535 — scan the last ~64K window backwards for the signature.
    let window = data.len().min(22 + 65_535);
    let start = data.len() - window;
    (start..=data.len() - 22).rev().find(|&at| &data[at..at + 4] == b"PK\x05\x06")
}

/// Read the central directory into entries. `Ok(None)` when the file
/// carries no readable central record at all (fall back to the local
/// scan); `Err` when there IS one but it is unusable (truncated, zip64)
/// — a half-parsed archive must fail loudly, not silently.
fn parse_central_directory(data: &[u8]) -> Result<Option<Vec<ZipEntry>>> {
    let Some(eocd) = find_eocd(data) else {
        return Ok(None);
    };
    let count = read_u16(data, eocd + 10).unwrap_or(0) as usize;
    let cd_size = read_u32(data, eocd + 12).unwrap_or(0) as usize;
    let cd_offset = read_u32(data, eocd + 16).unwrap_or(0) as usize;
    // The zip64 markers: an EOCD holding 0xFFFF/0xFFFFFFFF is a zip64
    // file the reader does not support — say so instead of parsing
    // garbage offsets.
    if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        bail!("zip64 archives are not supported");
    }
    if cd_offset + cd_size > data.len() || (count > 0 && cd_size == 0) {
        bail!("the zip central directory is truncated");
    }
    let mut entries = Vec::with_capacity(count);
    let mut at = cd_offset;
    for _ in 0..count {
        if at + 46 > data.len() || &data[at..at + 4] != b"PK\x01\x02" {
            bail!("truncated zip central directory entry");
        }
        let method = read_u16(data, at + 10).context("zip method")?;
        let crc = read_u32(data, at + 16).context("zip crc")?;
        let csize = read_u32(data, at + 20).context("zip csize")? as u64;
        let usize_ = read_u32(data, at + 24).context("zip usize")? as u64;
        let name_len = read_u16(data, at + 28).context("zip name len")? as usize;
        let extra_len = read_u16(data, at + 30).context("zip extra len")? as usize;
        let comment_len = read_u16(data, at + 32).context("zip comment len")? as usize;
        let local_offset = read_u32(data, at + 42).context("zip local offset")? as u64;
        if at + 46 + name_len + extra_len + comment_len > data.len() {
            bail!("truncated zip central directory name");
        }
        let name =
            String::from_utf8_lossy(&data[at + 46..at + 46 + name_len]).into_owned();
        if csize == u32::MAX as u64 || usize_ == u32::MAX as u64 || local_offset == u32::MAX as u64
        {
            bail!("zip64 / data-descriptor entries are not supported");
        }
        // The data offset comes from the LOCAL header (its own name +
        // extra lengths can differ from the central copy's).
        let lo = local_offset as usize;
        if lo + 30 > data.len() || &data[lo..lo + 4] != b"PK\x03\x04" {
            bail!("the zip entry {name:?} has no local header at its offset");
        }
        let local_name_len = read_u16(data, lo + 26).context("local name len")? as usize;
        let local_extra_len = read_u16(data, lo + 28).context("local extra len")? as usize;
        if lo + 30 + local_name_len + local_extra_len > data.len() {
            bail!("truncated zip local header for {name:?}");
        }
        entries.push(ZipEntry {
            method,
            crc,
            compressed_size: csize,
            uncompressed_size: usize_,
            name,
            data_offset: (lo + 30 + local_name_len + local_extra_len) as u64,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    if entries.is_empty() {
        // A central directory that lists nothing: keep the old behavior
        // for empty archives and let the local scan judge the file.
        return Ok(None);
    }
    Ok(Some(entries))
}

/// The fallback: scan local file headers. Entries with sizes of
/// `0xFFFFFFFF` (zip64) are rejected, and streamed entries whose local
/// header says `compressed_size = 0` (data descriptor after the data)
/// cannot be read this way — see [`parse_zip_entries`].
fn parse_local_headers(data: &[u8]) -> Result<Vec<ZipEntry>> {
    let mut entries = Vec::new();
    let mut at = 0usize;
    while at + 4 <= data.len() {
        if &data[at..at + 4] != b"PK\x03\x04" {
            at += 1;
            continue;
        }
        if at + 30 > data.len() {
            bail!("truncated zip local header");
        }
        let method = read_u16(data, at + 8).context("zip method")?;
        let crc = read_u32(data, at + 14).context("zip crc")?;
        let csize = read_u32(data, at + 18).context("zip csize")? as u64;
        let usize_ = read_u32(data, at + 22).context("zip usize")? as u64;
        let name_len = read_u16(data, at + 26).context("zip name len")? as usize;
        let extra_len = read_u16(data, at + 28).context("zip extra len")? as usize;
        if at + 30 + name_len + extra_len > data.len() {
            bail!("truncated zip entry name");
        }
        let name = String::from_utf8_lossy(&data[at + 30..at + 30 + name_len]).into_owned();
        if csize == u32::MAX as u64 || usize_ == u32::MAX as u64 {
            bail!("zip64 / data-descriptor entries are not supported");
        }
        entries.push(ZipEntry {
            method,
            crc,
            compressed_size: csize,
            uncompressed_size: usize_,
            name,
            data_offset: (at + 30 + name_len + extra_len) as u64,
        });
        at = entries
            .last()
            .map(|e: &ZipEntry| (e.data_offset + e.compressed_size) as usize)
            .unwrap_or(at + 4);
    }
    Ok(entries)
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    // CRC-32 (IEEE) table-driven, matching the zip specification.
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// Extract a zip archive. Directory entries (trailing `/`) create folders;
/// file entries are inflated (method 8), stored (method 0) or bzip2/lzma
/// (rejected — provider archives never use them). Every entry is
/// crc32-verified and zip-slip checked.
pub(crate) fn extract_zip(archive: &Path, dir: &Path) -> Result<()> {
    extract_zip_excluding(archive, dir, &[])
}

/// [`extract_zip`] that also drops every entry whose name starts with one
/// of `exclude` — the natives jars' `extract.exclude: ["META-INF/"]`.
pub(crate) fn extract_zip_excluding(
    archive: &Path,
    dir: &Path,
    exclude: &[&str],
) -> Result<()> {
    let data = std::fs::read(archive).with_context(|| format!("reading {}", archive.display()))?;
    let entries = parse_zip_entries(&data)?;
    if entries.is_empty() {
        bail!("the zip archive has no entries");
    }
    for entry in entries {
        if entry.name.is_empty() {
            continue;
        }
        if exclude.iter().any(|prefix| entry.name.starts_with(prefix)) {
            continue;
        }
        let safe = safe_join(dir, &entry.name)?;
        if entry.name.ends_with('/') {
            std::fs::create_dir_all(&safe)?;
            continue;
        }
        if entry.method != 0 && entry.method != 8 {
            bail!("unsupported zip compression method {}", entry.method);
        }
        let start = entry.data_offset as usize;
        let end = start + entry.compressed_size as usize;
        if end > data.len() {
            bail!("truncated zip entry {}", entry.name);
        }
        let raw = &data[start..end];
        let bytes: Vec<u8> = match entry.method {
            0 => raw.to_vec(),
            _ => {
                let mut out = Vec::with_capacity(entry.uncompressed_size as usize);
                DeflateDecoder::new(raw).read_to_end(&mut out)?;
                out
            }
        };
        if bytes.len() as u64 != entry.uncompressed_size {
            bail!("zip entry {} has a wrong size", entry.name);
        }
        if crc32(&bytes) != entry.crc {
            bail!("zip entry {} failed the crc check", entry.name);
        }
        if let Some(parent) = safe.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&safe, &bytes)?;
    }
    Ok(())
}

/// Extract a `.tar.gz`.
fn extract_tar_gz(archive: &Path, dir: &Path) -> Result<()> {
    let gz = std::fs::File::open(archive)?;
    let mut tar = GzDecoder::new(gz);
    extract_tar_stream(&mut tar, dir)
}

/// Extract a plain `.tar`.
fn extract_tar(archive: &Path, dir: &Path) -> Result<()> {
    let mut f = std::fs::File::open(archive)?;
    extract_tar_stream(&mut f, dir)
}

/// Minimal ustar reader: typeflag '0'/'\0' files and '5' dirs, long names
/// via the `././@LongLink` GNU extension. Every path is zip-slip checked.
pub(crate) fn extract_tar_stream<R: Read>(reader: &mut R, dir: &Path) -> Result<()> {
    let mut header = [0u8; 512];
    let mut pending_long_name: Option<String> = None;
    loop {
        let mut filled = 0usize;
        while filled < 512 {
            let n = reader.read(&mut header[filled..])?;
            if n == 0 {
                if filled == 0 {
                    return Ok(()); // clean EOF
                }
                bail!("truncated tar header");
            }
            filled += n;
        }
        if header.iter().all(|&b| b == 0) {
            return Ok(()); // end-of-archive block
        }
        let name = read_tar_string(&header[0..100])?;
        let size = read_tar_octal(&header[124..136])?;
        let typeflag = header[156];
        let prefix = read_tar_string(&header[345..500]).unwrap_or_default();

        if typeflag == b'L' {
            // GNU long-name marker: this entry's payload is the real name
            // of the next header. Consume payload + padding.
            let mut buf = vec![0u8; size as usize];
            reader.read_exact(&mut buf)?;
            consume_tar_padding(reader, size)?;
            pending_long_name = Some(
                buf.iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| b as char)
                    .collect::<String>(),
            );
            continue;
        }

        let full = match &pending_long_name {
            Some(long) => long.clone(),
            None => {
                if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                }
            }
        };
        pending_long_name = None;

        match typeflag {
            b'0' | 0 => {
                let mut buf = vec![0u8; size as usize];
                reader.read_exact(&mut buf)?;
                let safe = safe_join(dir, &full)?;
                if let Some(parent) = safe.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&safe, &buf)?;
            }
            b'5' => {
                let safe = safe_join(dir, &full)?;
                std::fs::create_dir_all(&safe)?;
            }
            other => {
                // Symlinks (2), hardlinks (1), devices, fifos — skip the
                // payload where one exists; provider runtimes do not need
                // them extracted to be usable (bin/java is a real file).
                if !matches!(other, b'1' | b'2' | b'3' | b'4' | b'6' | b'7') {
                    bail!("unsupported tar entry type {other}");
                }
            }
        }
        consume_tar_padding(reader, size)?;
    }
}

/// Skip the zero padding after a tar payload (to the 512-byte boundary).
fn consume_tar_padding<R: Read>(reader: &mut R, size: u64) -> Result<()> {
    let pad = (512 - (size % 512)) % 512;
    if pad > 0 {
        let mut skip = vec![0u8; pad as usize];
        reader.read_exact(&mut skip)?;
    }
    Ok(())
}

fn read_tar_string(field: &[u8]) -> Result<String> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    Ok(String::from_utf8_lossy(&field[..end]).trim().to_string())
}

fn read_tar_octal(field: &[u8]) -> Result<u64> {
    let s = String::from_utf8_lossy(field);
    let s = s.trim().trim_matches('\0').trim();
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|e| anyhow!("bad tar size field {s:?}: {e}"))
}

/// Join `name` under `dir`, refusing absolute paths, `..` components and
/// Windows drive prefixes (the zip-slip guard).
pub(crate) fn safe_join(dir: &Path, name: &str) -> Result<PathBuf> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        bail!("archive entry {name:?} is absolute");
    }
    if name.contains(':') && name.as_bytes().get(1) == Some(&b':') {
        bail!("archive entry {name:?} has a drive prefix");
    }
    let mut out = dir.to_path_buf();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            bail!("archive entry {name:?} escapes the install folder");
        }
        out.push(part);
    }
    Ok(out)
}

/// When the archive wrapped everything in one folder
/// (`<root>/bin/java…`), move the root's children up so `bin/java` sits
/// directly in the install folder.
fn flatten_single_root(dir: &Path) -> Result<()> {
    let entries: Vec<_> = std::fs::read_dir(dir)?.flatten().collect();
    if entries.len() != 1 {
        return Ok(());
    }
    let only = &entries[0];
    if !only.file_type().map(|t| t.is_dir()).unwrap_or(false) {
        return Ok(());
    }
    // Only flatten when the single folder actually holds a runtime tree
    // (bin/ somewhere inside at depth ≤ 2) — otherwise it is structure we
    // must keep.
    let has_bin = only.path().join("bin").is_dir() || only.path().join("Contents").is_dir();
    if !has_bin {
        return Ok(());
    }
    for child in std::fs::read_dir(only.path())?.flatten() {
        let target = dir.join(child.file_name());
        std::fs::rename(child.path(), &target)
            .with_context(|| format!("flattening {}", child.path().display()))?;
    }
    std::fs::remove_dir(only.path())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "folamc-jm-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Hand-build a STREAMED zip the way Go's `archive/zip` (packwiz, the
    /// tool behind Modrinth's `.mrpack` files) writes them: every local
    /// header carries flag bit 3 with crc/sizes ZERO, the real numbers sit
    /// in a `PK\x07\x08` data descriptor AFTER the data, and the truth
    /// lives in the central directory. The pre-central-directory reader
    /// sliced an empty stream out of these and every entry failed with
    /// "incomplete deflate stream" — the "can't install modpacks" bug.
    fn build_streamed_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        for (name, content) in files {
            let mut encoder = flate2::write::DeflateEncoder::new(
                Vec::new(),
                flate2::Compression::default(),
            );
            encoder.write_all(content).expect("deflate");
            let deflated = encoder.finish().expect("finish");
            let crc = crc32(content);
            let local_offset = zip.len() as u32;

            // Local header: bit 3 set, sizes zero — the streaming layout.
            let mut local = [0u8; 30];
            local[0..4].copy_from_slice(b"PK\x03\x04");
            local[4..6].copy_from_slice(&20u16.to_le_bytes()); // version
            local[6..8].copy_from_slice(&0x0008u16.to_le_bytes()); // flag bit 3
            local[8..10].copy_from_slice(&8u16.to_le_bytes()); // deflate
            local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&local);
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(&deflated);
            // The data descriptor carries the real numbers.
            let mut descriptor = Vec::new();
            descriptor.extend_from_slice(b"PK\x07\x08");
            descriptor.extend_from_slice(&crc.to_le_bytes());
            descriptor.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
            descriptor.extend_from_slice(&(content.len() as u32).to_le_bytes());
            zip.extend_from_slice(&descriptor);

            // The central record: the truth about this entry.
            let mut record = [0u8; 46];
            record[0..4].copy_from_slice(b"PK\x01\x02");
            record[4..6].copy_from_slice(&20u16.to_le_bytes()); // version made by
            record[6..8].copy_from_slice(&20u16.to_le_bytes()); // version needed
            record[10..12].copy_from_slice(&8u16.to_le_bytes()); // deflate
            record[16..20].copy_from_slice(&crc.to_le_bytes());
            record[20..24].copy_from_slice(&(deflated.len() as u32).to_le_bytes());
            record[24..28].copy_from_slice(&(content.len() as u32).to_le_bytes());
            record[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            record[42..46].copy_from_slice(&local_offset.to_le_bytes());
            central.extend_from_slice(&record);
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = zip.len() as u32;
        let cd_size = central.len() as u32;
        zip.extend_from_slice(&central);
        // EOCD.
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(b"PK\x05\x06");
        eocd[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
        eocd[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
        eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
        eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&eocd);
        zip
    }

    #[test]
    fn streamed_zips_with_data_descriptors_install() {
        let files: Vec<(&str, &[u8])> = vec![
            (
                "modrinth.index.json",
                br#"{"formatVersion":1,"game":"minecraft","files":[]}"#,
            ),
            ("overrides/config/pack.toml", b"author = \"xREJENx\"\n"),
            ("overrides/minecraft/options.txt", b"gui_scale:2\n"),
        ];
        let archive = build_streamed_zip(&files);

        // Parse: all three entries resolve with their REAL sizes.
        let entries = parse_zip_entries(&archive).expect("parse");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "modrinth.index.json");
        assert_eq!(entries[1].name, "overrides/config/pack.toml");
        assert_eq!(
            entries[0].uncompressed_size,
            br#"{"formatVersion":1,"game":"minecraft","files":[]}"#.len() as u64
        );

        // Extract: every file lands with its exact content — the old
        // reader died on the first entry with "incomplete deflate stream".
        let dir = temp_dir("streamed");
        let archive_path = dir.join("pack.mrpack");
        std::fs::write(&archive_path, &archive).expect("write archive");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("out");
        extract_zip(&archive_path, &out).expect("extract");
        assert_eq!(
            std::fs::read_to_string(out.join("modrinth.index.json")).expect("read"),
            String::from_utf8_lossy(files[0].1)
        );
        assert_eq!(
            std::fs::read_to_string(out.join("overrides/config/pack.toml")).expect("read"),
            String::from_utf8_lossy(files[1].1)
        );
        assert_eq!(
            std::fs::read_to_string(out.join("overrides/minecraft/options.txt")).expect("read"),
            String::from_utf8_lossy(files[2].1)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_local_header_zips_still_parse() {
        // The old-style archive (local headers with real sizes, like the
        // bundled .zip/.fmczip packs FolaMC itself writes): the fallback
        // path and the central path both read it identically.
        let mut zip: Vec<u8> = Vec::new();
        let content = b"bundled jar bytes";
        let crc = crc32(content);
        let mut local = [0u8; 30];
        local[0..4].copy_from_slice(b"PK\x03\x04");
        local[8..10].copy_from_slice(&0u16.to_le_bytes()); // stored
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(content.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(content.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(9u16).to_le_bytes()); // "pack.toml"
        zip.extend_from_slice(&local);
        zip.extend_from_slice(b"pack.toml");
        zip.extend_from_slice(content);
        let cd_offset = zip.len() as u32;
        let cd_size = 46 + 9;
        let mut record = [0u8; 46];
        record[0..4].copy_from_slice(b"PK\x01\x02");
        record[10..12].copy_from_slice(&0u16.to_le_bytes()); // stored
        record[16..20].copy_from_slice(&crc.to_le_bytes());
        record[20..24].copy_from_slice(&(content.len() as u32).to_le_bytes());
        record[24..28].copy_from_slice(&(content.len() as u32).to_le_bytes());
        record[28..30].copy_from_slice(&9u16.to_le_bytes());
        record[42..46].copy_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&record);
        zip.extend_from_slice(b"pack.toml");
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(b"PK\x05\x06");
        eocd[8..10].copy_from_slice(&1u16.to_le_bytes());
        eocd[10..12].copy_from_slice(&1u16.to_le_bytes());
        eocd[12..16].copy_from_slice(&(cd_size as u32).to_le_bytes());
        eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&eocd);

        let entries = parse_zip_entries(&zip).expect("parse");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "pack.toml");
        assert_eq!(entries[0].compressed_size, content.len() as u64);
        // The local-header fallback agrees on the very same bytes.
        let fallback = parse_local_headers(&zip).expect("fallback");
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].name, entries[0].name);
        assert_eq!(fallback[0].data_offset, entries[0].data_offset);
    }

    #[test]
    fn corrupt_central_directory_fails_loudly() {
        // A central directory that promises entries it does not carry
        // must error, never silently extract a half-empty pack.
        let files: Vec<(&str, &[u8])> = vec![("a.txt", b"a".as_slice())];
        let mut zip = build_streamed_zip(&files);
        // Claim 5 entries in the EOCD while the directory holds 1.
        let eocd = zip.len() - 22;
        zip[eocd + 8] = 5;
        zip[eocd + 10] = 5;
        assert!(parse_zip_entries(&zip).is_err());
    }

    #[test]
    fn java_major_parses_new_and_old_schemes() {
        assert_eq!(java_major("17.0.9"), Some(17));
        assert_eq!(java_major("21.0.1"), Some(21));
        assert_eq!(java_major("1.8.0_402"), Some(8));
        assert_eq!(java_major("25"), Some(25));
        assert_eq!(java_major("garbage"), None);
    }

    fn sources_with(provider: &str, versions: &[&str]) -> JavaSources {
        let offers = versions
            .iter()
            .map(|version| {
                let entry = JavaSourceEntry {
                    download_link: String::new(),
                    version: version.to_string(),
                    size: 0,
                };
                (version.to_string(), entry)
            })
            .collect();
        let mut sources = JavaSources::default();
        sources.java.source.insert(provider.to_string(), offers);
        sources
    }

    #[test]
    fn preferred_offer_never_falls_back_to_an_older_java() {
        let sources = sources_with("mojang", &["16.0.1", "17.0.8", "21.0.7", "25.0.5", "8.0.202"]);
        let pick = |wanted| preferred_offer(&sources, "mojang", wanted).map(|(key, _)| key.as_str());
        assert_eq!(pick(Some(25)), Some("25.0.5"));
        assert_eq!(pick(Some(8)), Some("8.0.202"));
        assert_eq!(pick(Some(18)), Some("21.0.7"), "closest newer");
        assert_eq!(pick(Some(26)), Some("25.0.5"), "newest when nothing is new enough");
        assert_eq!(pick(None), Some("25.0.5"));
        assert_eq!(preferred_offer(&sources, "azul", Some(25)), None);
    }

    #[test]
    fn offered_majors_include_every_catalog_version() {
        let sources = sources_with("azul", &["8.0.492", "24.0.2", "26.0.2", "27.0.1"]);
        assert_eq!(offered_majors(Some(&sources)), [8, 11, 17, 21, 24, 25, 26, 27]);
        assert_eq!(offered_majors(None), CORE_JAVA_MAJORS);
    }

    /// `cargo test -p launcher-core -- --ignored live_catalogs`.
    #[test]
    #[ignore = "queries the Java providers"]
    fn live_catalogs_offer_java_25_and_26() {
        let client = crate::java::catalog::http_client().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut sources = JavaSources::default();
        for provider in PROVIDERS {
            let offers = rt.block_on(provider_all_offers(client.clone(), provider)).unwrap();
            sources.java.source.insert(provider.to_string(), offers);
        }
        let wanted = crate::java::catalog::java_major_for_version("26.4");
        for provider in PROVIDERS {
            let (_, entry) = preferred_offer(&sources, provider, wanted).unwrap();
            assert_eq!(java_major(&entry.version), Some(25), "{provider}");
        }
        assert!(offered_majors(Some(&sources)).contains(&26));
    }

    #[test]
    fn banner_major_parses_common_java_banners() {
        assert_eq!(
            java_major_from_banner("openjdk version \"17.0.21\" 2025-10-21"),
            Some(17)
        );
        assert_eq!(
            java_major_from_banner("java version \"1.8.0_402\"\nJava(TM) SE Runtime"),
            Some(8)
        );
        assert_eq!(
            java_major_from_banner("openjdk version \"21\" 2023-09-19 LTS"),
            Some(21)
        );
        assert_eq!(java_major_from_banner("no quoted version"), None);
    }

    #[test]
    fn downloaded_json_round_trips() {
        let dir = temp_dir("json");
        let path = dir.join("downloaded.json");
        let mut map = JavaMap::new();
        map.insert(
            "azul".into(),
            BTreeMap::from([(
                "17.0.9".into(),
                JavaEntry {
                    location: "java/azul-x".into(),
                    version: "17.0.9".into(),
                    size: 305,
                },
            )]),
        );
        let value = DownloadedJavas {
            java: DownloadedJavaRoot { installed: map },
        };
        write_json(&path, &value).expect("write");
        let parsed: DownloadedJavas =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed, value);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_size_mib_measures_trees() {
        let dir = temp_dir("size");
        let sub = dir.join("a").join("b");
        std::fs::create_dir_all(&sub).expect("sub");
        std::fs::write(sub.join("f.bin"), vec![0u8; 3 * 1024 * 1024]).expect("f");
        assert_eq!(dir_size_mib(&dir), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_java_exe_walks_the_tree() {
        let dir = temp_dir("exe");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let exe = bin.join(if cfg!(windows) { "java.exe" } else { "java" });
        std::fs::write(&exe, b"MZ").expect("exe");
        assert_eq!(find_java_exe(&dir), Some(exe));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_join_rejects_slips() {
        let dir = Path::new("/tmp/x");
        assert!(safe_join(dir, "../escape").is_err());
        assert!(safe_join(dir, "/absolute").is_err());
        assert!(safe_join(dir, "a/../../b").is_err());
        assert_eq!(
            safe_join(dir, "bin/java").expect("ok"),
            Path::new("/tmp/x/bin/java")
        );
    }

    #[test]
    fn zip_round_trip_extract() {
        // Build a tiny stored-method zip by hand: local header + data +
        // central directory is unnecessary for our reader — it only walks
        // local headers.
        let dir = temp_dir("zip");
        let archive = dir.join("jre.zip");
        let content = b"java fake binary";
        let crc = crc32(content);
        let name = b"jdk-17/bin/java";

        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(b"PK\x03\x04");
        data.extend_from_slice(&20u16.to_le_bytes()); // version needed
        data.extend_from_slice(&0u16.to_le_bytes()); // flags
        data.extend_from_slice(&0u16.to_le_bytes()); // method = stored
        data.extend_from_slice(&0u16.to_le_bytes()); // mod time
        data.extend_from_slice(&0u16.to_le_bytes()); // mod date
        data.extend_from_slice(&crc.to_le_bytes());
        data.extend_from_slice(&(content.len() as u32).to_le_bytes()); // csize
        data.extend_from_slice(&(content.len() as u32).to_le_bytes()); // usize
        data.extend_from_slice(&(name.len() as u16).to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes()); // extra len
        data.extend_from_slice(name);
        data.extend_from_slice(content);

        std::fs::write(&archive, &data).expect("zip");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("out");
        extract_zip(&archive, &out).expect("extract");
        let exe = out.join("jdk-17").join("bin").join("java");
        assert_eq!(std::fs::read(&exe).expect("read"), content);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_corrupt_crc_is_rejected() {
        let dir = temp_dir("zipbad");
        let archive = dir.join("jre.zip");
        let content = b"java fake binary";
        let name = b"bin/java";
        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(b"PK\x03\x04");
        data.extend_from_slice(&20u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes()); // mod time
        data.extend_from_slice(&0u16.to_le_bytes()); // mod date
        data.extend_from_slice(&(crc32(content) ^ 1).to_le_bytes()); // wrong crc
        data.extend_from_slice(&(content.len() as u32).to_le_bytes());
        data.extend_from_slice(&(content.len() as u32).to_le_bytes());
        data.extend_from_slice(&(name.len() as u16).to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(name);
        data.extend_from_slice(content);
        std::fs::write(&archive, &data).expect("zip");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("out");
        assert!(extract_zip(&archive, &out).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tar_gz_round_trip_extract() {
        use std::io::Write;
        let dir = temp_dir("targz");
        let archive = dir.join("jre.tar.gz");

        // Build a minimal ustar stream in memory: one dir + one file.
        let mut tar_bytes: Vec<u8> = Vec::new();
        let push_header = |name: &str, size: u64, typeflag: u8, buf: &mut Vec<u8>| {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[156] = typeflag;
            let oct = format!("{:011o}", size);
            h[124..124 + oct.len()].copy_from_slice(oct.as_bytes());
            // ustar magic
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            // checksum: spaces while computing
            for b in &mut h[148..156] {
                *b = b' ';
            }
            let sum: u32 = h.iter().map(|&b| b as u32).sum();
            let chk = format!("{:06o}\0 ", sum);
            h[148..156].copy_from_slice(chk.as_bytes());
            buf.extend_from_slice(&h);
        };
        push_header("jdk-17", 0, b'5', &mut tar_bytes);
        let payload = b"#!/bin/sh\nexec true\n";
        push_header(
            "jdk-17/bin/java",
            payload.len() as u64,
            b'0',
            &mut tar_bytes,
        );
        tar_bytes.extend_from_slice(payload);
        let pad = (512 - (payload.len() % 512)) % 512;
        tar_bytes.extend(std::iter::repeat(0u8).take(pad));
        tar_bytes.extend(std::iter::repeat(0u8).take(1024)); // end blocks

        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).expect("create"),
            flate2::Compression::default(),
        );
        gz.write_all(&tar_bytes).expect("gz");
        gz.finish().expect("gz finish");

        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("out");
        extract_tar_gz(&archive, &out).expect("extract");
        let exe = out.join("jdk-17").join("bin").join("java");
        assert_eq!(std::fs::read(&exe).expect("read"), payload.to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tar_slip_entry_is_rejected() {
        use std::io::Write;
        let dir = temp_dir("tarslip");
        let archive = dir.join("evil.tar.gz");
        let mut tar_bytes: Vec<u8> = Vec::new();
        let mut h = [0u8; 512];
        let name = "../../evil.sh";
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[156] = b'0';
        let oct = format!("{:011o}", 3u64);
        h[124..124 + oct.len()].copy_from_slice(oct.as_bytes());
        for b in &mut h[148..156] {
            *b = b' ';
        }
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        let chk = format!("{:06o}\0 ", sum);
        h[148..156].copy_from_slice(chk.as_bytes());
        tar_bytes.extend_from_slice(&h);
        tar_bytes.extend_from_slice(b"abc");
        tar_bytes.extend(std::iter::repeat(0u8).take(509));
        tar_bytes.extend(std::iter::repeat(0u8).take(1024));

        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).expect("create"),
            flate2::Compression::default(),
        );
        gz.write_all(&tar_bytes).expect("gz");
        gz.finish().expect("gz finish");

        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("out");
        assert!(extract_tar_gz(&archive, &out).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------------------
// Provider catalogs + UI-facing install helpers
// ---------------------------------------------------------------------------

/// PrismLauncher's mirror of the official Minecraft Java runtime metadata
/// (the old fixed Mojang `java-runtime/all.json` endpoint is retired). Each
/// major lives at `.../java{N}.json` and points at Mojang's own runtime
/// manifest/archive URLs.
const PRISM_JAVA_INDEX: &str = "https://meta.prismlauncher.org/v1/net.minecraft.java/";

/// The `runtimeOS` key used by the Prism Java runtime metadata for this host.
fn prism_runtime_os() -> &'static str {
    if cfg!(target_os = "windows") {
        if cfg!(target_arch = "aarch64") {
            "windows-arm64"
        } else {
            "windows-x64"
        }
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "mac-os-arm64"
        } else {
            "mac-os-x64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-x64"
    }
}

/// Azul's Zulu metadata API (latest GA per filter). `java_version` is a
/// major like `17` or the literal `latest`.
fn azul_api(os: &str, arch: &str, java_version: &str) -> String {
    format!(
        "https://api.azul.com/metadata/v1/zulu/packages/?java_version={java_version}&os={os}&arch={arch}&archive_type={ext}&java_package_type=jre&latest=true&availability_type=ca",
        ext = if os == "windows" { "zip" } else { "tar.gz" }
    )
}
/// Azul's Zulu metadata API for every latest GA package on this platform.
fn azul_all_api(os: &str, arch: &str) -> String {
    format!(
        "https://api.azul.com/metadata/v1/zulu/packages/?os={os}&arch={arch}&archive_type={ext}&java_package_type=jre&availability_type=ca&latest=true&page_size=200",
        ext = if os == "windows" { "zip" } else { "tar.gz" }
    )
}

/// Adoptium's latest-assets API (JRE archives keep the download small).
fn adoptium_api(os: &str, arch: &str, major: u32) -> String {
    format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?os={os}&architecture={arch}&image_type=jre&vendor=eclipse"
    )
}

/// The (os, arch) segment used by Azul / Adoptium for this host.
fn platform_pair() -> (&'static str, &'static str) {
    if cfg!(target_os = "windows") {
        ("windows", "x64")
    } else if cfg!(target_os = "macos") {
        (
            "macos",
            if cfg!(target_arch = "aarch64") {
                "aarch64"
            } else {
                "x64"
            },
        )
    } else {
        (
            "linux",
            if cfg!(target_arch = "aarch64") {
                "aarch64"
            } else {
                "x64"
            },
        )
    }
}

/// Build a clean `major.minor.security[.patch]` version string for a Prism
/// runtime entry, falling back to its display name.
fn prism_version_string(version: Option<&Value>) -> String {
    let Some(v) = version else {
        return "unknown".to_string();
    };
    let major = v.get("major").and_then(|x| x.as_u64()).unwrap_or(0);
    let minor = v.get("minor").and_then(|x| x.as_u64()).unwrap_or(0);
    if let Some(security) = v.get("security").and_then(|x| x.as_u64()) {
        let base = format!("{major}.{minor}.{security}");
        if let Some(patch) = v.get("patch").and_then(|x| x.as_u64()) {
            if patch > 0 {
                return format!("{base}.{patch}");
            }
        }
        return base;
    }
    if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
        if !name.is_empty() {
            return name.to_string();
        }
    }
    format!("{major}")
}

/// One Azul Zulu JRE offer for `java_version` (a major or `latest`).
async fn azul_offer(client: &reqwest::Client, java_version: &str) -> Result<JavaSourceEntry> {
    let (os, arch) = platform_pair();
    let url = azul_api(os, arch, java_version);
    let value: Value = client
        .get(&url)
        .send()
        .await
        .map_err(|e| anyhow!("azul metadata: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("azul metadata: {e}"))?
        .json()
        .await
        .map_err(|e| anyhow!("azul metadata: {e}"))?;
    let pkgs = value
        .as_array()
        .ok_or_else(|| anyhow!("azul metadata is not a list"))?;
    // The API returns JavaFX-bundled builds before plain JREs; prefer the
    // plain `...-ca-jre...` archive, still falling back to any entry.
    let pkg = pkgs
        .iter()
        .find(|p| {
            p.get("download_url")
                .and_then(|u| u.as_str())
                .map(|u| !u.contains("-fx-"))
                .unwrap_or(false)
        })
        .or_else(|| pkgs.first())
        .ok_or_else(|| anyhow!("no Azul Zulu Java {java_version} for {os}/{arch}"))?;
    let link = pkg
        .get("download_url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| anyhow!("the Azul package has no download_url"))?;
    let version = pkg
        .get("java_version")
        .and_then(|v| v.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| {
                    p.as_u64()
                        .map(|n| n.to_string())
                        .or_else(|| p.as_str().map(|s| s.to_string()))
                })
                .collect::<Vec<_>>()
                .join(".")
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| java_version.to_string());
    Ok(JavaSourceEntry {
        download_link: link.to_string(),
        version,
        size: 0,
    })
}

/// The download link one provider offers right now for `major` on this
/// platform, plus the version string the archive/manifest carries.
async fn provider_offer(
    client: reqwest::Client,
    provider: &'static str,
    major: u32,
) -> Result<JavaSourceEntry> {
    match provider {
        "mojang" => {
            let url = format!("{PRISM_JAVA_INDEX}java{major}.json");
            let value: Value = client
                .get(&url)
                .send()
                .await
                .map_err(|e| anyhow!("mojang runtime metadata: {e}"))?
                .error_for_status()
                .map_err(|e| anyhow!("mojang runtime metadata: {e}"))?
                .json()
                .await
                .map_err(|e| anyhow!("mojang runtime metadata: {e}"))?;
            let runtime_os = prism_runtime_os();
            let runtimes = value
                .get("runtimes")
                .and_then(|r| r.as_array())
                .ok_or_else(|| anyhow!("mojang runtime metadata has no runtimes list"))?;
            let matches_major = |rt: &&Value| {
                rt.get("version")
                    .and_then(|v| v.get("major"))
                    .and_then(|m| m.as_u64())
                    .map(|m| m as u32)
                    .unwrap_or(major)
                    == major
            };
            let rt = runtimes
                .iter()
                .find(|rt| {
                    rt.get("runtimeOS").and_then(|s| s.as_str()) == Some(runtime_os)
                        && matches_major(rt)
                })
                .or_else(|| {
                    runtimes
                        .iter()
                        .find(|rt| rt.get("runtimeOS").and_then(|s| s.as_str()) == Some(runtime_os))
                })
                .ok_or_else(|| {
                    anyhow!("the Mojang runtime metadata has no Java {major} for {runtime_os}")
                })?;
            let link = rt
                .get("url")
                .and_then(|u| u.as_str())
                .filter(|u| !u.is_empty())
                .ok_or_else(|| anyhow!("the Mojang Java {major} runtime has no url"))?;
            Ok(JavaSourceEntry {
                download_link: link.to_string(),
                version: prism_version_string(rt.get("version")),
                size: 0,
            })
        }
        "azul" => azul_offer(&client, &major.to_string()).await,
        "adoptium" => {
            let (os, arch) = platform_pair();
            let url = adoptium_api(os, arch, major);
            let value: Value = client
                .get(&url)
                .send()
                .await
                .map_err(|e| anyhow!("adoptium api: {e}"))?
                .error_for_status()
                .map_err(|e| anyhow!("adoptium api: {e}"))?
                .json()
                .await
                .map_err(|e| anyhow!("adoptium api: {e}"))?;
            let assets = value
                .as_array()
                .ok_or_else(|| anyhow!("adoptium api is not a list"))?;
            let asset = assets
                .first()
                .ok_or_else(|| anyhow!("no Adoptium Temurin Java {major} for {os}/{arch}"))?;
            let bin = asset
                .pointer("/binary/package/link")
                .and_then(|l| l.as_str())
                .ok_or_else(|| anyhow!("the Adoptium asset has no package link"))?;
            let raw_version = asset
                .pointer("/version/semver")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            // Adoptium's semver carries a vendor build suffix (`17.0.21+100000002`);
            // keep the Java version itself for the display/install key.
            let version = raw_version
                .split('+')
                .next()
                .unwrap_or(raw_version)
                .to_string();
            let size_bytes = asset
                .pointer("/binary/package/size")
                .and_then(|s| s.as_u64())
                .unwrap_or(0);
            Ok(JavaSourceEntry {
                download_link: bin.to_string(),
                version,
                size: size_bytes / (1024 * 1024),
            })
        }
        other => bail!("unknown Java provider {other}"),
    }
}

/// All Java majors listed by Prism's Mojang runtime index, plus the required
/// core majors that Mojang actually publishes.
async fn mojang_all_offers(client: reqwest::Client) -> Result<BTreeMap<String, JavaSourceEntry>> {
    let value: Value = client
        .get(PRISM_JAVA_INDEX)
        .send()
        .await
        .map_err(|e| anyhow!("mojang runtime index: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("mojang runtime index: {e}"))?
        .json()
        .await
        .map_err(|e| anyhow!("mojang runtime index: {e}"))?;
    let mut majors: Vec<u32> = value
        .get("versions")
        .and_then(|v| v.as_array())
        .map(|versions| {
            versions
                .iter()
                .filter_map(|v| {
                    let name = v
                        .as_str()
                        .or_else(|| v.get("version").and_then(|x| x.as_str()))?;
                    name.strip_prefix("java")?.parse::<u32>().ok()
                })
                .collect()
        })
        .unwrap_or_default();
    for major in CORE_JAVA_MAJORS {
        if provider_requires_core_major("mojang", major) && !majors.contains(&major) {
            majors.push(major);
        }
    }
    majors.sort_unstable();
    majors.dedup();

    let mut handles = Vec::new();
    for major in majors {
        let client = client.clone();
        handles.push(tokio::spawn(async move {
            provider_offer(client, "mojang", major).await
        }));
    }
    let mut out = BTreeMap::new();
    for handle in handles {
        if let Ok(Ok(entry)) = handle.await {
            out.entry(entry.version.clone()).or_insert(entry);
        }
    }
    if out.is_empty() {
        bail!("no Mojang Java runtime offers could be fetched");
    }
    Ok(out)
}

/// Every Temurin feature release Adoptium currently publishes for this host,
/// plus any required core major missing from the release list.
async fn adoptium_all_offers(client: reqwest::Client) -> Result<BTreeMap<String, JavaSourceEntry>> {
    let value: Value = client
        .get("https://api.adoptium.net/v3/info/available_releases")
        .send()
        .await
        .map_err(|e| anyhow!("adoptium releases: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("adoptium releases: {e}"))?
        .json()
        .await
        .map_err(|e| anyhow!("adoptium releases: {e}"))?;
    let mut majors: Vec<u32> = value
        .get("available_releases")
        .and_then(|v| v.as_array())
        .map(|releases| {
            releases
                .iter()
                .filter_map(|r| r.as_u64().map(|m| m as u32))
                .collect()
        })
        .unwrap_or_default();
    for major in CORE_JAVA_MAJORS {
        if !majors.contains(&major) {
            majors.push(major);
        }
    }
    majors.sort_unstable();
    majors.dedup();

    let mut handles = Vec::new();
    for major in majors {
        let client = client.clone();
        handles.push(tokio::spawn(async move {
            provider_offer(client, "adoptium", major).await
        }));
    }
    let mut out = BTreeMap::new();
    for handle in handles {
        if let Ok(Ok(entry)) = handle.await {
            out.entry(entry.version.clone()).or_insert(entry);
        }
    }
    if out.is_empty() {
        bail!("no Adoptium Java offers could be fetched");
    }
    Ok(out)
}

fn azul_entry_from_package(pkg: &Value, fallback: &str) -> Option<JavaSourceEntry> {
    let link = pkg.get("download_url").and_then(|u| u.as_str())?;
    let version = pkg
        .get("java_version")
        .and_then(|v| v.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| {
                    p.as_u64()
                        .map(|n| n.to_string())
                        .or_else(|| p.as_str().map(|s| s.to_string()))
                })
                .collect::<Vec<_>>()
                .join(".")
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_string());
    Some(JavaSourceEntry {
        download_link: link.to_string(),
        version,
        size: 0,
    })
}

/// Every Zulu release currently published for this host (one latest GA JRE
/// build per Java major, preferring plain builds over JavaFX bundles).
async fn azul_all_offers(client: reqwest::Client) -> Result<BTreeMap<String, JavaSourceEntry>> {
    let (os, arch) = platform_pair();
    let url = azul_all_api(os, arch);
    let value: Value = client
        .get(&url)
        .send()
        .await
        .map_err(|e| anyhow!("azul metadata: {e}"))?
        .error_for_status()
        .map_err(|e| anyhow!("azul metadata: {e}"))?
        .json()
        .await
        .map_err(|e| anyhow!("azul metadata: {e}"))?;
    let pkgs = value
        .as_array()
        .ok_or_else(|| anyhow!("azul metadata is not a list"))?;

    let mut grouped: BTreeMap<u32, Vec<&Value>> = BTreeMap::new();
    for pkg in pkgs {
        let Some(parts) = pkg.get("java_version").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(major) = parts.first().and_then(|p| {
            p.as_u64()
                .map(|n| n as u32)
                .or_else(|| p.as_str().and_then(|s| s.parse::<u32>().ok()))
        }) else {
            continue;
        };
        grouped.entry(major).or_default().push(pkg);
    }

    let mut out = BTreeMap::new();
    for (major, group) in grouped {
        let picked = group
            .iter()
            .find(|p| {
                p.get("download_url")
                    .and_then(|u| u.as_str())
                    .map(|u| !u.contains("-fx-"))
                    .unwrap_or(false)
            })
            .or_else(|| group.first())
            .copied();
        let Some(pkg) = picked else { continue };
        if let Some(entry) = azul_entry_from_package(pkg, &major.to_string()) {
            out.entry(entry.version.clone()).or_insert(entry);
        }
    }
    if out.is_empty() {
        bail!("no Azul Java offers could be fetched");
    }
    Ok(out)
}

async fn provider_all_offers(
    client: reqwest::Client,
    provider: &'static str,
) -> Result<BTreeMap<String, JavaSourceEntry>> {
    match provider {
        "mojang" => mojang_all_offers(client).await,
        "adoptium" => adoptium_all_offers(client).await,
        "azul" => azul_all_offers(client).await,
        other => bail!("unknown Java provider {other}"),
    }
}

/// Refresh `javasource.json`: fetch every Java version currently offered by
/// Mojang, Azul and Adoptium on this platform. Blocking — call from a
/// background executor.
pub fn refresh_sources_blocking() -> Result<JavaSources> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("building tokio runtime")?;
    rt.block_on(refresh_sources())
}

/// The async form of [`refresh_sources_blocking`].
pub async fn refresh_sources() -> Result<JavaSources> {
    let client = crate::java::catalog::http_client().map_err(|e| anyhow!(e))?;
    let mut handles = Vec::new();
    for provider in PROVIDERS {
        let client = client.clone();
        handles.push((
            provider,
            tokio::spawn(async move { provider_all_offers(client, provider).await }),
        ));
    }
    let mut out = JavaSources::default();
    let mut all_ok = true;
    for (provider, handle) in handles {
        match handle.await {
            Ok(Ok(map)) if !map.is_empty() => {
                out.java.source.insert(provider.to_string(), map);
            }
            _ => {
                all_ok = false;
            }
        }
    }
    if out.java.source.is_empty() {
        bail!("no Java provider offers could be fetched");
    }
    out.java.full_catalog = all_ok;
    save_sources(&out)?;
    Ok(out)
}

/// The UI-facing install: download + extract one provider's Java,
/// reporting `(bytes_done, bytes_total)` through `on_progress`, and
/// register it in `downloaded.json`. Blocking — background executor.
pub fn install_with_progress(
    provider: &str,
    version: &str,
    download_link: &str,
    on_progress: impl Fn(u64, u64) + Send + Sync + 'static,
) -> Result<JavaEntry> {
    install(provider, version, download_link, Some(&on_progress))
}
