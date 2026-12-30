//! Discover in Rust mode: mods, shaders and modpacks come from Horizon's own
//! index, resource and data packs from Modrinth and CurseForge as in Java
//! mode.

use crate::scale::sx;
use super::rust_content::{message_box, COMING_SOON};
use super::*;
use crate::launcher::rust::index::{HorizonItem, Provider, SearchQuery, SortBy};

/// Modpacks, mods and shaders in `DISCOVER_TABS`.
fn is_index_tab(tab: usize) -> bool {
    matches!(tab, 0 | 1 | 4)
}

fn provider_id(provider: Provider) -> &'static str {
    match provider {
        Provider::Horizon => "horizon",
        Provider::Sunrise => "sunrise",
    }
}

impl CatalogRowVm {
    fn from_horizon(item: HorizonItem, icon_path: Option<PathBuf>) -> Self {
        let marks = [("Native", item.native), ("Signed", item.signed)];
        let tags = marks
            .into_iter()
            .filter(|(_, applies)| *applies)
            .map(|(mark, _)| mark.to_string())
            .chain(item.categories)
            .take(4)
            .collect();
        Self {
            author_label: format!("by {}", item.author),
            updated_label: day_label(&item.updated_at),
            downloads_label: format_count(item.downloads),
            follows_label: format_count(item.follows),
            loader_label: item.provider.label(),
            tags,
            title: item.title,
            description: item.description,
            accent: icon_path
                .as_deref()
                .and_then(crate::launcher::java::catalog::dominant_icon_color),
            icon_path,
            kind: item.kind,
            source_label: item.provider.label(),
            target: RowTarget::Horizon(item.id),
        }
    }
}

/// How long ago a `YYYY-MM-DD` day was.
pub(super) fn day_label(day: &str) -> String {
    relative_time(&format!("{day}T00:00:00Z"))
}

impl JavaClientView {
    /// Does this Discover tab show Horizon's index?
    pub(super) fn shows_rust_index(&self, tab: usize) -> bool {
        self.engine == Engine::Rust && is_index_tab(tab)
    }

    /// Modrinth or CurseForge, for the engine on screen.
    pub(super) fn catalog_source(&self) -> CatalogSource {
        match self.engine {
            Engine::Java => self.discover_source,
            Engine::Rust => self.rust_content.pack_source,
        }
    }

    pub(super) fn set_catalog_source(&mut self, source: CatalogSource) {
        match self.engine {
            Engine::Java => self.discover_source = source,
            Engine::Rust => self.rust_content.pack_source = source,
        }
    }

    /// The providers follow the tab: resource packs have none of the Rust
    /// ones, and coming back starts at Horizon.
    pub(super) fn note_discover_tab(&mut self, tab: usize) {
        self.rust_content.category = None;
        if !is_index_tab(tab) {
            self.rust_content.provider = Provider::Horizon;
        }
    }

    pub(super) fn ensure_rust_rows(
        &mut self,
        kind: CatalogKind,
        query: &str,
        view_count: usize,
        cx: &mut Context<Self>,
    ) {
        self.ensure_rust_index(cx);
        if !self.discover_items_dirty {
            return;
        }
        self.discover_items_dirty = false;
        self.discover_rows.clear();
        self.discover_total = 0;
        let state = &self.rust_content;
        let Some(loaded) = state.index.clone().filter(|_| state.provider.is_available()) else {
            return;
        };
        let page = loaded.index.search(&SearchQuery {
            text: query.trim().to_owned(),
            category: state.category.clone(),
            sort: state.sort,
            limit: if view_count == 0 { usize::MAX } else { view_count },
            ..SearchQuery::new(kind)
        });
        self.discover_total = page.total;
        for item in page.items {
            let icon = item.icon_url.as_deref().and_then(|url| self.icon_path_for(url));
            self.discover_rows.push(Rc::new(CatalogRowVm::from_horizon(item, icon)));
        }
    }

    pub(super) fn rust_source_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let switch = ConnectedButtonGroup::new("java-discover-provider", "Content source")
            .options(Provider::ALL.map(|provider| (provider_id(provider), provider.label())))
            .icon("horizon", button_icon("public"))
            .icon("sunrise", button_icon("light_mode"))
            .selected(provider_id(self.rust_content.provider))
            .segmented()
            .on_change(move |value: &SharedString, _window, cx| {
                let picked = Provider::ALL.into_iter().find(|p| provider_id(*p) == value.as_ref());
                let _ = view.update(cx, |this, cx| {
                    if let Some(provider) = picked {
                        this.rust_content.provider = provider;
                        this.rust_filter_changed(cx);
                    }
                });
            });
        // Without this row the segments would squeeze the search field away.
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .child(switch)
            .into_any_element()
    }

    fn rust_filter_changed(&mut self, cx: &mut Context<Self>) {
        self.discover_items_dirty = true;
        self.note_content_changed(self.now_ms());
        cx.notify();
    }

    /// The sort and category menus of the index tabs.
    pub(super) fn rust_filters(&self, kind: CatalogKind, cx: &mut Context<Self>) -> AnyElement {
        const SORT_POPUP: &str = "java-discover-rust-sort-popup";
        const CATEGORY_POPUP: &str = "java-discover-category-popup";
        let view = cx.entity().downgrade();
        let state = &self.rust_content;
        let sorts = SortBy::ALL.map(SortBy::label);
        let sort_menu = menu_select(
            "java-discover-rust-sort",
            "Sort by",
            "sort",
            state.sort.label(),
            &sorts,
            SortBy::ALL.iter().position(|sort| *sort == state.sort).unwrap_or(0),
            self.open_menu == Some(SORT_POPUP),
            cx.listener(|this, open: &bool, _, cx| this.set_menu_open(SORT_POPUP, *open, cx)),
            &view,
            |this, picked, _window, cx| {
                this.rust_content.sort = SortBy::ALL[picked];
                this.rust_filter_changed(cx);
            },
        );

        let found = state.index.as_ref().map(|loaded| loaded.index.categories(kind));
        let names: Vec<String> =
            found.unwrap_or_default().into_iter().map(|(name, _)| name).collect();
        let mut options = vec!["All"];
        options.extend(names.iter().map(String::as_str));
        let current = state.category.as_deref().unwrap_or("All");
        let active = options.iter().position(|name| *name == current).unwrap_or(0);
        let category_menu = menu_select(
            "java-discover-category",
            "Category",
            "category",
            current,
            &options,
            active,
            self.open_menu == Some(CATEGORY_POPUP),
            cx.listener(|this, open: &bool, _, cx| this.set_menu_open(CATEGORY_POPUP, *open, cx)),
            &view,
            {
                let names = names.clone();
                move |this, picked, _window, cx| {
                    this.rust_content.category =
                        picked.checked_sub(1).and_then(|i| names.get(i).cloned());
                    this.rust_filter_changed(cx);
                }
            },
        );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(8.0))
            .child(sort_menu)
            .child(category_menu)
            .into_any_element()
    }

    /// The line over a list that may be out of date.
    pub(super) fn rust_offline_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.rust_content.provider.is_available() {
            return None;
        }
        let notice = self.rust_content.index.as_ref()?.offline_notice()?;
        let retry = material_button("java-discover-offline-retry", ButtonVariant::Text)
            .button_size(ButtonSize::Small)
            .child("Try again")
            .on_click(cx.listener(|this, _, _, cx| this.load_rust_index(true, cx)));
        Some(message_box("cloud_off", notice, false).child(retry).into_any_element())
    }

    /// What an index tab shows instead of rows.
    pub(super) fn render_rust_empty(
        &self,
        tab: usize,
        query: &str,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.rust_content;
        let what = DISCOVER_TABS[tab].0.to_lowercase();
        let is_filtered = !query.trim().is_empty() || state.category.is_some();
        let (icon, title, text) = if !state.provider.is_available() {
            ("schedule", COMING_SOON.to_string(), String::new())
        } else if let Some(error) = &state.error {
            ("cloud_off", format!("Could not load {what}"), error.clone())
        } else if is_filtered {
            (
                "search_off",
                "No matches".to_string(),
                format!("Horizon has no {what} like that. Try other words or another category."),
            )
        } else {
            ("search_off", format!("No {what} yet"), "Horizon's list has none so far.".to_string())
        };
        let mut content = empty_state(icon, &title, &text);
        if state.provider.is_available() && !is_filtered {
            content = content.child(div().h(sx(10.0))).child(
                material_button("java-discover-rust-retry", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Medium)
                    .icon(button_icon("refresh"))
                    .child("Fetch again")
                    .on_click(cx.listener(|this, _, _, cx| this.load_rust_index(true, cx))),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
            .child(
                MaterialCard::new("java-discover-empty", CardVariant::Filled)
                    .rounded(sx(28.0))
                    .child(div().p(rem(28.0)).child(content)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{is_index_tab, DISCOVER_TABS};

    #[test]
    fn packs_for_every_client_stay_with_modrinth_and_curseforge() {
        let ours: Vec<&str> = DISCOVER_TABS
            .iter()
            .enumerate()
            .filter(|(tab, _)| is_index_tab(*tab))
            .map(|(_, (label, _))| *label)
            .collect();
        assert_eq!(ours, ["Modpacks", "Mods", "Shaders"]);
    }
}
