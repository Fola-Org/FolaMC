//! The content tabs of a Rust instance: what is installed, its switches,
//! removing, and adding files.

use super::details::{DetailTab, OpenInstance};
use super::rust_content::{
    content_row, message_box, native_mod_note, section_label, NATIVE_MODS_READY,
};
use super::rust_page::worlds_of;
use super::*;
use crate::launcher::rust::content::{
    add_file_blocking, dependents_blocking, list_installed_blocking, remove_blocking,
    set_enabled_blocking, InstalledContent,
};
use crate::launcher::rust::index::ContentKind;

/// The open instance's mods and packs. Reading them opens every mod, so it
/// happens off the UI thread.
#[derive(Default)]
pub(super) struct InstalledList {
    rel: String,
    items: Option<Vec<InstalledContent>>,
    error: Option<String>,
    pub loading: bool,
    /// A reading that is no longer the newest is dropped.
    generation: u64,
    stale: bool,
}

impl InstalledList {
    /// Keeps the generation: reads still running must not land in the next
    /// list.
    pub(super) fn reset(&mut self) {
        *self = Self { generation: self.generation, ..Self::default() };
    }
}

/// The catalog kind a tab holds. Worlds hold data packs.
fn kind_of(tab: DetailTab) -> Option<CatalogKind> {
    match tab {
        DetailTab::Mods => Some(CatalogKind::Mod),
        DetailTab::Resourcepacks => Some(CatalogKind::ResourcePack),
        DetailTab::Shaderpacks => Some(CatalogKind::Shader),
        DetailTab::World => Some(CatalogKind::DataPack),
        DetailTab::Screenshots | DetailTab::Console => None,
    }
}

fn icon_of(kind: ContentKind) -> &'static str {
    match kind.catalog_kind() {
        CatalogKind::Mod => "extension",
        CatalogKind::ResourcePack => "palette",
        CatalogKind::Shader => "auto_awesome",
        CatalogKind::DataPack => "storage",
        CatalogKind::Modpack => "inventory_2",
    }
}

/// The line under an item's name.
fn facts_of(item: &InstalledContent) -> String {
    let mut facts = vec![item.kind.label().to_string()];
    if !item.version.is_empty() {
        facts.push(item.version.clone());
    }
    facts.push(item.provider.map_or("Added by hand", |provider| provider.label()).to_string());
    if item.signed {
        facts.push("Signed".to_string());
    }
    if let Some(pack) = &item.pack {
        facts.push(format!("from {pack}"));
    }
    if let Some(world) = item.file.strip_prefix("saves/").and_then(|rest| rest.split('/').next()) {
        facts.push(format!("in {world}"));
    }
    facts.join(" · ")
}

impl JavaClientView {
    pub(super) fn mark_rust_content_stale(&mut self) {
        self.rust_content.installed.stale = true;
    }

    fn ensure_installed(&mut self, rel: &str, cx: &mut Context<Self>) {
        let list = &mut self.rust_content.installed;
        if list.rel != rel {
            let generation = list.generation;
            *list = InstalledList { rel: rel.to_owned(), generation, stale: true, ..Default::default() };
        }
        if !list.stale {
            return;
        }
        list.stale = false;
        list.loading = true;
        list.generation += 1;
        let generation = list.generation;
        let rel = rel.to_owned();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { list_installed_blocking(&rel) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let list = &mut this.rust_content.installed;
                if list.generation != generation {
                    return;
                }
                list.loading = false;
                match found {
                    Ok(items) => {
                        list.items = Some(items);
                        list.error = None;
                    }
                    Err(e) => list.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A tab's mods or packs; under the worlds, their data packs.
    pub(super) fn render_rust_content_tab(
        &mut self,
        tab: DetailTab,
        det: &OpenInstance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_installed(&det.rel, cx);
        let kind = kind_of(tab);
        let list = &self.rust_content.installed;
        let error = list.error.clone();
        let is_first_load = list.items.is_none() && list.loading;
        let items: Vec<InstalledContent> = list
            .items
            .iter()
            .flatten()
            .filter(|item| Some(item.kind.catalog_kind()) == kind)
            .cloned()
            .collect();

        let mut out = div().w_full().flex().flex_col().gap(rem(12.0));
        out = out.children(error.map(|e| message_box("error", e, true)));
        if tab == DetailTab::World {
            out = out.child(self.render_details_list(tab, det, cx));
            let worlds = worlds_of(&det.rel);
            if !worlds.is_empty() {
                out = out.child(section_label("Data packs"));
                out = out.child(self.data_pack_buttons(&det.rel, worlds, cx));
            }
        }
        if is_first_load {
            let ring = m3e_circular_indicator(20.0, self.now_ms(), None, true);
            return out.child(ring).into_any_element();
        }
        if items.is_empty() && tab != DetailTab::World {
            return out.child(self.empty_rust_tab(tab, cx)).into_any_element();
        }
        let mut rows = m3_list();
        for item in items {
            rows = rows.child(self.installed_row(&det.rel, item, cx));
        }
        out.child(rows).into_any_element()
    }

    fn empty_rust_tab(&self, tab: DetailTab, cx: &mut Context<Self>) -> Div {
        let (icon, title, text) = match tab {
            DetailTab::Mods => (
                "extension",
                "No mods installed",
                "Add .hmod files, or browse mods on Discover.",
            ),
            DetailTab::Shaderpacks => (
                "auto_awesome",
                "No shader packs installed",
                "Import a .hshader or .zip to light the game up.",
            ),
            _ => (
                "palette",
                "No resource packs installed",
                "Import a .zip to change the look of the game.",
            ),
        };
        empty_state(icon, title, text).w_full().py(rem(8.0)).child(
            material_button("java-details-empty-add", ButtonVariant::Tonal)
                .icon(button_icon("add"))
                .child("Add more...")
                .on_click(cx.listener(|this, _, _, cx| this.import_details_content(cx))),
        )
    }

    fn data_pack_buttons(
        &self,
        rel: &str,
        worlds: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for world in worlds {
            let rel = rel.to_owned();
            let label = format!("Add to {world}...");
            row = row.child(
                material_button(
                    SharedString::from(format!("java-details-datapack-{world}")),
                    ButtonVariant::Tonal,
                )
                .button_size(ButtonSize::Small)
                .icon(button_icon("add"))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let world = Some(world.clone());
                    this.add_rust_files(rel.clone(), CatalogKind::DataPack, world, cx);
                })),
            );
        }
        row
    }

    fn installed_row(
        &self,
        rel: &str,
        item: InstalledContent,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut lines = vec![(facts_of(&item), ColorRole::ON_SURFACE_VARIANT)];
        if let Some(reason) = &item.revoked {
            lines.push((format!("Taken down: {reason}"), ColorRole::ERROR));
        }
        let mut actions = Vec::new();
        if let Some(enabled) = item.enabled {
            let (rel, item) = (rel.to_owned(), item.clone());
            actions.push(
                MaterialSwitch::new(
                    SharedString::from(format!("java-rust-switch-{}", item.file)),
                    format!("Use {}", item.name),
                )
                .checked(enabled)
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.switch_rust_content(rel.clone(), item.clone(), *on, cx);
                }))
                .into_any_element(),
            );
        }
        let (rel, target) = (rel.to_owned(), item.clone());
        actions.push(
            IconButton::new(
                SharedString::from(format!("java-rust-remove-{}", item.file)),
                button_icon("delete"),
                "Delete",
            )
            .button_size(ButtonSize::ExtraSmall)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.remove_rust_content(rel.clone(), target.clone(), cx);
            }))
            .into_any_element(),
        );
        let id = format!("java-rust-item-{}", item.file);
        content_row(id, icon_of(item.kind), item.name, lines, actions)
    }

    fn switch_rust_content(
        &mut self,
        rel: String,
        item: InstalledContent,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        let names = [format!("{} {}", item.name, item.version)];
        let must_ask = on && item.native;
        let go = move |this: &mut Self, cx: &mut Context<Self>| {
            let name = item.name.clone();
            this.change_installed(
                move || set_enabled_blocking(&rel, &item.file, on),
                move |e| format!("Could not switch {name}: {e:#}"),
                None,
                cx,
            );
        };
        match must_ask {
            true => self.ask_native(&names, "Turn on", go, cx),
            false => go(self, cx),
        }
    }

    /// Remove an item, asking first when other mods need it.
    fn remove_rust_content(
        &mut self,
        rel: String,
        item: InstalledContent,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let (of_rel, of_file) = (rel.clone(), item.file.clone());
            let needed_by = cx
                .background_executor()
                .spawn(async move { dependents_blocking(&of_rel, &of_file) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.engine != Engine::Rust {
                    return;
                }
                let name = item.name.clone();
                let go = move |this: &mut Self, cx: &mut Context<Self>| {
                    if this.is_busy_rust(&rel, cx) {
                        return;
                    }
                    let name = item.name.clone();
                    let done = format!("Deleted {name}");
                    this.change_installed(
                        move || remove_blocking(&rel, &item.file),
                        move |e| format!("Could not delete {name}: {e:#}"),
                        Some(done),
                        cx,
                    );
                };
                match needed_by {
                    Ok(names) if names.is_empty() => go(this, cx),
                    Ok(names) => {
                        let text = format!(
                            "These mods need {name} and won't work without it:\n\n{}",
                            names.join("\n")
                        );
                        this.ask(format!("Delete {name}?"), text, "Delete", go, cx);
                    }
                    Err(e) => this.set_notice(format!("Could not delete {name}: {e:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    /// Run a quick change of the open instance and read it again.
    fn change_installed<T: Send + 'static>(
        &mut self,
        change: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        failed: impl FnOnce(anyhow::Error) -> String + 'static,
        done: Option<String>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { change() }).await;
            let _ = this.update(cx, |this, cx| {
                match (result, done) {
                    (Err(e), _) => this.set_notice(failed(e), true, cx),
                    (Ok(_), Some(text)) => this.set_notice(text, false, cx),
                    (Ok(_), None) => {}
                }
                this.rescan_open_details();
                cx.notify();
            });
        })
        .detach();
    }

    /// "Import from file..." of a content tab.
    pub(super) fn import_rust_files(
        &mut self,
        rel: String,
        tab: DetailTab,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = kind_of(tab) {
            self.add_rust_files(rel, kind, None, cx);
        }
    }

    fn add_rust_files(
        &mut self,
        rel: String,
        kind: CatalogKind,
        world: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        let prompt = match kind {
            CatalogKind::Mod => "Select Horizon mods (.hmod)",
            CatalogKind::Shader => "Select shader packs (.hshader, .zip)",
            CatalogKind::DataPack => "Select data packs (.zip)",
            _ => "Select resource packs (.zip)",
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let results: Vec<anyhow::Result<InstalledContent>> = cx
                .background_executor()
                .spawn(async move {
                    let add = |path: &PathBuf| add_file_blocking(&rel, path, kind, world.as_deref());
                    paths.iter().map(add).collect()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.report_added(results, cx);
                this.rescan_open_details();
                cx.notify();
            });
        })
        .detach();
    }

    fn report_added(
        &mut self,
        results: Vec<anyhow::Result<InstalledContent>>,
        cx: &mut Context<Self>,
    ) {
        let (mut added, mut off, mut native, mut errors) = (0, false, false, Vec::new());
        for result in results {
            match result {
                Ok(item) => {
                    added += 1;
                    off |= item.enabled == Some(false);
                    native |= item.native;
                }
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if added > 0 {
            let hint = match (native && !NATIVE_MODS_READY, off) {
                (true, _) => native_mod_note(),
                (false, true) => "Turn it on with its switch.",
                (false, false) => "",
            };
            let text = format!("Added {added} item(s) to the instance. {hint}");
            self.set_notice(text.trim_end(), false, cx);
        }
        if !errors.is_empty() {
            self.set_notice(format!("Could not add content: {}", errors.join("; ")), true, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{facts_of, ContentKind, InstalledContent};
    use crate::launcher::rust::index::Provider;

    #[test]
    fn a_row_says_what_an_item_is_and_where_it_is_from() {
        let item = InstalledContent {
            file: "horizon-native-mods/zoom.hmod".into(),
            id: Some("zoom".into()),
            kind: ContentKind::NativeMod,
            name: "Zoom".into(),
            version: "1.2.0".into(),
            enabled: Some(false),
            provider: Some(Provider::Horizon),
            native: true,
            signed: true,
            pack: None,
            revoked: None,
        };
        assert_eq!(facts_of(&item), "Native mod · 1.2.0 · Horizon · Signed");
        let pack = InstalledContent {
            file: "saves/Home/datapacks/rules.zip".into(),
            kind: ContentKind::DataPack,
            version: String::new(),
            provider: None,
            signed: false,
            ..item
        };
        assert_eq!(facts_of(&pack), "Data pack · Added by hand · in Home");
    }
}
