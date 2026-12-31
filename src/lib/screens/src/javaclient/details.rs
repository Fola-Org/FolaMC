//! The instance details view (plan §6–§8).
//!
//! Clicking an instance tile (or a Home instance card) opens a dedicated
//! details view for that instance:
//!
//! - The header shows the instance's icon, name, loader/type, game
//!   version, group and status, plus the primary action — **Prepare**
//!   while the instance is not prepared, **Play** afterwards.
//! - The content tabs change with the instance type (§7):
//!   **Vanilla** — Content / Screenshots / Resourcepacks / World / Console;
//!   **Modded** — Mods / Screenshots / Resourcepacks / Shaderpacks / World /
//!   Console.
//! - Every tab is scoped to the selected instance — it lists that
//!   instance's own `minecraft/` folders, and the Console tab shows that
//!   instance's `minecraft/logs/latest.log`.
//! - Categories that support adding content carry an **Add more...**
//!   action (§8): Mods and Content open a menu with *Browse on Discover*
//!   (category-aware — the Discover tab the catalog serves for that
//!   content type) and *Import from file...*; Resourcepacks / Shaderpacks
//!   import files directly; Worlds import world folders. **Screenshots
//!   are view/manage-only** — no Add more... or Browse action, exactly
//!   as the plan requires.
//!
//! All listings are cached in [`OpenInstance`] and re-scanned on open,
//! tab switch, import and delete — never during every render frame.

use crate::scale::sx;
use std::path::{Path, PathBuf};

use super::launch::CONSOLE_VISIBLE;
use super::*;

// ─── State ──────────────────────────────────────────────────────────────────

/// The open details view's state (one instance at a time).
#[derive(Clone, Debug)]
pub(super) struct OpenInstance {
    /// The instance folder relative to `java/instances/`
    /// (`"<group>/<name>"` or `"<name>"`).
    pub rel: String,
    /// The instance's config, snapshotted at open (refreshed by
    /// `refresh_instances` so a finished prepare flow flips the status).
    pub cfg: InstanceConfig,
    /// The active tab index into `detail_tabs(&cfg)`.
    pub tab: usize,
    /// When the active tab last changed — drives the subtle content fade.
    pub tab_changed_ms: f64,
    /// The active tab's entries (or the Content overview).
    pub entries: Vec<ContentEntry>,
    /// The Console tab's snapshot (present when the active tab is Console).
    pub console: Option<ConsoleSnapshot>,
    /// True while an import copies files in the background.
    pub importing: bool,
}

/// One listed content entry (a file or folder inside a category folder).
#[derive(Clone, Debug)]
pub(super) struct ContentEntry {
    pub name: String,
    pub is_dir: bool,
    pub bytes: u64,
    /// The category chip label ("Mod", "Resource pack", ...).
    pub category: &'static str,
}

/// The console snapshot: the tail of the instance's `logs/latest.log`.
#[derive(Clone, Debug)]
pub(super) struct ConsoleSnapshot {
    /// The log's file name (latest.log / debugger.log / ...).
    pub file: String,
    pub lines: Vec<String>,
    pub bytes: u64,
}

// ─── Tab model (plan §7) ────────────────────────────────────────────────────

/// One content tab of the details view. The set shown depends on the
/// instance's type — Modded gets Mods + Shaderpacks (plan §7.1 / §7.2);
/// Vanilla shows the concrete categories directly (picture 4 removed the
/// old combined Content overview tab).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DetailTab {
    /// Modded only.
    Mods,
    Screenshots,
    Resourcepacks,
    /// Modded only.
    Shaderpacks,
    World,
    Console,
}

impl DetailTab {
    pub(super) fn label(self) -> &'static str {
        match self {
            DetailTab::Mods => "Mods",
            DetailTab::Screenshots => "Screenshots",
            DetailTab::Resourcepacks => "Resourcepacks",
            DetailTab::Shaderpacks => "Shaderpacks",
            DetailTab::World => "World",
            DetailTab::Console => "Console",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            DetailTab::Mods => "extension",
            DetailTab::Screenshots => "image",
            DetailTab::Resourcepacks => "palette",
            DetailTab::Shaderpacks => "auto_awesome",
            DetailTab::World => "public",
            DetailTab::Console => "terminal",
        }
    }

    /// The category a listed entry of this tab wears.
    fn entry_category(self) -> &'static str {
        match self {
            DetailTab::Mods => "Mod",
            DetailTab::Screenshots => "Screenshot",
            DetailTab::Resourcepacks => "Resource pack",
            DetailTab::Shaderpacks => "Shader pack",
            DetailTab::World => "World",
            DetailTab::Console => "Log",
        }
    }

    /// True when the category supports adding content (§8). Screenshots
    /// and Console are view/manage-only.
    fn supports_add(self) -> bool {
        !matches!(self, DetailTab::Screenshots | DetailTab::Console)
    }
}

/// The tab set for an instance type (plan §7.1 / §7.2): Vanilla shows the
/// concrete category tabs (Mods / Screenshots / Resourcepacks / World /
/// Console); every loader other than Vanilla adds Shaderpacks too. The
/// former combined "Content" overview tab is gone (picture 4) — each
/// category is browsed directly.
pub(super) fn detail_tabs(cfg: &InstanceConfig) -> Vec<DetailTab> {
    if cfg.loader == "Vanilla" {
        vec![
            DetailTab::Mods,
            DetailTab::Screenshots,
            DetailTab::Resourcepacks,
            DetailTab::World,
            DetailTab::Console,
        ]
    } else {
        vec![
            DetailTab::Mods,
            DetailTab::Screenshots,
            DetailTab::Resourcepacks,
            DetailTab::Shaderpacks,
            DetailTab::World,
            DetailTab::Console,
        ]
    }
}

// ─── Folder scans ───────────────────────────────────────────────────────────

/// The instance's `minecraft/` folder (its working directory).
fn instance_mc_dir(cfg: &InstanceConfig, rel: &str) -> Option<PathBuf> {
    let engine = engine::from_settings(Some(&cfg.engine));
    let base = engine::instances_dir(engine).ok()?;
    let dir = base.join(rel).join("minecraft");
    dir.is_dir().then_some(dir)
}

/// The on-disk folder a tab lists.
fn category_dir(mc: &Path, tab: DetailTab) -> Option<PathBuf> {
    let sub = match tab {
        DetailTab::Mods => "mods",
        DetailTab::Screenshots => "screenshots",
        DetailTab::Resourcepacks => "resourcepacks",
        DetailTab::Shaderpacks => "shaderpacks",
        DetailTab::World => "saves",
        // Console reads logs (no single folder to list).
        DetailTab::Console => return None,
    };
    Some(mc.join(sub))
}

/// Every direct child of `dir` as an entry (files + folders), sorted by
/// name. A missing folder simply lists nothing.
fn scan_dir(dir: &Path, category: &'static str) -> Vec<ContentEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<ContentEntry> = entries
        .flatten()
        .map(|entry| {
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            ContentEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                is_dir,
                bytes,
                category,
            }
        })
        .collect();
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

/// The tail of the instance's `minecraft/logs/latest.log` — the output of
/// *this* instance (plan §7.3), not another one's.
fn read_console_tail(mc: &Path, max_lines: usize) -> Option<ConsoleSnapshot> {
    let log = mc.join("logs").join("latest.log");
    let meta = std::fs::metadata(&log).ok()?;
    let raw = std::fs::read_to_string(&log).ok()?;
    let lines: Vec<String> = raw
        .lines()
        .rev()
        .take(max_lines)
        .map(str::to_string)
        .collect();
    Some(ConsoleSnapshot {
        file: "latest.log".into(),
        lines,
        bytes: meta.len(),
    })
}

/// The longest run of characters left un-broken inside a console line. Log
/// lines are full of file paths and `-cp` classpaths — single tokens far
/// wider than the card — and a word-boundary wrapper alone would push the
/// card past the window's right edge (picture 1: the `java -cp` line
/// clipped mid-path). Every token longer than this gets a zero-width
/// space every `CONSOLE_TOKEN_CHUNK` characters, which the Unicode line
/// breaker treats as a wrap opportunity: the card keeps its width and the
/// path folds onto the next line instead.
const CONSOLE_TOKEN_CHUNK: usize = 96;

/// One console line, wrapped for display: a `SharedString` whose long
/// unbroken tokens carry zero-width break opportunities so word wrap can
/// always fold the line inside the card. The raw text stays untouched —
/// copy writes the original line, not this display form.
fn wrap_console_line(line: &str) -> SharedString {
    let mut out = String::with_capacity(line.len() + 8);
    let mut last_flush = 0usize; // byte offset; out is filled up to here
    let mut token_start: Option<usize> = None; // byte offset of the token's first char

    // Re-emit the pending slice [last_flush..end) with the long token
    // inside it broken every CONSOLE_TOKEN_CHUNK chars.
    fn flush_token(out: &mut String, line: &str, last_flush: &mut usize, token: (usize, usize)) {
        let (start, end) = token;
        out.push_str(&line[*last_flush..start]);
        let mut emitted = 0usize;
        for c in line[start..end].chars() {
            out.push(c);
            emitted += 1;
            if emitted % CONSOLE_TOKEN_CHUNK == 0 {
                out.push('\u{200B}');
            }
        }
        *last_flush = end;
    }

    for (byte_ix, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = token_start.take() {
                if byte_ix - start > CONSOLE_TOKEN_CHUNK {
                    flush_token(&mut out, line, &mut last_flush, (start, byte_ix));
                }
            }
        } else if token_start.is_none() {
            token_start = Some(byte_ix);
        }
    }
    if let Some(start) = token_start {
        if line.len() - start > CONSOLE_TOKEN_CHUNK {
            flush_token(&mut out, line, &mut last_flush, (start, line.len()));
        }
    }
    out.push_str(&line[last_flush..]);
    out.into()
}

/// The live session's console rows — the launcher's own `[FolaMC]` lines
/// wear the primary color. Shared by the Console tab and the fullscreen
/// console layer.
fn console_lines_live(snapshot: &[String]) -> Div {
    let mut lines = div().flex().flex_col().gap(rem(1.0));
    for line in snapshot {
        let is_fola = line.starts_with("[FolaMC]");
        lines = lines.child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(if is_fola {
                    ColorRole::PRIMARY
                } else {
                    ColorRole::ON_SURFACE_VARIANT
                }))
                .min_w_0()
                .child(wrap_console_line(line)),
        );
    }
    lines
}

/// The logs/latest.log tail's console rows. Shared by the Console tab
/// and the fullscreen console layer.
fn console_lines_tail(rows: &[String]) -> Div {
    let mut lines = div().flex().flex_col().gap(rem(2.0));
    for line in rows {
        lines = lines.child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .min_w_0()
                .child(wrap_console_line(line)),
        );
    }
    lines
}

/// Fill `det.entries` / `det.console` for the active tab (called on open,
/// tab switch, import and delete — never during every render frame).
fn rescan_details(det: &mut OpenInstance) {
    let Some(mc) = instance_mc_dir(&det.cfg, &det.rel) else {
        det.entries = Vec::new();
        det.console = None;
        return;
    };
    let tabs = detail_tabs(&det.cfg);
    let Some(tab) = tabs.get(det.tab).copied() else {
        det.entries = Vec::new();
        det.console = None;
        return;
    };
    det.entries = match tab {
        DetailTab::Console => Vec::new(),
        other => scan_dir(
            &category_dir(&mc, other).unwrap_or_else(|| mc.clone()),
            other.entry_category(),
        ),
    };
    det.console = if tab == DetailTab::Console {
        read_console_tail(&mc, 160)
    } else {
        None
    };
}

fn human_bytes(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// The glyph an entry wears: folders, archives, mods, images and logs
/// each get their own.
fn entry_icon(entry: &ContentEntry) -> &'static str {
    if entry.is_dir {
        return match entry.category {
            "World" => "public",
            _ => "folder",
        };
    }
    match entry
        .name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .as_str()
    {
        "jar" => "extension",
        "zip" => "folder_zip",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "image",
        "log" | "txt" | "json" => "description",
        _ => "draft",
    }
}

// ─── View entry points ──────────────────────────────────────────────────────

impl JavaClientView {
    /// Open the details view for an instance (`rel` = the instance folder
    /// relative to `java/instances/`). Called by a plain click on a tile
    /// or a Home instance card, and by the tile menu's Open action.
    pub(super) fn open_instance_details(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Ok(base) = self.instances_base() else {
            return;
        };
        let dir = base.join(rel);
        let Some(raw) = std::fs::read_to_string(dir.join("instance.json")).ok() else {
            self.set_notice(format!("Could not open {rel}"), true, cx);
            return;
        };
        let Ok(cfg) = serde_json::from_str::<InstanceConfig>(&raw) else {
            self.set_notice(format!("Could not read {rel}'s instance.json"), true, cx);
            return;
        };
        let now = self.now_ms();
        let mut det = OpenInstance {
            rel: rel.to_string(),
            cfg,
            tab: 0,
            tab_changed_ms: now,
            entries: Vec::new(),
            console: None,
            importing: false,
        };
        rescan_details(&mut det);
        self.open_instance = Some(det);
        self.mark_rust_content_stale();
        self.note_content_changed(now);
        cx.notify();
    }

    /// Close the details view and return to the Instances list.
    pub(super) fn close_instance_details(&mut self, cx: &mut Context<Self>) {
        self.open_instance = None;
        // The fullscreen console belongs to the open instance's console —
        // leaving the details view closes the layer too.
        self.console_fullscreen = false;
        let now = self.now_ms();
        self.note_content_changed(now);
        cx.notify();
    }

    /// Switch the details view's tab (and re-scan its category).
    pub(super) fn set_details_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        let now = self.now_ms();
        let Some(mut det) = self.open_instance.clone() else {
            return;
        };
        if det.tab != tab {
            det.tab = tab;
            det.tab_changed_ms = now;
            rescan_details(&mut det);
            self.open_instance = Some(det);
            cx.notify();
        }
    }

    /// Refresh the open details view's data (called after the prepare
    /// flow finishes, after a group move, or after an import/delete).
    pub(super) fn rescan_open_details(&mut self) {
        let Some(mut det) = self.open_instance.clone() else {
            return;
        };
        // Re-read the config so a finished prepare flips the status chip.
        if let Ok(base) = self.instances_base() {
            if let Ok(raw) = std::fs::read_to_string(base.join(&det.rel).join("instance.json")) {
                if let Ok(cfg) = serde_json::from_str::<InstanceConfig>(&raw) {
                    det.cfg = cfg;
                }
            }
        }
        rescan_details(&mut det);
        self.open_instance = Some(det);
        self.mark_rust_content_stale();
    }

    /// The browse destination on Discover for a category (§8,
    /// category-aware): the catalog tab that serves that content type.
    fn discover_tab_for(tab: DetailTab) -> usize {
        match tab {
            DetailTab::Mods => 1,          // Mods
            DetailTab::Resourcepacks => 2, // Resource Packs
            DetailTab::Shaderpacks => 4,   // Shaders
            _ => 0,
        }
    }

    /// "Browse on Discover": jump to the category's Discover tab.
    fn browse_details_category(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        let target = Self::discover_tab_for(tab);
        self.set_selected_nav(2, cx);
        if self.discover_tab != target {
            self.discover_tab = target;
            self.note_discover_tab(target);
            self.discover_items_dirty = true;
        }
        let now = self.now_ms();
        self.note_content_changed(now);
        cx.notify();
    }

    /// "Import from file..." for the active tab's category: pick files
    /// (or a world folder) and copy them into the instance on the
    /// background executor (plan §8 keeps the local import alongside
    /// browsing).
    pub(super) fn import_details_content(&mut self, cx: &mut Context<Self>) {
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        let tabs = detail_tabs(&det.cfg);
        let Some(tab) = tabs.get(det.tab).copied() else {
            return;
        };
        if !tab.supports_add() {
            return;
        }
        if self.is_busy_rust(&det.rel, cx) {
            return;
        }
        if self.engine == Engine::Rust && tab != DetailTab::World {
            self.import_rust_files(det.rel, tab, cx);
            return;
        }
        // Worlds import folders; every other category imports files.
        let (files, dirs, prompt) = match tab {
            DetailTab::World => (
                false,
                true,
                "Select a world folder to add to this instance".to_string(),
            ),
            other => (
                true,
                false,
                match other {
                    DetailTab::Mods => "Select mod files (.jar)".to_string(),
                    DetailTab::Resourcepacks => "Select resource packs (.zip)".to_string(),
                    DetailTab::Shaderpacks => "Select shader packs (.zip)".to_string(),
                    _ => "Select files".to_string(),
                },
            ),
        };
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files,
            directories: dirs,
            multiple: true,
            prompt: Some(prompt.into()),
        });
        let rel = det.rel.clone();
        let tab_for_route = tab;
        let base = self.instances_base();
        self.set_details_importing(true, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let result = cx
                    .background_executor()
                    .spawn(async move { import_paths_blocking(&base?.join(&rel), tab_for_route, paths) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.set_details_importing(false, cx);
                    match result {
                        Ok(count) => {
                            this.rescan_open_details();
                            if count > 0 {
                                this.set_notice(
                                    format!("Added {count} item(s) to the instance"),
                                    false,
                                    cx,
                                );
                            }
                        }
                        Err(e) => {
                            this.set_notice(format!("Could not add content: {e}"), true, cx);
                        }
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |this, cx| {
                    this.set_details_importing(false, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_details_importing(&mut self, busy: bool, cx: &mut Context<Self>) {
        if let Some(det) = self.open_instance.as_mut() {
            det.importing = busy;
        }
        cx.notify();
    }

    /// Delete one listed entry (the manage half of view/manage; works for
    /// every category except Console). Deleted mods also drop out of the
    /// origin registry so the update check stops tracking them.
    pub(super) fn delete_details_entry(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        let tabs = detail_tabs(&det.cfg);
        let Some(tab) = tabs.get(det.tab).copied() else {
            return;
        };
        let Some(mc) = instance_mc_dir(&det.cfg, &det.rel) else {
            return;
        };
        let Ok(base) = self.instances_base() else {
            return;
        };
        let Some(dir) = category_dir(&mc, tab) else {
            return;
        };
        let target = dir.join(name);
        if !target.is_file() && !target.is_dir() {
            return;
        }
        if self.is_busy_rust(&det.rel, cx) {
            return;
        }
        let result = if target.is_dir() {
            std::fs::remove_dir_all(&target)
        } else {
            std::fs::remove_file(&target)
        };
        match result {
            Ok(()) => {
                if tab == DetailTab::Mods {
                    let _ = crate::launcher::java::modinstall::remove_origin_blocking(
                        &base.join(&det.rel),
                        name,
                    );
                }
                self.rescan_open_details();
                self.set_notice(format!("Deleted {name}"), false, cx);
            }
            Err(e) => {
                self.set_notice(format!("Could not delete {name}: {e}"), true, cx);
            }
        }
        cx.notify();
    }
}

/// Copy the picked paths into the instance's category folders (blocking —
/// runs on the background executor). `.jar` files land in mods, `.zip`
/// archives in resourcepacks, folders in saves.
fn import_paths_blocking(
    instance_dir: &Path,
    tab: DetailTab,
    paths: Vec<PathBuf>,
) -> anyhow::Result<usize> {
    let mc = instance_dir.join("minecraft");
    let mut count = 0usize;
    for path in paths {
        let dest_dir = match tab {
            DetailTab::World => mc.join("saves"),
            DetailTab::Mods => mc.join("mods"),
            DetailTab::Resourcepacks => mc.join("resourcepacks"),
            DetailTab::Shaderpacks => mc.join("shaderpacks"),
            // View-only categories never reach here.
            _ => anyhow::bail!("this category does not support adding content"),
        };
        std::fs::create_dir_all(&dest_dir)?;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "content".into());
        let mut target = dest_dir.join(&file_name);
        // Never overwrite an existing entry: "name (2).ext", "name (3)"...
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string());
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()));
        let mut n = 1u32;
        while target.exists() {
            let name = match (&stem, &ext) {
                (Some(stem), Some(ext)) => format!("{stem} ({n}){ext}"),
                _ => format!("{file_name} ({n})"),
            };
            target = dest_dir.join(name);
            n += 1;
        }
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
        }
        count += 1;
    }
    Ok(count)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

// ─── Rendering ───────────────────────────────────────────────────────────────

/// The details header's action menu (Repair / Customise / Export), which
/// grows out of the Play split button's chevron (`suck_menu`).
const DETAILS_MENU: &str = "java-details-action-menu";

/// The popup id of the active tab's Add-more menu (controlled through
/// `open_menu`, like every other dropdown).
const fn add_more_popup_id(tab: DetailTab) -> &'static str {
    match tab {
        DetailTab::Mods => "java-details-add-mods-popup",
        DetailTab::Resourcepacks => "java-details-add-resourcepacks-popup",
        DetailTab::Shaderpacks => "java-details-add-shaderpacks-popup",
        DetailTab::World => "java-details-add-world-popup",
        DetailTab::Screenshots | DetailTab::Console => "java-details-add-none-popup",
    }
}

impl JavaClientView {
    /// The details view: header (name / type / status / Play), the
    /// type-specific tab shelf, and the active tab's content.
    pub(super) fn render_instance_details(
        &mut self,
        now_ms: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);

        // If the instance vanished (deleted or moved elsewhere), fall
        // back to the Instances list.
        let live = {
            let Some(det) = self.open_instance.as_ref() else {
                return self.render_instances_tab(now_ms, cx);
            };
            self.instances_base()
                .map(|base| base.join(&det.rel).join("instance.json").is_file())
                .unwrap_or(false)
        };
        if !live {
            self.open_instance = None;
            return self.render_instances_tab(now_ms, cx);
        }

        let Some(det) = self.open_instance.clone() else {
            return self.render_instances_tab(now_ms, cx);
        };
        let cfg = det.cfg.clone();
        let tabs = detail_tabs(&cfg);
        let active = tabs.get(det.tab).copied().unwrap_or(DetailTab::Mods);

        // ── Header ────────────────────────────────────────────────────────
        let bg = cfg
            .icon_bg
            .as_deref()
            .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
            .unwrap_or(0x6750A4);
        let symbol_name = cfg.icon_symbol.as_deref().unwrap_or("deployed_code");
        // Picture 2: ONE split button replaces the old Edit + Play pair.
        // The main segment IS the primary action — Play once the instance
        // is prepared, Prepare before that — and the dropdown carries
        // Repair (re-run the prepare flow), Customise instance (the visual
        // `<instancename>.json` editor) and Export instance….
        let rel_for_main = det.rel.clone();
        let action_menu = {
            let view = cx.entity().downgrade();
            let rel_for_menu = det.rel.clone();
            MaterialMenu::new("java-details-action-menu")
                .item({
                    let view = view.clone();
                    let rel = rel_for_menu.clone();
                    let cfg = cfg.clone();
                    menu_item(
                        "Repair",
                        "construction",
                        false,
                        &view,
                        move |this, _window, cx| {
                            // Repair = (re-)run the prepare flow: download or
                            // verify the game files, then the Java picker.
                            this.prepare_new_instance(rel.clone(), &cfg, cx);
                        },
                    )
                })
                .item({
                    let view = view.clone();
                    let rel = rel_for_menu.clone();
                    menu_item("Customise instance", "edit", false, &view, move |this, window, cx| {
                        let rel = rel.clone();
                        this.open_profile_editor(&rel, window, cx);
                    })
                })
                .item({
                    let view = view.clone();
                    let rel = rel_for_menu.clone();
                    menu_item("Export instance…", "upload", false, &view, move |this, _window, cx| {
                        this.open_export_dialog(&rel, cx);
                    })
                })
        };
        let (main_label, main_icon) = if cfg.prepared {
            ("Play", "play_arrow")
        } else {
            ("Prepare", "download")
        };
        // Captured by value for the main click — the cfg itself stays
        // borrowed for the header rows below.
        let main_prepared = cfg.prepared;
        let main_cfg = cfg.clone();
        // The kit's split button with no menu of its own: the chevron
        // segment still reports its press, and turns round while the menu
        // is open, and the menu itself grows out of it (`suck_menu`) —
        // the kit's popup would only slide it down from its top edge.
        let chevron_slot = self.suck_trigger_slot(DETAILS_MENU, cx);
        self.suck_menu_content(
            DETAILS_MENU,
            suck_menu::SuckOrigin::filled(),
            action_menu,
            cx,
        );
        let play_action = div()
            .relative()
            .child(
                SplitButton::new(
                    "java-details-play",
                    main_label,
                    "Repair, customise or export this instance",
                )
                .icon(button_icon(main_icon))
                .variant(ButtonVariant::Filled)
                .button_size(ButtonSize::Medium)
                .open(self.suck_menu_open(DETAILS_MENU))
                .on_toggle(cx.listener(|this, open: &bool, _, cx| {
                    this.set_suck_menu(DETAILS_MENU, *open, cx);
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if main_prepared {
                        this.start_launch(&rel_for_main, cx);
                    } else {
                        // Same prepare flow as the Repair menu item — the
                        // main segment is the shortcut for it.
                        this.prepare_new_instance(rel_for_main.clone(), &main_cfg, cx);
                    }
                })),
            )
            // The chevron's rectangle, which the menu grows out of: the kit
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
        let group_label = match det.rel.split_once('/') {
            Some((group, _)) => format!("in {group}"),
            None => "No group".to_string(),
        };

        let back = IconButton::new(
            "java-details-back",
            button_icon("arrow_back"),
            "Back to Instances",
        )
        .variant(IconButtonVariant::Tonal)
        .button_size(ButtonSize::Small)
        .on_click(cx.listener(|this, _, _, cx| {
            this.close_instance_details(cx);
        }));

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(14.0))
            .opacity((0.3 + 0.7 * p).clamp(0.0, 1.0))
            .child(back)
            .child(
                div()
                    .size(rem(44.0))
                    .rounded(sx(16.0))
                    .bg(hex_rgba(bg, 1.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        MaterialIcon::from(symbol(symbol_name))
                            .size(sx(22.0))
                            .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(rem(2.0))
                    .child(
                        div().overflow_hidden().child(
                            m3_type(div(), TypeRole::HeadlineSmall)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(cfg.name.clone()),
                        ),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "{} · {} · {} · created {}",
                                cfg.loader,
                                cfg.game_version,
                                group_label,
                                relative_time(&cfg.created_at)
                            )),
                    ),
            )
            .child(play_action);

        // ── Tab shelf + the Add more... action (§8) ─────────────────────
        // Picture 1 / video 4 / picture 2: the loose pills are gone — the
        // sections are ONE connected segmented strip (--|--|--|--|--) in
        // the kit's own style (the same group Settings uses for its
        // Mode / Contrast switches), filling the row edge to edge with
        // persistent icons and radio semantics. The Add more... action
        // moved DOWN out of the strip (picture 1's red arrow + circled
        // spot): it rides its own row under the shelf, right-aligned,
        // where the arrow pointed — so the strip stays a pure section
        // nav and never reflows when the active tab changes.
        let view = cx.entity().downgrade();
        let tab_group = {
            let mut group = ConnectedButtonGroup::new("java-details-tabs", "Instance sections")
                .options(tabs.iter().map(|tab| (tab.label(), tab.label())))
                .selected(active.label())
                .segmented()
                .on_change({
                    let tabs_for_change = tabs.clone();
                    let view = view.clone();
                    move |value: &SharedString, _window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(i) = tabs_for_change
                                .iter()
                                .position(|tab| tab.label() == value.as_ref())
                            {
                                this.set_details_tab(i, cx);
                            }
                        });
                    }
                });
            for tab in &tabs {
                group = group.icon(tab.label(), button_icon(tab.icon()));
            }
            group
        };

        // The Add-more control: a category-aware menu for Mods /
        // Resourcepacks / Shaderpacks, a direct import button for World,
        // and nothing for Screenshots / Console.
        let add_control: Option<AnyElement> = if active.supports_add() {
            let browse_label: &'static str = match active {
                DetailTab::Mods => "Browse mods",
                DetailTab::Resourcepacks => "Browse resource packs",
                DetailTab::Shaderpacks => "Browse shaders",
                _ => "Browse",
            };
            let view_menu = cx.entity().downgrade();
            let tab_browse = active;
            if active == DetailTab::World {
                // Worlds have no catalog category yet — the folder import
                // is the whole flow (a one-item menu would be noise).
                Some(
                    material_button("java-details-add-world", ButtonVariant::Tonal)
                        .icon(button_icon("add"))
                        .child("Add more...")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.import_details_content(cx);
                        }))
                        .into_any_element(),
                )
            } else {
                let mut menu = MaterialMenu::new(format!(
                    "java-details-add-{}-items",
                    active.label().to_lowercase()
                ))
                .items([
                    menu_item(
                        browse_label,
                        "travel_explore",
                        false,
                        &view_menu,
                        move |this, _, cx| {
                            this.browse_details_category(tab_browse, cx);
                        },
                    ),
                    menu_item(
                        "Import from file...",
                        "upload_file",
                        false,
                        &view_menu,
                        move |this, _, cx| {
                            this.import_details_content(cx);
                        },
                    ),
                ]);
                // Mods also carry the update check against their
                // providers (the fola-mods.json origin registry).
                if active == DetailTab::Mods || self.engine == Engine::Rust {
                    let rel_for_updates = det.rel.clone();
                    menu = menu.item(
                        menu_item(
                            match self.engine {
                                Engine::Java => "Check for mod updates",
                                Engine::Rust => "Check for updates",
                            },
                            "update",
                            false,
                            &view_menu,
                            move |this, _, cx| {
                                let rel = rel_for_updates.clone();
                                match this.engine {
                                    Engine::Java => this.check_instance_updates(&rel, cx),
                                    Engine::Rust => this.check_rust_updates(&rel, cx),
                                }
                            },
                        ),
                    );
                }
                let popup_id = add_more_popup_id(active);
                let trigger = menu_trigger("java-details-add", "Add more...", "add");
                Some(
                    div()
                        .child(
                            MenuPopup::new(popup_id, trigger, menu) // popups: allow — still opens the old way; the next round moves it onto the travel
                                .open(self.open_menu == Some(popup_id))
                                .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                                    this.set_menu_open(popup_id, *open, cx);
                                })),
                        )
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        let busy_line = det.importing.then(|| {
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("Adding content...")
        });

        // The shelf fills the whole row; Add more... rides below it,
        // right-aligned (picture 1's circled spot under the old pill).
        let tabs_row = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                // No overflow_x_scroll here: a scroll container measures
                // its children with unbounded width, which would defeat the
                // segmented strip's row-filling spread.
                div()
                    .id("java-details-tabs-scroll")
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_w_0()
                    .w_full()
                    .child(tab_group),
            )
            .when(busy_line.is_some() || add_control.is_some(), | el | {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(rem(12.0))
                        .children(busy_line)
                        .when_some(add_control, |el, add| el.child(add)),
                )
            });

        // ── The active tab's content, with an expressive swap ───────
        // Slide + fade on every tab switch: the pane travels 8pt from the
        // direction of travel (matching the Settings section slide) while
        // fading in on the M3 fast-spatial cadence — an animated swap,
        // never a hard cut.
        let fade = ((now_ms - det.tab_changed_ms) / 260.0).clamp(0.0, 1.0);
        let eased = fade * fade * (3.0 - 2.0 * fade);
        let content = self.render_details_tab_content(active, &det, cx);

        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .px(rem(28.0))
            .pt(rem(20.0))
            .child(header)
            .child(tabs_row)
            .child(
                // The entrance motion (margin + opacity) stays on the outer
                // wrapper so it never scrolls inside the pane. The
                // smooth-scroll pane (gliding wheel) replaces the old raw
                // overflow scroll container — EXCEPT for the Console tab:
                // a console is a scrollable surface itself, so it mounts
                // directly and fills the remaining height (picture 3's
                // dead band below a 560px-capped card is gone — the log
                // card now grows to the bottom of the pane and scrolls
                // inside itself).
                {
                    let pane = div()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .opacity((eased.clamp(0.0, 1.0)) as f32)
                        .mt(px((8.0 * (1.0 - eased) + 6.0 * (1.0 - eased)) as f32));
                    if active == DetailTab::Console {
                        pane.child(
                            div()
                                .id("java-details-console-pane")
                                .w_full()
                                .h_full()
                                .flex()
                                .flex_col()
                                .child(content),
                        )
                    } else {
                        // Every tab's content sits in the same card (the
                        // kit's `tab_card`): full width, one padding, one
                        // corner radius, and a least height — so the card
                        // is the same size on Mods, Screenshots,
                        // Resourcepacks, Shaderpacks and World, with one
                        // row or twenty.
                        pane.child(
                            smooth_scroll_list("java-details-scroll")
                                .w_full()
                                .h_full()
                                .child(tab_card(content)),
                        )
                    }
                },
            )
            .into_any_element()
    }

    /// The active tab's pane: the entries list (with a delete action per
    /// entry), the console log, or the category's empty state.
    fn render_details_tab_content(
        &mut self,
        tab: DetailTab,
        det: &OpenInstance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match tab {
            DetailTab::Console => self.render_details_console(det, cx),
            DetailTab::Screenshots => self.render_details_list(tab, det, cx),
            _ if self.engine == Engine::Rust => self.render_rust_content_tab(tab, det, cx),
            _ => self.render_details_list(tab, det, cx),
        }
    }

    /// Record a console Copy click (the button's "Copied" receipt starts).
    fn note_console_copied(&mut self, cx: &mut Context<Self>) {
        self.console_copied_ms = Some(self.now_ms());
        cx.notify();
    }

    /// Whether the console Copy receipt is still showing.
    fn console_copy_recent(&self) -> bool {
        self.console_copied_ms
            .map(|t| self.now_ms() - t < 1_600.0)
            .unwrap_or(false)
    }

    /// The console header's Copy button (shared by the live session, the
    /// log tail and the fullscreen layer): copies `text` — the RAW lines,
    /// never the ZWSP-folded display form — and wears "Copied" for 1.6s.
    fn console_copy_button(
        &self,
        id: SharedString,
        text: String,
        cx: &mut Context<Self>,
    ) -> MaterialButton {
        let copied = self.console_copy_recent();
        material_button(id, ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(button_icon(if copied {
                "check"
            } else {
                "content_copy"
            }))
            .child(if copied { "Copied" } else { "Copy" })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.note_console_copied(cx);
                cx.write_to_clipboard(text.clone().into());
            }))
    }

    /// The console header's fullscreen toggle (shared by every console
    /// surface): a tonal icon button that flips the fullscreen layer.
    /// The glyphs are `open_in_full` / `close_fullscreen` — the catalog
    /// has no `open_fullscreen` symbol, and a missing name silently
    /// falls back to a wrong glyph (the "buggy expand icon" in picture 3).
    fn console_fullscreen_button(
        &self,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> IconButton {
        let fullscreen = self.console_fullscreen;
        IconButton::new(
            id,
            button_icon(if fullscreen {
                "close_fullscreen"
            } else {
                "open_in_full"
            }),
            if fullscreen {
                "Exit fullscreen"
            } else {
                "Fullscreen console"
            },
        )
        .variant(IconButtonVariant::Tonal)
        .button_size(ButtonSize::Small)
        .on_click(cx.listener(|this, _, _, cx| {
            this.console_fullscreen = !this.console_fullscreen;
            cx.notify();
        }))
    }

    /// The Console tab's fullscreen page — the console opened as ITS OWN
    /// UI (picture 3: "every ui should open in it's self ui not on top of
    /// other"): while it is open the launcher's topbar / rail / page are
    /// unmounted (the same own-UI treatment Settings got), so nothing
    /// behind it can be clicked or scrolled, and the page fills the whole
    /// window — one header (title, Copy, the exit toggle) and the log
    /// card below, same data paths as the inline Console tab. The
    /// launching popup still paints above it (it mounts later).
    pub(super) fn render_console_fullscreen(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(det) = self.open_instance.clone() else {
            return div().into_any_element();
        };

        // The same source order as the Console tab: a live (or
        // just-finished) game session first, then the instance's own
        // logs/latest.log tail.
        let (title, copy_text, lines) = if let Some(live) = self.live_games.get(&det.rel) {
            let running = live.is_running();
            let snapshot: Vec<String> = live
                .lines
                .lock()
                .map(|buf| buf.snapshot(CONSOLE_VISIBLE))
                .unwrap_or_default();
            (
                format!(
                    "{} — last {} lines{} (pid {})",
                    live.name,
                    snapshot.len(),
                    if running {
                        " · live"
                    } else {
                        " · session ended"
                    },
                    live.pid
                ),
                snapshot.join("\n"),
                console_lines_live(&snapshot).into_any_element(),
            )
        } else if let Some(console) = &det.console {
            (
                format!(
                    "{} — last {} lines of {} ({})",
                    console.file,
                    console.lines.len(),
                    det.cfg.name,
                    human_bytes(console.bytes)
                ),
                console.lines.join("\n"),
                console_lines_tail(&console.lines).into_any_element(),
            )
        } else {
            // No console at all: the empty message, still full-window.
            (
                "No console output yet".to_string(),
                String::new(),
                empty_state(
                    "terminal",
                    "No console output yet",
                    "This instance has no log — its own output will appear here after it runs.",
                )
                .into_any_element(),
            )
        };

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .child(role_icon("terminal", 20.0, ColorRole::ON_SURFACE_VARIANT))
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(title),
            )
            .child(self.console_copy_button(
                "java-console-full-copy".into(),
                copy_text,
                cx,
            ))
            .child(self.console_fullscreen_button(
                "java-console-full-exit".into(),
                cx,
            ));

        // The card: no max height here — it fills the window.
        let card = div()
            .id("java-console-fullscreen-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .rounded(sx(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .p(rem(16.0))
            .overflow_y_scroll()
            .child(lines);

        // The layer enters on a quick fade + rise (the fast-effects
        // token); all layout styles sit before with_animation.
        let enter = gpui_kit::Animation::new(std::time::Duration::from_millis(260)).with_easing(
            folamc_ui_kit::xml::motion::easing(
                folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_EFFECTS,
            ),
        );
        // The page paints as the window's only content (the chrome under
        // it was unmounted, leaving empty placeholders) — absolute inset so
        // it owns every pixel, the same mounting Settings uses. The
        // difference from before: there IS no launcher UI behind it
        // anymore, so nothing behind can be clicked or scrolled.
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .bg(color(ColorRole::SURFACE))
            .px(rem(28.0))
            .py(rem(20.0))
            .with_animation("java-console-fullscreen-enter", enter, |el, d| {
                el.opacity(d.clamp(0.0, 1.0))
                    .mt(px(10.0 * (1.0 - d.clamp(0.0, 1.0))))
            })
            .child(header)
            .child(card)
            .into_any_element()
    }

    fn render_details_console(&mut self, det: &OpenInstance, cx: &mut Context<Self>) -> AnyElement {
        // A live (or just-finished) game session for THIS instance
        // streams here — its merged stdout + stderr, plus the launcher's
        // own launch/exit lines.
        if let Some(live) = self.live_games.get(&det.rel) {
            let running = live.is_running();
            let snapshot: Vec<String> = live
                .lines
                .lock()
                .map(|buf| buf.snapshot(CONSOLE_VISIBLE))
                .unwrap_or_default();
            let total = snapshot.len();

            let mut header = div().flex().flex_row().items_center().gap(rem(8.0));
            header = header
                .child(role_icon("terminal", 16.0, ColorRole::ON_SURFACE_VARIANT))
                .child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .flex_1()
                        .min_w_0()
                        .child(format!(
                            "{} — last {} lines{} (pid {})",
                            live.name,
                            total,
                            if running {
                                " · live"
                            } else {
                                " · session ended"
                            },
                            live.pid
                        )),
                );
            if running {
                let live_rel = live.rel.clone();
                let stop_pid = live.pid;
                header = header.child(
                    material_button(
                        SharedString::from(format!("java-console-stop-{stop_pid}")),
                        ButtonVariant::Tonal,
                    )
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("stop"))
                    .child("Stop")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stop_live_game(&live_rel, cx);
                    })),
                );
            } else {
                header = header.child(status_chip(0x4FCB6B, "Exited"));
            }
            // Copy + fullscreen: the console's two header actions (raw
            // text to the clipboard; the fullscreen layer toggle).
            header = header
                .child(self.console_copy_button(
                    SharedString::from(format!("java-console-copy-{}", live.pid)),
                    snapshot.join("\n"),
                    cx,
                ))
                .child(self.console_fullscreen_button(
                    SharedString::from(format!("java-console-full-{}", live.pid)),
                    cx,
                ));

            let lines = console_lines_live(&snapshot);

            return div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(header)
                .child(
                    div()
                        .id("java-details-console-scroll")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .rounded(sx(16.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER))
                        .p(rem(14.0))
                        .overflow_y_scroll()
                        .child(lines),
                )
                .into_any_element();
        }

        // No live session — the tail of the instance's own logs/latest.log.
        let Some(console) = &det.console else {
            return empty_state(
                "terminal",
                "No console output yet",
                "This instance has no log — its own output will appear here after it runs.",
            )
            .into_any_element();
        };
        let lines = console_lines_tail(&console.lines);
        div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(role_icon("terminal", 16.0, ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!(
                                "{} — last {} lines of {} ({})",
                                console.file,
                                console.lines.len(),
                                det.cfg.name,
                                human_bytes(console.bytes)
                            )),
                    )
                    // Copy + fullscreen: the log tail's two header actions.
                    .child(self.console_copy_button(
                        "java-console-log-copy".into(),
                        console.lines.join("\n"),
                        cx,
                    ))
                    .child(self.console_fullscreen_button(
                        "java-console-log-full".into(),
                        cx,
                    )),
            )
            .child(
                div()
                    .id("java-details-console-scroll")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .rounded(sx(16.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .p(rem(14.0))
                    .overflow_y_scroll()
                    .child(lines),
            )
            .into_any_element()
    }

    pub(super) fn render_details_list(
        &mut self,
        tab: DetailTab,
        det: &OpenInstance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if det.entries.is_empty() {
            // The category's empty state. Supported categories also carry
            // the §8 CTA alongside the header's Add more... action;
            // Screenshots deliberately offers nothing.
            let (icon, title, body): (&str, &str, String) = match tab {
                DetailTab::Mods => (
                    "extension",
                    "No mods installed",
                    "Add .jar files, or browse mods on Discover.".into(),
                ),
                DetailTab::Screenshots => (
                    "image",
                    "No screenshots yet",
                    "Screenshots from this instance will appear here after you play.".into(),
                ),
                DetailTab::Resourcepacks => (
                    "palette",
                    "No resource packs installed",
                    "Import a .zip to change the look of the game.".into(),
                ),
                DetailTab::Shaderpacks => (
                    "auto_awesome",
                    "No shader packs installed",
                    "Import a .zip to light the game up.".into(),
                ),
                DetailTab::World => (
                    "public",
                    "No worlds yet",
                    "Import a world folder — worlds also appear here after you play.".into(),
                ),
                DetailTab::Console => ("terminal", "No console output", String::new()),
            };
            let mut empty = empty_state(icon, title, &body).w_full().py(rem(8.0));
            empty = if tab.supports_add() {
                empty.child(
                    material_button("java-details-empty-add", ButtonVariant::Tonal)
                        .icon(button_icon("add"))
                        .child("Add more...")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.import_details_content(cx);
                        })),
                )
            } else {
                empty
            };
            return empty.into_any_element();
        }

        // The M3 lists-spec column: own-container rows + the 4px sliver.
        let mut rows = m3_list();
        for entry in &det.entries {
            let view_row = cx.entity().downgrade();
            let name = entry.name.clone();
            let icon = entry_icon(entry);
            let meta = if entry.is_dir {
                entry.category.to_string()
            } else {
                format!("{} · {}", entry.category, human_bytes(entry.bytes))
            };
            rows = rows.child(
                MaterialCard::new(
                    SharedString::from(format!(
                        "java-details-row-{}-{name}",
                        tab.label().to_lowercase()
                    )),
                    CardVariant::Filled,
                )
                .rounded(radius(R_LIST))
                .child(
                    div()
                        .w_full()
                        // The lists spec's baseline paddings.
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
                                            .child(name.clone()),
                                    ),
                                )
                                .child(
                                    m3_type(div(), TypeRole::BodySmall)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(meta),
                                ),
                        )
                        .child(
                            IconButton::new(
                                SharedString::from(format!(
                                    "java-details-del-{}-{name}",
                                    tab.label().to_lowercase()
                                )),
                                button_icon("delete"),
                                "Delete",
                            )
                            .button_size(ButtonSize::ExtraSmall)
                            .on_click(move |_, _, cx| {
                                let _ = view_row.update(cx, |this, cx| {
                                    this.delete_details_entry(&name, cx);
                                });
                            }),
                        ),
                ),
            );
        }
        rows.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // See skin3d.rs: importing the kit's test macro wholesale would shadow
    // the built-in #[test], so the helper under test is imported directly.
    use super::{wrap_console_line, CONSOLE_TOKEN_CHUNK};

    #[test]
    fn short_lines_pass_through_unchanged() {
        let line = "[FolaMC] The game exited (code 1).";
        assert_eq!(wrap_console_line(line).as_ref(), line);
    }

    #[test]
    fn long_tokens_gain_break_opportunities() {
        let path = "a".repeat(CONSOLE_TOKEN_CHUNK * 2 + 10);
        let line = format!("Java: {path} -Dfile.encoding=UTF-8");
        let wrapped = wrap_console_line(&line).to_string();
        // The zero-width spaces are the wrap opportunities the line breaker
        // needs; the visible characters are all still there.
        assert!(wrapped.contains('\u{200B}'));
        let stripped: String = wrapped.chars().filter(|c| *c != '\u{200B}').collect();
        assert_eq!(stripped, line);
    }

    #[test]
    fn normal_words_are_never_touched() {
        // A line made of many short words (well under the chunk) keeps its
        // exact text — no zero-width spaces anywhere.
        let line = "one two three four five six seven eight nine ten".repeat(4);
        let wrapped = wrap_console_line(&line).to_string();
        assert!(!wrapped.contains('\u{200B}'));
        assert_eq!(wrapped, line);
    }
}
