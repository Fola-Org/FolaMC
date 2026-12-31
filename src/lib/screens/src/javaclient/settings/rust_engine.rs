//! Settings ▸ Rust engine: what the engine keeps on disk, and removing it.

use super::*;
use crate::launcher::rust::storage::{self, RustStorage, StorageDirs, StoredFolder, StoredKind};
use folamc_ui_kit::gui::tokens::H_LIST_2LINE;

/// The Remove Rust question's site on the travel registry.
const RUST_REMOVE: &str = "java-set-rust-remove-dialog";

/// The live state of Settings ▸ Rust engine.
#[derive(Default)]
pub(in crate::javaclient) struct RustUi {
    storage: Option<Result<RustStorage, String>>,
    measuring: bool,
    /// What is being removed right now.
    pub(in crate::javaclient) removing: Option<String>,
    /// What waits for the answer of the remove dialog.
    confirm: Option<Removal>,
}

impl RustUi {
    pub(in crate::javaclient) fn asks_to_remove(&self) -> bool {
        self.confirm.is_some()
    }

    pub(super) fn close_dialog(&mut self) {
        self.confirm = None;
    }
}

#[derive(Clone)]
enum Removal {
    Folder(StoredFolder),
    Builder,
}

impl Removal {
    fn label(&self) -> String {
        match self {
            Self::Folder(folder) => folder.name.clone(),
            Self::Builder => "Native mod builder".into(),
        }
    }

    /// What removing it means for the player.
    fn warning(&self, unreadable: &[String]) -> String {
        let folder = match self {
            Self::Builder => {
                return "The next native mod build downloads it again. Your finished builds stay."
                    .into()
            }
            Self::Folder(folder) => folder,
        };
        let consequence = match folder.kind {
            StoredKind::Engine => "They cannot start until this version is downloaded again.",
            StoredKind::Prepared => {
                "Their next start prepares the game files again, which takes minutes."
            }
            StoredKind::Native => {
                "If one still needs this build, its next start builds it again, which takes minutes."
            }
        };
        if !folder.users.is_empty() {
            return format!("{} {consequence}", played_by(folder));
        }
        if !unreadable.is_empty() {
            return format!(
                "FolaMC cannot read these instances, and they may need it: {}.",
                unreadable.join(", ")
            );
        }
        "No instance uses it.".into()
    }

    fn run(&self, running: &[String]) -> anyhow::Result<()> {
        let dirs = StorageDirs::of_launcher()?;
        match self {
            Self::Builder => storage::remove_builder(&dirs),
            Self::Folder(folder) => {
                // The dialog named the users, so its "Remove" covers them.
                let even_if_used = !folder.users.is_empty();
                storage::remove(&dirs, folder.kind, &folder.name, running, even_if_used)
            }
        }
    }
}

/// `Used by A, B and 3 more.`
fn played_by(folder: &StoredFolder) -> String {
    const NAMED: usize = 3;
    let names: Vec<_> = folder.users.iter().map(|user| user.name.as_str()).collect();
    let verb = match folder.kind {
        StoredKind::Native => "Same engine version as",
        _ => "Used by",
    };
    match names.len() {
        0 => "Not used by any instance.".into(),
        n if n > NAMED => {
            format!("{verb} {} and {} more.", names[..NAMED].join(", "), n - NAMED)
        }
        _ => format!("{verb} {}.", names.join(", ")),
    }
}

fn details(folder: &StoredFolder, is_running: bool) -> String {
    let verb = match folder.kind {
        StoredKind::Engine => "Downloaded",
        StoredKind::Prepared => "Prepared",
        StoredKind::Native => "Built",
    };
    let made = folder.created.map(|time| {
        let date = chrono::DateTime::<chrono::Local>::from(time);
        format!("{verb} {} · ", date.format("%d/%m/%Y"))
    });
    let state = if is_running {
        "In use by a running game.".into()
    } else {
        played_by(folder)
    };
    format!("{}{state}", made.unwrap_or_default())
}

fn is_running(folder: &StoredFolder, running: &[String]) -> bool {
    folder.users.iter().any(|user| running.contains(&user.rel))
}

fn quiet_line(text: impl Into<String>) -> Div {
    m3_type(div(), TypeRole::BodyMedium)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(text.into())
}

fn row_text(title: &str, supporting: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE))
                .truncate()
                .child(title.to_string()),
        )
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .truncate()
                .child(supporting),
        )
}

impl JavaClientView {
    /// Measure the Rust engine's folders on the background executor.
    pub(super) fn start_rust_storage_scan(&mut self, cx: &mut Context<Self>) {
        if self.settings.rust.measuring {
            return;
        }
        self.settings.rust.measuring = true;
        cx.spawn(async move |this, cx| {
            let storage = cx
                .background_executor()
                .spawn(async move { storage::measure(&StorageDirs::of_launcher()?) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.rust.measuring = false;
                this.settings.rust.storage = Some(storage.map_err(|e| format!("{e:#}")));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Run `work` in the background, tell how it ended and measure again.
    fn change_rust_storage(
        &mut self,
        label: String,
        work: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.settings.rust.removing.is_some() {
            return;
        }
        self.settings.status = Some((format!("Removing {label}…"), false));
        self.settings.rust.removing = Some(label);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                this.settings.rust.removing = None;
                this.settings.status = Some(match result {
                    Ok(message) => (message, false),
                    Err(e) => {
                        tracing::error!("Rust engine storage: {e:#}");
                        (format!("{e:#}"), true)
                    }
                });
                this.start_rust_storage_scan(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn clean_up_rust_storage(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.rust_job.as_ref().filter(|job| job.running) {
            let busy = format!("{} has to finish or be cancelled first.", job.name);
            self.settings.status = Some((busy, true));
            cx.notify();
            return;
        }
        let work = || {
            let freed = storage::clean_up(&StorageDirs::of_launcher()?)?;
            Ok(match freed {
                0 => "Nothing to clean up.".into(),
                freed => format!("Cleaned up {}.", human_bytes(freed)),
            })
        };
        self.change_rust_storage("unused files".into(), work, cx);
    }

    fn confirm_rust_removal(&mut self, cx: &mut Context<Self>) {
        let Some(removal) = self.settings.rust.confirm.take() else {
            return;
        };
        // The removal is under way: the question leaves at once.
        self.travel_drop(RUST_REMOVE);
        let running = self.busy_rust_instances();
        let label = removal.label();
        let done = format!("Removed {label}.");
        let work = move || removal.run(&running).map(|()| done);
        self.change_rust_storage(label, work, cx);
    }

    fn rust_remove_button(
        &self,
        id: String,
        removal: Removal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pressed = id.clone();
        let pressed_again = pressed.clone();
        let button = IconButton::new(id, button_icon("delete"), "Remove")
            .button_size(ButtonSize::ExtraSmall)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.settings.rust.removing.is_none() {
                    this.settings.rust.confirm = Some(removal.clone());
                    // Out of this very Remove button: an icon on the row's
                    // card, which is what the window starts as.
                    this.travel_open_keyed(
                        RUST_REMOVE,
                        &pressed_again,
                        16.0,
                        ColorRole::SURFACE_CONTAINER_HIGHEST,
                        None,
                        cx,
                    );
                }
            }));
        keyed_trigger(&self.settings.confirm_buttons, pressed, button)
    }

    /// Cancel, Escape or the scrim: the question shrinks back into the Remove
    /// button that asked for it. What waits for its answer stays until the
    /// question has arrived — the dialog still names it on the way.
    fn close_rust_remove_dialog(&mut self, cx: &mut Context<Self>) {
        if self.travel_closing(RUST_REMOVE) {
            return;
        }
        self.travel_close(RUST_REMOVE, cx);
    }

    fn rust_storage_row(
        &self,
        folder: &StoredFolder,
        running: &[String],
        cx: &mut Context<Self>,
    ) -> MaterialCard {
        let is_running = is_running(folder, running);
        let id = format!("java-set-rust-{:?}-{}", folder.kind, folder.name);
        let remove = (!is_running).then(|| {
            self.rust_remove_button(format!("{id}-remove"), Removal::Folder(folder.clone()), cx)
        });
        MaterialCard::new(id, CardVariant::Filled)
            .rounded(radius(R_LIST))
            .w_full()
            .h(sx(H_LIST_2LINE))
            .child(
                div()
                    .w_full()
                    .h_full()
                    .px(sp(SP_4))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(sp(SP_4))
                    .child(role_icon("deployed_code", 18.0, ColorRole::PRIMARY))
                    .child(row_text(&folder.name, details(folder, is_running)))
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(human_bytes(folder.bytes)),
                    )
                    .children(remove),
            )
    }

    fn rust_storage_list(
        &self,
        folders: Option<&[StoredFolder]>,
        nothing: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(folders) = folders else {
            return quiet_line("Measuring the folders…");
        };
        if folders.is_empty() {
            return quiet_line(nothing);
        }
        let running = self.busy_rust_instances();
        folders.iter().fold(m3_list(), |list, folder| {
            list.child(self.rust_storage_row(folder, &running, cx))
        })
    }

    fn render_rust_builder(&self, bytes: u64, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(sp(SP_4))
            .child(row_text(
                "Native mod builder",
                "Horizon's build tools and their caches.".into(),
            ))
            .child(
                m3_type(div(), TypeRole::LabelMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(human_bytes(bytes)),
            )
            .child(self.rust_remove_button(
                "java-set-rust-builder-remove".into(),
                Removal::Builder,
                cx,
            ))
    }

    fn render_rust_clean_up(&self, builder_bytes: u64, cx: &mut Context<Self>) -> Div {
        let is_busy = self.settings.rust.removing.is_some();
        div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .when(builder_bytes > 0, |el| {
                el.child(self.render_rust_builder(builder_bytes, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(8.0))
                    .child(action_button(
                        cx,
                        "java-set-rust-clean",
                        "cleaning_services",
                        if is_busy { "Removing…" } else { "Clean up" },
                        |this, _ev, _window, cx| this.clean_up_rust_storage(cx),
                    ))
                    .child(action_button(
                        cx,
                        "java-set-rust-rescan",
                        "refresh",
                        "Rescan",
                        |this, _ev, _window, cx| this.start_rust_storage_scan(cx),
                    )),
            )
    }

    pub(super) fn render_settings_rust(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let storage = match self.settings.rust.storage.clone() {
            Some(Err(error)) => {
                return block_card(
                    "java-set-rust-error-block",
                    "error",
                    "Storage",
                    "FolaMC could not read the folders of the Rust engine.",
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(10.0))
                        .child(quiet_line(error))
                        .child(div().flex().child(action_button(
                            cx,
                            "java-set-rust-retry",
                            "refresh",
                            "Rescan",
                            |this, _ev, _window, cx| this.start_rust_storage_scan(cx),
                        ))),
                )
            }
            Some(Ok(storage)) => Some(storage),
            None => None,
        };
        let storage = storage.as_ref();
        let engines = self.rust_storage_list(
            storage.map(|s| s.engines.as_slice()),
            "No engine version downloaded yet.",
            cx,
        );
        let prepared = self.rust_storage_list(
            storage.map(|s| s.prepared.as_slice()),
            "No game files prepared yet.",
            cx,
        );
        let natives = self.rust_storage_list(
            storage.map(|s| s.natives.as_slice()),
            "No native mods built yet.",
            cx,
        );
        let clean_up = self.render_rust_clean_up(storage.map_or(0, |s| s.builder_bytes), cx);
        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(block_card(
                "java-set-rust-engines-block",
                "deployed_code",
                "Engine versions",
                "The Horizon versions on this computer. Every instance that plays a version shares it.",
                engines,
            ))
            .child(block_card(
                "java-set-rust-prepared-block",
                "inventory_2",
                "Prepared game files",
                "Minecraft's files in the form the engine reads, shared by all instances.",
                prepared,
            ))
            .child(block_card(
                "java-set-rust-natives-block",
                "build",
                "Native builds",
                "Games built with an instance's native mods.",
                natives,
            ))
            .child(block_card(
                "java-set-rust-clean-block",
                "cleaning_services",
                "Clean up",
                "Removes prepared files, unfinished work and native builds that no instance needs. Engine versions, worlds and mods stay.",
                clean_up,
            ))
            .into_any_element()
    }

    /// The question before something of the Rust engine is removed.
    pub(in crate::javaclient) fn render_rust_remove_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Home again: the question leaves the tree, and nothing waits for its answer.
        if !self.travel_mounted(RUST_REMOVE) {
            self.settings.rust.close_dialog();
        }
        let Some(removal) = self.settings.rust.confirm.clone() else {
            return div().into_any_element();
        };
        let unreadable = match &self.settings.rust.storage {
            Some(Ok(storage)) => storage.unreadable.as_slice(),
            _ => &[],
        };
        let warning = removal.warning(unreadable);
        let is_used = matches!(&removal, Removal::Folder(folder) if !folder.users.is_empty());
        let cancel = material_button("java-set-rust-remove-cancel", ButtonVariant::Text)
            .child("Cancel")
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_rust_remove_dialog(cx);
            }));
        let confirm = material_button("java-set-rust-remove-confirm", ButtonVariant::Filled)
            .icon(button_icon("delete"))
            .child(if is_used { "Remove anyway" } else { "Remove" })
            .on_click(cx.listener(|this, _, _, cx| this.confirm_rust_removal(cx)));
        let view = cx.entity().downgrade();
        let surface = MaterialDialog::new(RUST_REMOVE)
            .size(DialogSize::Small)
            .width(460.0)
            .headline(if is_used { "Remove something in use?" } else { "Remove from this computer?" })
            .action(cancel)
            .action(confirm)
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(removal.label()),
                    )
                    .child(quiet_line(warning)),
            ))
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_rust_remove_dialog(cx));
            });
        // The question grows out of the Remove button that asked for it and
        // shrinks back into it; the scrim travels with it.
        self.travel_layer(
            RUST_REMOVE,
            self.now_ms(),
            window,
            460.0,
            surface.into_any_element(),
            |this, cx| this.close_rust_remove_dialog(cx),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's `test` would shadow #[test].
    use super::{details, is_running, played_by, Removal};
    use crate::launcher::rust::storage::{StoredFolder, StoredKind, User};

    fn folder(kind: StoredKind, users: &[&str]) -> StoredFolder {
        StoredFolder {
            kind,
            name: "nightly".into(),
            bytes: 1,
            created: None,
            users: users
                .iter()
                .map(|name| User { rel: format!("group/{name}"), name: name.to_string() })
                .collect(),
            is_leftover: false,
        }
    }

    #[test]
    fn users_are_named_until_there_are_too_many() {
        let engine = |users: &[&str]| played_by(&folder(StoredKind::Engine, users));
        assert_eq!(engine(&[]), "Not used by any instance.");
        assert_eq!(engine(&["A", "B"]), "Used by A, B.");
        assert_eq!(engine(&["A", "B", "C", "D", "E"]), "Used by A, B, C and 2 more.");
    }

    #[test]
    fn a_running_instance_is_found_by_its_folder() {
        let engine = folder(StoredKind::Engine, &["A"]);
        assert!(!is_running(&engine, &["A".into()]));
        assert!(is_running(&engine, &["group/A".into()]));
        assert_eq!(details(&engine, true), "In use by a running game.");
    }

    #[test]
    fn the_dialog_says_who_loses_what() {
        let warning = |kind, users: &[&str], unreadable: &[String]| {
            Removal::Folder(folder(kind, users)).warning(unreadable)
        };
        assert!(warning(StoredKind::Engine, &["A"], &[]).starts_with("Used by A. They cannot start"));
        assert!(warning(StoredKind::Prepared, &["A"], &[]).contains("prepares the game files again"));
        assert_eq!(warning(StoredKind::Native, &[], &[]), "No instance uses it.");
        assert!(warning(StoredKind::Engine, &[], &["broken".into()]).contains("broken"));
    }
}
