//! Names and paths that are safe on every system the launcher runs on.

use anyhow::{ensure, Result};
use std::collections::HashSet;
use std::path::PathBuf;

const MAX_SEGMENT_BYTES: usize = 200;
const MAX_DEPTH: usize = 32;

/// `[a-z0-9_]{1,64}`, and no Windows device name.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !is_device_name(id)
}

/// One plain ASCII file name, as the index allows them.
pub(crate) fn is_plain_file(name: &str) -> bool {
    name.len() <= 128
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
        && is_segment(name)
}

/// One path part that means the same thing on every system.
pub(crate) fn is_segment(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= MAX_SEGMENT_BYTES
        && !part
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !part.ends_with(['.', ' '])
        && !part.starts_with(' ')
        && !is_device_name(part)
}

/// Windows opens a device for these names, whatever the extension.
pub(crate) fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_lowercase();
    if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") {
        return true;
    }
    ["com", "lpt"].iter().any(|port| {
        stem.strip_prefix(port).is_some_and(|n| {
            matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        })
    })
}

/// A `/`-separated relative path as a [`PathBuf`], refused when any part
/// could leave the folder it is joined to.
pub(crate) fn relative_path(path: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = path.split('/').collect();
    ensure!(
        parts.len() <= MAX_DEPTH && parts.iter().all(|part| is_segment(part)),
        "{path:?} is not a safe file path"
    );
    Ok(parts.iter().collect())
}

/// Refuses paths that would be the same file on a system that ignores case.
pub(crate) fn ensure_distinct<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for path in paths {
        ensure!(seen.insert(path.to_lowercase()), "{path:?} is listed twice");
    }
    Ok(())
}

pub(crate) fn is_sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        for bad in [
            "", "/etc/passwd", "../x", "a/../../x", "a//b", "./a", "C:/x", "a/C:/x", "C:x",
            "a\\..\\b", "\\\\server\\share", "a/b.", "a/b ", "con", "a/NUL.txt", "a/com1.hmod",
            "a/x:stream", "a\u{0}b",
        ] {
            assert!(relative_path(bad).is_err(), "{bad:?}");
        }
        let good = relative_path("horizon-mods/.horizon-mod-data/hud/é 1.txt").unwrap();
        assert_eq!(good.components().count(), 4);
    }

    #[test]
    fn device_names_are_not_ids() {
        assert!(is_id("coords_hud"));
        for bad in ["", "Con", "con", "lpt9", "a-b", "a/b", &"a".repeat(65)] {
            assert!(!is_id(bad), "{bad:?}");
        }
    }
}
