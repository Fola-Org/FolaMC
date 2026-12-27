//! The Gallery tab: one folder tile per Java instance that has pictures,
//! the opened folder's picture grid, and the fullscreen picture viewer.
//! Which files count as pictures is `gallery_files`' business.
//!
//! Scanning and decoding run on the background executor. Tiles paint small
//! thumbnails, decoded only for the pictures on screen and kept in memory up
//! to [`MAX_THUMBS`].

use super::gallery_files::{
    decode_for_viewer, decode_still, load_gallery, reveal_in_file_manager, Decoded, GalleryFolder,
    Picture,
};
use super::*;

/// The Gallery's index in the navigation rail.
pub(super) const GALLERY_NAV: usize = 4;

const THUMB_SIDE: u32 = 320;
const MAX_THUMBS: usize = 300;
const MAX_DECODES: usize = 3;
/// The viewer decodes to the window's size, within these bounds.
const VIEWER_MIN_SIDE: u32 = 2560;
const VIEWER_MAX_SIDE: u32 = 4096;

const FOLDER_TILE: f32 = 176.0;
const FOLDER_PREVIEWS: usize = 4;
const PICTURE_WIDTH: f32 = 210.0;
const PICTURE_HEIGHT: f32 = 132.0;
const GAP: f32 = 10.0;
/// The rail, page and folder paddings beside the picture grid.
const GRID_SIDE_SPACE: f32 = 180.0;
const VIEWER_MARGIN_X: f32 = 48.0;
const VIEWER_MARGIN_Y: f32 = 80.0;

#[derive(Clone)]
enum ThumbState {
    Loading,
    Ready(Decoded),
    Failed,
}

struct Thumb {
    state: ThumbState,
    /// The [`Gallery::frame`] that last painted it.
    last_used: u64,
}

struct Viewer {
    picture: Picture,
    decoded: Option<Decoded>,
    failed: bool,
}

pub(super) struct RevealFailed(String);

type LoadFolders = Arc<dyn Fn() -> Vec<GalleryFolder> + Send + Sync>;

pub(super) struct Gallery {
    load: LoadFolders,
    /// `None` until the first scan lands.
    folders: Option<Vec<Rc<GalleryFolder>>>,
    scan_generation: u64,
    /// The opened folder, by instance path.
    open_rel: Option<String>,
    thumbs: HashMap<Picture, Thumb>,
    decodes: usize,
    frame: u64,
    viewer: Option<Viewer>,
}

impl EventEmitter<RevealFailed> for Gallery {}

impl Gallery {
    fn new(load: LoadFolders) -> Self {
        Self {
            load,
            folders: None,
            scan_generation: 0,
            open_rel: None,
            thumbs: HashMap::new(),
            decodes: 0,
            frame: 0,
            viewer: None,
        }
    }

    /// The tab was opened: back to the folder list, with fresh contents.
    pub(super) fn tab_opened(&mut self, cx: &mut Context<Self>) {
        self.open_rel = None;
        self.scan_generation += 1;
        let generation = self.scan_generation;
        let load = self.load.clone();
        cx.spawn(async move |this, cx| {
            let folders = cx.background_executor().spawn(async move { load() }).await;
            let _ = this.update(cx, |this, cx| {
                if this.scan_generation == generation {
                    this.folders = Some(folders.into_iter().map(Rc::new).collect());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn viewer_open(&self) -> bool {
        self.viewer.is_some()
    }

    /// Escape closes the viewer, then the folder.
    pub(super) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewer.is_some() {
            self.close_viewer(window, cx);
        } else if self.open_rel.take().is_some() {
            cx.notify();
        }
    }

    fn open_folder(&self) -> Option<&Rc<GalleryFolder>> {
        let rel = self.open_rel.as_deref()?;
        self.folders.as_ref()?.iter().find(|f| f.rel == rel)
    }

    /// The picture's thumbnail; starts decoding it when a slot is free. Every
    /// finished decode repaints, so the ones still waiting ask again then, and
    /// pictures scrolled away in the meantime are never decoded.
    fn thumb(&mut self, picture: &Picture, cx: &mut Context<Self>) -> ThumbState {
        if let Some(thumb) = self.thumbs.get_mut(picture) {
            thumb.last_used = self.frame;
            return thumb.state.clone();
        }
        if self.decodes < MAX_DECODES {
            self.decodes += 1;
            self.set_thumb(picture.clone(), ThumbState::Loading);
            let picture = picture.clone();
            cx.spawn(async move |this, cx| {
                let path = picture.path.clone();
                let decoded = cx
                    .background_executor()
                    .spawn(async move { decode_still(&path, THUMB_SIDE) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.decodes -= 1;
                    let state = match decoded {
                        Ok(decoded) => ThumbState::Ready(decoded),
                        Err(e) => {
                            tracing::warn!("No thumbnail for {}: {e:#}", picture.path.display());
                            ThumbState::Failed
                        }
                    };
                    this.set_thumb(picture, state);
                    this.evict_thumbs(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        ThumbState::Loading
    }

    fn set_thumb(&mut self, picture: Picture, state: ThumbState) {
        let last_used = self.frame;
        self.thumbs.insert(picture, Thumb { state, last_used });
    }

    /// Drop the longest unseen thumbnails over the limit, never one that the
    /// last frame painted.
    fn evict_thumbs(&mut self, cx: &mut Context<Self>) {
        let excess = self.thumbs.len().saturating_sub(MAX_THUMBS);
        if excess == 0 {
            return;
        }
        let mut unseen: Vec<(u64, Picture)> = self
            .thumbs
            .iter()
            .filter(|(_, thumb)| {
                thumb.last_used < self.frame && !matches!(thumb.state, ThumbState::Loading)
            })
            .map(|(picture, thumb)| (thumb.last_used, picture.clone()))
            .collect();
        unseen.sort_by_key(|(last_used, _)| *last_used);
        for (_, picture) in unseen.into_iter().take(excess) {
            if let Some(ThumbState::Ready(decoded)) =
                self.thumbs.remove(&picture).map(|thumb| thumb.state)
            {
                cx.drop_image(decoded.image, None);
            }
        }
    }

    fn open_viewer(&mut self, picture: Picture, window: &mut Window, cx: &mut Context<Self>) {
        self.close_viewer(window, cx);
        self.viewer = Some(Viewer {
            picture: picture.clone(),
            decoded: None,
            failed: false,
        });
        let viewport = window.viewport_size();
        let window_side = viewport.width.max(viewport.height).as_f32() * window.scale_factor();
        let max_side = (window_side as u32).clamp(VIEWER_MIN_SIDE, VIEWER_MAX_SIDE);
        cx.spawn(async move |this, cx| {
            let path = picture.path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { decode_for_viewer(&path, max_side) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(viewer) = this.viewer.as_mut() else {
                    return;
                };
                if viewer.picture != picture || viewer.decoded.is_some() {
                    return;
                }
                match result {
                    Ok(decoded) => viewer.decoded = Some(decoded),
                    Err(e) => {
                        tracing::warn!("Could not open {}: {e:#}", picture.path.display());
                        viewer.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.take() else {
            return;
        };
        if let Some(decoded) = viewer.decoded {
            cx.drop_image(decoded.image, Some(window));
        }
        cx.notify();
    }

    fn reveal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { reveal_in_file_manager(&path) })
                .await;
            if let Err(e) = result {
                let _ = this.update(cx, |_, cx| cx.emit(RevealFailed(format!("{e:#}"))));
            }
        })
        .detach();
    }

    fn render_folder_tile(&mut self, folder: &GalleryFolder, cx: &mut Context<Self>) -> AnyElement {
        let mut previews: Vec<AnyElement> = folder
            .pictures
            .iter()
            .take(FOLDER_PREVIEWS)
            .map(|picture| thumb_view(self.thumb(picture, cx)))
            .collect();
        previews.resize_with(FOLDER_PREVIEWS, || div().into_any_element());
        let mut previews = previews.into_iter();
        let mut icon = div()
            .w_full()
            .h(px(FOLDER_TILE - 24.0))
            .p(px(10.0))
            .rounded(px(28.0))
            .bg(color(ColorRole::SECONDARY_CONTAINER))
            .flex()
            .flex_col()
            .gap(px(8.0));
        for _ in 0..FOLDER_PREVIEWS / 2 {
            icon = icon.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .children(previews.by_ref().take(2).map(|preview| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(14.0))
                            .overflow_hidden()
                            .child(preview)
                    })),
            );
        }
        let count = picture_count(folder.pictures.len());
        let supporting = match &folder.group {
            Some(group) => format!("{count} · {group}"),
            None => count,
        };
        let rel = folder.rel.clone();
        let selector = format!("gallery-folder-{rel}");
        MaterialCard::new(
            SharedString::from(format!("java-gallery-folder-{rel}")),
            CardVariant::Filled,
        )
        .rounded(px(32.0))
        .w(px(FOLDER_TILE))
        .flex_none()
        .accessibility_label(format!("{}, {supporting}", folder.name))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_rel = Some(rel.clone());
            cx.notify();
        }))
        .child(
            div()
                .debug_selector(move || selector)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(icon)
                .child(
                    m3_type(div(), TypeRole::TitleSmall)
                        .pt(px(8.0))
                        .text_color(color(ColorRole::ON_SURFACE))
                        .truncate()
                        .child(folder.name.clone()),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .truncate()
                        .child(supporting),
                ),
        )
        .into_any_element()
    }

    fn render_folders(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let folders = self.folders.clone().unwrap_or_default();
        let mut tiles = div().flex().flex_row().flex_wrap().gap(px(16.0));
        for folder in &folders {
            tiles = tiles.child(self.render_folder_tile(folder, cx));
        }
        smooth_scroll_list("java-gallery-folders")
            .flex_1()
            .min_h_0()
            .pb(rem(20.0))
            .child(tiles)
            .into_any_element()
    }

    fn render_open_folder(
        &mut self,
        folder: &GalleryFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .child(
                IconButton::new(
                    "java-gallery-back",
                    button_icon("arrow_back"),
                    "Back to folders",
                )
                .variant(IconButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_rel = None;
                    cx.notify();
                })),
            )
            .child(
                m3_type(div(), TypeRole::TitleLarge)
                    .min_w_0()
                    .truncate()
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(folder.name.clone()),
            )
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .flex_none()
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(picture_count(folder.pictures.len())),
            );

        let columns = picture_columns(window.viewport_size().width.as_f32());
        let list_id = SharedString::from(format!("java-gallery-pictures-{}", folder.rel));
        let rows = uniform_list(
            list_id.clone(),
            folder.pictures.len().div_ceil(columns),
            cx.processor(move |this: &mut Gallery, range: Range<usize>, _, cx| {
                range
                    .map(|row| this.render_picture_row(row, columns, cx))
                    .collect()
            }),
        );
        let enter = gpui_kit::Animation::new(Duration::from_millis(320)).with_easing(
            folamc_ui_kit::xml::motion::easing(
                folamc_ui_kit::xml::motion::EXPRESSIVE_DEFAULT_SPATIAL,
            ),
        );
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .mb(rem(20.0))
            .p(px(16.0))
            .rounded(px(28.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .with_animation("java-gallery-folder-enter", enter, |el, d| {
                el.opacity(d.clamp(0.0, 1.0)).mt(px(24.0 * (1.0 - d)))
            })
            .child(header)
            .child(smooth_scroll_virtual(list_id, rows).flex_1().min_h_0())
            .into_any_element()
    }

    fn render_picture_row(
        &mut self,
        row: usize,
        columns: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pictures: Vec<Picture> = self
            .open_folder()
            .map(|folder| {
                let visible = folder.pictures.iter().skip(row * columns).take(columns);
                visible.cloned().collect()
            })
            .unwrap_or_default();
        let blanks = columns - pictures.len();
        let mut line = div().w_full().flex().flex_row().gap(px(GAP)).pb(px(GAP));
        for picture in pictures {
            let name = picture.file_name();
            let selector = format!("gallery-picture-{name}");
            let preview = thumb_view(self.thumb(&picture, cx));
            line = line.child(
                MaterialCard::new(
                    SharedString::from(format!("java-gallery-{}", picture.path.display())),
                    CardVariant::Filled,
                )
                .rounded(px(16.0))
                .flex_1()
                .min_w_0()
                .accessibility_label(name)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_viewer(picture.clone(), window, cx);
                }))
                .child(
                    div()
                        .debug_selector(move || selector)
                        .w_full()
                        .h(px(PICTURE_HEIGHT))
                        .child(preview),
                ),
            );
        }
        line.children((0..blanks).map(|_| div().flex_1().min_w_0()))
            .into_any_element()
    }

    /// The fullscreen viewer layer, or `None` while no picture is open.
    pub(super) fn render_viewer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let viewer = self.viewer.as_ref()?;
        let (picture, failed) = (viewer.picture.clone(), viewer.failed);
        // The thumbnail stands in until the full picture is decoded.
        let shown = viewer.decoded.clone().or_else(|| {
            match self.thumbs.get(&picture).map(|thumb| &thumb.state) {
                Some(ThumbState::Ready(decoded)) => Some(decoded.clone()),
                _ => None,
            }
        });
        let content = match shown {
            Some(decoded) => {
                let viewport = window.viewport_size();
                let (width, height) = fit_picture(
                    decoded.size,
                    (
                        viewport.width.as_f32() - 2.0 * VIEWER_MARGIN_X,
                        viewport.height.as_f32() - 2.0 * VIEWER_MARGIN_Y,
                    ),
                    window.scale_factor(),
                );
                div()
                    .debug_selector(|| "gallery-viewer-picture".into())
                    .occlude()
                    .w(px(width))
                    .h(px(height))
                    .child(
                        img(ImageSource::Render(decoded.image))
                            .id("java-gallery-viewer-image")
                            .size_full()
                            .rounded(px(8.0)),
                    )
            }
            None => m3_type(div(), TypeRole::BodyLarge)
                .text_color(white())
                .child(if failed {
                    "This picture can't be opened"
                } else {
                    "Opening picture…"
                }),
        };
        let path = picture.path.clone();
        let actions = div()
            .debug_selector(|| "gallery-viewer-actions".into())
            .occlude()
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(8.0))
            .child(
                IconButton::new(
                    "java-gallery-viewer-reveal",
                    button_icon("folder_open"),
                    "View in folder",
                )
                .variant(IconButtonVariant::Tonal)
                .on_click(cx.listener(move |this, _, _, cx| this.reveal(path.clone(), cx))),
            )
            .child(
                IconButton::new("java-gallery-viewer-close", button_icon("close"), "Close")
                    .variant(IconButtonVariant::Tonal)
                    .on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx))),
            );
        let top_bar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .p(px(16.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                m3_type(div(), TypeRole::TitleSmall)
                    .min_w_0()
                    .truncate()
                    .text_color(white())
                    .child(picture.file_name()),
            )
            .child(actions);
        let enter = gpui_kit::Animation::new(Duration::from_millis(180));
        Some(
            div()
                .id("java-gallery-viewer")
                .debug_selector(|| "gallery-viewer".into())
                .absolute()
                .inset_0()
                .occlude()
                .bg(hex_rgba(0x000000, 0.88))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx)))
                .child(content)
                .child(top_bar)
                .with_animation("java-gallery-viewer-enter", enter, |el, d| el.opacity(d))
                .into_any_element(),
        )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame += 1;
        let body = if let Some(folder) = self.open_folder().cloned() {
            self.render_open_folder(&folder, window, cx)
        } else if self.folders.as_ref().is_some_and(|f| !f.is_empty()) {
            self.render_folders(cx)
        } else {
            let (title, body) = if self.folders.is_none() {
                ("Looking for pictures…", "")
            } else {
                (
                    "No pictures yet",
                    "Press F2 in game to take a screenshot. It will show up here.",
                )
            };
            div()
                .debug_selector(|| "gallery-empty".into())
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state("photo_library", title, body))
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(rem(24.0))
            .pt(rem(20.0))
            .gap(rem(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        m3_type(div(), TypeRole::HeadlineSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Gallery"),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Screenshots and other pictures from your instances."),
                    ),
            )
            .child(body)
    }
}

impl JavaClientView {
    pub(super) fn new_gallery(engine: Engine, cx: &mut Context<Self>) -> Entity<Gallery> {
        let load: LoadFolders = match engine {
            Engine::Java => Arc::new(load_gallery),
            Engine::Rust => Arc::new(Vec::new),
        };
        let gallery = cx.new(|_| Gallery::new(load));
        // The viewer layer is mounted by this view, not by the gallery's page.
        cx.observe(&gallery, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&gallery, |this, _, RevealFailed(error), cx| {
            this.set_notice(format!("Could not show the picture: {error}"), true, cx);
        })
        .detach();
        gallery
    }

    pub(super) fn render_gallery_tab(&self) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            // Frosty Glass: the frosted panel host shows through.
            .when(!self.settings.data.appearance.frosty_glass, |el| {
                el.bg(color(ColorRole::SURFACE))
            })
            .child(self.gallery.clone())
            .into_any_element()
    }
}

fn picture_count(count: usize) -> String {
    format!("{count} picture{}", if count == 1 { "" } else { "s" })
}

fn thumb_view(state: ThumbState) -> AnyElement {
    match state {
        ThumbState::Ready(decoded) => img(ImageSource::Render(decoded.image))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        ThumbState::Loading => div()
            .size_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .into_any_element(),
        ThumbState::Failed => div()
            .size_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .flex()
            .items_center()
            .justify_center()
            .child(role_icon(
                "broken_image",
                24.0,
                ColorRole::ON_SURFACE_VARIANT,
            ))
            .into_any_element(),
    }
}

fn picture_columns(viewport_width: f32) -> usize {
    let width = viewport_width - GRID_SIDE_SPACE;
    (((width + GAP) / (PICTURE_WIDTH + GAP)) as usize).max(2)
}

/// The size to paint a picture at: whole inside `available`, its shape kept,
/// and never above one picture pixel per screen pixel.
fn fit_picture(size: (u32, u32), available: (f32, f32), scale_factor: f32) -> (f32, f32) {
    let (width, height) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let scale = (available.0 / width)
        .min(available.1 / height)
        .min(1.0 / scale_factor)
        .max(0.0);
    (width * scale, height * scale)
}

#[cfg(test)]
mod tests {
    // See skin3d.rs: a glob import of the kit's test macro would shadow the
    // built-in #[test], so everything is imported by name.
    use super::super::gallery_files::{GalleryFolder, Picture};
    use super::{fit_picture, picture_columns, Gallery, MAX_DECODES, MAX_THUMBS};
    use gpui_kit::{
        div, point, px, size, AppContext as _, Context, Entity, FocusHandle,
        InteractiveElement as _, IntoElement, KeyDownEvent, Modifiers, ParentElement as _, Render,
        Styled as _, TestAppContext, VisualTestContext, Window,
    };
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    /// Mounts the page and the viewer layer the way `JavaClientView` does.
    struct Host {
        gallery: Entity<Gallery>,
        focus: FocusHandle,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if !self.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            let viewer = self
                .gallery
                .update(cx, |gallery, cx| gallery.render_viewer(window, cx));
            div()
                .size_full()
                .relative()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        this.gallery
                            .update(cx, |gallery, cx| gallery.escape(window, cx));
                    }
                }))
                .child(self.gallery.clone())
                .children(viewer)
        }
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `count` pictures named `0.png`, `1.png`, …; a `corrupt` one is last.
    fn folder(count: usize, corrupt: bool) -> (TempDir, GalleryFolder) {
        let dir = std::env::temp_dir().join(format!("folamc-gallery-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut pictures = Vec::new();
        for i in 0..count {
            let path = dir.join(format!("{i}.png"));
            if corrupt && i + 1 == count {
                std::fs::write(&path, b"not a picture").unwrap();
            } else {
                image::RgbaImage::new(64, 36).save(&path).unwrap();
            }
            pictures.push(Picture {
                path,
                modified: SystemTime::UNIX_EPOCH,
                bytes: 1,
            });
        }
        let folder = GalleryFolder {
            rel: "demo".into(),
            name: "Demo".into(),
            group: None,
            pictures,
        };
        (TempDir(dir), folder)
    }

    fn open_gallery(
        cx: &mut TestAppContext,
        folders: Vec<GalleryFolder>,
    ) -> (Entity<Gallery>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (host, cx) = cx.add_window_view(|_, cx| {
            let gallery = cx.new(|_| Gallery::new(Arc::new(move || folders.clone())));
            cx.observe(&gallery, |_, _, cx| cx.notify()).detach();
            Host {
                gallery,
                focus: cx.focus_handle(),
            }
        });
        cx.simulate_resize(size(px(1100.0), px(720.0)));
        let gallery = host.read_with(cx, |host, _| host.gallery.clone());
        gallery.update(cx, |gallery, cx| gallery.tab_opened(cx));
        settle(cx);
        (gallery, cx)
    }

    /// Let decodes land and the enter animations finish.
    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..4 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.update(|window, _| window.refresh());
        }
        cx.run_until_parked();
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is on screen"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        settle(cx);
    }

    #[gpui_kit::test]
    fn a_folder_opens_and_a_picture_opens_the_viewer(cx: &mut TestAppContext) {
        let (_dir, folder) = folder(3, false);
        let (gallery, cx) = open_gallery(cx, vec![folder]);
        assert!(cx.debug_bounds("gallery-picture-0.png").is_none());

        click(cx, "gallery-folder-demo");
        click(cx, "gallery-picture-1.png");
        gallery.read_with(cx, |gallery, _| {
            let viewer = gallery.viewer.as_ref().expect("the viewer is open");
            assert_eq!(viewer.picture.file_name(), "1.png");
            assert!(viewer.decoded.is_some());
        });
        let layer = cx.debug_bounds("gallery-viewer").unwrap();
        assert_eq!(layer.size, size(px(1100.0), px(720.0)));
        let picture = cx.debug_bounds("gallery-viewer-picture").unwrap();
        assert_eq!(picture.center(), layer.center());
        let actions = cx.debug_bounds("gallery-viewer-actions").unwrap();
        assert!(actions.right() > px(1050.0) && actions.top() < px(40.0));

        click(cx, "gallery-viewer-picture");
        assert!(gallery.read_with(cx, |gallery, _| gallery.viewer_open()));
        cx.simulate_click(point(px(20.0), px(600.0)), Modifiers::none());
        settle(cx);
        assert!(!gallery.read_with(cx, |gallery, _| gallery.viewer_open()));
        assert!(gallery.read_with(cx, |gallery, _| gallery.open_rel.is_some()));
    }

    #[gpui_kit::test]
    fn escape_closes_the_viewer_then_the_folder(cx: &mut TestAppContext) {
        let (_dir, folder) = folder(1, false);
        let (gallery, cx) = open_gallery(cx, vec![folder]);
        click(cx, "gallery-folder-demo");
        click(cx, "gallery-picture-0.png");

        cx.simulate_keystrokes("escape");
        settle(cx);
        gallery.read_with(cx, |gallery, _| {
            assert!(!gallery.viewer_open());
            assert!(gallery.open_rel.is_some());
        });
        cx.simulate_keystrokes("escape");
        assert!(gallery.read_with(cx, |gallery, _| gallery.open_rel.is_none()));
    }

    #[gpui_kit::test]
    fn the_close_button_closes_the_viewer(cx: &mut TestAppContext) {
        let (_dir, folder) = folder(1, false);
        let (gallery, cx) = open_gallery(cx, vec![folder]);
        click(cx, "gallery-folder-demo");
        click(cx, "gallery-picture-0.png");
        let actions = cx.debug_bounds("gallery-viewer-actions").unwrap();
        cx.simulate_click(
            point(actions.right() - px(20.0), actions.center().y),
            Modifiers::none(),
        );
        assert!(!gallery.read_with(cx, |gallery, _| gallery.viewer_open()));
    }

    #[gpui_kit::test]
    fn a_corrupt_picture_keeps_the_page_and_the_viewer_usable(cx: &mut TestAppContext) {
        let (_dir, folder) = folder(2, true);
        let (gallery, cx) = open_gallery(cx, vec![folder]);
        click(cx, "gallery-folder-demo");
        click(cx, "gallery-picture-1.png");
        assert!(gallery.read_with(cx, |gallery, _| gallery.viewer.as_ref().unwrap().failed));
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.debug_bounds("gallery-picture-0.png").is_some());
    }

    #[gpui_kit::test]
    fn only_pictures_on_screen_are_decoded(cx: &mut TestAppContext) {
        let (_dir, folder) = folder(MAX_THUMBS + 100, false);
        let (gallery, cx) = open_gallery(cx, vec![folder]);
        click(cx, "gallery-folder-demo");
        for _ in 0..20 {
            settle(cx);
        }
        let decoded = gallery.read_with(cx, |gallery, _| {
            assert_eq!(gallery.decodes, 0);
            gallery.thumbs.len()
        });
        assert!(
            (MAX_DECODES + 1..60).contains(&decoded),
            "{decoded} decoded"
        );
    }

    #[gpui_kit::test]
    fn no_pictures_shows_the_empty_state(cx: &mut TestAppContext) {
        let (_gallery, cx) = open_gallery(cx, Vec::new());
        assert!(cx.debug_bounds("gallery-empty").is_some());
    }

    #[test]
    fn pictures_fit_the_window_and_are_never_enlarged() {
        assert_eq!(
            fit_picture((3840, 2160), (960.0, 900.0), 1.0),
            (960.0, 540.0)
        );
        assert_eq!(
            fit_picture((1000, 2000), (960.0, 500.0), 1.0),
            (250.0, 500.0)
        );
        assert_eq!(fit_picture((64, 32), (960.0, 500.0), 2.0), (32.0, 16.0));
    }

    #[test]
    fn the_grid_gains_columns_with_the_window() {
        assert_eq!(picture_columns(320.0), 2);
        assert_eq!(picture_columns(1100.0), 4);
        assert!(picture_columns(2560.0) > 8);
    }
}
