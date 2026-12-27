//! What the Rust mode content screens share: their state, the loaded index,
//! downloads with a progress dialog, and the yes/no dialog.

use std::sync::atomic::{AtomicBool, Ordering};

use super::rust_details::InstalledList;
use super::rust_packs::PackPlan;
use super::rust_page::RustPage;
use super::rust_updates::RustUpdates;
use super::settings::human_bytes;
use super::*;
use crate::launcher::rust::content::NATIVE_MOD_WARNING;
use crate::launcher::rust::index::{load_index_blocking, LoadedIndex, Provider, SortBy};
use crate::launcher::rust::release::Cancelled;

pub(super) const COMING_SOON: &str = "Coming in 0.1.3";
/// Building native mods into the game is roadmap ticket 32. Until it is
/// finished they can be browsed, but not installed, turned on or played.
pub(super) const NATIVE_MODS_READY: bool = false;
const NATIVE_MODS_NOT_YET: &str = "FolaMC can't play native mods yet. They are coming later.";
/// The index is rebuilt hourly; a list this old is checked again.
const STALE_MS: f64 = 600_000.0;
/// The height a dialog needs besides its content: title, buttons, margins.
const DIALOG_CHROME: Pixels = px(240.0);

pub(super) struct RustContent {
    pub provider: Provider,
    pub index: Option<Arc<LoadedIndex>>,
    pub loading: bool,
    pub error: Option<String>,
    loaded_ms: f64,
    pub category: Option<String>,
    pub sort: SortBy,
    /// Where resource and data packs come from; Java mode has its own pick.
    pub pack_source: CatalogSource,
    pub page: Option<RustPage>,
    /// The modpack waiting for a yes.
    pub pack: Option<PackPlan>,
    pub installed: InstalledList,
    pub updates: Option<RustUpdates>,
    /// Export the mods' own data too.
    pub export_mod_data: bool,
    task: Option<RustTask>,
    confirm: Option<Confirm>,
}

/// What a player should know about native mods right now.
pub(super) fn native_mod_note() -> &'static str {
    match NATIVE_MODS_READY {
        true => NATIVE_MOD_WARNING,
        false => NATIVE_MODS_NOT_YET,
    }
}

impl RustContent {
    pub(super) fn new() -> Self {
        Self {
            provider: Provider::Horizon,
            index: None,
            loading: false,
            error: None,
            loaded_ms: 0.0,
            category: None,
            sort: SortBy::default(),
            pack_source: CatalogSource::Modrinth,
            page: None,
            pack: None,
            installed: InstalledList::default(),
            updates: None,
            export_mod_data: false,
            task: None,
            confirm: None,
        }
    }

    /// True while an indicator on screen needs frames.
    pub(super) fn is_live(&self) -> bool {
        self.loading
            || self.task.is_some()
            || self.installed.loading
            || self.updates.as_ref().is_some_and(|updates| updates.checking)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.task.is_some()
    }
}

type Progress = Arc<Mutex<(String, u64, u64)>>;

/// The download in the progress dialog. Dropping it stops the work.
struct RustTask {
    title: String,
    progress: Progress,
    cancel: Arc<AtomicBool>,
    _on_quit: Subscription,
}

impl Drop for RustTask {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// The running work's side of a [`RustTask`].
pub(super) struct TaskHandle {
    progress: Progress,
    cancel: Arc<AtomicBool>,
}

impl TaskHandle {
    pub(super) fn cancel(&self) -> &AtomicBool {
        &self.cancel
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub(super) fn report(&self, what: &str, done: u64, total: u64) {
        if let Ok(mut progress) = self.progress.lock() {
            *progress = (what.to_owned(), done, total);
        }
    }
}

type Answer = Box<dyn FnOnce(&mut JavaClientView, &mut Context<JavaClientView>)>;

struct Confirm {
    title: String,
    text: String,
    /// The button that goes on. None: there is only something to read.
    yes: Option<(String, Answer)>,
}

impl JavaClientView {
    /// Load the index, or check it again when it is old. A list that is
    /// there stays on screen meanwhile.
    pub(super) fn ensure_rust_index(&mut self, cx: &mut Context<Self>) {
        let state = &self.rust_content;
        let is_old = self.now_ms() - state.loaded_ms > STALE_MS;
        let wanted = state.error.is_none() && (state.index.is_none() || is_old);
        if wanted && state.provider.is_available() {
            self.load_rust_index(false, cx);
        }
    }

    pub(super) fn load_rust_index(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.rust_content.loading {
            return;
        }
        self.rust_content.loading = true;
        self.rust_content.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load_index_blocking(Provider::Horizon, refresh) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let now = this.now_ms();
                let state = &mut this.rust_content;
                state.loading = false;
                state.loaded_ms = now;
                match loaded {
                    Ok(index) => state.index = Some(Arc::new(index)),
                    Err(e) if state.index.is_none() => state.error = Some(format!("{e:#}")),
                    Err(e) => tracing::warn!("The Horizon index could not be checked: {e:#}"),
                }
                this.discover_items_dirty = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Run `work` behind the progress dialog. `done` isn't called when the
    /// player cancelled.
    pub(super) fn run_rust_task<T: Send + 'static>(
        &mut self,
        title: String,
        work: impl FnOnce(&TaskHandle) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.rust_content.is_busy() {
            self.set_notice("Wait until the current download is done.", true, cx);
            return;
        }
        let progress: Progress = Arc::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let on_quit = cx.on_app_quit(|this, _cx| {
            this.rust_content.task = None;
            async {}
        });
        let handle = TaskHandle { progress: progress.clone(), cancel: cancel.clone() };
        self.rust_content.task = Some(RustTask { title, progress, cancel, _on_quit: on_quit });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work(&handle) }).await;
            let _ = this.update(cx, |this, cx| {
                this.rust_content.task = None;
                match result {
                    Err(e) if e.is::<Cancelled>() => this.set_notice("Cancelled.", false, cx),
                    result => done(this, result, cx),
                }
                this.rescan_open_details();
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask before going on; closing the dialog means no.
    pub(super) fn ask(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        yes: impl Into<String>,
        answer: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let yes = Some((yes.into(), Box::new(answer) as Answer));
        self.rust_content.confirm = Some(Confirm { title: title.into(), text: text.into(), yes });
        cx.notify();
    }

    /// [`Self::ask`] about native mods, which can do anything on this computer.
    pub(super) fn ask_native(
        &mut self,
        names: &[String],
        yes: impl Into<String>,
        answer: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let text = format!("{}\n\n{}", native_mod_note(), names.join("\n"));
        if !NATIVE_MODS_READY {
            self.tell("Native mods aren't ready yet", text, cx);
            return;
        }
        self.ask("Allow native mods?", text, yes, answer, cx);
    }

    pub(super) fn tell(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.rust_content.confirm =
            Some(Confirm { title: title.into(), text: text.into(), yes: None });
        cx.notify();
    }

    /// Changing the files of a running game breaks it.
    pub(super) fn rust_game_blocks(&mut self, rel: &str, cx: &mut Context<Self>) -> bool {
        let is_running = self.live_games.get(rel).is_some_and(|game| game.is_running());
        if is_running {
            self.set_notice("Close the game first.", true, cx);
        }
        is_running
    }

    /// Close what belongs to the engine that was on screen: both engines can
    /// have an instance with the same folder name.
    pub(super) fn close_content_dialogs(&mut self) {
        self.mod_page.open = false;
        self.update_check.open = false;
        self.export_dialog.open = false;
        let state = &mut self.rust_content;
        state.page = None;
        state.pack = None;
        state.confirm = None;
        state.updates = None;
        state.installed = InstalledList::default();
        self.discover_items_dirty = true;
        if self.dialogs.group_select.rust_pack.is_some() {
            self.dialogs.group_select.close();
        }
    }

    /// Every Rust mode content dialog that is open, the topmost last.
    pub(super) fn render_rust_dialogs(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let room = window.viewport_size().height - DIALOG_CHROME;
        let mut layers = Vec::new();
        layers.extend(self.render_rust_page(room, cx));
        layers.extend(self.render_rust_updates(room, cx));
        layers.extend(self.render_rust_pack(room, cx));
        layers.extend(self.render_rust_task(cx));
        layers.extend(self.render_rust_confirm(room, cx));
        layers
    }

    fn render_rust_task(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let task = self.rust_content.task.as_ref()?;
        let stopping = task.cancel.load(Ordering::Acquire);
        let (what, done, total) = task.progress.lock().map(|p| p.clone()).unwrap_or_default();
        let fraction = if total == 0 { 0.0 } else { (done as f32 / total as f32).clamp(0.0, 1.0) };
        let line = match (stopping, total) {
            (true, _) => "Cancelling…".to_string(),
            (_, 0) => "Getting ready…".to_string(),
            _ => format!("{what} · {} of {}", human_bytes(done), human_bytes(total)),
        };
        let body = div().flex().flex_col().gap(rem(14.0)).child(body_text(line)).child(
            super::preparing::m3_linear_indicator(fraction, self.now_ms()),
        );
        let dialog = MaterialDialog::new("java-rust-task")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline(task.title.clone())
            .content(dialog_content(body))
            .action(
                material_button("java-rust-task-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .when(stopping, |b| b.disabled(true))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(task) = &this.rust_content.task {
                            task.cancel.store(true, Ordering::Release);
                        }
                        cx.notify();
                    })),
            );
        Some(self.dialog_layer("java-rust-task", dialog, |_, _| {}, cx))
    }

    fn close_confirm(&mut self, cx: &mut Context<Self>) {
        self.rust_content.confirm = None;
        cx.notify();
    }

    fn render_rust_confirm(&mut self, room: Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirm = self.rust_content.confirm.as_ref()?;
        let view = cx.entity().downgrade();
        let yes = confirm.yes.as_ref().map(|(label, _)| label.clone());
        let no = if yes.is_some() { "Cancel" } else { "Close" };
        let mut dialog = MaterialDialog::new("java-rust-confirm")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline(confirm.title.clone())
            .content(scrolling("java-rust-confirm-scroll", room, body_text(confirm.text.clone())))
            .action(
                material_button("java-rust-confirm-no", ButtonVariant::Text)
                    .child(no)
                    .on_click(cx.listener(|this, _, _, cx| this.close_confirm(cx))),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_confirm(cx));
            });
        if let Some(yes) = yes {
            dialog = dialog.action(
                material_button("java-rust-confirm-yes", ButtonVariant::Filled)
                    .child(yes)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let confirm = this.rust_content.confirm.take();
                        if let Some((_, answer)) = confirm.and_then(|confirm| confirm.yes) {
                            answer(this, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        Some(self.dialog_layer("java-rust-confirm", dialog, |this, cx| this.close_confirm(cx), cx))
    }
}

// ─── Shared looks ───────────────────────────────────────────────────────────

/// A dialog's content, scrolling once it is taller than `room`.
pub(super) fn scrolling(id: &'static str, room: Pixels, content: impl IntoElement) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .max_h(room.max(px(160.0)))
        .overflow_y_scroll()
        .child(dialog_content(content))
        .into_any_element()
}

pub(super) fn body_text(text: impl Into<SharedString>) -> Div {
    m3_type(div(), TypeRole::BodyMedium)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .min_w_0()
        .child(text.into())
}

pub(super) fn section_label(text: impl Into<SharedString>) -> Div {
    m3_type(div(), TypeRole::LabelLarge)
        .text_color(color(ColorRole::ON_SURFACE))
        .child(text.into())
}

/// A tinted box with an icon: an error, or something to know.
pub(super) fn message_box(icon: &str, text: impl Into<SharedString>, is_error: bool) -> Div {
    let (back, front) = match is_error {
        true => (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER),
        false => (ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(rem(8.0))
        .p(rem(12.0))
        .rounded(px(18.0))
        .bg(color(back))
        .child(role_icon(icon, 18.0, front))
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(front))
                .flex_1()
                .min_w_0()
                .child(text.into()),
        )
}

/// The list row of the details tabs and the instance pickers.
pub(super) fn content_row(
    id: impl Into<SharedString>,
    icon: &str,
    title: impl Into<SharedString>,
    lines: Vec<(String, ColorRole)>,
    actions: Vec<AnyElement>,
) -> AnyElement {
    let mut text = div().flex_1().min_w_0().flex().flex_col().gap(rem(1.0)).child(
        div().overflow_hidden().child(
            m3_type(div(), TypeRole::TitleSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .truncate()
                .child(title.into()),
        ),
    );
    for (line, role) in lines {
        text = text.child(m3_type(div(), TypeRole::BodySmall).text_color(color(role)).child(line));
    }
    MaterialCard::new(id.into(), CardVariant::Filled)
        .rounded(radius(R_LIST))
        .child(
            div()
                .w_full()
                .px(sp(SP_4))
                .py(px(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(sp(SP_4))
                .child(
                    div()
                        .size(rem(34.0))
                        .rounded(px(12.0))
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon(icon, 18.0, ColorRole::ON_SECONDARY_CONTAINER)),
                )
                .child(text)
                .children(actions),
        )
        .into_any_element()
}
