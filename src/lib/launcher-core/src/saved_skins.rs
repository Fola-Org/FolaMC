//! The user's own skins: `<data>/skins/<id>.png` plus an `index.json` with
//! each skin's name and arm model. The PNG is a copy, so a saved skin
//! survives the picked file moving or being deleted.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const INDEX_FILE: &str = "index.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSkin {
    pub id: String,
    pub name: String,
    /// Slim (3px) arms, as picked by the user.
    pub slim: bool,
}

impl SavedSkin {
    pub fn png_path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.png", self.id))
    }
}

pub fn skins_dir() -> Result<PathBuf> {
    Ok(crate::data::data_dir()?.join("skins"))
}

/// Every saved skin whose PNG is still there, oldest first.
pub fn list(dir: &Path) -> Result<Vec<SavedSkin>> {
    Ok(read_index(dir)?
        .into_iter()
        .filter(|skin| has_safe_id(skin) && skin.png_path(dir).is_file())
        .collect())
}

pub fn add(dir: &Path, name: &str, png: &[u8], slim: bool) -> Result<SavedSkin> {
    let skins = read_index(dir)?;
    let skin = SavedSkin {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_string(),
        slim,
    };
    std::fs::create_dir_all(dir).context("creating the skins folder")?;
    std::fs::write(skin.png_path(dir), png).context("saving the skin")?;
    let updated: Vec<_> = skins.into_iter().chain([skin.clone()]).collect();
    write_index(dir, &updated)?;
    Ok(skin)
}

pub fn remove(dir: &Path, id: &str) -> Result<()> {
    let (removed, kept): (Vec<_>, Vec<_>) =
        read_index(dir)?.into_iter().partition(|skin| skin.id == id);
    write_index(dir, &kept)?;
    for skin in removed.iter().filter(|skin| has_safe_id(skin)) {
        std::fs::remove_file(skin.png_path(dir)).context("deleting the skin")?;
    }
    Ok(())
}

/// The id names a file, so a hand-edited index must not reach outside the
/// skins folder.
fn has_safe_id(skin: &SavedSkin) -> bool {
    uuid::Uuid::parse_str(&skin.id).is_ok()
}

fn read_index(dir: &Path) -> Result<Vec<SavedSkin>> {
    match std::fs::read(dir.join(INDEX_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("reading the saved skins list"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).context("reading the saved skins list"),
    }
}

fn write_index(dir: &Path, skins: &[SavedSkin]) -> Result<()> {
    let partial = dir.join(format!("{INDEX_FILE}.part"));
    std::fs::write(&partial, serde_json::to_vec_pretty(skins)?)
        .and_then(|()| std::fs::rename(&partial, dir.join(INDEX_FILE)))
        .context("saving the skins list")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let name = format!("folamc-saved-skins-{}", uuid::Uuid::new_v4());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saved_skins_keep_their_name_model_and_png() {
        let dir = TempDir::new();
        assert_eq!(list(&dir.0).unwrap(), []);

        let first = add(&dir.0, "Knight", b"one", true).unwrap();
        let second = add(&dir.0, "Knight", b"two", false).unwrap();

        assert_eq!(list(&dir.0).unwrap(), [first.clone(), second.clone()]);
        assert!(first.slim && !second.slim);
        assert_eq!(std::fs::read(first.png_path(&dir.0)).unwrap(), b"one");
        assert_eq!(std::fs::read(second.png_path(&dir.0)).unwrap(), b"two");
    }

    #[test]
    fn removing_a_skin_keeps_the_others() {
        let dir = TempDir::new();
        let first = add(&dir.0, "Knight", b"one", true).unwrap();
        let second = add(&dir.0, "Wizard", b"two", false).unwrap();

        remove(&dir.0, &first.id).unwrap();

        assert_eq!(list(&dir.0).unwrap(), [second]);
        assert!(!first.png_path(&dir.0).exists());
    }

    #[test]
    fn a_broken_list_is_an_error_and_is_not_overwritten() {
        let dir = TempDir::new();
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join(INDEX_FILE), b"{oops").unwrap();

        assert!(list(&dir.0).is_err());
        assert!(add(&dir.0, "Knight", b"one", true).is_err());
        assert_eq!(std::fs::read(dir.0.join(INDEX_FILE)).unwrap(), b"{oops");
    }

    #[test]
    fn ids_cannot_leave_the_skins_folder() {
        let dir = TempDir::new();
        let skins = dir.0.join("skins");
        std::fs::create_dir_all(&skins).unwrap();
        let outside = dir.0.join("outside.png");
        std::fs::write(&outside, b"keep").unwrap();
        std::fs::write(
            skins.join(INDEX_FILE),
            br#"[{"id":"../outside","name":"x","slim":false}]"#,
        )
        .unwrap();

        assert_eq!(list(&skins).unwrap(), []);
        remove(&skins, "../outside").unwrap();
        assert!(outside.is_file());
    }
}
