//! Embedded launcher assets with resolution folders: 96, 128, 256, 512.
//!
//! PNG files (`rust.png`, `java.png`) placed under `src/lib/assets/<size>/`
//! are compiled into the binary via `rust-embed` and registered with
//! GPUI's `AssetSource` so `img("assets/<size>/<engine>.png")` resolves.

use anyhow::anyhow;
use gpui_kit::*;
use gpui_kit_material::icons::Assets as MaterialIcons;
use rust_embed::RustEmbed;
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "src/assets/"]
pub struct EmbeddedAssets;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Self::get(path)
            .map(|f| Some(f.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{path}\""))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter_map(|p| p.starts_with(path).then(|| p.into()))
            .collect())
    }
}

/// Game engine mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Rust,
    Java,
}

impl Engine {
    pub fn file_stem(self) -> &'static str {
        match self {
            Engine::Rust => "rust",
            Engine::Java => "java",
        }
    }
}

/// Choose resolution folder based on effective window width.
pub fn pick_size(window_width: f32, scale: f32) -> u32 {
    let effective = window_width * scale;
    if effective >= 1920.0 {
        512
    } else if effective >= 1280.0 {
        256
    } else if effective >= 800.0 {
        128
    } else {
        96
    }
}

/// Returns `Some("assets/<size>/folaico/<pack>.png")` for the best
/// launcher icon of the selected pack.
pub fn launcher_icon_uri(window_width: f32, scale: f32) -> Option<String> {
    let preferred = pick_size(window_width, scale);
    let cascade = match preferred {
        512 => [512u32, 256, 128, 96],
        256 => [256, 512, 128, 96],
        128 => [128, 256, 96, 512],
        _ => [96, 128, 256, 512],
    };
    for size in cascade {
        let rel = format!("{}/folaico/{}.png", size, icon_pack());
        if icon_source(&rel).is_some() {
            return Some(format!("assets/{}", rel));
        }
    }
    None
}

// ─── folaico: the launcher's icon packs ─────────────────────────────────────
//
// The icons a person can pick for the launcher itself live under
// `assets/<size>/folaico/`: embedded ones (compiled in, `1` is the set
// the launcher shipped with — the Try2hard drawing) and runtime ones the
// person drops into `<data>/launcher/assets/folaico/<pack>/` — a folder
// per pack holding `96/<pack>.png … 512/<pack>.png` (the pack folder and
// its PNGs share the name). The selected pack is kept in a thread-local —
// like the UI scale — because the icon builders are free functions.

thread_local! {
    /// The selected pack's name (folder/file stem, "" until set — which
    /// reads as the shipped "1").
    static ICON_PACK: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    /// Where the person's own packs sit (`<data>/launcher/assets/folaico`),
    /// injected by the app at startup (this crate cannot see the data
    /// folder's rules).
    static RUNTIME_ICONS_DIR: std::cell::RefCell<Option<std::path::PathBuf>> =
        std::cell::RefCell::new(None);
}

/// The selected icon pack's name ("" is the unset start-up state,
/// which reads as the shipped pack "1").
pub fn icon_pack() -> String {
    ICON_PACK.with(|pack| {
        let value = pack.borrow().clone();
        (!value.is_empty()).then(|| value).unwrap_or_else(|| "1".into())
    })
}

/// Set the selected icon pack (an unknown name falls back to the
/// monogram everywhere the icon is drawn).
pub fn set_icon_pack(pack: &str) {
    ICON_PACK.with(|cell| *cell.borrow_mut() = pack.to_string());
}

/// Inject the folder the person's own packs live in. `None` (unset, or
/// the folder is gone) simply means only the embedded packs exist.
pub fn set_runtime_icons_dir(dir: Option<std::path::PathBuf>) {
    RUNTIME_ICONS_DIR.with(|cell| *cell.borrow_mut() = dir);
}

/// The runtime icons folder, when it was injected and exists.
fn runtime_icons_dir() -> Option<std::path::PathBuf> {
    RUNTIME_ICONS_DIR.with(|cell| cell.borrow().clone())
        .filter(|dir| dir.is_dir())
}

/// Every pack the launcher can pick from: the embedded ones first (the
/// shipped set), then the person's own, sorted by name. A pack is
/// available when any of its four sizes resolves.
pub fn available_packs() -> Vec<String> {
    let mut packs: Vec<String> = EmbeddedAssets::iter()
        .filter_map(|path| {
            // A path is "<size>/folaico/<pack>.png" (or "folaico/<pack>.png"
            // for one filed without a size folder).
            let path = path.as_ref();
            let (folder, name) = path.rsplit_once('/')?;
            let name = name.strip_suffix(".png")?;
            let filed_under_folaico =
                folder == "folaico" || folder.ends_with("/folaico");
            filed_under_folaico.then(|| name.to_string()).filter(|n| !n.is_empty())
        })
        .collect();
    if let Some(dir) = runtime_icons_dir() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                // A pack folder carries its own dimension folders; one
                // PNG in it is enough to be pickable.
                if entry.path().join("96").join(format!("{name}.png")).is_file()
                    || entry.path().join("512").join(format!("{name}.png")).is_file()
                {
                    if !packs.contains(&name) {
                        packs.push(name);
                    }
                }
            }
        }
    }
    packs.sort();
    packs.dedup();
    packs
}

/// The bytes of a pack's icon at a size — embedded first, then the
/// person's own folder. `None` when neither has it (the caller falls
/// back to the sizes it does have, or the monogram).
pub fn icon_bytes(pack: &str, size: u32) -> Option<Vec<u8>> {
    icon_source(&format!("{size}/folaico/{pack}.png"))
}

/// A drawable URI for one pack's icon (any size that resolves,
/// smallest-first — a picker card is small), whatever pack is
/// selected. `None` when the pack has no icon at all.
pub fn pack_icon_uri(pack: &str) -> Option<String> {
    for size in [96u32, 128, 256, 512] {
        let rel = format!("{size}/folaico/{pack}.png");
        if icon_source(&rel).is_some() {
            return Some(format!("assets/{rel}"));
        }
    }
    None
}

/// Where `rel` (`<size>/folaico/<pack>.png`) resolves: the embedded copy,
/// else the runtime pack folder (`<pack>/<size>/<pack>.png`).
fn icon_source(rel: &str) -> Option<Vec<u8>> {
    if let Some(file) = EmbeddedAssets::get(rel) {
        return Some(file.data.into_owned());
    }
    // rel is "<size>/folaico/<pack>.png" — the runtime folder is the
    // mirror image: <pack>/<size>/<pack>.png.
    let (size, rest) = rel.split_once('/')?;
    let pack = rest.strip_prefix("folaico/")?.strip_suffix(".png")?;
    let dir = runtime_icons_dir()?;
    let path = dir.join(pack).join(size).join(format!("{pack}.png"));
    std::fs::read(path).ok()
}

/// Launcher icon image sized to `icon_size` design pixels (following the
/// UI's scale), loading the selected pack's `assets/<size>/folaico/<pack>
/// .png` (or size-folder fallback), with a monogram fallback when no
/// image exists.
pub fn launcher_icon(icon_size: f32, window_width: f32, scale: f32) -> AnyElement {
    if let Some(path) = launcher_icon_uri(window_width, scale) {
        img(SharedString::from(path))
            .w(crate::scale::sx(icon_size))
            .h(crate::scale::sx(icon_size))
            .into_any_element()
    } else {
        div()
            .w(crate::scale::sx(icon_size))
            .h(crate::scale::sx(icon_size))
            .rounded(crate::scale::sx(icon_size * 0.28))
            .bg(rgba(0x28418FFF))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(crate::scale::sx(icon_size * 0.46))
                    .text_color(rgba(0xB4C5FFFF))
                    .child("D"),
            )
            .into_any_element()
    }
}

/// Returns `Some("assets/<size>/<engine>.png")` if the embedded PNG exists.
pub fn icon_uri(engine: Engine, size: u32) -> Option<String> {
    let png = format!("{}/{}.png", size, engine.file_stem());
    if EmbeddedAssets::get(&png).is_some() {
        return Some(format!("assets/{}", png));
    }
    None
}

/// Image element for a given engine, sized for the folder resolution.
/// Falls back to a stylized circular glyph when no PNG is embedded.
pub fn engine_icon(engine: Engine, icon_size: f32) -> AnyElement {
    let uri = icon_uri(engine, pick_size(1280.0, 1.0));
    if let Some(path) = uri {
        img(SharedString::from(path))
            .w(px(icon_size))
            .h(px(icon_size))
            .into_any_element()
    } else {
        let hue = match engine {
            Engine::Rust => 0.02,
            Engine::Java => 0.60,
        };
        let letter = match engine {
            Engine::Rust => "R",
            Engine::Java => "J",
        };
        div()
            .w(px(icon_size))
            .h(px(icon_size))
            .rounded_full()
            .bg(hsla(hue, 0.85, 0.28, 1.0))
            .border_2()
            .border_color(hsla(hue, 0.95, 0.72, 0.7))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(icon_size * 0.42))
                    .text_color(hsla(0.0, 0.0, 0.98, 1.0))
                    .child(letter),
            )
            .into_any_element()
    }
}

/// Returns `Some("assets/<size>/submenu/<name>.png")` for the best
/// embedded submenu icon.
#[allow(dead_code)] // kept: submenu PNG assets stay available for the rail
pub fn submenu_icon_uri(name: &str, window_width: f32, scale: f32) -> Option<String> {
    let preferred = pick_size(window_width, scale);
    let cascade = match preferred {
        512 => [512u32, 256, 128, 96],
        256 => [256, 512, 128, 96],
        128 => [128, 256, 96, 512],
        _ => [96, 128, 256, 512],
    };
    for size in cascade {
        let rel = format!("{}/submenu/{}.png", size, name);
        if EmbeddedAssets::get(&rel).is_some() {
            return Some(format!("assets/{}", rel));
        }
    }
    None
}

/// Image element for a submenu icon (`play`, `compass`, `shirt`, `image`,
/// `server`, `plus`). Falls back to a small tonal dot when missing.
#[allow(dead_code)] // kept: submenu PNG assets stay available for the rail
pub fn submenu_icon(name: &str, icon_size: f32) -> AnyElement {
    if let Some(path) = submenu_icon_uri(name, 1280.0, 1.0) {
        img(SharedString::from(path))
            .w(px(icon_size))
            .h(px(icon_size))
            .into_any_element()
    } else {
        div()
            .w(px(icon_size))
            .h(px(icon_size))
            .rounded(px(icon_size * 0.22))
            .border_2()
            .border_color(rgba(0xCBD8FFFF))
            .into_any_element()
    }
}

/// Combined asset source: Material icons + our embedded PNGs.
pub struct LauncherAssets {
    inner: MaterialIcons<EmbeddedAssets>,
}

impl LauncherAssets {
    pub fn new() -> Self {
        Self {
            inner: MaterialIcons::with(EmbeddedAssets),
        }
    }
}

/// Register the bundled Roboto faces (Regular/Medium/SemiBold) with GPUI's
/// text system. The Material typography asks for family "Roboto" at
/// weights 400/500/600; on hosts without Roboto installed every text
/// render logged "failed to load font … no font found" and fell back to
/// an arbitrary system font. Embedding the three faces the theme actually
/// requests makes the launcher render identically on every machine.
pub fn register_fonts(cx: &mut App) {
    const ROBOTO_FACES: &[&str] = &[
        "fonts/Roboto-Regular.ttf",
        "fonts/Roboto-Medium.ttf",
        "fonts/Roboto-SemiBold.ttf",
    ];
    let mut faces = Vec::with_capacity(ROBOTO_FACES.len());
    for path in ROBOTO_FACES {
        match EmbeddedAssets::get(path) {
            Some(file) => faces.push(file.data),
            None => tracing::warn!("bundled font missing: {path}"),
        }
    }
    if let Err(e) = cx.text_system().add_fonts(faces) {
        tracing::warn!("registering bundled Roboto fonts: {e}");
    }
}

impl AssetSource for LauncherAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // Try our embedded PNGs first for `assets/...` paths; a folaico
        // path the embedded set does not carry may still resolve from
        // the person's own packs (see `icon_source`).
        if path.starts_with("assets/") {
            let rel = path.trim_start_matches("assets/");
            if let Some(file) = EmbeddedAssets::get(rel) {
                return Ok(Some(file.data));
            }
            if let Some(bytes) = icon_source(rel) {
                return Ok(Some(Cow::Owned(bytes)));
            }
        }
        self.inner.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        self.inner.list(path)
    }
}
