//! Theme packs: a person's own themes as folders under the data
//! directory (`launcher/theme/<name>/theme.json`).
//!
//! A theme is the palette the launcher builds from one seed colour
//! plus the choices around it — light or dark, the contrast, where the
//! background palette comes from — and it may carry its own launcher
//! icon (dropped at `assets/presets/icon/` inside the folder, any
//! image the picker accepts; absent means the theme ships no icon and
//! none appears for it). The file is the format-1 JSON below, written
//! by the launcher's own Theme Maker (Settings ▸ Appearance ▸ Presets ▸
//! Theme Maker) and readable by hand:
//!
//! ```json
//! {
//!   "format": 1,
//!   "name": "Midnight Ember",
//!   "colors": { "seed": "#E4503A", "mode": "dark", "contrast": "standard" },
//!   "background": { "source": "color", "color": "#101014", "picture": "" },
//!   "icon": "assets/presets/icon/icon.png",
//!   "ui": { "compact": false, "scale": 75 }
//! }
//! ```

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::data::{data_dir, LauncherSettings};

/// The folder every theme lives under (one sub-folder per theme).
pub fn themes_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("launcher").join("theme"))
}

/// One theme on disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemePack {
    /// The schema version; this file is 1.
    pub format: u32,
    /// The theme's display name (the folder can differ).
    pub name: String,
    /// The palette.
    pub colors: ThemeColors,
    /// Where the dynamic palette's background comes from.
    #[serde(default)]
    pub background: ThemeBackground,
    /// The theme's own launcher icon, relative to the theme folder
    /// ("" when the theme ships none).
    #[serde(default)]
    pub icon: String,
    /// The interface sizes.
    #[serde(default)]
    pub ui: ThemeUi,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeColors {
    /// The Material seed colour, `#rrggbb`.
    pub seed: String,
    /// "light" | "dark".
    #[serde(default = "default_mode")]
    pub mode: String,
    /// "standard" | "medium" | "high".
    #[serde(default = "default_contrast")]
    pub contrast: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeBackground {
    /// "color" | "picture" | "wallpaper".
    #[serde(default = "default_background_source")]
    pub source: String,
    /// The background seed when the source is colour.
    #[serde(default)]
    pub color: String,
    /// A picture path when the source is picture (kept verbatim).
    #[serde(default)]
    pub picture: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeUi {
    #[serde(default)]
    pub compact: bool,
    /// 25..=200, only read while compact is on.
    #[serde(default = "default_scale")]
    pub scale: u32,
}

impl Default for ThemeUi {
    fn default() -> Self {
        Self {
            compact: false,
            scale: default_scale(),
        }
    }
}

fn default_mode() -> String {
    "dark".into()
}
fn default_contrast() -> String {
    "standard".into()
}
fn default_background_source() -> String {
    "color".into()
}
fn default_scale() -> u32 {
    75
}

impl Default for ThemeBackground {
    fn default() -> Self {
        // A theme without a background block reads as a colour one —
        // the same default the field's serde attribute writes.
        Self {
            source: default_background_source(),
            color: String::new(),
            picture: String::new(),
        }
    }
}

/// A theme the Theme list shows: its folder, its name, and whether it
/// carries an icon.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemePackSummary {
    /// The folder under `launcher/theme/` (the theme's id).
    pub folder: String,
    /// The name the theme carries inside.
    pub name: String,
    /// Whether `assets/presets/icon/` inside holds an image.
    pub has_icon: bool,
}

impl ThemePack {
    /// Read a theme from its folder (the `theme.json` inside it).
    pub fn load(folder: &str) -> Result<Self> {
        let dir = themes_dir()?.join(folder);
        let path = dir.join("theme.json");
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let theme: ThemePack = serde_json::from_str(&raw)
            .with_context(|| format!("parsing {} (is it format 1?)", path.display()))?;
        theme.validate()?;
        Ok(theme)
    }

    /// Write the theme into its folder (creating the folder when it is
    /// new), whole and atomically — a temp file beside the target is
    /// renamed over it, so a reader never sees half a theme.
    pub fn save(&self, folder: &str) -> Result<PathBuf> {
        self.validate()?;
        let dir = themes_dir()?.join(folder);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join("theme.json");
        let body = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, format!("{body}\n"))
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .with_context(|| format!("moving {} over {}", tmp.display(), path.display()))?;
        Ok(path)
    }

    fn validate(&self) -> Result<()> {
        if self.format != 1 {
            bail!("format {} is not a theme this launcher reads (1)", self.format);
        }
        if self.name.trim().is_empty() {
            bail!("a theme needs a name");
        }
        if !self.colors.seed.starts_with('#')
            || self.colors.seed.len() != 7
            || !self.colors.seed[1..].chars().all(|c| c.is_ascii_hexdigit())
        {
            bail!("the seed colour must be #rrggbb");
        }
        if !matches!(self.colors.mode.as_str(), "light" | "dark") {
            bail!("the mode must be light or dark");
        }
        if !matches!(self.colors.contrast.as_str(), "standard" | "medium" | "high") {
            bail!("the contrast must be standard, medium or high");
        }
        if !matches!(
            self.background.source.as_str(),
            "color" | "picture" | "wallpaper"
        ) {
            bail!("the background source must be color, picture or wallpaper");
        }
        if self.background.source == "picture" && self.background.picture.trim().is_empty() {
            bail!("a picture background needs the picture's path");
        }
        if !(25..=200).contains(&self.ui.scale) {
            bail!("the compact size must sit between 25 and 200");
        }
        Ok(())
    }

    /// Apply the theme onto the launcher's settings (the appearance
    /// block). The palette comes from the seed colour the way the
    /// "Background palettes" flow builds one from a colour.
    pub fn apply(&self, settings: &mut LauncherSettings) {
        let appearance = &mut settings.appearance;
        appearance.background_palettes = true;
        appearance.background_source = match self.background.source.as_str() {
            "picture" => "picture".into(),
            "wallpaper" => "wallpaper".into(),
            _ => "color".into(),
        };
        appearance.background_picture = self.background.picture.clone();
        // A colour background with the theme's own colour; a theme
        // without one falls back to the seed itself so the palette and
        // the background agree.
        appearance.background_seed = (!self.background.color.trim().is_empty())
            .then(|| self.background.color.trim().to_string())
            .unwrap_or_else(|| self.colors.seed.clone());
        appearance.mode = self.colors.mode.clone();
        appearance.contrast = self.colors.contrast.clone();
        appearance.compact_ui = self.ui.compact;
        appearance.ui_scale = self.ui.scale;
    }

    /// The theme's own launcher icon, when it carries one: the file
    /// `icon` points at (relative to the theme's folder). None when the
    /// theme ships no icon or the file is gone.
    pub fn icon_path(&self, folder: &str) -> Option<PathBuf> {
        if self.icon.trim().is_empty() {
            return None;
        }
        let path = themes_dir().ok()?.join(folder).join(self.icon.trim());
        path.is_file().then_some(path)
    }
}

/// Every theme in the folder: `theme.json` per sub-folder, sorted by
/// name. A sub-folder with a broken theme stays in the list with its
/// folder name and an empty name — the Maker is where it gets fixed.
pub fn scan_themes() -> Vec<ThemePackSummary> {
    let mut out = Vec::new();
    let Ok(dir) = themes_dir() else {
        return out;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().to_string();
        // A theme without a theme.json is a folder the person is still
        // filling; the Maker writes one for it.
        let (name, has_icon) = match ThemePack::load(&folder) {
            Ok(theme) => (theme.name.clone(), theme.icon_path(&folder).is_some()),
            Err(_) => (String::new(), false),
        };
        out.push(ThemePackSummary {
            folder,
            name,
            has_icon,
        });
    }
    out.sort_by(|a, b| a.folder.cmp(&b.folder));
    out
}

/// The folder name a theme's display name writes to (letters, digits,
/// dashes; "theme" when nothing survives).
pub fn folder_name_for(name: &str) -> String {
    let slug: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else if c.is_whitespace() || c == '-' || c == '_' {
                '-'
            } else {
                '\0'
            }
        })
        .filter(|&c| c != '\0')
        .collect();
    let mut collapsed = String::new();
    for c in slug.trim_matches('-').chars() {
        if c == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(c);
    }
    (!collapsed.is_empty()).then(|| collapsed).unwrap_or_else(|| "theme".into())
}

/// Copy a theme's icon in as an icon pack the launcher can pick: the
/// image lands under every one of `folaico`'s size folders (the one
/// image the theme carries serves all four — the launcher scales it).
pub fn install_theme_icon(theme_folder: &str, icon: &Path) -> Result<String> {
    let bytes = std::fs::read(icon).with_context(|| format!("reading {}", icon.display()))?;
    let pack = folder_name_for(&theme_folder);
    let base = data_dir()?
        .join("launcher")
        .join("assets")
        .join("folaico")
        .join(&pack);
    for size in ["96", "128", "256", "512"] {
        let dir = base.join(size);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating {}", dir.display()))?;
        std::fs::write(dir.join(format!("{pack}.png")), &bytes)
            .with_context(|| format!("writing {pack}.png"))?;
    }
    Ok(pack)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_theme(base: &Path, folder: &str, body: &str) {
        let dir = base.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("theme.json"), body).unwrap();
    }

    // One test owns the data-dir override: cargo runs a binary's tests
    // in parallel threads, and an env var is the whole process's.
    #[test]
    fn themes_scan_load_apply_and_round_trip() {
        let dir = std::env::temp_dir().join(format!("folamc-themepack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("FOLAMC_HOME", &dir);

        // Two good themes — one carrying its own icon.
        write_theme(
            &dir.join("launcher/theme"),
            "midnight-ember",
            r##"{
                "format": 1,
                "name": "Midnight Ember",
                "colors": { "seed": "#E4503A", "mode": "dark", "contrast": "medium" },
                "background": { "source": "color", "color": "#101014", "picture": "" },
                "icon": "",
                "ui": { "compact": true, "scale": 80 }
            }"##,
        );
        let icon_dir = dir.join("launcher/theme/with-icon/assets/presets/icon");
        std::fs::create_dir_all(&icon_dir).unwrap();
        std::fs::write(icon_dir.join("icon.png"), b"png").unwrap();
        write_theme(
            &dir.join("launcher/theme"),
            "with-icon",
            r##"{
                "format": 1,
                "name": "With Icon",
                "colors": { "seed": "#6750A4" },
                "icon": "assets/presets/icon/icon.png"
            }"##,
        );

        // The scan sees both, sorted by folder.
        let themes = scan_themes();
        eprintln!("themes: {:?}", themes);
        let folders: Vec<&str> = themes.iter().map(|t| t.folder.as_str()).collect();
        assert_eq!(folders, ["midnight-ember", "with-icon"]);
        let with_icon = themes.iter().find(|t| t.folder == "with-icon").unwrap();
        assert!(with_icon.has_icon);
        let ember = themes.iter().find(|t| t.folder == "midnight-ember").unwrap();
        assert_eq!(ember.name, "Midnight Ember");
        assert!(!ember.has_icon);

        // The icon's absolute path resolves inside the theme folder.
        let short = ThemePack::load("with-icon").unwrap();
        assert_eq!(
            short.icon_path("with-icon").as_deref(),
            Some(
                dir.join("launcher/theme/with-icon/assets/presets/icon/icon.png")
                    .as_path()
            ),
        );

        // The defaults the short form did not write.
        assert_eq!(short.colors.mode, "dark");
        assert_eq!(short.colors.contrast, "standard");
        assert_eq!(short.background.source, "color");
        assert!(!short.ui.compact);
        assert_eq!(short.ui.scale, 75);

        // A full theme applies onto the settings the Appearance block
        // reads.
        let theme = ThemePack::load("midnight-ember").unwrap();
        assert_eq!(theme.colors.seed, "#E4503A");
        assert!(theme.icon_path("midnight-ember").is_none());
        let mut settings = LauncherSettings::default();
        theme.apply(&mut settings);
        assert!(settings.appearance.background_palettes);
        assert_eq!(settings.appearance.background_source, "color");
        assert_eq!(settings.appearance.background_seed, "#101014");
        assert_eq!(settings.appearance.mode, "dark");
        assert_eq!(settings.appearance.contrast, "medium");
        assert!(settings.appearance.compact_ui);
        assert_eq!(settings.appearance.ui_scale, 80);

        // A save round-trips through the same reader.
        let mut rewritten = theme.clone();
        rewritten.name = "Midnight Ember 2".into();
        let path = rewritten.save("midnight-ember").unwrap();
        assert!(path.is_file());
        let again = ThemePack::load("midnight-ember").unwrap();
        assert_eq!(again, rewritten);

        // A theme without a background colour of its own falls back to
        // its seed, so the palette and the background agree.
        let mut minimal = theme.clone();
        minimal.background.color = String::new();
        minimal.background.source = "color".into();
        let mut settings = LauncherSettings::default();
        minimal.apply(&mut settings);
        assert_eq!(settings.appearance.background_seed, "#E4503A");

        // Broken themes are refused with their reason — never silently.
        write_theme(
            &dir.join("launcher/theme"),
            "bad-seed",
            r##"{"format": 1, "name": "Bad", "colors": {"seed": "red"}}"##,
        );
        let err = ThemePack::load("bad-seed").unwrap_err().to_string();
        assert!(err.contains("#rrggbb"), "{err}");
        write_theme(
            &dir.join("launcher/theme"),
            "bad-format",
            r##"{"format": 2, "name": "Future", "colors": {"seed": "#101014"}}"##,
        );
        let err = ThemePack::load("bad-format").unwrap_err().to_string();
        assert!(err.contains("format"), "{err}");
        // A broken theme still scans (with its folder name) so the Maker
        // can fix it.
        let themes = scan_themes();
        let bad = themes.iter().find(|t| t.folder == "bad-seed").unwrap();
        assert_eq!(bad.name, "");

        // A theme icon installs as a pickable pack, in every size folder.
        let pack = install_theme_icon(
            "with-icon",
            &dir.join("launcher/theme/with-icon/assets/presets/icon/icon.png"),
        )
        .unwrap();
        assert_eq!(pack, "with-icon");
        for size in ["96", "128", "256", "512"] {
            let file = dir
                .join("launcher/assets/folaico/with-icon")
                .join(size)
                .join("with-icon.png");
            assert_eq!(std::fs::read(&file).unwrap(), b"png", "{}", file.display());
        }

        let _ = std::fs::remove_dir_all(&dir);
        std::env::remove_var("FOLAMC_HOME");
    }

    #[test]
    fn folder_names_slug_from_display_names() {
        assert_eq!(folder_name_for("Midnight Ember"), "midnight-ember");
        assert_eq!(folder_name_for("  Rust & Ember!! "), "rust-ember");
        assert_eq!(folder_name_for("A -- B"), "a-b");
        assert_eq!(folder_name_for("设计师"), "theme");
        assert_eq!(folder_name_for("   "), "theme");
    }
}
