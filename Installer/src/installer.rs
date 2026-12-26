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
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::assets::{self, Page};
use crate::detect::{self, InstallKind};
use crate::install::{self, InstallProgress, SharedProgress};
use crate::pages;
use crate::releases::{self, ReleaseRow};
use launcher_core::update::UpdateChannel;

/// The banner's on-window height. The PNGs are 1024x512 (2:1) and the
/// window is 400 wide — 400x200 keeps the exact banner aspect.
const BANNER_H: f32 = 200.0;

/// Which of the two path inputs a Browse dialog fills.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PathSlot {
    Complete,
    Portable,
}

/// The version choice picked on page 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VersionChoice {
    Latest,
    Custom,
    Update,
}

/// Everything the Install step (page 4) needs, resolved the moment the
/// user leaves page 3 with Next.
#[derive(Clone, Debug)]
pub(crate) struct PendingInstall {
    /// Display version (the release's tag, or its name when GitHub carries one).
    pub version: String,
    /// The release's track number (the number in its tag).
    pub verid: u64,
    /// Repo-relative fresh-install artifact path for this OS (the URL is
    /// derived from the assets base).
    pub artifact: String,
    /// Where the launcher goes.
    pub install_dir: std::path::PathBuf,
    /// Manifest label: complete / portable / reinstall / update.
    pub install_type: &'static str,
}

pub struct InstallerView {
    /// The visible wizard page.
    pub(crate) page: Page,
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
    /// The version choice picked on page 3 (Latest by default).
    pub(crate) version_choice: VersionChoice,
    /// Which channel page 3 targets — Release (FolaAssets' releases, the
    /// stable line) or Beta (FolaAssets-BETA's releases, preview builds).
    /// Switching it re-fetches the version list; the pick stays in sync
    /// with what the channel actually publishes.
    pub(crate) channel: UpdateChannel,
    /// When the channel last switched (`now_ms()`; 0 = never) — the frame
    /// loop keeps frames coming while the source line's slide-in runs.
    pub(crate) channel_switched_ms: f64,
    /// The published versions of the CURRENT channel, fetched from the
    /// channel's own release page when the page (or the picker) first
    /// opens; None until the fetch lands.
    pub(crate) version_rows: Option<Vec<ReleaseRow>>,
    /// The in-flight release fetch's result channel.
    version_fetch: Option<Receiver<anyhow::Result<Vec<ReleaseRow>>>>,
    /// The whole-screen version picker (page 3's Custom sub screen).
    pub(crate) picker_open: bool,
    /// The track the user picked inside the picker.
    pub(crate) custom_verid: Option<u64>,
    /// A resolve failure to show on the version page (unreachable release page,
    /// no artifact for this OS, nothing picked).
    pub(crate) version_error: Option<String>,
    /// What page 4 installs, resolved at Next.
    pub(crate) pending_install: Option<PendingInstall>,
    /// The Final page's "Launch FolaMC" checkbox (ticked by default).
    pub(crate) launch_after: bool,
    /// When the wizard opened — the source of every page's now_ms.
    start_time: Instant,
    /// Whether the locked 400x600 was already forced on the window.
    size_enforced: bool,
    /// The live install pipeline's shared state (page 4 polls it).
    pub(crate) install_state: Option<SharedProgress>,
    /// When the pipeline first reported Done — the auto-advance linger.
    install_done_ms: Option<f64>,
}

/// The wizard's locked logical size — the window's CONTENT is exactly
/// 400x600, enforced both at creation (main.rs bounds + min size) and
/// once at first render (below). Some compositors size a fresh window
/// from their own defaults and only treat min_size as a hint, which
/// left the wizard smaller than the spec (the "gui too small, not even
/// 400x600" report) — the first-frame resize closes that hole on every
/// platform.
pub(crate) const WINDOW_W: f32 = 400.0;
pub(crate) const WINDOW_H: f32 = 600.0;

impl InstallerView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        // Installed detection runs once up front: page 2's Reinstall row
        // and page 3's Update row both read it.
        let installed = detect::detect_installed();
        // The wizard's channel TARGET starts on the channel the installed
        // build actually runs (launcher.info's CHANNEL — "beta" when a
        // Beta build ever ran here): updating a Beta install means
        // fetching the Beta channel's list, not Release's — the same
        // floor the launcher's own update check runs. No install (or a
        // pre-channel launcher.info) keeps the Release default.
        let channel = installed
            .launcher_info
            .as_ref()
            .map(|info| UpdateChannel::parse(&info.channel))
            .unwrap_or_default();
        Self {
            page: Page::Welcome,
            installed,
            selected_kind: InstallKind::Complete,
            complete_input: None,
            portable_input: None,
            browse: None,
            version_choice: VersionChoice::Latest,
            channel,
            channel_switched_ms: 0.0,
            version_rows: None,
            version_fetch: None,
            picker_open: false,
            custom_verid: None,
            version_error: None,
            pending_install: None,
            launch_after: true,
            start_time: Instant::now(),
            install_state: None,
            install_done_ms: None,
            size_enforced: false,
        }
    }

    /// Milliseconds since the wizard opened — the clock every animated
    /// indicator reads.
    pub(crate) fn now_ms(&self) -> f64 {
        self.start_time.elapsed().as_secs_f64() * 1000.0
    }

    /// Whether the source line's slide-in still runs after a channel
    /// switch — the frame loop keeps frames coming for it, so the line
    /// slides instead of snapping even when the new list lands at once.
    pub(crate) fn channel_settling(&self) -> bool {
        self.channel_switched_ms > 0.0 && self.now_ms() - self.channel_switched_ms < 600.0
    }

    /// Force the window's content to the locked 400x600 once, on the
    /// first render. Cheap no-op afterwards (one bool).
    fn enforce_locked_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.size_enforced {
            return;
        }
        self.size_enforced = true;
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        if (w - WINDOW_W).abs() > 1.0 || (h - WINDOW_H).abs() > 1.0 {
            window.resize(gpui_kit::size(
                gpui_kit::px(WINDOW_W),
                gpui_kit::px(WINDOW_H),
            ));
            cx.notify();
        }
    }

    /// Navigate to a page; page-enter animations re-run because the old
    /// page's elements unmount (new subtrees, new animation instances).
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            // The version list starts loading the moment the page shows;
            // the picker reuses the same fetch.
            if page == Page::Version {
                self.start_version_fetch(cx);
            }
            cx.notify();
        }
    }

    /// Start (or keep) the background fetch of the channel's release page
    /// for the current channel. Idempotent: the page and the picker both
    /// call it.
    pub(crate) fn start_version_fetch(&mut self, cx: &mut Context<Self>) {
        if self.version_rows.is_some() || self.version_fetch.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.version_fetch = Some(rx);
        let channel = self.channel;
        std::thread::spawn(move || {
            let mut rows = releases::fetch_rows_blocking(channel);
            // Fill Date | Size per row while we are off the UI thread.
            if let Ok(list) = rows.as_mut() {
                for row in list.iter_mut() {
                    releases::load_row_meta_blocking(row);
                }
            }
            let _ = tx.send(rows);
        });
        cx.notify();
    }

    /// Switch the target channel (page 3's Release/Beta selector): drop
    /// the previous channel's list + pick and start the new fetch. A
    /// no-op when the channel is already the one requested.
    pub(crate) fn switch_channel(&mut self, channel: UpdateChannel, cx: &mut Context<Self>) {
        if self.channel == channel {
            return;
        }
        self.channel = channel;
        self.channel_switched_ms = self.now_ms();
        self.version_rows = None;
        self.version_fetch = None;
        self.version_error = None;
        self.custom_verid = None;
        self.start_version_fetch(cx);
        cx.notify();
    }

    /// Poll the version fetch; `true` while it is still running — or
    /// while the source line is still settling in after a channel switch.
    pub(crate) fn tick_version(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        let settling = self.channel_settling();
        let Some(rx) = self.version_fetch.as_ref() else {
            return settling;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.version_fetch = None;
                match result {
                    Ok(rows) => {
                        if rows.is_empty() {
                            self.version_error = Some(
                                "This channel's release page publishes no versions yet.".to_string(),
                            );
                        }
                        self.version_rows = Some(rows);
                    }
                    Err(error) => {
                        self.version_error = Some(format!("Could not load versions: {error:#}"));
                    }
                }
                cx.notify();
                settling
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.version_fetch = None;
                settling
            }
        }
    }

    /// Poll the install pipeline on page 4: starts it the first frame the
    /// page shows, keeps the frame loop alive while it runs, and
    /// auto-advances to Final once both phases succeeded ("when both
    /// successfully make the page auto change to final"), after a short
    /// linger so the full bars are actually seen.
    pub(crate) fn tick_progress(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.install_state.is_none() {
            match self.pending_install.clone() {
                Some(pending) => self.start_install(pending, cx),
                None => return false,
            }
        }
        let snapshot = self
            .install_state
            .as_ref()
            .expect("install state started above")
            .lock()
            .unwrap()
            .clone();
        match snapshot.phase {
            install::Phase::Done => {
                let now = self.now_ms();
                let since = self.install_done_ms.get_or_insert(now);
                if now - *since > 500.0 {
                    self.go(Page::Final, cx);
                    return false;
                }
                true
            }
            // Failed stops the frame loop; the page's error card + Retry
            // take over.
            install::Phase::Failed => false,
            _ => true,
        }
    }

    /// Spawn the install pipeline on a background thread.
    pub(crate) fn start_install(&mut self, pending: PendingInstall, cx: &mut Context<Self>) {
        let progress: SharedProgress = Arc::new(Mutex::new(InstallProgress {
            phase: install::Phase::Downloading,
            version: pending.version.clone(),
            done: 0,
            total: 0,
            error: None,
            shortcut: None,
        }));
        self.install_state = Some(progress.clone());
        self.install_done_ms = None;
        let pending_clone = pending.clone();
        std::thread::spawn(move || {
            if let Err(error) = install::run(pending_clone, progress) {
                // The shared state already carries Phase::Failed + the
                // message; the thread's only job is to not panic.
                let _ = error;
            }
        });
        cx.notify();
    }

    /// Turn the page-3 selection into a [`PendingInstall`]: Latest and
    /// Update resolve to the newest published track, Custom to the picked
    /// one. `None` (with an error message) when the release page is missing, the
    /// platform has no artifact, or Custom has no pick yet.
    fn resolve_picked_release(&mut self, cx: &App) -> Option<PendingInstall> {
        let rows = self.version_rows.as_ref()?;
        let picked = match self.version_choice {
            VersionChoice::Latest | VersionChoice::Update => rows
                .iter()
                .filter(|row| row.artifact.is_some())
                .max_by_key(|row| row.verid),
            VersionChoice::Custom => match self.custom_verid {
                Some(verid) => rows.iter().find(|row| row.verid == verid),
                None => {
                    self.version_error =
                        Some("Open the version picker and select a version first.".to_string());
                    return None;
                }
            },
        }?;
        if picked.artifact.is_none() {
            self.version_error = Some(format!(
                "FolaMC {} publishes no {} artifact to install from.",
                picked.version,
                launcher_core::update::platform_config_key()
            ));
            return None;
        }
        let install_dir = self.resolve_install_dir(cx);
        Some(PendingInstall {
            version: picked.version.clone(),
            verid: picked.verid,
            artifact: picked.artifact.clone().unwrap(),
            install_dir,
            // The manifest label keeps both facts: the page-2 shape of the
            // install, or "update" when page 3 chose Update.
            install_type: match self.version_choice {
                VersionChoice::Update => "update",
                _ => self.selected_kind.as_label(),
            },
        })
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
        // Lock the window to 400x600 on the first frame (see
        // `enforce_locked_size` — compositor-dependent initial sizes
        // otherwise left the wizard small).
        self.enforce_locked_size(window, cx);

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
            // The 1024x512 page banner — FIXED at the window's own
            // 400x200 (the exact 2:1 aspect the PNGs carry), so no
            // compositor's idea of the window's size can stretch or
            // crop it: the image gets explicit pixel bounds with its
            // aspect pinned (gpui's img injects the intrinsic ratio
            // otherwise, which fights fluid sizing) and centres inside
            // the band. Anything past the fixed box clips away.
            .child(
                div()
                    .w_full()
                    .h(px(BANNER_H))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .flex()
                    .justify_center()
                    .child(
                        img(assets::banner_uri(self.page))
                            .w(px(WINDOW_W))
                            .h(px(BANNER_H))
                            .aspect_ratio(2.0)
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
            // The picker owns the whole screen — the nav bar hides with it.
            Page::Version if self.picker_open => return div().h(px(0.0)).into_any_element(),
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
                    Page::Version => match this.resolve_picked_release(cx) {
                        Some(pending) => {
                            this.pending_install = Some(pending);
                            this.go(Page::Progress, cx);
                        }
                        None => {
                            if this.version_error.is_none() {
                                this.version_error = Some(
                                    "Still loading the version list — try again in a moment."
                                        .to_string(),
                                );
                            }
                            cx.notify();
                        }
                    },
                    // Done: launch FolaMC when the checkbox asked for it,
                    // then end the wizard.
                    Page::Final => {
                        if this.launch_after {
                            let dir = this
                                .pending_install
                                .as_ref()
                                .map(|pending| pending.install_dir.clone())
                                .or_else(|| {
                                    this.installed
                                        .manifest
                                        .as_ref()
                                        .map(|manifest| manifest.install_dir.clone())
                                })
                                .unwrap_or_else(crate::detect::default_complete_dir);
                            match crate::launch::launch(&dir) {
                                Ok(message) => tracing::info!("{message}"),
                                Err(error) => {
                                    tracing::warn!("launching FolaMC: {error:#}")
                                }
                            }
                        }
                        this.cancel(cx);
                    }
                    Page::Progress => {}
                })),
        );

        // The nav bar re-enters on the bouncy spring with every page change
        // (the page is baked into the animation key, so a page swap remounts
        // it and the entrance replays).
        let nav_id: SharedString = format!("installer-nav-{}", nav_key(self.page)).into();
        pages::page_enter(&nav_id, row)
    }
}

/// A stable per-page key for the nav bar's re-entering animation.
fn nav_key(page: Page) -> &'static str {
    match page {
        Page::Welcome => "welcome",
        Page::InstallType => "type",
        Page::Version => "version",
        Page::Progress => "progress",
        Page::Final => "final",
    }
}
