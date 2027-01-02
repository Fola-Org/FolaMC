//! The mod page: what opens when a Discover mod's Install is clicked.
//!
//! The page is a popup, not a whole screen: a Large dialog that grows out
//! of the card's Install button on the bouncy spring and shrinks back into
//! it when closed, while Discover stays mounted under it (`render_mod_page`;
//! the travel itself is `dialogs::install_travel`).
//!
//! The page loads the project's installable content from its provider
//! (Modrinth / CurseForge / FTB): icon, name, author, tags, stats, description
//! and — the part the install flow needs — the version pickers (game
//! version, loader, file) filled from the provider's real file list. An FTB
//! pack's files are its versions' manifests, which Install keeps as
//! `.ftbpack` pointers for the installer.
//!
//! "Install into instance" then lists ONLY the instances that can run
//! the picked file (same loader + same game version: a `fabric 1.21`
//! file never lists Vanilla instances, or 1.20 ones), and the chosen
//! instance downloads the file straight into its `minecraft/mods`.

use crate::scale::sx;
use std::rc::Rc;

use super::*;
use crate::launcher::java::catalog::CatalogItem;
use crate::launcher::java::modinstall::{self, InstalledOrigin, ModFile, ModFiles};
use super::dialogs::{install_travel, resting_rect, tracked_surface, Control, Face, RestingBounds};
use super::preparing::{fading, unseen};
use super::rust_content::{scrolling, section_label, DIALOG_CHROME};
use super::update_popup::PopupMotion;

fn java_instance_dir(rel: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(!rel.is_empty(), "no instance selected");
    Ok(crate::launcher::config::java_instances_dir()?.join(rel))
}

/// One available update the check found.
#[derive(Clone, Debug)]
pub(super) struct ModUpdate {
    pub filename: String,
    /// The installed version's label.
    pub current: String,
    /// The newest matching file on the provider.
    pub file: ModFile,
    /// "modrinth" / "curseforge" / "ftb" (from the origin registry).
    pub source: String,
    pub project_id: String,
    /// True once this row was re-downloaded.
    pub updated: bool,
}

/// The "Mod updates" dialog's state.
pub(super) struct UpdateCheck {
    pub open: bool,
    pub rel: String,
    pub checking: bool,
    pub updates: Vec<ModUpdate>,
    pub error: Option<String>,
    pub busy_file: Option<String>,
}

impl UpdateCheck {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            rel: String::new(),
            checking: false,
            updates: Vec::new(),
            error: None,
            busy_file: None,
        }
    }
}

/// The mod page's state.
pub(super) struct ModPage {
    /// The popup's way in and out on the bouncy spring: 0 at the Install
    /// button it grows out of, 1 in its own place, and back on close. It
    /// stays mounted until the way back has played.
    pub motion: PopupMotion,
    /// Where the Install button that opened the popup rested, in window
    /// coordinates: where the window grows from, and where it returns. None
    /// when the button's rect was never recorded — the popup is then simply
    /// there, with the plain entrance.
    pub origin: Option<Bounds<Pixels>>,
    /// The popup's own rect, recorded by a canvas whenever it is laid out.
    /// While it travels only the size is trusted (the window carries the
    /// popup, so its place is not its resting one); the plain layer records
    /// the whole rect at rest.
    pub rest_bounds: RestingBounds,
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
pub(super) fn empty_item() -> CatalogItem {
    CatalogItem {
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
    }
}

impl ModPage {
    pub(super) fn new() -> Self {
        Self {
            motion: PopupMotion::default(),
            origin: None,
            rest_bounds: Arc::default(),
            item: Rc::new(empty_item()),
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

    /// The files matching the current picks (an empty provider loader
    /// list — shader packs — picks "Any").
    pub(super) fn matching(&self) -> Vec<ModFile> {
        let Some(files) = &self.files else {
            return Vec::new();
        };
        let Some(version) = files.game_versions.get(self.game_version) else {
            return Vec::new();
        };
        let loader = files
            .loaders
            .get(self.loader)
            .cloned()
            .unwrap_or_else(|| "Any".into());
        files
            .matching(version, &loader)
            .into_iter()
            .cloned()
            .collect()
    }

    /// The currently picked file (cloned for the install flow).
    pub(super) fn picked_file(&self) -> Option<ModFile> {
        self.matching().get(self.file).cloned()
    }

    /// The picked (game version, loader) pair — "Any" when the provider
    /// carries no loader tags.
    pub(super) fn picked_target(&self) -> Option<(String, String)> {
        let files = self.files.as_ref()?;
        let version = files.game_versions.get(self.game_version)?.clone();
        let loader = files
            .loaders
            .get(self.loader)
            .cloned()
            .unwrap_or_else(|| "Any".into());
        Some((version, loader))
    }
}

impl JavaClientView {
    /// Discover ▸ a project's Install opens the mod page as a popup out of
    /// that very button (modpacks keep the create-instance flow until the
    /// modpack import lands).
    pub(super) fn open_mod_page(&mut self, item: Rc<CatalogItem>, cx: &mut Context<Self>) {
        if let Some(url) = item.icon_url.clone() {
            self.icon_path_for(&url);
        }
        // The button that was clicked painted its rect under the project's
        // id a frame ago (`catalog_install_bounds`): the popup grows out of
        // it. Nothing recorded for this project is no origin — the popup
        // opens in place, never out of some other card's button.
        let origin = self
            .catalog_install_bounds
            .lock()
            .ok()
            .and_then(|buttons| buttons.get(&item.id).copied());
        let now = self.now_ms();
        self.mod_page = ModPage {
            motion: PopupMotion::default(),
            origin,
            rest_bounds: Arc::default(),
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
        // The window leaves the button on the bouncy spring: it grows a
        // touch past the popup's rect, then settles back onto it.
        self.mod_page.motion.show(now);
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
                if !this.mod_page.motion.open || this.mod_page.item.id != id_for_guard {
                    // Closed, or another project's page opened meanwhile.
                    return;
                }
                match result {
                    Ok(mut files) => {
                        if this.engine == Engine::Rust {
                            super::rust_page::keep_packs(&mut files);
                        }
                        // Defaults: the item's primary loader when the
                        // provider has files for it, else the first loader;
                        // then the newest game version that loader covers.
                        let primary = this.mod_page.item.primary_loader().to_string();
                        let loader = files
                            .loaders
                            .iter()
                            .position(|l| *l == primary)
                            .unwrap_or(0);
                        // Shader packs (no loader tags at all) match any
                        // loader — `matching()` already falls back to "Any"
                        // for an empty loaders list, so index it the same
                        // way instead of panicking on `loaders[loader]`
                        // (the random launch crash: "index out of bounds:
                        // the len is 0 but the index is 0").
                        let loader_tag = files
                            .loaders
                            .get(loader)
                            .cloned()
                            .unwrap_or_else(|| "Any".into());
                        let game_version = files
                            .game_versions
                            .iter()
                            .position(|v| {
                                !files.matching(v, &loader_tag).is_empty()
                            })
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
    /// The modpack branch of the content page's Install button: download
    /// the picked pack file (an FTB version's file is its manifest, kept as
    /// a `.ftbpack`), then hand it to the destination dialog (the
    /// "install into what group" step) exactly like the custom-create
    /// flow — the group pick then creates the instance and
    /// start_modpack_install takes over.
    pub(super) fn install_modpack_from_page(&mut self, cx: &mut Context<Self>) {
        if self.mod_page.busy.is_some() {
            return;
        }
        let Some(file) = self.mod_page.picked_file() else {
            return;
        };
        let Some((game_version, loader)) = self.mod_page.picked_target() else {
            return;
        };
        let item = self.mod_page.item.clone();
        let source = item.source;
        // Untagged packs ("Any") fall back to the project's primary loader
        // so the instance config stays a real loader label. An FTB version
        // names its own loader, so the pick is already one of the instance's
        // labels ("NeoForge", "Forge", "Fabric", "Quilt").
        let loader_label = if loader == "Any" {
            item.primary_loader().to_string()
        } else {
            loader
        };
        let file_label = file.label.clone();
        let filename = file.filename.clone();
        let url = file.url.clone();

        self.mod_page.busy = Some(format!("Downloading {file_label}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // The pack lands in the launcher's own cache (it must
                    // survive until the destination confirm creates the
                    // instance; temp cleanup could race that).
                    let dir = crate::launcher::data::data_dir()
                        .map(|d| d.join("launcher").join("modpack-cache"))
                        .unwrap_or_else(|_| std::path::PathBuf::from("."));
                    std::fs::create_dir_all(&dir)?;
                    // Keep the provider's file name but strip any path
                    // parts (the same rule the mod download applies). An
                    // FTB file is already named `{id}-{version}.ftbpack`.
                    let safe_name = filename
                        .trim()
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("pack")
                        .to_string();
                    anyhow::ensure!(!safe_name.is_empty() && !safe_name.contains(".."));
                    let dest = dir.join(&safe_name);
                    // Modrinth, CurseForge and Technic hand over the pack
                    // itself (a zip); an FTB file is the version's manifest
                    // (`.ftbpack`), and an ATLauncher file is the version's
                    // `Configs.json` — downloaded raw, so it is sealed as an
                    // `.atlpack` (the document plus where it came from)
                    // before it is kept. All arrive the same way: one
                    // download into the cache.
                    modinstall::download_to_blocking(&url, &dest)?;
                    if source == CatalogSource::Ftb {
                        // The manifest is checked to be one before the
                        // destination dialog opens: an error document in
                        // its place would otherwise only surface after the
                        // instance had been created for it.
                        crate::launcher::java::modpack::inspect_modpack_blocking(&dest)?;
                    }
                    if source == CatalogSource::AtLauncher {
                        // The version and the pack it belongs to are both
                        // in the file's own name (`{safeName}-{version}`),
                        // as the file list built it.
                        let (safe_name, version) = safe_name
                            .strip_suffix(".atlpack")
                            .and_then(|stem| {
                                let (pack, version) = stem.split_once('-')?;
                                Some((pack.to_string(), version.to_string()))
                            })
                            .unwrap_or_else(|| (safe_name.clone(), String::new()));
                        let raw = std::fs::read(&dest)?;
                        let sealed = crate::launcher::java::atlauncher::seal_atl_pack(
                            &raw, &safe_name, &version, &url,
                        )?;
                        std::fs::write(&dest, sealed)?;
                        // Sealed wrong is refused before the dialog, the
                        // same rule the FTB manifest follows.
                        crate::launcher::java::modpack::inspect_modpack_blocking(&dest)?;
                    }
                    anyhow::Ok(dest)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mod_page.busy = None;
                match result {
                    Ok(dest) => {
                        // Same shape the pick_modpack flow builds: the
                        // instance-to-be + the pack it installs from.
                        let mut cfg = InstanceConfig::new_java(
                            item.title.clone(),
                            loader_label,
                            game_version,
                            "Stable",
                            item.id
                                .bytes()
                                .fold(17u32, |acc, b| {
                                    acc.wrapping_mul(31).wrapping_add(b as u32)
                                }),
                        );
                        cfg.icon_symbol = Some("inventory_2".into());
                        cfg.icon_bg = Some("#6750A4".into());
                        cfg.modpack_file = Some(dest.to_string_lossy().to_string());
                        // A pointer pack (FTB, ATLauncher) names its own game
                        // version and loader: the manifest is the truth over
                        // the page's chips, which cannot see inside it.
                        if matches!(source, CatalogSource::Ftb | CatalogSource::AtLauncher) {
                            if let Ok(info) =
                                crate::launcher::java::modpack::inspect_modpack_blocking(&dest)
                            {
                                if let Some(manifest) = &info.manifest {
                                    if !manifest.game_version.is_empty() {
                                        cfg.game_version = manifest.game_version.clone();
                                    }
                                    if !manifest.loader.is_empty() {
                                        cfg.loader = manifest.loader.clone();
                                        if !manifest.loader_version.is_empty() {
                                            cfg.loader_version =
                                                manifest.loader_version.clone();
                                        }
                                    }
                                }
                            }
                        }
                        // The Instance Group Select component
                        // (modpack_groupselect) takes it from here — the
                        // group pick happens in its own dialog.
                        this.dialogs.group_select.rust_pack = None;
                        this.dialogs.group_select.pending =
                            Some(super::modpack_groupselect::DestinationPending {
                                cfg,
                                modpack: Some(dest),
                            });
                        // An install has started: the popup leaves at once,
                        // with no way back into the button — the destination
                        // dialog takes its place.
                        this.drop_mod_page(cx);
                        this.open_destination_dialog(cx);
                        cx.notify();
                    }
                    Err(e) => {
                        this.mod_page.error = Some(format!("{e:#}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn install_mod_into_instance(
        &mut self,
        rel: String,
        instance_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.mod_page.picked_file() else {
            return;
        };
        let Some((game_version, loader)) = self.mod_page.picked_target() else {
            return;
        };
        let kind = self.mod_page.item.kind;
        let source = self.mod_page.item.source;
        let project_id = self.mod_page.item.id.clone();
        let file_label = file.label.clone();
        let filename = file.filename.clone();
        let origin = InstalledOrigin {
            source: match source {
                crate::launcher::java::catalog::CatalogSource::Modrinth => "modrinth".into(),
                crate::launcher::java::catalog::CatalogSource::CurseForge => {
                    "curseforge".into()
                }
                crate::launcher::java::catalog::CatalogSource::Ftb => "ftb".into(),
                crate::launcher::java::catalog::CatalogSource::AtLauncher => {
                    "atlauncher".into()
                }
                crate::launcher::java::catalog::CatalogSource::Technic => "technic".into(),
            },
            project_id,
            label: file_label.clone(),
            game_version,
            loader,
        };
        self.mod_page.busy = Some(format!("Downloading {file_label}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<PathBuf> = cx
                .background_executor()
                .spawn(async move {
                    let dir = java_instance_dir(&rel)?;
                    let dest =
                        modinstall::download_mod_into_instance_blocking(&dir, kind, &file)?;
                    let _ = modinstall::record_origin_blocking(&dir, &filename, &origin);
                    anyhow::Ok(dest)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mod_page.busy = None;
                match result {
                    Ok(dest) => {
                        // The install has started: the popup leaves at
                        // once, with no way back into the button.
                        this.drop_mod_page(cx);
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
                        this.set_notice(
                            format!("Could not install {file_label}: {e:#}"),
                            true,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The mod page: header (icon / name / author / tags / stats), the
    /// description, the version pickers and the install step — a Large
    /// dialog. It is mounted from the first frame of its travel out of the
    /// Install button until the travel back has settled. While the travel
    /// runs it is seen through `container_transform`, which lays it out at
    /// its final size, so when the spring settles the plain layer takes over
    /// in the same place, with no jump and no second entrance (the same id).
    /// The launcher stays mounted beneath: the layer's scrim keeps it from
    /// taking clicks and scrolls.
    ///
    /// It used to be a page that took the whole window over and slid in
    /// from the right, with Discover unmounted under it.
    pub(super) fn render_mod_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let item = self.mod_page.item.clone();
        let busy = self.mod_page.busy.clone();
        // Video 7 ("loading circle doesn't load"): the loading circle is
        // the REAL animated M3E indicator, so it needs the view clock —
        // and the frame loop must stay alive while it spins (the root
        // render feeds off mod_page loading state).
        let now_ms = self.now_ms();

        // The header: provider icon (live-resolved), title, author, tags.
        let icon_path = item
            .icon_url
            .as_deref()
            .and_then(|url| self.icon_path_for(url));
        let icon: AnyElement = if let Some(path) = icon_path {
            img(path)
                .size(sx(72.0))
                .rounded(sx(20.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            div()
                .size(sx(72.0))
                .rounded(sx(20.0))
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
                .gap(sx(3.0))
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
                    .items_start()
                    // The top row names the project; here is who made it.
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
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
            // Packs have no loader; Rust mode takes nothing else from here.
            let shows_loader = !files.loaders.is_empty() && self.engine == Engine::Java;
            if !files.game_versions.is_empty() && (shows_loader || self.engine == Engine::Rust) {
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
                            .children(shows_loader.then(|| menu_select(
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
                            )))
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
                    .child(m3e_circular_indicator(18.0, now_ms, None, true))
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
                    .rounded(sx(18.0))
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
            let is_pack =
                item.kind == crate::launcher::java::catalog::CatalogKind::Modpack;
            let section_title = if self.engine == Engine::Rust {
                format!("Minecraft {game_version}")
            } else if is_pack {
                format!("{loader} · {game_version}")
            } else if self.mod_page.picking {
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

            if is_pack {
                // The modpack install step: the destination (group) pick
                // happens in the dialog that opens from the button.
                content = content.child(
                    div()
                        .w_full()
                        .rounded(radius(R_LIST))
                        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                        .p(sp(SP_4))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(sp(SP_4))
                        .child(role_icon(
                            "folder",
                            20.0,
                            ColorRole::ON_SECONDARY_CONTAINER,
                        ))
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    "A new instance is created for this pack — the next step asks which group it should live in (or No group).",
                                ),
                        ),
                );
            } else if self.engine == Engine::Rust {
                if self.mod_page.picking {
                    content = content.child(self.rust_pack_rows(&game_version, cx));
                }
            } else if self.mod_page.picking || self.mod_page.busy.is_some() {
                let tiles = self.instance_tiles.clone();
                let require_loader = item.kind
                    == crate::launcher::java::catalog::CatalogKind::Mod;
                let mut matched = 0usize;
                let mut rows = m3_list();
                for tile in tiles.iter() {
                    if !modinstall::instance_supports_content(
                        &tile.cfg,
                        &game_version,
                        &loader,
                        require_loader,
                    ) {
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

        // What an FTB pack says of itself — its synopsis, read as Markdown
        // through the kit's renderer, under an "About" label as the Rust
        // page has it. The other two sources' pages keep their shape.
        if item.source == crate::launcher::java::catalog::CatalogSource::Ftb
            && !item.description.trim().is_empty()
        {
            content = content
                .child(section_label("About"))
                .child(folamc_ui_kit::gui::markdown::render_markdown(&item.description));
        }

        let can_install = self.mod_page.picked_file().is_some() && busy.is_none();
        let picking_now = self.mod_page.picking || self.mod_page.busy.is_some();
        let install_label = match (&self.mod_page.busy, picking_now) {
            (Some(busy), _) => busy.clone(),
            (None, true) => "Picking an instance…".to_string(),
            (None, false) => "Install into instance".to_string(),
        };

        // The dialog's one main action is the step that shows: back to the
        // versions from the instance list, or the install step itself.
        let primary: AnyElement = if picking_now {
            material_button("java-mod-page-back", ButtonVariant::Tonal)
                .icon(button_icon("arrow_back"))
                .child("Versions")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.mod_page.picking = false;
                    cx.notify();
                }))
                .into_any_element()
        } else if item.kind == crate::launcher::java::catalog::CatalogKind::Modpack {
            // Modpacks do not install into an existing instance: the
            // button downloads the picked pack and opens the destination
            // (group) dialog — the create flow handles the rest.
            material_button("java-mod-page-install-pack", ButtonVariant::Filled)
                .icon(button_icon(if can_install { "download" } else { "block" }))
                .child(match self.mod_page.busy.as_deref() {
                    Some(busy) => busy.to_string(),
                    None => "Install into a group…".to_string(),
                })
                .when(!can_install, |b| b.disabled(true))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.install_modpack_from_page(cx);
                }))
                .into_any_element()
        } else {
            material_button("java-mod-page-install", ButtonVariant::Filled)
                .icon(button_icon(if can_install { "download" } else { "block" }))
                .child(install_label)
                .when(!can_install, |b| b.disabled(true))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.mod_page.picking = true;
                    cx.notify();
                }))
                .into_any_element()
        };

        // The body scrolls once it outgrows the window; the headline and
        // the actions stay reachable.
        let room = window.viewport_size().height - DIALOG_CHROME;
        let dialog_view = view.clone();
        let dialog = MaterialDialog::new("java-mod-page")
            .size(DialogSize::Large)
            .headline(item.title.clone())
            .close_button("Close")
            .content(scrolling("java-mod-page-scroll", room, content))
            .action(
                material_button("java-mod-page-close", ButtonVariant::Text)
                    .child("Close")
                    .on_click(cx.listener(|this, _, _, cx| this.close_mod_page(cx))),
            )
            .action(primary)
            .on_dismiss(move |_window, cx| {
                let _ = dialog_view.update(cx, |this, cx| this.close_mod_page(cx));
            });
        // The popup's rect is recorded whenever it is laid out: its size
        // from the first frame of a travel, its whole rect at rest.
        let page = tracked_surface(
            dialog,
            "mod-page-surface",
            Arc::clone(&self.mod_page.rest_bounds),
        );
        // At rest the popup is the plain layer's. Otherwise it is seen
        // through the window between the Install button's rect and its own,
        // placed by the spring's raw value: it grows a touch past the popup
        // as it lands, and a touch past the button on the way back. With no
        // origin — the button's rect was never recorded — there is no
        // window to carry it: it fades with the spring instead, so a close
        // is a fade and not a wait for the spring to settle behind a popup
        // that shows no sign of leaving. Either way the scrim is the
        // travel's: it deepens as the popup grows and lifts as it goes.
        let u = self.mod_page.motion.at(self.now_ms());
        let resting = !self.mod_page.motion.closing && self.mod_page.motion.is_settled();
        let (surface, enter, at) = match (resting, self.mod_page.origin) {
            (true, _) => (page, true, 1.0),
            (false, None) => (fading(page, u), true, u),
            // The frame before a travel: the popup has never been laid out,
            // so the window has no rect of its own to grow towards. It is
            // laid out where the plain layer rests it, unseen, and records
            // its size there; the window runs from the next frame towards
            // that, never towards a width named here.
            (false, Some(origin)) => match self.recorded_rect() {
                None => (unseen(page), false, 0.0),
                Some(recorded) => {
                    let to = resting_rect(recorded.size, window.viewport_size());
                    (install_travel(origin, to, u, window, page), false, u)
                }
            },
        };
        self.dialog_layer_travel(
            "java-mod-page",
            surface,
            Self::close_mod_page,
            enter,
            1.0,
            at,
            cx,
        )
    }

    /// The popup's rect as its canvas last recorded it.
    fn recorded_rect(&self) -> Option<Bounds<Pixels>> {
        self.mod_page.rest_bounds.lock().ok().and_then(|rest| *rest)
    }

    /// Close a project's popup — its Close, the close icon, a press on the
    /// scrim, Escape: the window shrinks back into the Install button it
    /// came out of. The popup stays mounted until the spring is home
    /// (`PopupMotion::tick` unmounts it); Discover was under it all along.
    pub(super) fn close_mod_page(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.mod_page.motion.hide(now);
        cx.notify();
    }

    /// The popup leaves at once, its travel forgotten: a path that closes
    /// on its own — an install has started — has no way back into the
    /// button. The next opening grows out of its own button again.
    pub(super) fn drop_mod_page(&mut self, cx: &mut Context<Self>) {
        self.mod_page.motion = PopupMotion::default();
        cx.notify();
    }
}

// ─── The mod update check ───────────────────────────────────────────────────

/// The "Mod updates" dialog's site on the travel registry: the root mounts
/// its layer while the dialog is asked for or on its way out.
pub(super) const UPDATE_CHECK: &str = "java-update-check";

/// The instance page's "Add more..." menu: its trigger is the button the
/// "Check for mod updates" item was picked from, and the one the dialog
/// grows out of.
const ADD_MORE_MENU: &str = "java-details-add-menu";

impl JavaClientView {
    /// "Check for mod updates": every tracked origin (fola-mods.json)
    /// queries its provider for the newest file on the instance's
    /// version + loader; a different label means an update.
    pub(super) fn check_instance_updates(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        if self.update_check.checking {
            return;
        }
        self.update_check = UpdateCheck {
            open: true,
            rel: rel.to_string(),
            checking: true,
            updates: Vec::new(),
            error: None,
            busy_file: None,
        };
        // The dialog grows out of the "Add more..." button whose menu item
        // was picked: the menu's trigger, as it last painted. An item's
        // handler runs before the menu is dismissed, so the menu is still
        // open here. A trigger that never painted leaves the dialog no
        // origin: it fades in instead.
        let origin = self
            .suck_menus
            .get(ADD_MORE_MENU)
            .and_then(|menu| menu.trigger.lock().ok())
            .and_then(|rect| *rect)
            .map(|bounds| Control::new(
                bounds,
                20.0,
                color(ColorRole::SECONDARY_CONTAINER),
                Some(Face::Button {
                    id: "java-details-add-face",
                    variant: ButtonVariant::Tonal,
                    size: ButtonSize::Small,
                    icon: Some("add"),
                    trailing: true,
                    label: "Add more...".into(),
                    chip: None,
                }),
            ));
        let now = self.now_ms();
        self.dialogs
            .travels
            .entry(UPDATE_CHECK)
            .or_default()
            .show(now, origin);
        cx.notify();

        let cfg = det.cfg.clone();
        let rel_owned = rel.to_string();
        let rel_guard = rel_owned.clone();
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Vec<ModUpdate>> = cx
                .background_executor()
                .spawn(async move {
                    let origins = modinstall::load_origins_blocking(&java_instance_dir(&rel_owned)?);
                    let mut updates = Vec::new();
                    for (filename, origin) in origins {
                        let source = match origin.source.as_str() {
                            "curseforge" => crate::launcher::java::catalog::CatalogSource::CurseForge,
                            "ftb" => crate::launcher::java::catalog::CatalogSource::Ftb,
                            _ => crate::launcher::java::catalog::CatalogSource::Modrinth,
                        };
                        let Ok(files) =
                            modinstall::fetch_mod_files_blocking(source, &origin.project_id)
                        else {
                            continue;
                        };
                        // The newest file the instance can still run.
                        let newest = files
                            .matching(&cfg.game_version, &cfg.loader)
                            .into_iter()
                            .next()
                            .cloned();
                        if let Some(file) = newest {
                            if file.label != origin.label {
                                updates.push(ModUpdate {
                                    filename,
                                    current: origin.label,
                                    file,
                                    source: origin.source,
                                    project_id: origin.project_id,
                                    updated: false,
                                });
                            }
                        }
                    }
                    anyhow::Ok(updates)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.update_check.rel != rel_guard {
                    return;
                }
                this.update_check.checking = false;
                match result {
                    Ok(updates) => this.update_check.updates = updates,
                    Err(e) => this.update_check.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Apply one update: re-download the file into the mods folder and
    /// refresh its origin row.
    pub(super) fn apply_mod_update(&mut self, filename: &str, cx: &mut Context<Self>) {
        let Some(update) = self
            .update_check
            .updates
            .iter()
            .find(|u| u.filename == filename && !u.updated)
            .cloned()
        else {
            return;
        };
        if self.update_check.busy_file.is_some() {
            return;
        }
        self.update_check.busy_file = Some(filename.to_string());
        cx.notify();

        let rel = self.update_check.rel.clone();
        let update_file_name = update.filename.clone();
        let game_version = self
            .open_instance
            .as_ref()
            .map(|d| d.cfg.game_version.clone())
            .unwrap_or_default();
        let loader = self
            .open_instance
            .as_ref()
            .map(|d| d.cfg.loader.clone())
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<()> = cx
                .background_executor()
                .spawn(async move {
                    let dir = java_instance_dir(&rel)?;
                    modinstall::download_mod_into_instance_blocking(
                        &dir,
                        crate::launcher::java::catalog::CatalogKind::Mod,
                        &update.file,
                    )?;
                    let origin = modinstall::InstalledOrigin {
                        source: update.source,
                        project_id: update.project_id,
                        label: update.file.label.clone(),
                        game_version,
                        loader,
                    };
                    modinstall::record_origin_blocking(&dir, &update_file_name, &origin)?;
                    anyhow::Ok(())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.update_check.busy_file = None;
                match result {
                    Ok(()) => {
                        if let Some(row) = this
                            .update_check
                            .updates
                            .iter_mut()
                            .find(|u| u.filename == update.filename)
                        {
                            row.updated = true;
                        }
                        this.rescan_open_details();
                        this.set_notice(
                            format!("Updated {}.", update.filename),
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        this.set_notice(
                            format!("Could not update {}: {e:#}", update.filename),
                            true,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Apply every pending update, one after another.
    pub(super) fn apply_all_mod_updates(&mut self, cx: &mut Context<Self>) {
        let pending: Vec<String> = self
            .update_check
            .updates
            .iter()
            .filter(|u| !u.updated)
            .map(|u| u.filename.clone())
            .collect();
        for filename in pending {
            self.apply_mod_update(&filename, cx);
        }
    }

    /// Close the "Mod updates" dialog — Escape, the close icon or the
    /// scrim: it shrinks back into the "Add more..." button it came out of,
    /// and stays mounted until its window has arrived.
    pub(super) fn close_update_check_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.update_check.open {
            return;
        }
        self.update_check.open = false;
        self.travel_close(UPDATE_CHECK, cx);
    }

    /// Whether the "Mod updates" dialog is on its way back into its button:
    /// closed, but still mounted until its window has arrived. A close that
    /// leaves no way back (the engine switch clears the dialog at once)
    /// is not one, so the dialog leaves with it as before.
    pub(super) fn update_check_leaving(&self) -> bool {
        self.dialogs
            .travels
            .get(UPDATE_CHECK)
            .is_some_and(|travel| travel.motion.open && travel.motion.closing)
    }

    /// The "Mod updates" dialog.
    pub(super) fn render_update_check_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        let checking = self.update_check.checking;
        let busy_file = self.update_check.busy_file.clone();
        let updates = self.update_check.updates.clone();
        let any_pending = updates.iter().any(|u| !u.updated);

        let mut body = div().flex().flex_col().gap(rem(12.0));
        if checking {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .py(rem(6.0))
                    .child(m3e_circular_indicator(18.0, now_ms, None, true))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Checking the providers for newer files…"),
                    ),
            );
        } else if updates.is_empty() {
            body = body.child(
                empty_state(
                    "task_alt",
                    "Everything is up to date",
                    "No provider has a newer file for this instance's version and loader.",
                )
                .w_full()
                .py(rem(8.0)),
            );
        } else {
            let mut rows = m3_list();
            for update in &updates {
                let filename = update.filename.clone();
                let busy = busy_file.as_deref() == Some(filename.as_str());
                rows = rows.child(
                    MaterialCard::new(
                        SharedString::from(format!("java-update-row-{filename}")),
                        CardVariant::Filled,
                    )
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
                                    .bg(color(if update.updated {
                                        ColorRole::PRIMARY_CONTAINER
                                    } else {
                                        ColorRole::SECONDARY_CONTAINER
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(role_icon(
                                        if update.updated {
                                            "task_alt"
                                        } else {
                                            "extension"
                                        },
                                        18.0,
                                        if update.updated {
                                            ColorRole::ON_PRIMARY_CONTAINER
                                        } else {
                                            ColorRole::ON_SECONDARY_CONTAINER
                                        },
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
                                                .child(filename.clone()),
                                        ),
                                    )
                                    .child(
                                        m3_type(div(), TypeRole::BodySmall)
                                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                            .truncate()
                                            .child(format!(
                                                "{} → {}",
                                                update.current, update.file.label
                                            )),
                                    ),
                            )
                            .child(if update.updated {
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::PRIMARY))
                                    .child("Updated")
                                    .into_any_element()
                            } else {
                                material_button(
                                    SharedString::from(format!("java-update-go-{filename}")),
                                    ButtonVariant::Filled,
                                )
                                .button_size(ButtonSize::Small)
                                .icon(button_icon("download"))
                                .child(if busy { "Updating…" } else { "Update" })
                                .when(busy, |b| b.disabled(true))
                                .on_click({
                                    let view = view.clone();
                                    let filename = filename.clone();
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            let filename = filename.clone();
                                            this.apply_mod_update(&filename, cx);
                                        });
                                    }
                                })
                                .into_any_element()
                            }),
                    ),
                );
            }
            body = body.child(rows);
        }
        if let Some(error) = self.update_check.error.clone() {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .p(rem(12.0))
                    .rounded(sx(18.0))
                    .bg(color(ColorRole::ERROR_CONTAINER))
                    .child(role_icon("error", 18.0, ColorRole::ON_ERROR_CONTAINER))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                            .flex_1()
                            .min_w_0()
                            .child(error),
                    ),
            );
        }

        let mut dialog = MaterialDialog::new("java-update-check")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Mod updates")
            .close_button("Close")
            .content(dialog_content(body));
        if !checking && any_pending {
            dialog = dialog.action(
                material_button("java-update-all", ButtonVariant::Filled)
                    .icon(button_icon("download"))
                    .child("Update all")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_all_mod_updates(cx);
                    })),
            );
        }
        let dialog = dialog.on_dismiss(move |_window, cx| {
            let _ = view.update(cx, |this, cx| this.close_update_check_dialog(cx));
        });
        // The dialog grows out of the "Add more..." button and shrinks back
        // into it; the scrim travels with it. While the window travels, a
        // press on the scrim changes nothing.
        self.travel_layer(
            UPDATE_CHECK,
            self.now_ms(),
            window,
            dialog.into_any_element(),
            |this, cx| this.close_update_check_dialog(cx),
            cx,
        )
    }
}
