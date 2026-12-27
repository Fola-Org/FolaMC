//! The Gallery tab's file side: which pictures an instance folder holds,
//! decoding them, and showing one in the system file manager.
//!
//! The scan rule, for the game folder (`minecraft/`, plus the pre-1.6 home
//! under `mcdata/`) and for the instance folder around it:
//!
//! - `screenshots/` of a game folder, with its sub-folders;
//! - pictures directly in the folder;
//! - pictures directly in its sub-folders, except the game's, mods' and
//!   launcher's own ones ([`is_skipped_folder`]).
//!
//! Outside `screenshots/`, icon files ([`ICON_NAMES`]) are left out.
//!
//! Links are never followed, and one instance reads at most
//! [`MAX_SCAN_ENTRIES`] directory entries.

#[cfg(any(target_os = "windows", test))]
use std::ffi::OsString;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::Context as _;
use folamc_ui_kit::assets::Engine;
use gpui_kit::RenderImage;
use image::{AnimationDecoder as _, ImageDecoder as _};

const MAX_SCAN_ENTRIES: usize = 20_000;
/// How many folder levels are read, `screenshots/` itself included.
const SCREENSHOTS_DEPTH: usize = 4;
const PICTURE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];
/// A long animation keeps its first frames, up to this much memory.
const MAX_GIF_BYTES: usize = 128 * 1024 * 1024;

const SKIPPED_FOLDERS: &[&str] = &[
    "assets",
    "backups",
    "bin",
    "config",
    "crash-reports",
    "customskinloader",
    "datapacks",
    "defaultconfigs",
    "downloads",
    "emotes",
    "fancymenu_data",
    "figura",
    "journeymap",
    "kubejs",
    "libraries",
    "local",
    "logs",
    "mcdata",
    "minecraft",
    "mods",
    "natives",
    "patchouli_books",
    "resourcepacks",
    "resources",
    "saves",
    "schematics",
    "scripts",
    "server-resource-packs",
    "shaderpacks",
    "texturepacks",
    "versions",
];

/// Files with these names are pack or server icons, not pictures.
const ICON_NAMES: &[&str] = &["icon", "logo", "pack", "server-icon"];

/// One picture file. Also the thumbnail cache key: an overwritten file is a
/// different picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Picture {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub bytes: u64,
}

impl Picture {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

/// An instance to look into: its path relative to `java/instances/`.
#[derive(Clone, Debug)]
pub(super) struct GallerySource {
    pub rel: String,
    pub name: String,
    pub group: Option<String>,
    pub icon: Option<PathBuf>,
}

/// One instance that has pictures, newest picture first.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GalleryFolder {
    pub rel: String,
    pub name: String,
    pub group: Option<String>,
    pub pictures: Vec<Picture>,
}

/// A decoded picture, ready to paint, with the file's own pixel size.
#[derive(Clone)]
pub(super) struct Decoded {
    pub image: Arc<RenderImage>,
    pub size: (u32, u32),
}

/// Every Java instance on disk that has pictures.
pub(super) fn load_gallery(engine: Engine) -> Vec<GalleryFolder> {
    let Ok(base) = super::engine::instances_dir(engine) else {
        return Vec::new();
    };
    let sources = super::preparing::scan_instance_tiles(&base)
        .into_iter()
        .map(|tile| GallerySource {
            rel: tile.rel,
            name: tile.cfg.name,
            group: tile.group,
            icon: tile.cfg.icon_image.map(PathBuf::from),
        })
        .collect();
    gallery_folders(&base, sources)
}

/// One folder per source that has pictures, the most recently used first.
fn gallery_folders(base: &Path, sources: Vec<GallerySource>) -> Vec<GalleryFolder> {
    let mut folders: Vec<GalleryFolder> = sources
        .into_iter()
        .map(|source| GalleryFolder {
            pictures: scan_pictures(&base.join(&source.rel), source.icon.as_deref()),
            rel: source.rel,
            name: source.name,
            group: source.group,
        })
        .filter(|folder| !folder.pictures.is_empty())
        .collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.pictures[0].modified));
    folders
}

fn scan_pictures(instance_dir: &Path, icon: Option<&Path>) -> Vec<Picture> {
    let legacy_home =
        crate::launcher::java::launch::legacy_game_home_in(&instance_dir.join("mcdata"));
    let mut scan = Scan {
        pictures: Vec::new(),
        entries_left: MAX_SCAN_ENTRIES,
    };
    for game_home in [instance_dir.join("minecraft"), legacy_home] {
        if has_link_below(instance_dir, &game_home) {
            continue;
        }
        scan.screenshots(&game_home.join("screenshots"), SCREENSHOTS_DEPTH);
        scan.other_pictures(&game_home, icon);
    }
    scan.other_pictures(instance_dir, icon);
    let mut pictures = scan.pictures;
    pictures.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.path.cmp(&a.path))
    });
    pictures
}

struct Scan {
    pictures: Vec<Picture>,
    entries_left: usize,
}

impl Scan {
    /// The files and folders in `dir`; nothing when `dir` is itself a link.
    fn list(&mut self, dir: &Path) -> (Vec<DirEntry>, Vec<DirEntry>) {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        if is_link(dir) {
            return (files, folders);
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return (files, folders);
        };
        for entry in entries.flatten() {
            if self.entries_left == 0 {
                tracing::warn!("Gallery scan stopped early in {}", dir.display());
                break;
            }
            self.entries_left -= 1;
            // `file_type` describes a link itself, so links are neither.
            match entry.file_type() {
                Ok(kind) if kind.is_file() => files.push(entry),
                Ok(kind) if kind.is_dir() => folders.push(entry),
                _ => {}
            }
        }
        (files, folders)
    }

    fn screenshots(&mut self, dir: &Path, depth: usize) {
        let (files, folders) = self.list(dir);
        self.pictures.extend(files.iter().filter_map(picture_of));
        if depth > 1 {
            for folder in folders {
                self.screenshots(&folder.path(), depth - 1);
            }
        }
    }

    fn other_pictures(&mut self, dir: &Path, icon: Option<&Path>) {
        let (mut files, folders) = self.list(dir);
        for folder in folders {
            if !is_skipped_folder(&folder.file_name().to_string_lossy()) {
                files.extend(self.list(&folder.path()).0);
            }
        }
        let pictures = files
            .iter()
            .filter_map(picture_of)
            .filter(|picture| !is_icon(&picture.path) && Some(picture.path.as_path()) != icon);
        self.pictures.extend(pictures);
    }
}

fn picture_of(entry: &DirEntry) -> Option<Picture> {
    let path = entry.path();
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !PICTURE_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let meta = entry.metadata().ok()?;
    Some(Picture {
        path,
        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        bytes: meta.len(),
    })
}

/// `screenshots` counts as skipped here because it is read on its own.
fn is_skipped_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with('.')
        || name.starts_with("xaero")
        || name.contains("cache")
        || name == "screenshots"
        || SKIPPED_FOLDERS.contains(&name.as_str())
}

fn is_icon(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| ICON_NAMES.contains(&stem.to_lowercase().as_str()))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn has_link_below(root: &Path, path: &Path) -> bool {
    path.ancestors()
        .take_while(|ancestor| *ancestor != root)
        .any(is_link)
}

/// Decode a file down to at most `max_side` pixels on its long side.
pub(super) fn decode_still(path: &Path, max_side: u32) -> anyhow::Result<Decoded> {
    let picture = image::ImageReader::open(path)?
        .with_guessed_format()?
        .decode()?;
    let size = (picture.width(), picture.height());
    let picture = if size.0.max(size.1) > max_side {
        picture.thumbnail(max_side, max_side)
    } else {
        picture
    };
    Ok(Decoded {
        image: render_image(vec![image::Frame::new(picture.into_rgba8())]),
        size,
    })
}

/// [`decode_still`], but a GIF keeps its animation.
pub(super) fn decode_for_viewer(path: &Path, max_side: u32) -> anyhow::Result<Decoded> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    if reader.format() != Some(image::ImageFormat::Gif) {
        return decode_still(path, max_side);
    }
    let mut decoder = image::codecs::gif::GifDecoder::new(reader.into_inner())?;
    decoder.set_limits(image::Limits::default())?;
    let mut frames = Vec::new();
    let mut bytes = 0;
    for frame in decoder.into_frames() {
        let Ok(frame) = frame else { break };
        bytes += frame.buffer().len();
        if bytes > MAX_GIF_BYTES {
            break;
        }
        frames.push(frame);
    }
    if frames.len() < 2 {
        return decode_still(path, max_side);
    }
    let size = frames[0].buffer().dimensions();
    Ok(Decoded {
        image: render_image(frames),
        size,
    })
}

/// GPUI paints BGRA, the decoders return RGBA.
fn render_image(mut frames: Vec<image::Frame>) -> Arc<RenderImage> {
    for frame in &mut frames {
        for pixel in frame.buffer_mut().pixels_mut() {
            pixel.0.swap(0, 2);
        }
    }
    Arc::new(RenderImage::new(frames))
}

/// Open the system file manager with `path` selected. Blocking.
pub(super) fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(path.is_file(), "{} no longer exists", path.display());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        // Explorer exits with 1 even when it worked, so its status says nothing.
        std::process::Command::new("explorer")
            .raw_arg(explorer_select_arg(path))
            .spawn()
            .context("starting Explorer")?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .status()
            .context("starting Finder")?;
        anyhow::ensure!(status.success(), "Finder could not show {}", path.display());
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let shown = std::process::Command::new("dbus-send")
            .args(show_items_args(path))
            .output()
            .is_ok_and(|output| output.status.success());
        if shown {
            return Ok(());
        }
        let status = std::process::Command::new("xdg-open")
            .arg(path.parent().unwrap_or(path))
            .status()
            .context("starting the file manager")?;
        anyhow::ensure!(status.success(), "no file manager answered");
        Ok(())
    }
}

/// Explorer parses its own command line: only the path is quoted, never the
/// whole argument, and only backslashes separate folders. Windows paths
/// cannot contain a quote.
#[cfg(any(target_os = "windows", test))]
fn explorer_select_arg(path: &Path) -> OsString {
    let path: PathBuf = path.components().collect();
    let mut arg = OsString::from("/select,\"");
    arg.push(path);
    arg.push("\"");
    arg
}

/// `dbus-send` arguments for the freedesktop "show this file" call.
#[cfg(any(not(any(target_os = "windows", target_os = "macos")), test))]
fn show_items_args(path: &Path) -> Vec<String> {
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(*byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    vec![
        "--session".into(),
        "--print-reply".into(),
        "--dest=org.freedesktop.FileManager1".into(),
        "/org/freedesktop/FileManager1".into(),
        "org.freedesktop.FileManager1.ShowItems".into(),
        format!("array:string:{uri}"),
        "string:".into(),
    ]
}

#[cfg(test)]
mod tests {
    // See skin3d.rs: a glob import of the kit's test macro would shadow the
    // built-in #[test], so everything is imported by name.
    use super::{
        decode_for_viewer, decode_still, explorer_select_arg, gallery_folders, scan_pictures,
        show_items_args, GallerySource,
    };
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("folamc-gallery-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, rel: &str, age_secs: u64) -> PathBuf {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"picture").unwrap();
            let modified = SystemTime::now() - Duration::from_secs(age_secs);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(modified)
                .unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            scan_pictures(&self.0, None)
                .iter()
                .map(|picture| picture.file_name())
                .collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn source(rel: &str) -> GallerySource {
        GallerySource {
            rel: rel.into(),
            name: rel.rsplit('/').next().unwrap().into(),
            group: None,
            icon: None,
        }
    }

    #[test]
    fn finds_every_picture_type_newest_first() {
        let dir = TempDir::new();
        dir.file("minecraft/screenshots/old.png", 500);
        dir.file("minecraft/screenshots/new.JPG", 10);
        dir.file("minecraft/screenshots/trip/deep.webp", 100);
        dir.file("minecraft/holiday.jpeg", 50);
        dir.file("minecraft/my pics/cat.gif", 200);
        dir.file("cover.png", 300);
        dir.file("minecraft/screenshots/notes.txt", 1);
        dir.file("minecraft/options.txt", 1);
        assert_eq!(
            dir.names(),
            [
                "new.JPG",
                "holiday.jpeg",
                "deep.webp",
                "cat.gif",
                "cover.png",
                "old.png"
            ]
        );
    }

    #[test]
    fn skips_textures_caches_and_icons() {
        let dir = TempDir::new();
        for rel in [
            "minecraft/mods/logo.png",
            "minecraft/config/fancymenu/background.png",
            "minecraft/resourcepacks/pack/block.png",
            "minecraft/saves/World/icon.png",
            "minecraft/Resources/skin.png",
            "minecraft/.cache/a.png",
            "minecraft/modcache/b.png",
            "minecraft/XaeroWorldMap/c.png",
            "minecraft/unknownmod/textures/block/d.png",
            "minecraft/icon.png",
            "minecraft/pack.png",
            "natives/e.png",
        ] {
            dir.file(rel, 1);
        }
        assert_eq!(dir.names(), Vec::<String>::new());
    }

    #[test]
    fn skips_the_instance_s_own_icon_file() {
        let dir = TempDir::new();
        let icon = dir.file("tile.png", 1);
        assert_eq!(scan_pictures(&dir.0, Some(&icon)), []);
        assert_eq!(scan_pictures(&dir.0, None).len(), 1);
    }

    #[test]
    fn finds_the_screenshots_of_pre_1_6_games() {
        let dir = TempDir::new();
        let home = crate::launcher::java::launch::legacy_game_home_in(Path::new("mcdata"));
        dir.file(&format!("{}/screenshots/beta.png", home.display()), 1);
        assert_eq!(dir.names(), ["beta.png"]);
    }

    #[test]
    fn never_follows_links() {
        let outside = TempDir::new();
        outside.file("private.png", 1);
        let dir = TempDir::new();
        let link = dir.0.join("minecraft").join("screenshots");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside.0)
            .output()
            .is_ok_and(|out| out.status.success());
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside.0, &link).is_ok();
        assert!(linked && link.join("private.png").is_file());
        assert_eq!(dir.names(), Vec::<String>::new());
    }

    #[test]
    fn groups_pictures_by_instance_and_drops_empty_ones() {
        let dir = TempDir::new();
        dir.file("Alpha/minecraft/screenshots/a.png", 100);
        dir.file("Modded/Beta/minecraft/screenshots/b1.png", 50);
        dir.file("Modded/Beta/minecraft/screenshots/b2.png", 5);
        dir.file("Empty/minecraft/options.txt", 1);
        let folders = gallery_folders(
            &dir.0,
            vec![
                source("Alpha"),
                source("Empty"),
                source("Modded/Beta"),
                source("Gone"),
            ],
        );
        let summary: Vec<_> = folders
            .iter()
            .map(|folder| (folder.rel.as_str(), folder.pictures.len()))
            .collect();
        assert_eq!(summary, [("Modded/Beta", 2), ("Alpha", 1)]);
        assert_eq!(folders[0].pictures[0].file_name(), "b2.png");
    }

    #[test]
    fn stills_shrink_to_the_limit_and_never_grow() {
        let dir = TempDir::new();
        let large = dir.0.join("large.png");
        image::RgbaImage::from_pixel(1280, 720, image::Rgba([10, 20, 30, 255]))
            .save(&large)
            .unwrap();
        let thumb = decode_still(&large, 320).unwrap();
        assert_eq!(thumb.size, (1280, 720));
        let painted = thumb.image.size(0);
        assert_eq!((painted.width.0, painted.height.0), (320, 180));
        // GPUI paints BGRA.
        assert_eq!(&thumb.image.as_bytes(0).unwrap()[..4], [30, 20, 10, 255]);

        let small = dir.0.join("small.png");
        image::RgbaImage::new(16, 8).save(&small).unwrap();
        let painted = decode_still(&small, 320).unwrap().image.size(0);
        assert_eq!((painted.width.0, painted.height.0), (16, 8));
    }

    #[test]
    fn decodes_jpeg_and_webp() {
        let dir = TempDir::new();
        for name in ["a.jpg", "b.webp"] {
            let path = dir.0.join(name);
            image::RgbImage::new(40, 20).save(&path).unwrap();
            assert_eq!(decode_still(&path, 320).unwrap().size, (40, 20), "{name}");
        }
    }

    #[test]
    fn unreadable_pictures_are_errors_not_panics() {
        let dir = TempDir::new();
        let corrupt = dir.file("corrupt.png", 1);
        let corrupt_gif = dir.file("corrupt.gif", 1);
        assert!(decode_still(&corrupt, 320).is_err());
        assert!(decode_for_viewer(&corrupt_gif, 320).is_err());
        assert!(decode_still(&dir.0.join("missing.png"), 320).is_err());
    }

    #[test]
    fn the_viewer_keeps_gif_frames() {
        let dir = TempDir::new();
        let path = dir.0.join("dance.gif");
        let mut encoder =
            image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
        for shade in [0, 120, 240] {
            let frame = image::RgbaImage::from_pixel(6, 4, image::Rgba([shade, 0, 0, 255]));
            encoder.encode_frame(image::Frame::new(frame)).unwrap();
        }
        drop(encoder);
        let decoded = decode_for_viewer(&path, 320).unwrap();
        assert_eq!(decoded.size, (6, 4));
        assert_eq!(decoded.image.frame_count(), 3);
    }

    #[test]
    fn explorer_gets_one_quoted_path() {
        let arg = explorer_select_arg(Path::new(r"C:\My Games\a, b\2026-12-27_10.00.00.png"));
        assert_eq!(
            arg.to_str().unwrap(),
            r#"/select,"C:\My Games\a, b\2026-12-27_10.00.00.png""#
        );
    }

    // Explorer opens the Documents folder when a path has forward slashes.
    #[cfg(windows)]
    #[test]
    fn grouped_instances_reach_explorer_with_backslashes() {
        let path = Path::new(r"C:\instances").join("Group/Name").join("a.png");
        let arg = explorer_select_arg(&path);
        assert_eq!(
            arg.to_str().unwrap(),
            r#"/select,"C:\instances\Group\Name\a.png""#
        );
    }

    #[test]
    fn file_manager_dbus_call_gets_an_encoded_uri() {
        let args = show_items_args(Path::new("/home/me/My Games/a,b/shöt#1.png"));
        // `array:` splits on commas, so an encoded comma matters.
        assert!(args.contains(
            &"array:string:file:///home/me/My%20Games/a%2Cb/sh%C3%B6t%231.png".to_string()
        ));
        assert_eq!(args.last().unwrap(), "string:");
    }
}
