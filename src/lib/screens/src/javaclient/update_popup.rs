//! The update popup — the launcher's whole update menu, as one popup.
//!
//! Three pages, each entering on the expressive shared-axis motion:
//!
//! 1. **Checking** — "Checking Releases of Release" (or Beta): the
//!    channel's release page is read under the Material 2 running line.
//! 2. **List** — every release the channel publishes, newest first, as a
//!    card on a timeline: its version, its track as a pill with the bare
//!    number, its
//!    date, and whether it is the installed build, an update, or the
//!    latest. The navbar reads Back · Refresh · Update ▾ (one split
//!    button) — "Update" always installs the newest release; the caret
//!    offers "Update to latest" and "Update to selected version" (a card
//!    is selected by clicking it).
//! 3. **Downloading** — the update is handed to the updater.
//!
//! The state lives on [`UpdatePopup`] (pure logic, testable without a
//! window); the rendering on `JavaClientView`, like every other screen.

use crate::scale::sx;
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
/// A popup that grows out of a control on screen (a Discover project, out
/// of the Install button that opened it) rides the same spring: 0 at the
/// control, 1 at the popup's own rect, and the same way back.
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

    /// True while the spring is at rest: the popup is in place, or home and
    /// about to leave the tree. Nothing has started it yet is rest too.
    pub(super) fn is_settled(&self) -> bool {
        self.rise.as_ref().is_none_or(M3Motion::is_settled)
    }

    /// Start the popup's way out. The tick unmounts it once the spring
    /// settles.
    pub(super) fn hide(&mut self, now_ms: f64) {
        if !self.open {
            return;
        }
        self.closing = true;
        if let Some(rise) = self.rise.as_mut() {
            // The way back starts at once (`M3Motion::depart`).
            rise.depart(0.0, now_ms);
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
    /// The Refresh icon's spin: running while a check is in flight, then
    /// easing to a stop.
    pub refresh_spin: RefreshSpin,
    /// The slide-over reading a release's notes, when open.
    pub notes: Option<NotesView>,
    /// What the session holds of the repository's NOTICE — the last
    /// download's text or failure, kept so the slide-over opens at once
    /// the second time. `None` until it is first asked for.
    pub notice: Option<Result<String, String>>,
    /// When the slide-over started closing — it slides out to the right
    /// and fades for `NOTES_EXIT_MS` before it leaves the tree.
    pub notes_closing_ms: Option<f64>,
    /// The running download's progress cell, read every frame.
    pub progress: Option<std::sync::Arc<std::sync::Mutex<(u64, u64)>>>,
}

/// Which document the slide-over shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// A release's `patches.md` — the file at its tag first, the release's
    /// asset as the second try — fetched and shown as Markdown.
    PatchNotes,
    /// The repository's NOTICE file — the third-party components and their
    /// licences — fetched from [`crate::launcher::update::NOTICE_URL`] and
    /// shown as the plain text it is. It belongs to no release: a release
    /// page's own body is never shown as the notice.
    Notice,
}

impl NoteKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::PatchNotes => "Patch Notes",
            Self::Notice => "Notice",
        }
    }

    /// What the page says while the document downloads.
    pub fn loading_message(self) -> &'static str {
        match self {
            Self::PatchNotes => "Downloading patches.md…",
            Self::Notice => "Downloading NOTICE…",
        }
    }
}

/// The notes slide-over for one document.
#[derive(Clone, Debug, PartialEq)]
pub struct NotesView {
    pub kind: NoteKind,
    /// The release whose patch notes are read — `None` for the Notice,
    /// which belongs to no release.
    pub verid: Option<u64>,
    /// The version the title names: the release's, or the running build's.
    pub version: String,
    /// Where the document downloads from — the address being read: a
    /// release's `patches.md` is first asked for as the file at its tag,
    /// then, when that fails, as the release's asset (`fallback`); the
    /// Notice reads [`crate::launcher::update::NOTICE_URL`]. Retry asks for
    /// it again.
    pub url: String,
    /// The second address of a release's patch notes — the release's
    /// `patches.md` ASSET, asked for once the file at the tag failed and
    /// let go as it is tried, so its result lands on `url`. `None` for the
    /// Notice, and once the asset has been tried too.
    pub fallback: Option<String>,
    /// The text once it is in hand — Markdown for patch notes, plain text
    /// for the Notice. `None` while loading and after a failure.
    pub text: Option<String>,
    /// The document is being downloaded.
    pub loading: bool,
    /// Why the document could not be read.
    pub error: Option<String>,
    /// When the slide-over opened — its entrance counts from here.
    pub opened_ms: f64,
}

impl NotesView {
    /// The Patch Notes of one version (a listed release, or the running
    /// build when its release is not listed): nothing in hand yet, a
    /// download in flight from the `patches.md` file at the version's tag
    /// (`url`), with the release's asset (`fallback`) as the second try.
    pub fn patch_notes(verid: u64, version: &str, url: String, fallback: Option<String>) -> Self {
        Self {
            kind: NoteKind::PatchNotes,
            verid: Some(verid),
            version: version.to_string(),
            url,
            fallback,
            text: None,
            loading: true,
            error: None,
            opened_ms: 0.0,
        }
    }

    /// The Notice, from what the session already holds of it
    /// ([`UpdatePopup::notice`]): a download in flight when it was never
    /// asked for, otherwise at once what the last download brought back.
    pub fn notice(cache: Option<&Result<String, String>>) -> Self {
        let (text, error) = match cache {
            Some(Ok(text)) => (Some(text.clone()), None),
            Some(Err(error)) => (None, Some(error.clone())),
            None => (None, None),
        };
        Self {
            kind: NoteKind::Notice,
            verid: None,
            version: String::new(),
            url: crate::launcher::update::NOTICE_URL.to_string(),
            fallback: None,
            text,
            loading: cache.is_none(),
            error,
            opened_ms: 0.0,
        }
    }

    /// The slide-over's title: "Patch Notes — 0.1.2 Beta 3 (6)", or
    /// "Notice".
    pub fn title(&self) -> String {
        match self.verid {
            Some(verid) => format!("{} — {} ({})", self.kind.label(), self.version, verid),
            None => self.kind.label().to_string(),
        }
    }

    /// What to say when there is nothing to show: patch notes a release
    /// never published, or a notice that is not there.
    pub fn empty_message(&self) -> String {
        match self.kind {
            NoteKind::PatchNotes => "This release published no patch notes.".to_string(),
            NoteKind::Notice => "The notice could not be found.".to_string(),
        }
    }

    /// The download failed on every address the document has: a 404 is
    /// "not published", anything else is the network's own message. Nothing
    /// stands in for the text — no patch notes are compiled into the build.
    pub fn failed(&mut self, error: String) {
        self.loading = false;
        let line = if error.contains("404") {
            self.empty_message()
        } else {
            error
        };
        self.error = Some(line);
        self.text = None;
    }

    /// The element-id stem of the slide-over: the release's number, or
    /// "notice".
    pub fn key(&self) -> String {
        self.verid
            .map_or_else(|| "notice".to_string(), |verid| verid.to_string())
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
            refresh_spin: RefreshSpin::IDLE,
            notes: None,
            notice: None,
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

    /// The running build's own release, when the loaded list carries it —
    /// the same track number on the build's own channel. On the other
    /// channel the same number is another version.
    pub fn installed_release(&self) -> Option<&crate::launcher::update::UpdateRelease> {
        self.releases.iter().find(|r| self.is_installed(r))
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
    }

    /// The releases newest first — the list's order.
    pub fn releases_newest_first(&self) -> Vec<&crate::launcher::update::UpdateRelease> {
        let mut releases: Vec<_> = self.releases.iter().collect();
        releases.sort_by(|a, b| b.verid.cmp(&a.verid));
        releases
    }

    /// A document's download landed on `url`, and the slide-over reading
    /// that address takes the result: the text, or the failure. A release's
    /// patch notes whose file at the tag failed still have the release's
    /// asset to ask for — the slide-over goes back to loading on that
    /// address, and it is returned for the caller to download. `None` when
    /// nothing is to be downloaded: the text is in, every address failed,
    /// or the slide-over is not reading `url` (a download that landed after
    /// the slide-over closed or moved to another document).
    pub fn notes_landed(&mut self, url: &str, text: Result<String, String>) -> Option<String> {
        let notes = self.notes.as_mut().filter(|notes| notes.url == url)?;
        match text {
            Ok(text) => {
                notes.loading = false;
                notes.text = Some(text);
                notes.error = None;
            }
            Err(error) => match notes.fallback.take() {
                // The second try: from now on the slide-over reads the
                // asset's address, so the asset's own result lands here.
                Some(fallback) => {
                    notes.url = fallback.clone();
                    notes.loading = true;
                    notes.text = None;
                    notes.error = None;
                    return Some(fallback);
                }
                None => notes.failed(error),
            },
        }
        None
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
        // The chevron's menu goes with the popup: no travel back into a
        // button that is on its way out.
        self.dismiss_suck_menu(UPDATE_MENU, cx);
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

    /// Open a release's Patch Notes in the slide-over — a card's button.
    /// The `patches.md` file at the release's tag is read first, and the
    /// release's `patches.md` asset when that download fails.
    pub(super) fn open_patch_notes(&mut self, verid: u64, cx: &mut Context<Self>) {
        let Some(release) = self.update_popup.releases.iter().find(|r| r.verid == verid) else {
            return;
        };
        let channel = self.update_popup.channel;
        let notes = NotesView::patch_notes(
            verid,
            &release.version,
            release.patches_notes_tag_url(channel),
            Some(release.patches_notes_url(channel)),
        );
        self.dismiss_suck_menu(UPDATE_MENU, cx);
        self.update_popup.notes_closing_ms = None;
        self.show_notes(notes, cx);
    }

    /// Open the running version's Patch Notes — the bar's fixed button.
    /// The file at the release's own tag, with its asset as the second try,
    /// when the list carries the build; else the build's channel serves
    /// both under the build's number (the popup is on the other channel, or
    /// the build was never published).
    pub(super) fn open_installed_notes(&mut self, cx: &mut Context<Self>) {
        let verid = crate::version::verid();
        let notes = match self.update_popup.installed_release() {
            Some(release) => NotesView::patch_notes(
                verid,
                &release.version,
                release.patches_notes_tag_url(self.update_popup.channel),
                Some(release.patches_notes_url(self.update_popup.channel)),
            ),
            None => {
                let channel =
                    crate::launcher::update::UpdateChannel::of_build(crate::version::is_beta());
                NotesView::patch_notes(
                    verid,
                    &crate::version::version(),
                    channel.patches_notes_tag_url_for(verid),
                    Some(channel.patches_notes_url_for(verid)),
                )
            }
        };
        self.dismiss_suck_menu(UPDATE_MENU, cx);
        self.update_popup.notes_closing_ms = None;
        self.show_notes(notes, cx);
    }

    /// Open the repository's NOTICE — the bar's fixed button. What the
    /// session already holds of it opens at once; the first ask downloads.
    pub(super) fn open_notice(&mut self, cx: &mut Context<Self>) {
        let notes = NotesView::notice(self.update_popup.notice.as_ref());
        self.dismiss_suck_menu(UPDATE_MENU, cx);
        self.update_popup.notes_closing_ms = None;
        self.show_notes(notes, cx);
    }

    /// Show a document in the slide-over, and start its download when
    /// nothing is in hand yet.
    fn show_notes(&mut self, mut notes: NotesView, cx: &mut Context<Self>) {
        notes.opened_ms = self.now_ms();
        let url = notes.loading.then(|| notes.url.clone());
        self.update_popup.notes = Some(notes);
        match url {
            Some(url) => self.fetch_notes(url, cx),
            None => cx.notify(),
        }
    }

    /// Download a document into the open slide-over — and, for the
    /// NOTICE, into what the session keeps of it.
    fn fetch_notes(&mut self, url: String, cx: &mut Context<Self>) {
        cx.notify();
        let target = url.clone();
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move { crate::launcher::update::fetch_text_blocking(&target) })
                .await;
            this.update(cx, |this, cx| this.notes_fetched(&url, fetched, cx))
        })
        .detach();
    }

    /// A download landed. The NOTICE is kept for the session whatever the
    /// slide-over shows now; a slide-over reading this document gets the
    /// text, or the failure. A release's patch notes whose file at the tag
    /// failed go on to the release's asset — the second try, downloaded at
    /// once — and only fail once that has failed too
    /// ([`UpdatePopup::notes_landed`]).
    fn notes_fetched(
        &mut self,
        url: &str,
        fetched: anyhow::Result<String>,
        cx: &mut Context<Self>,
    ) {
        let text = fetched.map_err(|error| format!("{error:#}"));
        if url == crate::launcher::update::NOTICE_URL {
            self.update_popup.notice = Some(text.clone());
        }
        match self.update_popup.notes_landed(url, text) {
            // The file at the tag failed: the release's asset is next.
            Some(next) => self.fetch_notes(next, cx),
            None => cx.notify(),
        }
    }

    /// Close the slide-over — back to the list.
    pub(super) fn close_notes(&mut self, cx: &mut Context<Self>) {
        // The slide-over leaves on its own once its exit has played.
        if self.update_popup.notes.is_some() {
            self.update_popup.notes_closing_ms = Some(self.now_ms());
        }
        cx.notify();
    }

    /// Try the download again — the document the slide-over shows now,
    /// whichever kind it is (a release's `patches.md`, or the NOTICE).
    pub(super) fn retry_notes(&mut self, cx: &mut Context<Self>) {
        let Some(notes) = self.update_popup.notes.as_mut().filter(|n| !n.loading) else {
            return;
        };
        notes.loading = true;
        notes.text = None;
        notes.error = None;
        let url = notes.url.clone();
        self.fetch_notes(url, cx);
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
        // A page change takes the chevron's menu with it.
        self.dismiss_suck_menu(UPDATE_MENU, cx);
        if !keeps_list {
            self.update_popup.enter(Page::Checking, now);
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
                        this.dismiss_suck_menu(UPDATE_MENU, cx);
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
        self.set_suck_menu(UPDATE_MENU, open, cx);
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
        self.dismiss_suck_menu(UPDATE_MENU, cx);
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
        tracing::info!("Update download started — FolaMC {version} from {url}");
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
                        let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                        tracing::info!("Update download finished — FolaMC {version} — {bytes} bytes");
                        this.update_popup.download = DownloadState::Done { path: path.clone() };
                        this.finish_update_download(&path, verid, &version, cx);
                    }
                    Err(error) => {
                        tracing::error!("Update download failed — FolaMC {version}: {error:#}");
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
/// The navbar's Update ▾ split button: the caret's menu, which grows out
/// of it (`suck_menu`).
pub(super) const UPDATE_MENU: &str = "java-update-menu";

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
        let (page, generation, selected, has_releases, notes_open) = {
            let popup = &self.update_popup;
            (
                popup.page,
                popup.generation,
                popup.selected,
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

        // "Update" always installs the newest release the list shows; the
        // caret beside it opens the menu with the other choice ("Update to
        // selected version"). One joined split button, the shape of the
        // Create instance button: the label segment and the caret segment
        // share one pill, and the caret turns while the menu is open.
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
        // The kit's split button with no menu of its own: the caret segment
        // still reports its press, and turns while the menu is open, and the
        // menu itself grows out of it (`suck_menu`).
        let chevron_slot = self.suck_trigger_slot(UPDATE_MENU, cx);
        self.suck_menu_content(
            UPDATE_MENU,
            suck_menu::SuckOrigin::filled(),
            MaterialMenu::new("java-update-popup-menu-items")
                .width(UPDATE_MENU_WIDTH)
                .items(items),
            cx,
        );
        let update = div()
            .relative()
            .child(
                SplitButton::new("java-update-split", "Update", "Choose what to update to")
                    .icon(button_icon("system_update_alt"))
                    .variant(ButtonVariant::Filled)
                    .button_size(ButtonSize::Medium)
                    .disabled(!has_releases)
                    .open(self.suck_menu_open(UPDATE_MENU))
                    .on_toggle(cx.listener(|this, open: &bool, _, cx| {
                        this.update_popup_toggle_menu(*open, cx);
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.update_popup_install(None, cx))),
            )
            // The caret's rectangle, which the menu grows out of: the kit
            // gives the trailing segment a fixed width (56 at Medium) and
            // puts it last in the row, so a canvas over that much of the
            // row's end is the segment itself.
            .child(
                canvas(
                    move |bounds, _, _| {
                        *chevron_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .w(rem(56.0)),
            );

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
        // The two fixed readers, on every page but the download: the
        // running version's own Patch Notes, and the repository's NOTICE.
        let mut patch_notes = material_button("java-update-patch-notes", ButtonVariant::Text)
            .icon(button_icon("description"))
            .child("Patch Notes");
        patch_notes = patch_notes
            .on_click(cx.listener(|this, _, _, cx| this.open_installed_notes(cx)));
        let mut notice = material_button("java-update-notice", ButtonVariant::Text)
            .icon(button_icon("info"))
            .child("Notice");
        notice = notice.on_click(cx.listener(|this, _, _, cx| this.open_notice(cx)));
        let navbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(sx(6.0))
            .child(back)
            .when(page != Page::Downloading, |el| el.child(patch_notes).child(notice))
            .child(div().flex_1())
            .child(refresh)
            .child(update);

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
                .gap(sx(14.0))
                .py(sx(28.0))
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
                .child(div().w(sx(320.0)).child(m3_linear_indicator(0.0, now)))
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
        let mut list = div().flex().flex_col().gap(sx(10.0)).w_full().pb(sx(4.0));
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
                .px(sx(16.0))
                .py(sx(12.0))
                .flex()
                .flex_col()
                .gap(sx(6.0))
                .child(
                    // The row keeps the top-end corner clear for the
                    // check-circle (24 px at 8 px from the edge).
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(sx(10.0))
                        .pr(sx(20.0))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(release.version.clone()),
                        )
                        // The track as a small tonal pill with the bare
                        // number — the pill is the enclosure, so there are
                        // no parentheses around the digits.
                        .child(
                            div()
                                .px(sx(8.0))
                                .py(sx(2.0))
                                .rounded_full()
                                .bg(color(ColorRole::SECONDARY_CONTAINER))
                                .child(
                                    m3_type(div(), TypeRole::LabelMedium)
                                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                        .child(release.verid.to_string()),
                                ),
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
                        .gap(sx(6.0))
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
                // One button, at the end: the release's Patch Notes
                // (its patches.md). It is how older patch notes are read.
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .mt(sx(2.0))
                        .child(
                            material_button(
                                ("java-update-notes-patches", verid),
                                ButtonVariant::Tonal,
                            )
                            .icon(button_icon("description"))
                            .child("Patch Notes")
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.open_patch_notes(verid, cx);
                                },
                            )),
                        ),
                );
            let card = MaterialCard::new(("java-update-card", verid), CardVariant::Filled)
            .rounded(sx(16.0))
            .selected(is_selected)
            .w_full()
            .accessibility_label(format!("FolaMC {} ({verid})", release.version))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.update_popup_pick(verid, cx));
            })
            .child(body);
            list = list.child(card_enter(verid, generation, step, card));
        }
        let content = div().flex().flex_col().gap(sx(10.0)).w_full()
            .child(m3_type(div(), TypeRole::BodySmall).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(format!(
                "Every release on the {} channel. Click a card to select it; Update always installs the latest.",
                self.update_popup.channel.label()
            )))
            .when(refreshing, |el| {
                el.child(div().w(sx(320.0)).child(m3_linear_indicator(0.0, now)))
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
                    .gap(sx(14.0))
                    .py(sx(28.0))
                    .child(role_icon("download", 36.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!("Downloading {name}")),
                    )
                    .child(div().w(sx(360.0)).child(m3_linear_indicator(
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
                .gap(sx(14.0))
                .py(sx(28.0))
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
                .gap(sx(14.0))
                .py(sx(28.0))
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
            DownloadState::Idle => div().flex().flex_col().items_center().py(sx(28.0)).child(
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
        let key = notes.key();
        let reading: AnyElement = if notes.loading {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(sx(12.0))
                .py(sx(36.0))
                .child(role_icon("description", 32.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(notes.kind.loading_message()),
                )
                .child(div().w(sx(280.0)).child(m3_linear_indicator(0.0, now)))
                .into_any_element()
        } else if let Some(text) = notes.text.clone() {
            match notes.kind {
                NoteKind::PatchNotes => folamc_ui_kit::gui::markdown::render_markdown(&text),
                NoteKind::Notice => render_plain_text(&text),
            }
        } else if let Some(error) = notes.error.clone() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(sx(12.0))
                .py(sx(36.0))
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
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(sx(12.0))
                .py(sx(36.0))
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
                "java-update-notes-scroll-{key}"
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
                "java-update-notes-{key}-{generation}"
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

/// The lines of a plain-text document as the file wrote them — Windows
/// line endings read as line breaks, nothing trimmed.
pub(super) fn plain_text_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").lines().map(str::to_string).collect()
}

/// Paint a plain-text document with its layout kept — the repository's
/// NOTICE: one text row per line of the file, blank lines as gaps, the
/// leading indentation kept, so its box-drawing separator lines and
/// dotted leaders stay where the file put them. The Markdown view would
/// join the hard-wrapped lines into paragraphs and bury the separators
/// in running text.
pub(super) fn render_plain_text(text: &str) -> AnyElement {
    div()
        .w_full()
        .rounded(sx(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .px(sx(14.0))
        .py(sx(12.0))
        .flex()
        .flex_col()
        .gap(sx(2.0))
        .children(plain_text_lines(text).into_iter().map(|line| {
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .when(line.is_empty(), |el| el.h(sx(14.0)))
                .child(line)
        }))
        .into_any_element()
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

    /// The glyph in the leading badge: the plain update glyph, or the
    /// download glyph once an update is known to be waiting.
    fn glyph(self) -> &'static str {
        match self {
            Self::Unknown | Self::UpToDate => "system_update_alt",
            Self::Available => "cloud_download",
        }
    }
}

/// The update button of Settings ▸ Update: one compact filled Material 3
/// Expressive pill — a tonal badge with the update glyph and the label in
/// the title type, nothing else. It keeps one width whatever the last
/// check found, so the row it sits in never reflows when a check lands.
///
/// What the newest release means for this build (`UpdateReady`) shows in
/// the facts above the button (Latest version, Last check), and in the
/// button only as motion: the glyph enters on the fast spatial spring
/// each time the state changes (the id carries the state, so a new state
/// replays the entrance), and when an update is available it is the
/// download glyph, turning a whole round as it lands. The press itself is
/// the kit's: ripple, state layer.
pub(super) fn render_update_button(
    id: &'static str,
    label: SharedString,
    ready: UpdateReady,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
    let enter = || {
        gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token))
    };
    let glyph_turns = if ready == UpdateReady::Available { 1.0 } else { 0.0 };
    let badge = div()
        .id(SharedString::from(format!("{id}-glyph-{ready:?}")))
        .size(sx(40.0))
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
    material_button(id, ButtonVariant::Filled)
        .rounded(sx(28.0))
        .h(sx(56.0))
        .pl(sx(8.0))
        .pr(sx(24.0))
        .gap(sx(12.0))
        .child(badge)
        .child(
            m3_type(div(), TypeRole::TitleMedium)
                .text_color(color(ColorRole::ON_PRIMARY))
                .child(label),
        )
        .on_click(on_click)
        .into_any_element()
}

/// A small status chip for a card.
fn status_chip_text(label: &str, tone: ColorRole) -> Div {
    div()
        .px(sx(8.0))
        .py(sx(2.0))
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
    use super::{
        plain_text_lines, CardStatus, NoteKind, NotesView, Page, PopupMotion, UpdatePopup,
    };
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

    /// The running build's release is looked up on its own channel only:
    /// present, absent, and the same number on the other channel.
    #[test]
    fn the_running_build_s_release_is_looked_up_on_its_own_channel() {
        let mut popup = UpdatePopup::default();
        let verid = crate::version::verid();
        popup.releases = vec![release(verid + 1), release(verid)];
        assert_eq!(popup.installed_release().map(|r| r.verid), Some(verid));
        popup.releases = vec![release(verid + 1)];
        assert_eq!(popup.installed_release(), None);
        popup.releases = vec![release(verid)];
        popup.channel = UpdateChannel::of_build(!crate::version::is_beta());
        assert_eq!(
            popup.installed_release(),
            None,
            "the same number on the other channel is another version"
        );
        assert!(UpdatePopup::default().installed_release().is_none());
    }

    /// When its release is not listed, the running build's notes come from
    /// its own channel for its number: the file at its tag first, the
    /// release's asset second.
    #[test]
    fn the_running_build_s_notes_resolve_to_its_own_channel_s_tag_and_asset() {
        let channel = UpdateChannel::of_build(crate::version::is_beta());
        let verid = crate::version::verid();
        let listed = UpdateRelease {
            tag: channel.release_tag(verid),
            ..release(verid)
        };
        assert_eq!(
            listed.patches_notes_tag_url(channel),
            channel.patches_notes_tag_url_for(verid)
        );
        assert_eq!(
            listed.patches_notes_url(channel),
            channel.patches_notes_url_for(verid)
        );
        let letter = if channel.is_beta() { 'b' } else { 'r' };
        assert_eq!(channel.release_tag(verid), format!("{letter}{verid}"));
        assert_eq!(
            channel.patches_notes_tag_url_for(verid),
            format!(
                "https://raw.githubusercontent.com/{}/{letter}{verid}/patches.md",
                channel.repo()
            )
        );
        assert_eq!(
            channel.patches_notes_url_for(verid),
            format!(
                "https://github.com/{}/releases/download/{letter}{verid}/patches.md",
                channel.repo()
            )
        );
    }

    /// The owner's example: a launcher whose id is 3 reads its patch notes
    /// from the tag `r3` of FolaAssets on the main channel, and from `b3`
    /// of FolaAssets-BETA on the Beta channel — the file in the repo, not
    /// anything the build carries.
    #[test]
    fn a_version_s_patch_notes_are_read_from_its_tag_on_the_channel_s_repo() {
        assert_eq!(
            UpdateChannel::Release.patches_notes_tag_url_for(3),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r3/patches.md"
        );
        assert_eq!(
            UpdateChannel::Beta.patches_notes_tag_url_for(3),
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets-BETA/b3/patches.md"
        );
        // The release's asset under the same tag stays the second try.
        assert_eq!(
            UpdateChannel::Release.patches_notes_url_for(3),
            "https://github.com/Fola-Org/FolaAssets/releases/download/r3/patches.md"
        );
        assert_eq!(
            UpdateChannel::Beta.patches_notes_url_for(3),
            "https://github.com/Fola-Org/FolaAssets-BETA/releases/download/b3/patches.md"
        );
    }

    /// The Notice reads one address, and no patch notes are compiled into
    /// the build: a download that failed everywhere leaves nothing to show
    /// — the running build's own notes included.
    #[test]
    fn the_notice_address_is_fixed_and_no_patch_notes_are_compiled_in() {
        assert_eq!(
            crate::launcher::update::NOTICE_URL,
            "https://raw.githubusercontent.com/Fola-Org/FolaMC/main/NOTICE"
        );
        let mut own = NotesView::patch_notes(
            crate::version::verid(),
            "0.1.1",
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r1/patches.md".into(),
            Some("https://github.com/Fola-Org/FolaAssets/releases/download/r1/patches.md".into()),
        );
        own.failed("the document answered HTTP 404".to_string());
        assert_eq!(own.text, None);
        assert_eq!(
            own.error.as_deref(),
            Some("This release published no patch notes.")
        );
        assert!(!own.loading);
    }

    /// A version's notes are read from the file at its tag first; when that
    /// download fails, the release's asset is asked for — the slide-over is
    /// back to loading on the asset's address, and the asset's own result
    /// lands there. Only when the asset fails too does the slide-over read
    /// as failed, with nothing to show.
    #[test]
    fn the_release_asset_is_tried_after_the_file_at_the_tag_fails() {
        let tag = "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r3/patches.md";
        let asset = "https://github.com/Fola-Org/FolaAssets/releases/download/r3/patches.md";
        let mut popup = UpdatePopup::default();
        popup.notes = Some(NotesView::patch_notes(
            3,
            "0.1.3",
            tag.to_string(),
            Some(asset.to_string()),
        ));
        let notes = popup.notes.as_ref().expect("the slide-over is open");
        assert!(notes.loading);
        assert_eq!(notes.url, tag, "the file at the tag is read first");
        assert_eq!(notes.fallback.as_deref(), Some(asset));

        // The file at the tag failed: the asset is asked for next.
        assert_eq!(
            popup
                .notes_landed(tag, Err("connection reset by peer".to_string()))
                .as_deref(),
            Some(asset)
        );
        let notes = popup.notes.as_ref().expect("the slide-over is open");
        assert!(notes.loading, "the slide-over is downloading again");
        assert_eq!(notes.url, asset, "the asset's result lands on this address");
        assert!(
            notes.fallback.is_none(),
            "the asset is asked for once, not in a loop"
        );
        assert_eq!(notes.text, None);
        assert!(
            notes.error.is_none(),
            "nothing reads as wrong while the second try runs"
        );

        // The asset answered: its text is the notes, and nothing more is
        // downloaded.
        assert_eq!(
            popup.notes_landed(asset, Ok("## Patches".to_string())),
            None
        );
        let notes = popup.notes.as_ref().expect("the slide-over is open");
        assert!(!notes.loading);
        assert_eq!(notes.text.as_deref(), Some("## Patches"));
        assert_eq!(notes.error, None);

        // Both addresses failed: the failure stands, with nothing to show
        // and nothing left to download.
        let mut popup = UpdatePopup::default();
        popup.notes = Some(NotesView::patch_notes(
            3,
            "0.1.3",
            tag.to_string(),
            Some(asset.to_string()),
        ));
        assert_eq!(
            popup
                .notes_landed(tag, Err("connection reset by peer".to_string()))
                .as_deref(),
            Some(asset)
        );
        assert_eq!(
            popup.notes_landed(asset, Err("the document answered HTTP 404".to_string())),
            None
        );
        let notes = popup.notes.as_ref().expect("the slide-over is open");
        assert!(!notes.loading);
        assert_eq!(notes.text, None);
        assert_eq!(
            notes.error.as_deref(),
            Some("This release published no patch notes.")
        );

        // A result for an address the slide-over is not reading — a
        // download that landed after the slide-over moved on — changes
        // nothing and starts nothing.
        assert_eq!(popup.notes_landed(tag, Ok("late".to_string())), None);
        // `and_then`: the slide-over is open, so `map` would wrap its (still
        // empty) text in the open slide-over's `Some`; what stays `None` is
        // the text itself.
        assert_eq!(popup.notes.as_ref().and_then(|notes| notes.text.clone()), None);

        // A document with no second address fails at once: the Notice.
        let notice_url = crate::launcher::update::NOTICE_URL;
        popup.notes = Some(NotesView::notice(None));
        assert_eq!(
            popup.notes_landed(notice_url, Err("offline".to_string())),
            None
        );
        let notes = popup.notes.as_ref().expect("the slide-over is open");
        assert!(!notes.loading);
        assert_eq!(notes.text, None);
        assert_eq!(notes.error.as_deref(), Some("offline"));
    }

    /// The NOTICE is plain text with box-drawing separators: it is shown
    /// line by line, as the file wrote it, where the Markdown reader
    /// would reflow those lines into paragraphs.
    #[test]
    fn the_notice_keeps_its_layout_line_by_line() {
        let notice = include_str!("../../../../../NOTICE");
        let lines = plain_text_lines(notice);
        assert_eq!(lines.len(), notice.lines().count());
        assert_eq!(
            lines[0],
            "This project is an independent implementation of a Material 3 Expressive"
        );
        assert_eq!(lines[1], "launcher for Minecraft.");
        assert!(lines
            .iter()
            .any(|line| line.starts_with("── The Android engine's runtime stack")));
        assert!(lines
            .iter()
            .any(|line| line.starts_with("── Third-party components")));
        // The indentation of the licence list survives.
        assert!(lines
            .iter()
            .any(|line| line.starts_with("  OpenJDK (libjvm.so")));
        assert!(lines
            .iter()
            .any(|line| line.starts_with("      Classpath-exception-2.0")));
        assert_eq!(
            plain_text_lines("A\r\n\r\nB"),
            vec!["A".to_string(), String::new(), "B".to_string()]
        );
        // The Markdown reader joins the same two lines into one paragraph.
        let blocks = folamc_ui_kit::gui::markdown::parse_markdown(notice);
        let joined = format!("{} {}", lines[0], lines[1]);
        assert!(matches!(
            &blocks[0],
            folamc_ui_kit::gui::markdown::Block::Paragraph(spans)
                if spans.iter().any(|span| matches!(span, folamc_ui_kit::gui::markdown::Span::Text(text) if text == &joined))
        ));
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
    fn the_notice_is_the_repository_s_file_kept_for_the_session() {
        // Never asked for: a download in flight, titled plainly.
        let view = NotesView::notice(None);
        assert_eq!(view.kind, NoteKind::Notice);
        assert!(view.loading);
        assert_eq!(view.title(), "Notice");
        assert_eq!(view.url, crate::launcher::update::NOTICE_URL);
        assert_eq!(view.fallback, None, "the Notice has no second address");
        assert_eq!(view.key(), "notice");
        // What the session already holds opens at once — the text, or
        // the failure (which keeps its Retry).
        let ready = NotesView::notice(Some(&Ok("This project is an independent…".to_string())));
        assert!(!ready.loading);
        assert_eq!(ready.text.as_deref(), Some("This project is an independent…"));
        assert_eq!(ready.error, None);
        let failed = NotesView::notice(Some(&Err("offline".to_string())));
        assert!(!failed.loading);
        assert_eq!(failed.text, None);
        assert_eq!(failed.error.as_deref(), Some("offline"));
    }

    #[test]
    fn the_patch_notes_start_as_a_download_in_flight() {
        let verid = crate::version::verid();
        let view = NotesView::patch_notes(
            verid,
            "0.1.7",
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r7/patches.md".into(),
            Some("https://github.com/Fola-Org/FolaAssets/releases/download/r7/patches.md".into()),
        );
        assert_eq!(view.kind, NoteKind::PatchNotes);
        assert!(view.loading);
        assert_eq!(view.text, None);
        assert_eq!(
            view.url,
            "https://raw.githubusercontent.com/Fola-Org/FolaAssets/r7/patches.md"
        );
        assert_eq!(
            view.fallback.as_deref(),
            Some("https://github.com/Fola-Org/FolaAssets/releases/download/r7/patches.md")
        );
        assert_eq!(view.title(), format!("Patch Notes — 0.1.7 ({verid})"));
        assert_eq!(view.key(), verid.to_string());
        assert_eq!(
            view.empty_message(),
            "This release published no patch notes."
        );
    }

    /// Loading and failure lines follow the kind: a missing patches.md is
    /// "not published", a missing NOTICE "could not be found", and any
    /// other failure reads as itself.
    #[test]
    fn loading_and_failure_lines_follow_the_kind() {
        assert_eq!(NoteKind::PatchNotes.loading_message(), "Downloading patches.md…");
        assert_eq!(NoteKind::Notice.loading_message(), "Downloading NOTICE…");
        let mut notice = NotesView::notice(None);
        notice.failed("the document at https://x/NOTICE answered HTTP 404".to_string());
        assert!(!notice.loading);
        assert_eq!(notice.error.as_deref(), Some("The notice could not be found."));
        assert_eq!(notice.text, None);
        notice.failed("connection reset by peer".to_string());
        assert_eq!(notice.error.as_deref(), Some("connection reset by peer"));

        let mut notes = NotesView::patch_notes(
            crate::version::verid() + 1,
            "0.1.7",
            "https://x/patches.md".into(),
            Some("https://x/releases/download/patches.md".into()),
        );
        notes.failed("the document at the asset answered HTTP 404".to_string());
        assert_eq!(
            notes.error.as_deref(),
            Some("This release published no patch notes.")
        );
        assert!(
            notes.text.is_none(),
            "a failed download leaves nothing to show"
        );
        notes.failed("connection reset by peer".to_string());
        assert_eq!(notes.error.as_deref(), Some("connection reset by peer"));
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
    /// The slide-over's exit lasts the fast spatial token.
    #[test]
    fn the_slide_over_s_exit_duration() {
        assert!(super::NOTES_EXIT_MS >= 150, "{}", super::NOTES_EXIT_MS);
    }

    /// The update button's state follows the last check's verid against
    /// this build's: nothing checked, the same build, a newer release. The
    /// button wears no chip — only the glyph changes, to the download
    /// glyph once an update is waiting.
    #[test]
    fn the_update_button_state_follows_the_last_check() {
        use super::UpdateReady;
        assert_eq!(UpdateReady::of(None), UpdateReady::Unknown);
        let here = crate::version::verid();
        assert_eq!(UpdateReady::of(Some(here)), UpdateReady::UpToDate);
        assert_eq!(UpdateReady::of(Some(here + 1)), UpdateReady::Available);
        assert_eq!(UpdateReady::of(Some(here.saturating_sub(1))), UpdateReady::UpToDate);
        assert_eq!(UpdateReady::Available.glyph(), "cloud_download");
        assert_eq!(UpdateReady::UpToDate.glyph(), "system_update_alt");
        assert_eq!(UpdateReady::Unknown.glyph(), "system_update_alt");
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
