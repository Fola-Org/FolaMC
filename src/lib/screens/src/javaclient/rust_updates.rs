//! The update check of a Rust instance: Horizon content against the index,
//! resource packs against Modrinth and CurseForge.

use super::rust_content::{
    content_row, message_box, native_mod_note, scrolling, TaskHandle, NATIVE_MODS_READY,
};
use super::*;
use crate::launcher::rust::content::{
    find_catalog_updates_blocking, find_updates_blocking, plan_blocking, update_blocking,
    update_catalog_pack_blocking, CatalogUpdate, ContentUpdate, InstallRequest,
};
use crate::launcher::rust::index::{load_index_blocking, LoadedIndex, Provider};

#[derive(Clone)]
enum Newer {
    /// With the native mods the update brings.
    Horizon(ContentUpdate, Vec<String>),
    Catalog(CatalogUpdate),
}

impl Newer {
    fn name(&self) -> &str {
        match self {
            Newer::Horizon(update, _) => &update.name,
            Newer::Catalog(update) => &update.name,
        }
    }

    fn change(&self) -> String {
        match self {
            Newer::Horizon(update, _) => format!("{} → {}", update.installed, update.newest),
            Newer::Catalog(update) => format!("{} → {}", update.origin.label, update.newest.label),
        }
    }

    fn native(&self) -> &[String] {
        match self {
            Newer::Horizon(_, native) => native,
            Newer::Catalog(_) => &[],
        }
    }
}

struct Found {
    index: Option<Arc<LoadedIndex>>,
    updates: Vec<Newer>,
    errors: Vec<String>,
}

pub(super) struct RustUpdates {
    rel: String,
    pub checking: bool,
    index: Option<Arc<LoadedIndex>>,
    updates: Vec<Newer>,
    errors: Vec<String>,
}

fn find_blocking(rel: &str) -> Found {
    let mut errors = Vec::new();
    let mut updates = Vec::new();
    let index = load_index_blocking(Provider::Horizon, false).map(Arc::new);
    let newer = index.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")).and_then(|loaded| {
        let found = find_updates_blocking(&loaded.index, rel)?;
        Ok(found.into_iter().map(|update| with_native(loaded, rel, update)).collect::<Vec<_>>())
    });
    match newer {
        Ok(found) => updates.extend(found),
        Err(e) => errors.push(format!("{e:#}")),
    }
    match find_catalog_updates_blocking(rel) {
        Ok(found) => updates.extend(found.into_iter().map(Newer::Catalog)),
        Err(e) => errors.push(format!("{e:#}")),
    }
    Found { index: index.ok(), updates, errors }
}

fn with_native(loaded: &LoadedIndex, rel: &str, update: ContentUpdate) -> Newer {
    let version = Some(update.newest.as_str());
    let request = InstallRequest { id: &update.id, version, ..Default::default() };
    let mut native: Vec<String> = plan_blocking(&loaded.index, rel, &request)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.native)
        .map(|item| format!("{} {}", item.name, item.version))
        .collect();
    if update.native && native.is_empty() {
        native.push(format!("{} {}", update.name, update.newest));
    }
    Newer::Horizon(update, native)
}

fn apply_blocking(
    index: Option<&LoadedIndex>,
    rel: &str,
    updates: &[Newer],
    task: &TaskHandle,
) -> anyhow::Result<usize> {
    let report = |name: &str, done, total| task.report(name, done, total);
    for update in updates {
        match update {
            Newer::Catalog(update) => {
                update_catalog_pack_blocking(rel, update, task.cancel())?;
            }
            Newer::Horizon(update, native) => {
                let index = index.ok_or_else(|| anyhow::anyhow!("The Horizon index is missing."))?;
                let allow = !native.is_empty();
                let cancel = Some(task.cancel());
                update_blocking(&index.index, rel, update, allow, &report, cancel)?;
            }
        }
    }
    Ok(updates.len())
}

impl JavaClientView {
    pub(super) fn check_rust_updates(&mut self, rel: &str, cx: &mut Context<Self>) {
        let rel = rel.to_owned();
        self.rust_content.updates = Some(RustUpdates {
            rel: rel.clone(),
            checking: true,
            index: None,
            updates: Vec::new(),
            errors: Vec::new(),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let of = rel.clone();
            let found = cx.background_executor().spawn(async move { find_blocking(&of) }).await;
            let _ = this.update(cx, |this, cx| {
                let open = this.rust_content.updates.as_mut();
                if let Some(state) = open.filter(|state| state.rel == rel) {
                    state.checking = false;
                    state.index = found.index;
                    state.updates = found.updates;
                    state.errors = found.errors;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Native updates stay out until native mods are supported.
    fn apply_all_rust_updates(&mut self, updates: &[Newer], cx: &mut Context<Self>) {
        let usable = |update: &&Newer| NATIVE_MODS_READY || update.native().is_empty();
        let picked: Vec<Newer> = updates.iter().filter(usable).cloned().collect();
        if picked.len() < updates.len() {
            self.set_notice(native_mod_note(), false, cx);
        }
        if !picked.is_empty() {
            self.apply_rust_updates(picked, cx);
        }
    }

    fn apply_rust_updates(&mut self, picked: Vec<Newer>, cx: &mut Context<Self>) {
        let Some(state) = &self.rust_content.updates else {
            return;
        };
        let (rel, index) = (state.rel.clone(), state.index.clone());
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        let native: Vec<String> = picked.iter().flat_map(|u| u.native().to_vec()).collect();
        let go = move |this: &mut Self, cx: &mut Context<Self>| {
            let of = rel.clone();
            this.run_rust_task(
                "Updating".to_string(),
                move |task| apply_blocking(index.as_deref(), &of, &picked, task),
                move |this, result, cx| {
                    match result {
                        Ok(count) => this.set_notice(format!("Updated {count} item(s)."), false, cx),
                        Err(e) => this.set_notice(format!("Could not update: {e:#}"), true, cx),
                    }
                    if this.rust_content.updates.is_some() {
                        this.check_rust_updates(&rel, cx);
                    }
                },
                cx,
            );
        };
        match native.is_empty() {
            true => go(self, cx),
            false => self.ask_native(&native, "Allow and update", go, cx),
        }
    }

    pub(super) fn render_rust_updates(
        &mut self,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.rust_content.updates.as_ref()?;
        let (checking, updates) = (state.checking, state.updates.clone());
        let mut body = div().flex().flex_col().gap(rem(12.0));
        body = body.children(state.errors.iter().map(|e| message_box("cloud_off", e.clone(), true)));
        let has_errors = !state.errors.is_empty();
        if checking {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(m3e_circular_indicator(18.0, self.now_ms(), None, true))
                    .child(super::rust_content::body_text("Checking for newer files…")),
            );
        } else if updates.is_empty() && !has_errors {
            body = body.child(
                empty_state(
                    "task_alt",
                    "Everything is up to date",
                    "There is no newer file for this instance's version.",
                )
                .w_full()
                .py(rem(8.0)),
            );
        }
        let mut rows = m3_list();
        for (i, update) in updates.iter().enumerate() {
            let picked = update.clone();
            let button = material_button(("java-rust-update", i), ButtonVariant::Filled)
                .button_size(ButtonSize::Small)
                .icon(button_icon("download"))
                .child("Update")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_rust_updates(vec![picked.clone()], cx);
                }))
                .into_any_element();
            let change = vec![(update.change(), ColorRole::ON_SURFACE_VARIANT)];
            let id = format!("java-rust-update-row-{i}");
            rows = rows.child(content_row(id, "extension", update.name().to_owned(), change, vec![button]));
        }
        body = body.child(rows);

        let view = cx.entity().downgrade();
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            this.rust_content.updates = None;
            cx.notify();
        };
        let mut dialog = MaterialDialog::new("java-rust-updates")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Updates")
            .close_button("Close")
            .content(scrolling("java-rust-updates-scroll", room, body))
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, close);
            });
        if !updates.is_empty() {
            dialog = dialog.action(
                material_button("java-rust-update-all", ButtonVariant::Filled)
                    .icon(button_icon("download"))
                    .child("Update all")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_all_rust_updates(&updates, cx);
                    })),
            );
        }
        Some(self.dialog_layer("java-rust-updates", dialog, close, cx))
    }
}
