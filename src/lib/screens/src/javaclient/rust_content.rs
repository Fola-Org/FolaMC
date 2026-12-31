//! What the Rust mode content screens share: their state, the loaded index,
//! downloads with a progress dialog, and the yes/no dialog.

use crate::scale::sx;
use std::sync::atomic::{AtomicBool, Ordering};

use super::rust_details::InstalledList;
use super::rust_packs::PackPlan;
use super::rust_page::RustPage;
use super::rust_updates::RustUpdates;
use super::settings::human_bytes;
use super::*;
pub(super) use crate::launcher::rust::content::NATIVE_MOD_WARNING;
use crate::launcher::rust::index::{load_index_blocking, LoadedIndex, Provider, SortBy};
use crate::launcher::rust::release::Cancelled;

pub(super) const COMING_SOON: &str = "Coming in 0.1.3";
/// The index is rebuilt hourly; a list this old is checked again.
const STALE_MS: f64 = 600_000.0;
/// The height a dialog needs besides its content: title, buttons, margins.
pub(super) const DIALOG_CHROME: Pixels = px(240.0);

/// The Rust mode dialogs' sites on the travel registry: the task popup, the
/// ask/tell dialog, the Updates popup and the modpack preview. None has a
/// button to grow out of that is painted when it opens (a job or a menu item
/// shows each), so each fades in on the spring and out again.
pub(super) const RUST_TASK: &str = "java-rust-task";
pub(super) const RUST_CONFIRM: &str = "java-rust-confirm";
pub(super) const RUST_UPDATES: &str = "java-rust-updates";
pub(super) const RUST_PACK: &str = "java-rust-pack";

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
    /// The dialog is on its way back out: its close handlers do nothing
    /// until it has left the tree.
    closing: bool,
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
        // A job opens it, not a button: the popup fades in on the spring,
        // and the page dims with it.
        self.travel_open(RUST_TASK, 20.0, ColorRole::SURFACE, None, cx);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work(&handle) }).await;
            let _ = this.update(cx, |this, cx| {
                // The work is done: the popup leaves on the spring, unless
                // the player already sent it on its way — a second close
                // would push the window again. The task stays until the
                // popup has left the tree (see `render_rust_task`).
                let stopping = this
                    .rust_content
                    .task
                    .as_ref()
                    .is_some_and(|task| task.cancel.load(Ordering::Acquire));
                if !stopping {
                    this.travel_close(RUST_TASK, cx);
                }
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
        self.rust_content.confirm = Some(Confirm {
            title: title.into(),
            text: text.into(),
            yes,
            closing: false,
        });
        // No single button opened it: the dialog fades in on the spring.
        self.travel_open(RUST_CONFIRM, 20.0, ColorRole::SURFACE, None, cx);
    }

    /// [`Self::ask`] about native mods, which can do anything on this computer.
    pub(super) fn ask_native(
        &mut self,
        names: &[String],
        yes: impl Into<String>,
        answer: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let text = format!("{}\n\n{}", NATIVE_MOD_WARNING, names.join("\n"));
        self.ask("Allow native mods?", text, yes, answer, cx);
    }

    pub(super) fn tell(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.rust_content.confirm =
            Some(Confirm { title: title.into(), text: text.into(), yes: None, closing: false });
        // No single button opened it: the dialog fades in on the spring.
        self.travel_open(RUST_CONFIRM, 20.0, ColorRole::SURFACE, None, cx);
    }

    /// Close what belongs to the engine that was on screen: both engines can
    /// have an instance with the same folder name.
    pub(super) fn close_content_dialogs(&mut self) {
        // At once: the tab beneath changes with the engine.
        self.mod_page.motion = super::update_popup::PopupMotion::default();
        self.update_check.open = false;
        self.export_dialog.open = false;
        self.travel_drop(RUST_CONFIRM);
        self.travel_drop(RUST_UPDATES);
        self.travel_drop(RUST_PACK);
        let state = &mut self.rust_content;
        state.page = None;
        state.pack = None;
        state.confirm = None;
        state.updates = None;
        state.installed.reset();
        self.discover_items_dirty = true;
        if self.dialogs.group_select.rust_pack.is_some() {
            self.dialogs.group_select.close(self.now_ms());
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
        layers.extend(self.render_rust_page(window, room, cx));
        layers.extend(self.render_rust_updates(window, room, cx));
        layers.extend(self.render_rust_pack(window, room, cx));
        layers.extend(self.render_rust_task(window, cx));
        layers.extend(self.render_rust_confirm(window, room, cx));
        layers
    }

    /// Cancel, the scrim or Escape: the work is told to stop and the popup
    /// is on its way out at once, instead of waiting for the work to
    /// notice. The task stays until the popup has left the tree (see
    /// `render_rust_task`).
    fn close_rust_task(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.rust_content.task.as_ref() else {
            return;
        };
        // Already stopping: the popup is on its way out already.
        if task.cancel.load(Ordering::Acquire) {
            return;
        }
        task.cancel.store(true, Ordering::Release);
        self.travel_close(RUST_TASK, cx);
    }

    /// The task's popup. No button opens it, so it fades in; it fades out
    /// when the work is done or the player dismisses it, and the task is
    /// dropped once the popup has left the tree.
    fn render_rust_task(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The popup has left the tree: the task goes with it.
        if !self.travel_mounted(RUST_TASK) {
            self.rust_content.task = None;
        }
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
        let view = cx.entity().downgrade();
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
                        this.close_rust_task(cx);
                    })),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_rust_task(cx));
            });
        // The popup fades in and out on the spring, and the scrim travels
        // with it. While it travels back, a press on the scrim changes
        // nothing.
        Some(self.travel_layer(
            RUST_TASK,
            self.now_ms(),
            window,
            480.0,
            dialog.into_any_element(),
            |this, cx| this.close_rust_task(cx),
            cx,
        ))
    }

    /// Cancel, Close, the scrim or Escape: the dialog is on its way out. The
    /// question stays until the dialog has left the tree.
    fn close_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.rust_content.confirm.as_mut() else {
            return;
        };
        // Already on its way out: a second close would push it again.
        if confirm.closing {
            return;
        }
        confirm.closing = true;
        self.travel_close(RUST_CONFIRM, cx);
    }

    /// The ask/tell dialog. No single button opens it, so it fades in; a
    /// close fades it out, and an answer drops it at once.
    fn render_rust_confirm(
        &mut self,
        window: &Window,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The dialog has left the tree: the question goes with it.
        if !self.travel_mounted(RUST_CONFIRM) {
            self.rust_content.confirm = None;
        }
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
                        // The answer was given: the dialog leaves at once.
                        this.travel_drop(RUST_CONFIRM);
                        if let Some((_, answer)) = confirm.and_then(|confirm| confirm.yes) {
                            answer(this, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        // The dialog fades in and out on the spring, and the scrim travels
        // with it. While it travels back, a press on the scrim changes
        // nothing.
        Some(self.travel_layer(
            RUST_CONFIRM,
            self.now_ms(),
            window,
            480.0,
            dialog.into_any_element(),
            |this, cx| this.close_confirm(cx),
            cx,
        ))
    }
}

// ─── Shared looks ───────────────────────────────────────────────────────────

/// A dialog's content, scrolling once it is taller than `room`.
pub(super) fn scrolling(id: &'static str, room: Pixels, content: impl IntoElement) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .max_h(room.max(sx(160.0)))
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
        .rounded(sx(18.0))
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
                .py(sx(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(sp(SP_4))
                .child(
                    div()
                        .size(rem(34.0))
                        .rounded(sx(12.0))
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
