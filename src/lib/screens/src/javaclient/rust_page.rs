//! The content page of a Horizon project, and where packs from Modrinth and
//! CurseForge go in Rust mode. The page is a popup: a Large dialog that
//! grows out of the card's Install button on the bouncy spring and shrinks
//! back into it when closed, over Discover (`dialogs::install_travel`).

use crate::scale::sx;
use super::rust_content::{
    body_text, content_row, message_box, scrolling, section_label, NATIVE_MOD_WARNING,
};
use super::rust_discover::day_label;
use super::rust_packs::PackSource;
use super::settings::human_bytes;
use super::*;
use crate::launcher::java::modinstall::{InstalledOrigin, ModFiles};
use crate::launcher::rust::content::{
    install_blocking, install_catalog_pack_blocking, pack_games, plan_blocking, InstallRequest,
};
use crate::launcher::rust::index::{ContentKind, Index, Project, Version, PREVIOUS_GAMES};
use crate::launcher::rust::instances::dir_of;
use super::dialogs::{
    dialog_rest_rect, install_travel, travel_fit_scale, travel_scaled, tracked_surface,
    RestingBounds,
};
use super::preparing::fading;
use super::update_popup::PopupMotion;

pub(super) struct RustPage {
    pub id: String,
    /// The popup's way in and out on the bouncy spring: 0 at the Install
    /// button it grows out of, 1 in its own place, and back on close. The
    /// popup stays mounted until the way back has played.
    pub motion: PopupMotion,
    /// Where the Install button that opened the popup rested, in window
    /// coordinates: where the window grows from, and where it returns. None
    /// when the button's rect was never recorded — the popup is then simply
    /// there, with the plain entrance.
    pub origin: Option<Bounds<Pixels>>,
    /// The popup's own rect, recorded by a canvas whenever it is laid out:
    /// its size while it travels (the window carries the popup, so its place
    /// is not its resting one), the whole rect at rest.
    pub rest_bounds: RestingBounds,
    /// Into the project's versions.
    version: usize,
    /// The version menu is open: it takes Escape itself.
    pub menu_open: bool,
    picking: bool,
    error: Option<String>,
}

/// An instance whose Horizon build isn't installed yet.
const UNKNOWN_GAME: &str = "Unknown";

/// The Minecraft version that plays what was made for `game`.
pub(super) fn plays_on(game: &str) -> &str {
    PREVIOUS_GAMES.iter().find(|(old, _)| *old == game).map_or(game, |(_, new)| new)
}

/// Which Minecraft a version is for, and whether the current one plays it.
fn game_fact(kind: ContentKind, version: &Version) -> String {
    let made_for = version.game.as_str();
    let game = plays_on(made_for);
    if game == made_for {
        return format!("Minecraft {made_for}");
    }
    if !version.targets(kind, game) {
        return format!("Only for Minecraft {made_for}");
    }
    match version.needs_build_check(kind, game) {
        true => format!("Made for Minecraft {made_for}, may not build for {game}"),
        false => format!("Made for Minecraft {made_for}, also plays on {game}"),
    }
}

/// Markdown as readable text: the launcher has no Markdown view.
fn plain_text(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in markdown.lines() {
        let line = line.trim_end();
        let inner = line.trim_start().trim_start_matches(['#', '>']).trim_start();
        let inner = match inner.strip_prefix("- ").or_else(|| inner.strip_prefix("* ")) {
            Some(item) => format!("• {item}"),
            None => inner.to_string(),
        };
        let text = without_links(&inner).replace("**", "").replace("__", "").replace('`', "");
        let is_blank = text.trim().is_empty();
        if !is_blank || out.last().is_some_and(|last| !last.is_empty()) {
            out.push(if is_blank { String::new() } else { text });
        }
    }
    out.join("\n").trim().to_string()
}

/// `[text](url)` as `text`; pictures go.
fn without_links(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('[') {
        let link = &rest[start..];
        let parts = link
            .find("](")
            .and_then(|middle| Some((middle, middle + link[middle..].find(')')?)));
        let Some((middle, end)) = parts else {
            break;
        };
        let before = &rest[..start];
        match before.strip_suffix('!') {
            Some(before) => out.push_str(before),
            None => {
                out.push_str(before);
                out.push_str(&link[1..middle]);
            }
        }
        rest = &link[end + 1..];
    }
    out + rest
}

/// Some projects also come as a Java mod; Horizon only reads the packs.
pub(super) fn keep_packs(files: &mut ModFiles) {
    files.files.retain(|file| file.filename.to_ascii_lowercase().ends_with(".zip"));
    files.loaders.clear();
    let left = &files.files;
    files.game_versions.retain(|game| left.iter().any(|file| file.game_versions.contains(game)));
}

/// Why nobody can install this version, whatever the instance.
fn blocked_everywhere(index: &Index, project: &Project, version: &Version) -> Option<String> {
    index.blocked(project, version, plays_on(&version.game))
}

impl JavaClientView {
    /// Discover ▸ a Horizon project's Install opens its page as a popup out
    /// of that very button.
    pub(super) fn open_rust_page(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(loaded) = self.rust_content.index.clone() else {
            return;
        };
        let Some(project) = loaded.index.project(&id) else {
            return;
        };
        let usable = |version: &Version| blocked_everywhere(&loaded.index, project, version).is_none();
        let version = project.versions.iter().position(usable).unwrap_or(0);
        // The button that was clicked painted its rect under the project's
        // id a frame ago (`catalog_install_bounds`): the popup grows out of
        // it. Nothing recorded for this project is no origin — the popup
        // opens in place, never out of some other card's button.
        let origin = self
            .catalog_install_bounds
            .lock()
            .ok()
            .and_then(|buttons| buttons.get(&id).copied());
        // The window leaves the button on the bouncy spring: it grows a
        // touch past the popup's rect, then settles back onto it.
        let mut motion = PopupMotion::default();
        motion.show(self.now_ms());
        self.rust_content.page = Some(RustPage {
            id,
            motion,
            origin,
            rest_bounds: Arc::default(),
            version,
            menu_open: false,
            picking: false,
            error: None,
        });
        cx.notify();
    }

    /// Close the project's popup — its Close, the close icon, a press on the
    /// scrim, Escape: the window shrinks back into the Install button it
    /// came out of. The popup stays mounted until the spring is home; the
    /// client's motion tick then drops it. A path that closes the page on
    /// its own (an install has started, the pack dialog takes over, the
    /// engine changes) still drops it at once.
    pub(super) fn close_rust_page(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(page) = self.rust_content.page.as_mut() {
            page.motion.hide(now);
        }
        cx.notify();
    }

    fn edit_rust_page(&mut self, edit: impl FnOnce(&mut RustPage), cx: &mut Context<Self>) {
        if let Some(page) = self.rust_content.page.as_mut() {
            edit(page);
        }
        cx.notify();
    }

    /// Install the page's version and what it needs, after a yes to every
    /// native mod among them.
    fn install_rust_content(
        &mut self,
        rel: String,
        instance: String,
        id: String,
        version: String,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        let Some(loaded) = self.rust_content.index.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let plan = {
                let (loaded, rel, id, version) =
                    (loaded.clone(), rel.clone(), id.clone(), version.clone());
                cx.background_executor().spawn(async move {
                    let version = Some(version.as_str());
                    let request = InstallRequest { id: &id, version, ..Default::default() };
                    plan_blocking(&loaded.index, &rel, &request)
                })
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                let still_open = this.engine == Engine::Rust
                    && this.rust_content.page.as_ref().is_some_and(|page| page.id == id);
                if !still_open {
                    return;
                }
                match plan {
                    Err(e) => this.edit_rust_page(|page| page.error = Some(format!("{e:#}")), cx),
                    Ok(plan) => {
                        let native: Vec<String> = plan
                            .into_iter()
                            .filter(|item| item.native)
                            .map(|item| format!("{} {}", item.name, item.version))
                            .collect();
                        let is_native = !native.is_empty();
                        let go = move |this: &mut Self, cx: &mut Context<Self>| {
                            this.run_rust_install(rel, instance, id, version, is_native, cx)
                        };
                        match is_native {
                            true => this.ask_native(&native, "Allow and install", go, cx),
                            false => go(this, cx),
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn run_rust_install(
        &mut self,
        rel: String,
        instance: String,
        id: String,
        version: String,
        allow_native: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(loaded) = self.rust_content.index.clone() else {
            return;
        };
        self.run_rust_task(
            format!("Installing into {instance}"),
            move |task| {
                let request = InstallRequest {
                    id: &id,
                    version: Some(&version),
                    allow_native,
                    cancel: Some(task.cancel()),
                    ..Default::default()
                };
                let report = |name: &str, done, total| task.report(name, done, total);
                install_blocking(&loaded.index, &rel, &request, &report)
            },
            move |this, result, cx| match result {
                Ok(installed) => {
                    this.rust_content.page = None;
                    let names: Vec<_> = installed.iter().map(|item| item.name.as_str()).collect();
                    let is_off = installed.iter().any(|item| item.enabled == Some(false));
                    let hint = if is_off { " Turn it on in the instance's page." } else { "" };
                    let text = format!("Installed {} into {instance}.{hint}", names.join(", "));
                    this.set_notice(text, false, cx);
                }
                Err(e) => this.edit_rust_page(|page| page.error = Some(format!("{e:#}")), cx),
            },
            cx,
        );
    }

    /// The Horizon project's page: a Large dialog mounted from the first
    /// frame of its travel out of the Install button until the travel back
    /// has settled. While the travel runs it is seen through
    /// `install_travel`, which lays it out at the scale that fits its
    /// window, so when the spring settles the plain layer takes over in the
    /// same place, with no jump and no second entrance (the same id). At
    /// rest, or with no origin, it is the plain layer's.
    pub(super) fn render_rust_page(
        &mut self,
        window: &Window,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now = self.now_ms();
        let page = self.rust_content.page.as_mut()?;
        let (id, picked, picking) = (page.id.clone(), page.version, page.picking);
        let page_error = page.error.clone();
        // The popup's travel: where it grows from, its own rect's record,
        // and where the spring is.
        let (origin, rest_bounds) = (page.origin, Arc::clone(&page.rest_bounds));
        let u = page.motion.at(now);
        let resting = !page.motion.closing && page.motion.is_settled();
        let loaded = self.rust_content.index.clone()?;
        let project = loaded.index.project(&id)?;
        let version = project.versions.get(picked)?;
        let blocked = blocked_everywhere(&loaded.index, project, version);
        let is_pack = project.kind == ContentKind::Modpack;

        let can_install = blocked.is_none();
        // Carried, the popup is drawn at the scale that fits the window:
        // built under the same scale, its design pixels (the header's
        // icon) and all.
        let s = match (resting, origin) {
            (false, Some(origin)) => {
                let recorded = self
                    .rust_content
                    .page
                    .as_ref()
                    .and_then(|page| page.rest_bounds.lock().ok())
                    .and_then(|rest| *rest);
                let to = dialog_rest_rect(window, 720.0, recorded);
                Some(travel_fit_scale(origin, to, u))
            }
            _ => None,
        };
        let dialog = travel_scaled(s, || {
            let mut content = div().flex().flex_col().gap(rem(14.0)).child(self.rust_page_header(project));
            content = content.children(page_error.map(|e| message_box("error", e, true)));
            if picking {
                content = content
                    .child(section_label(format!("Install {} into", version.version)))
                    .child(self.rust_instance_rows(&loaded.index, project, version, cx));
            } else {
                content = content.child(self.rust_version_menu(project, cx));
                content = content.children(blocked.clone().map(|why| message_box("block", why, true)));
                content = content.child(version_facts(&loaded.index, project, version));
                let description = plain_text(&project.description);
                if !description.is_empty() {
                    content = content.child(section_label("About")).child(body_text(description));
                }
            }

            let main = if picking {
                material_button("java-rust-page-back", ButtonVariant::Tonal)
                    .icon(button_icon("arrow_back"))
                    .child("Versions")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.edit_rust_page(|page| page.picking = false, cx)
                    }))
            } else {
                let source = PackSource::Index { id, version: version.version.clone() };
                material_button("java-rust-page-install", ButtonVariant::Filled)
                    .icon(button_icon(if can_install { "download" } else { "block" }))
                    .child(if is_pack { "Install into a group…" } else { "Install into instance" })
                    .when(!can_install, |b| b.disabled(true))
                    .on_click(cx.listener(move |this, _, _, cx| match is_pack {
                        true => this.open_rust_pack(source.clone(), cx),
                        false => this.edit_rust_page(
                            |page| {
                                page.picking = true;
                                page.error = None;
                            },
                            cx,
                        ),
                    }))
            };
            let view = cx.entity().downgrade();
            let dialog = MaterialDialog::new("java-rust-page")
                .size(DialogSize::Large)
                .width(720.0)
                .headline(project.name.clone())
                .close_button("Close")
                .content(scrolling("java-rust-page-scroll", room, content))
                .action(
                    material_button("java-rust-page-close", ButtonVariant::Text)
                        .child("Close")
                        .on_click(cx.listener(|this, _, _, cx| this.close_rust_page(cx))),
                )
                .action(main)
                .on_dismiss(move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_rust_page(cx));
                });
            // The popup's rect is recorded whenever it is laid out: its size
            // from the first frame of a travel, its whole rect at rest.
            tracked_surface(dialog, "rust-page-surface", rest_bounds)
        });
        // The scrim is the travel's, like every popup's: it deepens as the
        // page grows out of its card and lifts as it shrinks back in.
        let (surface, enter, at) = match (resting, origin) {
            (true, _) => (dialog, true, 1.0),
            (false, None) => (fading(dialog, u), true, u),
            (false, Some(origin)) => {
                let recorded = self
                    .rust_content
                    .page
                    .as_ref()
                    .and_then(|page| page.rest_bounds.lock().ok())
                    .and_then(|rest| *rest);
                let to = dialog_rest_rect(window, 720.0, recorded);
                (install_travel(origin, to, u, window, dialog), false, u)
            }
        };
        Some(self.dialog_layer_travel(
            "java-rust-page",
            surface,
            |this, cx| this.close_rust_page(cx),
            enter,
            1.0,
            at,
            cx,
        ))
    }

    fn rust_page_header(&mut self, project: &Project) -> Div {
        let icon_path = project.icon.as_deref().and_then(|url| self.icon_path_for(url));
        let icon = match icon_path {
            Some(path) => img(path)
                .size(sx(72.0))
                .rounded(sx(20.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(sx(72.0))
                .rounded(sx(20.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon("extension", 32.0, ColorRole::ON_SURFACE_VARIANT))
                .into_any_element(),
        };
        let mut tags = div().flex().flex_row().flex_wrap().gap(rem(6.0));
        let marks = [("Native", project.is_native()), ("Signed", project.is_signed())];
        for (mark, _) in marks.into_iter().filter(|(_, applies)| *applies) {
            tags = tags.child(tag(mark, ColorRole::TERTIARY_CONTAINER, ColorRole::ON_TERTIARY_CONTAINER));
        }
        for name in project.categories.iter().take(6) {
            tags = tags.child(tag(name, ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER));
        }
        let mut stats = vec![format!("{} downloads", format_count(project.downloads))];
        if project.stars > 0 {
            stats.push(format!("{} stars", format_count(project.stars)));
        }
        if !project.updated.is_empty() {
            stats.push(format!("updated {}", day_label(&project.updated)));
        }
        stats.push(format!("{} license", project.license));
        div().flex().flex_row().items_start().gap(rem(14.0)).child(icon).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .child(body_text(project.authors.join(", ")))
                .child(body_text(project.summary.clone()))
                .child(tags)
                .child(
                    m3_type(div(), TypeRole::LabelSmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(stats.join(" · ")),
                ),
        )
    }

    fn rust_version_menu(&self, project: &Project, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let page = self.rust_content.page.as_ref();
        let (picked, is_open) = page.map_or((0, false), |page| (page.version, page.menu_open));
        let labels: Vec<String> = project
            .versions
            .iter()
            .map(|version| format!("{} for {}", version.version, version.game))
            .collect();
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        menu_select(
            "java-rust-page-version",
            "Version",
            "history",
            options.get(picked).copied().unwrap_or_default(),
            &options,
            picked,
            is_open,
            cx.listener(|this, open: &bool, _, cx| {
                let open = *open;
                this.edit_rust_page(|page| page.menu_open = open, cx)
            }),
            &view,
            |this, picked, _window, cx| {
                this.edit_rust_page(
                    |page| {
                        page.version = picked;
                        page.error = None;
                    },
                    cx,
                )
            },
        )
        .into_any_element()
    }

    /// Only the instances this version runs in.
    fn rust_instance_rows(
        &self,
        index: &Index,
        project: &Project,
        version: &Version,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = m3_list();
        let mut reason = None;
        let mut has_rows = false;
        for tile in &self.instance_tiles {
            if tile.cfg.game_version == UNKNOWN_GAME {
                reason = Some(format!("Prepare {} first.", tile.cfg.name));
                continue;
            }
            if let Some(why) = index.blocked(project, version, &tile.cfg.game_version) {
                reason = Some(why);
                continue;
            }
            has_rows = true;
            let (rel, name) = (tile.rel.clone(), tile.cfg.name.clone());
            let (id, version) = (project.id.clone(), version.version.clone());
            rows = rows.child(instance_row(
                &tile.rel,
                &tile.cfg,
                None,
                None,
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let (rel, name) = (rel.clone(), name.clone());
                    this.install_rust_content(rel, name, id.clone(), version.clone(), cx);
                }),
            ));
        }
        if has_rows {
            return rows.into_any_element();
        }
        let text = reason.unwrap_or_else(|| "Create a Rust instance first.".to_string());
        empty_state("search_off", "No instance can take this", &text)
            .w_full()
            .py(rem(8.0))
            .into_any_element()
    }

    // ─── Resource and data packs ────────────────────────────────────────────

    /// Where the picked Modrinth or CurseForge file can go. Horizon loads
    /// packs of every version, so an instance is never left out.
    pub(super) fn rust_pack_rows(&self, game_version: &str, cx: &mut Context<Self>) -> AnyElement {
        let is_data = self.mod_page.item.kind == CatalogKind::DataPack;
        let mut rows = m3_list();
        let mut has_rows = false;
        for tile in &self.instance_tiles {
            let fits = tile.cfg.game_version == UNKNOWN_GAME
                || pack_games(&tile.cfg.game_version).contains(&game_version);
            let note = (!fits).then(|| {
                format!("Made for {game_version}: some of it may look or work differently.")
            });
            let targets = match is_data {
                true => worlds_of(&tile.rel).into_iter().map(Some).collect(),
                false => vec![None],
            };
            for world in targets {
                has_rows = true;
                let (rel, name) = (tile.rel.clone(), tile.cfg.name.clone());
                let target = world.clone();
                rows = rows.child(instance_row(
                    &tile.rel,
                    &tile.cfg,
                    world.as_deref(),
                    note.clone(),
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.install_catalog_pack(rel.clone(), name.clone(), target.clone(), cx);
                    }),
                ));
            }
        }
        if has_rows {
            return rows.into_any_element();
        }
        let (title, text) = match is_data {
            true => ("No world yet", "Data packs go into a world: create one in the game first."),
            false => ("No instance yet", "Create a Rust instance first."),
        };
        empty_state("search_off", title, text).w_full().py(rem(8.0)).into_any_element()
    }

    fn install_catalog_pack(
        &mut self,
        rel: String,
        instance: String,
        world: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(&rel, cx) {
            return;
        }
        let (Some(file), Some((game_version, loader))) =
            (self.mod_page.picked_file(), self.mod_page.picked_target())
        else {
            return;
        };
        let item = self.mod_page.item.clone();
        let kind = item.kind;
        let origin = InstalledOrigin {
            source: match item.source {
                CatalogSource::Modrinth => "modrinth".into(),
                CatalogSource::CurseForge => "curseforge".into(),
                CatalogSource::Ftb => "ftb".into(),
            },
            project_id: item.id.clone(),
            label: file.label.clone(),
            game_version,
            loader,
        };
        self.run_rust_task(
            format!("Installing into {instance}"),
            move |task| {
                let world = world.as_deref();
                install_catalog_pack_blocking(&rel, kind, world, &file, &origin, task.cancel())
            },
            move |this, result, cx| match result {
                Ok(pack) => {
                    // The pack is in: the popup leaves at once, with no way
                    // back into the button.
                    this.drop_mod_page(cx);
                    let hint = match pack.enabled {
                        Some(false) => " Turn it on in the instance's page.",
                        _ => "",
                    };
                    let text = format!("Installed {} into {instance}.{hint}", pack.name);
                    this.set_notice(text, false, cx);
                }
                Err(e) => this.mod_page.error = Some(format!("{e:#}")),
            },
            cx,
        );
    }
}

/// The names of an instance's world folders.
pub(super) fn worlds_of(rel: &str) -> Vec<String> {
    let Ok(dir) = dir_of(rel) else {
        return Vec::new();
    };
    let saves = std::fs::read_dir(dir.join("minecraft").join("saves"));
    let mut worlds: Vec<String> = saves
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    worlds.sort();
    worlds
}

fn instance_row(
    rel: &str,
    cfg: &InstanceConfig,
    world: Option<&str>,
    note: Option<String>,
    on_install: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let key = format!("{rel}/{}", world.unwrap_or_default());
    let title = match world {
        Some(world) => format!("{world} in {}", cfg.name),
        None => cfg.name.clone(),
    };
    let group = rel.split_once('/').map(|(group, _)| format!(" in {group}")).unwrap_or_default();
    let meta = format!("{} · {}{group}", cfg.loader, cfg.game_version);
    let mut lines = vec![(meta, ColorRole::ON_SURFACE_VARIANT)];
    lines.extend(note.map(|note| (note, ColorRole::TERTIARY)));
    let install = material_button(
        SharedString::from(format!("java-rust-install-{key}")),
        ButtonVariant::Filled,
    )
    .button_size(ButtonSize::Small)
    .icon(button_icon("download"))
    .child("Install")
    .on_click(on_install)
    .into_any_element();
    content_row(format!("java-rust-target-{key}"), "deployed_code", title, lines, vec![install])
}

fn tag(name: &str, back: ColorRole, front: ColorRole) -> Div {
    m3_type(div(), TypeRole::LabelMedium)
        .text_color(color(front))
        .px(rem(8.0))
        .py(rem(2.0))
        .rounded_full()
        .bg(color(back))
        .child(name.to_string())
}

/// What a version needs, and what changed in it.
fn version_facts(index: &Index, project: &Project, version: &Version) -> Div {
    let mut facts = vec![game_fact(project.kind, version)];
    if !version.published.is_empty() {
        facts.push(format!("published {}", day_label(&version.published)));
    }
    facts.push(human_bytes(version.file.size));
    facts.push(match project.is_signed() {
        true => "signed by its author".to_string(),
        false => "not signed".to_string(),
    });
    let mut out = div().flex().flex_col().gap(rem(8.0)).child(body_text(facts.join(" · ")));
    if project.is_native() {
        out = out.child(message_box("warning", NATIVE_MOD_WARNING, false));
    }
    let needs: Vec<&str> = version
        .requirements()
        .iter()
        .map(|need| index.project(&need.id).map_or(need.id.as_str(), |found| found.name.as_str()))
        .collect();
    if !needs.is_empty() {
        let label = match project.kind {
            ContentKind::Modpack => "Contains",
            _ => "Also installs what it needs",
        };
        out = out.child(section_label(label)).child(body_text(needs.join(", ")));
    }
    let changes = plain_text(&version.changelog);
    if !changes.is_empty() {
        out = out.child(section_label("What changed")).child(body_text(changes));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{game_fact, keep_packs, plain_text, plays_on, ContentKind, ModFiles, Version};
    use crate::launcher::java::modinstall::ModFile;

    #[test]
    fn a_pack_that_is_also_a_java_mod_only_offers_the_pack() {
        let file = |filename: &str, game: &str| ModFile {
            label: filename.into(),
            filename: filename.into(),
            url: String::new(),
            size: 1,
            game_versions: vec![game.into()],
            loaders: vec!["Fabric".into()],
            date_published: String::new(),
            downloads: 0,
        };
        let mut files = ModFiles {
            files: vec![file("a.jar", "26.4"), file("a.zip", "26.3")],
            game_versions: vec!["26.4".into(), "26.3".into()],
            loaders: vec!["Fabric".into()],
        };
        keep_packs(&mut files);
        assert_eq!(files.game_versions, ["26.3"]);
        assert_eq!(files.matching("26.3", "Any")[0].filename, "a.zip");
    }

    #[test]
    fn markdown_reads_as_text() {
        let markdown = "# Zoom\n\n![shot](https://x/a.png)\n\n\nSee **the** [docs](https://x) and `C`.\n- one\n* two";
        assert_eq!(plain_text(markdown), "Zoom\n\nSee the docs and C.\n• one\n• two");
        assert_eq!(plain_text("a [b and c"), "a [b and c");
    }

    #[test]
    fn older_projects_play_on_the_current_game() {
        assert_eq!(plays_on("26.4"), "26.4.1");
        assert_eq!(plays_on("26.4.1"), "26.4.1");
    }

    #[test]
    fn the_page_says_which_minecraft_a_version_is_for() {
        let version = |game: &str| -> Version {
            serde_json::from_value(serde_json::json!({
                "version": "1.0.0", "api": "0.2", "game": game,
                "file": {"name": "a.hmod", "url": "", "size": 1, "sha256": ""},
            }))
            .unwrap()
        };
        let fact = |kind, game| game_fact(kind, &version(game));
        assert_eq!(fact(ContentKind::NativeMod, "26.4.1"), "Minecraft 26.4.1");
        assert_eq!(
            fact(ContentKind::NativeMod, "26.3"),
            "Made for Minecraft 26.3, may not build for 26.4.1"
        );
        assert_eq!(
            fact(ContentKind::Mod, "26.3"),
            "Made for Minecraft 26.3, also plays on 26.4.1"
        );
        assert_eq!(fact(ContentKind::Modpack, "26.3"), "Only for Minecraft 26.3");
    }
}
