//! Java Engine client — a pure Material 3 Expressive surface built from
//! `gpui-kit-material` components and theme roles.
//!
//! Everything here uses the Material 3 color roles (`ColorRole::*`), type
//! scale, Material Symbols, and the kit's own animated components:
//! `TopAppBar`, `NavigationRail`, `MaterialCard`, `SplitButton`, `MaterialButton`,
//! `TextField`, `FilterChip`, `LinearProgress`, `CircularProgress` and
//! `MaterialDialog` (in `dialogs`). No hand-painted chrome, no 1px card outlines.

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::icons::Icon as MaterialIcon;
use gpui_kit_material::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{TryRecvError, self};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::launcher::java::catalog::{
    self, CatalogCache, CatalogItem, CatalogKind, CatalogSource, FetchJob, FetchOutcome,
};
use crate::launcher::java::instances::{InstanceConfig, self};
use crate::nav::RootNav;
use folamc_ui_kit::assets::Engine;
use std::ops::Range;

mod background_progress;
mod details;
mod dialogs;
mod engine;
mod gallery;
mod gallery_files;
mod home_bg;
pub(super) mod launch;
mod modpack;
mod modpack_groupselect;
mod modpage;
mod page;
mod preparing;
mod rust_console;
mod rust_content;
mod rust_create;
mod rust_details;
mod rust_discover;
mod rust_edit;
mod rust_job;
mod rust_job_dialog;
mod rust_packs;
mod rust_page;
mod rust_play;
mod rust_updates;
#[cfg(test)]
mod rust_view_tests;
pub(crate) mod settings;
mod update_popup;
mod skin3d;
mod skin_create;
mod server_process;
pub(crate) mod servers;
mod skins;
use dialogs::{AddAccountMethod, JavaDialogs, KeyedRestingBounds, RestingBounds, keyed_bounds_recorder};
mod suck_menu;
use launch::{Launches, LiveGame, ProfileEditor};
use modpack::{ExportDialog, ModpackJob};
use modpage::{ModPage, UpdateCheck};
use rust_content::RustContent;
use page::PageMotion;
use rust_job::{JobPhase, RustJob, build_panel_target};
use folamc_ui_kit::scale::sx;
use settings::SettingsState;
use skin3d::SkinTexture;
use skins::SkinState;

// QoL: the Home page hint says "Press N to quick create an instance".
// This action implements it; `app.rs` binds it to `n` in the `JavaClient`
// context (excluded while typing in inputs — `!Input`).
actions!(java_client, [CreateInstanceQuick]);

pub(super) const FALLBACK_GAME_VERSIONS: [&str; 8] = [
    "26.4", "26.3", "26.2", "26.1", "1.21.4", "1.21.3", "1.21.1", "1.20.1",
];

/// Result of the background JDK probe shown on the Home page.
#[derive(Clone, Debug)]
enum JavaRuntimeState {
    /// Probe still running.
    Unknown,
    /// `java` found (path logged by the probe).
    Found,
    /// No JDK/JRE detected — Home shows a warning card.
    Missing,
}

// ─── Material helpers ───────────────────────────────────────────────────────

// The icon/symbol/color helpers + the canonical widget set live in the GUI
// library (`src/lib/gui`) — re-exported here so every `use super::*` consumer
// (settings, dialogs, skins…) keeps working unchanged.
pub(super) use folamc_ui_kit::gui::tokens::{
    radius, sp, H_LIST_1LINE, LIST_ROW_GAP, R_CARD, R_LIST, SP_2, SP_3, SP_4, SP_5,
};
pub(super) use folamc_ui_kit::gui::widgets::{
    action_button, avatar_initial, block_card, empty_state, info_row, m3_list,
    menu_item, menu_select, menu_trigger, section_header, status_chip, tab_card,
};
pub(super) use folamc_ui_kit::gui::{button_icon, hex_rgba, role_icon, symbol};
pub(super) use folamc_ui_kit::gui::scroll::{
    smooth_scroll_list, smooth_scroll_virtual, SmoothScrollList,
};

pub(super) use folamc_ui_kit::gui::widgets::m3_type;
// The animated M3E progress indicators (the mod page's loading circle).
pub(super) use folamc_ui_kit::gui::progress::m3e_circular_indicator;

/// Wrap a `MaterialDialog` body with the 24dp Material horizontal inset.
/// The kit's non-divider content slot lays children flush against the
/// surface edge, so dialog bodies opt into the same padding as the
/// headline and actions.
/// M3 shared-axis transition for the details<->instances swap: opening a
/// tile slides the details page in from the right, going back slides the
/// list in from the left, both on the emphasized spatial token with a
/// soft overshoot — before this the swap was a hard cut.
///
/// `enter` says whether the entrance plays at all. It belongs to a
/// navigation; the launcher mounting again after a page had it unmounted
/// (Settings on its way out from over it) is not one, and the pane is then
/// simply there. A wrapper mounted later would play from its start — gpui
/// keeps an animation's state only while its wrapper is in the tree — so
/// the pane stays unwrapped until the next navigation (`nav_enter`).
pub(super) fn nav_transition(
    id: &'static str,
    child: impl IntoElement,
    dir: f32,
    enter: bool,
) -> AnyElement {
    // Fill the center pane: the pane is a flex row whose child used to
    // shrink-wrap to its content's max-content width (the header's
    // ~830px), so the instance page and the Instances tab both stopped
    // at ~62% of the window with a dead gap to the right of the header
    // buttons (picture 2) and the group banners (picture 3). Growing to
    // fill makes every w_full child inside — header, tab shelf, group
    // banners, console card — span the full window width.
    let pane = div().flex_1().min_w_0();
    if !enter {
        return pane.child(child).into_any_element();
    }
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(320)).with_easing(
        folamc_ui_kit::xml::motion::easing(folamc_ui_kit::xml::motion::EXPRESSIVE_DEFAULT_SPATIAL),
    );
    pane.with_animation(id, anim, move |el, d| {
        // Unclamped d: the slide overshoots ~2px past its rest point
        // and settles — a little life instead of a linear stop.
        el.opacity(d.clamp(0.0, 1.0)).ml(sx(dir * 24.0 * (1.0 - d)))
    })
    .child(child)
    .into_any_element()
}

pub(super) fn dialog_content(content: impl IntoElement) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .px(rem(24.0))
        .pb(rem(4.0))
        .flex()
        .flex_col()
        .child(content)
}

// The Instances tab's layout state (groups, tile order) is a sibling
// module so the Home card list and the tab share one loader.

pub(super) fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub(super) fn relative_time(iso: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        let now = chrono::Utc::now();
        let secs = now
            .signed_duration_since(dt.with_timezone(&chrono::Utc))
            .num_seconds()
            .max(0);
        if secs < 60 {
            "just now".into()
        } else if secs < 3600 {
            format!("{} min ago", secs / 60)
        } else if secs < 86_400 {
            let h = secs / 3600;
            format!("{h} hour{} ago", if h == 1 { "" } else { "s" })
        } else if secs < 86_400 * 30 {
            let d = secs / 86_400;
            format!("{d} day{} ago", if d == 1 { "" } else { "s" })
        } else if secs < 86_400 * 365 {
            let m = secs / (86_400 * 30);
            format!("{m} month{} ago", if m == 1 { "" } else { "s" })
        } else {
            let y = secs / (86_400 * 365);
            format!("{y} year{} ago", if y == 1 { "" } else { "s" })
        }
    } else {
        "recently".into()
    }
}

// ─── Expressive spatial spring (for one-off page entrances) ─────────────────

const SPATIAL_STIFF: f32 = 380.0;
const SPATIAL_DAMP: f32 = 0.80;
/// The M3E *bouncy* tier: one damping step springier than the spatial
/// tokens (0.65), so entrances land with a visible jelly overshoot.
const BOUNCY_DAMP: f32 = 0.65;
/// How hard a spring going home starts toward its target ([`M3Motion::depart`]):
/// this share of the spring's natural speed, times the distance left.
const DEPART_PUSH: f32 = 0.5;

/// Whether the system asks for reduced motion, read at the start of every
/// frame of the launcher's view. When it is on, every spring lands on its
/// target the moment it is retargeted: a popup is simply there and simply
/// gone, at the same bounds — the one switch for every travel and entrance
/// built on [`M3Motion`].
static REDUCE_MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record the system's reduced-motion setting for this frame. The
/// launcher's root view calls it before anything else.
pub(super) fn set_reduce_motion(on: bool) {
    REDUCE_MOTION.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Analytical unit-mass damped spring. The built-in Material components own
/// all of their own motion; this small spring gives the hero blocks and skin
/// preview the same expressive overshoot on first paint.
#[derive(Clone, Copy, Debug)]
pub(super) struct M3Motion {
    from: f32,
    to: f32,
    vel0: f32,
    start_ms: f64,
    stiffness: f32,
    damping: f32,
    value: f32,
    velocity: f32,
    unsettled: bool,
}

impl M3Motion {
    fn new(initial: f32, now_ms: f64, stiffness: f32, damping: f32) -> Self {
        Self {
            from: initial,
            to: initial,
            vel0: 0.0,
            start_ms: now_ms,
            stiffness,
            damping,
            value: initial,
            velocity: 0.0,
            unsettled: false,
        }
    }

    pub(super) fn spatial(initial: f32, now_ms: f64) -> Self {
        Self::new(initial, now_ms, SPATIAL_STIFF, SPATIAL_DAMP)
    }

    /// The bouncy variant — lower damping, visible overshoot (M3E's
    /// expressive "bouncy" springs).
    pub(super) fn bouncy(initial: f32, now_ms: f64) -> Self {
        Self::new(initial, now_ms, SPATIAL_STIFF, BOUNCY_DAMP)
    }

    /// Whether the value is still travelling to its target.
    pub(super) fn is_settled(&self) -> bool {
        !self.unsettled
    }

    pub(super) fn set_target(&mut self, target: f32, now_ms: f64) {
        if REDUCE_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
            // Reduced motion: no travel at all — the spring rests on the
            // target from this moment, so whatever follows it mounts or
            // unmounts at once.
            self.from = target;
            self.to = target;
            self.vel0 = 0.0;
            self.start_ms = now_ms;
            self.value = target;
            self.velocity = 0.0;
            self.unsettled = false;
            return;
        }
        if (self.to - target).abs() > 0.0005 {
            self.from = self.value;
            self.vel0 = self.velocity;
            self.to = target;
            self.start_ms = now_ms;
            self.unsettled = true;
        }
    }

    /// Send the spring to `target` the way a popup goes home: with a start
    /// toward it, so the first frame already moves. A spring leaving rest
    /// barely moves for its first frames — 4 % after one frame, 30 % after
    /// 50 ms — which read as a close that waited before it sucked in. The
    /// start is half the speed the spring would have had halfway, in the
    /// direction of the target; the overshoot past it stays a bounce (a
    /// touch past 1.0's −7 %, not a lurch). Reduced motion rests at once as
    /// everywhere.
    pub(super) fn depart(&mut self, target: f32, now_ms: f64) {
        self.set_target(target, now_ms);
        if !self.unsettled {
            return;
        }
        let away = self.from - self.to;
        self.vel0 -= away.signum() * DEPART_PUSH * self.stiffness.sqrt() * away.abs();
    }

    pub(super) fn sample(&mut self, now_ms: f64) -> f32 {
        if !self.unsettled {
            return self.value;
        }
        let t = (((now_ms - self.start_ms) / 1000.0).max(0.0)) as f32;
        if t <= 0.0 {
            return self.value;
        }
        let x0 = self.from - self.to;
        let v0 = self.vel0;
        let w0 = self.stiffness.sqrt();
        let z = self.damping;

        let (x, v) = if z < 0.999 {
            let wd = w0 * (1.0 - z * z).sqrt();
            let decay = (-z * w0 * t).exp();
            let a = x0;
            let b = (v0 + z * w0 * x0) / wd;
            let (sin, cos) = (wd * t).sin_cos();
            let x = decay * (a * cos + b * sin);
            let v = decay * ((b * wd - z * w0 * a) * cos - (a * wd + z * w0 * b) * sin);
            (x, v)
        } else {
            let decay = (-w0 * t).exp();
            let b = v0 + w0 * x0;
            ((x0 + b * t) * decay, (v0 - w0 * b * t) * decay)
        };

        self.value = self.to + x;
        self.velocity = v;
        if x.abs() < 0.0008 && v.abs() < 0.008 {
            self.value = self.to;
            self.velocity = 0.0;
            self.unsettled = false;
        }
        self.value
    }
}

// ─── View ───────────────────────────────────────────────────────────────────

/// The Discover category tabs. "Servers" is gone: neither Modrinth nor
/// CurseForge publishes a servers project class, so the tab could only
/// ever show a placeholder.
const DISCOVER_TABS: [(&str, &str); 5] = [
    ("Modpacks", "inventory_2"),
    ("Mods", "extension"),
    ("Resource Packs", "palette"),
    ("Data Packs", "storage"),
    ("Shaders", "auto_awesome"),
];

/// One toast in the top-left notification stack.
///
/// Video 7: "the instance created it still create as a card instead of
/// noti which on top everything and appear can be slide or fade away" —
/// notifications are OVERLAYS pinned to the window's top-left corner,
/// stacked downward, on top of every page and dialog; each slides in on
/// the bouncy spring, auto-fades after ~6s (successes), and can be
/// swiped left to dismiss.
#[derive(Clone, Debug)]
pub(super) struct Noti {
    /// Unique id (auto-dismiss and swipe target it).
    pub id: u64,
    pub msg: String,
    /// true = error styling and it stays until dismissed manually.
    pub is_error: bool,
    /// View-clock ms when it appeared (entrance + swipe fade math).
    pub born_ms: f64,
}

/// An in-progress swipe on one notification.
#[derive(Clone, Copy, Debug)]
pub(super) struct NotiDrag {
    /// The noti being swiped.
    pub id: u64,
    /// Where the press began (window x).
    pub press_x: f32,
    /// Current horizontal offset (<= 0 while swiping left).
    pub dx: f32,
}

/// The page a catalog row opens.
#[derive(Clone)]
pub(super) enum RowTarget {
    Catalog(Rc<CatalogItem>),
    /// A project id of Horizon's index.
    Horizon(String),
}

impl RowTarget {
    /// The project's id in its index: what the card's Install button
    /// records its rect under (see `catalog_install_bounds`).
    fn id(&self) -> &str {
        match self {
            Self::Catalog(item) => &item.id,
            Self::Horizon(id) => id,
        }
    }
}

/// Precomputed display model for one catalog card row (perf/2): everything
/// `catalog_card` needs is built once when the list is (re)filtered, so
/// the render path does no RFC-3339 parsing, no `format!` label building and
/// no repeated String clones per frame. The resolved icon cache path is
/// precomputed too, so a visible row never touches the icon machinery.
pub(super) struct CatalogRowVm {
    pub target: RowTarget,
    pub kind: CatalogKind,
    pub source_label: &'static str,
    pub title: String,
    pub author_label: String,
    pub description: String,
    pub updated_label: String,
    pub downloads_label: String,
    pub follows_label: String,
    pub loader_label: &'static str,
    pub tags: Vec<String>,
    /// Icon cache path resolved when the row model was built; icons that
    /// were still downloading arrive as `None` and re-dirty the list.
    pub icon_path: Option<PathBuf>,
    /// The card's palette seed, extracted from the logo itself (picture
    /// 4): the dominant color of the cached icon file, falling back to the
    /// API accent when the icon is missing or undecodable. `None` before
    /// the icon lands — the row re-dirties when it does.
    pub accent: Option<u32>,
}

impl CatalogRowVm {
    fn new(item: Rc<CatalogItem>, icon_path: Option<PathBuf>) -> Self {
        let loader_label = item.primary_loader();
        // Tags: categories only, never the loader repeated as a chip — a
        // "fabric" category next to the "Fabric" loader chip is noise
        // (picture 4). Max 3 keeps one line on every width.
        let tags: Vec<String> = item
            .categories
            .iter()
            .filter(|cat| !cat.eq_ignore_ascii_case(loader_label))
            .take(3)
            .cloned()
            .collect();
        // Picture 4: every card takes its palette from ITS OWN logo. The
        // cached icon is decoded at thumbnail scale and its dominant
        // color becomes the seed; the API accent only covers a missing or
        // undecodable icon file.
        let accent = icon_path
            .as_deref()
            .and_then(crate::launcher::java::catalog::dominant_icon_color)
            .or(item.accent);
        Self {
            author_label: format!("by {}", item.author),
            updated_label: relative_time(&item.updated_at),
            downloads_label: format_count(item.downloads),
            follows_label: format_count(item.follows),
            loader_label,
            tags,
            title: item.title.clone(),
            description: item.description.clone(),
            icon_path,
            accent,
            kind: item.kind,
            source_label: item.source.label(),
            target: RowTarget::Catalog(item),
        }
    }
}

/// Live catalog search state for the Discover search box. While a query is
/// present, the list shows live Modrinth/CurseForge results instead of
/// filtering only the cached top-downloaded JSON.
struct LiveSearchState {
    /// Source/kind/query the current `items` (or in-flight request) belong
    /// to. `None` before the first live search and after a cancel/retry.
    key: Option<(CatalogSource, CatalogKind, String)>,
    items: Vec<CatalogItem>,
    total: usize,
    loading: bool,
    error: Option<String>,
    /// Bumped for every new search so stale responses are dropped.
    generation: u64,
}

impl LiveSearchState {
    fn new() -> Self {
        Self {
            key: None,
            items: Vec::new(),
            total: 0,
            loading: false,
            error: None,
            generation: 0,
        }
    }

    fn reset(&mut self) {
        self.key = None;
        self.items.clear();
        self.total = 0;
        self.loading = false;
        self.error = None;
        self.generation = self.generation.wrapping_add(1);
    }
}

/// Discover sort options — Modrinth's own sort list (the site's "Sort by"
/// dropdown), so the launcher's picker matches what the catalog site
/// offers. Indices are `discover_sort` values.
const SORT_LABELS: [&str; 5] = [
    "Relevance",
    "Downloads",
    "Follows",
    "Recently created",
    "Recently updated",
];
/// `discover_sort` for "Downloads" — the default selection.
const DEFAULT_SORT_IDX: usize = 1;
/// `discover_view` row count per page; 0 means unlimited (see VIEW_OPTIONS).
const DEFAULT_VIEW_COUNT: usize = 30;

/// What the launcher's center pane shows: the tab, and whether its
/// instance or its server is open. A change from the last frame is a
/// navigation, and rides the pane's entrance (`nav_transition`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct NavShown {
    tab: usize,
    instance: bool,
    server: bool,
}

pub struct JavaClientView {
    parent: RootNav,
    start_time: Instant,

    selected_nav: usize,
    /// Whether the center pane plays its entrance (`nav_transition`) the
    /// next time it is built. Set by a navigation (`NavShown` changed),
    /// cleared when the launcher mounts again after a page had it
    /// unmounted: the pane under a page on its way out is simply there
    /// instead of fading in a second time.
    nav_enter: bool,
    /// What the center pane showed when it was last built, or `None` while
    /// a page keeps the launcher unmounted.
    nav_shown: Option<NavShown>,
    /// Which dropdown/menu popup is currently open (by popup element id).
    open_menu: Option<&'static str>,

    // Discover catalog state.
    discover_source: CatalogSource,
    discover_tab: usize,
    discover_sort: usize,
    discover_view: usize,
    discover_search: Option<Entity<InputState>>,
    discover_query: String,
    /// The query the discover list was last filtered with (perf/1: updated by
    /// the search debounce, not on every keystroke).
    discover_filtered_query: String,
    /// Generation counter for the discover search debounce task.
    discover_search_debounce: usize,
    discover_rows: Vec<Rc<CatalogRowVm>>,
    discover_total: usize,
    discover_items_dirty: bool,
    live_search: LiveSearchState,
    icon_cache: HashMap<String, PathBuf>,
    pending_icons: HashSet<String>,
    failed_icons: HashSet<String>,
    icon_queue: Arc<(Mutex<VecDeque<String>>, Condvar)>,
    /// Set on drop so the icon worker threads exit instead of blocking on
    /// the queue condvar forever (SUPER CHECK: thread leak).
    icon_shutdown: Arc<std::sync::atomic::AtomicBool>,
    catalog: CatalogCache,
    fetch_started: bool,
    loading_minecraft: bool,
    loading_mr_mods: bool,
    loading_mr_modpacks: bool,
    loading_cf_mods: bool,
    loading_cf_modpacks: bool,
    loading_ftb_modpacks: bool,
    loading_atl_modpacks: bool,
    loading_technic_modpacks: bool,
    /// Whether the one-off load of FTB's index from disk was started on
    /// this Discover visit (see `ensure_ftb_index_in_memory`).
    ftb_index_load_attempted: bool,
    loading_mr_shaders: bool,
    loading_cf_shaders: bool,
    loading_mr_resource_packs: bool,
    loading_cf_resource_packs: bool,
    loading_mr_datapacks: bool,
    loading_cf_datapacks: bool,
    loading_loaders: bool,
    fetch_errors: Vec<String>,
    /// The top-left notification stack (see [`Noti`]).
    notices: Vec<Noti>,
    /// Id for the next pushed notification.
    noti_next_id: u64,
    /// An in-progress swipe-to-hide on a notification.
    noti_drag: Option<NotiDrag>,

    // QoL: Java instances shown on the Home page (newest first), plus the
    // background JDK probe.
    instances: Vec<InstanceConfig>,
    /// Every instance tile (grouped or not) scanned from `java/instances/`.
    instance_tiles: Vec<preparing::InstanceTile>,
    /// The open instance details view (a plain tile/Home-card click opens
    /// it; plan §6–§8). `None` = the plain Instances tab.
    open_instance: Option<details::OpenInstance>,
    /// The Server tab's hosted servers (launcher-core `server::host`).
    server_hosts: Vec<launcher_core::server::ServerHost>,
    /// The create-server wizard (`None` = closed).
    server_wizard: Option<servers::ServerWizard>,
    /// A host creation in flight — the progress sheet's state.
    server_creating: Option<servers::Creating>,
    /// The open server's hosting menu (`None` = the server list).
    open_server: Option<String>,
    /// The create-server wizard's text inputs (cleared when it closes).
    server_inputs: servers::ServerInputs,
    /// The hosting menu's active tab (0 Overview · 1 Console · 2 Files · 3 Settings).
    server_host_tab: u8,
    /// The running server process + its tailed output.
    server_proc: Option<server_process::ServerProc>,
    /// A server start in flight.
    server_starting: bool,
    /// Counts wizard openings, so a late version list never lands in the
    /// next one.
    server_wizard_run: u64,
    server_console_scroll: ScrollHandle,
    /// How many console lines the last drawn frame had.
    server_console_seen: usize,
    /// The server console follows its newest output while the view sits at
    /// the bottom; scrolling up stops it, scrolling back down resumes it.
    server_console_follow: bool,
    /// The Files tab's snapshot of the open host's folder.
    server_files: Vec<servers::HostFile>,
    instance_entries: Vec<instances::InstanceEntry>,
    /// The Instances tab's persisted layout (group order + collapse).
    instances_layout: crate::launcher::java::layout::InstanceLayout,
    /// Context-menu state.
    open_tile_menu_slug: Option<String>,
    open_group_menu_id: Option<String>,
    /// Where the right-click landed (menus anchor at the pointer).
    tile_menu_anchor: Option<(f32, f32)>,
    group_menu_anchor: Option<(f32, f32)>,
    /// Create-group dialog.
    create_group_input: Option<Entity<InputState>>,
    create_group_open: bool,
    /// Edit Group List dialog (banner reorder).
    group_editor_open: bool,
    /// A move blocked by an existing instance with the same name in the
    /// destination — the "Instance exists" dialog resolves it.
    dup_move: Option<preparing::DupMove>,
    /// The rename popup's editable name — the user can type any name for
    /// the moved copy instead of only accepting the suggested suffix.
    dup_move_input: Option<Entity<InputState>>,
    /// The "Instance exists" dialog was sent away (Cancel, the scrim) and is
    /// fading out: still mounted, taking no press, until its travel settles.
    dup_move_closing: bool,
    banner_hold: Option<preparing::BannerHold>,
    banner_drag: Option<preparing::BannerDrag>,
    /// The ghost spring pair: the drag ghost card chases the pointer on
    /// these (Finder-style "it's on the mouse" pickup), then dives into
    /// the drop target on release.
    ghost_x: M3Motion,
    ghost_y: M3Motion,
    /// The landing animation after a tile drop (ghost jumps off the mouse
    /// and dives into the destination section).
    tile_drop_anim: Option<preparing::TileDropAnim>,
    /// The tile that just moved across groups — it pops in on the bouncy
    /// spring; cleared ~500ms after the move.
    recently_moved: Option<(String, f64)>,
    /// The group banner that just reordered in the priority editor.
    recent_group_move: Option<(String, f64)>,
    /// Recorded banner bounds during render (for hit-testing the drag).
    /// Filled by the paint-time canvases of the Edit Group List banners.
    banner_bounds: Arc<Mutex<Vec<(String, Pixels, Pixels)>>>,
    /// Recorded group-section bounds (paint-time canvases of the tab).
    group_section_bounds: Arc<Mutex<Vec<(String, Point<Pixels>, Size<Pixels>)>>>,
    /// Each group folder's reveal on the spatial spring (1 = open, 0 =
    /// collapsed): the Instances tab opens and closes a folder on this
    /// instead of adding and removing its tiles in one frame.
    group_reveals: std::collections::HashMap<String, M3Motion>,
    /// The natural height of each group's tiles row, measured at paint —
    /// what the reveal scales while a folder opens or closes.
    group_row_heights: Arc<Mutex<std::collections::HashMap<String, f32>>>,
    /// The in-flight tile drag.
    tile_drag: Option<preparing::TileDrag>,
    /// The Java picker's polled install progress (done, total bytes).
    java_picker_progress: Option<(
        Arc<std::sync::atomic::AtomicU64>,
        Arc<std::sync::atomic::AtomicU64>,
    )>,
    java_runtime: JavaRuntimeState,
    jdk_warning_dismissed: bool,
    focus_handle: FocusHandle,

    // Content entrance stagger.
    content_anim_start_ms: f64,

    dialogs: JavaDialogs,
    // The launch pipeline's UI state: the "Launching Minecraft" popup,
    // the running games (keyed by rel, each with its live console) and
    // the visual <instancename>.json editor.
    launches: Launches,
    live_games: engine::PerEngine<HashMap<String, LiveGame>>,
    rust_job: Option<rust_job::RustJob>,
    /// Scroll position and last-seen line count of the Build Status log.
    rust_build_scroll: ScrollHandle,
    rust_build_seen: u64,
    /// The Build Status panel's activity journal: where it is scrolled, and
    /// how many entries the last frame showed (to follow new ones).
    rust_activity_scroll: ScrollHandle,
    rust_activity_seen: usize,
    /// The fullscreen build log's scroll: where it is, and how many lines
    /// the last frame showed (to follow new ones).
    rust_log_full_scroll: ScrollHandle,
    rust_log_full_seen: u64,
    /// The Status Menu's resting rectangle, recorded wherever it is laid
    /// out: the window that carries it into the top bar's pill, and out of
    /// it again, travels between the pill and this.
    job_dialog_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    /// The top-bar pill's bounds, recorded at paint: the menu's window lands
    /// exactly here.
    job_pill_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    /// The Status Menu's Show build / Hide build action, recorded at paint:
    /// the Build Status panel grows out of this rectangle and shrinks back
    /// into it.
    job_build_button_bounds: RestingBounds,
    /// The button the fullscreen build log grows out of and shrinks back
    /// into, recorded at paint: the panel's Fullscreen, or the failed
    /// menu's Show log — whichever was painted last.
    job_log_button_bounds: RestingBounds,
    /// The Discover cards' Install buttons' rects, recorded at paint under
    /// the row's id: a project's popup grows out of the button that opened
    /// it, and shrinks back into it.
    catalog_install_bounds: KeyedRestingBounds,
    /// What the last frame showed of the console on screen: the line
    /// count it drew. The slow clock compares the console's count against
    /// it and wakes the client for a frame when a line arrived.
    console_seen: Option<u64>,
    profile_editor: ProfileEditor,
    // The Discover mod page (a mod's project content + install flow).
    mod_page: ModPage,
    rust_content: RustContent,
    // The "Mod updates" dialog (the details Mods tab's check).
    update_check: UpdateCheck,
    // The modpack import job + the Export Instance popup.
    modpack_job: ModpackJob,
    export_dialog: ExportDialog,
    /// The menus that grow out of their triggers (see `suck_menu`), one per
    /// site and made the first time the site is drawn or pressed.
    suck_menus: HashMap<&'static str, suck_menu::SuckMenu>,
    /// When the console's Copy button last fired — the button wears
    /// "Copied" for ~1.6s after (its click receipt; no toast host here).
    console_copied_ms: Option<f64>,
    /// The Console tab's fullscreen layer is open (the fullscreen button
    /// on the console header toggles it; it covers the whole client).
    console_fullscreen: bool,
    gallery: Entity<gallery::Gallery>,
    skin_state: SkinState,
    // The fullscreen Settings page (three groups; see `settings`).
    settings: SettingsState,
    // The update popup — the whole update menu (see `update_popup`).
    update_popup: update_popup::UpdatePopup,
    engine: Engine,
    /// Expressive slide/fade for switching sections from the Settings menu.
    /// Sampled only while the page is open and the spring is unsettled.
    settings_section_t: M3Motion,
    settings_section_dir: f32,
    // M3E rotating shape background, animated on the Home tab…
    home_bg: home_bg::HomeBackground,
    // …and the same field for the Instances tab (the "Main menu background
    // animation" now lives on the Instance menu too, with its own seed so
    // the two pages never look like copies).
    instances_bg: home_bg::HomeBackground,
    entrance_hero: M3Motion,
    entrance_footer: M3Motion,
}

/// One Discover catalog card: a strict grid so every row in the virtualized
/// list aligns pixel-identically (picture 1's placement pass). Three pinned
/// regions — 64px icon, a middle column whose title baseline and meta line
/// sit at fixed distances from the card's top and bottom, and a 140px action
/// column whose Install button can never shift between cards (the source
/// label is truncated to a single line, so the group height is constant).
fn catalog_card(
    row: &CatalogRowVm,
    index: usize,
    view: WeakEntity<JavaClientView>,
    install_bounds: &KeyedRestingBounds,
) -> AnyElement {
    let target = row.target.clone();
    // Picture 4: the card wears a palette generated from its own logo —
    // the dominant icon color tints the surface (a translucent wash over
    // the theme surface, so dark and light themes both stay readable) and
    // backs the icon square, while tags/buttons keep their theme roles
    // for guaranteed contrast. Cards stop being one long grey block.
    let accent = row.accent;
    let accent_bg = accent
        .map(|c| rgba((c << 8) | 0x55))
        .unwrap_or_else(|| color(ColorRole::SURFACE_CONTAINER_HIGHEST));
    let card_tint = accent.map(|c| rgba((c << 8) | 0x12));

    let icon = if let Some(path) = row.icon_path.clone() {
        img(path)
            .size(sx(64.0))
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .justify_center()
            .child(role_icon(
                match row.kind {
                    CatalogKind::Modpack => "inventory_2",
                    CatalogKind::Shader => "auto_awesome",
                    CatalogKind::ResourcePack => "palette",
                    CatalogKind::Mod => "extension",
                    CatalogKind::DataPack => "storage",
                },
                28.0,
                ColorRole::ON_SURFACE_VARIANT,
            ))
            .into_any_element()
    };

    let icon_box = div()
        .size(sx(64.0))
        .rounded(sx(16.0))
        .bg(accent_bg)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(icon);

    // Title line: fixed height + capped author so long names can never push
    // content past the column (they truncate to one line instead).
    let title_row = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(rem(8.0))
        .min_w_0()
        .h(sx(24.0))
        .overflow_hidden()
        .child(
            m3_type(div(), TypeRole::TitleMedium)
                .text_color(color(ColorRole::ON_SURFACE))
                .min_w_0()
                .flex_grow(1.0)
                .truncate()
                .child(row.title.clone()),
        )
        .child(
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .flex_shrink_0()
                .max_w(sx(140.0))
                .truncate()
                .child(row.author_label.clone()),
        );

    // Right column: the action plus a quiet "where from" label — like the
    // amount column in a payments list, always the same width and right
    // edge so every card aligns. The label is truncated to ONE line so the
    // group height never changes between rows (the picture-1 bug: wrapped
    // labels shifted the Install button off the shared axis).
    let right_col = div()
        .flex()
        .flex_col()
        .items_end()
        .justify_center()
        .gap(sx(10.0))
        // Fixed width so Install buttons and the source label align across
        // all cards regardless of text width.
        .w(sx(140.0))
        .flex_shrink_0()
        .child(
            // The button in a wrapper of its own size, so the canvas in it
            // records the button's rect — not the column's.
            div()
                .relative()
                .child(
                    // perf/2: short stable element ids instead of long
                    // format! strings including source/kind/id per frame.
                    material_button(format!("java-install-{index}"), ButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .icon(button_icon("add"))
                        .child("Install")
                        .on_click(move |_, _, cx| {
                            let target = target.clone();
                            let _ = view.update(cx, |this, cx| {
                                // EVERY kind opens the content page (project
                                // details + version pickers from the
                                // provider). Modpacks used to install
                                // instantly; they now pick a version here and
                                // choose the destination group in the next
                                // step, exactly like mods pick an instance.
                                match target {
                                    RowTarget::Catalog(item) => this.open_mod_page(item, cx),
                                    RowTarget::Horizon(id) => this.open_rust_page(id, cx),
                                }
                            });
                        }),
                )
                // The button's rect, as the popup that opens from it travels.
                .child(keyed_bounds_recorder(
                    Arc::clone(install_bounds),
                    row.target.id().to_string(),
                )),
        )
        .child(
            m3_type(div(), TypeRole::LabelSmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .max_w(sx(140.0))
                .truncate()
                .child(format!("{} · {}", row.source_label, row.kind.label())),
        );

    // Meta row: tags on the left, the numbers on the right — one aligned
    // line instead of two stacked chip rows (the picture-4 clutter).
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
    let meta_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(rem(8.0))
        .min_w_0()
        // Tags: up to 3 categories + loader, all precomputed and deduped in
        // the row VM; single fixed-height line, overflow hidden.
        .child(
            div()
                .flex()
                .flex_row()
                .gap(sx(6.0))
                .overflow_hidden()
                .min_w_0()
                .flex_grow(1.0)
                .children(row.tags.iter().map(|cat| {
                    div()
                        .px(sx(8.0))
                        .py(sx(2.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .child(
                            m3_type(div(), TypeRole::LabelSmall)
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                .child(cat.clone()),
                        )
                }))
                .child(
                    div()
                        .px(sx(8.0))
                        .py(sx(2.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(color(ColorRole::TERTIARY_CONTAINER))
                        .child(
                            m3_type(div(), TypeRole::LabelSmall)
                                .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
                                .child(row.loader_label),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(10.0))
                .flex_shrink_0()
                .child(stat("download", &row.downloads_label))
                .child(stat("favorite", &row.follows_label))
                .child(stat("schedule", &row.updated_label)),
        );

    MaterialCard::new(format!("java-discover-item-{index}"), CardVariant::Filled)
        // The M3 lists-spec row container: 16dp radius, its own rounded
        // rectangle per row (tokens::R_LIST).
        .rounded(radius(R_LIST))
        .w_full()
        .h(sx(150.0))
        .accessibility_label(row.title.clone())
        // The logo palette: a translucent accent wash sits between the
        // card surface and the content (first child paints lowest).
        .when_some(card_tint, |card, tint| {
            card.child(div().absolute().inset_0().rounded(radius(R_LIST)).bg(tint))
        })
        .child(
            div()
                .relative()
                .size_full()
                // The lists spec's baseline leading padding: 16dp.
                .p(sp(SP_4))
                .flex()
                .flex_row()
                .items_center()
                .gap(sp(SP_4))
                .child(icon_box)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap(sx(5.0))
                        // Strict vertical grid: title at a fixed 24px line,
                        // description on a fixed 2-line block, then a flex
                        // spacer so the meta line is pinned to the exact
                        // bottom of the column in EVERY card — the baselines
                        // can no longer drift between rows (picture 1).
                        .child(title_row)
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .line_clamp(2)
                                .h(sx(40.0))
                                .child(row.description.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .h(sx(24.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .overflow_hidden()
                                .child(meta_row),
                        ),
                )
                .child(right_col),
        )
        .into_any_element()
}

/// How often the client looks at work that runs without frames: a job in
/// the top bar's pill, a game running behind another tab, the console on
/// screen. Fast enough for a console to stream and for a game's exit to
/// be noticed at once; slow enough to cost nothing between changes.
const SLOW_TICK: Duration = Duration::from_millis(120);

impl JavaClientView {
    pub fn new(parent: RootNav, cx: &mut Context<Self>) -> Self {
        let now = 0.0;
        // Settings first: the landing page, the version-picker defaults and
        // the startup catalog fetch all read the persisted preferences.
        let stored = crate::launcher::data::load_settings().unwrap_or_default();
        let landing_nav = if stored.behavior.default_page == "discover" {
            2
        } else {
            0
        };
        let catalog = catalog::load_cached();
        let mut dialogs = JavaDialogs::new(now);
        if let Some(version) = catalog.versions.iter().find(|v| v.kind == "release") {
            dialogs.game_version = version.id.clone();
        }
        // Advanced: open the version picker with Snapshots visible when the
        // preference says so.
        if stored.advanced.show_snapshots_default {
            dialogs.version_show_snapshot = true;
            dialogs.version_choices_dirty = true;
        }

        let icon_queue: Arc<(Mutex<VecDeque<String>>, Condvar)> =
            Arc::new((Mutex::new(VecDeque::<String>::new()), Condvar::new()));
        let icon_shutdown: Arc<std::sync::atomic::AtomicBool> = Default::default();
        let (icon_res_tx, icon_res_rx) = mpsc::channel::<(String, Result<PathBuf, String>)>();
        let icon_res_rx = Arc::new(Mutex::new(icon_res_rx));
        for _ in 0..3 {
            let q = icon_queue.clone();
            let tx = icon_res_tx.clone();
            let shutdown = icon_shutdown.clone();
            std::thread::spawn(move || loop {
                let url = {
                    let (lock, cvar) = &*q;
                    let mut guard = lock.lock().unwrap();
                    while guard.is_empty() {
                        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        // Wait, but wake periodically to re-check the flag.
                        let (g, _timeout) = cvar
                            .wait_timeout(guard, std::time::Duration::from_millis(500))
                            .unwrap();
                        guard = g;
                    }
                    if shutdown.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    guard.pop_front().unwrap()
                };
                let res = catalog::download_icon_blocking(&url);
                let _ = tx.send((url, res));
            });
        }

        // The slow clock: work that runs without frames — a job in the top
        // bar's pill, a game behind another tab — is looked at on it, and a
        // change wakes the client for one frame (see `slow_tick`).
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(SLOW_TICK).await;
            if this.upgrade().is_none() {
                break;
            }
            let _ = this.update(cx, |this, cx| this.slow_tick(cx));
        })
        .detach();

        cx.spawn(async move |this, cx| loop {
            if this.upgrade().is_none() {
                break;
            }
            let batch: Vec<(String, Result<PathBuf, String>)> = {
                let rx = icon_res_rx.lock().unwrap();
                let mut v = Vec::new();
                while let Ok(item) = rx.try_recv() {
                    v.push(item);
                }
                v
            };
            if !batch.is_empty() {
                let _ = this.update(cx, |view, cx| {
                    let mut any = false;
                    for (url, res) in batch {
                        view.pending_icons.remove(&url);
                        match res {
                            Ok(path) => {
                                view.icon_cache.insert(url, path);
                                any = true;
                            }
                            Err(err) => {
                                tracing::warn!("Icon download failed for {url}: {err}");
                                view.failed_icons.insert(url);
                            }
                        }
                    }
                    if any {
                        // Icon arrived: the row models cache resolved icon
                        // paths, so rebuild them on the next render.
                        view.discover_items_dirty = true;
                        view.dialogs.search_results_dirty = true;
                        cx.notify();
                    }
                });
            }
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
        })
        .detach();

        let mut view = Self {
            parent,
            start_time: Instant::now(),
            // Behavior: the persisted landing page (Home by default).
            selected_nav: landing_nav,
            // The landing pane plays its entrance on the view's first frame,
            // as a navigation to it would.
            nav_enter: true,
            nav_shown: Some(NavShown {
                tab: landing_nav,
                instance: false,
                server: false,
            }),
            open_menu: None,
            discover_source: CatalogSource::Modrinth,
            discover_tab: 0,
            // Sort defaults to "Downloads" (index 1 in SORT_LABELS);
            // View defaults to 30 rows per page.
            discover_sort: DEFAULT_SORT_IDX,
            discover_view: DEFAULT_VIEW_COUNT,
            discover_search: None,
            discover_query: String::new(),
            discover_filtered_query: String::new(),
            discover_search_debounce: 0,
            discover_rows: Vec::new(),
            discover_total: 0,
            discover_items_dirty: true,
            live_search: LiveSearchState::new(),
            icon_cache: HashMap::new(),
            pending_icons: HashSet::new(),
            failed_icons: HashSet::new(),
            icon_queue,
            icon_shutdown,
            catalog,
            fetch_started: false,
            loading_minecraft: false,
            loading_mr_mods: false,
            loading_mr_modpacks: false,
            loading_cf_mods: false,
            loading_cf_modpacks: false,
            loading_ftb_modpacks: false,
            loading_atl_modpacks: false,
            loading_technic_modpacks: false,
            ftb_index_load_attempted: false,
            loading_mr_shaders: false,
            loading_cf_shaders: false,
            loading_mr_resource_packs: false,
            loading_cf_resource_packs: false,
            loading_mr_datapacks: false,
            loading_cf_datapacks: false,
            loading_loaders: false,
            fetch_errors: Vec::new(),
            notices: Vec::new(),
            noti_next_id: 1,
            noti_drag: None,
            instances: Vec::new(),
            instance_tiles: Vec::new(),
            open_instance: None,
            server_hosts: Vec::new(),
            server_wizard: None,
            server_creating: None,
            open_server: None,
            server_inputs: Default::default(),
            server_host_tab: 0,
            server_proc: None,
            server_starting: false,
            server_wizard_run: 0,
            server_console_scroll: ScrollHandle::new(),
            server_console_seen: 0,
            server_console_follow: true,
            server_files: Vec::new(),
            instance_entries: Vec::new(),
            instances_layout: Default::default(),
            open_tile_menu_slug: None,
            open_group_menu_id: None,
            tile_menu_anchor: None,
            group_menu_anchor: None,
            create_group_input: None,
            create_group_open: false,
            group_editor_open: false,
            dup_move: None,
            dup_move_input: None,
            dup_move_closing: false,
            banner_hold: None,
            banner_drag: None,
            ghost_x: M3Motion::spatial(0.0, 0.0),
            ghost_y: M3Motion::spatial(0.0, 0.0),
            tile_drop_anim: None,
            recently_moved: None,
            recent_group_move: None,
            banner_bounds: Arc::new(Mutex::new(Vec::new())),
            group_section_bounds: Arc::new(Mutex::new(Vec::new())),
            group_reveals: std::collections::HashMap::new(),
            group_row_heights: Arc::new(Mutex::new(std::collections::HashMap::new())),
            tile_drag: None,
            java_picker_progress: None,
            java_runtime: JavaRuntimeState::Unknown,
            jdk_warning_dismissed: false,
            focus_handle: cx.focus_handle(),
            content_anim_start_ms: now,
            dialogs,
            launches: Launches::default(),
            live_games: engine::PerEngine::shown(engine::from_settings(stored.engine.as_deref())),
            rust_job: None,
            rust_build_scroll: ScrollHandle::new(),
            rust_activity_scroll: ScrollHandle::new(),
            rust_activity_seen: 0,
            rust_build_seen: 0,
            rust_log_full_scroll: ScrollHandle::new(),
            rust_log_full_seen: 0,
            profile_editor: ProfileEditor::new(),
            mod_page: ModPage::new(),
            rust_content: RustContent::new(),
            update_check: UpdateCheck::new(),
            modpack_job: ModpackJob::new(),
            export_dialog: ExportDialog::new(),
            suck_menus: HashMap::new(),
            console_copied_ms: None,
            console_fullscreen: false,
            gallery: Self::new_gallery(engine::from_settings(stored.engine.as_deref()), cx),
            skin_state: SkinState::new(now),
            engine: engine::from_settings(stored.engine.as_deref()),
            settings: SettingsState::new(stored),
            update_popup: update_popup::UpdatePopup::default(),
            settings_section_t: M3Motion::spatial(1.0, now),
            settings_section_dir: 1.0,
            home_bg: home_bg::HomeBackground::new(0x2A10_F3C1 & 0xFFFF, now),
            instances_bg: home_bg::HomeBackground::new(0x5EED_BEEF & 0xFFFF, now),
            job_dialog_bounds: Arc::default(),
            job_pill_bounds: Arc::default(),
            job_build_button_bounds: Arc::default(),
            job_log_button_bounds: Arc::default(),
            catalog_install_bounds: Arc::default(),
            console_seen: None,
            // The Home hero + footer land bouncy (M3E expressive damping
            // 0.65): a visible overshoot, not just a settle.
            entrance_hero: M3Motion::bouncy(0.0, now),
            entrance_footer: M3Motion::bouncy(0.0, now),
        };
        view.refresh_instances();

        // QoL: probe for a JDK/JRE on the background executor; Home shows a
        // dismissible warning card while none is found (README: JDK 17/21).
        // Managed runtimes installed from Settings ▸ Java count as found.
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::java::javamanager::detect_any_java()
                        .map(|(path, _major, _banner)| path)
                        .or_else(crate::launcher::deps::find_java_runtime)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.java_runtime = match found {
                    Some(path) => {
                        let path = path.to_string_lossy().to_string();
                        tracing::info!("Java runtime found: {path}");
                        JavaRuntimeState::Found
                    }
                    None => {
                        tracing::warn!("No Java runtime found (managed runtimes, JAVA_HOME/PATH)");
                        JavaRuntimeState::Missing
                    }
                };
                cx.notify();
            });
        })
        .detach();

        cx.on_app_quit(|this, cx| this.end_rust_job_on_quit(cx)).detach();

        // Startup fetch gating: work-offline starts from the disk cache and
        // auto-update-off keeps Discover on cached data until an explicit
        // "Fetch again" (Troubleshooting / the Discover empty state).
        if view.settings.data.advanced.work_offline {
            view.fetch_started = true;
            tracing::info!("Work offline: starting from the cached catalog data");
        } else if !view.settings.data.auto_update {
            view.fetch_started = true;
            tracing::info!("Auto-update off: catalogs stay cached until a manual fetch");
        } else {
            view.start_fetch(cx);
        }
        // Pictures 7-8: the launcher's own auto-update check — one silent
        // release-page poll on startup (the updater's own switch, not the
        // catalog one): FolaAssets on Release, FolaAssets-BETA on Beta,
        // full releases only. The Settings ▸ Update menu shows the result.
        // The channel is the EFFECTIVE one — the build's own channel is
        // the floor (a Beta build checks Beta; its verid means nothing on
        // the Release line), the "Get Beta Release" switch opts a Release
        // build into Beta — the same rule `update_channel` (settings.rs)
        // runs everywhere else.
        if view.settings.data.updater.auto_check {
            let channel = if crate::version::is_beta()
                || view.settings.data.updater.beta_channel
            {
                crate::launcher::update::UpdateChannel::Beta
            } else {
                crate::launcher::update::UpdateChannel::Release
            };
            cx.spawn(async move |this, cx| {
                // reqwest futures need a live Tokio reactor at poll time;
                // GPUI's executors are smol-based. The blocking twin builds
                // its own runtime, so run it off the main thread.
                let index = cx
                    .background_executor()
                    .spawn(async move {
                        crate::launcher::update::fetch_index_blocking(channel)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Ok(index) = index {
                        let latest = index.latest();
                        let version = latest.map(|r| r.version.clone());
                        let verid = latest.map(|r| r.verid);
                        this.settings.update.latest = version.clone();
                        this.settings.update.latest_verid = verid;
                        this.settings.data.updater.known_latest = version.clone();
                        this.settings.data.updater.known_latest_verid = verid;
                        // The outdated check compares ids — the release
                        // tags' numbers (r1 / b1) vs the build's
                        // `verid()` — never the display strings. Only a
                        // SAME-channel check can say outdated (a Release
                        // build's ids mean nothing on the Beta line and
                        // vice versa — that is the switch's flow, not an
                        // update banner).
                        if crate::version::is_beta() == channel.is_beta()
                            && index.is_outdated(crate::version::verid())
                        {
                            if let Some(v) = &version {
                                this.set_notice(
                                    format!(
                                        "Update available: FolaMC {v}{} — see Settings ▸ Update",
                                        if channel.is_beta() { " (Beta)" } else { "" }
                                    ),
                                    false,
                                    cx,
                                );
                            }
                        }
                        let _ = crate::launcher::data::save_settings(&this.settings.data);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        // The client's landing page is now the visible screen.
        view.sync_discord_presence();
        view
    }

    /// The visible Java-client screen as a Discord Rich Presence activity.
    /// The Settings page wins over the tab underneath it while it is open.
    fn presence_activity(&self) -> crate::launcher::discord::Activity {
        use crate::launcher::discord::Activity;
        if self.settings.motion.open {
            return Activity::settings(settings::nav::title(self.engine, self.settings.section));
        }
        match self.selected_nav {
            0 => Activity::home(),
            1 => Activity::instances(),
            2 => {
                let tab = DISCOVER_TABS
                    .get(self.discover_tab)
                    .map(|(name, _)| *name)
                    .unwrap_or("Catalog");
                Activity::discover(tab, self.discover_source.label())
            }
            3 => Activity::skins(),
            4 => Activity::gallery(),
            _ => Activity::servers(),
        }
    }

    /// Publish the current screen to Discord Rich Presence. The worker drops
    /// it while the Settings ▸ Advanced features switch is off.
    pub fn sync_discord_presence(&self) {
        crate::launcher::discord::set_activity(self.presence_activity());
    }

    fn go_to_mode_select(&mut self, cx: &mut Context<Self>) {
        self.parent.open_mode_select(cx);
    }

    pub fn now_ms(&self) -> f64 {
        self.start_time.elapsed().as_secs_f64() * 1000.0
    }

    pub(super) fn note_content_changed(&mut self, now_ms: f64) {
        // perf/1: restarting the entrance stagger mid-flight re-animates the
        // whole page for another ~500 ms. If a stagger is still settling, let
        // it finish instead of extending the storm.
        if now_ms < self.content_anim_end() {
            return;
        }
        self.content_anim_start_ms = now_ms;
    }

    fn content_anim_end(&self) -> f64 {
        self.content_anim_start_ms + 160.0 + 34.0 * 10.0
    }

    fn content_anim_progress(&self, now_ms: f64, index: usize) -> (f32, f32) {
        let idx = index.min(33);
        let start = self.content_anim_start_ms + idx as f64 * 10.0;
        let duration = 160.0;
        let raw = if now_ms <= start {
            0.0
        } else {
            ((now_ms - start) / duration).clamp(0.0, 1.0) as f32
        };
        // Expressive ease-out-back.
        let c1 = 1.30158_f32;
        let c3 = c1 + 1.0;
        let eased = if raw <= 0.0 {
            0.0
        } else if raw >= 1.0 {
            1.0
        } else {
            let u = raw - 1.0;
            1.0 + c3 * u * u * u + c1 * u * u
        };
        (raw, eased)
    }

    pub(super) fn set_selected_nav(&mut self, nav: usize, cx: &mut Context<Self>) {
        if self.selected_nav != nav {
            self.selected_nav = nav;
            let now = self.now_ms();
            self.note_content_changed(now);
        }
        if nav == gallery::GALLERY_NAV {
            self.gallery.update(cx, |gallery, cx| gallery.tab_opened(cx));
        }
        // The Server tab reads its host list on entry — never per frame.
        if nav == 5 {
            self.reload_server_hosts(cx);
        }
        self.sync_discord_presence();
        cx.notify();
    }

    fn any_loading(&self) -> bool {
        self.loading_minecraft
            || self.loading_mr_mods
            || self.loading_mr_modpacks
            || self.loading_cf_mods
            || self.loading_cf_modpacks
            || self.loading_ftb_modpacks
            || self.loading_mr_shaders
            || self.loading_cf_shaders
            || self.loading_mr_resource_packs
            || self.loading_cf_resource_packs
            || self.loading_mr_datapacks
            || self.loading_cf_datapacks
            || self.loading_loaders
    }

    /// Push a notification onto the top-left overlay stack (video 7: the
    /// notice must be "on top everything and appear can be slide or fade
    /// away", not a card inside the page — the old inline banner was
    /// hidden from the very dialog that created it). Successes
    /// auto-dismiss after ~6s; errors stay until swiped or closed.
    /// The stack keeps the newest four.
    pub(super) fn set_notice(
        &mut self,
        msg: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let id = self.noti_next_id;
        self.noti_next_id = self.noti_next_id.wrapping_add(1).max(1);
        self.notices.push(Noti {
            id,
            msg: msg.into(),
            is_error,
            born_ms: self.now_ms(),
        });
        if self.notices.len() > 4 {
            let drop = self.notices.len() - 4;
            self.notices.drain(0..drop);
        }
        // A new swipe target surviving this push is dropped (the ids do
        // not collide anyway, but the drag must never outlive its card).
        self.noti_drag = None;
        if !is_error {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(6_000))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.notices.retain(|noti| noti.id != id);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The swipe moved: update the dragged card's offset (the root's
    /// mouse-move feeds this, exactly like the instance tile drag).
    pub(super) fn noti_drag_moved(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.noti_drag {
            drag.dx = (x - drag.press_x).min(0.0);
            cx.notify();
        }
    }

    /// The swipe ended: past −80px the notification is dismissed (it slid
    /// out), anything less springs back.
    pub(super) fn noti_drag_released(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.noti_drag.take() {
            if drag.dx <= -80.0 {
                self.notices.retain(|noti| noti.id != drag.id);
            }
            cx.notify();
        }
    }

    /// Re-scan the current engine's instances so the Home list reflects new,
    /// imported or installed instances. Cheap (a directory scan of small
    /// JSON files); called after create/import/install land.
    pub(super) fn refresh_instances(&mut self) {
        self.instance_entries = engine::load_entries(self.engine);
        self.instances = self.instance_entries.iter().map(|e| e.cfg.clone()).collect();
        self.instance_tiles = self
            .instances_base()
            .map(|base| preparing::scan_instance_tiles(&base))
            .unwrap_or_default();
        self.instances_layout = engine::load_layout(self.engine);
        // A finished prepare flow flips the open details view's status
        // chip; a moved/deleted instance re-resolves on the next render.
        if self.open_instance.is_some() {
            self.rescan_open_details();
        }
    }

    fn loading_for(&self, source: CatalogSource, kind: CatalogKind) -> bool {
        match (source, kind) {
            (CatalogSource::Modrinth, CatalogKind::Modpack) => self.loading_mr_modpacks,
            (CatalogSource::Modrinth, CatalogKind::Mod) => self.loading_mr_mods,
            (CatalogSource::CurseForge, CatalogKind::Modpack) => self.loading_cf_modpacks,
            (CatalogSource::CurseForge, CatalogKind::Mod) => self.loading_cf_mods,
            (CatalogSource::Modrinth, CatalogKind::Shader) => self.loading_mr_shaders,
            (CatalogSource::CurseForge, CatalogKind::Shader) => self.loading_cf_shaders,
            (CatalogSource::Modrinth, CatalogKind::ResourcePack) => {
                self.loading_mr_resource_packs
            }
            (CatalogSource::CurseForge, CatalogKind::ResourcePack) => {
                self.loading_cf_resource_packs
            }
            (CatalogSource::Modrinth, CatalogKind::DataPack) => self.loading_mr_datapacks,
            (CatalogSource::CurseForge, CatalogKind::DataPack) => self.loading_cf_datapacks,
            (CatalogSource::Ftb, CatalogKind::Modpack) => self.loading_ftb_modpacks,
            (CatalogSource::AtLauncher, CatalogKind::Modpack) => self.loading_atl_modpacks,
            (CatalogSource::Technic, CatalogKind::Modpack) => self.loading_technic_modpacks,
            // FTB, ATLauncher and Technic publish modpacks only: nothing
            // loads on their other tabs.
            (CatalogSource::Ftb, _) => false,
            (CatalogSource::AtLauncher, _) => false,
            (CatalogSource::Technic, _) => false,
        }
    }

    fn start_fetch(&mut self, cx: &mut Context<Self>) {
        if self.fetch_started {
            return;
        }
        self.fetch_started = true;
        self.loading_minecraft = true;
        self.loading_mr_mods = true;
        self.loading_mr_modpacks = true;
        self.loading_cf_mods = true;
        self.loading_cf_modpacks = true;
        // FTB's index is the slowest of the jobs (every pack page, up to
        // 90 s): without its flag the loop below sees the others land and
        // stops polling before the index arrives.
        self.loading_ftb_modpacks = true;
        self.loading_atl_modpacks = true;
        self.loading_technic_modpacks = true;
        self.loading_mr_shaders = true;
        self.loading_cf_shaders = true;
        self.loading_mr_resource_packs = true;
        self.loading_cf_resource_packs = true;
        self.loading_mr_datapacks = true;
        self.loading_cf_datapacks = true;
        self.loading_loaders = true;
        self.fetch_errors.clear();
        let (tx, rx) = mpsc::channel::<(FetchJob, Result<FetchOutcome, String>)>();
        let rx = Arc::new(Mutex::new(rx));
        catalog::spawn_all(tx);
        cx.spawn(async move |this, cx| loop {
            if this.upgrade().is_none() {
                break;
            }
            let (batch, disconnected) = {
                let guard = rx.lock().unwrap();
                let mut v = Vec::new();
                let mut disc = false;
                loop {
                    match guard.try_recv() {
                        Ok(item) => v.push(item),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            disc = true;
                            break;
                        }
                    }
                }
                (v, disc)
            };
            if !batch.is_empty() {
                let done = this
                    .update(cx, |view, cx| {
                        for (job, res) in batch {
                            view.apply_fetch(job, res);
                        }
                        cx.notify();
                        !view.any_loading()
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
            if disconnected {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
        })
        .detach();
    }

    fn retry_fetch(&mut self, cx: &mut Context<Self>) {
        // An explicit ask: FTB's index is fetched again whatever its age
        // (the startup job keeps a fresh one).
        crate::launcher::java::ftb::request_ftb_refresh();
        self.fetch_started = false;
        self.ftb_index_load_attempted = false;
        self.start_fetch(cx);
        cx.notify();
    }

    fn apply_fetch(&mut self, job: FetchJob, result: Result<FetchOutcome, String>) {
        match result {
            Ok(FetchOutcome::Minecraft(versions)) => {
                self.loading_minecraft = false;
                let keep = !self.dialogs.game_version.is_empty()
                    && versions.iter().any(|v| v.id == self.dialogs.game_version);
                self.catalog.versions = versions;
                if !keep {
                    if let Some(first) = self.catalog.versions.iter().find(|v| v.kind == "release")
                    {
                        self.dialogs.game_version = first.id.clone();
                    }
                }
            }
            Ok(FetchOutcome::ModrinthMods(items)) => {
                self.loading_mr_mods = false;
                self.catalog.modrinth_mods = items;
            }
            Ok(FetchOutcome::ModrinthModpacks(items)) => {
                self.loading_mr_modpacks = false;
                self.catalog.modrinth_modpacks = items;
            }
            Ok(FetchOutcome::CurseForgeMods(items)) => {
                self.loading_cf_mods = false;
                self.catalog.curseforge_mods = items;
            }
            Ok(FetchOutcome::CurseForgeModpacks(items)) => {
                self.loading_cf_modpacks = false;
                self.catalog.curseforge_modpacks = items;
            }
            Ok(FetchOutcome::FtbModpacks(items)) => {
                self.loading_ftb_modpacks = false;
                self.catalog.ftb_modpacks = items;
            }
            Ok(FetchOutcome::AtlModpacks(items)) => {
                self.loading_atl_modpacks = false;
                self.catalog.atlauncher_modpacks = items;
            }
            Ok(FetchOutcome::TechnicModpacks(items)) => {
                self.loading_technic_modpacks = false;
                self.catalog.technic_modpacks = items;
            }
            Ok(FetchOutcome::ModrinthShaders(items)) => {
                self.loading_mr_shaders = false;
                self.catalog.modrinth_shaders = items;
            }
            Ok(FetchOutcome::CurseForgeShaders(items)) => {
                self.loading_cf_shaders = false;
                self.catalog.curseforge_shaders = items;
            }
            Ok(FetchOutcome::ModrinthDataPacks(items)) => {
                self.loading_mr_datapacks = false;
                self.catalog.modrinth_data_packs = items;
            }
            Ok(FetchOutcome::CurseForgeDataPacks(items)) => {
                self.loading_cf_datapacks = false;
                self.catalog.curseforge_data_packs = items;
            }
            Ok(FetchOutcome::ModrinthResourcePacks(items)) => {
                self.loading_mr_resource_packs = false;
                self.catalog.modrinth_resource_packs = items;
            }
            Ok(FetchOutcome::CurseForgeResourcePacks(items)) => {
                self.loading_cf_resource_packs = false;
                self.catalog.curseforge_resource_packs = items;
            }
            Ok(FetchOutcome::LoaderVersions(loaders)) => {
                self.loading_loaders = false;
                self.catalog.loader_versions = loaders;
            }
            Err(error) => {
                match job {
                    FetchJob::Minecraft => self.loading_minecraft = false,
                    FetchJob::ModrinthMods => self.loading_mr_mods = false,
                    FetchJob::ModrinthModpacks => self.loading_mr_modpacks = false,
                    FetchJob::ModrinthShaders => self.loading_mr_shaders = false,
                    FetchJob::CurseForgeShaders => self.loading_cf_shaders = false,
                    FetchJob::ModrinthResourcePacks => self.loading_mr_resource_packs = false,
                    FetchJob::CurseForgeResourcePacks => {
                        self.loading_cf_resource_packs = false
                    }
                    FetchJob::ModrinthDataPacks => self.loading_mr_datapacks = false,
                    FetchJob::CurseForgeDataPacks => self.loading_cf_datapacks = false,
                    FetchJob::CurseForgeMods => self.loading_cf_mods = false,
                    FetchJob::CurseForgeModpacks => self.loading_cf_modpacks = false,
                    FetchJob::LoaderVersions => self.loading_loaders = false,
                    FetchJob::FtbModpacks => self.loading_ftb_modpacks = false,
                    FetchJob::AtlModpacks => self.loading_atl_modpacks = false,
                    FetchJob::TechnicModpacks => self.loading_technic_modpacks = false,
                }
                let label = match job {
                    FetchJob::Minecraft => "Minecraft versions",
                    FetchJob::ModrinthMods => "Modrinth mods",
                    FetchJob::ModrinthModpacks => "Modrinth modpacks",
                    FetchJob::ModrinthShaders => "Modrinth shaders",
                    FetchJob::CurseForgeShaders => "CurseForge shaders",
                    FetchJob::ModrinthResourcePacks => "Modrinth resource packs",
                    FetchJob::CurseForgeResourcePacks => "CurseForge resource packs",
                    FetchJob::CurseForgeMods => "CurseForge mods",
                    FetchJob::CurseForgeModpacks => "CurseForge modpacks",
                    FetchJob::ModrinthDataPacks => "Modrinth data packs",
                    FetchJob::CurseForgeDataPacks => "CurseForge data packs",
                    FetchJob::LoaderVersions => "Loader versions",
                    FetchJob::FtbModpacks => "FTB modpacks",
                    FetchJob::AtlModpacks => "ATLauncher modpacks",
                    FetchJob::TechnicModpacks => "Technic modpacks",
                };
                self.fetch_errors.push(format!("{label}: {error}"));
            }
        }
        self.discover_items_dirty = true;
        self.dialogs.search_results_dirty = true;
        self.dialogs.version_choices_dirty = true;
    }

    /// Start (or keep) one live catalog search for the current search box
    /// query. Results are fetched off the UI thread; a newer query bumps the
    /// generation so older responses are ignored.
    fn ensure_live_search(
        &mut self,
        source: CatalogSource,
        kind: CatalogKind,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        let query = query.trim();
        if query.is_empty() {
            return;
        }
        let key = (source, kind, query.to_lowercase());
        if self.live_search.key.as_ref() == Some(&key) {
            return;
        }
        self.live_search.generation = self.live_search.generation.wrapping_add(1);
        let generation = self.live_search.generation;
        self.live_search.key = Some(key);
        self.live_search.items.clear();
        self.live_search.total = 0;
        self.live_search.loading = true;
        self.live_search.error = None;
        self.discover_items_dirty = true;

        let query_owned = query.to_string();
        let log_query = query_owned.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = catalog::search_live_blocking(source, kind, &query_owned, 100);
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { rx.recv().ok() })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.live_search.generation != generation {
                    return;
                }
                view.live_search.loading = false;
                match result {
                    Some(Ok(live)) => {
                        tracing::info!(
                            "Live {} search for {:?}: {} hits (total {})",
                            source.label(),
                            log_query,
                            live.items.len(),
                            live.total
                        );
                        view.live_search.items = live.items;
                        view.live_search.total = live.total;
                        view.live_search.error = None;
                    }
                    Some(Err(err)) => {
                        tracing::warn!("Live {} search failed: {}", source.label(), err);
                        view.live_search.items.clear();
                        view.live_search.total = 0;
                        view.live_search.error = Some(err);
                    }
                    None => {
                        view.live_search.items.clear();
                        view.live_search.total = 0;
                        view.live_search.error = Some("search worker stopped".into());
                    }
                }
                view.discover_items_dirty = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// FTB's index on disk, brought into memory when the startup job did
    /// not deliver it — it failed, or a search built the index after it had
    /// run — so the plain list does not stay empty while the searches find
    /// packs. The job reads a fresh cache without the network (and fetches
    /// only when there is none); one attempt per Discover visit, renewed by
    /// "Fetch again".
    fn ensure_ftb_index_in_memory(&mut self, cx: &mut Context<Self>) {
        if self.loading_ftb_modpacks
            || self.ftb_index_load_attempted
            || !self.catalog.ftb_modpacks.is_empty()
        {
            return;
        }
        self.ftb_index_load_attempted = true;
        self.loading_ftb_modpacks = true;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(catalog::run_job(catalog::FetchJob::FtbModpacks));
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { rx.recv().ok() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.loading_ftb_modpacks = false;
                if let Some(Ok(catalog::FetchOutcome::FtbModpacks(items))) = result {
                    view.catalog.ftb_modpacks = items;
                }
                view.discover_items_dirty = true;
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_discover_items(
        &mut self,
        source: CatalogSource,
        kind: Option<CatalogKind>,
        query: &str,
        sort_idx: usize,
        view_count: usize,
    ) {
        if !self.discover_items_dirty {
            return;
        }
        // FTB, ATLauncher and Technic publish modpacks only: their other
        // tabs carry no rows, no total and no live search to wait for.
        if matches!(source, CatalogSource::Ftb | CatalogSource::AtLauncher | CatalogSource::Technic)
            && kind != Some(CatalogKind::Modpack)
        {
            self.discover_rows.clear();
            self.discover_total = 0;
            self.discover_items_dirty = false;
            return;
        }
        let query_lower = query.trim().to_lowercase();
        let live_active = kind.is_some() && !query_lower.is_empty();
        let total;
        let mut items: Vec<CatalogItem> = if live_active {
            let k = kind.unwrap();
            let live_ready =
                self.live_search.key.as_ref().is_some_and(|(src, kind, q)| {
                    *src == source && *kind == k && *q == query_lower
                });
            if live_ready {
                // While a fresh query is in flight the old rows are already
                // cleared (skeleton shows instead of stale results).
                total = self.live_search.total.max(self.live_search.items.len());
                self.live_search.items.clone()
            } else {
                total = 0;
                Vec::new()
            }
        } else {
            let cached: Vec<CatalogItem> = match kind {
                Some(k) => self
                    .catalog
                    .items(source, k)
                    .iter()
                    .filter(|item| query_lower.is_empty() || item.matches(&query_lower))
                    .cloned()
                    .collect(),
                None => Vec::new(),
            };
            total = cached.len();
            cached
        };
        match sort_idx {
            // Relevance: keep the API's live-ranking order for live results
            // (and the fetch order for cached items). FTB's plain list has
            // no ranking to keep — without a query it falls back to the
            // pack's name, as its own sort list does.
            0 if source == CatalogSource::Ftb && !live_active => items.sort_by(|a, b| {
                a.title
                    .to_lowercase()
                    .cmp(&b.title.to_lowercase())
                    .then_with(|| a.title.cmp(&b.title))
            }),
            0 => {}
            1 => items.sort_by(|a, b| b.downloads.cmp(&a.downloads)),
            2 => items.sort_by(|a, b| b.follows.cmp(&a.follows)),
            3 => items.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
            _ => items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)),
        }
        self.discover_total = total;
        // A view count of 0 means "Unlimited": the list is virtualized
        // (`uniform_list`), so every row is cheap and only the visible ones
        // are ever laid out or painted.
        if view_count > 0 && items.len() > view_count {
            items.truncate(view_count);
        }
        self.discover_rows = items
            .into_iter()
            .map(|item| {
                // Resolve (and queue) the icon once per rebuild, not per
                // frame: `icon_path_for` only hits the in-memory cache or
                // enqueues a download.
                let icon_path = item
                    .icon_url
                    .as_deref()
                    .and_then(|url| self.icon_path_for(url));
                Rc::new(CatalogRowVm::new(Rc::new(item), icon_path))
            })
            .collect();
        self.discover_items_dirty = false;
    }

    /// Show a Discover category tab. The category strip and the FTB note's
    /// "Browse FTB modpacks" both come through here, so the list plays the
    /// same entrance for either.
    fn show_discover_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab < DISCOVER_TABS.len() && self.discover_tab != tab {
            self.discover_tab = tab;
            self.note_discover_tab(tab);
            self.discover_items_dirty = true;
            let now = self.now_ms();
            self.note_content_changed(now);
            cx.notify();
        }
    }

    fn request_icon(&mut self, url: &str) {
        if url.is_empty()
            || self.icon_cache.contains_key(url)
            || self.pending_icons.contains(url)
            || self.failed_icons.contains(url)
        {
            return;
        }
        self.pending_icons.insert(url.to_string());
        let (lock, cvar) = &*self.icon_queue;
        let mut guard = lock.lock().unwrap();
        guard.push_back(url.to_string());
        cvar.notify_one();
    }

    fn icon_path_for(&mut self, url: &str) -> Option<PathBuf> {
        // SUPER CHECK (memory): bound the in-memory cache; entries re-resolve
        // from the on-disk icon cache on the next lookup.
        if self.icon_cache.len() > 512 {
            self.icon_cache.clear();
        }
        if let Some(path) = self.icon_cache.get(url) {
            return Some(path.clone());
        }
        if self.failed_icons.contains(url) || self.pending_icons.contains(url) {
            return None;
        }
        if let Some(path) = catalog::cached_icon_path_if_exists(url) {
            self.icon_cache.insert(url.to_string(), path.clone());
            return Some(path);
        }
        self.request_icon(url);
        None
    }

    /// Look at the work that runs without frames, and wake the client for
    /// a frame when something changed: a job's progress, log or question
    /// while it sits in the top bar's pill, a game that exited or warned,
    /// or a new line for the console on screen. True when it did.
    fn slow_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = self.poll_live_games(cx);
        if let Some(job) = self.rust_job.as_ref().filter(|job| job.running && !job.dialog_shown()) {
            changed |= job.link.revision() != job.seen_revision || job.link.question().is_some();
        }
        changed |= self.console_revision() != self.console_seen;
        if changed {
            cx.notify();
        }
        changed
    }

    fn tick_motions(&mut self, now_ms: f64) -> bool {
        let mut animating = false;
        if now_ms > 0.0 {
            self.entrance_hero.set_target(1.0, now_ms);
        }
        if now_ms > 90.0 {
            self.entrance_footer.set_target(1.0, now_ms - 90.0);
        }
        for m in [&mut self.entrance_hero, &mut self.entrance_footer] {
            let _ = m.sample(now_ms);
            if m.unsettled {
                animating = true;
            }
        }
        if self.tick_dialogs(now_ms) {
            animating = true;
        }
        // The Rust job's popup: its travel between the dialog and the top
        // bar's pill (sinking, rising), and the Build Status panel's travel
        // out of its button — open only beside a menu at rest, so the two
        // windows travel together into the pill and the panel comes out
        // again only once the menu has landed.
        if let Some(job) = self.rust_job.as_mut() {
            let now = now_ms;
            job.build_panel.set_target(build_panel_target(job.show_build, job.phase), now);
            let _ = job.build_panel.sample(now);
            if !job.build_panel.is_settled() {
                animating = true;
            }
            // The fullscreen build log travels on its own spring, in or out.
            let _ = job.log_full.sample(now);
            if !job.log_full.is_settled() {
                animating = true;
            }
            if matches!(job.phase, JobPhase::Sinking | JobPhase::Rising) {
                job.settle(now);
                animating = true;
            }
        }
        // The preparing flow's progress + the Java picker's install bar
        // (both poll handles every frame while open).
        if self.tick_preparing(now_ms) {
            animating = true;
        }
        if self.tick_java_picker() {
            animating = true;
        }
        if self.tick_settings_java_install() {
            animating = true;
        }
        if self.tick_tile_drag(now_ms) {
            animating = true;
        }
        // The menus that grow out of their triggers are on the frame clock
        // while they travel (either way); at rest, or away, they ask for
        // nothing.
        for menu in self.suck_menus.values_mut() {
            if menu.settle(now_ms) {
                animating = true;
            }
        }
        // A host creation in flight keeps the frame loop alive so the
        // wavy progress indicator travels while the engine downloads.
        if self.server_creating.is_some() {
            animating = true;
        }
        // The banner hold (Edit Group List): keep the frame loop alive
        // while the pointer is held so the REAL-TIME hold timer can arm
        // the drag on a still hold, and the pinned ghost rides the latest
        // pointer position every frame. The old timer only advanced on
        // mouse-move events, so holding still never armed the drag and
        // the dragged banner never appeared (video 1).
        if self.banner_hold.is_some() {
            // A held banner keeps the frame loop alive by itself (the
            // real-time hold timer + the ghost riding the latest pointer
            // position), so arming the drag needs no extra signal here.
            if self.banner_drag.is_none() {
                self.arm_banner_drag(now_ms);
            }
            animating = true;
        }
        // The drag ghost springs (tile card / group banner) + the drop
        // dive + the just-moved pop-ins: all keep the frame loop alive
        // only while they are actually in flight.
        let ghost_live = self.tile_drag.is_some()
            || self.tile_drop_anim.is_some()
            || self.banner_hold.is_some()
            || self.banner_drag.is_some();
        if ghost_live {
            let _ = self.ghost_x.sample(now_ms);
            let _ = self.ghost_y.sample(now_ms);
            if self.ghost_x.unsettled || self.ghost_y.unsettled {
                animating = true;
            }
        }
        if let Some(anim) = &self.tile_drop_anim {
            if now_ms - anim.started_ms < anim.duration_ms + 40.0 {
                animating = true;
            } else {
                self.tile_drop_anim = None;
            }
        }
        if let Some((_, t)) = &self.recently_moved {
            if now_ms - *t > 500.0 {
                self.recently_moved = None;
            } else {
                animating = true;
            }
        }
        if let Some((_, t)) = &self.recent_group_move {
            if now_ms - *t > 450.0 {
                self.recent_group_move = None;
            } else {
                animating = true;
            }
        }
        // The console Copy receipt: the button wears "Copied" for 1.6s —
        // keep the frame loop alive while it shows, and clear it once it
        // expires so the label reverts on the next paint.
        if let Some(t) = self.console_copied_ms {
            if now_ms - t > 1_600.0 {
                self.console_copied_ms = None;
            } else {
                animating = true;
            }
        }
        // The Settings page slides on its own spring; a page whose exit has
        // played unmounts here, and the launcher mounts again.
        if self.settings.motion.tick(now_ms) {
            animating = true;
        }
        // A Discover project's popup travels on the bouncy spring — out of
        // its Install button, and back into it when closed; once it is home,
        // it leaves the tree (see `update_popup::PopupMotion`).
        if self.mod_page.motion.tick(now_ms) {
            animating = true;
        }
        // The Edit instance dialog travels the same way — out of the Play
        // split button's chevron, and back into it when closed; once it is
        // home, it leaves the tree.
        if self.profile_editor.motion.tick(now_ms) {
            animating = true;
        }
        // A Horizon project's popup travels the same way (rust_page.rs);
        // once it is back in its Install button, it leaves the tree.
        if self.rust_content.page.as_mut().is_some_and(|page| page.motion.tick(now_ms)) {
            animating = true;
        }
        if self.rust_content.page.as_ref().is_some_and(|page| !page.motion.open) {
            self.rust_content.page = None;
        }
        // The Update popup rises and sinks on its own spring; out of the
        // tree, it drops what it held: the releases, the notes, a download.
        let update_was_open = self.update_popup.motion.open;
        if self.update_popup.motion.tick(now_ms) {
            animating = true;
        }
        if update_was_open && !self.update_popup.motion.open {
            self.forget_update_popup();
        }
        // The Export popup travels back into the chevron that opened it
        // (modpack.rs); once it is there, it leaves the tree.
        if self.export_dialog.travel.tick(now_ms) {
            animating = true;
        }
        if self.export_dialog.open && !self.export_dialog.travel.motion.open {
            self.export_dialog.open = false;
        }
        // The Settings page's section-switch slide (sampled only while the
        // page is open and the spring is unsettled — settled frames request
        // nothing).
        if self.settings.motion.open {
            let _ = self.settings_section_t.sample(now_ms);
            if self.settings_section_t.unsettled {
                animating = true;
            }
        }
        // The 3D skin preview's idle spin only ticks while the Skins tab is
        // visible — no animation frames are burned on other tabs.
        if self.selected_nav == 3 && self.skin_state.is_animating(now_ms) {
            animating = true;
        }
        // The Home background shape field animates while Home is visible.
        if self.selected_nav == 0 {
            self.home_bg.tick(now_ms);
            animating = true;
        }
        // …and the same rotating-shape field runs on the Instances tab
        // (the Instance menu carries the Main menu's background animation).
        if self.selected_nav == 1 {
            self.instances_bg.tick(now_ms);
            animating = true;
        }
        // The details view's subtle tab-switch fade (a short one-shot —
        // only the first ~340 ms after a switch animate).
        if let Some(det) = &self.open_instance {
            if now_ms - det.tab_changed_ms < 340.0 {
                animating = true;
            }
        }
        if now_ms < self.content_anim_end() {
            animating = true;
        }
        animating
    }

    fn ensure_discover_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.discover_search.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            cx.observe(&input, |this, input, cx| {
                let value = input.read(cx).value().to_string();
                if this.discover_query != value {
                    this.discover_query = value;
                    // perf/1: a keystroke must not restart the entrance
                    // stagger, and the actual filtering is debounced so fast
                    // typing does not re-filter per character.
                    this.discover_search_debounce = this.discover_search_debounce.wrapping_add(1);
                    let gen = this.discover_search_debounce;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.discover_search_debounce == gen
                                && this.discover_query != this.discover_filtered_query
                            {
                                this.discover_filtered_query = this.discover_query.clone();
                                this.discover_items_dirty = true;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                }
            })
            .detach();
            self.discover_search = Some(input);
        }
        self.discover_search.clone().unwrap()
    }

    fn nav_value(&self) -> &'static str {
        match self.selected_nav {
            0 => "home",
            1 => "instances",
            2 => "discover",
            3 => "skins",
            4 => "gallery",
            _ => "servers",
        }
    }

    /// Track which dropdown popup is open. `MenuPopup` is controlled: without
    /// `open` + `on_open_change` it renders an inert trigger that never opens.
    fn set_menu_open(&mut self, id: &'static str, open: bool, cx: &mut Context<Self>) {
        let next = if open {
            Some(id)
        } else if self.open_menu == Some(id) {
            None
        } else {
            self.open_menu
        };
        if next != self.open_menu {
            self.open_menu = next;
            cx.notify();
        }
    }

    fn render_topbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // Brand: icon + name + mode chip + the running build's identity as
        // the animated version chip (the version line slides in, the
        // track pill "(6)" pops in a beat later — see the kit's
        // version_chip). The identity is the baked one (ENV override
        // FOLAMC_VERSION, default from src/version.rs).
        let brand = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(10.0))
            .child(folamc_ui_kit::assets::launcher_icon(28.0, 1280.0, 1.0))
            .child(
                m3_type(div(), TypeRole::TitleLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("FolaMC"),
            )
            .child(
                div()
                    .px(rem(10.0))
                    .py(rem(3.0))
                    .rounded_full()
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                            .child(engine::label(self.engine)),
                    ),
            )
            .child(folamc_ui_kit::gui::widgets::version_chip(
                "java-topbar",
                &crate::version::display_version(),
                &crate::version::track_number(),
            ));
        // QoL 1: a running background download/prepare shows its live status
        // in the empty center of the top bar; a click re-opens its dialog.
        let now_ms = self.now_ms();
        let pill = self
            .background_status()
            .map(|status| background_progress::render_background_pill(&status, now_ms, &self.job_pill_bounds, cx));
        let title_content = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .child(brand)
            .when_some(pill, |row, pill| {
                row.child(div().flex_1().flex().justify_center().child(pill))
            });

        TopAppBar::new("java-top-bar", TopAppBarVariant::Small)
            .container(ColorRole::SURFACE_CONTAINER_LOW)
            .title_content(title_content)
            .action(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(4.0))
                    .child({
                        // Account entry (primary): username + status chip.
                        // The dropdown's FIRST item is the account name —
                        // it deep-links to Settings ▸ Account (the full
                        // account manager: profile, saved accounts, the
                        // "Add account" menu); then add/update/logout.
                        let username = crate::launcher::data::active_username()
                            .unwrap_or_else(|| "Not signed in".into());
                        let kind_label = match crate::launcher::data::active_account_kind() {
                            Some("microsoft") => "Microsoft account",
                            Some("elyby") => "Ely.By account",
                            #[cfg(feature = "offline-login")]
                            Some("offline") => "Offline profile",
                            _ => "No active session",
                        };
                        let status = crate::launcher::data::account_status();
                        let view = cx.entity().downgrade();
                        let account_menu = MaterialMenu::new("java-account-menu").items([
                            menu_item(
                                username.clone(),
                                "account_circle",
                                false,
                                &view,
                                |this, _window, cx| {
                                    this.open_settings(settings::SECTION_ACCOUNT, cx);
                                },
                            )
                            .supporting_text(kind_label)
                            .divider(true),
                            menu_item(
                                "Add new account",
                                "person_add",
                                false,
                                &view,
                                |this, _window, cx| {
                                    this.open_settings(settings::SECTION_ACCOUNT, cx);
                                },
                            ),
                            // Offline login lives here, in the account
                            // dropdown (never on the main menu): the form
                            // of the account manager's offline profile.
                            #[cfg(feature = "offline-login")]
                            menu_item(
                                "Offline login",
                                "cloud_off",
                                false,
                                &view,
                                |this, _window, cx| {
                                    this.open_add_account_dialog(
                                        dialogs::AddAccountMethod::Offline,
                                        cx,
                                    );
                                },
                            )
                            .supporting_text("Play with a player name, without signing in"),
                            menu_item(
                                "Update profile",
                                "refresh",
                                false,
                                &view,
                                |this, _window, cx| {
                                    this.update_profile(cx);
                                },
                            )
                            .supporting_text("Refreshes your Microsoft token")
                            .divider(true),
                            menu_item("Logout", "logout", false, &view, |this, _window, cx| {
                                this.logout(cx);
                            }),
                        ]);
                        let account_trigger =
                            menu_trigger("java-account", username.clone(), "account_circle")
                                .child(status_chip(status.dot_hex(), status.label()));
                        // The menu grows out of the trigger (see `suck_menu`).
                        self.suck_dropdown(
                            "java-account",
                            suck_menu::SuckOrigin::tonal(),
                            account_trigger,
                            account_menu,
                            cx,
                        )
                    })
                    .child(
                        // The engine switch sits next to Account.
                        material_button("java-switch-engine", ButtonVariant::Tonal)
                            .button_size(ButtonSize::Small)
                            .icon(button_icon("swap_horiz"))
                            .child(format!(
                                "Move to {}",
                                engine::label(engine::other(self.engine))
                            ))
                            .on_click(cx.listener(|this, _, _, cx| this.switch_engine(cx))),
                    )
                    .child(
                        IconButton::new("java-settings", button_icon("settings"), "Settings")
                            .button_size(ButtonSize::Small)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_settings(this.settings.section, cx);
                            })),
                    )
                    .child(
                        IconButton::new(
                            "java-exit",
                            button_icon("logout"),
                            "Back to engine selection",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| this.go_to_mode_select(cx))),
                    ),
            )
    }

    fn render_rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // The rail itself is a shared component (lib/javasidemenu); the
        // client only supplies its state and the two actions.
        let menu = folamc_ui_kit::javasidemenu::java_side_menu(
            cx.entity().downgrade(),
            self.nav_value(),
            |this, nav, cx| this.set_selected_nav(nav, cx),
            |this, cx| this.open_create_dialog(cx),
        );
        // One-shot bouncy entrance (shared-axis: slides in from the left
        // edge with the M3E overshoot); keyed to this element's id, so it
        // plays on mount, not per frame.
        let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
        div()
            .id("java-rail")
            // Full height: the rail's wrapper is a flex-row child (it
            // stretches), but this inner div sized itself to its content,
            // so the rail stopped above the window's bottom edge and left
            // a dead gap below the Servers destination.
            .h_full()
            .with_animation("java-rail-enter", anim, |el, delta| {
                el.ml(sx(-8.0 * (1.0 - delta.clamp(0.0, 1.0))))
                    .opacity(delta.clamp(0.0, 1.0))
            })
            .child(menu)
    }

    /// The Home page's Create split button: the chevron's menu (Custom setup /
    /// Upload modpack / Import instance), which grows out of it (`suck_menu`).
    const CREATE_MENU: &str = "java-create-menu";
    /// Discover's Sort by and View pickers (`suck_select`).
    const DISCOVER_SORT_MENU: &str = "java-discover-sort";
    /// Discover's extra-source picker (the dropdown beside the strip).
    const DISCOVER_SOURCE_MENU: &str = "java-discover-source-menu";
    const DISCOVER_VIEW_MENU: &str = "java-discover-view";

    fn render_home(&mut self, now_ms: f64, cx: &mut Context<Self>) -> AnyElement {
        let p_hero = self.entrance_hero.sample(now_ms);
        let p_footer = self.entrance_footer.sample(now_ms);
        // No clamping: the bouncy spring (damping 0.65) travels past 1.0 on
        // arrival — that overshoot IS the M3 Expressive bounce. Clamping it
        // made every entrance settle dead on target with zero bounce.
        // Opacity still clamps (it can't exceed 1) but position rides the
        // spring value freely, so the element springs past its rest offset.
        let hero_p = p_hero;
        let footer_p = p_footer;
        let view = cx.entity().downgrade();

        // Menu actions for the expressive split button.
        let menu = MaterialMenu::new("java-create-menu-items")
            .item({
                let view = view.clone();
                MaterialMenuItem::new("Custom setup")
                    .leading(button_icon("tune"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.open_create_dialog_from_home(cx);
                            this.set_create_page(dialogs::CreatePage::Custom, cx);
                        });
                    })
            })
            .item({
                let view = view.clone();
                MaterialMenuItem::new("Upload modpack")
                    .leading(button_icon("upload_file"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.pick_modpack(cx));
                    })
            })
            .item({
                let view = view.clone();
                MaterialMenuItem::new("Import instance")
                    .leading(button_icon("inventory_2"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.open_import_dialog(cx);
                        });
                    })
            });

        // The kit's split button with no menu of its own: the chevron segment
        // still reports its press, and turns round while the menu is open,
        // and the menu itself grows out of it (`suck_menu`) — the kit's popup
        // would only slide it down from its top edge.
        let chevron_slot = self.suck_trigger_slot(Self::CREATE_MENU, cx);
        self.suck_menu_content(Self::CREATE_MENU, suck_menu::SuckOrigin::filled(), menu, cx);
        let create_split = div()
            .relative()
            .child(
                SplitButton::new(
                    "java-create-split",
                    "Create instance",
                    "More create options",
                )
                .icon(button_icon("add"))
                .variant(ButtonVariant::Filled)
                .button_size(ButtonSize::Medium)
                .open(self.suck_menu_open(Self::CREATE_MENU))
                .on_toggle(cx.listener(|this, open: &bool, _, cx| {
                    this.set_suck_menu(Self::CREATE_MENU, *open, cx);
                }))
                .on_click(cx.listener(|this, _, _, cx| this.open_create_dialog_from_home(cx))),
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
            )
            // The button's rect: the Create instance dialog grows out of it.
            .child(keyed_bounds_recorder(
                Arc::clone(&self.dialogs.home_button_bounds),
                "create".to_string(),
            ));

        let hero = div()
            .flex()
            .flex_col()
            .items_center()
            .mt(sx(14.0 * (1.0 - p_hero)))
            .opacity((0.35 + 0.65 * hero_p).clamp(0.0, 1.0))
            .child(
                div()
                    .relative()
                    .size(sx(94.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .mb(rem(16.0))
                    .child(
                        div()
                            .absolute()
                            .size(sx(90.0))
                            .rounded(sx(30.0))
                            .bg(color(ColorRole::PRIMARY_CONTAINER)),
                    )
                    .child(role_icon(
                        "sports_esports",
                        46.0,
                        ColorRole::ON_PRIMARY_CONTAINER,
                    ))
                    .child(
                        div()
                            .absolute()
                            .right(sx(0.0))
                            .bottom(sx(0.0))
                            .size(sx(32.0))
                            .rounded_full()
                            .bg(color(ColorRole::TERTIARY_CONTAINER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(role_icon(
                                "auto_awesome",
                                16.0,
                                ColorRole::ON_TERTIARY_CONTAINER,
                            )),
                    ),
            )
            .child(
                m3_type(div(), TypeRole::HeadlineMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Welcome to FolaMC"),
            )
            .child(div().h(rem(6.0)))
            .child(
                m3_type(div(), TypeRole::BodyLarge)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Ready to start playing?"),
            );

        let action_block = div()
            .flex()
            .flex_col()
            .items_center()
            .mt(rem(22.0))
            .opacity((0.35 + 0.65 * hero_p).clamp(0.0, 1.0))
            .child(create_split)
            .child(
                div().mt(rem(10.0)).child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Press N to quick create an instance"),
                ),
            );

        let footer = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(rem(8.0))
            .pb(rem(22.0))
            .mt(sx(12.0 * (1.0 - p_footer)))
            .opacity((0.35 + 0.65 * footer_p).clamp(0.0, 1.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(match self.engine {
                        Engine::Java => "Escaping another launcher?",
                        Engine::Rust => "Already have a modpack?",
                    }),
            )
            .child(
                div().relative().child(
                material_button("java-import-launcher", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Medium)
                    .icon(button_icon("download"))
                    .child(match self.engine {
                        Engine::Java => "Import from launcher",
                        Engine::Rust => "Import a modpack",
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.open_import_dialog_from_home(cx))),
                )
                // Its rect: the Import dialog grows out of it.
                .child(keyed_bounds_recorder(
                    Arc::clone(&self.dialogs.home_button_bounds),
                    "import".to_string(),
                )),
            );

        // QoL: JDK probe warning — dismissible, shows while no Java runtime
        // is found (see `find_java_runtime`). It enters with the expressive
        // fast-spatial slide+fade (the same M3E token the XML screens use)
        // so the warning also animates instead of snapping in.
        let jdk_warning: Option<AnyElement> = if matches!(
            self.java_runtime,
            JavaRuntimeState::Missing
        ) && !self.jdk_warning_dismissed
            && !self.settings.data.java.skip_java_setup_prompt
        {
            let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
            let animation =
                gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
                    .with_easing(folamc_ui_kit::xml::motion::easing(token));
            Some(
                div()
                    .id("java-jdk-warning-anim")
                    .with_animation("java-jdk-warning-enter", animation, |el, delta| {
                        // Expressive entrance: slide up 10pt + fade, with
                        // the token's overshoot acting as the bounce.
                        el.mt(sx(10.0 * (1.0 - delta)))
                            .opacity(delta.clamp(0.0, 1.0))
                    })
                    .child(
                        MaterialCard::new("java-jdk-warning", CardVariant::Filled)
                            .rounded(sx(16.0))
                            .w(sx(560.0))
                            .child(
                                div()
                                    .px(rem(12.0))
                                    .py(sx(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(rem(8.0))
                                    .child(role_icon("warning", 16.0, ColorRole::ERROR))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            m3_type(div(), TypeRole::BodySmall)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(
                                                    "No Java runtime found — install JDK 17 or \
                                                         21 to play Minecraft.",
                                                ),
                                        ),
                                    )
                                    .child(
                                        IconButton::new(
                                            "java-jdk-close",
                                            button_icon("close"),
                                            "Dismiss Java runtime warning",
                                        )
                                        .button_size(ButtonSize::Small)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.jdk_warning_dismissed = true;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        // QoL: "Your instances" rail, refreshed after create/import/install
        // (`refresh_instances`).
        let instance_count = self.instances.len();
        // §6: clicking a Home instance card opens its details view. The
        // entries list carries the same root instances in the same order
        // (both load from `load_java_instance_entries`), so index → slug.
        let entry_slugs: Vec<String> = self
            .instance_entries
            .iter()
            .map(|e| e.slug.clone())
            .collect();
        let view_cards = cx.entity().downgrade();
        let instance_cards: Vec<AnyElement> = self
            .instances
            .iter()
            .enumerate()
            .map(|(idx, cfg)| {
                let bg = cfg
                    .icon_bg
                    .as_deref()
                    .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
                    .unwrap_or(0x6750A4);
                let symbol_name = cfg.icon_symbol.as_deref().unwrap_or("deployed_code");
                // Every Home instance card enters on the shared expressive
                // ease-out-back stagger (content_anim_progress), so no card
                // ever appears statically — they pop in one after another
                // with the M3E overshoot, offset by 6pt for the first few.
                let (card_raw, card_eased) = self.content_anim_progress(now_ms, idx);
                let card_slide = 6.0 * (1.0 - card_eased);
                let card_opacity = (0.3 + 0.7 * card_eased).clamp(0.0, 1.0);
                let _ = card_raw;
                let card =
                    MaterialCard::new(format!("java-home-instance-{idx}"), CardVariant::Filled)
                        .rounded(sx(16.0))
                        .w(sx(196.0))
                        .flex_shrink_0()
                        .mt(sx(card_slide))
                        .opacity(card_opacity)
                        .child(
                            div()
                                .w_full()
                                .p(rem(12.0))
                                .flex()
                                .flex_col()
                                .gap(rem(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(rem(10.0))
                                        .child(
                                            div()
                                                .size(rem(36.0))
                                                .rounded(sx(13.0))
                                                .bg(hex_rgba(bg, 1.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    MaterialIcon::from(symbol(symbol_name))
                                                        .size(sx(19.0))
                                                        .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
                                                ),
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
                                                            .text_color(color(
                                                                ColorRole::ON_SURFACE,
                                                            ))
                                                            .child(cfg.name.clone()),
                                                    ),
                                                )
                                                .child(
                                                    m3_type(div(), TypeRole::BodySmall)
                                                        .text_color(color(
                                                            ColorRole::ON_SURFACE_VARIANT,
                                                        ))
                                                        .child(format!(
                                                            "{} · {}",
                                                            cfg.loader, cfg.game_version
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    m3_type(div(), TypeRole::BodySmall)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(format!(
                                            "Created {}",
                                            relative_time(&cfg.created_at)
                                        )),
                                ),
                        );
                // §6: the card's main body opens the details view; the
                // card has no secondary controls, so the whole card is
                // the click target.
                let card = match entry_slugs.get(idx).cloned() {
                    Some(rel) => card.on_click({
                        let view = view_cards.clone();
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.open_instance_details(&rel, cx);
                            });
                        }
                    }),
                    None => card,
                };
                card.into_any_element()
            })
            .collect();

        let instances_section: AnyElement = if instance_cards.is_empty() {
            div()
                .w_full()
                .flex()
                .justify_center()
                .pb(rem(16.0))
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("No instances yet — create one with N, or install from Discover."),
                )
                .into_any_element()
        } else {
            div()
                .w_full()
                .px(rem(24.0))
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .pb(rem(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(role_icon(
                            "inventory_2",
                            16.0,
                            ColorRole::ON_SURFACE_VARIANT,
                        ))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Your instances"),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("({instance_count})")),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(rem(12.0))
                        .children(instance_cards),
                )
                .into_any_element()
        };

        // Video 7: the notice is no longer a card inside the page — the
        // top-left overlay stack (rendered above every layer at the root)
        // carries it.

        div()
            .flex_1()
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            // M3 Expressive rotating shape background, painted behind the
            // content (see home_bg).
            .child(self.home_bg.render())
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .px(rem(24.0))
                            .gap(rem(12.0))
                            .child(hero)
                            .child(action_block)
                            .when_some(jdk_warning, |el, warning| el.child(warning)),
                    )
                    .child(instances_section)
                    .child(footer),
            )
            .into_any_element()
    }

    fn render_discover_list(
        &mut self,
        now_ms: f64,
        loading: bool,
        query: &str,
        source: CatalogSource,
        tab: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();

        // Every tab is a live list now — Modpacks, Mods, Resource Packs,
        // Data Packs (3) and Shaders (4) all ride the same cached-catalog
        // + live-search flow (the old Data Packs "coming soon"
        // placeholder hid a tab whose fetch jobs already existed).

        // FTB publishes modpacks only: on its other tabs nothing loads and
        // nothing is searched — the list says so and offers the modpacks.
        if source == CatalogSource::Ftb && tab != 0 {
            return self.render_ftb_modpacks_only(tab, cx);
        }

        if loading && self.discover_rows.is_empty() {
            let mut rows = div().flex().flex_col().gap(rem(10.0));
            for i in 0..5 {
                rows =
                    rows.child(
                        div().opacity(0.72).child(
                            MaterialCard::new(
                                format!("java-discover-skeleton-{i}"),
                                CardVariant::Filled,
                            )
                            .rounded(sx(22.0))
                            .w_full()
                            .child(
                                div()
                                    .p(rem(12.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(rem(14.0))
                                    .child(
                                        div()
                                            .size(sx(64.0))
                                            .rounded(sx(16.0))
                                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(rem(8.0))
                                            .child(
                                                div().w(sx(210.0)).h(sx(15.0)).rounded_full().bg(
                                                    color(ColorRole::SURFACE_CONTAINER_HIGHEST),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .w(sx(320.0))
                                                    .h(sx(10.0))
                                                    .rounded_full()
                                                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH)),
                                            )
                                            .child(
                                                div()
                                                    .w(sx(160.0))
                                                    .h(sx(10.0))
                                                    .rounded_full()
                                                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(sx(84.0))
                                            .h(sx(34.0))
                                            .rounded_full()
                                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)),
                                    ),
                            ),
                        ),
                    );
            }
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(rem(10.0))
                .pt(rem(2.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(m3e_circular_indicator(20.0, now_ms, None, true))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!(
                                    "Loading {} from {}…",
                                    DISCOVER_TABS[tab].0,
                                    if self.shows_rust_index(tab) {
                                        self.rust_content.provider.label()
                                    } else {
                                        source.label()
                                    }
                                )),
                        ),
                )
                .child(div().flex_1().min_h_0().overflow_hidden().child(rows))
                .into_any_element();
        }

        if self.discover_rows.is_empty() {
            let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
            if self.shows_rust_index(tab) {
                return self.render_rust_empty(tab, query, p, cx);
            }
            let live_query = matches!(tab, 0 | 1 | 2 | 3 | 4) && !query.trim().is_empty();
            let (title, subtitle, icon_name) = if live_query {
                if let Some(err) = self.live_search.error.clone() {
                    (
                        format!("Could not search {}", source.label()),
                        err,
                        "cloud_off",
                    )
                } else {
                    (
                        format!("No matches for \u{201c}{}\u{201d}", query.trim()),
                        format!(
                            "{} returned no {} matching that search. Try different words or another source.",
                            source.label(),
                            DISCOVER_TABS[tab].0.to_lowercase()
                        ),
                        "search_off",
                    )
                }
            } else if !query.trim().is_empty() {
                (
                    format!("No matches for \u{201c}{}\u{201d}", query.trim()),
                    format!(
                        "Nothing in the cached {} {} list matched. Try another search or source.",
                        source.label(),
                        DISCOVER_TABS[tab].0.to_lowercase()
                    ),
                    "search_off",
                )
            } else if !self.fetch_errors.is_empty() && !loading {
                (
                    format!("Could not load {}", DISCOVER_TABS[tab].0),
                    self.fetch_errors
                        .last()
                        .cloned()
                        .unwrap_or_else(|| "Network unavailable.".into()),
                    "cloud_off",
                )
            } else {
                (
                    format!("No {} cached yet", DISCOVER_TABS[tab].0),
                    "Pull data from the catalog or try the other source.".into(),
                    "search_off",
                )
            };
            let retry_view = view.clone();
            let retry_live = live_query;
            let retry_label = if live_query {
                "Try again"
            } else {
                "Fetch again"
            };
            let retry_btn = material_button("java-discover-retry", ButtonVariant::Tonal)
                .button_size(ButtonSize::Medium)
                .icon(button_icon("refresh"))
                .child(retry_label)
                .on_click(move |_, _, cx| {
                    let _ = retry_view.update(cx, |this, cx| {
                        if retry_live {
                            this.live_search.reset();
                            this.discover_items_dirty = true;
                            cx.notify();
                        } else {
                            this.retry_fetch(cx);
                        }
                    });
                });
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(p)
                .child(
                    MaterialCard::new("java-discover-empty", CardVariant::Filled)
                        .rounded(sx(28.0))
                        .child(
                            div().p(rem(28.0)).child(
                                // One shared empty-state anatomy (the GUI lib's):
                                // icon + title + supporting body, then the retry.
                                empty_state(icon_name, &title, &subtitle)
                                    .child(div().h(sx(10.0)))
                                    .child(retry_btn),
                            ),
                        ),
                )
                .into_any_element();
        }

        // Virtualized list: `uniform_list` lays out and paints only the rows
        // the user can actually see (SUPER CHECK). Row models carry resolved
        // icon paths, so a visible row does no icon work on the paint path.
        // The pane wrapper glides the wheel (smooth scrolling) and keys the
        // list's scroll handle.
        let row_count = self.discover_rows.len();
        let rows = uniform_list(
            "java-discover-list",
            row_count,
            cx.processor(
                move |this: &mut JavaClientView,
                      range: Range<usize>,
                      _window: &mut Window,
                      _cx: &mut Context<JavaClientView>| {
                    let view = _cx.entity().downgrade();
                    let now = this.now_ms();
                    let install_bounds = Arc::clone(&this.catalog_install_bounds);
                    range
                        .map(|index| {
                            let row = this.discover_rows[index].clone();
                            let (raw_p, _eased_p) = this.content_anim_progress(now, index);
                            let opacity = raw_p.clamp(0.0, 1.0);
                            div()
                                .opacity(opacity)
                                // uniform_list rows have no gap support, so
                                // the M3 lists-spec sliver between the rows'
                                // own containers is baked into each row's
                                // height: card 150 + 4px gap (tokens::
                                // LIST_ROW_GAP), the same separated-
                                // container look as every other list.
                                .h(sx(154.0))
                                .child(catalog_card(&row, index, view.clone(), &install_bounds))
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        );
        smooth_scroll_virtual("java-discover-list", rows)
        // The gap between virtual rows is baked into each card's fixed
        // height (uniform lists do not support row gaps).
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    /// What a tab FTB cannot serve shows in place of results: the note that
    /// FTB publishes modpacks only, and the way to its modpacks. The note
    /// enters on the bouncy spring — a fade with a 10px rise — and its id
    /// carries the tab, so a switch between two such tabs plays it again.
    fn render_ftb_modpacks_only(&self, tab: usize, cx: &mut Context<Self>) -> AnyElement {
        let browse = material_button("java-discover-ftb-modpacks", ButtonVariant::Tonal)
            .button_size(ButtonSize::Medium)
            .icon(button_icon("inventory_2"))
            .child("Browse FTB modpacks")
            .on_click(cx.listener(|this, _, _, cx| this.show_discover_tab(0, cx)));
        let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let enter = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div().with_animation(
                    ("java-discover-ftb-only-enter", tab),
                    enter,
                    move |el, delta| {
                        // The rise is a paint offset, so the centered card
                        // really travels 10px (a margin would re-center it
                        // into half that), and it is left unclamped: the
                        // bouncy curve goes a touch past its rest and
                        // settles back.
                        el.opacity(delta.clamp(0.0, 1.0))
                            .relative()
                            .top(sx(10.0 * (1.0 - delta)))
                    },
                )
                .child(
                    MaterialCard::new("java-discover-ftb-only", CardVariant::Filled)
                        .rounded(sx(28.0))
                        .child(div().p(rem(28.0)).child(
                            empty_state(
                                "inventory_2",
                                "FTB publishes modpacks only.",
                                "Mods, resource packs, data packs and shaders are on Modrinth and \
                                 CurseForge.",
                            )
                            .child(div().h(sx(10.0)))
                            .child(browse),
                        )),
                ),
            )
            .into_any_element()
    }

    fn render_discover(
        &mut self,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = self.ensure_discover_search(window, cx);
        let p = self.entrance_hero.sample(now_ms).clamp(0.0, 1.0);
        let view = cx.entity().downgrade();

        let source = self.catalog_source();
        let tab = self.discover_tab.min(DISCOVER_TABS.len() - 1);
        let sort_idx = self.discover_sort;
        let view_count = self.discover_view;
        let query = self.discover_filtered_query.clone();
        let kind = match tab {
            0 => Some(CatalogKind::Modpack),
            1 => Some(CatalogKind::Mod),
            2 => Some(CatalogKind::ResourcePack),
            3 => Some(CatalogKind::DataPack),
            4 => Some(CatalogKind::Shader),
            _ => None,
        };
        let rust_kind = kind.filter(|_| self.shows_rust_index(tab));
        // FTB publishes modpacks only: its other tabs show a note instead
        // of results, and ask nothing of the search worker.
        let ftb_only = source == CatalogSource::Ftb && kind != Some(CatalogKind::Modpack);
        let live_active =
            kind.is_some() && rust_kind.is_none() && !ftb_only && !query.trim().is_empty();
        if let Some(k) = kind {
            if live_active {
                self.ensure_live_search(source, k, &query, cx);
            }
        }
        if let Some(k) = rust_kind {
            self.ensure_rust_rows(k, &query, view_count, cx);
        } else {
            if source == CatalogSource::Ftb && query.trim().is_empty() {
                self.ensure_ftb_index_in_memory(cx);
            }
            self.ensure_discover_items(source, kind, &query, sort_idx, view_count);
        }
        let loading = match rust_kind {
            Some(_) => self.rust_content.loading,
            None => {
                kind.map(|k| self.loading_for(source, k)).unwrap_or(false)
                    || (live_active && self.live_search.loading)
            }
        };
        let total = self.discover_total;

        let heading = match tab {
            0 => "Discover modpacks".to_string(),
            1 => "Discover mods".to_string(),
            _ => format!("Discover {}", DISCOVER_TABS[tab].0.to_lowercase()),
        };

        // ── Header row: title block + result count ─────────────────────────
        let is_placeholder = rust_kind.is_some() && !self.rust_content.provider.is_available();
        let result_count = match kind {
            _ if is_placeholder => String::new(),
            // FTB's index holds packs and nothing else.
            Some(_) if source == CatalogSource::Ftb => format!("{total} packs"),
            Some(_) => format!("{total} projects"),
            None => "No feed yet".to_string(),
        };
        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(rem(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(sx(2.0))
                    .child(
                        m3_type(div(), TypeRole::HeadlineSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(heading),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(match self.engine {
                                Engine::Java => {
                                    "Browse mods, modpacks, resource packs, data packs and shaders \
                                     from Modrinth, CurseForge & FTB"
                                }
                                Engine::Rust => {
                                    "Browse mods, modpacks and shaders from Horizon, resource packs \
                                     and data packs from Modrinth & CurseForge"
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    // m3/5: reserved spinner slot so the count label never
                    // shifts when loading starts/stops. FTB's first index
                    // says so in the list itself — its loading row turns the
                    // M3E indicator over the skeleton cards.
                    .child(
                        div()
                            .size(sx(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(loading, |el| {
                                el.child(role_icon("sync", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            }),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(result_count),
                    ),
            );

        // ── Search row: full-width search + source switch ──────────────────
        // Picture 8: the Modrinth / CurseForge pills ride the SAME
        // connected segmented strip the Instance menu's tabs wear (the
        // newer badge), not the old loose filter chips. Java's strip has a
        // third segment, FTB, and its indicator travels to it as to the
        // other two; the Rust client's packs come from the first two alone.
        let java = self.engine == Engine::Java;
        let source_switch = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(8.0))
            .flex_shrink_0()
            .child({
                let view_source = view.clone();
                let strip = ConnectedButtonGroup::new("java-discover-source", "Catalog source");
                let strip = if java {
                    strip
                        .options([
                            ("modrinth", "Modrinth"),
                            ("curseforge", "CurseForge"),
                            ("ftb", "FTB"),
                        ])
                        .icon("ftb", button_icon("local_fire_department"))
                } else {
                    strip.options([("modrinth", "Modrinth"), ("curseforge", "CurseForge")])
                };
                strip
                    .icon("modrinth", button_icon("public"))
                    .icon("curseforge", button_icon("whatshot"))
                    // A source the strip does not show (ATLauncher,
                    // Technic) highlights no segment — the dropdown
                    // beside the strip names it instead.
                    .selected(match source {
                        CatalogSource::Ftb if java => "ftb",
                        CatalogSource::CurseForge => "curseforge",
                        CatalogSource::AtLauncher if java => "atlauncher",
                        CatalogSource::Technic if java => "technic",
                        _ => "modrinth",
                    })
                    .segmented()
                    .on_change(move |value, _window, cx| {
                        let picked = match value.as_ref() {
                            "curseforge" => CatalogSource::CurseForge,
                            "ftb" => CatalogSource::Ftb,
                            _ => CatalogSource::Modrinth,
                        };
                        let _ = view_source.update(cx, |this, cx| {
                            if this.catalog_source() != picked {
                                this.set_catalog_source(picked);
                                this.discover_items_dirty = true;
                                let now = this.now_ms();
                                this.note_content_changed(now);
                                cx.notify();
                            }
                        });
                    })
            });

        // ── The extra sources: a dropdown beside the strip ───────────────
        // The three strip sources stay one click away; ATLauncher and
        // Technic (and the three again) live behind one menu, like the
        // sort and view pickers below them.
        let source_more = if java {
            let labels = ["Modrinth", "CurseForge", "FTB", "ATLauncher", "Technic"];
            let active = match source {
                CatalogSource::Modrinth => 0,
                CatalogSource::CurseForge => 1,
                CatalogSource::Ftb => 2,
                CatalogSource::AtLauncher => 3,
                CatalogSource::Technic => 4,
            };
            self.suck_select(
                Self::DISCOVER_SOURCE_MENU,
                "Source",
                "apps",
                source.label(),
                &labels,
                active,
                cx,
                |this, idx, _window, cx| {
                    let picked = match idx {
                        0 => CatalogSource::Modrinth,
                        1 => CatalogSource::CurseForge,
                        2 => CatalogSource::Ftb,
                        3 => CatalogSource::AtLauncher,
                        _ => CatalogSource::Technic,
                    };
                    if this.catalog_source() != picked {
                        this.set_catalog_source(picked);
                        this.discover_items_dirty = true;
                        let now = this.now_ms();
                        this.note_content_changed(now);
                        cx.notify();
                    }
                },
            )
            .into_any_element()
        } else {
            div().into_any_element()
        };

        let source_switch = source_switch.child(source_more);

        // The search label follows the active tab, so Data Packs (and the
        // rest) stop introducing themselves as "modpacks and mods".
        let search_label = match tab {
            0 => "Search modpacks",
            1 => "Search mods",
            2 => "Search resource packs",
            3 => "Search data packs",
            _ => "Search shaders",
        };
        let search_field = div().flex_1().min_w_0().child(
            TextField::new("java-discover-search", &search)
                .label(search_label)
                .w_full()
                .leading_icon(role_icon("search", 22.0, ColorRole::ON_SURFACE_VARIANT))
                .variant(TextFieldVariant::Outlined)
                .shape(TextFieldShape::Rounded),
        );

        let search_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .child(search_field)
            .child(match rust_kind {
                Some(_) => self.rust_source_switch(cx),
                None => source_switch.into_any_element(),
            });

        // ── Category tabs: the newer badge from the Instance menu ──────────
        // Pictures 3 + 4: the loose chip row is replaced by the ONE
        // connected segmented strip (--|--|--|--) the Instance page's
        // Mods / Screenshots / … tabs wear — persistent icons, radio
        // semantics, edge-to-edge fill. ("Servers" is gone: neither
        // provider publishes a servers class.)
        let tabs_shelf = {
            let view_tab = view.clone();
            let mut group = ConnectedButtonGroup::new(
                "java-discover-tabs",
                "Discover categories",
            )
            .options(
                DISCOVER_TABS
                    .iter()
                    .enumerate()
                    .map(|(i, (label, _))| (SharedString::from(i.to_string()), *label)),
            )
            .selected(SharedString::from(tab.to_string()))
            .segmented()
            .on_change(move |value: &SharedString, _window, cx| {
                let picked = value.as_ref();
                let _ = view_tab.update(cx, |this, cx| {
                    if let Ok(i) = picked.parse::<usize>() {
                        this.show_discover_tab(i, cx);
                    }
                });
            });
            for (i, (_, icon_name)) in DISCOVER_TABS.iter().enumerate() {
                group = group.icon(SharedString::from(i.to_string()), button_icon(icon_name));
            }
            div()
                .id("java-discover-tabs-scroll")
                .w_full()
                .flex()
                .overflow_x_scroll()
                .flex_row()
                .items_center()
                .pb(rem(2.0))
                .child(group)
        };

        // ── Controls row: real dropdown menus for sort + view ─────────────
        let sort_label = SORT_LABELS[sort_idx.min(SORT_LABELS.len() - 1)];
        // Both grow out of their triggers (`suck_menu`), on the lib's
        // `menu_select` anatomy.
        let sort_popup = self.suck_select(
            Self::DISCOVER_SORT_MENU,
            "Sort by",
            "sort",
            sort_label,
            &SORT_LABELS,
            sort_idx,
            cx,
            |this, idx, _window, cx| {
                if this.discover_sort != idx {
                    this.discover_sort = idx;
                    this.discover_items_dirty = true;
                    let now = this.now_ms();
                    this.note_content_changed(now);
                    cx.notify();
                }
            },
        );

        // A view count of 0 renders every fetched project ("Unlimited") —
        // the list is virtualized, so it costs nothing extra.
        let view_options: [(usize, &str); 4] =
            [(30, "30"), (60, "60"), (100, "100"), (0, "Unlimited")];
        let view_label = view_options
            .iter()
            .find(|(count, _)| *count == view_count)
            .map(|(_, label)| *label)
            .unwrap_or("30");
        let view_active = view_options
            .iter()
            .position(|(count, _)| *count == view_count)
            .unwrap_or(0);
        let view_labels: Vec<&str> = view_options.iter().map(|(_, l)| *l).collect();
        let view_popup = self.suck_select(
            Self::DISCOVER_VIEW_MENU,
            "View",
            "grid_view",
            view_label,
            &view_labels,
            view_active,
            cx,
            move |this, idx, _window, cx| {
                let picked = view_options[idx].0;
                if this.discover_view != picked {
                    this.discover_view = picked;
                    this.discover_items_dirty = true;
                    let now = this.now_ms();
                    this.note_content_changed(now);
                    cx.notify();
                }
            },
        );

        let controls = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(rem(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(match rust_kind {
                        Some(k) => self.rust_filters(k, cx),
                        None => sort_popup.into_any_element(),
                    })
                    .child(view_popup),
            );

        let mut content = div().flex_1().min_h_0().flex().flex_col().gap(rem(10.0));
        if rust_kind.is_some() {
            content = content.children(self.rust_offline_notice(cx));
        }
        content =
            content.child(self.render_discover_list(now_ms, loading, &query, source, tab, cx));

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .px(rem(24.0))
                    .pt(rem(20.0))
                    .gap(rem(12.0))
                    .child(
                        div()
                            .opacity((0.35 + 0.65 * p).clamp(0.0, 1.0))
                            .child(header),
                    )
                    .child(search_row)
                    .child(tabs_shelf)
                    .when(!is_placeholder, |el| el.child(controls))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_placeholder_tab(
        &mut self,
        now_ms: f64,
        title: &str,
        subtitle: &str,
        icon_name: &str,
        now: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = cx;
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        // Same page anatomy as the other tabs: header row (title + support
        // line) top-left, then the empty-state icon centered in the
        // remaining space — instead of a lone floating card with the text
        // repeated twice.
        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(rem(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(sx(2.0))
                    .child(
                        m3_type(div(), TypeRole::HeadlineSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(title.to_string()),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(subtitle.to_string()),
                    ),
            );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(color(ColorRole::SURFACE))
            // Same page padding as Discover/Skins.
            .px(rem(24.0))
            .pt(rem(20.0))
            .gap(rem(12.0))
            .child(
                div()
                    .opacity((0.35 + 0.65 * p).clamp(0.0, 1.0))
                    .child(header),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div().opacity(p).mt(sx(12.0 * (1.0 - p))).child(
                            MaterialCard::new(
                                format!("java-placeholder-{now}"),
                                CardVariant::Filled,
                            )
                            .rounded(sx(28.0))
                            .child(
                                div().p(rem(28.0)).child(
                                    div()
                                        .size(sx(64.0))
                                        .rounded(sx(22.0))
                                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(role_icon(
                                            icon_name,
                                            32.0,
                                            ColorRole::ON_SECONDARY_CONTAINER,
                                        )),
                                ),
                            ),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl JavaClientView {
    /// The top-left notification overlay: the stack of live notices, on
    /// top of every page and dialog. Each card slides in from the left on
    /// the bouncy spring, follows an in-progress swipe, fades as it slides
    /// out, and carries a close button.
    fn render_noti_layer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.notices.is_empty() {
            return div().into_any_element();
        }
        let drag = self.noti_drag;
        let now = self.now_ms();
        let mut stack = div()
            .absolute()
            .top(sx(12.0))
            .left(sx(12.0))
            .flex()
            .flex_col()
            .gap(sx(8.0));
            // The layer is sized by its cards — it never covers the app
            // below, so clicks pass through everywhere except the toasts.

        for noti in self.notices.clone() {
            let role_bg = if noti.is_error {
                ColorRole::ERROR_CONTAINER
            } else {
                ColorRole::SECONDARY_CONTAINER
            };
            let role_fg = if noti.is_error {
                ColorRole::ON_ERROR_CONTAINER
            } else {
                ColorRole::ON_SECONDARY_CONTAINER
            };
            let id = noti.id;
            let msg = noti.msg.clone();
            let is_error = noti.is_error;

            // The swipe: the card rides dx while fading with the travel;
            // release past -80px dismisses it (noti_drag_released).
            let (dx, opacity) = match drag {
                Some(d) if d.id == id => (d.dx, (1.0 + d.dx / 120.0).clamp(0.15, 1.0)),
                _ => (0.0, 1.0),
            };
            // The auto-dismiss fade: successes melt away over their last
            // 500 ms so the removal is seen, never a snap.
            let fade = if noti.is_error {
                1.0
            } else {
                let age = now - noti.born_ms;
                let remaining = (6_000.0 - age) as f32;
                (remaining / 500.0).clamp(0.0, 1.0)
            };

            // The entrance: slide from the left + fade on the bouncy
            // spring, keyed per notification so it plays once.
            let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
            let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
                .with_easing(folamc_ui_kit::xml::motion::easing(token));
            let anim_id: SharedString = format!("noti-{id}-enter").into();

            stack = stack.child(
                div()
                    // The swipe offset + fade ride OUTSIDE the entrance
                    // animation (AnimationElement takes no static styles).
                    .ml(px(dx))
                    .opacity(opacity * fade)
                    .w(sx(360.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.noti_drag = Some(NotiDrag {
                                id,
                                press_x: f32::from(ev.position.x),
                                dx: 0.0,
                            });
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .with_animation(anim_id, anim, move |el, delta| {
                                let d = delta.clamp(0.0, 1.0);
                                el.ml(sx(-24.0 * (1.0 - d)))
                                    .opacity(d.clamp(0.0, 1.0) * 0.98)
                            })
                            .child(
                        MaterialCard::new(SharedString::from(format!("java-noti-{id}")), CardVariant::Filled)
                            .rounded(sx(16.0))
                            .w_full()
                            .shadow_lg()
                            .child(
                                div()
                                    .w_full()
                                    .px(rem(12.0))
                                    .py(sx(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(rem(8.0))
                                    .child(
                                        div()
                                            .size(sx(24.0))
                                            .rounded_full()
                                            .bg(color(role_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(role_icon(
                                                if is_error { "error" } else { "check" },
                                                15.0,
                                                role_fg,
                                            )),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            m3_type(div(), TypeRole::LabelLarge)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(msg),
                                        ),
                                    )
                                    .child(
                                        IconButton::new(
                                            SharedString::from(format!("java-noti-close-{id}")),
                                            button_icon("close"),
                                            "Dismiss notification",
                                        )
                                        .button_size(ButtonSize::Small)
                                        .on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.notices.retain(|n| n.id != id);
                                                this.noti_drag = None;
                                                cx.notify();
                                            },
                                        )),
                                    ),
                            ),
                            ),
                    ),
            );
        }
        stack.into_any_element()
    }

}

impl Render for JavaClientView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // First, before any spring is retargeted this frame.
        set_reduce_motion(cx.reduce_motion());
        let now_ms = self.now_ms();

        let animating = self.tick_motions(now_ms) | self.tick_ui_scale(now_ms, window, cx);
        // What this frame shows of the console on screen; the slow clock
        // compares the next line against it. A game running behind another
        // tab, or with a quiet console, costs no frames at all.
        self.console_seen = self.console_revision();
        let rust_job_live = self.tick_rust_job(cx);
        let job_live = self.tick_modpack_job(now_ms);
        // The launching popup's indicators (the spinning circular ring +
        // the travelling linear bar) animate while it is open.
        let launch_live = self.launches.is_open();
        // Video 7 ("loading circle doesn't load"): the mod page's loading
        // circle is the real animated M3E indicator — it only spins while
        // frames keep coming, so a loading mod page (or its update check)
        // keeps the loop alive too.
        let mod_page_live = (self.mod_page.motion.open && self.mod_page.files.is_none()
            && self.mod_page.error.is_none())
            || self.mod_page.busy.is_some()
            || self.update_check.checking
            || self.update_check.busy_file.is_some();
        // A Discover fetch in flight also spins the list's loading
        // circle (the same animated indicator).
        let discover_live = self.selected_nav == 2
            && match self.discover_tab.min(DISCOVER_TABS.len() - 1) {
                0 | 1 | 2 | 3 | 4 => {
                    let kind = match self.discover_tab.min(DISCOVER_TABS.len() - 1) {
                        0 => CatalogKind::Modpack,
                        1 => CatalogKind::Mod,
                        2 => CatalogKind::ResourcePack,
                        3 => CatalogKind::DataPack,
                        _ => CatalogKind::Shader,
                    };
                    self.catalog
                        .items(self.catalog_source(), kind)
                        .is_empty()
                        && self.loading_for(self.catalog_source(), kind)
                }
                _ => false,
            };
        // A success notification inside its fade-out window keeps frames
        // coming so the melt-away is actually animated.
        let noti_fading = self
            .notices
            .iter()
            .any(|n| !n.is_error && now_ms - n.born_ms > 5_400.0);
        // Settings ▸ Update animates on its own clock: the wavy check bar
        // runs while a check is in flight, and the "Update source" line
        // slides in for a moment after the channel switched — both are
        // time-driven, so they need frames for exactly those windows.
        let update_live = self.settings.motion.open
            && (self.settings.update.checking
                || (self.settings.update.source_switched_ms > 0.0
                    && now_ms - self.settings.update.source_switched_ms < 600.0));
        // The update popup animates on its own clock: the running line
        // runs while a check is in flight and the pages' entrances play
        // for a moment after each page change.
        let update_popup_live = self.update_popup.motion.open
            && (self.update_popup.page == update_popup::Page::Checking
                || now_ms - self.update_popup.entered_ms < 900.0
                // The notes slide-over's running line while patches.md
                // downloads, and its own entrance.
                || self.update_popup.notes.as_ref().is_some_and(|notes| notes.loading)
                || self
                    .update_popup
                    .notes
                    .as_ref()
                    .is_some_and(|notes| now_ms - notes.opened_ms < 900.0)
                // The notes slide-over on its way out.
                || self
                    .update_popup
                    .notes_closing_ms
                    .is_some_and(|since| now_ms - since < update_popup::NOTES_EXIT_MS as f64)
                // The download page's live byte counts.
                || matches!(
                    self.update_popup.download,
                    update_popup::DownloadState::Running { .. }
                )
                // The Refresh arrow's spin and its ease to a stop.
                || self.update_popup.refresh_spin.moving(now_ms));
        // The Icon editor's preview growing in on open.
        let icon_editor_live = self.dialogs.icon_editor_open
            && now_ms - self.dialogs.icon_editor_opened_ms < 700.0;
        // A group folder opening or closing on the Instances tab.
        let groups_live = self
            .group_reveals
            .values()
            .any(|reveal| !reveal.is_settled());
        if animating
            || rust_job_live
            || job_live
            || launch_live
            || mod_page_live
            || self.rust_content.is_live()
            || discover_live
            || noti_fading
            || update_live
            || update_popup_live
            || groups_live
            || icon_editor_live
        {
            window.request_animation_frame();
            cx.notify();
        }

        // QoL: keep the client root focused so the `n` quick-create binding
        // works, but never steal focus from inner inputs or open dialogs
        // (their focus handles live inside this tree, so `contains_focused`
        // covers them).
        if !self.focus_handle.contains_focused(window, cx) {
            window.focus(&self.focus_handle, cx);
        }

        // Video 2 / picture 3: Settings, the fullscreen version picker and
        // the fullscreen Console open as their OWN UI — the launcher page
        // underneath is destroyed (not just covered), so nothing behind
        // the page can be clicked or scrolled. This is the "Create
        // instance was still clickable inside Settings" bug: the split
        // button and every dropdown menu used to stay mounted under the
        // page, and pointer events fell through to them. When they close,
        // the launcher UI mounts right back.
        let settings_up = self.settings.motion.open;
        // The version picker and the fullscreen console take the window whole.
        let fullscreen_page = self.dialogs.version_picker_open
            || (self.console_fullscreen && self.open_instance.is_some());
        // A page has the window: the launcher page's own layers — its
        // overlays (context menus, group dialogs, drag ghosts) and the
        // gallery viewer — stay away until it has gone, Settings' exit
        // included: they paint above a page and would land on top of it.
        // (A Discover project's popup and the Update popup are not pages:
        // the launcher stays mounted under those.)
        let page_up = settings_up || fullscreen_page;
        // The launcher chrome itself waits only while Settings comes in
        // and sits: on its way out (`closing`) the launcher is already
        // mounted under the page, so the page slides off the launcher
        // itself and not off a blank surface that the launcher then pops
        // into — the page takes every click until it has gone
        // (`page::frame` occludes).
        let chrome_destroyed =
            (settings_up && !self.settings.motion.closing) || fullscreen_page;
        // The center pane's entrance belongs to a navigation — the tab, its
        // open instance or its open server changing — and not to the
        // launcher mounting again after a page had it unmounted: the pane
        // is then simply there (see `nav_transition`).
        if chrome_destroyed {
            self.nav_shown = None;
        } else {
            let shown = NavShown {
                tab: self.selected_nav,
                instance: self.open_instance.is_some(),
                server: self.open_server.is_some(),
            };
            if self.nav_shown.is_some_and(|last| last != shown) {
                self.nav_enter = true;
            } else if self.nav_shown.is_none() {
                self.nav_enter = false;
            }
            self.nav_shown = Some(shown);
        }
        let nav_enter = self.nav_enter;
        let (topbar, rail, center): (AnyElement, AnyElement, AnyElement) = if chrome_destroyed {
            (
                div().into_any_element(),
                div().into_any_element(),
                div().into_any_element(),
            )
        } else {
            let topbar_el = div().child(self.render_topbar(cx)).into_any_element();
            let rail_el = div()
                .h_full()
                .debug_selector(|| "java-client-rail".into())
                .child(self.render_rail(cx));
            (
                topbar_el.into_any_element(),
                rail_el.into_any_element(),
                match self.selected_nav {
                    0 => self.render_home(now_ms, cx),
                    1 => {
                        // The Instances tab hosts both the group list and (when a
                        // tile was clicked) the instance details view (plan §6).
                        // The swap rides a shared-axis slide (open: from the right,
                        // back: from the left) instead of a hard cut.
                        if self.open_instance.is_some() {
                            nav_transition(
                                "java-details-nav",
                                self.render_instance_details(now_ms, cx),
                                1.0,
                                nav_enter,
                            )
                        } else {
                            nav_transition(
                                "java-instances-nav",
                                self.render_instances_tab(now_ms, cx),
                                -1.0,
                                nav_enter,
                            )
                        }
                    }
                    2 => self.render_discover(now_ms, window, cx),
                    3 => self.render_skins_tab(now_ms, window, cx),
                    gallery::GALLERY_NAV => self.render_gallery_tab(),
                    5 => {
                        if self.open_server.is_some() {
                            nav_transition(
                                "java-server-host-nav",
                                self.render_server_host_view(now_ms, window, cx),
                                1.0,
                                nav_enter,
                            )
                        } else {
                            nav_transition(
                                "java-servers-nav",
                                self.render_servers_tab(now_ms, window, cx),
                                -1.0,
                                nav_enter,
                            )
                        }
                    }
                    _ => self.render_placeholder_tab(
                        now_ms,
                        "Servers",
                        "Saved multiplayer servers will show up here.",
                        "dns",
                        "servers",
                        cx,
                    ),
                }
                .into_any_element(),
            )
        };

        // perf/2: build each dialog tree only while it is open — previously all
        // three were built every frame even when hidden (the icon editor alone
        // builds 36 tiles per frame).
        //
        // The fullscreen game-version picker comes from the create dialog, but
        // MaterialDialog's modal layer always paints ABOVE normal content —
        // so the picker would end up BEHIND the dialog it was opened from
        // (picture 5). While the picker is open the create dialog is simply
        // not mounted; when the picker closes, the dialog is right back. The
        // §3.1 destination dialog mounts the same way (it sits on top of
        // the create flow and must not fight it for the modal layer).
        // The §3.1 destination dialog is different: it is this same window
        // in its other shape, so the Create instance dialog stays mounted
        // under it — while the window travels its layer keeps the scrim and
        // the window carries the dialog, and at the travel's end the layer
        // draws it faded out (mounted is not visible).
        // The Create server wizard is a layer of the client's root, like every
        // other: mounted from inside the Servers tab it was drawn at the tab's
        // origin, not the window's (`render_server_wizard_layer`). It belongs
        // to the launcher page, and stays away while a page has the window.
        let server_wizard = if chrome_destroyed {
            div().into_any_element()
        } else {
            self.render_server_wizard_layer(window, cx)
        };
        let create_dialog = if self.dialogs.create_dialog_shown() {
            self.render_create_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let import_dialog = if self.dialogs.import_open {
            self.render_import_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // The Icon editor mounts when it opens and leaves once its window
        // has shrunk back into the Create dialog's icon (`closing`): while
        // it travels, the window carries it (`container_transform`).
        let icon_editor_dialog = if self.dialogs.icon_editor_shown() {
            self.render_icon_editor_dialog(window, cx)
        } else {
            div().into_any_element()
        };
        // Fullscreen version picker: covers every other layer while open.
        let version_picker = if self.dialogs.version_picker_open {
            self.render_version_picker(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // Fullscreen Settings page: mounts between the client content and
        // the dialogs, so the account manager (opened from Settings ▸ Account)
        // still paints above it.
        let settings_page = if self.settings.motion.open {
            self.render_settings(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // The Settings page's body mounts on the frame after its shell
        // (see `SettingsState::body_mounted`): the page built above is the
        // first frame's, so the body is due from the next frame on — which
        // the page's entrance keeps asking for.
        if self.settings.motion.open && !self.settings.body_mounted {
            self.settings.body_mounted = true;
        }
        // The Update popup (Settings ▸ Update — "Check for updates"): a
        // popup over the launcher, mounted after the Settings page so it
        // paints above the page it was opened from — neither unmounts.
        let update_popup = if self.update_popup.motion.open {
            self.render_update_popup(window, cx)
        } else {
            div().into_any_element()
        };
        // A Discover project's popup, opened by a card's Install button:
        // mounted from the first frame of its travel out of the button until
        // the travel back has settled (`modpage.rs`), over the launcher,
        // which stays mounted beneath it.
        let mod_page = if self.mod_page.motion.open {
            self.render_mod_page(window, cx)
        } else {
            div().into_any_element()
        };
        // The Console tab's fullscreen page (the console header's
        // fullscreen button): mounted in flow as the client's own UI —
        // the chrome above was unmounted — still under the dialogs (the
        // launching popup keeps painting above it).
        let console_fullscreen = if self.console_fullscreen && self.open_instance.is_some() {
            self.render_console_fullscreen(cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let gallery_viewer = if self.selected_nav == gallery::GALLERY_NAV && !page_up {
            self.gallery
                .update(cx, |gallery, cx| gallery.render_viewer(window, cx))
        } else {
            None
        };
        // Decided here, not in the key listener: a dialog's own Escape has
        // already closed it by the time the key reaches the root.
        let gallery_has_escape = self.selected_nav == gallery::GALLERY_NAV
            && !page_up
            && !self.dialogs.create_open
            && !self.dialogs.import_open
            && !self.dialogs.icon_editor_shown()
            && !self.dialogs.add_account_open;
        // The Instance Group Select component (modpack_groupselect, §3.1):
        // opens on top of the create flow (which unmounts beneath it) and
        // asks where the new instance should live before completing
        // creation.
        // A Java install keeps running after a switch to Rust; its dialogs
        // wait here until the user is back in Java.
        let shows_java_jobs = self.engine == Engine::Java;
        let destination_dialog = if self.dialogs.group_select.is_open_for(self.engine) {
            self.render_modpack_groupselect(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // The Add-account dialog (Settings ▸ Account ▸ "Add account" menu):
        // hosts the Microsoft / Ely.By / offline sign-in forms.
        let add_account_dialog = if self.dialogs.add_account_open {
            self.render_add_account_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // The "Preparing …" dialog (the create flow's download steps) and
        // the finalize Java picker. The picker mounts above the preparing
        // dialog (it opens only after the flow closes it, so they never
        // compete — but both are modal layers, order matters anyway). The
        // picker stays mounted while it fades out, until its travel settles.
        let preparing_dialog = if shows_java_jobs && self.dialogs.preparing.open {
            self.render_preparing_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let java_picker_dialog = if shows_java_jobs
            && (self.dialogs.java_picker.open || self.travel_mounted("java-picker-dialog"))
        {
            self.render_java_picker_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // The "Launching Minecraft" popup and the visual profile editor
        // (both sit above the client page).
        let launching_dialog = if shows_java_jobs
            && (self.launches.is_open() || self.travel_mounted(launch::LAUNCHING_DIALOG))
        {
            self.render_launching_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let shows_rust_job =
            !shows_java_jobs && self.rust_job.as_ref().is_some_and(RustJob::dialog_shown);
        let rust_job_dialog = if shows_rust_job {
            self.render_rust_job_dialog(window, cx)
        } else {
            div().into_any_element()
        };
        // The Build Status panel is a window of its own, over the menu's
        // layer and beside the menu itself: shown only while the menu is.
        let rust_build_status = if shows_rust_job {
            self.render_rust_build_status(window, cx)
        } else {
            div().into_any_element()
        };
        // The fullscreen build log covers the menu and the panel both.
        let rust_build_log = if shows_rust_job {
            self.render_rust_build_log(window, cx)
        } else {
            div().into_any_element()
        };
        let profile_editor_dialog = if self.profile_editor.motion.open {
            self.render_profile_editor(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let rust_dialogs = self.render_rust_dialogs(window, cx);
        // The Discover mod page (opened by a mod's Install button).
        // The "Mod updates" dialog (the details Mods tab's check).
        let update_check_dialog = if self.update_check.open || self.update_check_leaving() {
            self.render_update_check_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let skin_create_dialog = if self.skin_state.draft.is_some()
            || self.travel_mounted("java-skin-create-dialog")
        {
            self.render_skin_create_dialog(window, cx)
        } else {
            div().into_any_element()
        };
        // The modpack import job + the Export Instance popup.
        let modpack_job_dialog = if shows_java_jobs
            && (self.modpack_job.open || self.travel_mounted(modpack::MODPACK_JOB))
        {
            self.render_modpack_job_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let export_dialog = if self.export_dialog.open {
            self.render_export_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // Confirmation for removing a managed Java from Settings ▸ Java
        // installation. It must paint above the Settings page that opens it.
        let java_remove_dialog = if self.settings.java_remove_confirm.is_some()
            || self.travel_mounted("java-set-manager-remove-dialog")
        {
            self.render_java_remove_dialog(window, cx)
                .into_any_element()
        } else if self.settings.rust.asks_to_remove()
            || self.travel_mounted("java-set-rust-remove-dialog")
        {
            self.render_rust_remove_dialog(window, cx)
        } else {
            div().into_any_element()
        };
        // The "Join the Beta channel?" confirm (Settings ▸ Update — the
        // Get Beta Release switch flipped on). Same layer rule as the
        // remove dialog: it must paint above the Settings page.
        let beta_confirm_dialog = if self.settings.beta_confirm_open
            || self.travel_mounted("java-set-beta-confirm-dialog")
        {
            self.render_beta_confirm_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // The "Leave the Beta channel?" confirm (a Beta build's Get Beta
        // Release switch flipped off — installing the latest Release
        // over this Beta build is a decision, so it asks). Same layer
        // rule as the join dialog above.
        let leave_beta_confirm_dialog = if self.settings.leave_beta_confirm_open
            || self.travel_mounted("java-set-leave-beta-dialog")
        {
            self.render_leave_beta_confirm_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };

        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            // QoL: keyboard surface for the Java client — hosts the `n`
            // quick-create binding (see `CreateInstanceQuick`).
            .track_focus(&self.focus_handle)
            .key_context("JavaClient")
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                this.tile_drag_moved(ev.position, cx);
                if this.banner_hold.is_some() {
                    this.tick_banner_hold(ev.position);
                }
                // The notification swipe rides the same root move feed.
                if this.noti_drag.is_some() {
                    this.noti_drag_moved(f32::from(ev.position.x), cx);
                }
            }))
            // The release can land anywhere — not just over the tile that
            // started the press. Without this window-level mouse-up the
            // drop only registered when the pointer was still over the
            // source card, so dragging into another group "did nothing".
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.tile_drag.is_some() {
                        this.tile_released(cx);
                    }
                    if this.banner_hold.is_some() || this.banner_drag.is_some() {
                        this.banner_released(cx);
                    }
                    if this.noti_drag.is_some() {
                        this.noti_drag_released(cx);
                    }
                }),
            )
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key != "escape" {
                    return;
                }
                // A menu that grew out of its trigger is the topmost thing
                // the client drew, so Escape is its alone: it sinks back
                // into its trigger, and the key stops there — the dialog
                // under it stays open.
                if this.escape_suck_menu(cx) {
                    cx.stop_propagation();
                    return;
                }
                // The fullscreen build log is the topmost of the Rust job's
                // windows: Escape shrinks it back into its button, and the
                // key stops there — the Status Menu under it stays.
                if this.rust_job.as_ref().is_some_and(|job| job.log_full.value > 0.01) {
                    this.close_rust_build_log(cx);
                    cx.stop_propagation();
                    return;
                }
                // The Icon editor is FolaMC's own layer, so Escape is read
                // here: the editor shrinks back into the Create dialog's
                // icon, like its Cancel.
                if this.dialogs.icon_editor_open {
                    this.close_icon_editor(cx);
                } else if this.dialogs.group_select.is_open_for(this.engine) {
                    // Choose a destination is FolaMC's own layer too: Escape
                    // cancels it, as the kit modal's did — never while the
                    // instance is being created.
                    if !this.dialogs.creating {
                        this.close_destination_dialog(cx);
                    }
                } else if this.mod_page.motion.open {
                    // A Discover project's popup is one of these layers as
                    // well: Escape shrinks it back into its Install button,
                    // as its Close does. A version menu it has open takes
                    // the key itself first (key listeners run before the
                    // menu's own binding).
                    let page = &this.mod_page;
                    if !page.gv_menu_open && !page.loader_menu_open && !page.file_menu_open {
                        this.close_mod_page(cx);
                    }
                } else if matches!(this.rust_content.page.as_ref(), Some(page) if page.motion.open)
                {
                    // A Horizon project's popup likewise; its version menu
                    // takes the key itself first.
                    if this.rust_content.page.as_ref().is_none_or(|page| !page.menu_open) {
                        this.close_rust_page(cx);
                    }
                } else if this.profile_editor.motion.open && !this.profile_editor.motion.closing {
                    // The Edit instance dialog is one of these layers too:
                    // Escape shrinks it back into the chevron, as its Cancel
                    // does. A loader menu it has open takes the key itself
                    // first (above).
                    this.close_profile_editor(cx);
                } else if gallery_has_escape {
                    this.gallery
                        .update(cx, |gallery, cx| gallery.escape(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CreateInstanceQuick, _window, cx| {
                if this.gallery.read(cx).viewer_open() {
                    return;
                }
                // Quick-create only when no other dialog is open.
                if !this.dialogs.create_open
                    && !this.dialogs.import_open
                    && !this.dialogs.icon_editor_shown()
                    && !this.dialogs.add_account_open
                    && this.skin_state.draft.is_none()
                    && !this.settings.motion.open
                    && !this.update_popup.motion.open
                    && !this.mod_page.motion.open
                    // …nor under one of the Instances page's dialogs, whose
                    // layers mount above the Create instance dialog's.
                    && !this.instances_dialog_shown()
                {
                    this.open_create_dialog(cx);
                }
            }))
            .child(
                // The client column: top bar over the rail + content row.
                div().size_full().flex().flex_col().child(topbar).child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .child(rail)
                        .child(center),
                ),
            )
            .child(server_wizard)
            .child(settings_page)
            .child(update_popup)
            .child(mod_page)
            .child(console_fullscreen)
            .children(gallery_viewer)
            .child(java_remove_dialog)
            .child(beta_confirm_dialog)
            .child(leave_beta_confirm_dialog)
            .child(add_account_dialog)
            .child(create_dialog)
            .child(destination_dialog)
            .child(import_dialog)
            .child(icon_editor_dialog)
            .child(preparing_dialog)
            .child(java_picker_dialog)
            .child(launching_dialog)
            .child(rust_job_dialog)
            .child(rust_build_status)
            .child(rust_build_log)
            .child(profile_editor_dialog)
            .children(rust_dialogs)
            .child(update_check_dialog)
            .child(modpack_job_dialog)
            .child(export_dialog)
            .child(skin_create_dialog)
            .child(if page_up {
                // The overlays belong to the launcher page (context menus,
                // group dialogs, drag ghosts) — destroyed with it.
                div().into_any_element()
            } else {
                self.render_instance_overlays(window, cx)
            })
            .child(version_picker)
            // The menus that grow out of their triggers: above every dialog
            // (one may open from inside one), under the notifications.
            .children(self.render_suck_layers(window, cx))
            // Video 7: the notification stack — on top of EVERYTHING (the
            // fullscreen picker included), pinned to the window's top-left
            // corner, slide-in + swipe/fade-away per card.
            .child(self.render_noti_layer(cx))
    }
}

impl Drop for JavaClientView {
    fn drop(&mut self) {
        if let Some(job) = &self.rust_job {
            job.link.cancel();
        }
        // The console dies with the launcher, so let the server save now.
        if let Some(proc) = self.server_proc.as_mut() {
            proc.request_stop();
        }
        // SUPER CHECK (thread leak): the icon workers block on the queue
        // condvar; wake them so they observe the shutdown flag and exit.
        self.icon_shutdown
            .store(true, std::sync::atomic::Ordering::Release);
        if let Ok(guard) = self.icon_queue.0.lock() {
            drop(guard);
        }
        self.icon_queue.1.notify_all();
    }
}

#[cfg(test)]
mod reduce_motion_tests {
    // No `use super::*` — see version.rs for why.
    use super::{set_reduce_motion, M3Motion};

    /// With reduced motion on, a spring rests on its new target the moment
    /// it is retargeted; with it off, it travels.
    #[test]
    fn a_spring_lands_at_once_under_reduced_motion() {
        set_reduce_motion(true);
        let mut motion = M3Motion::bouncy(0.0, 0.0);
        motion.set_target(1.0, 16.0);
        assert!(motion.is_settled(), "no travel to wait for");
        assert_eq!(motion.sample(16.0), 1.0, "already at the target");
        assert_eq!(motion.sample(10_000.0), 1.0, "and it stays there");
        motion.set_target(0.0, 20_000.0);
        assert!(motion.is_settled());
        assert_eq!(motion.sample(20_000.0), 0.0);
        set_reduce_motion(false);
        let mut motion = M3Motion::bouncy(0.0, 0.0);
        motion.set_target(1.0, 0.0);
        assert!(!motion.is_settled(), "with motion on, the spring travels");
        assert_eq!(motion.sample(0.0), 0.0, "from where it was");
    }

    /// A popup going home moves on its first frame. A spring leaving rest
    /// has moved 4 % after one frame and 30 % after 50 ms; sent with
    /// `depart` it has moved about a sixth and a half, and lands sooner —
    /// with the same small bounce past the control, not a lurch. It comes
    /// to rest at about 565 ms (sampled every millisecond): the bounce is
    /// over by 180 ms, but the bouncy spring's tail is still 0.55 % from
    /// home and moving at 1.8 % of the way per second at 400 ms, well
    /// outside `sample`'s rest thresholds (0.08 % and 0.8 % per second), so
    /// the test samples on past that to a bound the spring must rest
    /// within.
    #[test]
    fn the_way_back_starts_at_once() {
        set_reduce_motion(false);
        let mut eased = M3Motion::bouncy(1.0, 0.0);
        eased.set_target(0.0, 0.0);
        let mut pushed = M3Motion::bouncy(1.0, 0.0);
        pushed.depart(0.0, 0.0);
        let frame = 16.0;
        assert!(pushed.sample(frame) < eased.sample(frame) - 0.08);
        let (eased_50, pushed_50) = (eased.sample(50.0), pushed.sample(50.0));
        assert!(eased_50 > 0.65 && eased_50 < 0.75, "leaving rest: {eased_50}");
        assert!(pushed_50 < 0.5 && pushed_50 > 0.4, "with the start: {pushed_50}");
        // Home sooner, and past it only a little.
        let mut lowest = 1.0f32;
        let mut rested_at = None;
        for t in 60..=1_000 {
            lowest = lowest.min(pushed.sample(f64::from(t)));
            if pushed.is_settled() {
                rested_at = Some(t);
                break;
            }
        }
        assert!(lowest < -0.05 && lowest > -0.12, "the bounce past the control: {lowest}");
        let rested_at = rested_at.expect("and it comes to rest");
        assert!(rested_at <= 700, "and it comes to rest: {rested_at} ms");
        assert_eq!(pushed.sample(5_000.0), 0.0, "and it stays at home");
        // Reduced motion: at the target on the spot, as everywhere.
        set_reduce_motion(true);
        let mut still = M3Motion::bouncy(1.0, 0.0);
        still.depart(0.0, 0.0);
        assert!(still.is_settled());
        assert_eq!(still.sample(0.0), 0.0);
        set_reduce_motion(false);
    }
}
