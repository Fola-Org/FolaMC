//! The mod page: what opens when a Discover mod's Install is clicked.
//!
//! The page loads the project's installable content from its provider
//! (Modrinth / CurseForge): icon, name, author, tags, stats, description
//! and — the part the install flow needs — the version pickers (game
//! version, loader, file) filled from the provider's real file list.
//!
//! "Install into instance" then lists ONLY the instances that can run
//! the picked file (same loader + same game version: a `fabric 1.21`
//! file never lists Vanilla instances, or 1.20 ones), and the chosen
//! instance downloads the file straight into its `minecraft/mods`.

use std::rc::Rc;

use super::*;
use crate::launcher::java::catalog::CatalogItem;
use crate::launcher::java::modinstall::{self, ModFile, ModFiles};

/// The mod page's state.
pub(super) struct ModPage {
    pub open: bool,
    pub item: Rc<CatalogItem>,
    /// The provider's file list (None while loading).
    pub files: Option<ModFiles>,
    pub error: Option<String>,
    /// Pickers: selected indices into `files.game_versions` / `loaders`,
    /// and the file menu's own open state.
    pub game_version: usize,
    pub loader: usize,
    pub file: usize,
    pub gv_menu_open: bool,
    pub loader_menu_open: bool,
    pub file_menu_open: bool,
    /// True while the instance picker step shows.
    pub picking: bool,
    /// A download in flight (the label shows in the page).
    pub busy: Option<String>,
}

/// An empty placeholder item (the page is only rendered while open,
/// where a real item always replaced it).
fn empty_item() -> Rc<CatalogItem> {
    Rc::new(CatalogItem {
        id: String::new(),
        source: crate::launcher::java::catalog::CatalogSource::Modrinth,
        kind: crate::launcher::java::catalog::CatalogKind::Mod,
        title: String::new(),
        author: String::new(),
        description: String::new(),
        icon_url: None,
        downloads: 0,
        follows: 0,
        categories: Vec::new(),
        versions: Vec::new(),
        url: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        accent: None,
    })
}

impl ModPage {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            item: empty_item(),
            files: None,
            error: None,
            game_version: 0,
            loader: 0,
            file: 0,
            gv_menu_open: false,
            loader_menu_open: false,
            file_menu_open: false,
            picking: false,
            busy: None,
        }
    }

    /// The files matching the current picks.
    pub(super) fn matching(&self) -> Vec<ModFile> {
        let Some(files) = &self.files else {
            return Vec::new();
        };
        let Some(version) = files.game_versions.get(self.game_version) else {
            return Vec::new();
        };
        let Some(loader) = files.loaders.get(self.loader) else {
            return Vec::new();
        };
        files
            .matching(version, loader)
            .into_iter()
            .cloned()
            .collect()
    }

    /// The currently picked file (cloned for the install flow).
    pub(super) fn picked_file(&self) -> Option<ModFile> {
        self.matching().get(self.file).cloned()
    }

    /// The picked (game version, loader) pair.
    pub(super) fn picked_target(&self) -> Option<(String, String)> {
        let files = self.files.as_ref()?;
        let version = files.game_versions.get(self.game_version)?.clone();
        let loader = files.loaders.get(self.loader)?.clone();
        Some((version, loader))
    }
}

impl JavaClientView {
    /// Discover ▸ a mod's Install opens the mod page (modpacks keep the
    /// create-instance flow until the modpack import lands).
    pub(super) fn open_mod_page(&mut self, item: Rc<CatalogItem>, cx: &mut Context<Self>) {
        if let Some(url) = item.icon_url.clone() {
            self.icon_path_for(&url);
        }
        self.mod_page = ModPage {
            open: true,
            item,
            files: None,
            error: None,
            game_version: 0,
            loader: 0,
            file: 0,
            gv_menu_open: false,
            loader_menu_open: false,
            file_menu_open: false,
            picking: false,
            busy: None,
        };
        cx.notify();

        let source = self.mod_page.item.source;
        let id = self.mod_page.item.id.clone();
        let id_for_guard = id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { modinstall::fetch_mod_files_blocking(source, &id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.mod_page.open || this.mod_page.item.id != id_for_guard {
                    // Closed, or another project's page opened meanwhile.
                    return;
                }
                match result {
                    Ok(files) => {
                        // Defaults: the item's primary loader when the
                        // provider has files for it, else the first loader;
                        // then the newest game version that loader covers.
                        let primary = this.mod_page.item.primary_loader().to_string();
                        let loader = files
                            .loaders
                            .iter()
                            .position(|l| *l == primary)
                            .unwrap_or(0);
                        let game_version = files
                            .game_versions
                            .iter()
                            .position(|v| !files.matching(v, &files.loaders[loader]).is_empty())
                            .unwrap_or(0);
                        this.mod_page.files = Some(files);
                        this.mod_page.loader = loader;
                        this.mod_page.game_version = game_version;
                        this.mod_page.file = 0;
                    }
                    Err(e) => {
                        this.mod_page.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Install the picked file into one matching instance.
    pub(super) fn install_mod_into_instance(
        &mut self,
        rel: String,
        instance_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.mod_page.picked_file() else {
            return;
        };
        let file_label = file.label.clone();
        self.mod_page.busy = Some(format!("Downloading {file_label}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { modinstall::download_mod_into_instance_blocking(&rel, &file) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mod_page.busy = None;
                match result {
                    Ok(dest) => {
                        this.mod_page.open = false;
                        this.refresh_instances();
                        this.rescan_open_details();
                        this.set_notice(
                            format!("Installed {} into {instance_name}.", dest.display()),
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        this.mod_page.error = Some(format!("{e:#}"));
                        this.set_notice(format!("Could not install {file_label}: {e:#}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The mod page: header (icon / name / author / tags / stats), the
    /// description, the version pickers and the install step.
    pub(super) fn render_mod_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let item = self.mod_page.item.clone();
        let busy = self.mod_page.busy.clone();

        // The header: provider icon (live-resolved), title, author, tags.
        let icon_path = item
            .icon_url
            .as_deref()
            .and_then(|url| self.icon_path_for(url));
        let icon: AnyElement = if let Some(path) = icon_path {
            img(path)
                .size(px(72.0))
                .rounded(px(20.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            div()
                .size(px(72.0))
                .rounded(px(20.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon("extension", 32.0, ColorRole::ON_SURFACE_VARIANT))
                .into_any_element()
        };

        let mut tags = div().flex().flex_row().flex_wrap().gap(rem(6.0));
        for tag in item.categories.iter().take(6) {
            tags = tags.child(
                m3_type(div(), TypeRole::LabelMedium)
                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                    .px(rem(8.0))
                    .py(rem(2.0))
                    .rounded_full()
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .child(tag.clone()),
            );
        }

        let stat = |icon_name: &str, label: &str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .child(role_icon(icon_name, 14.0, ColorRole::ON_SURFACE_VARIANT))
                .child(
                    m3_type(div(), TypeRole::LabelSmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(label.to_string()),
                )
        };
        let stats_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .child(stat("download", &format_count(item.downloads)))
            .children(if item.follows > 0 {
                Some(stat("favorite", &format_count(item.follows)))
            } else {
                None
            })
            .children(if item.updated_at.is_empty() {
                None
            } else {
                Some(stat(
                    "update",
                    &format!("updated {}", relative_time(&item.updated_at)),
                ))
            })
            .child(stat("link", item.source.label()));

        let header = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(rem(14.0))
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(
                        div().overflow_hidden().child(
                            m3_type(div(), TypeRole::TitleLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(item.title.clone()),
                        ),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(item.author.clone()),
                    )
                    .child(tags)
                    .child(stats_row),
            );

        // The pickers: game version, loader, then the file list for the
        // pair. The provider's own data fills them. (A local snapshot so
        // the borrowed &str options outlive the self borrows below.)
        let files_snapshot = self.mod_page.files.clone();
        let matching = self.mod_page.matching();
        let mut body = div().flex().flex_col().gap(rem(14.0));

        if let Some(files) = &files_snapshot {
            if !files.game_versions.is_empty() && !files.loaders.is_empty() {
                let gv_value = files
                    .game_versions
                    .get(self.mod_page.game_version)
                    .cloned()
                    .unwrap_or_default();
                let loader_value = files
                    .loaders
                    .get(self.mod_page.loader)
                    .cloned()
                    .unwrap_or_default();
                let file_value = matching
                    .get(self.mod_page.file)
                    .map(|f| f.label.clone())
                    .unwrap_or_else(|| "No file for this pick".to_string());
                let file_detail = matching.get(self.mod_page.file).map(|f| {
                    format!(
                        "{}{}",
                        if f.date_published.is_empty() {
                            String::new()
                        } else {
                            format!("{} · ", relative_time(&f.date_published))
                        },
                        if f.size > 0 {
                            super::settings::human_bytes(f.size)
                        } else {
                            String::new()
                        }
                    )
                });

                let gv_options: Vec<&str> = files
                    .game_versions
                    .iter()
                    .take(30)
                    .map(|v| v.as_str())
                    .collect();
                let loader_options: Vec<&str> = files.loaders.iter().map(|l| l.as_str()).collect();
                let file_options: Vec<&str> =
                    matching.iter().take(30).map(|f| f.label.as_str()).collect();

                body = body
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .flex_wrap()
                            .child(menu_select(
                                "java-mod-gv",
                                "Minecraft",
                                "deployed_code",
                                &gv_value,
                                &gv_options,
                                self.mod_page.game_version,
                                self.mod_page.gv_menu_open,
                                {
                                    let view = view.clone();
                                    move |open: &bool, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.mod_page.gv_menu_open = *open;
                                            cx.notify();
                                        });
                                    }
                                },
                                &view,
                                |this, idx, _window, cx| {
                                    this.mod_page.game_version = idx;
                                    this.mod_page.file = 0;
                                    cx.notify();
                                },
                            ))
                            .child(menu_select(
                                "java-mod-loader",
                                "Loader",
                                "extension",
                                &loader_value,
                                &loader_options,
                                self.mod_page.loader,
                                self.mod_page.loader_menu_open,
                                {
                                    let view = view.clone();
                                    move |open: &bool, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.mod_page.loader_menu_open = *open;
                                            cx.notify();
                                        });
                                    }
                                },
                                &view,
                                |this, idx, _window, cx| {
                                    this.mod_page.loader = idx;
                                    this.mod_page.file = 0;
                                    cx.notify();
                                },
                            ))
                            .child(menu_select(
                                "java-mod-file",
                                "Version",
                                "history",
                                &file_value,
                                &file_options,
                                self.mod_page.file,
                                self.mod_page.file_menu_open,
                                {
                                    let view = view.clone();
                                    move |open: &bool, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.mod_page.file_menu_open = *open;
                                            cx.notify();
                                        });
                                    }
                                },
                                &view,
                                |this, idx, _window, cx| {
                                    this.mod_page.file = idx;
                                    cx.notify();
                                },
                            )),
                    )
                    .children(file_detail.map(|detail| {
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(detail)
                    }));
            }
        } else if self.mod_page.error.is_none() {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .py(rem(6.0))
                    .child(role_icon("progress_activity", 18.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Loading versions from the provider…"),
                    ),
            );
        }

        if let Some(error) = self.mod_page.error.clone() {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .p(rem(12.0))
                    .rounded(px(18.0))
                    .bg(color(ColorRole::ERROR_CONTAINER))
                    .child(role_icon("cloud_off", 18.0, ColorRole::ON_ERROR_CONTAINER))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                            .flex_1()
                            .min_w_0()
                            .child(error),
                    ),
            );
        }

        // The install step: the matching instances, ONLY the ones whose
        // loader + game version equal the pick (fabric 1.21 never lists
        // Vanilla or 1.20).
        let target = self.mod_page.picked_target();
        let mut content = div().flex().flex_col().gap(rem(14.0)).child(header);

        if let Some((game_version, loader)) = target.clone() {
            let section_title = if self.mod_page.picking {
                format!("Install into a {loader} {game_version} instance")
            } else {
                format!("{loader} · {game_version}")
            };
            content = content.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(6.0))
                    .child(role_icon("extension", 16.0, ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(section_title),
                    ),
            );

            if self.mod_page.picking || self.mod_page.busy.is_some() {
                let tiles = self.instance_tiles.clone();
                let mut matched = 0usize;
                let mut rows = m3_list();
                for tile in tiles.iter() {
                    if !modinstall::instance_supports_file(&tile.cfg, &game_version, &loader) {
                        continue;
                    }
                    matched += 1;
                    let rel = tile.rel.clone();
                    let name = tile.cfg.name.clone();
                    let meta = format!("{} · {}", tile.cfg.loader, tile.cfg.game_version);
                    let group = tile
                        .group
                        .as_deref()
                        .map(|g| format!(" in {g}"))
                        .unwrap_or_default();
                    let row_view = view.clone();
                    let row_name = name.clone();
                    rows = rows.child(
                        MaterialCard::new(
                            SharedString::from(format!("java-mod-page-inst-{rel}")),
                            CardVariant::Filled,
                        )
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
                                        .child(role_icon(
                                            "deployed_code",
                                            18.0,
                                            ColorRole::ON_SECONDARY_CONTAINER,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(rem(1.0))
                                        .child(
                                            div().overflow_hidden().child(
                                                m3_type(div(), TypeRole::TitleSmall)
                                                    .text_color(color(ColorRole::ON_SURFACE))
                                                    .truncate()
                                                    .child(row_name),
                                            ),
                                        )
                                        .child(
                                            m3_type(div(), TypeRole::BodySmall)
                                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                                .child(format!("{meta}{group}")),
                                        ),
                                )
                                .child(
                                    material_button(
                                        SharedString::from(format!("java-mod-install-{rel}")),
                                        ButtonVariant::Filled,
                                    )
                                    .button_size(ButtonSize::Small)
                                    .icon(button_icon("download"))
                                    .child("Install")
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = row_view.update(cx, |this, cx| {
                                                this.install_mod_into_instance(
                                                    rel.clone(),
                                                    name.clone(),
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                ),
                        ),
                    );
                }
                if matched == 0 {
                    let empty_title = format!("No {loader} {game_version} instance");
                    let empty_body = format!(
                        "Only instances running {loader} on {game_version} can take \
                         this file — create one, or pick another version."
                    );
                    content = content.child(
                        empty_state("search_off", &empty_title, &empty_body)
                            .w_full()
                            .py(rem(8.0)),
                    );
                } else {
                    content = content.child(rows);
                }
            }
        }

        content = content.child(body);

        let can_install = self.mod_page.picked_file().is_some() && busy.is_none();
        let picking_now = self.mod_page.picking || self.mod_page.busy.is_some();
        let install_label = match (&self.mod_page.busy, picking_now) {
            (Some(busy), _) => busy.clone(),
            (None, true) => "Picking an instance…".to_string(),
            (None, false) => "Install into instance".to_string(),
        };

        let dialog = MaterialDialog::new("java-mod-page")
            .size(DialogSize::Large)
            .width(720.0)
            .headline(item.title.clone())
            .close_button("Close")
            .content(dialog_content(content))
            .action(
                material_button("java-mod-page-close", ButtonVariant::Text)
                    .child("Close")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mod_page.open = false;
                        cx.notify();
                    })),
            )
            .action(if picking_now {
                material_button("java-mod-page-back", ButtonVariant::Tonal)
                    .icon(button_icon("arrow_back"))
                    .child("Versions")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mod_page.picking = false;
                        cx.notify();
                    }))
            } else {
                material_button("java-mod-page-install", ButtonVariant::Filled)
                    .icon(button_icon(if can_install { "download" } else { "block" }))
                    .child(install_label)
                    .when(!can_install, |b| b.disabled(true))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mod_page.picking = true;
                        cx.notify();
                    }))
            })
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.mod_page.open = false;
                        cx.notify();
                    });
                }
            });
        let _ = window;
        self.dialog_layer(
            "java-mod-page",
            dialog,
            |this, cx| {
                this.mod_page.open = false;
                cx.notify();
            },
            cx,
        )
    }
}
