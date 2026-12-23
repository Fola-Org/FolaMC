//! The wizard shell: a banner pinned to the top of the locked 400x600
//! window, the page content in the middle, and the navigation bar at the
//! bottom.
//!
//! Pages enter on the M3 Expressive *bouncy* tier (`EXPRESSIVE_BOUNCY_SPATIAL`
//! — the same token the launcher's Home hero and notice banners use), so
//! every screen change slides in with a visible jelly overshoot instead of
//! snapping. The buttons themselves are the kit's `MaterialButton`, whose
//! pressed-shape morph + pointer ripple are the M3E bouncy button voice.

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use std::sync::mpsc::Receiver;

use crate::assets::{self, Page};
use crate::detect::{self, InstallKind};
use crate::pages;

/// The banner's on-window height. The PNGs are 1024x512 (2:1) and the
/// window is 400 wide — 400x200 keeps the exact banner aspect.
const BANNER_H: f32 = 200.0;

/// Which of the two path inputs a Browse dialog fills.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PathSlot {
    Complete,
    Portable,
}

pub struct InstallerView {
    /// The visible wizard page.
    page: Page,
    /// The install type picked on page 2 (Complete by default).
    pub(crate) selected_kind: InstallKind,
    /// The existing FolaMC, detected once at startup (Reinstall / Update
    /// visibility everywhere derives from this).
    pub(crate) installed: detect::InstalledInfo,
    /// The two path inputs, created lazily (they need a window to exist).
    complete_input: Option<Entity<InputState>>,
    portable_input: Option<Entity<InputState>>,
    /// A running Browse dialog: which slot it fills + the channel the
    /// native picker thread reports through.
    browse: Option<(PathSlot, Receiver<Option<String>>)>,
}

impl InstallerView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            page: Page::Welcome,
            // Installed detection runs once up front: page 2's Reinstall row
            // and page 3's Update row both read it.
            installed: detect::detect_installed(),
            selected_kind: InstallKind::Complete,
            complete_input: None,
            portable_input: None,
            browse: None,
        }
    }

    /// Navigate to a page; page-enter animations re-run because the old
    /// page's elements unmount (new subtrees, new animation instances).
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            cx.notify();
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        // Cancel always ends the wizard without installing anything.
        cx.quit();
    }

    /// The (lazy) path input for a slot, seeded with that slot's default.
    pub(crate) fn ensure_path_input(
        &mut self,
        slot: PathSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let existing = match slot {
            PathSlot::Complete => self.complete_input.clone(),
            PathSlot::Portable => self.portable_input.clone(),
        };
        if let Some(entity) = existing {
            return entity;
        }
        let entity = cx.new(|cx| InputState::new(window, cx));
        let default = match slot {
            PathSlot::Complete => detect::default_complete_dir(),
            PathSlot::Portable => detect::default_portable_dir(),
        };
        entity.update(cx, |state, cx| {
            state.set_value(default.display().to_string(), window, cx);
        });
        match slot {
            PathSlot::Complete => self.complete_input = Some(entity.clone()),
            PathSlot::Portable => self.portable_input = Some(entity.clone()),
        }
        entity
    }

    /// Open the native folder picker on a background thread; `tick` polls
    /// the result (the picker is modal to the user, not to the render loop).
    pub(crate) fn start_browse(&mut self, cx: &mut Context<Self>) {
        if self.browse.is_some() {
            return;
        }
        let slot = match self.selected_kind {
            InstallKind::Complete => PathSlot::Complete,
            _ => PathSlot::Portable,
        };
        let initial = match slot {
            PathSlot::Complete => detect::default_complete_dir(),
            PathSlot::Portable => detect::default_portable_dir(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_directory(&initial)
                .pick_folder()
                .map(|path| path.to_string_lossy().to_string());
            let _ = tx.send(picked);
        });
        self.browse = Some((slot, rx));
        cx.notify();
    }

    /// Poll the browse dialog; `true` while a picker is still out.
    fn tick_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((slot, rx)) = self.browse.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(picked) => {
                let slot = *slot;
                self.browse = None;
                if let Some(path) = picked {
                    self.set_path_value(slot, path, window, cx);
                }
                cx.notify();
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.browse = None;
                false
            }
        }
    }

    fn set_path_value(
        &mut self,
        slot: PathSlot,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = match slot {
            PathSlot::Complete => &self.complete_input,
            PathSlot::Portable => &self.portable_input,
        }
        .clone();
        if let Some(entity) = entity {
            entity.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
    }

    /// The install directory the current page-2 selection resolves to.
    /// Called by the Version page (part 3) and the Install step (part 4).
    pub(crate) fn resolve_install_dir(&self, cx: &App) -> std::path::PathBuf {
        let from_input = |entity: &Option<Entity<InputState>>| {
            entity
                .as_ref()
                .map(|entity| entity.read(cx).value().to_string())
                .filter(|text| !text.trim().is_empty())
                .map(std::path::PathBuf::from)
        };
        match self.selected_kind {
            InstallKind::Complete => from_input(&self.complete_input)
                .unwrap_or_else(detect::default_complete_dir),
            InstallKind::Portable => from_input(&self.portable_input)
                .unwrap_or_else(detect::default_portable_dir),
            // Reinstall replaces the install the manifest recorded.
            InstallKind::Reinstall => self
                .installed
                .manifest
                .as_ref()
                .map(|manifest| manifest.install_dir.clone())
                .unwrap_or_else(detect::default_complete_dir),
        }
    }
}

impl Render for InstallerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The browse picker and the later live pages (progress rings, fetch
        // spinners) keep the frame loop alive through `tick`.
        if self.tick_browse(window, cx) || pages::tick(self, window, cx) {
            window.request_animation_frame();
            cx.notify();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            // The 1024x512 page banner, edge to edge at the top.
            .child(
                div()
                    .w_full()
                    .h(px(BANNER_H))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .child(
                        img(assets::banner_uri(self.page))
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            )
            // The page body fills the rest.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(pages::render(self.page, self, window, cx)),
            )
            .child(self.render_nav(cx))
    }
}

impl InstallerView {
    /// The bottom navigation bar. The spec pins each page's buttons:
    /// Welcome → Cancel + Next; InstallType/Version → Cancel + Back + Next;
    /// Progress → none (the wizard is busy); Final → Done only.
    fn render_nav(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .w_full()
            .flex_shrink_0()
            .px(px(16.0))
            .pt(px(10.0))
            .pb(px(14.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0));

        // The trailing primary action, right-aligned; the quiet Cancel sits
        // on the left edge. Both enter on the bouncy spring with the page.
        let (cancel_label, has_back, primary): (&str, bool, (&str, ButtonVariant)) = match self.page
        {
            Page::Welcome => ("Cancel", false, ("Next", ButtonVariant::Filled)),
            Page::InstallType => ("Cancel", true, ("Next", ButtonVariant::Filled)),
            Page::Version => ("Cancel", true, ("Next", ButtonVariant::Filled)),
            // The wizard is working — no navigation while it runs.
            Page::Progress => return div().h(px(0.0)).into_any_element(),
            Page::Final => ("", false, ("Done", ButtonVariant::Filled)),
        };

        if !cancel_label.is_empty() {
            row = row.child(
                material_button("installer-cancel", ButtonVariant::Text)
                    .child(cancel_label.to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            );
        }
        row = row.child(div().flex_1());
        if has_back {
            row = row.child(
                material_button("installer-back", ButtonVariant::Text)
                    .child("Back")
                    .on_click(cx.listener(|this, _, _, cx| match this.page {
                        Page::InstallType => this.go(Page::Welcome, cx),
                        Page::Version => this.go(Page::InstallType, cx),
                        _ => {}
                    })),
            );
        }
        let (label, variant) = primary;
        row = row.child(
            material_button("installer-primary", variant)
                .child(label.to_string())
                .on_click(cx.listener(|this, _, _, cx| match this.page {
                    Page::Welcome => this.go(Page::InstallType, cx),
                    Page::InstallType => this.go(Page::Version, cx),
                    Page::Version => this.go(Page::Progress, cx),
                    Page::Final => this.cancel(cx),
                    Page::Progress => {}
                })),
        );

        pages::page_enter("installer-nav-enter", row)
    }
}
