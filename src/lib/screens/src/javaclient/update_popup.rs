//! The update popup — the launcher's whole update menu, as one popup.
//!
//! Three pages, each entering on the expressive shared-axis motion:
//!
//! 1. **Checking** — "Checking Releases of Release" (or Beta): the
//!    channel's release page is read under the Material 2 running line.
//! 2. **List** — every release the channel publishes, newest first, as a
//!    card on a timeline: its version, its track in parentheses, its
//!    date, and whether it is the installed build, an update, or the
//!    latest. The navbar reads Back · Refresh · Update ▾ — "Update"
//!    always installs the newest release; the dropdown beside it offers
//!    "Update to latest" and "Update to selected version" (a card is
//!    selected by clicking it).
//! 3. **Downloading** — the update is handed to the updater.
//!
//! The state lives on [`UpdatePopup`] (pure logic, testable without a
//! window); the rendering on `JavaClientView`, like every other screen.

use super::preparing::m3_linear_indicator;
use super::*;

/// The popup's width — wide enough for a version card to breathe.
pub(super) const POPUP_WIDTH: f32 = 780.0;

/// Which page the popup shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    /// Reading the channel's release page.
    Checking,
    /// Every release, as cards.
    List,
    /// Handing the update to the updater.
    Downloading,
}

impl Page {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Checking => 0,
            Self::List => 1,
            Self::Downloading => 2,
        }
    }
}

/// The popup's way in and out. A popup floats over the launcher (and
/// over the Settings page it was opened from) — neither of them unmounts
/// — so it needs no page slide: it rises from a little below on the
/// bouncy spring as it opens, with a small overshoot, and sinks back the
/// same way as it closes. The spring settles past 1.0 on the way in, and
/// the surface is placed by the raw value, so the overshoot shows.
///
/// The popup stays mounted while [`Self::open`]; the frame loop ticks it
/// (see [`Self::tick`]) and the caller drops what it held once it has
/// left the tree.
#[derive(Debug, Default)]
pub(super) struct PopupMotion {
    /// The popup is mounted: on its way in, up, or on its way out.
    pub open: bool,
    /// It was closed and is on its way out.
    pub closing: bool,
    rise: Option<M3Motion>,
}

impl PopupMotion {
    /// Mount the popup and start its way in.
    pub(super) fn show(&mut self, now_ms: f64) {
        self.open = true;
        self.closing = false;
        let mut rise = M3Motion::bouncy(0.0, now_ms);
        rise.set_target(1.0, now_ms);
        self.rise = Some(rise);
    }

    /// Start the popup's way out. The tick unmounts it once the spring
    /// settles.
    pub(super) fn hide(&mut self, now_ms: f64) {
        if !self.open {
            return;
        }
        self.closing = true;
        if let Some(rise) = self.rise.as_mut() {
            rise.set_target(0.0, now_ms);
        }
    }

    /// Sample the rise, and unmount a popup whose exit has played. True
    /// while the popup moves or just left — the caller keeps frames
    /// coming.
    pub(super) fn tick(&mut self, now_ms: f64) -> bool {
        if !self.open {
            return false;
        }
        let Some(rise) = self.rise.as_mut() else {
            return false;
        };
        let _ = rise.sample(now_ms);
        if self.closing && rise.is_settled() {
            self.open = false;
            self.closing = false;
            return true;
        }
        !rise.is_settled()
    }

    /// Where the popup is on its way: 0 below and transparent, 1 in
    /// place. The raw spring value — it overshoots past 1.0 as the popup
    /// lands, which is the bounce.
    pub(super) fn at(&mut self, now_ms: f64) -> f32 {
        self.rise.as_mut().map_or(1.0, |rise| rise.sample(now_ms))
    }
}

/// The popup's state.
#[derive(Debug)]
pub(super) struct UpdatePopup {
    /// The popup's way in and out ([`PopupMotion`]): mounted while `open`.
    pub motion: PopupMotion,
    pub page: Page,
    /// The channel being read — the launcher's effective channel when
    /// the popup opened.
    pub channel: crate::launcher::update::UpdateChannel,
    /// Every release the channel publishes, in the page's order.
    pub releases: Vec<crate::launcher::update::UpdateRelease>,
    /// The selected card's verid — the target of "Update to selected
    /// version".
    pub selected: Option<u64>,
    /// Why the last check failed, if it did.
    pub error: Option<String>,
    /// The update being installed, when one is.
    pub target: Option<crate::launcher::update::UpdateRelease>,
    /// The download page's progress.
    pub download: DownloadState,
    /// When the current page appeared — the entrance animations count
    /// from here.
    pub entered_ms: f64,
    /// Bumped on every page change so the one-shot entrances replay.
    pub generation: u64,
    /// The Update ▾ dropdown, open.
    pub menu_open: bool,
    /// The Refresh icon's spin: running while a check is in flight, then
    /// easing to a stop.
    pub refresh_spin: RefreshSpin,
    /// The slide-over reading a release's notes, when open.
    pub notes: Option<NotesView>,
    /// When the slide-over started closing — it slides out to the right
    /// and fades for `NOTES_EXIT_MS` before it leaves the tree.
    pub notes_closing_ms: Option<f64>,
    /// The running download's progress cell, read every frame.
    pub progress: Option<std::sync::Arc<std::sync::Mutex<(u64, u64)>>>,
}

/// Which of a release's two texts the slide-over shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// The release's `patches.md` asset, fetched and shown as Markdown.
    PatchNotes,
    /// The release's own notes (its GitHub body), shown as Markdown.
    Notice,
}

impl NoteKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::PatchNotes => "Patch Notes",
            Self::Notice => "Notice",
        }
    }
}

/// The notes slide-over for one release.
#[derive(Clone, Debug, PartialEq)]
pub struct NotesView {
    pub kind: NoteKind,
    /// The release being read.
    pub verid: u64,
    /// The release's version string, for the title.
    pub version: String,
    /// The Markdown once it is in hand. `None` while loading, and for a
    /// Notice the release never wrote.
    pub markdown: Option<String>,
    /// The patch notes are being downloaded.
    pub loading: bool,
    /// Why the patch notes could not be read.
    pub error: Option<String>,
    /// When the slide-over opened — its entrance counts from here.
    pub opened_ms: f64,
}

impl NotesView {
    /// The Notice of a release: its GitHub notes, in hand at once.
    pub fn notice(release: &crate::launcher::update::UpdateRelease) -> Self {
        Self {
            kind: NoteKind::Notice,
            verid: release.verid,
            version: release.version.clone(),
            markdown: release.notice().map(str::to_string),
            loading: false,
            error: None,
            opened_ms: 0.0,
        }
    }

    /// The Patch Notes of a release: nothing in hand yet, a download in
    /// flight.
    pub fn patch_notes(release: &crate::launcher::update::UpdateRelease) -> Self {
        Self {
            kind: NoteKind::PatchNotes,
            verid: release.verid,
            version: release.version.clone(),
            markdown: None,
            loading: true,
            error: None,
            opened_ms: 0.0,
        }
    }

    /// The slide-over's title: "Patch Notes — 0.1.2 Beta 3 (6)".
    pub fn title(&self) -> String {
        format!("{} — {} ({})", self.kind.label(), self.version, self.verid)
    }

    /// What to say when there is nothing to show: a Notice the release
    /// never wrote, or patch notes it never published.
    pub fn empty_message(&self) -> String {
        match self.kind {
            NoteKind::PatchNotes => "This release published no patch notes.".to_string(),
            NoteKind::Notice => "This release published no notice.".to_string(),
        }
    }

    /// The download failed: a 404 is "not published", anything else is
    /// the network's own message.
    pub fn failed(&mut self, error: String) {
        self.loading = false;
        self.error = Some(if error.contains("404") {
            self.empty_message()
        } else {
            error
        });
    }
}

/// The download page's progress through the payload.
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadState {
    Idle,
    /// Bytes transferred so far and the artifact's size (0 = unknown yet).
    Running {
        done: u64,
        total: u64,
    },
    /// The payload is on disk, ready for the updater.
    Done {
        path: std::path::PathBuf,
    },
    /// Why the download failed.
    Failed(String),
}

impl DownloadState {
    /// The fraction downloaded, when the size is known.
    pub fn fraction(&self) -> Option<f32> {
        match self {
            Self::Running { done, total } if *total > 0 => {
                Some((*done as f32 / *total as f32).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }
}

/// A byte count for people: "742 KB", "48.1 MB", "1.2 GB".
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * KB;
    const GB: f64 = MB * KB;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1} GB", bytes / GB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.0} KB", bytes / KB)
    } else {
        format!("{bytes} B")
    }
}

/// The Refresh icon's spin. While a check runs the icon turns at a steady
/// rate; when the check lands it eases on to the next whole turn and stops,
/// so the arrow never freezes mid-way round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefreshSpin {
    /// When the running (or last) check started.
    pub started_ms: f64,
    /// When it landed — the spin settles from here.
    pub finished_ms: Option<f64>,
}

/// One turn of the Refresh icon while a check runs.
pub const SPIN_TURN_MS: f64 = 720.0;
/// How long the spin takes to ease to a stop after the check lands.
pub const SPIN_SETTLE_MS: f64 = 360.0;

impl RefreshSpin {
    /// No check has run: the arrow rests.
    pub const IDLE: Self = Self {
        started_ms: 0.0,
        finished_ms: None,
    };

    pub fn start(now_ms: f64) -> Self {
        Self {
            started_ms: now_ms,
            finished_ms: None,
        }
    }

    /// The check landed (or failed): settle from wherever the arrow is.
    pub fn finish(&mut self, now_ms: f64) {
        if self.finished_ms.is_none() && self.started_ms > 0.0 {
            self.finished_ms = Some(now_ms);
        }
    }

    /// A check is in flight.
    pub fn running(&self) -> bool {
        self.started_ms > 0.0 && self.finished_ms.is_none()
    }

    /// The angle the arrow is drawn at, in degrees (any size; a whole
    /// number of turns is the resting look).
    pub fn angle(&self, now_ms: f64) -> f32 {
        let travelled = |t: f64| 360.0 * ((t - self.started_ms) / SPIN_TURN_MS).max(0.0);
        match (self.started_ms, self.finished_ms) {
            (0.0, _) => 0.0,
            (_, None) => travelled(now_ms) as f32,
            (_, Some(fin)) => {
                let from = travelled(fin);
                let to = (from / 360.0).ceil() * 360.0;
                let t = ((now_ms - fin) / SPIN_SETTLE_MS).clamp(0.0, 1.0);
                // Standard decelerate: fast at first, slowing into rest.
                let eased = 1.0 - (1.0 - t).powi(3);
                (from + (to - from) * eased) as f32
            }
        }
    }

    /// Whether the arrow still moves at `now_ms` (frames must keep coming).
    pub fn moving(&self, now_ms: f64) -> bool {
        match (self.started_ms, self.finished_ms) {
            (0.0, _) => false,
            (_, None) => true,
            (_, Some(fin)) => now_ms - fin < SPIN_SETTLE_MS,
        }
    }
}

impl Default for UpdatePopup {
    fn default() -> Self {
        Self {
            motion: PopupMotion::default(),
            page: Page::Checking,
            channel: crate::launcher::update::UpdateChannel::Release,
            releases: Vec::new(),
            selected: None,
            error: None,
            target: None,
            download: DownloadState::Idle,
            entered_ms: 0.0,
            generation: 0,
            menu_open: false,
            refresh_spin: RefreshSpin::IDLE,
            notes: None,
            notes_closing_ms: None,
            progress: None,
        }
    }
}

impl UpdatePopup {
    /// The newest release the channel publishes (the highest verid).
    pub fn latest(&self) -> Option<&crate::launcher::update::UpdateRelease> {
        self.releases.iter().max_by_key(|r| r.verid)
    }

    /// The selected card's release.
    pub fn selected_release(&self) -> Option<&crate::launcher::update::UpdateRelease> {
        let selected = self.selected?;
        self.releases.iter().find(|r| r.verid == selected)
    }

    /// Whether `release` is the build running right now — same track
    /// number on the same channel. A Release build's number means
    /// nothing on the Beta line and vice versa.
    pub fn is_installed(&self, release: &crate::launcher::update::UpdateRelease) -> bool {
        self.channel.is_beta() == crate::version::is_beta()
            && release.verid == crate::version::verid()
    }

    /// Whether `release` is newer than the running build — only on the
    /// build's own channel (a channel switch is never an "update").
    pub fn is_update(&self, release: &crate::launcher::update::UpdateRelease) -> bool {
        self.channel.is_beta() == crate::version::is_beta()
            && release.verid > crate::version::verid()
    }

    /// Page 1's headline: "Checking Releases of Release" / "… of Beta".
    pub fn checking_headline(&self) -> String {
        format!("Checking Releases of {}", self.channel.label())
    }

    /// Move to `page` and restart its entrance animations.
    pub fn enter(&mut self, page: Page, now_ms: f64) {
        if self.page != page {
            self.generation += 1;
        }
        self.page = page;
        self.entered_ms = now_ms;
        self.menu_open = false;
    }

    /// The releases newest first — the list's order.
    pub fn releases_newest_first(&self) -> Vec<&crate::launcher::update::UpdateRelease> {
        let mut releases: Vec<_> = self.releases.iter().collect();
        releases.sort_by(|a, b| b.verid.cmp(&a.verid));
        releases
    }
}

/// A card's status line: what this release is to the running build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardStatus {
    /// The build running right now.
    Installed,
    /// Newer than the running build.
    Update,
    /// Older than the running build.
    Older,
    /// On another channel — no comparison.
    OtherChannel,
}

impl UpdatePopup {
    pub fn status(&self, release: &crate::launcher::update::UpdateRelease) -> CardStatus {
        if self.is_installed(release) {
            CardStatus::Installed
        } else if self.channel.is_beta() != crate::version::is_beta() {
            CardStatus::OtherChannel
        } else if self.is_update(release) {
            CardStatus::Update
        } else {
            CardStatus::Older
        }
    }
}

// ─── Actions ───────────────────────────────────────────────────────────────

impl JavaClientView {
    /// Open the popup on its first page and read the channel's releases.
    pub(super) fn open_update_popup(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.update_popup.channel = self.update_channel();
        self.update_popup.releases.clear();
        self.update_popup.selected = None;
        self.update_popup.error = None;
        self.update_popup.target = None;
        self.update_popup.notes = None;
        self.update_popup.download = DownloadState::Idle;
        self.update_popup.progress = None;
        self.update_popup.refresh_spin = RefreshSpin::IDLE;
        self.update_popup.motion.show(now);
        self.update_popup.enter(Page::Checking, now);
        self.update_popup_check(cx);
    }

    pub(super) fn close_update_popup(&mut self, cx: &mut Context<Self>) {
        // The popup sinks back with what it shows; what it holds (the
        // releases, the notes, a download) is dropped when it has left,
        // and the next opening starts clean.
        let now = self.now_ms();
        self.update_popup.motion.hide(now);
        self.update_popup.menu_open = false;
        cx.notify();
    }

    /// What the popup leaves behind once it is out of the tree.
    pub(super) fn forget_update_popup(&mut self) {
        self.update_popup.notes = None;
        self.update_popup.notes_closing_ms = None;
        // A download still running is dropped when it lands (the guard in
        // the download task).
        self.update_popup.download = DownloadState::Idle;
        self.update_popup.progress = None;
        self.update_popup.refresh_spin = RefreshSpin::IDLE;
    }

    /// Open a release's notes in the slide-over. The Notice is already in
    /// the release; the Patch Notes are downloaded from the release's
    /// `patches.md`.
    pub(super) fn open_note(&mut self, kind: NoteKind, verid: u64, cx: &mut Context<Self>) {
        let Some(release) = self.update_popup.releases.iter().find(|r| r.verid == verid) else {
            return;
        };
        self.update_popup.menu_open = false;
        self.update_popup.notes_closing_ms = None;
        match kind {
            NoteKind::Notice => {
                let mut notes = NotesView::notice(release);
                notes.opened_ms = self.now_ms();
                self.update_popup.notes = Some(notes);
                cx.notify();
            }
            NoteKind::PatchNotes => {
                let mut notes = NotesView::patch_notes(release);
                notes.opened_ms = self.now_ms();
                self.update_popup.notes = Some(notes);
                self.fetch_patch_notes(release.clone(), cx);
            }
        }
    }

    /// Download a release's patch notes into the open slide-over.
    fn fetch_patch_notes(
        &mut self,
        release: crate::launcher::update::UpdateRelease,
        cx: &mut Context<Self>,
    ) {
        let url = release.patches_notes_url(self.update_popup.channel);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { crate::launcher::update::fetch_text_blocking(&url) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(notes) = this
                    .update_popup
                    .notes
                    .as_mut()
                    .filter(|n| n.verid == release.verid)
                {
                    match text {
                        Ok(markdown) => {
                            notes.loading = false;
                            notes.markdown = Some(markdown);
                            notes.error = None;
                        }
                        Err(error) => notes.failed(format!("{error:#}")),
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Close the slide-over — back to the list.
    pub(super) fn close_notes(&mut self, cx: &mut Context<Self>) {
        // The slide-over leaves on its own once its exit has played.
        if self.update_popup.notes.is_some() {
            self.update_popup.notes_closing_ms = Some(self.now_ms());
        }
        cx.notify();
    }

    /// Try the patch notes download again.
    pub(super) fn retry_notes(&mut self, cx: &mut Context<Self>) {
        if let Some(notes) = self.update_popup.notes.clone() {
            if let Some(release) = self
                .update_popup
                .releases
                .iter()
                .find(|r| r.verid == notes.verid)
            {
                let mut notes = NotesView::patch_notes(release);
                notes.opened_ms = self.now_ms();
                self.update_popup.notes = Some(notes);
                self.fetch_patch_notes(release.clone(), cx);
            }
        }
    }

    /// Read the channel's release page; the list follows when it lands.
    pub(super) fn update_popup_check(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        // Refreshing with the list already on screen keeps it there: the
        // arrow spins and a running line slides under the list, instead of
        // the page flicking back to "Checking" and forth again. The first
        // open (no releases yet) shows the Checking page as before.
        let keeps_list =
            self.update_popup.page == Page::List && !self.update_popup.releases.is_empty();
        if !keeps_list {
            self.update_popup.enter(Page::Checking, now);
        } else {
            self.update_popup.menu_open = false;
        }
        self.update_popup.error = None;
        self.update_popup.notes = None;
        self.update_popup.refresh_spin = RefreshSpin::start(now);
        cx.notify();
        let channel = self.update_popup.channel;
        cx.spawn(async move |this, cx| {
            // reqwest futures need a live Tokio reactor at poll time; GPUI's
            // executors are smol-based, so the blocking twin runs on the
            // background executor (the Settings check's own pattern).
            let index = cx
                .background_executor()
                .spawn(async move { crate::launcher::update::fetch_index_blocking(channel) })
                .await;
            this.update(cx, |this, cx| {
                let now = this.now_ms();
                this.update_popup.refresh_spin.finish(now);
                match index {
                    Ok(index) => {
                        this.update_popup.releases = index.releases;
                        this.update_popup.selected = None;
                        this.update_popup.error = None;
                        this.update_popup.enter(Page::List, now);
                        // Remember the check for the Settings page's facts.
                        let latest = this
                            .update_popup
                            .latest()
                            .map(|r| (r.verid, r.version.clone(), r.date_added.clone()));
                        if let Some((verid, version, date)) = latest {
                            this.settings.update.latest = Some(version.clone());
                            this.settings.update.latest_verid = Some(verid);
                            this.settings.update.release_date = date.clone();
                            this.settings.update.releases = this.update_popup.releases.clone();
                            this.settings.data.updater.last_check =
                                Some(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
                            this.settings.data.updater.known_latest = Some(version);
                            this.settings.data.updater.known_latest_verid = Some(verid);
                            this.settings.data.updater.known_release_date = date;
                            let _ = crate::launcher::data::save_settings(&this.settings.data);
                        }
                    }
                    Err(error) => {
                        this.update_popup.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Select a card — the target of "Update to selected version".
    pub(super) fn update_popup_pick(&mut self, verid: u64, cx: &mut Context<Self>) {
        self.update_popup.selected = (self.update_popup.selected != Some(verid)).then_some(verid);
        cx.notify();
    }

    pub(super) fn update_popup_toggle_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.update_popup.menu_open = open;
        cx.notify();
    }

    /// Install a release: the newest (`None`) or a selected one. The
    /// popup downloads the payload itself on its download page, then
    /// hands the ready file to the updater and quits so it can swap it in.
    pub(super) fn update_popup_install(&mut self, verid: Option<u64>, cx: &mut Context<Self>) {
        // "Update to selected version" names the selected card; a verid
        // that is not the selection (a stale menu click) falls back to
        // the card with that number.
        let target = match verid {
            Some(verid) => self
                .update_popup
                .selected_release()
                .filter(|r| r.verid == verid)
                .or_else(|| self.update_popup.releases.iter().find(|r| r.verid == verid))
                .cloned(),
            None => self.update_popup.latest().cloned(),
        };
        let Some(target) = target else {
            return;
        };
        self.update_popup.target = Some(target.clone());
        self.update_popup.notes = None;
        self.update_popup.download = DownloadState::Running { done: 0, total: 0 };
        self.update_popup.enter(Page::Downloading, self.now_ms());
        cx.notify();

        // The platform's artifact out of the release's family.
        let Some(url) = crate::launcher::update::artifact_for(&target) else {
            self.update_popup.download = DownloadState::Failed(format!(
                "The FolaMC {} release ships no file for this platform — install it from {}.",
                target.version,
                self.update_popup.channel.releases_page_url()
            ));
            cx.notify();
            return;
        };

        // Progress flows through a shared cell the page reads every frame
        // (the frame loop keeps frames coming while the download runs).
        let progress = std::sync::Arc::new(std::sync::Mutex::new((0u64, 0u64)));
        let progress_for_download = progress.clone();
        let verid = target.verid;
        let version = target.version.clone();
        cx.spawn(async move |this, cx| {
            let downloaded = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::update::download_update_blocking(&url, &|done, total| {
                        if let Ok(mut cell) = progress_for_download.lock() {
                            *cell = (done, total);
                        }
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                // The popup may have moved on (Back) while the download
                // ran; a finished download for another target is dropped.
                if !this.update_popup.motion.open
                    || this.update_popup.motion.closing
                    || this.update_popup.target.as_ref().map(|t| t.verid) != Some(verid)
                    || this.update_popup.page != Page::Downloading
                {
                    if let Ok(path) = &downloaded {
                        let _ = std::fs::remove_file(path);
                    }
                    return;
                }
                match downloaded {
                    Ok(path) => {
                        this.update_popup.download = DownloadState::Done { path: path.clone() };
                        this.finish_update_download(&path, verid, &version, cx);
                    }
                    Err(error) => {
                        this.update_popup.download = DownloadState::Failed(format!("{error:#}"));
                    }
                }
                cx.notify();
            })
        })
        .detach();
        self.update_popup.progress = Some(progress);
    }

    /// The payload is on disk: write update.info pointing at it and start
    /// the updater, which swaps it in without downloading again.
    fn finish_update_download(
        &mut self,
        payload: &std::path::Path,
        verid: u64,
        version: &str,
        cx: &mut Context<Self>,
    ) {
        let install_dir = match crate::launcher::update::install_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.update_popup.download = DownloadState::Failed(format!(
                    "Could not resolve the FolaMC install folder: {error:#}"
                ));
                return;
            }
        };
        let info = crate::launcher::update::UpdateInfo {
            // Part 3's updater reads this and skips its own download.
            payload_path: Some(payload.to_path_buf()),
            curr_version_id: crate::version::verid(),
            curr_version: crate::version::version(),
            installed_date: self
                .settings
                .data
                .updater
                .installed_date
                .clone()
                .unwrap_or_default(),
            update_version_id: verid,
            update_version: version.to_string(),
            channel: self.update_popup.channel,
        };
        if let Err(error) = self.hand_off_to_updater(&install_dir, &info, cx) {
            self.update_popup.download = DownloadState::Failed(error);
        }
    }

    /// Write `update.info` beside the updater and start it; the launcher
    /// then quits so its files can be replaced. Shared by the popup and
    /// the Settings page's channel switches.
    pub(super) fn hand_off_to_updater(
        &mut self,
        install_dir: &std::path::Path,
        info: &crate::launcher::update::UpdateInfo,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        crate::launcher::update::write_update_info(install_dir, info)
            .map_err(|e| format!("Could not write update.info: {e:#}"))?;

        // The bundled updater's name: an AppImage install ships
        // `updater.appimage` beside `folamc.appimage`; a plain binary
        // install (the platform zip, a dev build) ships `updater`.
        let updater = if cfg!(target_os = "windows") {
            install_dir.join("updater.exe")
        } else if std::env::var("APPIMAGE").is_ok() {
            install_dir.join("updater.appimage")
        } else {
            install_dir.join("updater")
        };
        match std::process::Command::new(&updater)
            .current_dir(install_dir)
            .spawn()
        {
            Ok(_child) => {
                tracing::info!(
                    "updater started ({}) — quitting so it can replace this install",
                    updater.display()
                );
                // The updater's dialog takes over; this process must exit
                // so its binaries can be replaced.
                cx.quit();
                Ok(())
            }
            Err(e) => Err(format!(
                "Could not start the updater at {}: {e} — install the update from the {} release page ({}).",
                updater.display(),
                info.channel.repo_name(),
                info.channel.releases_page_url()
            )),
        }
    }
}

// ─── Rendering ─────────────────────────────────────────────────────────────

/// The Update menu's width: its longest label ("Update to selected version")
/// with room for the leading icon and the trailing check.
pub const UPDATE_MENU_WIDTH: f32 = 320.0;

/// The page entrance: slides in from the right and fades up on the fast
/// expressive spring, the overshoot giving it a small recoil.
/// How tall the popup's scroll areas (the list, the notes) may be: the
/// window under the popup's headline, its navbar and the margins around
/// it — and never more than a comfortable reading height.
fn popup_room(window: &Window) -> f32 {
    (f32::from(window.viewport_size().height) - 340.0).clamp(240.0, 600.0)
}

/// The page entrance, as the popup's pages share it.

fn page_enter(page: Page, generation: u64, el: Div) -> AnyElement {
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
        .with_easing(folamc_ui_kit::xml::motion::easing(token));
    el.id(SharedString::from(format!(
        "java-update-page-{}-{generation}",
        page.index()
    )))
    .with_animation("java-update-page-enter", anim, |el, delta| {
        el.opacity(delta.clamp(0.0, 1.0))
            .ml(px(28.0 * (1.0 - delta)))
    })
    .into_any_element()
}

/// A card's entrance: a beat behind the page, then it rises in on the
/// bouncy spring. `step` staggers the cards (40 ms each, capped).
fn card_enter(verid: u64, generation: u64, step: usize, el: impl IntoElement) -> AnyElement {
    const STEP_MS: u64 = 40;
    const MAX_STEPS: u64 = 6;
    let delay = (step as u64).min(MAX_STEPS) * STEP_MS;
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
    let anim =
        gpui_kit::Animation::new(std::time::Duration::from_millis(delay + token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
    let gate = (delay as f32 / (delay + token.duration_ms) as f32).clamp(0.0, 0.9);
    div()
        .id(SharedString::from(format!(
            "java-update-card-{verid}-{generation}"
        )))
        .with_animation("java-update-card-enter", anim, move |el, delta| {
            let grown = if gate > 0.0 {
                (delta - gate) / (1.0 - gate)
            } else {
                delta
            };
            el.opacity(grown.clamp(0.0, 1.0))
                .mt(px(16.0 * (1.0 - grown.max(0.0))))
        })
        .child(el)
        .into_any_element()
}

impl JavaClientView {
    pub(super) fn render_update_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let now = self.now_ms();
        // The facts the navbar needs, copied out before the page renderers
        // take `&mut self`.
        // The notes slide-over leaves once its exit has played.
        if let Some(since) = self.update_popup.notes_closing_ms {
            if now - since >= NOTES_EXIT_MS as f64 {
                self.update_popup.notes = None;
                self.update_popup.notes_closing_ms = None;
            }
        }
        let (page, generation, selected, menu_open, has_releases, notes_open) = {
            let popup = &self.update_popup;
            (
                popup.page,
                popup.generation,
                popup.selected,
                popup.menu_open,
                !popup.releases.is_empty(),
                popup.notes.is_some(),
            )
        };
        let headline: SharedString = match &self.update_popup.notes {
            Some(notes) => notes.title().into(),
            None => match page {
                Page::Checking => self.update_popup.checking_headline().into(),
                Page::List => format!("Updates — {}", self.update_popup.channel.label()).into(),
                Page::Downloading => "Installing the update".into(),
            },
        };

        // The body: the notes slide-over when it is open, else the page.
        let body: AnyElement = if notes_open {
            self.render_update_popup_notes(window, generation, now, cx)
        } else {
            match page {
                Page::Checking => self.render_update_popup_checking(now, cx),
                Page::List => self.render_update_popup_list(window, generation, now, cx),
                Page::Downloading => self.render_update_popup_downloading(generation, now, cx),
            }
        };

        // The navbar along the bottom: Back · Refresh · … · Update ▾.
        // Refresh: the arrow turns while the check runs (the spin's clock
        // is the popup's own), so the click has a visible consequence.
        let spin_angle = self.update_popup.refresh_spin.angle(now) % 360.0;
        let mut refresh = material_button("java-update-refresh", ButtonVariant::Text)
            .icon(button_icon("refresh").rotate(spin_angle.to_radians()))
            .child("Refresh");
        refresh = refresh.on_click(cx.listener(|this, _, _, cx| this.update_popup_check(cx)));

        // "Update" always installs the newest release the list shows.
        let mut update = material_button("java-update-install-latest", ButtonVariant::Filled)
            .icon(button_icon("system_update_alt"))
            .child("Update")
            .disabled(!has_releases);
        update = update.on_click(cx.listener(|this, _, _, cx| this.update_popup_install(None, cx)));
        // The dropdown beside "Update": the controlled MenuPopup the
        // Settings menus use, anchored to a caret button.
        let latest_selected = selected.is_none();
        let items = vec![
            menu_item(
                "Update to latest",
                "download",
                latest_selected,
                &view,
                |this, _, cx| this.update_popup_install(None, cx),
            ),
            menu_item(
                "Update to selected version",
                "check_circle",
                !latest_selected,
                &view,
                |this, _, cx| this.update_popup_install(this.update_popup.selected, cx),
            ),
        ];
        // The caret turns half a round while the menu is open (the split
        // button's motion), on the kit's fast spatial spring.
        let caret_id: ElementId = "java-update-popup-caret".into();
        let caret_turns = gpui_kit_material::motion::token_value(
            (caret_id, "caret-turns"),
            if menu_open { 0.5 } else { 0.0 },
            gpui_kit_material::motion::MotionToken::FastSpatial,
            window,
            cx,
        );
        let caret = material_button("java-update-menu-caret", ButtonVariant::Tonal)
            .icon(button_icon("expand_more").rotate(caret_turns * std::f32::consts::TAU))
            .disabled(!has_releases);
        // Wide enough for "Update to selected version" beside its icon and
        // check: the kit's 200 px default cut the label to "Update to Selected
        // Ve..".
        let dropdown = MenuPopup::new(
            "java-update-popup-menu",
            caret,
            MaterialMenu::new("java-update-popup-menu-items")
                .width(UPDATE_MENU_WIDTH)
                .items(items),
        )
        .open(menu_open)
        .on_open_change(cx.listener(|this, open: &bool, _, cx| {
            this.update_popup_toggle_menu(*open, cx);
        }));

        // Back leaves the notes slide-over first, then the popup.
        let mut back = material_button("java-update-back", ButtonVariant::Text)
            .icon(button_icon("arrow_back"))
            .child("Back");
        back = back.on_click(cx.listener(|this, _, _, cx| {
            if this.update_popup.notes.is_some() {
                this.close_notes(cx);
            } else {
                this.close_update_popup(cx);
            }
        }));
        let navbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(back)
            .child(div().flex_1())
            .child(refresh)
            .child(update)
            .child(dropdown);

        let dialog = MaterialDialog::new("java-update-popup")
            .size(DialogSize::Large)
            .width(POPUP_WIDTH)
            .headline(headline)
            .close_button("Close")
            .content(dialog_content(body))
            .action(navbar)
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_update_popup(cx));
                }
            });

        // The popup's own layer (the kit's modal, mounted already open,
        // pops in dead): the scrim fades with the popup and the surface
        // rises from below on the bouncy spring — landing with a small
        // overshoot — and sinks back the same way as it closes. The
        // launcher, and the Settings page under it, stay mounted.
        let at = self.update_popup.motion.at(now);
        let scrim = div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .bg(color(ColorRole::SCRIM).opacity(0.32 * at.clamp(0.0, 1.0)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_update_popup(cx)),
            );
        div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(scrim)
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_move(|_, _, cx| cx.stop_propagation())
                    // Unclamped on purpose: the spring lands past 1.0 and
                    // settles back, which is the bounce.
                    .opacity(at.clamp(0.0, 1.0))
                    .mt(px(36.0 * (1.0 - at)))
                    .child(dialog),
            )
            .into_any_element()
    }

    /// Page 1: the running line under "Checking Releases of …".
    fn render_update_popup_checking(&mut self, now: f64, _cx: &mut Context<Self>) -> AnyElement {
        let channel = self.update_popup.channel;
        let error = self.update_popup.error.clone();
        page_enter(
            Page::Checking,
            self.update_popup.generation,
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(28.0))
                .child(role_icon("cloud_sync", 36.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(format!("Checking Releases of {}", channel.label())),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("Reading github.com/{} …", channel.repo())),
                )
                .child(div().w(px(320.0)).child(m3_linear_indicator(0.0, now)))
                .when_some(error, |el, error| {
                    el.child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ERROR))
                            .child(format!("Check failed: {error}")),
                    )
                }),
        )
    }

    /// Page 2: every release as a card, newest first.
    fn render_update_popup_list(
        &mut self,
        window: &mut Window,
        generation: u64,
        now: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let releases = self.update_popup.releases_newest_first();
        let latest_verid = self.update_popup.latest().map(|r| r.verid);
        let selected = self.update_popup.selected;
        // A refresh that kept the list on screen: the line runs under the
        // intro until the new list lands; a failed one says so in place.
        let refreshing = self.update_popup.refresh_spin.running();
        let refresh_error = self.update_popup.error.clone();
        let room = popup_room(window);
        let mut list = div().flex().flex_col().gap(px(10.0)).w_full().pb(px(4.0));
        for (step, release) in releases.into_iter().enumerate() {
            let verid = release.verid;
            let status = self.update_popup.status(release);
            let is_latest = Some(verid) == latest_verid;
            let is_selected = selected == Some(verid);
            let view = cx.entity().downgrade();
            let date = release.date_added.clone().unwrap_or_else(|| "—".into());
            // The card is the kit's M3 checked card: a 16% secondary layer
            // over the filled container and a secondary check-circle at the
            // top-end corner (MDC Android's checked card) — no hand-drawn
            // fill or border.
            let body = div()
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    // The row keeps the top-end corner clear for the
                    // check-circle (24 px at 8 px from the edge).
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .pr(px(20.0))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(release.version.clone()),
                        )
                        .child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("({})", release.verid)),
                        )
                        .child(div().flex_1())
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("Published {date}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .when(is_latest, |el| {
                            el.child(status_chip_text("Latest", ColorRole::PRIMARY))
                        })
                        .when(status == CardStatus::Installed, |el| {
                            el.child(status_chip_text("Installed", ColorRole::SECONDARY))
                        })
                        .when(status == CardStatus::Update, |el| {
                            el.child(status_chip_text("Update available", ColorRole::TERTIARY))
                        })
                        .when(status == CardStatus::Older, |el| {
                            el.child(status_chip_text(
                                "Older than this build",
                                ColorRole::OUTLINE,
                            ))
                        }),
                )
                // The Notice — the release's own notes — reads on the
                // card itself (three lines; a click opens all of it), the
                // way the card showed it before the buttons came.
                .when_some(release.notice(), |body, notice| {
                    body.child(
                        div()
                            .id(("java-update-notice", verid))
                            .cursor_pointer()
                            .rounded(px(12.0))
                            .p(px(12.0))
                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                            .hover(|el| el.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST).opacity(0.85)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_note(NoteKind::Notice, verid, cx);
                            }))
                            .child(
                                m3_type(div().line_clamp(3), TypeRole::BodyMedium)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(notice_text(notice)),
                            ),
                    )
                })
                // One button, at the end: the release's Patch Notes
                // (its patches.md). It is how older patch notes are read.
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .mt(px(2.0))
                        .child(
                            material_button(
                                ("java-update-notes-patches", verid),
                                ButtonVariant::Tonal,
                            )
                            .icon(button_icon("description"))
                            .child("Patch Notes")
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.open_note(NoteKind::PatchNotes, verid, cx);
                                },
                            )),
                        ),
                );
            let card = MaterialCard::new(("java-update-card", verid), CardVariant::Filled)
            .rounded(px(16.0))
            .selected(is_selected)
            .w_full()
            .accessibility_label(format!("FolaMC {} ({verid})", release.version))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.update_popup_pick(verid, cx));
            })
            .child(body);
            list = list.child(card_enter(verid, generation, step, card));
        }
        let content = div().flex().flex_col().gap(px(10.0)).w_full()
            .child(m3_type(div(), TypeRole::BodySmall).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(format!(
                "Every release on the {} channel. Click a card to select it; Update always installs the latest.",
                self.update_popup.channel.label()
            )))
            .when(refreshing, |el| {
                el.child(div().w(px(320.0)).child(m3_linear_indicator(0.0, now)))
            })
            .when_some(refresh_error, |el, error| {
                el.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ERROR))
                        .child(format!("Refresh failed: {error} — the list below is the last good one.")),
                )
            })
            .child(list);
        let scroll = div()
            .id("java-update-popup-scroll")
            .w_full()
            .max_h(px(room))
            .overflow_y_scroll()
            .child(dialog_content(content));
        page_enter(Page::List, generation, div().w_full().child(scroll))
    }

    /// Page 3: the payload downloading into the popup, then the updater
    /// taking over with the file ready.
    fn render_update_popup_downloading(
        &mut self,
        generation: u64,
        now: f64,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        // The download's progress, read from the shared cell every frame.
        if let Some(cell) = self.update_popup.progress.clone() {
            if let Ok((done, total)) = cell.lock().map(|c| *c) {
                if matches!(self.update_popup.download, DownloadState::Running { .. }) {
                    self.update_popup.download = DownloadState::Running { done, total };
                }
            }
        }
        let target = self.update_popup.target.clone();
        let name = match &target {
            Some(t) => format!("FolaMC {} ({})", t.version, t.verid),
            None => "the update".to_string(),
        };
        let column: Div = match self.update_popup.download.clone() {
            DownloadState::Running { done, total } => {
                let line = if total > 0 {
                    format!(
                        "{} of {} · {:.0}%",
                        format_bytes(done),
                        format_bytes(total),
                        100.0 * done as f32 / total as f32
                    )
                } else {
                    format!("{} downloaded", format_bytes(done))
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.0))
                    .py(px(28.0))
                    .child(role_icon("download", 36.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!("Downloading {name}")),
                    )
                    .child(div().w(px(360.0)).child(m3_linear_indicator(
                        self.update_popup.download.fraction().unwrap_or(0.0),
                        now,
                    )))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(line),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("The launcher then closes and the updater opens with the update ready to install."),
                    )
            }
            DownloadState::Done { .. } => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(28.0))
                .child(role_icon("check_circle", 36.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(format!("{name} downloaded")),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Starting the updater…"),
                ),
            DownloadState::Failed(error) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(28.0))
                .child(role_icon("error", 36.0, ColorRole::ERROR))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(format!("Could not download {name}")),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .text_center()
                        .child(error),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Press Back, then Refresh to try again."),
                ),
            DownloadState::Idle => div().flex().flex_col().items_center().py(px(28.0)).child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Preparing the download…"),
            ),
        };
        page_enter(Page::Downloading, generation, column)
    }
    fn render_update_popup_notes(
        &mut self,
        window: &mut Window,
        generation: u64,
        now: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(notes) = self.update_popup.notes.clone() else {
            return div().into_any_element();
        };
        let room = popup_room(window);
        let verid = notes.verid;
        let reading: AnyElement = if notes.loading {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .py(px(36.0))
                .child(role_icon("description", 32.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Downloading patches.md…"),
                )
                .child(div().w(px(280.0)).child(m3_linear_indicator(0.0, now)))
                .into_any_element()
        } else if let Some(error) = notes.error.clone() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .py(px(36.0))
                .child(role_icon("error", 32.0, ColorRole::ERROR))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(error),
                )
                .child(
                    material_button("java-update-notes-retry", ButtonVariant::Tonal)
                        .icon(button_icon("refresh"))
                        .child("Retry")
                        .on_click(cx.listener(|this, _, _, cx| this.retry_notes(cx))),
                )
                .into_any_element()
        } else if let Some(markdown) = notes.markdown.clone() {
            folamc_ui_kit::gui::markdown::render_markdown(&markdown)
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .py(px(36.0))
                .child(role_icon(
                    "description",
                    32.0,
                    ColorRole::ON_SURFACE_VARIANT,
                ))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(notes.empty_message()),
                )
                .into_any_element()
        };
        let scroll = div()
            .id(SharedString::from(format!(
                "java-update-notes-scroll-{verid}"
            )))
            .w_full()
            .max_h(px(room))
            .overflow_y_scroll()
            .child(dialog_content(reading));
        // The slide-over enters from the right on the fast spring; its
        // id carries the release and the page generation, so it replays
        // for every release opened. On the way out it travels back the
        // same way and fades, on the same curve, before it leaves.
        let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
        let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
        if let Some(since) = self.update_popup.notes_closing_ms {
            let t = ((now - since) / NOTES_EXIT_MS as f64).clamp(0.0, 1.0) as f32;
            let eased = 1.0 - folamc_ui_kit::xml::motion::easing(token)(t);
            return div()
                .w_full()
                .opacity(eased)
                .ml(px(32.0 * (1.0 - eased)))
                .child(scroll)
                .into_any_element();
        }
        div()
            .w_full()
            .id(SharedString::from(format!(
                "java-update-notes-{verid}-{generation}"
            )))
            .with_animation("java-update-notes-enter", anim, |el, delta| {
                el.opacity(delta.clamp(0.0, 1.0))
                    .ml(px(32.0 * (1.0 - delta)))
            })
            .child(scroll)
            .into_any_element()
    }
}

/// How long the notes slide-over takes to leave: the fast spatial token.
pub(super) const NOTES_EXIT_MS: u64 =
    folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL.duration_ms;

/// The Notice as the card previews it: Windows line endings read as
/// Markdown, and a notice that is only blank lines is no notice.
pub(super) fn notice_text(notice: &str) -> String {
    notice.replace("\r\n", "\n")
}

/// What the update button knows about the newest release of the channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UpdateReady {
    /// No check has run yet (or it failed): the button says "Check".
    Unknown,
    /// The newest release is this build.
    UpToDate,
    /// A release newer than this build exists.
    Available,
}

impl UpdateReady {
    /// The state for the verid the last check saw, against this build's.
    pub(super) fn of(known_verid: Option<u64>) -> Self {
        match known_verid {
            Some(latest) if latest > crate::version::verid() => Self::Available,
            Some(_) => Self::UpToDate,
            None => Self::Unknown,
        }
    }

    /// The chip at the end of the button: its text and its tone.
    fn chip(self) -> (&'static str, ColorRole) {
        match self {
            Self::Unknown => ("Check", ColorRole::ON_SECONDARY_CONTAINER),
            Self::UpToDate => ("Up to date", ColorRole::ON_SECONDARY_CONTAINER),
            Self::Available => ("Update available", ColorRole::ON_TERTIARY_CONTAINER),
        }
    }

    /// The glyph in the leading badge.
    fn glyph(self) -> &'static str {
        match self {
            Self::Unknown | Self::UpToDate => "system_update_alt",
            Self::Available => "cloud_download",
        }
    }
}

/// The update button of Settings ▸ Update: one filled, pill-shaped Material
/// 3 Expressive button — a tonal badge with the update glyph, the label in
/// the title type, and a status chip at the end that says what the newest
/// release means for this build (`UpdateReady`).
///
/// Motion: the chip and the glyph enter on the fast spatial spring each
/// time the state changes (the ids carry the state, so a new state replays
/// the entrance), and when an update is available the glyph turns a whole
/// round as it lands. The press itself is the kit's: ripple, state layer.
pub(super) fn render_update_button(
    id: &'static str,
    label: SharedString,
    ready: UpdateReady,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (chip_text, chip_ink) = ready.chip();
    let chip_bg = if ready == UpdateReady::Available {
        ColorRole::TERTIARY_CONTAINER
    } else {
        ColorRole::SECONDARY_CONTAINER
    };
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let enter = || {
        gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token))
    };
    let glyph_turns = if ready == UpdateReady::Available { 1.0 } else { 0.0 };
    let badge = div()
        .id(SharedString::from(format!("{id}-glyph-{ready:?}")))
        .size(px(40.0))
        .rounded_full()
        .bg(color(ColorRole::PRIMARY).opacity(0.14))
        .flex()
        .items_center()
        .justify_center()
        // The glyph is built inside the animation (an icon is the one
        // element that turns), so each frame carries the turned glyph.
        .with_animation("java-update-button-glyph", enter(), move |el, delta| {
            let d = delta.clamp(0.0, 1.0);
            el.opacity(d).child(
                role_icon(ready.glyph(), 22.0, ColorRole::PRIMARY)
                    .rotate(glyph_turns * (1.0 - d) * std::f32::consts::TAU),
            )
        });
    let chip = div()
        .id(SharedString::from(format!("{id}-chip-{ready:?}")))
        .px(px(10.0))
        .py(px(4.0))
        .rounded_full()
        .bg(color(chip_bg))
        .with_animation("java-update-button-chip", enter(), |el, delta| {
            let d = delta.clamp(0.0, 1.0);
            el.opacity(d).ml(px(12.0 * (1.0 - d)))
        })
        .child(
            m3_type(div(), TypeRole::LabelMedium)
                .text_color(color(chip_ink))
                .child(chip_text),
        );
    material_button(id, ButtonVariant::Filled)
        .rounded(px(28.0))
        .h(px(56.0))
        .pl(px(8.0))
        .pr(px(10.0))
        .gap(px(12.0))
        .child(badge)
        .child(
            m3_type(div(), TypeRole::TitleMedium)
                .text_color(color(ColorRole::ON_PRIMARY))
                .child(label),
        )
        .child(chip)
        .on_click(on_click)
        .into_any_element()
}

/// A small status chip for a card.
fn status_chip_text(label: &str, tone: ColorRole) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .bg(color(tone).opacity(0.16))
        .child(
            m3_type(div(), TypeRole::LabelMedium)
                .text_color(color(tone))
                .child(label.to_string()),
        )
}

#[cfg(test)]
mod tests {
    // No `use super::*` — see xml/render.rs for why.
    use super::{CardStatus, NoteKind, NotesView, Page, PopupMotion, UpdatePopup};
    use crate::launcher::update::{UpdateChannel, UpdateRelease};

    fn release(verid: u64) -> UpdateRelease {
        UpdateRelease {
            verid,
            version: format!("0.1.{verid}"),
            tag: format!("r{verid}"),
            date_added: None,
            body: String::new(),
            artifacts: Vec::new(),
        }
    }

    fn noted(verid: u64, body: &str) -> UpdateRelease {
        let mut r = release(verid);
        r.body = body.to_string();
        r
    }

    /// The popup rises on the bouncy spring — past its place, then back —
    /// rests without asking for frames, and sinks back out of the tree
    /// when closed.
    #[test]
    fn the_popup_rises_with_a_bounce_and_sinks_back_out() {
        let mut motion = PopupMotion::default();
        assert!(!motion.open && !motion.tick(0.0), "nothing is mounted");

        motion.show(1_000.0);
        assert!(motion.open && !motion.closing);
        assert!(motion.tick(1_016.0), "it is on its way up");
        let peak = (1_050..1_600)
            .step_by(16)
            .map(|t| motion.at(t as f64))
            .fold(0.0f32, f32::max);
        assert!(peak > 1.02, "the bouncy spring overshoots its place: {peak}");
        assert!((motion.at(3_000.0) - 1.0).abs() < 0.01, "it rests in place");
        assert!(!motion.tick(3_000.0), "a popup at rest asks for no frame");

        motion.hide(4_000.0);
        assert!(motion.open && motion.closing, "on its way out it is still mounted");
        assert!(motion.tick(4_016.0));
        assert!(motion.at(6_000.0) < 0.01, "it is back down");
        // The exit has played: it leaves the tree and says so once.
        assert!(motion.tick(6_000.0));
        assert!(!motion.open && !motion.closing);
        assert!(!motion.tick(6_016.0));

        // Closing a popup that is not up does nothing.
        motion.hide(7_000.0);
        assert!(!motion.open);
    }

    #[test]
    fn the_notice_is_the_release_s_own_notes() {
        let view = NotesView::notice(&noted(6, "## What changed\n\n- the running line"));
        assert_eq!(view.kind, NoteKind::Notice);
        assert!(!view.loading);
        assert_eq!(view.title(), "Notice — 0.1.6 (6)");
        assert_eq!(
            view.markdown.as_deref(),
            Some("## What changed\n\n- the running line")
        );
        // A release that wrote nothing has no notice — and says so.
        let blank = NotesView::notice(&noted(6, "  \n"));
        assert_eq!(blank.markdown, None);
        assert_eq!(blank.empty_message(), "This release published no notice.");
    }

    #[test]
    fn the_patch_notes_start_as_a_download_in_flight() {
        let view = NotesView::patch_notes(&noted(7, "ignored for patch notes"));
        assert_eq!(view.kind, NoteKind::PatchNotes);
        assert!(view.loading);
        assert_eq!(view.markdown, None);
        assert_eq!(view.title(), "Patch Notes — 0.1.7 (7)");
        assert_eq!(
            view.empty_message(),
            "This release published no patch notes."
        );
    }

    #[test]
    fn a_missing_patches_md_reads_as_not_published_and_other_errors_as_themselves() {
        let mut view = NotesView::patch_notes(&release(7));
        view.failed("the document at https://x/patches.md answered HTTP 404".to_string());
        assert!(!view.loading);
        assert_eq!(
            view.error.as_deref(),
            Some("This release published no patch notes.")
        );

        let mut view = NotesView::patch_notes(&release(7));
        view.failed("connection reset by peer".to_string());
        assert_eq!(view.error.as_deref(), Some("connection reset by peer"));
    }

    /// Byte counts read the way a downloader shows them — the unit
    /// follows the size, one decimal from MB up, none for KB.
    #[test]
    fn byte_counts_read_like_a_downloader() {
        assert_eq!(super::format_bytes(0), "0 B");
        assert_eq!(super::format_bytes(512), "512 B");
        assert_eq!(super::format_bytes(742 * 1024), "742 KB");
        assert_eq!(super::format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(super::format_bytes(1_500_000), "1.4 MB");
        assert_eq!(super::format_bytes(1024 * 1024 * 1024), "1.0 GB");
        assert_eq!(super::format_bytes(1_300_000_000), "1.2 GB");
        // The unit never overflows into a four-digit figure: 1023 KB is
        // still under an MB, 1024 KB is "1.0 MB".
        assert_eq!(super::format_bytes(1023 * 1024), "1023 KB");
        assert!(super::format_bytes(1023 * 1024).ends_with(" KB"));
    }

    /// The bar's fraction exists only while the size is known, and never
    /// leaves 0..=1 even if a server over-reports.
    #[test]
    fn the_download_fraction_needs_a_known_size_and_stays_in_range() {
        use super::DownloadState;
        assert_eq!(DownloadState::Idle.fraction(), None);
        assert_eq!(DownloadState::Failed("x".into()).fraction(), None);
        assert_eq!(
            DownloadState::Done {
                path: "/tmp/x".into()
            }
            .fraction(),
            None
        );
        // The size is not known until the first progress report.
        assert_eq!(
            DownloadState::Running { done: 0, total: 0 }.fraction(),
            None
        );
        assert_eq!(
            DownloadState::Running {
                done: 5_000_000,
                total: 0
            }
            .fraction(),
            None,
            "bytes without a size still have no fraction — the bar waits"
        );
        let quarter = DownloadState::Running {
            done: 25,
            total: 100,
        }
        .fraction()
        .unwrap();
        assert!((quarter - 0.25).abs() < 1e-6);
        assert_eq!(
            DownloadState::Running {
                done: 150,
                total: 100
            }
            .fraction(),
            Some(1.0),
            "over-reporting clamps to a full bar"
        );
    }

    /// A fresh popup carries no download and no progress cell; the
    /// states are plain values so Back can forget one without a thread.
    /// The card previews the Notice with Windows line endings read as
    /// Markdown, and the slide-over's exit lasts the fast spatial token.
    #[test]
    fn the_notice_preview_and_the_exit_duration() {
        assert_eq!(super::notice_text("First.\r\n\r\nSecond."), "First.\n\nSecond.");
        assert_eq!(super::notice_text("Plain"), "Plain");
        assert!(super::NOTES_EXIT_MS >= 150, "{}", super::NOTES_EXIT_MS);
    }

    /// The update button's chip follows the last check's verid against
    /// this build's: nothing checked, the same build, a newer release.
    #[test]
    fn the_update_button_state_follows_the_last_check() {
        use super::UpdateReady;
        assert_eq!(UpdateReady::of(None), UpdateReady::Unknown);
        let here = crate::version::verid();
        assert_eq!(UpdateReady::of(Some(here)), UpdateReady::UpToDate);
        assert_eq!(UpdateReady::of(Some(here + 1)), UpdateReady::Available);
        assert_eq!(UpdateReady::of(Some(here.saturating_sub(1))), UpdateReady::UpToDate);
        assert_eq!(UpdateReady::Available.chip().0, "Update available");
        assert_eq!(UpdateReady::UpToDate.chip().0, "Up to date");
        assert_eq!(UpdateReady::Unknown.chip().0, "Check");
    }

    #[test]
    fn a_fresh_popup_has_no_download_in_flight() {
        let popup = UpdatePopup::default();
        assert_eq!(popup.download, super::DownloadState::Idle);
        assert!(popup.progress.is_none());
        assert_eq!(popup.target, None);
    }

    /// While a check runs the Refresh arrow turns at a steady rate: a
    /// whole turn per SPIN_TURN_MS, from rest at the start.
    #[test]
    fn the_refresh_arrow_spins_while_a_check_runs() {
        let spin = super::RefreshSpin::start(1_000.0);
        assert!(spin.running());
        assert!(spin.moving(1_000.0));
        assert_eq!(spin.angle(1_000.0), 0.0);
        assert_eq!(spin.angle(1_000.0 + 360.0), 180.0);
        assert_eq!(spin.angle(1_000.0 + super::SPIN_TURN_MS), 360.0);
        assert_eq!(spin.angle(1_000.0 + 2.0 * super::SPIN_TURN_MS), 720.0);
        // Never before the start: a negative clock reads as rest.
        assert_eq!(spin.angle(500.0), 0.0);
    }

    /// When the check lands the arrow eases on to the next whole turn and
    /// stops there — it never freezes between turns, and it only moves
    /// for the settle window.
    #[test]
    fn the_refresh_arrow_eases_to_a_whole_turn_when_the_check_lands() {
        let mut spin = super::RefreshSpin::start(1_000.0);
        spin.finish(1_600.0);
        assert!(!spin.running());
        let landed = spin.angle(1_600.0);
        assert_eq!(landed, 300.0, "600 ms into a 720 ms turn");
        // Monotonic from where it was to the next whole turn…
        let mut last = landed;
        for step in 1..=8 {
            let at = 1_600.0 + step as f64 * (super::SPIN_SETTLE_MS / 8.0);
            let angle = spin.angle(at);
            assert!(angle >= last, "went backwards at {angle} after {last}");
            last = angle;
        }
        assert_eq!(last, 360.0, "settles on the next whole turn");
        // …and looks at rest once it has.
        assert_eq!(spin.angle(1_600.0 + super::SPIN_SETTLE_MS) % 360.0, 0.0);
        assert!(!spin.moving(1_600.0 + super::SPIN_SETTLE_MS));
        assert!(spin.moving(1_600.0 + super::SPIN_SETTLE_MS / 2.0));
        // Finishing again does not restart the settle.
        spin.finish(2_000.0);
        assert_eq!(spin.angle(2_000.0), 360.0);
        // A new check spins again from rest.
        let again = super::RefreshSpin::start(3_000.0);
        assert!(again.running());
        assert_eq!(again.angle(3_000.0), 0.0);
    }

    /// A popup that never checked has a still arrow, however late the clock.
    #[test]
    fn an_idle_spin_never_moves() {
        let spin = super::RefreshSpin::IDLE;
        assert!(!spin.running());
        assert!(!spin.moving(1.0e9));
        assert_eq!(spin.angle(1.0e9), 0.0);
        let mut finished_early = super::RefreshSpin::IDLE;
        finished_early.finish(50.0);
        assert!(!finished_early.moving(60.0));
        assert_eq!(finished_early.angle(60.0), 0.0);
    }

    #[test]
    fn the_newest_release_is_the_highest_verid_whatever_the_order() {
        let mut popup = UpdatePopup::default();
        popup.releases = vec![release(3), release(7), release(5)];
        assert_eq!(popup.latest().map(|r| r.verid), Some(7));
        assert_eq!(
            popup
                .releases_newest_first()
                .iter()
                .map(|r| r.verid)
                .collect::<Vec<_>>(),
            vec![7, 5, 3]
        );
        assert!(UpdatePopup::default().latest().is_none());
    }

    #[test]
    fn entering_a_new_page_restarts_the_entrances() {
        let mut popup = UpdatePopup::default();
        popup.enter(Page::Checking, 10.0);
        let generation = popup.generation;
        popup.enter(Page::List, 20.0);
        assert_eq!(popup.generation, generation + 1);
        assert_eq!(popup.entered_ms, 20.0);
        // Re-entering the same page keeps the generation (no replay)
        // but still resets the clock.
        popup.enter(Page::List, 30.0);
        assert_eq!(popup.generation, generation + 1);
        assert_eq!(popup.entered_ms, 30.0);
    }

    #[test]
    fn selection_toggles_and_resolves() {
        let mut popup = UpdatePopup::default();
        popup.releases = vec![release(4), release(6)];
        popup.selected = Some(6);
        assert_eq!(popup.selected_release().map(|r| r.verid), Some(6));
        popup.selected = Some(99);
        assert!(popup.selected_release().is_none());
    }

    #[test]
    fn the_headline_names_the_channel() {
        let mut popup = UpdatePopup::default();
        popup.channel = UpdateChannel::Release;
        assert_eq!(popup.checking_headline(), "Checking Releases of Release");
        popup.channel = UpdateChannel::Beta;
        assert_eq!(popup.checking_headline(), "Checking Releases of Beta");
    }

    /// Status against the running build: the test binary is an unbaked
    /// Release build (DEFAULT_VERSION / VERID from src/version.rs), so
    /// the installed card is the one whose verid equals `verid()`.
    #[test]
    fn cards_are_classified_against_the_running_build() {
        let mut popup = UpdatePopup::default();
        popup.channel = UpdateChannel::Release;
        let verid = crate::version::verid();
        let installed = release(verid);
        let newer = release(verid + 1);
        let older = release(verid.saturating_sub(1));
        if verid > 1 {
            assert_eq!(popup.status(&older), CardStatus::Older);
        }
        assert_eq!(popup.status(&installed), CardStatus::Installed);
        assert_eq!(popup.status(&newer), CardStatus::Update);
        assert!(popup.is_update(&newer));
        assert!(!popup.is_update(&installed));
    }
}
