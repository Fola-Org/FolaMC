//! Reading `.hmod` files and naming the build made from them.

use crate::java::javamanager::parse_zip_entries;
use crate::java::modpack::read_zip_entry;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "horizon-mod.toml";

/// A native mod file as it stood when it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeMod {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: String,
    native: Option<toml::Table>,
}

/// The native mods among `files` (`.hmod`), sorted by id. Mods without native
/// code need no build and are skipped.
pub fn read_native_mods<P: AsRef<Path>>(files: &[P]) -> Result<Vec<NativeMod>> {
    let mut mods = Vec::new();
    for file in files {
        let path = file.as_ref();
        mods.extend(read(path).with_context(|| format!("Could not read the mod {}", path.display()))?);
    }
    mods.sort_by(|a, b| a.id.cmp(&b.id));
    if let Some(twice) = mods.windows(2).find(|pair| pair[0].id == pair[1].id) {
        bail!("The mod {} is there twice", twice[0].id);
    }
    Ok(mods)
}

fn read(path: &Path) -> Result<Option<NativeMod>> {
    let data = std::fs::read(path)?;
    let entries = parse_zip_entries(&data)?;
    let entry = entries
        .iter()
        .find(|entry| entry.name == MANIFEST)
        .with_context(|| format!("it has no {MANIFEST}"))?;
    let text = String::from_utf8(read_zip_entry(&data, entry)?)?;
    let manifest: Manifest = toml::from_str(&text).with_context(|| format!("its {MANIFEST} is damaged"))?;
    ensure!(is_mod_id(&manifest.id), "{:?} is not a mod id", manifest.id);
    Ok(manifest.native.map(|_| NativeMod {
        id: manifest.id,
        version: manifest.version,
        path: path.to_owned(),
        sha256: sha256(&data),
    }))
}

fn is_mod_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(super) fn sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Whether `name` can be a folder name and an argument as it is.
pub(super) fn is_plain_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !name.ends_with('.')
        && name.len() <= 100
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// `<engine version>-<16 hex digits>` over the engine version and each mod's
/// id, version and file, whatever their order.
pub fn build_name(engine_version: &str, mods: &[NativeMod]) -> String {
    let mut sorted: Vec<_> = mods.iter().map(|m| [&m.id, &m.version, &m.sha256]).collect();
    sorted.sort();
    let mut hash = Sha256::new();
    for part in std::iter::once(engine_version).chain(sorted.iter().flatten().map(|s| s.as_str())) {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let key: String = hash.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
    let engine: String = engine_version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .take(60)
        .collect();
    format!("{engine}-{key}")
}
