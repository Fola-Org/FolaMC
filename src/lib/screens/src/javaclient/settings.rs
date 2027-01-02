//! The Settings experience — a fullscreen page over the Java client with the
//! three requested groups:
//!
//! - **Launcher**: Account / Appearance / Launch settings / Advanced
//!   features / Resources (storage) / Troubleshooting (fixing)
//! - **Java settings**: Java installation / Minecraft installation /
//!   Java options (join with their own commit of this series)
//! - **Rust settings** (mobile engine): Mobile options (mobile only) /
//!   Graphic engine (the Zalith renderer list)
//!
//! Rust mode shows Rust engine / Horizon / Sunrise instead of the Java group
//! (`settings/nav.rs`).
//!
//! Everything persists through `settings.json` (`LauncherSettings`); every
//! control writes through `save_settings_now`, so nothing is lost on a crash.
//! Appearance applies the Material scheme live via
//! `theme::advance_component_theme` and is re-read at startup (`app.rs`).

use crate::scale::sx;
use super::preparing::{m3_circular_download, m3_linear_indicator, provider_label};
use super::dialogs::{Control, Face};
use super::*;
use crate::launcher::config;
use crate::launcher::data::{CustomPalette, LauncherSettings};
use crate::launcher::java::javamanager as jm;
use crate::launcher::palette;
use crate::launcher::downloads;
use crate::launcher::rust::storage::folder_size as dir_size;
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::PathPromptOptions;
use gpui_kit_material::color::Scheme;
use gpui_kit_material::theme;
use folamc_ui_kit::scale::{self, set_ui_scale, ui_scale};
use std::path::Path;

mod horizon;
pub(super) mod nav;
mod rust_engine;

/// The three provider entries shown in Java Downloader, in the requested order.
const JAVA_DOWNLOADER_PROVIDERS: [&str; 3] = ["mojang", "adoptium", "azul"];
/// The Java majors offered by the Java Downloader / Pinned Java search.
const JAVA_MAJOR_CHOICES: [u32; 5] = [8, 11, 17, 21, 25];

// ─── Confirm questions on the travel registry ────────────────────────────────

/// The Remove Java question's site on the travel registry.
const JAVA_REMOVE: &str = "java-set-manager-remove-dialog";
/// The selection menu's Delete, one of the buttons that ask it.
const JAVA_SELECTED_DELETE: &str = "java-set-selected-delete";
/// The two Beta questions' sites on the travel registry.
const BETA_JOIN: &str = "java-set-beta-confirm-dialog";
const BETA_LEAVE: &str = "java-set-leave-beta-dialog";

/// One of several buttons that open the same dialog — a Remove on every row
/// — wrapped so the rect it rests at is recorded under `key` (its id): the
/// dialog grows out of the one that was pressed, never out of another row's,
/// which is all one slot for the site could say. The wrapper is exactly the
/// button's size.
fn keyed_trigger(
    buttons: &KeyedRestingBounds,
    key: String,
    trigger: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .child(trigger)
        .child(keyed_bounds_recorder(Arc::clone(buttons), key))
        .into_any_element()
}

// ─── Section ids ───────────────────────────────────────────────────────────

pub(super) const SECTION_ACCOUNT: usize = 0;
pub(super) const SECTION_APPEARANCE: usize = 1;
pub(super) const SECTION_LAUNCH: usize = 2;
pub(super) const SECTION_ADVANCED: usize = 3;
pub(super) const SECTION_RESOURCES: usize = 4;
pub(super) const SECTION_TROUBLESHOOT: usize = 5;
pub(super) const SECTION_JAVA_INSTALL: usize = 6;
pub(super) const SECTION_MINECRAFT: usize = 7;
pub(super) const SECTION_JAVA_OPTIONS: usize = 8;
pub(super) const SECTION_MOBILE: usize = 9;
pub(super) const SECTION_GRAPHIC_ENGINE: usize = 10;
/// Settings ▸ Update (pictures 7-8): the launcher updater — Release reads
/// FolaAssets' releases, Beta reads FolaAssets-BETA's — the last group at
/// the bottom of the nav.
pub(super) const SECTION_UPDATE: usize = 11;
// Rust mode only (see `nav`).
pub(super) const SECTION_RUST: usize = 12;
pub(super) const SECTION_HORIZON: usize = 13;
pub(super) const SECTION_SUNRISE: usize = 14;

/// One nav entry: (section id, label, material symbol name).
pub(super) type SettingsNavItem = (usize, &'static str, &'static str);

/// The Rust engine group's entries: the mobile-only knobs (Mobile
/// options / Graphic engine) ship on the Android build only — a desktop
/// (Windows/Linux/macOS) launcher never runs the Zalith renderer, so the
/// group's nav list is empty there and the group header hides with it.
#[cfg(target_os = "android")]
pub(super) const RUST_NAV_ITEMS: &[SettingsNavItem] = &[
    (SECTION_MOBILE, "Mobile options", "mobile"),
    (SECTION_GRAPHIC_ENGINE, "Graphic engine", "auto_awesome"),
];
#[cfg(not(target_os = "android"))]
pub(super) const RUST_NAV_ITEMS: &[SettingsNavItem] = &[];

/// The settings navigation of Java mode (`nav::groups` has both modes):
/// three groups in the requested order, plus the
/// Update group pinned at the very bottom (pictures 7-8). The "Rust
/// settings" group renders only where it has entries (see
/// [`RUST_NAV_ITEMS`] — Android only).
pub(super) const SETTINGS_NAV_GROUPS: [(&str, &[SettingsNavItem]); 4] = [
    (
        "Launcher",
        &[
            (SECTION_ACCOUNT, "Account", "account_circle"),
            (SECTION_APPEARANCE, "Appearance", "palette"),
            (SECTION_LAUNCH, "Launch settings", "rocket_launch"),
            (SECTION_ADVANCED, "Advanced features", "tune"),
            (SECTION_RESOURCES, "Resources", "hard_drive"),
            (SECTION_TROUBLESHOOT, "Troubleshooting", "build"),
        ],
    ),
    (
        "Java settings",
        &[
            (SECTION_JAVA_INSTALL, "Java Manager", "coffee"),
            (SECTION_MINECRAFT, "Minecraft installation", "deployed_code"),
            (SECTION_JAVA_OPTIONS, "Java options", "memory"),
        ],
    ),
    ("Rust settings", RUST_NAV_ITEMS),
    (
        "Update",
        &[(SECTION_UPDATE, "Update", "system_update")],
    ),
];

// ─── Theme parsing (shared with the startup path in `app.rs`) ───────────────

/// All twenty Material palettes the kit ships, with display names.
pub(crate) const THEME_CHOICES: [(ThemeId, &str); 20] = [
    (ThemeId::Autumn, "Autumn"),
    (ThemeId::Baseline, "Baseline"),
    (ThemeId::Brownbeige, "Brown beige"),
    (ThemeId::Content, "Content"),
    (ThemeId::Desert, "Desert"),
    (ThemeId::Expressive, "Expressive"),
    (ThemeId::Fidelity, "Fidelity"),
    (ThemeId::Forest, "Forest"),
    (ThemeId::FruitSalad, "Fruit salad"),
    (ThemeId::Highcontrast, "High contrast"),
    (ThemeId::Monochrome, "Monochrome"),
    (ThemeId::Neutral, "Neutral"),
    (ThemeId::Ocean, "Ocean"),
    (ThemeId::Rainbow, "Rainbow"),
    (ThemeId::Sageivory, "Sage ivory"),
    (ThemeId::Spring, "Spring"),
    (ThemeId::Summer, "Summer"),
    (ThemeId::Sunset, "Sunset"),
    (ThemeId::Tealcaramel, "Teal caramel"),
    (ThemeId::Vibrant, "Vibrant"),
];

pub(crate) fn parse_theme_id(name: &str) -> ThemeId {
    match name.to_ascii_lowercase().as_str() {
        "autumn" => ThemeId::Autumn,
        // The snake_case arms carry the ids the core's default and the
        // Android port write ("sage_ivory" since the nightly's Sage-ivory
        // default) — same palettes as the space-separated labels.
        "brownbeige" | "brown beige" | "brown_beige" => ThemeId::Brownbeige,
        "content" => ThemeId::Content,
        "desert" => ThemeId::Desert,
        "expressive" => ThemeId::Expressive,
        "fidelity" => ThemeId::Fidelity,
        "forest" => ThemeId::Forest,
        "fruitsalad" | "fruit salad" | "fruit_salad" => ThemeId::FruitSalad,
        "highcontrast" | "high contrast" | "high_contrast" => ThemeId::Highcontrast,
        "monochrome" => ThemeId::Monochrome,
        "neutral" => ThemeId::Neutral,
        "ocean" => ThemeId::Ocean,
        "rainbow" => ThemeId::Rainbow,
        "sageivory" | "sage ivory" | "sage_ivory" => ThemeId::Sageivory,
        "spring" => ThemeId::Spring,
        "summer" => ThemeId::Summer,
        "sunset" => ThemeId::Sunset,
        "tealcaramel" | "teal caramel" | "teal_caramel" => ThemeId::Tealcaramel,
        "vibrant" => ThemeId::Vibrant,
        _ => ThemeId::Baseline,
    }
}

pub(crate) fn parse_theme_mode(name: &str) -> ThemeMode {
    if name.eq_ignore_ascii_case("light") {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

pub(crate) fn parse_theme_contrast(name: &str) -> Contrast {
    match name.to_ascii_lowercase().as_str() {
        "medium" => Contrast::Medium,
        "high" => Contrast::High,
        _ => Contrast::Standard,
    }
}

/// The seed "Background palettes" paints with before a picture or the
/// wallpaper has been read (a mid violet, close to Material's baseline).
pub(crate) const DEFAULT_BACKGROUND_SEED: u32 = 0x6750_a4;

/// What the live paint is asked for: everything `theme_scheme_of` reads off
/// the settings, small enough to store per pointer point without building
/// anything. `scheme()` is the one build, done once per frame by the theme
/// driver (`THEME_STEPPER`), however many points arrived in that frame.
#[derive(Clone, Copy)]
pub(crate) struct ThemeRequest {
    theme: ThemeId,
    mode: ThemeMode,
    contrast: Contrast,
    background_palettes: bool,
    seed: Option<u32>,
}

impl ThemeRequest {
    /// The request the settings paint.
    pub(crate) fn of(settings: &LauncherSettings) -> Self {
        let appearance = &settings.appearance;
        Self {
            theme: parse_theme_id(&appearance.theme),
            mode: parse_theme_mode(&appearance.mode),
            contrast: parse_theme_contrast(&appearance.contrast),
            background_palettes: appearance.background_palettes,
            seed: palette::parse_seed(&appearance.background_seed),
        }
    }

    /// The kit `Scheme` this request paints. Shared by the startup init
    /// (`app.rs`) and the live Appearance controls.
    pub fn scheme(self) -> Scheme {
        // "Background palettes": the palette is generated from the saved seed
        // (the colour the picture or wallpaper was reduced to) with the kit's
        // Material dynamic colour, in the same mode and contrast as before.
        if self.background_palettes {
            if let Some(seed) = self.seed {
                let level = match self.contrast {
                    Contrast::Medium => 0.5,
                    Contrast::High => 1.0,
                    Contrast::Standard => 0.0,
                };
                return gpui_kit_material::color::dynamic::SeedScheme::new(seed)
                    .dark(self.mode == ThemeMode::Dark)
                    .contrast(level)
                    .scheme();
            }
        }
        self.theme.scheme(self.mode, self.contrast)
    }
}

/// The kit `Scheme` a settings block paints: the request's one build.
pub fn theme_scheme_of(settings: &LauncherSettings) -> Scheme {
    ThemeRequest::of(settings).scheme()
}

/// The UI scale the settings ask for: Compact UI's size when it is on,
/// the plain launcher when it is off. Read once at startup and after every
/// change in Settings ▸ Appearance.
pub fn ui_scale_of(settings: &LauncherSettings) -> f32 {
    scale::compact_scale(settings.appearance.compact_ui, settings.appearance.ui_scale)
}

/// Ask the live Material paint for `scheme`. Nothing advances here: the
/// target goes into the one driver's latest-target slot and, if no frame
/// chain is live, one frame is scheduled. Safe from anywhere — a click or
/// `Render` (`tick_ui_scale`) alike — because only the frame callback
/// advances, which is also what the kit's doc asks for.
pub(crate) fn step_theme(request: ThemeRequest, window: &mut Window, _cx: &mut App) {
    THEME_STEPPER.with(|stepper| {
        stepper
            .borrow_mut()
            .request(request, || window.on_next_frame(step_theme_frame));
    });
}

thread_local! {
    // The paint it drives is the kit's own thread-local, so the driver lives
    // on the same thread, like the UI scale does. The slot holds a request,
    // not a scheme: a pointer point only stores one, and the frame below is
    // the single place a scheme is built — once per frame, for the latest.
    static THEME_STEPPER: std::cell::RefCell<ThemeStepper<ThemeRequest>> =
        std::cell::RefCell::new(ThemeStepper::new());
}

/// The one chain's frame: step the paint toward the latest target and keep
/// the chain going while the kit reports the transition running. The chain
/// ends here when it settles — a click arriving after this callback finds no
/// chain and starts a fresh one.
fn step_theme_frame(window: &mut Window, cx: &mut App) {
    let again = THEME_STEPPER.with(|stepper| {
        stepper
            .borrow_mut()
            .tick(|request| advance_every_window(request.scheme(), window, cx))
    });
    if again {
        window.on_next_frame(step_theme_frame);
    }
}

/// One step of the paint for this window, then the same step for every other
/// open one: the paint is one for the whole UI thread, but each window
/// carries its own rem size and its own refresh. (`set_background_color_text`
/// used to start a chain per window for this; one chain serves them all now.
/// A repeated target does not retarget the blend, so the extra steps only
/// sync and refresh.)
fn advance_every_window(scheme: Scheme, window: &mut Window, cx: &mut App) -> bool {
    let scale = ui_scale();
    let mut running = theme::advance_component_theme(scheme, scale, window, cx);
    let here = window.window_handle();
    for handle in cx.windows() {
        if handle != here {
            running |= handle
                .update(cx, |_, window, cx| theme::advance_component_theme(scheme, scale, window, cx))
                .unwrap_or(false);
        }
    }
    running
}

/// One driver for the launcher's palette transition: the latest palette
/// asked for, and whether the one frame chain is live.
///
/// Before this the old `step_theme` started a frame chain per call, and the
/// chains never ended. The kit blends a single paint and resets its clock
/// whenever the target differs from the last one it was given, so two live
/// chains undid each other every frame — each retarget left the blend at its
/// start, both kept reporting "running", and the page froze on the colour of
/// the second click while `settings.json` held the last. Every later click
/// added another immortal chain, which was the lag.
///
/// Generic over the target and the advance, so a test drives it against a
/// fake kit without a window.
#[derive(Debug)]
pub(crate) struct ThemeStepper<T> {
    /// The latest target; the chain re-reads it every frame, so a mid-flight
    /// click retargets the blend once, from the colour on screen.
    target: Option<T>,
    /// A frame callback of ours is scheduled or running its tick.
    pending: bool,
}

impl<T: Copy> ThemeStepper<T> {
    pub(crate) fn new() -> Self {
        Self {
            target: None,
            pending: false,
        }
    }

    /// Remember `target`. The chain starts (one scheduled frame) only when
    /// none is live; a live chain picks the target up on its next frame.
    pub(crate) fn request(&mut self, target: T, schedule: impl FnOnce()) {
        self.target = Some(target);
        if !self.pending {
            self.pending = true;
            schedule();
        }
    }

    /// One frame of the chain: advance toward the latest target. Returns
    /// whether the caller must schedule the next frame — false once the kit
    /// reports the transition settled.
    pub(crate) fn tick(&mut self, mut advance: impl FnMut(T) -> bool) -> bool {
        let Some(target) = self.target else {
            self.pending = false;
            return false;
        };
        // The chain ends here unless this very tick keeps it alive: a request
        // landing while `advance` runs finds no chain live and starts its
        // own, so a click in the frame the chain ends is never lost.
        self.pending = false;
        let running = advance(target);
        if running && !self.pending {
            self.pending = true;
            true
        } else {
            false
        }
    }
}

// ─── Storage report helpers ────────────────────────────────────────────────

pub(super) fn human_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * KB;
    const GB: f64 = 1024.0 * MB;
    if n as f64 >= GB {
        format!("{:.1} GB", n as f64 / GB)
    } else if n as f64 >= MB {
        format!("{:.1} MB", n as f64 / MB)
    } else if n as f64 >= KB {
        format!("{:.0} KB", n as f64 / KB)
    } else {
        format!("{n} B")
    }
}

/// On-disk usage of the launcher's data folders (scanned in the background).
#[derive(Clone, Debug, Default)]
pub(super) struct StorageReport {
    /// `launcher/{java,rust}/instances`
    pub instances: u64,
    /// `launcher/assets` (indexes + objects + downloaded jars)
    pub assets: u64,
    /// `launcher/html` (cached catalog JSON + icons)
    pub catalog: u64,
}

impl StorageReport {
    pub(super) fn total(&self) -> u64 {
        self.instances + self.assets + self.catalog
    }
}

/// Delete every file inside a directory (subfolders included), keeping the
/// directory itself so the launcher keeps working without a re-init.
fn clear_dir_contents(dir: &Path) -> anyhow::Result<u64> {
    let mut removed = 0u64;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
        removed += 1;
    }
    Ok(removed)
}

// ─── View state ────────────────────────────────────────────────────────────

/// The Theme Maker's live form (Settings ▸ Appearance ▸ Presets ▸
/// Theme Maker): one theme.json being written out.
#[derive(Default)]
pub(super) struct ThemeMakerUi {
    /// The theme's display name (its folder is the slug of it).
    pub name: String,
    /// The Material seed colour, "#rrggbb".
    pub seed: String,
    /// 0 dark · 1 light.
    pub mode: u8,
    /// 0 standard · 1 medium · 2 high.
    pub contrast: u8,
    /// 0 color · 1 picture · 2 wallpaper.
    pub background: u8,
    /// The background colour, "#rrggbb" (the seed's own when empty).
    pub background_color: String,
    /// The icon the person picked for the theme (its path; "" none).
    pub icon_path: String,
    /// Why the form cannot save ("" while it can).
    pub error: String,
}

pub(super) struct SettingsState {
    /// The page's way in and out (see `page`): mounted while `open`.
    pub motion: PageMotion,
    pub section: usize,
    /// Live copy of `settings.json`; every control edits + persists this.
    pub data: LauncherSettings,
    /// Background storage scan of the launcher data folders.
    pub storage: Option<StorageReport>,
    pub storage_scanning: bool,
    /// Cache being cleared right now: "icons" | "catalog".
    pub cache_busy: Option<&'static str>,
    /// Troubleshooting folder repair in flight.
    pub repairing: bool,
    /// Settings-page status line (saved / cleared / error feedback).
    pub status: Option<(String, bool)>,

    // ── Java settings group ────────────────────────────────────────────
    /// Text inputs, created lazily and re-seeded from settings.json each
    /// time the page opens.
    pub java_path_input: Option<Entity<InputState>>,
    /// Discord application ID (Advanced features ▸ Discord Rich Presence).
    pub discord_client_id_input: Option<Entity<InputState>>,
    pub args_input: Option<Entity<InputState>>,
    pub wrapper_input: Option<Entity<InputState>>,
    pub plugins_input: Option<Entity<InputState>>,
    pub window_w_input: Option<Entity<InputState>>,
    pub window_h_input: Option<Entity<InputState>>,
    /// Memory sliders (min/max heap MB).
    pub min_mem_slider: Option<Entity<SliderState>>,
    pub max_mem_slider: Option<Entity<SliderState>>,
    /// Last `java -version` probe: (java path, version banner).
    pub java_probe: Option<(Option<String>, Option<String>)>,
    pub java_probing: bool,
    /// Downloaded client jars: (file name, bytes).
    pub jars: Vec<(String, u64)>,
    pub jars_scanning: bool,
    /// Version whose client jar is downloading right now.
    pub jar_download: Option<String>,

    // ── JavaManager (Settings ▸ Java installation) ────────────────────────
    /// `downloaded.json` snapshot: managed runtimes installed under JavaManager.
    pub java_installed: jm::DownloadedJavas,
    /// Cached provider catalog from `javasource.json`.
    pub java_sources: Option<jm::JavaSources>,
    pub java_sources_loading: bool,
    /// Provider whose managed download is currently running.
    pub java_installing_provider: Option<String>,
    pub java_install_fraction: f32,
    /// Polled byte counters for the running settings-page install.
    pub java_install_progress: Option<(
        Arc<std::sync::atomic::AtomicU64>,
        Arc<std::sync::atomic::AtomicU64>,
    )>,
    /// Provider + version currently being deleted.
    pub java_removing: Option<(String, String)>,
    /// Provider + version(s) awaiting the remove-confirmation dialog.
    pub java_remove_confirm: Option<Vec<(String, String)>>,
    /// Where each button that asks a confirm question — a row's Remove, the
    /// selection menu's Delete, Remove Rust — rested, by id: the question
    /// grows out of the one that was pressed (`keyed_trigger`).
    pub confirm_buttons: KeyedRestingBounds,
    /// Whether the Java Downloader sub-page is open instead of Java Manager.
    pub java_tools_open: bool,
    /// Provider selected in Java Downloader.
    pub java_downloader_provider: String,
    /// Catalog key of the version currently being installed in Downloader.
    pub java_installing_key: Option<String>,
    /// Installed Java cards whose checkbox is checked.
    pub java_checked: HashSet<(String, String)>,
    /// Duplicate action in flight.
    pub java_duplicating: bool,
    /// Search input for Pinned Java Installation.
    pub java_pin_query: String,
    pub java_pin_input: Option<Entity<InputState>>,
    /// Per-major pinned Java executable path inputs (keyed by Java major).
    pub java_pinned_inputs: std::collections::BTreeMap<u32, Entity<InputState>>,
    /// "Test Settings" probe in flight.
    pub java_testing: bool,
    /// Last "Test Settings" results: (label, detail, ok).
    pub java_test_results: Option<Vec<(String, String, bool)>>,

    // ── Rust settings group ─────────────────────────────────────────────
    /// Rust engine JVM args + renderer env inputs.
    pub rust_args_input: Option<Entity<InputState>>,
    /// The "Save this palette as…" name field (created on demand).
    pub palette_name_input: Option<Entity<InputState>>,
    /// The desktop wallpaper found by the last generation (None = none
    /// found, or not looked for yet). Cached so the render never shells
    /// out to gsettings/xfconf; refreshed by `generate_background_seed`.
    pub wallpaper_path: Option<PathBuf>,
    /// The colour picker's working colour: hue (degrees), saturation and
    /// value (0..1). The seed alone cannot carry it — a point on the pad
    /// must keep its hue, a hue must keep its point.
    pub color_hsv: (f32, f32, f32),
    /// The pointer is held on the colour pad.
    pub color_picking: bool,
    /// Where the colour pad was last laid out (window coordinates), so a
    /// pointer position reads as saturation and value.
    pub color_pad_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    /// The picker's hex colour field (created on demand).
    pub color_hex_input: Option<Entity<InputState>>,
    pub rust_env_input: Option<Entity<InputState>>,
    /// Engine memory + resolution-scale sliders.
    pub rust_mem_slider: Option<Entity<SliderState>>,
    pub res_scale_slider: Option<Entity<SliderState>>,
    /// The "Size" slider of Compact UI (created on demand).
    pub ui_scale_slider: Option<Entity<SliderState>>,
    /// The UI scale as it travels between two sizes (a spring).
    pub ui_scale_motion: M3Motion,

    // ── Update (Settings ▸ Update, pictures 7-8) ────────────────────
    pub update: UpdateUi,
    /// The "Get Beta Release" switch was just flipped ON and the confirm
    /// dialog is asking whether to install the latest Beta now (Some) —
    /// flipping it OFF installs the latest Release right away without
    /// asking (a downgrade to the stable line is always what "off" means).
    pub beta_confirm_open: bool,
    /// A BETA build's "Get Beta Release" switch was just flipped OFF —
    /// the leave-Beta confirm dialog is asking whether to install the
    /// latest Release over this Beta build. (A Release build's "off"
    /// installs right away; a Beta build's channel is the BUILD itself,
    /// so leaving it swaps the binary — that deserves a confirm.)
    pub leave_beta_confirm_open: bool,

    // ── Rust mode ──────────────────────────────────────────────────
    pub rust: rust_engine::RustUi,
    pub horizon: horizon::HorizonUi,

    // ── Appearance ▸ Presets ───────────────────────────────────────
    /// The tab Presets sits on: 0 Theme · 1 Icon · 2 Theme Maker.
    pub presets_tab: u8,
    /// The Theme Maker's form (Settings ▸ Appearance ▸ Presets).
    pub maker: ThemeMakerUi,
    /// The maker's name / seed / background inputs, lazily created.
    pub maker_name_input: Option<Entity<InputState>>,
    pub maker_seed_input: Option<Entity<InputState>>,
    pub maker_bg_input: Option<Entity<InputState>>,
    /// Whether the open section's body is mounted. The page's shell (its
    /// top row and navigation) mounts on the frame the gear is clicked;
    /// the body follows one frame later, while the page is still at the
    /// start of its slide in and invisible — so the click's own frame,
    /// which GPUI draws before the click returns, carries half the page.
    pub body_mounted: bool,
}

/// Live state of the Settings ▸ Update menu: the channel's release-page
/// check and the update hand-off.
#[derive(Default)]
pub(super) struct UpdateUi {
    /// A check is running right now.
    pub checking: bool,
    /// When the "Update source" line last changed channel (`now_ms()`; 0 =
    /// never) — the frame loop keeps frames coming for the length of the
    /// line's slide-in after a switch, so it is animated rather than
    /// snapping.
    pub source_switched_ms: f64,
    /// The newest release the last check saw (None = never checked this
    /// session; the persisted `known_latest` covers older sessions). This
    /// is the index's `VERSION_STR` — display only.
    pub latest: Option<String>,
    /// The verid that came with `latest` — the number the outdated
    /// comparison actually runs on (against `crate::version::verid()`).
    pub latest_verid: Option<u64>,
    /// Release date accompanying `latest` (the release's own `published_at`
    /// stamp, from the GitHub API).
    pub release_date: Option<String>,
    /// Check error (network down, unparsable index…).
    pub error: Option<String>,
    /// Every release the last check saw on the checked channel — the
    /// manual version picker's list. Empty until a check succeeds.
    pub releases: Vec<crate::launcher::update::UpdateRelease>,
    /// The manually picked install target (verid + display version);
    /// None = the newest known version, as before.
    pub picked: Option<(u64, String)>,
    /// Install/quit feedback line (only shown when the updater could not
    /// be started — a successful hand-off quits the launcher).
    pub status: Option<(String, bool)>,
}

impl SettingsState {
    pub(super) fn new(data: LauncherSettings) -> Self {
        Self {
            motion: PageMotion::default(),
            section: SECTION_ACCOUNT,
            body_mounted: true,
            data,
            storage: None,
            storage_scanning: false,
            cache_busy: None,
            repairing: false,
            status: None,
            presets_tab: 0,
            maker_name_input: None,
            maker_seed_input: None,
            maker_bg_input: None,
            maker: ThemeMakerUi {
                // The maker opens seeded with the palette it finds in
                // settings: editing what is on screen beats inventing a
                // first colour.
                seed: String::new(),
                error: String::new(),
                ..ThemeMakerUi::default()
            },
            java_path_input: None,
            discord_client_id_input: None,
            args_input: None,
            wrapper_input: None,
            plugins_input: None,
            window_w_input: None,
            window_h_input: None,
            min_mem_slider: None,
            max_mem_slider: None,
            java_probe: None,
            java_probing: false,
            jars: Vec::new(),
            jars_scanning: false,
            jar_download: None,
            java_installed: jm::DownloadedJavas::default(),
            java_sources: None,
            java_sources_loading: false,
            java_installing_provider: None,
            java_install_fraction: 0.0,
            java_install_progress: None,
            java_removing: None,
            java_remove_confirm: None,
            confirm_buttons: Arc::default(),
            java_tools_open: false,
            java_downloader_provider: JAVA_DOWNLOADER_PROVIDERS[0].to_string(),
            java_installing_key: None,
            java_checked: HashSet::new(),
            java_duplicating: false,
            java_pin_query: String::new(),
            java_pin_input: None,
            java_pinned_inputs: std::collections::BTreeMap::new(),
            java_testing: false,
            java_test_results: None,
            rust_args_input: None,
            palette_name_input: None,
            wallpaper_path: None,
            color_hsv: palette::seed_hsv(DEFAULT_BACKGROUND_SEED),
            color_picking: false,
            color_pad_bounds: Arc::new(Mutex::new(None)),
            color_hex_input: None,
            rust_env_input: None,
            rust_mem_slider: None,
            res_scale_slider: None,
            ui_scale_slider: None,
            ui_scale_motion: M3Motion::spatial(ui_scale(), 0.0),
            update: UpdateUi::default(),
            beta_confirm_open: false,
            leave_beta_confirm_open: false,
            rust: Default::default(),
            horizon: Default::default(),
        }
    }

    /// Drop the lazily-created inputs so the next render re-seeds them from
    /// the freshly loaded settings (called every time the page opens).
    pub(super) fn reset_live_controls(&mut self) {
        self.java_path_input = None;
        self.maker_name_input = None;
        self.maker_seed_input = None;
        self.maker_bg_input = None;
        self.discord_client_id_input = None;
        self.args_input = None;
        self.wrapper_input = None;
        self.plugins_input = None;
        self.window_w_input = None;
        self.window_h_input = None;
        self.min_mem_slider = None;
        self.max_mem_slider = None;
        self.java_probe = None;
        self.java_probing = false;
        self.jars = Vec::new();
        self.jars_scanning = false;
        self.jar_download = None;
        self.java_remove_confirm = None;
        self.java_tools_open = false;
        self.java_checked.clear();
        self.java_duplicating = false;
        self.java_pin_input = None;
        self.java_pin_query.clear();
        self.java_pinned_inputs.clear();
        self.java_testing = false;
        self.java_test_results = None;
        self.rust_args_input = None;
        self.palette_name_input = None;
        self.color_hex_input = None;
        self.color_picking = false;
        *self.color_pad_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.rust_env_input = None;
        self.rust_mem_slider = None;
        self.res_scale_slider = None;
        self.ui_scale_slider = None;
        self.beta_confirm_open = false;
        self.leave_beta_confirm_open = false;
        self.rust.close_dialog();
        self.horizon = Default::default();
    }
}

// ─── Shared builders ────────────────────────────────────────────────────────

/// Where a pointer sits on the colour pad: across is saturation (0 at the
/// left edge), down is value (1 at the top edge). A point off the pad reads
/// as the nearest edge, so a drag that slips stays on the colour.
fn pad_hsv(position: Point<Pixels>, bounds: Bounds<Pixels>) -> (f32, f32) {
    let across = |origin: Pixels, extent: Pixels, at: Pixels| -> f32 {
        if extent <= sx(0.0) {
            return 0.0;
        }
        (f32::from(at - origin) / f32::from(extent)).clamp(0.0, 1.0)
    };
    (
        across(bounds.origin.x, bounds.size.width, position.x),
        1.0 - across(bounds.origin.y, bounds.size.height, position.y),
    )
}

/// A labeled Material switch row (M3 "switch list item" anatomy).
fn switch_row(
    cx: &Context<JavaClientView>,
    id: &'static str,
    label: &'static str,
    supporting: &'static str,
    checked: bool,
    on_change: impl Fn(&mut JavaClientView, &bool, &mut Window, &mut Context<JavaClientView>) + 'static,
) -> MaterialSwitch {
    MaterialSwitch::new(id, label)
        .show_label(true)
        .supporting_text(supporting)
        .checked(checked)
        .on_change(cx.listener(on_change))
}

/// A labeled Material checkbox row for the Java Installation options: the
/// box on the left, label + supporting text stacked beside it.
fn java_checkbox_row(
    cx: &Context<JavaClientView>,
    id: &'static str,
    label: &'static str,
    supporting: &'static str,
    checked: bool,
    apply: impl Fn(&mut JavaClientView, bool) + 'static,
) -> Div {
    let view = cx.entity().downgrade();
    let checkbox = MaterialCheckbox::new(id, label)
        .checked(checked)
        .on_change(move |state: &CheckboxState, _window, cx| {
            let on = *state == CheckboxState::Checked;
            let _ = view.update(cx, |this, cx| {
                apply(this, on);
                this.save_settings_status("Java preference saved.", cx);
            });
        });
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(rem(10.0))
        .child(checkbox)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(sx(2.0))
                .pt(sx(9.0))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(label.to_string()),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(supporting.to_string()),
                ),
        )
}

// ─── The page ───────────────────────────────────────────────────────────────

impl JavaClientView {
    /// Open the Settings page on a specific section (the account dropdown
    /// deep-links here for `SECTION_ACCOUNT`).
    pub(super) fn open_settings(&mut self, section: usize, cx: &mut Context<Self>) {
        let now = self.now_ms();
        // Video 2: Settings opens its OWN UI — clear every transient state
        // that belongs to the page underneath (menus that grew out of its
        // controls, context menus, drag ghosts). Their owners are not even
        // rendered while the page is open (see `render`), so nothing stale
        // can react behind it — and a menu whose trigger is not drawn is
        // not drawn either.
        self.dismiss_suck_menus();
        self.open_menu = None;
        self.open_tile_menu_slug = None;
        self.open_group_menu_id = None;
        self.tile_menu_anchor = None;
        self.group_menu_anchor = None;
        self.tile_drag = None;
        self.tile_drop_anim = None;
        self.banner_hold = None;
        self.banner_drag = None;
        self.settings.motion.show(now);
        self.settings.body_mounted = false;
        self.settings.section = nav::available(self.engine, section);
        // Reload from disk so the page always edits the persisted truth.
        self.settings.data = crate::launcher::data::load_settings().unwrap_or_default();
        self.settings.reset_live_controls();
        self.settings.storage = None;
        self.settings.status = None;
        // The first section is already on screen; don't slide it again.
        self.settings_section_t = M3Motion::spatial(1.0, now);
        self.settings_section_dir = 1.0;
        if self.settings.section == SECTION_RESOURCES {
            self.start_storage_scan(cx);
        }
        if self.settings.section == SECTION_JAVA_INSTALL {
            self.start_java_probe(cx);
            self.start_settings_java_manager(cx);
        }
        if self.settings.section == SECTION_MINECRAFT {
            self.start_jar_scan(cx);
        }
        if self.settings.section == SECTION_RUST {
            self.start_rust_storage_scan(cx);
        }
        if self.settings.section == SECTION_UPDATE {
            // Pictures 7-8: opening the menu refreshes the check — the
            // persisted memory (last check / known latest) shows while it
            // runs, so the fields never sit empty.
            self.check_for_updates(cx);
        }
        self.note_content_changed(now);
        self.sync_discord_presence();
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        // Shared-axis exit: the panel slides back out to the right and
        // fades on the same spring it entered with; the motion tick
        // unmounts it once the spring settles. Before this the page was
        // dropped on the same frame, so Back never animated.
        let now = self.now_ms();
        self.settings.motion.hide(now);
        self.sync_discord_presence();
        cx.notify();
    }

    /// Change the settings section (nav click).
    fn set_settings_section(&mut self, section: usize, cx: &mut Context<Self>) {
        if self.settings.section != section {
            let now = self.now_ms();
            // Slide toward the direction the nav moved (right for later
            // sections, left for earlier ones) and fade the new pane in.
            self.settings_section_dir =
                nav::direction(self.engine, self.settings.section, section);
            self.settings.section = section;
            self.settings_section_t = M3Motion::spatial(0.0, now);
            self.settings_section_t.set_target(1.0, now);
            if section == SECTION_RESOURCES && self.settings.storage.is_none() {
                self.start_storage_scan(cx);
            }
            if section == SECTION_JAVA_INSTALL {
                self.settings.java_tools_open = false;
                if self.settings.java_probe.is_none() && !self.settings.java_probing {
                    self.start_java_probe(cx);
                }
                self.start_settings_java_manager(cx);
            }
            if section == SECTION_MINECRAFT && self.settings.jars.is_empty() {
                self.start_jar_scan(cx);
            }
            if section == SECTION_RUST {
                self.start_rust_storage_scan(cx);
            }
        }
        self.sync_discord_presence();
        cx.notify();
    }

    // ── Appearance: background palettes + saved palettes ──

    /// Turn "Background palettes" on or off. Off: the palette set is used
    /// again as before. On: the palette comes from the saved seed right
    /// away (so ticking it never leaves the page unstyled), then a fresh
    /// colour is generated from the picture or wallpaper.
    fn set_background_palettes(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.data.appearance.background_palettes = on;
        if on && palette::parse_seed(&self.settings.data.appearance.background_seed).is_none() {
            self.settings.data.appearance.background_seed =
                palette::seed_hex(DEFAULT_BACKGROUND_SEED);
        }
        let request = ThemeRequest::of(&self.settings.data);
        self.save_settings_now(cx);
        step_theme(request, window, cx);
        if on {
            self.generate_background_seed(cx);
        }
    }

    /// Pick "picture", "wallpaper" or "color" as the source. A picture or
    /// the wallpaper is read at once; a colour is the user's to pick, so
    /// the palette keeps the colour it has and the picker opens on it.
    pub(super) fn set_background_source(&mut self, source: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.data.appearance.background_source == source {
            return;
        }
        self.settings.data.appearance.background_source = source.to_string();
        if source == "color" {
            // No colour yet (nothing was ever generated): the picker
            // opens on the launcher's own.
            if palette::parse_seed(&self.settings.data.appearance.background_seed).is_none() {
                self.settings.data.appearance.background_seed =
                    palette::seed_hex(DEFAULT_BACKGROUND_SEED);
            }
            self.sync_color_from_seed();
        }
        self.save_settings_now(cx);
        if source != "color" {
            self.generate_background_seed(cx);
        }
    }

    /// Start the picker from the seed the palette has now (when the picker
    /// opens, or a colour arrives from anywhere but the picker).
    fn sync_color_from_seed(&mut self) {
        let seed = palette::parse_seed(&self.settings.data.appearance.background_seed)
            .unwrap_or(DEFAULT_BACKGROUND_SEED);
        self.settings.color_hsv = palette::seed_hsv(seed);
    }

    /// Paint the palette from a colour of the picker. Every point of a drag
    /// paints (the theme glides to it); only `commit` — a release, a hue, a
    /// dice roll — is written to disk. A point builds no scheme: it stores
    /// its request, and the theme driver's frame builds one for the latest
    /// point it has, so a drag costs one build per frame, not per point.
    pub(super) fn set_background_color(
        &mut self,
        hsv: (f32, f32, f32),
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.color_hsv = hsv;
        let hex = palette::seed_hex(palette::hsv_seed(hsv.0, hsv.1, hsv.2));
        self.settings.data.appearance.background_seed = hex.clone();
        step_theme(ThemeRequest::of(&self.settings.data), window, cx);
        // The hex field follows the pointer (its own observer sees the same
        // colour and stands down).
        if let Some(input) = self.settings.color_hex_input.clone() {
            input.update(cx, |state, cx| state.set_value(hex, window, cx));
        }
        if commit {
            self.save_settings_now(cx);
        }
    }

    /// The hex field: a whole `#rrggbb` recolours the palette; anything
    /// shorter is a colour still being typed and waits.
    pub(super) fn set_background_color_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(seed) = palette::parse_seed(text) else {
            return;
        };
        if palette::parse_seed(&self.settings.data.appearance.background_seed) == Some(seed) {
            return;
        }
        self.settings.data.appearance.background_seed = palette::seed_hex(seed);
        self.settings.color_hsv = palette::seed_hsv(seed);
        let request = ThemeRequest::of(&self.settings.data);
        // An observer has no Window; the theme glides in each open one.
        for handle in cx.windows() {
            let _ = handle.update(cx, |_, window, cx| step_theme(request, window, cx));
        }
        self.save_settings_now(cx);
    }

    /// A press or a drag on the pad: the point under the pointer.
    pub(super) fn pick_color_at(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = *self
            .settings
            .color_pad_bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        else {
            return;
        };
        let (saturation, value) = pad_hsv(position, bounds);
        let hue = self.settings.color_hsv.0;
        self.set_background_color((hue, saturation, value), false, window, cx);
    }

    /// The pointer left the pad with the colour still moving: write it.
    pub(super) fn end_color_pick(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.settings.color_picking) {
            self.save_settings_now(cx);
        }
    }

    /// A hue from the row keeps the pad's point.
    pub(super) fn set_color_hue(&mut self, hue: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (_, saturation, value) = self.settings.color_hsv;
        self.settings.color_picking = false;
        self.set_background_color((hue, saturation, value), true, window, cx);
    }

    /// "Surprise me": a full, bright colour from anywhere round the wheel.
    /// The clock picks it — the launcher has no other dice.
    fn surprise_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ticks = std::time::Instant::now().elapsed().as_nanos() as u64;
        let mut mixed = ticks ^ 0x9e37_79b9_7f4a_7c15;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        let unit = |shift: u32| ((mixed >> shift) & 0xFFFF) as f32 / 65535.0;
        let hue = unit(0) * 360.0;
        let saturation = 0.55 + 0.35 * unit(16);
        let value = 0.70 + 0.30 * unit(32);
        self.settings.color_picking = false;
        self.set_background_color((hue, saturation, value), true, window, cx);
    }

    /// The colour picker: a saturation/value pad over the chosen hue, a row
    /// of hues and the hex field. It opens on a spring; the pointer paints
    /// as it moves, and the hex field takes a colour typed by hand.
    fn render_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (hue, saturation, value) = self.settings.color_hsv;
        let picking = self.settings.color_picking;
        let pad_bounds = self.settings.color_pad_bounds.clone();
        let pop = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;

        // The marker rides the pad at the working colour and swells while
        // the pointer is held.
        let marker_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(pop.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(pop));
        let marker = div()
            .absolute()
            .left(relative(saturation.clamp(0.0, 1.0)))
            .top(relative(1.0 - value.clamp(0.0, 1.0)))
            .size(sx(0.0))
            .child(
                div()
                    .id(if picking {
                        "java-set-color-marker-held"
                    } else {
                        "java-set-color-marker"
                    })
                    .absolute()
                    .top(sx(-12.0))
                    .left(sx(-12.0))
                    .rounded_full()
                    .border_2()
                    .border_color(gpui_kit::white())
                    .bg(hex_rgba(palette::hsv_seed(hue, saturation, value), 1.0))
                    .with_animation(
                        "java-set-color-marker",
                        marker_anim,
                        move |el, delta| {
                            let size = if picking { 22.0 + 6.0 * delta } else { 28.0 - 6.0 * delta };
                            el.size(sx(size))
                                .top(sx(-size / 2.0))
                                .left(sx(-size / 2.0))
                        },
                    ),
            );

        // The pad: the hue, washed toward white across, toward black down.
        let pad = div()
            .id("java-set-color-pad")
            .debug_selector(|| "java-set-color-pad".into())
            .relative()
            .w_full()
            .h(sx(148.0))
            .flex_shrink_0()
            .rounded(sx(14.0))
            .overflow_hidden()
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .bg(hex_rgba(palette::hsv_seed(hue, 1.0, 1.0), 1.0))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.settings.color_picking = true;
                    this.pick_color_at(ev.position, window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_color_pick(cx)),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if !this.settings.color_picking {
                    return;
                }
                if ev.dragging() {
                    this.pick_color_at(ev.position, window, cx);
                } else {
                    // Released off the pad: the drag is over.
                    this.end_color_pick(cx);
                }
                cx.notify();
            }))
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.0,
                linear_color_stop(gpui_kit::white(), 0.0),
                linear_color_stop(gpui_kit::white().opacity(0.0), 1.0),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.0,
                linear_color_stop(gpui_kit::black().opacity(0.0), 0.0),
                linear_color_stop(gpui_kit::black(), 1.0),
            )))
            .child(marker)
            .child(canvas(
                move |bounds, _, _| {
                    *pad_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0());

        // The hue row: every 15°, the nearest one to the working hue
        // wearing the ring and popping larger.
        let nearest = ((hue / 15.0).round() as i32 * 15).rem_euclid(360);
        let mut hues = div().flex().flex_row().items_center().justify_between().w_full();
        for step in 0..24 {
            let degrees = (step * 15) as f32;
            let selected = step * 15 == nearest as usize;
            hues = hues.child(
                div()
                    .id(SharedString::from(format!("java-set-hue-{step}")))
                    .debug_selector(move || format!("java-set-hue-dot-{step}"))
                    .cursor_pointer()
                    .size(sx(18.0))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_color_hue(degrees, window, cx)
                    }))
                    .child(
                        div()
                            .id(if selected {
                                SharedString::from(format!("java-set-hue-pop-on-{step}"))
                            } else {
                                SharedString::from(format!("java-set-hue-pop-off-{step}"))
                            })
                            .rounded_full()
                            .bg(hex_rgba(palette::hsv_seed(degrees, 1.0, 1.0), 1.0))
                            .when(selected, |el| {
                                el.border_2()
                                    .border_color(color(ColorRole::ON_SURFACE))
                            })
                            .with_animation(
                                "java-set-hue-pop",
                                gpui_kit::Animation::new(std::time::Duration::from_millis(
                                    pop.duration_ms,
                                ))
                                .with_easing(folamc_ui_kit::xml::motion::easing(pop)),
                                move |el, delta| {
                                    let size = if selected {
                                        14.0 + 6.0 * delta
                                    } else {
                                        20.0 - 6.0 * delta
                                    };
                                    el.size(sx(size.max(0.0)))
                                },
                            ),
                    ),
            );
        }

        // The hex field follows the pointer and takes a colour by hand.
        let hex_input = Self::ensure_settings_input(
            &mut self.settings.color_hex_input,
            window,
            cx,
            "Hex colour",
            palette::seed_hex(palette::hsv_seed(hue, saturation, value)),
            |this, value, cx| this.set_background_color_text(&value, cx),
        );
        let hex_row = div().flex().flex_row().items_center().gap(rem(10.0)).child(
            TextField::new("java-set-color-hex", &hex_input)
                .label("Hex colour")
                .w(sx(180.0))
                .variant(TextFieldVariant::Outlined)
                .shape(TextFieldShape::Rounded),
        );

        let picker = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(rem(10.0))
            .p(rem(10.0))
            .rounded(sx(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .child(pad)
            .child(hues)
            .child(hex_row);

        // The picker unfolds from the source row: its height is clipped,
        // never re-laid-out, so the page below is pushed as it grows.
        let unfold = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let unfold_anim =
            gpui_kit::Animation::new(std::time::Duration::from_millis(unfold.duration_ms))
                .with_easing(folamc_ui_kit::xml::motion::easing(unfold));
        div()
            .id("java-set-color-picker")
            .debug_selector(|| "java-set-color-picker".into())
            .overflow_hidden()
            .max_h(sx(0.0))
            .with_animation("java-set-color-picker-unfold", unfold_anim, |el, delta| {
                el.max_h(px(480.0 * delta.max(0.0)))
            })
            .child(picker)
            .into_any_element()
    }

    /// The file picker for "picture".
    fn choose_background_picture(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a picture to take the palette from".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.settings.data.appearance.background_picture =
                            path.to_string_lossy().into_owned();
                        this.settings.data.appearance.background_source = "picture".to_string();
                        this.save_settings_now(cx);
                        this.generate_background_seed(cx);
                    });
                }
            }
        })
        .detach();
    }

    /// Reduce the picture or the desktop wallpaper to a seed colour and
    /// repaint. The decode runs on the executor; the result lands through
    /// `init_component_theme`, which needs no Window (the interactive
    /// controls animate through `step_theme` instead).
    fn generate_background_seed(&mut self, cx: &mut Context<Self>) {
        let appearance = self.settings.data.appearance.clone();
        // The wallpaper lookup shells out to the desktop's tools, so it
        // runs here (a click or a tick), never in the render; the result
        // is cached for the label.
        self.settings.wallpaper_path = if appearance.background_source == "picture" {
            None
        } else {
            palette::desktop_wallpaper()
        };
        let source = if appearance.background_source == "picture" {
            Some(PathBuf::from(&appearance.background_picture))
                .filter(|p| !p.as_os_str().is_empty())
        } else {
            self.settings.wallpaper_path.clone()
        };
        let Some(path) = source else {
            self.settings.status = Some((
                if appearance.background_source == "picture" {
                    "Choose a picture first.".to_string()
                } else {
                    "No desktop wallpaper was found — choose a picture instead.".to_string()
                },
                true,
            ));
            cx.notify();
            return;
        };
        let shown_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "the picture".to_string());
        self.settings.status = Some(("Reading the background…".to_string(), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let seed = cx
                .background_executor()
                .spawn(async move { std::fs::read(&path).ok().and_then(|b| palette::image_seed(&b)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match seed {
                    Some(seed) => {
                        this.settings.data.appearance.background_seed = palette::seed_hex(seed);
                        this.sync_color_from_seed();
                        this.settings.status =
                            Some(("Palette generated from the background.".to_string(), false));
                        this.save_settings_now(cx);
                        theme::init_component_theme(
                            theme_scheme_of(&this.settings.data),
                            ui_scale(),
                            cx,
                        );
                    }
                    None => {
                        this.settings.status = Some((
                            format!("Could not read a colour from {shown_name}"),
                            true,
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Save the current background palette under a name.
    fn save_current_palette(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        let Some(seed) = palette::parse_seed(&self.settings.data.appearance.background_seed) else {
            self.settings.status = Some(("Generate a palette first.".to_string(), true));
            cx.notify();
            return;
        };
        if name.is_empty() {
            self.settings.status = Some(("Give the palette a name first.".to_string(), true));
            cx.notify();
            return;
        }
        let hex = palette::seed_hex(seed);
        let list = &mut self.settings.data.custom_palettes;
        match list.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(existing) => existing.seed = hex,
            None => list.push(CustomPalette {
                name: name.to_string(),
                seed: hex,
            }),
        }
        self.save_settings_status("Palette saved.", cx);
    }

    /// Apply a saved palette (switches Background palettes on with its seed).
    fn apply_custom_palette(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.settings.data.custom_palettes.get(idx).cloned() {
            self.settings.data.appearance.background_palettes = true;
            self.settings.data.appearance.background_seed = p.seed;
            self.sync_color_from_seed();
            let request = ThemeRequest::of(&self.settings.data);
            self.save_settings_status(&format!("Palette \u{201c}{}\u{201d} applied.", p.name), cx);
            step_theme(request, window, cx);
        }
    }

    /// Compact UI on or off: the launcher springs to the saved size, or
    /// back to its plain one.
    pub(super) fn set_compact_ui(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.data.appearance.compact_ui = on;
        self.save_settings_now(cx);
        self.animate_ui_scale(ui_scale_of(&self.settings.data), cx);
    }

    /// Compact UI's size, in percent. `live` is the slider mid-drag — the
    /// launcher follows the pointer and nothing is written until release.
    pub(super) fn set_ui_scale_percent(&mut self, percent: u32, live: bool, cx: &mut Context<Self>) {
        let percent = percent.clamp(scale::COMPACT_MIN_PERCENT, scale::COMPACT_MAX_PERCENT);
        if self.settings.data.appearance.ui_scale != percent || live {
            self.settings.data.appearance.ui_scale = percent;
            if !live {
                self.save_settings_now(cx);
            }
            self.animate_ui_scale(ui_scale_of(&self.settings.data), cx);
        }
    }

    /// Send the UI scale to `target` on a spring: the frame loop carries
    /// it to the window's rem size as it travels.
    fn animate_ui_scale(&mut self, target: f32, cx: &mut Context<Self>) {
        self.settings.ui_scale_motion.set_target(target, self.now_ms());
        cx.notify();
    }

    /// The UI scale's spring. While it travels, the window's rem size and
    /// the Material theme's text size follow it, so the whole launcher
    /// grows or shrinks with it, frame by frame.
    pub(super) fn tick_ui_scale(&mut self, now_ms: f64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings.ui_scale_motion.is_settled() {
            return false;
        }
        let scale = self.settings.ui_scale_motion.sample(now_ms);
        set_ui_scale(scale);
        // The driver's frame callback applies this scale to the window's rem
        // size and the Component theme. It used to advance the paint right
        // here, from `Render`, which the kit forbids; a request only stores
        // the target and schedules, so this call is safe from a render.
        step_theme(ThemeRequest::of(&self.settings.data), window, cx);
        !self.settings.ui_scale_motion.is_settled()
    }

    /// The "Size" slider: it follows the pointer live and saves on release.
    fn ensure_ui_scale_slider(&mut self, cx: &mut Context<Self>) -> Entity<SliderState> {
        if self.settings.ui_scale_slider.is_none() {
            let entity = cx.new(|_| {
                SliderState::new()
                    .min(scale::COMPACT_MIN_PERCENT as f32)
                    .max(scale::COMPACT_MAX_PERCENT as f32)
                    .step(5.0)
                    .default_value(
                        self.settings.data.appearance.ui_scale.clamp(
                            scale::COMPACT_MIN_PERCENT,
                            scale::COMPACT_MAX_PERCENT,
                        ) as f32,
                    )
            });
            cx.subscribe(&entity, move |this, _, event: &SliderEvent, cx| {
                let percent = match event {
                    SliderEvent::Change(v) | SliderEvent::Release(v) => v.end().round() as u32,
                };
                let release = matches!(event, SliderEvent::Release(_));
                this.set_ui_scale_percent(percent, !release, cx);
            })
            .detach();
            self.settings.ui_scale_slider = Some(entity);
        }
        self.settings.ui_scale_slider.clone().unwrap()
    }

    /// Settings ▸ Appearance ▸ Compact UI: the switch, and the size it is
    /// drawn at while it is on.
    fn render_compact_ui(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let compact = self.settings.data.appearance.compact_ui;
        let percent = self.settings.data.appearance.ui_scale;
        let slider = self.ensure_ui_scale_slider(cx);
        let token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let enter = gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
            .with_easing(folamc_ui_kit::xml::motion::easing(token));
        let size_row = div()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .mt(rem(10.0))
            .child(
                div().flex().flex_row().items_center().child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child("Size"),
                )
                .child(div().flex_1())
                .debug_selector(|| "java-set-ui-scale-value".into())
                .child(
                    div().id("java-set-ui-scale-value").child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::PRIMARY))
                            // The id carries the size, so the number pops
                            // afresh with every step of the slider.
                            .with_animation(
                                SharedString::from(format!("java-set-ui-scale-pop-{percent}")),
                                gpui_kit::Animation::new(std::time::Duration::from_millis(
                                    token.duration_ms,
                                ))
                                .with_easing(folamc_ui_kit::xml::motion::easing(token)),
                                |el, delta| el.opacity(delta.clamp(0.0, 1.0)),
                            )
                            .child(format!("{percent}%")),
                    ),
                ),
            )
            .child(
                div()
                    .id("java-set-ui-scale-slider")
                    .debug_selector(|| "java-set-ui-scale-slider".into())
                    .with_animation("java-set-ui-size-enter", enter, |el, delta| {
                        let t = delta.clamp(0.0, 1.0);
                        el.opacity(t).mt(rem(10.0 * (1.0 - t)))
                    })
                    .child(MaterialSlider::new(&slider, "Size")),
            );
        div()
            .flex()
            .flex_col()
            .id("java-set-compact-block")
            .debug_selector(|| "java-set-compact-block".into())
            .child(
                switch_row(
                    cx,
                    "java-set-compact-ui",
                    "Compact UI",
                    "Draw the whole launcher smaller — text, controls and everything they sit in — so more fits on the screen.",
                    compact,
                    |this, on, _window, cx| this.set_compact_ui(*on, cx),
                ),
            )
            .when(compact, |col| col.child(size_row))
            .into_any_element()
    }

    fn remove_custom_palette(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx < self.settings.data.custom_palettes.len() {
            self.settings.data.custom_palettes.remove(idx);
            self.save_settings_status("Palette removed.", cx);
        }
    }

    /// Persist the live settings copy to `settings.json`.
    pub(super) fn save_settings_now(&mut self, cx: &mut Context<Self>) {
        match crate::launcher::data::save_settings(&self.settings.data) {
            Ok(()) => {
                if let Ok(path) = crate::launcher::data::settings_path() {
                    tracing::debug!("Settings saved — {}", path.display());
                }
            }
            Err(e) => {
                tracing::error!("Could not save settings: {e}");
                self.settings.status = Some((format!("Could not save settings: {e}"), true));
            }
        }
        cx.notify();
    }

    /// Persist, then show a settings-page status line.
    pub(super) fn save_settings_status(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.save_settings_now(cx);
        self.settings.status = Some((msg.to_string(), false));
        cx.notify();
    }

    // ── Background actions ──────────────────────────────────────────────────

    /// Scan the launcher data folders on the background executor.
    pub(super) fn start_storage_scan(&mut self, cx: &mut Context<Self>) {
        self.settings.storage_scanning = true;
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move {
                    let instances = config::java_instances_dir()
                        .map(|d| dir_size(&d))
                        .unwrap_or(0)
                        + config::rust_instances_dir()
                            .map(|d| dir_size(&d))
                            .unwrap_or(0);
                    let assets = config::assets_dir().map(|d| dir_size(&d)).unwrap_or(0);
                    let catalog = config::html_dir().map(|d| dir_size(&d)).unwrap_or(0);
                    StorageReport {
                        instances,
                        assets,
                        catalog,
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.storage = Some(report);
                this.settings.storage_scanning = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Clear the icon cache or the cached catalog JSONs (background).
    fn clear_settings_cache(&mut self, which: &'static str, cx: &mut Context<Self>) {
        if self.settings.cache_busy.is_some() {
            return;
        }
        self.settings.cache_busy = Some(which);
        self.settings.status = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dir = match which {
                        "icons" => config::icons_cache_dir(),
                        _ => config::html_dir(),
                    }
                    .map_err(|e| e.to_string())?;
                    clear_dir_contents(&dir).map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.cache_busy = None;
                match result {
                    Ok(removed) => {
                        tracing::info!("Cleared {which} cache ({removed} entries)");
                        this.settings.status = Some((
                            format!("Cleared the {which} cache — {removed} entries removed."),
                            false,
                        ));
                        this.start_storage_scan(cx);
                    }
                    Err(e) => {
                        tracing::error!("Could not clear the {which} cache: {e}");
                        this.settings.status =
                            Some((format!("Could not clear the {which} cache: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Re-create any missing launcher data folders (background).
    fn repair_launcher_folders(&mut self, cx: &mut Context<Self>) {
        if self.settings.repairing {
            return;
        }
        self.settings.repairing = true;
        self.settings.status = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { config::ensure_layout().map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.repairing = false;
                match result {
                    Ok(()) => {
                        this.settings.status =
                            Some(("Launcher folders verified and repaired.".to_string(), false));
                    }
                    Err(e) => {
                        tracing::error!("Folder repair failed: {e}");
                        this.settings.status = Some((format!("Folder repair failed: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ── Account actions (Settings ▸ Account) ──────────────────────────────────

    // ── Java settings actions ───────────────────────────────────────────────

    /// Probe the configured / detected java runtime and capture its
    /// `java -version` banner (background).
    pub(super) fn start_java_probe(&mut self, cx: &mut Context<Self>) {
        if self.settings.java_probing {
            return;
        }
        self.settings.java_probing = true;
        let custom = self.settings.data.java.java_path.trim().to_string();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // A configured custom path wins when it exists and answers
                    // `java -version`; otherwise detect a managed runtime or a
                    // system JDK (JAVA_HOME / PATH / common install folders).
                    if !custom.is_empty() {
                        if let Some((_major, banner)) = jm::probe_java_info(Path::new(&custom)) {
                            return (Some(custom), Some(banner));
                        }
                    }
                    match jm::detect_any_java() {
                        Some((path, _major, banner)) => {
                            (Some(path.to_string_lossy().into_owned()), Some(banner))
                        }
                        None => (None, None),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_probing = false;
                this.settings.java_probe = Some((result.0, result.1));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Store a picked/detected executable in the right persisted slot and
    /// drop its text input so the next render re-seeds from the new value.
    fn set_java_executable(&mut self, major: Option<u32>, path: String, cx: &mut Context<Self>) {
        if let Some(major) = major {
            self.settings
                .data
                .java
                .pinned_java_paths
                .insert(major.to_string(), path);
            self.settings.java_pinned_inputs.remove(&major);
        } else {
            self.settings.data.java.java_path = path;
            self.settings.java_path_input = None;
        }
        self.save_settings_now(cx);
    }

    /// Native file picker for the main Java executable or a pinned Java
    /// version, followed by a `java -version` check.
    pub(super) fn browse_java_path(&mut self, major: Option<u32>, cx: &mut Context<Self>) {
        let prompt = match major {
            Some(major) => format!("Choose the Java {major} executable"),
            None => "Choose the Java executable".to_string(),
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let path_str = path.to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| {
                    this.set_java_executable(major, path_str.clone(), cx);
                    if major.is_none() {
                        this.settings.java_probing = true;
                        this.settings.java_probe = Some((Some(path_str.clone()), None));
                    }
                    this.settings.status =
                        Some(("Checking the selected Java executable…".to_string(), false));
                    cx.notify();
                });
                let probe_path = path.clone();
                let info = cx
                    .background_executor()
                    .spawn(async move { jm::probe_java_info(&probe_path) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if major.is_none() {
                        this.settings.java_probing = false;
                    }
                    match info {
                        Some((found, banner)) => {
                            if major.is_none() {
                                this.settings.java_probe =
                                    Some((Some(path_str.clone()), Some(banner.clone())));
                            }
                            if let Some(want) = major {
                                if found != want {
                                    this.settings.status = Some((
                                        format!(
                                            "Selected file is Java {found}, expected Java {want}."
                                        ),
                                        true,
                                    ));
                                    cx.notify();
                                    return;
                                }
                            }
                            this.settings.status =
                                Some((format!("Java {found} selected — {banner}"), false));
                        }
                        None => {
                            if major.is_none() {
                                this.settings.java_probe = Some((Some(path_str.clone()), None));
                            }
                            this.settings.status = Some((
                                format!("Not a runnable Java executable: {path_str}"),
                                true,
                            ));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Auto-detect a runnable Java (or one matching `major`) and store it.
    pub(super) fn detect_java_path(&mut self, major: Option<u32>, cx: &mut Context<Self>) {
        let label = match major {
            Some(major) => format!("Java {major}"),
            None => "Java".to_string(),
        };
        self.settings.status = Some((format!("Detecting {label}…"), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    match major {
                        Some(major) => jm::detect_java_for_major(major),
                        None => jm::detect_any_java(),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match found {
                    Some((path, found_major, banner)) => {
                        let path_str = path.to_string_lossy().into_owned();
                        this.set_java_executable(major, path_str.clone(), cx);
                        if major.is_none() {
                            this.settings.java_probe =
                                Some((Some(path_str.clone()), Some(banner.clone())));
                        }
                        this.settings.status = Some((
                            format!("Detected Java {found_major} at {path_str} — {banner}"),
                            false,
                        ));
                    }
                    None => {
                        this.settings.status = Some((
                            match major {
                                Some(major) => format!(
                                    "No Java {major} runtime found — use Browse to pick java.exe."
                                ),
                                None => "No Java runtime found — use Browse to pick java.exe."
                                    .to_string(),
                            },
                            true,
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Run `java -version` on the selected executable and every pinned Java
    /// path, reporting the results inside the Java Installation card.
    pub(super) fn test_java_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.java_testing {
            return;
        }
        self.settings.java_testing = true;
        self.settings.java_test_results = None;
        self.settings.status = Some(("Testing Java settings…".to_string(), false));
        cx.notify();

        let main_path = self.settings.data.java.java_path.trim().to_string();
        let pinned: Vec<(u32, String)> = JAVA_MAJOR_CHOICES
            .iter()
            .filter_map(|major| {
                let path = self
                    .settings
                    .data
                    .java
                    .pinned_java_paths
                    .get(&major.to_string())
                    .map(|p| p.trim().to_string())
                    .unwrap_or_default();
                if path.is_empty() {
                    None
                } else {
                    Some((*major, path))
                }
            })
            .collect();

        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    let mut lines: Vec<(String, String, bool)> = Vec::new();
                    if !main_path.is_empty() {
                        match jm::probe_java_info(Path::new(&main_path)) {
                            Some((major, banner)) => lines.push((
                                "Java executable".to_string(),
                                format!("Java {major} — {banner}"),
                                true,
                            )),
                            None => lines.push((
                                "Java executable".to_string(),
                                format!("Not runnable: {main_path}"),
                                false,
                            )),
                        }
                    } else {
                        match jm::detect_any_java() {
                            Some((path, major, banner)) => lines.push((
                                "Java executable".to_string(),
                                format!("Java {major} — {banner} ({})", path.display()),
                                true,
                            )),
                            None => lines.push((
                                "Java executable".to_string(),
                                "No Java runtime detected — use Detect or Browse.".to_string(),
                                false,
                            )),
                        }
                    }
                    for (wanted, path) in pinned {
                        match jm::probe_java_info(Path::new(&path)) {
                            Some((major, banner)) if major == wanted => lines.push((
                                format!("Java {wanted}"),
                                format!("Java {major} — {banner}"),
                                true,
                            )),
                            Some((major, banner)) => lines.push((
                                format!("Java {wanted}"),
                                format!("Points to Java {major}, expected {wanted} — {banner}"),
                                false,
                            )),
                            None => lines.push((
                                format!("Java {wanted}"),
                                format!("Not runnable: {path}"),
                                false,
                            )),
                        }
                    }
                    lines
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_testing = false;
                let failures = results.iter().filter(|(_, _, ok)| !ok).count();
                this.settings.java_test_results = Some(results);
                this.settings.status = Some(if failures == 0 {
                    (
                        "Java settings tested — every runtime answered java -version.".to_string(),
                        false,
                    )
                } else {
                    (
                        format!("Java settings tested — {failures} problem(s) found."),
                        true,
                    )
                });
                cx.notify();
            });
        })
        .detach();
    }

    // ── JavaManager actions (Settings ▸ Java installation) ───────────────

    /// Pull `downloaded.json` from disk into the page's installed list.
    fn reload_settings_java_installed(&mut self) {
        self.settings.java_installed = jm::load_downloaded().unwrap_or_default();
        let installed = &self.settings.java_installed;
        self.settings.java_checked.retain(|(provider, key)| {
            installed
                .java
                .installed
                .get(provider)
                .and_then(|map| map.get(key))
                .is_some()
        });
    }

    /// Whether `provider` currently has a catalog offer for Java `major`.
    fn provider_has_source_major(&self, provider: &str, major: u32) -> bool {
        self.settings
            .java_sources
            .as_ref()
            .and_then(|s| s.java.source.get(provider))
            .map(|m| {
                m.values()
                    .any(|e| jm::java_major(&e.version) == Some(major))
            })
            .unwrap_or(false)
    }

    /// Open the Java Downloader sub-page, optionally pre-selecting a provider
    /// and steering to a provider that offers `major` (used by Pinned Java
    /// "Download" and the Install button).
    pub(super) fn open_java_downloader(
        &mut self,
        provider: Option<&str>,
        major: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if let Some(provider) = provider {
            if JAVA_DOWNLOADER_PROVIDERS.contains(&provider) {
                self.settings.java_downloader_provider = provider.to_string();
            }
        }
        if let Some(major) = major {
            let current = self.settings.java_downloader_provider.clone();
            if !self.provider_has_source_major(&current, major) {
                if let Some(next) = JAVA_DOWNLOADER_PROVIDERS
                    .iter()
                    .find(|p| self.provider_has_source_major(p, major))
                {
                    if *next != current.as_str() {
                        self.settings.java_downloader_provider = (*next).to_string();
                    }
                }
            }
        }
        self.settings.java_tools_open = true;
        self.open_menu = None;
        self.start_settings_java_manager(cx);
        cx.notify();
    }

    pub(super) fn close_java_downloader(&mut self, cx: &mut Context<Self>) {
        if self.settings.java_installing_provider.is_some() {
            return;
        }
        self.settings.java_tools_open = false;
        self.open_menu = None;
        cx.notify();
    }

    /// Reload the installed list and provider catalog when Settings ▸ Java
    /// installation is shown. A stale/missing catalog is refreshed in the
    /// background while any cached offers stay visible.
    pub(super) fn start_settings_java_manager(&mut self, cx: &mut Context<Self>) {
        self.reload_settings_java_installed();
        if let Some(sources) = jm::load_sources()
            .ok()
            .filter(|s| !s.java.source.is_empty())
        {
            self.settings.java_sources = Some(sources);
        }
        if self.settings.java_sources.is_none() || jm::sources_stale() {
            self.refresh_settings_java_sources(cx);
        }
        cx.notify();
    }

    /// Fetch `javasource.json` from Mojang / Azul / Adoptium in the background.
    pub(super) fn refresh_settings_java_sources(&mut self, cx: &mut Context<Self>) {
        if self.settings.java_sources_loading {
            return;
        }
        self.settings.java_sources_loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { jm::refresh_sources_blocking().map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_sources_loading = false;
                match result {
                    Ok(sources) => {
                        this.settings.java_sources = Some(sources);
                    }
                    Err(e) => {
                        tracing::warn!("Java provider refresh failed: {e}");
                        this.settings.status =
                            Some((format!("Could not load Java providers: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn select_settings_java_provider(
        &mut self,
        provider: String,
        cx: &mut Context<Self>,
    ) {
        if self.settings.java_installing_provider.is_some() {
            return;
        }
        if JAVA_DOWNLOADER_PROVIDERS.contains(&provider.as_str()) {
            self.settings.java_downloader_provider = provider;
        }
        self.open_menu = None;
        cx.notify();
    }

    /// Download + extract one provider/key offer chosen in Java Downloader.
    /// Unlike the preparing-flow picker, no instance is touched: the runtime
    /// simply becomes available to every instance.
    pub(super) fn install_settings_java_offer(
        &mut self,
        provider: String,
        key: String,
        cx: &mut Context<Self>,
    ) {
        if self.settings.java_installing_provider.is_some() {
            return;
        }
        let Some(entry) = self
            .settings
            .java_sources
            .as_ref()
            .and_then(|s| s.java.source.get(&provider))
            .and_then(|m| m.get(&key))
            .cloned()
        else {
            self.settings.status = Some((
                format!(
                    "{} does not offer Java {} right now.",
                    provider_label(&provider),
                    key
                ),
                true,
            ));
            cx.notify();
            return;
        };

        self.settings.java_installing_provider = Some(provider.clone());
        self.settings.java_installing_key = Some(key.clone());
        self.settings.java_install_fraction = 0.0;
        self.settings.status = Some((
            format!(
                "Installing Java {} from {}…",
                entry.version,
                provider_label(&provider)
            ),
            false,
        ));
        let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let total = Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.settings.java_install_progress = Some((Arc::clone(&progress), Arc::clone(&total)));
        cx.notify();

        let exec = cx.background_executor().clone();
        let link = entry.download_link.clone();
        let provider_for_install = provider.clone();
        let key_for_install = key.clone();
        let key_for_status = key.clone();
        let provider_for_status = provider.clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                let installed = jm::install_with_progress(
                    &provider_for_install,
                    &key_for_install,
                    &link,
                    {
                        let progress = Arc::clone(&progress);
                        let total = Arc::clone(&total);
                        move |done, tot| {
                            progress.store(done, std::sync::atomic::Ordering::Relaxed);
                            total.store(tot, std::sync::atomic::Ordering::Relaxed);
                        }
                    },
                );
                // Make sure the freshly installed runtime actually starts and
                // answers `java -version` before reporting success.
                let verified = match &installed {
                    Ok(_) => jm::installed_java_exe(&provider_for_install, &key_for_install)
                        .and_then(|exe| jm::probe_java_info(&exe)),
                    Err(_) => None,
                };
                (installed, verified)
            });
            let (result, verified) = result.await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_installing_provider = None;
                this.settings.java_installing_key = None;
                this.settings.java_install_progress = None;
                match result {
                    Ok(entry) => {
                        match &verified {
                            Some((major, banner)) => tracing::info!(
                                "Java installed — {} ({}) from {} — verified: Java {major} ({banner})",
                                entry.version,
                                key_for_status,
                                provider_label(&provider_for_status)
                            ),
                            None => tracing::warn!(
                                "Java installed — {} ({}) from {}, but it did not answer java -version",
                                entry.version,
                                key_for_status,
                                provider_label(&provider_for_status)
                            ),
                        }
                        this.reload_settings_java_installed();
                        if verified.is_some() {
                            this.java_runtime = JavaRuntimeState::Found;
                        }
                        this.settings.status = Some(match verified {
                            Some((major, banner)) => (
                                format!(
                                    "Java {} installed from {} — verified: Java {major} ({banner})",
                                    entry.version,
                                    provider_label(&provider_for_status)
                                ),
                                false,
                            ),
                            None => (
                                format!(
                                    "Java {} installed from {}, but it did not answer java -version. Try reinstalling.",
                                    entry.version,
                                    provider_label(&provider_for_status)
                                ),
                                true,
                            ),
                        });
                        this.refresh_instances();
                    }
                    Err(e) => {
                        tracing::error!("Java install failed: {e}");
                        this.settings.status = Some((format!("Java install failed: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Toggle one installed card's checkbox.
    pub(super) fn toggle_java_checked(
        &mut self,
        provider: String,
        key: String,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        if checked {
            self.settings.java_checked.insert((provider, key));
        } else {
            self.settings.java_checked.remove(&(provider, key));
        }
        cx.notify();
    }

    pub(super) fn clear_java_checked(&mut self, cx: &mut Context<Self>) {
        self.settings.java_checked.clear();
        cx.notify();
    }

    /// Open the remove-confirmation dialog for one managed runtime, out of
    /// the row's Remove button (`remove` is its id).
    pub(super) fn ask_remove_settings_java(
        &mut self,
        provider: String,
        version: String,
        remove: &str,
        cx: &mut Context<Self>,
    ) {
        self.ask_remove_settings_java_list(vec![(provider, version)], remove, cx);
    }

    /// Floating-menu Delete: confirm every checked runtime, out of that button.
    pub(super) fn ask_remove_checked_java(&mut self, cx: &mut Context<Self>) {
        let items: Vec<(String, String)> = self.settings.java_checked.iter().cloned().collect();
        if !items.is_empty() {
            self.ask_remove_settings_java_list(items, JAVA_SELECTED_DELETE, cx);
        }
    }

    /// The question grows out of the button that asked for it (`pressed`).
    pub(super) fn ask_remove_settings_java_list(
        &mut self,
        items: Vec<(String, String)>,
        pressed: &str,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty()
            || self.settings.java_removing.is_some()
            || self.settings.java_installing_provider.is_some()
        {
            return;
        }
        self.settings.java_remove_confirm = Some(items);
        // The selection menu's Delete is a tonal pill, and that is what the
        // window shows again on the way back; a row's Remove is an icon on
        // the row's card, which is what the window starts as.
        let tonal = pressed == JAVA_SELECTED_DELETE;
        self.travel_open_keyed(
            JAVA_REMOVE,
            pressed,
            if tonal { 20.0 } else { 16.0 },
            if tonal {
                ColorRole::SECONDARY_CONTAINER
            } else {
                ColorRole::SURFACE_CONTAINER_HIGHEST
            },
            tonal.then(|| Face::Button {
                id: "java-set-selected-delete-face",
                variant: ButtonVariant::Tonal,
                size: ButtonSize::Small,
                icon: Some("delete"),
                trailing: false,
                label: "1. Delete".into(),
                chip: None,
            }),
            cx,
        );
    }

    /// [`Self::travel_open`] for a dialog that many buttons open — a Remove on
    /// every row: the button that was pressed recorded its rect under its id
    /// (`keyed_trigger`), and the dialog grows out of that one, never out of
    /// another row's. One that never painted leaves it no origin: it fades in.
    fn travel_open_keyed(
        &mut self,
        site: &'static str,
        pressed: &str,
        corner: f32,
        ink: ColorRole,
        face: Option<Face>,
        cx: &mut Context<Self>,
    ) {
        let origin = self
            .settings
            .confirm_buttons
            .lock()
            .ok()
            .and_then(|buttons| buttons.get(pressed).copied())
            .map(|bounds| Control::new(bounds, corner, color(ink), face));
        let now = self.now_ms();
        self.dialogs.travels.entry(site).or_default().show(now, origin);
        cx.notify();
    }

    /// Whether `site`'s dialog is already on its way back into its trigger:
    /// a press on the scrim, or its Cancel, then changes nothing — the way
    /// back must not be sent off a second time (the spring would jump).
    pub(super) fn travel_closing(&self, site: &str) -> bool {
        self.dialogs.travels.get(site).is_some_and(|travel| travel.motion.closing)
    }

    /// Cancel, Escape or the scrim: the question shrinks back into the button
    /// that asked for it. The runtimes stay asked for until it has arrived —
    /// the dialog names them on the way.
    fn cancel_remove_settings_java(&mut self, cx: &mut Context<Self>) {
        if self.travel_closing(JAVA_REMOVE) {
            return;
        }
        self.travel_close(JAVA_REMOVE, cx);
    }

    /// Delete managed runtime folders + their `downloaded.json` entries.
    pub(super) fn remove_settings_java_list(
        &mut self,
        items: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.settings.java_remove_confirm = None;
        // The removal is under way: the question leaves at once.
        self.travel_drop(JAVA_REMOVE);
        if items.is_empty()
            || self.settings.java_removing.is_some()
            || self.settings.java_installing_provider.is_some()
        {
            return;
        }
        let first = items[0].clone();
        let count = items.len();
        self.settings.java_removing = Some(first.clone());
        self.settings.status = Some((
            if count == 1 {
                format!("Removing Java {}…", first.1)
            } else {
                format!("Removing {count} Java runtimes…")
            },
            false,
        ));
        cx.notify();
        let label = if count == 1 {
            format!("Java {}", first.1)
        } else {
            format!("{count} Java runtimes")
        };
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let mut removed = 0usize;
                    let mut missing = 0usize;
                    let mut errors: Vec<String> = Vec::new();
                    for (provider, version) in items {
                        match jm::uninstall(&provider, &version) {
                            Ok(true) => removed += 1,
                            Ok(false) => missing += 1,
                            Err(e) => errors.push(format!("{version}: {e}")),
                        }
                    }
                    (removed, missing, errors)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_removing = None;
                this.reload_settings_java_installed();
                match outcome {
                    (removed, missing, errors) if errors.is_empty() => {
                        let mut msg = if removed > 0 {
                            format!("Removed {label}.")
                        } else {
                            format!("{label} was not in downloaded.json.")
                        };
                        if missing > 0 && removed > 0 {
                            msg.push_str(&format!(" {missing} already missing."));
                        }
                        this.settings.status = Some((msg, removed == 0));
                        if removed > 0 {
                            this.refresh_instances();
                        }
                    }
                    (removed, missing, errors) => {
                        tracing::error!("Java removal failed: {}", errors.join("; "));
                        let mut msg = format!("Could not remove {label}: {}", errors.join("; "));
                        if removed > 0 {
                            msg.push_str(&format!(" ({removed} removed)"));
                        }
                        if missing > 0 {
                            msg.push_str(&format!(" ({missing} already missing)"));
                        }
                        this.settings.status = Some((msg, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Floating-menu Duplicate: copy every checked runtime on disk and in
    /// `downloaded.json`.
    pub(super) fn duplicate_checked_java(&mut self, cx: &mut Context<Self>) {
        if self.settings.java_duplicating
            || self.settings.java_removing.is_some()
            || self.settings.java_installing_provider.is_some()
        {
            return;
        }
        let items: Vec<(String, String)> = self.settings.java_checked.iter().cloned().collect();
        if items.is_empty() {
            return;
        }
        let count = items.len();
        self.settings.java_duplicating = true;
        self.settings.status = Some((
            if count == 1 {
                "Duplicating Java runtime…".to_string()
            } else {
                format!("Duplicating {count} Java runtimes…")
            },
            false,
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let mut duplicated = 0usize;
                    let mut errors: Vec<String> = Vec::new();
                    for (provider, key) in items {
                        match jm::duplicate(&provider, &key) {
                            Ok(_) => duplicated += 1,
                            Err(e) => errors.push(format!("{key}: {e}")),
                        }
                    }
                    (duplicated, errors)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.java_duplicating = false;
                this.reload_settings_java_installed();
                match outcome {
                    (duplicated, errors) if errors.is_empty() => {
                        this.settings.java_checked.clear();
                        this.settings.status = Some((
                            if duplicated == 1 {
                                "Duplicated 1 Java runtime.".to_string()
                            } else {
                                format!("Duplicated {duplicated} Java runtimes.")
                            },
                            false,
                        ));
                    }
                    (duplicated, errors) => {
                        tracing::error!("Java duplicate failed: {}", errors.join("; "));
                        this.settings.status = Some((
                            format!("Duplicated {duplicated}; failed: {}", errors.join("; ")),
                            true,
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Persist the selected pinned Java installation.
    pub(super) fn select_pinned_java(
        &mut self,
        provider: String,
        key: String,
        cx: &mut Context<Self>,
    ) {
        self.settings.data.java.pinned_java_provider = provider;
        self.settings.data.java.pinned_java_version = key;
        self.save_settings_status("Pinned Java installation saved.", cx);
    }

    pub(super) fn clear_pinned_java(&mut self, cx: &mut Context<Self>) {
        self.settings.data.java.pinned_java_provider.clear();
        self.settings.data.java.pinned_java_version.clear();
        self.save_settings_status("Pinned Java installation cleared.", cx);
    }

    pub(super) fn set_java_pin_query(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.java_pin_query = query.clone();
        if let Some(input) = self.settings.java_pin_input.clone() {
            input.update(cx, |state, cx| state.set_value(query, window, cx));
        }
        cx.notify();
    }

    /// Map a user's pinned-Java search text ("1.8", "8", "17.0.9", ...) to a
    /// major in `offered`.
    fn major_from_java_query(query: &str, offered: &[u32]) -> Option<u32> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        let normalized = if let Some(rest) = q.strip_prefix("1.") {
            rest
        } else {
            q
        };
        let digits: String = normalized
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits
            .parse::<u32>()
            .ok()
            .filter(|major| offered.contains(major))
    }

    pub(super) fn download_for_pin_query(&mut self, cx: &mut Context<Self>) {
        let offered = jm::offered_majors(self.settings.java_sources.as_ref());
        let major = Self::major_from_java_query(&self.settings.java_pin_query, &offered);
        self.open_java_downloader(None, major, cx);
    }

    /// Poll the settings-page install progress so the spinner/bar animates.
    pub(super) fn tick_settings_java_install(&mut self) -> bool {
        let Some((done, total)) = &self.settings.java_install_progress else {
            return false;
        };
        let d = done.load(std::sync::atomic::Ordering::Relaxed);
        let t = total.load(std::sync::atomic::Ordering::Relaxed);
        self.settings.java_install_fraction = if t == 0 {
            0.0
        } else {
            (d as f32 / t as f32).clamp(0.0, 1.0)
        };
        true
    }

    /// List the client jars under `launcher/assets/download` (background).
    pub(super) fn start_jar_scan(&mut self, cx: &mut Context<Self>) {
        self.settings.jars_scanning = true;
        cx.spawn(async move |this, cx| {
            let jars = cx
                .background_executor()
                .spawn(async move { downloads::list_client_jars() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.jars = jars;
                this.settings.jars_scanning = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Download a version's client jar into the maven layout (background).
    pub(super) fn download_client_jar(&mut self, version: String, cx: &mut Context<Self>) {
        if self.settings.jar_download.is_some() {
            return;
        }
        self.settings.jar_download = Some(version.clone());
        self.settings.status = Some((format!("Downloading the {version} client jar…"), false));
        cx.spawn(async move |this, cx| {
            let version_in = version.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    downloads::download_client_jar_blocking(&version_in).map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.jar_download = None;
                match result {
                    Ok(dest) => {
                        this.settings.status =
                            Some((format!("Client jar saved to {}", dest.display()), false));
                        this.start_jar_scan(cx);
                    }
                    Err(e) => {
                        tracing::error!("Client jar download failed: {e}");
                        this.settings.status =
                            Some((format!("Could not download {version}: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Delete a downloaded client jar (background).
    fn delete_client_jar(&mut self, name: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let name_in = name.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        downloads::delete_client_jar(&name_in).map_err(|e| e.to_string())
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(true) => {
                        this.settings.status = Some((format!("Deleted {name}."), false));
                        this.start_jar_scan(cx);
                    }
                    Ok(false) => {
                        this.settings.status =
                            Some((format!("{name} was not in the jar folder."), true));
                    }
                    Err(e) => {
                        this.settings.status = Some((format!("Could not delete: {e}"), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ── Java settings inputs (lazily created, seeded from settings.json) ────

    /// Create-or-return a settings text input that persists `value` into
    /// `settings.json` on every change (a tiny atomic write). The field's
    /// text is its floating label, set at the TextField (one morphing
    /// label per field — no second placeholder text).
    fn ensure_settings_input(
        slot: &mut Option<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        _placeholder: &'static str,
        seed: String,
        apply: impl Fn(&mut JavaClientView, String, &mut Context<Self>) + 'static,
    ) -> Entity<InputState> {
        if slot.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |state, cx| {
                state.set_value(seed, window, cx);
            });
            cx.observe(&input, move |this, input, cx| {
                let value = input.read(cx).value().to_string();
                apply(this, value, cx);
            })
            .detach();
            *slot = Some(input);
        }
        slot.clone().unwrap()
    }

    /// Create-or-return the pinned Java executable path input for `major`,
    /// seeded from `java.pinned_java_paths` and persisted on every change.
    fn ensure_pinned_java_input(
        &mut self,
        major: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if !self.settings.java_pinned_inputs.contains_key(&major) {
            let key = major.to_string();
            let seed = self
                .settings
                .data
                .java
                .pinned_java_paths
                .get(&key)
                .cloned()
                .unwrap_or_default();
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |state, cx| {
                state.set_value(seed, window, cx);
            });
            cx.observe(&input, move |this, input, cx| {
                let value = input.read(cx).value().to_string();
                if value.trim().is_empty() {
                    this.settings.data.java.pinned_java_paths.remove(&key);
                } else {
                    this.settings
                        .data
                        .java
                        .pinned_java_paths
                        .insert(key.clone(), value);
                }
                this.save_settings_now(cx);
            })
            .detach();
            self.settings.java_pinned_inputs.insert(major, input);
        }
        self.settings
            .java_pinned_inputs
            .get(&major)
            .cloned()
            .unwrap()
    }

    /// Create-or-return a stepped slider that persists on release. Values
    /// travel as u32 (MB or percent, per the caller's unit).
    fn ensure_stepped_slider(
        slot: &mut Option<Entity<SliderState>>,
        cx: &mut Context<Self>,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        on_release: impl Fn(&mut JavaClientView, u32, &mut Context<Self>) + 'static,
    ) -> Entity<SliderState> {
        if slot.is_none() {
            let entity = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value.clamp(min, max))
            });
            cx.subscribe(&entity, move |this, _state, event: &SliderEvent, cx| {
                if let SliderEvent::Release(v) = event {
                    let raw = v.end().round();
                    on_release(this, (raw as u32).clamp(min as u32, max as u32), cx);
                }
            })
            .detach();
            *slot = Some(entity);
        }
        slot.clone().unwrap()
    }

    // ── Page shell ──────────────────────────────────────────────────────────

    pub(super) fn render_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = self.now_ms();
        let panel_p = self.settings.motion.at(now);

        let top = div()
            .w_full()
            .h(sx(72.0))
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .px(rem(24.0))
            .child(super::page::back_arrow(
                "java-settings-back",
                "Back to the launcher",
                self.settings.motion.back_pressed,
                |this| &mut this.settings.motion,
                |this, cx| this.close_settings(cx),
                cx,
            ))
            .child(
                m3_type(div(), TypeRole::TitleLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Settings"),
            )
            .child(div().flex_1())
            .when_some(self.settings.status.clone(), |el, (msg, is_error)| {
                el.child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(if is_error {
                            ColorRole::ERROR
                        } else {
                            ColorRole::ON_SURFACE_VARIANT
                        }))
                        .max_w(sx(420.0))
                        .truncate()
                        .child(msg),
                )
            });

        // The engine can have changed since the section was picked.
        let available = nav::available(self.engine, self.settings.section);
        if available != self.settings.section {
            self.set_settings_section(available, cx);
        }
        let view = cx.entity().downgrade();
        let nav = self.render_settings_nav(view);
        let section = self.settings.section;
        // The body mounts one frame after the shell (see `body_mounted`):
        // the frame the gear click draws holds the top row and the
        // navigation only.
        let content = if self.settings.body_mounted {
            self.render_settings_section(section, window, cx)
        } else {
            div().into_any_element()
        };

        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .child(nav)
            .child(content);

        super::page::frame(panel_p, top, body)
    }

    /// The left navigation column: one subheader + item list per group.
    fn render_settings_nav(&self, view: WeakEntity<Self>) -> SmoothScrollList {
        let current = self.settings.section;
        // The smooth-scroll pane (gliding wheel) replaces the old raw
        // overflow scroll container; same styles, same children.
        let mut nav = smooth_scroll_list("java-settings-nav")
            .w(sx(300.0))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .px(rem(12.0))
            .py(rem(8.0))
            .gap(rem(2.0));

        for (group_idx, (group_label, items)) in nav::groups(self.engine).iter().enumerate() {
            if items.is_empty() {
                // Group not shipped yet (Java / Rust join with their commits).
                continue;
            }
            nav = nav.child(list_subheader(
                format!("java-settings-group-{group_idx}"),
                *group_label,
            ));
            let segment: Vec<ListItem> = items
                .iter()
                .map(|(section, label, icon_name)| {
                    let section = *section;
                    let item_view = view.clone();
                    ListItem::new(format!("java-settings-nav-{section}"), *label)
                        .leading(ListLeading::Icon(button_icon(icon_name)))
                        .selected(current == section)
                        .on_click(move |_, _window, cx| {
                            let _ = item_view.update(cx, |this, cx| {
                                this.set_settings_section(section, cx);
                            });
                        })
                })
                .collect();
            nav = nav.child(segmented_list(segment));
            nav = nav.child(div().h(rem(6.0)));
        }
        nav
    }

    /// The right content pane for the active section.
    fn render_settings_section(
        &mut self,
        section: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = nav::title(self.engine, section);
        let motion_p = self
            .settings_section_t
            .sample(self.now_ms())
            .clamp(0.0, 1.0);
        let slide = self.settings_section_dir * 18.0 * (1.0 - motion_p);
        // Video 3: the title fades in and rises on the expressive spatial
        // curve when the section changes (a one-shot per section id).
        let title_token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
        let settings_title_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
            title_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(title_token));
        // The body follows 60ms behind the title on the bouncy spring: the
        // animation's total run is stretched by the delay and a gate holds
        // the body at rest until its share starts (the kit's `empty_state`
        // idiom), so it really waits instead of just running slower.
        let body_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        const BODY_DELAY_MS: u64 = 60;
        let settings_body_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
            BODY_DELAY_MS + body_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(body_token));
        let body_gate = (BODY_DELAY_MS as f32
            / (BODY_DELAY_MS + body_token.duration_ms) as f32)
            .clamp(0.0, 0.9);

        let pane = match section {
            SECTION_ACCOUNT => self.render_settings_account(cx),
            SECTION_APPEARANCE => self.render_settings_appearance(window, cx),
            SECTION_LAUNCH => self.render_settings_launch(cx),
            SECTION_ADVANCED => self.render_settings_advanced(window, cx),
            SECTION_RESOURCES => self.render_settings_resources(cx),
            SECTION_JAVA_INSTALL => self.render_settings_java_install(window, cx),
            SECTION_MINECRAFT => self.render_settings_minecraft_install(cx),
            SECTION_JAVA_OPTIONS => self.render_settings_java_options(window, cx),
            SECTION_MOBILE => self.render_settings_mobile_options(window, cx),
            SECTION_GRAPHIC_ENGINE => self.render_settings_graphic_engine(window, cx),
            SECTION_UPDATE => self.render_settings_update(cx),
            SECTION_RUST => self.render_settings_rust(cx),
            SECTION_HORIZON => self.render_settings_horizon(window, cx),
            SECTION_SUNRISE => self.render_settings_sunrise(),
            _ => self.render_settings_troubleshoot(cx),
        };

        // The smooth-scroll pane (gliding wheel) replaces the old raw
        // overflow scroll container; same styles, same children. The id
        // carries the section: the handle is keyed by it, so every section
        // keeps its own scroll place, and Settings does not reopen a
        // section at the offset another one was left at.
        smooth_scroll_list(SharedString::from(format!(
            "java-settings-content-{section}"
        )))
            .flex_1()
            .min_w_0()
            .h_full()
            .px(rem(28.0))
            .py(rem(20.0))
            .flex()
            .flex_col()
            .gap(rem(14.0))
            // Relative paint offset instead of margin: the slide never
            // reflows the page or the scroll extent, and once settled it is 0.
            .child(
                div()
                    .w_full()
                    // Keep the whole section at its natural height so the
                    // scroll viewport scrolls instead of compressing cards:
                    // GPUI flex children shrink by default, which collapsed
                    // supporting text over body controls.
                    .flex_shrink_0()
                    .relative()
                    .left(sx(slide))
                    .opacity((0.35 + 0.65 * motion_p).clamp(0.0, 1.0))
                    .flex()
                    .flex_col()
                    .gap(rem(14.0))
                    .child(
                        // Video 3: the title fades in and rises ~10px when
                        // the section changes. The animation's own id
                        // carries the section number — gpui keys a
                        // one-shot by its wrapper's id, not by the element
                        // inside it — so it replays on every switch.
                        div()
                            .id(SharedString::from(format!(
                                "java-settings-title-{section}"
                            )))
                            .with_animation(
                                SharedString::from(format!(
                                    "java-settings-title-{section}"
                                )),
                                settings_title_anim,
                                move |el, delta| {
                                    let t = delta.clamp(0.0, 1.0);
                                    el.opacity(t).mt(px(10.0 * (1.0 - t)))
                                },
                            )
                            .child(section_header(
                                title,
                                "Changes save to settings.json the moment you make them.",
                            )),
                    )
                    .child(
                        // Video 3: the body rises in behind the title on the
                        // bouncy spring (the kit's `empty_state` idiom: a
                        // stretched run plus a delay gate). Replays per
                        // section through the animation's id, like the title.
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .id(SharedString::from(format!(
                                "java-settings-body-{section}"
                            )))
                            .with_animation(
                                SharedString::from(format!(
                                    "java-settings-body-{section}"
                                )),
                                settings_body_anim,
                                move |el, delta| {
                                    // Held at rest until the delay gate opens.
                                    let t = if body_gate > 0.0 {
                                        ((delta - body_gate) / (1.0 - body_gate))
                                            .clamp(0.0, 1.0)
                                    } else {
                                        delta.clamp(0.0, 1.0)
                                    };
                                    el.opacity(t).mt(px(12.0 * (1.0 - t)))
                                },
                            )
                            .child(pane),
                    ),
            )
            .into_any_element()
    }

    // ── Section: Account — accounts only. Sign-in methods are entries of
    // the "Add account" menu; their forms live in the Add-account dialog.

    fn render_settings_account(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let username =
            crate::launcher::data::active_username().unwrap_or_else(|| "Not signed in".into());
        let kind_label = match crate::launcher::data::active_account_kind() {
            Some("microsoft") => "Microsoft account",
            Some("elyby") => "Ely.By account",
            #[cfg(feature = "offline-login")]
            Some("offline") => "Offline profile",
            _ => "No active session",
        };
        let status = crate::launcher::data::account_status();

        // ── Profile card — the active session ───────────────────────────
        let profile = MaterialCard::new("java-set-account-profile", CardVariant::Filled)
            .rounded(radius(R_CARD))
            .w_full()
            .child(
                div()
                    .w_full()
                    .p(sp(SP_5))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(sp(SP_3))
                    .child(
                        div()
                            .size(rem(2.75))
                            .rounded_full()
                            .bg(color(ColorRole::SECONDARY_CONTAINER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(role_icon(
                                "account_circle",
                                24.0,
                                ColorRole::ON_SECONDARY_CONTAINER,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(rem(2.0))
                            .child(
                                m3_type(div(), TypeRole::TitleMedium)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .truncate()
                                    .child(username),
                            )
                            .child(
                                m3_type(div(), TypeRole::BodySmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(kind_label),
                            ),
                    )
                    .child(status_chip(status.dot_hex(), status.label())),
            );

        // ── Saved accounts (click to switch) ──────────────────────────────
        // The account-switcher rows wear the account's real skin head (the
        // 2D base-face + hat composite) when it has been fetched — the
        // fetch runs once per Java-client lifetime, kicked either by the
        // Skins tab or right here.
        if !self.skin_state.account_fetch_started {
            self.skin_state.account_fetch_started = true;
            self.fetch_account_skin(cx);
        }
        let accounts = crate::launcher::data::saved_accounts();
        let active = crate::launcher::data::active_username();
        // The M3 lists-spec column: own-container rows + the 4px sliver.
        let mut accounts_list = m3_list();
        if accounts.is_empty() {
            accounts_list = accounts_list.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("No saved accounts yet — add one below."),
            );
        } else {
            for (idx, (name, kind)) in accounts.iter().enumerate() {
                let is_active = active.as_deref() == Some(name.as_str());
                let row_view = cx.entity().downgrade();
                let row_name = name.clone();
                // The active Microsoft account wears its fetched skin head
                // (the 2D base-face + hat composite from the Skins tab's
                // fetch); everything else keeps the letter avatar.
                let avatar_el: AnyElement = if *kind == "microsoft" {
                    self.skin_state
                        .account_avatar
                        .clone()
                        .map(|frame| {
                            img(ImageSource::Render(frame))
                                .size(sx(30.0))
                                .rounded(sx(8.0))
                                .into_any_element()
                        })
                        .unwrap_or_else(|| avatar_initial(name, kind).into_any_element())
                } else {
                    avatar_initial(name, kind).into_any_element()
                };
                accounts_list = accounts_list.child(
                    MaterialCard::new(format!("java-set-account-row-{idx}"), CardVariant::Filled)
                        .rounded(radius(R_LIST))
                        .selected(is_active)
                        .w_full()
                        .h(sx(H_LIST_1LINE))
                        .accessibility_label(name.clone())
                        .on_click(move |_, _window, cx| {
                            let _ = row_view.update(cx, |this, cx| {
                                this.switch_account(row_name.clone(), cx);
                            });
                        })
                        .child(
                            div()
                                .w_full()
                                .h_full()
                                .px(sp(SP_4))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(sp(SP_4))
                                .child(avatar_el)
                                .child(
                                    m3_type(div(), TypeRole::BodyMedium)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .truncate()
                                        .flex_1()
                                        .min_w_0()
                                        .child(name.clone()),
                                )
                                .child(
                                    m3_type(div(), TypeRole::LabelSmall)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(match *kind {
                                            "microsoft" => "Microsoft",
                                            "elyby" => "Ely.By",
                                            #[cfg(feature = "offline-login")]
                                            _ => "Offline",
                                            #[cfg(not(feature = "offline-login"))]
                                            _ => "Account",
                                        }),
                                )
                                .when(is_active, |el| {
                                    el.child(role_icon("check", 18.0, ColorRole::PRIMARY))
                                }),
                        ),
                );
            }
        }
        let saved_block = block_card(
            "java-set-accounts-block",
            "manage_accounts",
            "Accounts",
            "Every saved profile — click one to make it the active account.",
            accounts_list,
        );

        // ── Add an account — ONE menu, one entry per sign-in method ───────
        let view = cx.entity().downgrade();
        let add_items = vec![
            menu_item(
                "Microsoft account",
                "login",
                false,
                &view,
                |this, _window, cx| {
                    this.open_add_account_dialog(AddAccountMethod::Microsoft, cx);
                },
            ),
            menu_item(
                "Ely.By account",
                "key",
                false,
                &view,
                |this, _window, cx| {
                    this.open_add_account_dialog(AddAccountMethod::ElyBy, cx);
                },
            ),
        ];
        #[cfg(feature = "offline-login")]
        let add_items = {
            let mut add_items = add_items;
            add_items.push(menu_item(
                "Offline profile",
                "cloud_off",
                false,
                &view,
                |this, _window, cx| {
                    this.open_add_account_dialog(AddAccountMethod::Offline, cx);
                },
            ));
            add_items
        };
        let add_menu = MaterialMenu::new("java-set-add-account-menu").items(add_items);
        let add_body = div().w_full().flex().flex_row().child(self.suck_dropdown(
            "java-set-add-account",
            suck_menu::SuckOrigin::tonal(),
            menu_trigger("java-set-add-account", "Add account", "person_add"),
            add_menu,
            cx,
        ));
        let add_block = block_card(
            "java-set-add-account-block",
            "person_add",
            "Add an account",
            "Pick a sign-in method — its form opens in a dialog.",
            add_body,
        );

        // ── Session actions ──────────────────────────────────────────────
        let actions_body = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(sp(SP_2))
            .child(action_button(
                cx,
                "java-set-account-refresh",
                "refresh",
                "Refresh profile",
                |this, _ev, _window, cx| {
                    this.update_profile(cx);
                },
            ))
            .child(action_button(
                cx,
                "java-set-account-logout",
                "logout",
                "Sign out",
                |this, _ev, _window, cx| {
                    this.logout(cx);
                },
            ));
        let actions_block = block_card(
            "java-set-account-actions-block",
            "logout",
            "Session",
            "Refresh the Microsoft token, or sign out of the active profile.",
            actions_body,
        );

        div()
            .flex()
            .flex_col()
            .gap(sp(SP_3))
            .child(profile)
            .child(saved_block)
            .child(add_block)
            .child(actions_block)
            .into_any_element()
    }

    // ── Section: Appearance (live Material theme) ───────────────────────────

    fn render_settings_appearance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode = parse_theme_mode(&self.settings.data.appearance.mode);
        let contrast = parse_theme_contrast(&self.settings.data.appearance.contrast);
        let selected_id = parse_theme_id(&self.settings.data.appearance.theme);
        let selected_name = THEME_CHOICES
            .iter()
            .find(|(id, _)| *id == selected_id)
            .map(|(_, name)| *name)
            .unwrap_or("Baseline");
        // "Background palettes": the palette set below is greyed out and
        // stops taking input; the palette comes from the background block.
        let background_on = self.settings.data.appearance.background_palettes;
        let background_source = self.settings.data.appearance.background_source.clone();
        let background_seed = palette::parse_seed(&self.settings.data.appearance.background_seed)
            .unwrap_or(DEFAULT_BACKGROUND_SEED);

        // Palette swatches: each paints its primary + primary container so
        // the picker shows the real feel of the theme under the current
        // mode + contrast.
        //
        // A swatch is a plain element, not a kit card: twenty cards cost
        // several milliseconds of every Appearance frame (each carries a
        // ripple, a focus ring and an elevation), and the swatch needs
        // none of that. The selected swatch wears the checked card's
        // secondary layer and a ring that springs snug around it; the dot
        // in the middle pops with the same spring.
        let mut swatches = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(rem(8.0))
            .pb(rem(4.0));
        let swatch_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        for (idx, (theme_id, theme_name)) in THEME_CHOICES.iter().enumerate() {
            let scheme = theme_id.scheme(mode, contrast);
            let primary = hex_rgba(scheme.get(ColorRole::PRIMARY).to_argb() & 0xFF_FFFF, 1.0);
            let container = hex_rgba(
                scheme.get(ColorRole::PRIMARY_CONTAINER).to_argb() & 0xFF_FFFF,
                1.0,
            );
            let selected = *theme_id == selected_id && !background_on;
            let theme_key = theme_name.to_ascii_lowercase();
            let face = div()
                .size_full()
                .p(sx(4.0))
                .child(
                    div()
                        .size_full()
                        .rounded(sx(11.0))
                        .bg(container)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(sx(24.0)).rounded_full().bg(primary)),
                );
            // The ring and the pop replay whenever this swatch becomes, or
            // stops being, the selection (the id carries the state).
            let ring = div()
                .id(SharedString::from(format!("java-set-theme-ring-{idx}-{selected}")))
                .absolute()
                .inset_0()
                .rounded(sx(14.0))
                .border_2()
                .border_color(color(ColorRole::SECONDARY))
                .with_animation(
                    "java-set-theme-ring",
                    gpui_kit::Animation::new(std::time::Duration::from_millis(
                        swatch_token.duration_ms,
                    ))
                    .with_easing(folamc_ui_kit::xml::motion::easing(swatch_token)),
                    // Unclamped: the ring lands snug and springs in a
                    // touch past it before settling.
                    |el, delta| el.inset(px(-3.0 * (delta - 1.0).max(0.0))),
                );
            let swatch = div()
                .id(SharedString::from(format!("java-set-theme-{idx}")))
                .debug_selector(move || format!("java-set-theme-swatch-{idx}"))
                .cursor_pointer()
                .size(sx(52.0))
                .rounded(sx(14.0))
                .when(selected, |el| {
                    el.bg(color(ColorRole::SECONDARY).opacity(0.16))
                })
                .hover(|el| {
                    el.bg(color(if selected {
                        ColorRole::SECONDARY
                    } else {
                        ColorRole::ON_SURFACE
                    })
                    .opacity(if selected { 0.24 } else { 0.08 }))
                })
                .active(|el| {
                    el.bg(color(if selected {
                        ColorRole::SECONDARY
                    } else {
                        ColorRole::ON_SURFACE
                    })
                    .opacity(0.12))
                })
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    // The palette set is off while Background palettes is on.
                    if this.settings.data.appearance.background_palettes {
                        return;
                    }
                    this.settings.data.appearance.theme = theme_key.clone();
                    let request = ThemeRequest::of(&this.settings.data);
                    this.save_settings_status("Theme saved.", cx);
                    step_theme(request, window, cx);
                }))
                .child(face)
                .when(selected, |el| el.child(ring));
            swatches = swatches.child(swatch);
        }

        // Mode and Contrast are single-choice rows, so they wear the
        // kit's connected segmented group (video 3): one filled pill that
        // morphs between the options on the fast spatial spring while the
        // labels cross-fade — instead of separate chips that each only
        // toggle their own fill. The group's callback runs on the App, so
        // it reaches the view through a weak handle.
        let mode_view = cx.entity().downgrade();
        let mode_value = if mode == ThemeMode::Dark {
            "dark"
        } else {
            "light"
        };
        let mode_row = div().flex().flex_row().items_center().child(
            ConnectedButtonGroup::new("java-set-mode", "Mode")
                .options([("light", "Light"), ("dark", "Dark")])
                .icon("light", button_icon("light_mode"))
                .icon("dark", button_icon("dark_mode"))
                .selected(mode_value)
                .disabled(background_on)
                .segmented()
                .fit_content()
                .on_change(move |value, window, cx| {
                    let _ = mode_view.update(cx, |this, cx| {
                        this.settings.data.appearance.mode = value.to_string();
                        let request = ThemeRequest::of(&this.settings.data);
                        this.save_settings_status("Mode saved.", cx);
                        step_theme(request, window, cx);
                    });
                }),
        );

        let contrast_view = cx.entity().downgrade();
        let contrast_value = match contrast {
            Contrast::Medium => "medium",
            Contrast::High => "high",
            _ => "standard",
        };
        let contrast_row = div().flex().flex_row().items_center().child(
            ConnectedButtonGroup::new("java-set-contrast", "Contrast")
                .options([
                    ("standard", "Standard"),
                    ("medium", "Medium"),
                    ("high", "High"),
                ])
                .selected(contrast_value)
                .disabled(background_on)
                .segmented()
                .fit_content()
                .on_change(move |value, window, cx| {
                    let _ = contrast_view.update(cx, |this, cx| {
                        this.settings.data.appearance.contrast = value.to_string();
                        let request = ThemeRequest::of(&this.settings.data);
                        this.save_settings_status("Contrast saved.", cx);
                        step_theme(request, window, cx);
                    });
                }),
        );

        // The palette set, greyed while Background palettes is on.
        let palette_set = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            // Greyed while Background palettes is on; the swatches and the
            // two groups are disabled by their own guards/flags.
            .when(background_on, |el| el.opacity(0.38))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Theme palette"),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(format!("Selected: {selected_name}")),
            )
            .child(swatches)
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Mode"),
            )
            .child(mode_row)
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Contrast"),
            )
            .child(contrast_row);

        // ── Background palettes ──
        let source_view = cx.entity().downgrade();
        let source_value: SharedString = match background_source.as_str() {
            "picture" => "picture".into(),
            "color" => "color".into(),
            _ => "wallpaper".into(),
        };
        let source_row = div().flex().flex_row().items_center().child(
            ConnectedButtonGroup::new("java-set-bg-source", "Take the palette from")
                .options([
                    ("picture", "A picture"),
                    ("color", "A colour"),
                    ("wallpaper", "Desktop wallpaper"),
                ])
                .icon("picture", button_icon("image"))
                .icon("color", button_icon("palette"))
                .icon("wallpaper", button_icon("wallpaper"))
                .selected(source_value)
                .disabled(!background_on)
                .segmented()
                .fit_content()
                .on_change(move |value, window, cx| {
                    let _ = source_view.update(cx, |this, cx| {
                        this.set_background_source(value, window, cx)
                    });
                }),
        );
        let picture_label = if background_source == "picture" {
            let name = Path::new(&self.settings.data.appearance.background_picture)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "No picture chosen yet".to_string());
            name
        } else {
            match &self.settings.wallpaper_path {
                Some(path) => path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Desktop wallpaper".to_string()),
                None => "No desktop wallpaper found".to_string(),
            }
        };
        // The generated palette's preview: its primary + container, as the
        // swatches above show theirs. It reads the paint as it glides, so a
        // colour dragged on the pad cross-fades here exactly as it does
        // across the launcher.
        let seed_scheme = theme::scheme();
        let seed_primary = hex_rgba(seed_scheme.get(ColorRole::PRIMARY).to_argb() & 0xFF_FFFF, 1.0);
        let seed_container = hex_rgba(
            seed_scheme.get(ColorRole::PRIMARY_CONTAINER).to_argb() & 0xFF_FFFF,
            1.0,
        );

        let mut source_controls = div().flex().flex_col().gap(rem(8.0));
        if background_source == "color" {
            // The user's own colour: the picker takes the picture's place.
            source_controls = source_controls.child(self.render_color_picker(window, cx));
        } else {
            if background_source == "picture" {
                source_controls = source_controls.child(
                    div().flex().flex_row().items_center().gap(rem(10.0)).child(
                        material_button("java-set-bg-choose", ButtonVariant::Outlined)
                            .icon(button_icon("folder_open"))
                            .disabled(!background_on)
                            .child("Choose picture…")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.choose_background_picture(cx)
                            })),
                    ),
                );
            }
            source_controls = source_controls.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(picture_label),
            );
        }
        // A colour has nothing to regenerate from, so the dice roll a new one.
        let action_row = if background_source == "color" {
            div().flex().flex_row().items_center().gap(rem(10.0)).child(
                material_button("java-set-bg-surprise", ButtonVariant::Tonal)
                    .icon(button_icon("casino"))
                    .disabled(!background_on)
                    .child("Surprise me")
                    .on_click(cx.listener(|this, _, window, cx| this.surprise_color(window, cx))),
            )
        } else {
            div().flex().flex_row().items_center().gap(rem(10.0)).child(
                material_button("java-set-bg-regenerate", ButtonVariant::Tonal)
                    .icon(button_icon("refresh"))
                    .disabled(!background_on)
                    .child("Regenerate")
                    .on_click(cx.listener(|this, _, _, cx| this.generate_background_seed(cx))),
            )
        };
        source_controls = source_controls.child(action_row);

        let background_block = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(switch_row(
                cx,
                "java-set-background-palettes",
                "Background palettes",
                "Generate the palette from a picture, a colour you pick, or the desktop wallpaper. The palette set above is turned off while this is on.",
                background_on,
                |this, on, window, cx| {
                    this.set_background_palettes(*on, window, cx);
                },
            ))
            .when(background_on, |col| {
                col.child(source_row)
                    .child(source_controls)
                    .child(
                        div().flex().flex_row().items_center().gap(rem(10.0)).child(
                            // The live preview of the generated palette.
                            div()
                                .id("java-set-bg-preview")
                                .size(sx(52.0))
                                .rounded(sx(14.0))
                                .bg(seed_container)
                                .border_1()
                                .border_color(color(ColorRole::OUTLINE_VARIANT))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(sx(24.0)).rounded_full().bg(seed_primary)),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!(
                                    "Generated from {} · {}",
                                    match background_source.as_str() {
                                        "picture" => "the picture",
                                        "color" => "your colour",
                                        _ => "the wallpaper",
                                    },
                                    palette::seed_hex(background_seed)
                                )),
                        ),
                    )
            });

        // ── Your palettes ──
        let mut saved_row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for (idx, saved) in self.settings.data.custom_palettes.iter().enumerate() {
            let Some(seed) = palette::parse_seed(&saved.seed) else {
                continue;
            };
            let scheme = gpui_kit_material::color::dynamic::SeedScheme::new(seed)
                .dark(mode == ThemeMode::Dark)
                .scheme();
            let primary = hex_rgba(scheme.get(ColorRole::PRIMARY).to_argb() & 0xFF_FFFF, 1.0);
            let container = hex_rgba(
                scheme.get(ColorRole::PRIMARY_CONTAINER).to_argb() & 0xFF_FFFF,
                1.0,
            );
            let is_current = background_on && seed == background_seed;
            saved_row = saved_row.child(
                MaterialCard::new(format!("java-set-palette-{idx}"), CardVariant::Filled)
                    .selected(is_current)
                    .rounded(sx(14.0))
                    .size(sx(52.0))
                    .accessibility_label(saved.name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_custom_palette(idx, window, cx)
                    }))
                    .child(
                        div().size_full().p(sx(4.0)).child(
                            div()
                                .size_full()
                                .rounded(sx(11.0))
                                .bg(container)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(sx(24.0)).rounded_full().bg(primary)),
                        ),
                    ),
            );
        }
        // Remove buttons: a small row of the names with an x each, so a
        // saved palette can be deleted without a context menu.
        let mut saved_names = div().flex().flex_col().gap(rem(2.0));
        for (idx, saved) in self.settings.data.custom_palettes.iter().enumerate() {
            saved_names = saved_names.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(saved.name.clone()),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelSmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(saved.seed.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        IconButton::new(
                            format!("java-set-palette-remove-{idx}"),
                            button_icon("close"),
                            "Remove this palette",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_custom_palette(idx, cx)
                        })),
                    ),
            );
        }

        // "Save this palette as…": the name field + Save.
        let palette_name_input =
            Self::ensure_settings_input(
                &mut self.settings.palette_name_input,
                window,
                cx,
                "Name this palette",
                String::new(),
                |_this, _value, _cx| {},
            );
        let saved_block = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Your palettes"),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Palettes you saved. Click one to use it."),
            )
            .when(!self.settings.data.custom_palettes.is_empty(), |col| {
                col.child(saved_row).child(saved_names)
            })
            .child(
                div().flex().flex_row().items_end().gap(rem(8.0)).child(
                    // Picture 6: the default variant renders the underline
                    // style — every other settings input carries the
                    // outlined rounded shape, so this one matches too.
                    TextField::new("java-set-palette-name", &palette_name_input)
                        .label("Name this palette")
                        .w(sx(260.0))
                        .variant(TextFieldVariant::Outlined)
                        .shape(TextFieldShape::Rounded),
                )
                .child(
                    material_button("java-set-palette-save", ButtonVariant::Filled)
                        .icon(button_icon("bookmark_add"))
                        .child("Save current palette")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let name = this
                                .settings
                                .palette_name_input
                                .as_ref()
                                .map(|input| input.read(cx).value().to_string())
                                .unwrap_or_default();
                            this.save_current_palette(&name, cx);
                        })),
                ),
            );

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .child(palette_set)
            .child(MaterialDivider::new("java-set-appearance-divider-1"))
            .child(background_block)
            .child(MaterialDivider::new("java-set-appearance-divider-2"))
            .child(saved_block)
            .child(MaterialDivider::new("java-set-appearance-divider-3"))
            .child(self.render_presets(window, cx))
            .child(MaterialDivider::new("java-set-appearance-divider-4"))
            .child(self.render_compact_ui(cx))
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Applied instantly and remembered across restarts."),
            );

        block_card(
            "java-set-appearance-block",
            "palette",
            "Appearance",
            "Material palette, light/dark mode and contrast, or a palette generated from your background.",
            body,
        )
    }

    /// Settings ▸ Appearance ▸ Presets: Theme · Icon · Theme Maker —
    /// the one block the saved palettes and the icon packs share.
    fn render_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.settings.presets_tab;
        let tabs = {
            let view = cx.entity().downgrade();
            div().flex().flex_row().child(
                ConnectedButtonGroup::new("java-set-presets-tabs", "Presets")
                    .options([
                        ("theme", "Theme"),
                        ("icon", "Icon"),
                        ("maker", "Theme Maker"),
                    ])
                    .icon("theme", button_icon("palette"))
                    .icon("icon", button_icon("apps"))
                    .icon("maker", button_icon("construction"))
                    .selected(match tab {
                        1 => "icon",
                        2 => "maker",
                        _ => "theme",
                    })
                    .segmented()
                    .fit_content()
                    .on_change(move |value, _window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.settings.presets_tab = match value.as_ref() {
                                "icon" => 1,
                                "maker" => 2,
                                _ => 0,
                            };
                            cx.notify();
                        });
                    }),
            )
        };
        let body = match tab {
            1 => self.render_icon_packs(cx),
            2 => self.render_theme_maker(window, cx),
            _ => self.render_theme_list(cx),
        };
        let inner = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(tabs)
            .child(body);
        block_card(
            "java-set-presets-block",
            "auto_awesome",
            "Presets",
            "Your own themes and icons, and the maker that writes theme.json for you.",
            inner,
        )
    }

    /// The Theme tab: every theme folder under launcher/theme, applied
    /// with one tap — the palette, the background, the sizes, and the
    /// theme's own icon when it carries one.
    fn render_theme_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let themes = launcher_core::themepack::scan_themes();
        if themes.is_empty() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .py(rem(20.0))
                .gap(rem(8.0))
                .child(role_icon("palette", 40.0, ColorRole::ON_SURFACE_VARIANT))
                .child(
                    m3_type(div(), TypeRole::TitleSmall)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child("No themes yet"),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            "Make one in the Theme Maker tab, or drop a folder into \
                             launcher/theme/<name>/theme.json.",
                        ),
                )
                .into_any_element();
        }
        let mut row = div().flex().flex_row().flex_wrap().gap(rem(12.0));
        for (idx, theme) in themes.iter().enumerate() {
            let title = if theme.name.is_empty() {
                theme.folder.clone()
            } else {
                theme.name.clone()
            };
            // The swatch shows the theme's seed; a broken theme shows a
            // greyed card (the Maker is where it gets fixed).
            let seed = launcher_core::themepack::ThemePack::load(&theme.folder)
                .ok()
                .and_then(|t| launcher_core::palette::parse_seed(&t.colors.seed))
                .unwrap_or(0x6750A4);
            let card = {
                let view = cx.entity().downgrade();
                let folder = theme.folder.clone();
                MaterialCard::new(
                    SharedString::from(format!("java-set-theme-{idx}")),
                    CardVariant::Filled,
                )
                .rounded(radius(R_CARD))
                .w(sx(160.0))
                .flex_shrink_0()
                .pl(rem(14.0))
                .pr(rem(14.0))
                .pt(rem(12.0))
                .pb(rem(12.0))
                .accessibility_label(format!("Apply theme {title}"))
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    this.apply_theme(folder.clone(), window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(rem(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(rem(8.0))
                                .child(
                                    div()
                                        .size(sx(24.0))
                                        .rounded_full()
                                        .bg(hex_rgba(seed, 1.0)),
                                )
                                .child(
                                    m3_type(div().min_w_0().truncate(), TypeRole::LabelLarge)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child(title),
                                ),
                        )
                        .when(theme.has_icon, |col| {
                            col.child(
                                m3_type(div(), TypeRole::LabelSmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child("With its own icon"),
                            )
                        }),
                )
                .into_any_element()
            };
            row = row.child(super::dialogs::stagger_in(
                format!("java-set-theme-enter-{idx}"),
                (idx as u64) * 45,
                card,
            ));
        }
        row.into_any_element()
    }

    /// Apply a theme: its palette onto the settings, its icon (when it
    /// carries one) in as the launcher's icon, the theme stepped in.
    fn apply_theme(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let theme = match launcher_core::themepack::ThemePack::load(&folder) {
            Ok(theme) => theme,
            Err(e) => {
                self.set_notice(format!("Could not read {folder}: {e:#}"), true, cx);
                return;
            }
        };
        theme.apply(&mut self.settings.data);
        let mut status = "Theme applied.";
        if let Some(icon) = theme.icon_path(&folder) {
            match launcher_core::themepack::install_theme_icon(&folder, &icon) {
                Ok(pack) => {
                    folamc_ui_kit::assets::set_icon_pack(&pack);
                    self.settings.data.appearance.icon_pack = pack.clone();
                    let images: Vec<launcher_core::icons::IconImage> =
                        [96u32, 128, 256, 512]
                            .iter()
                            .filter_map(|size| {
                                folamc_ui_kit::assets::icon_bytes(&pack, *size).map(
                                    |bytes| launcher_core::icons::IconImage {
                                        size: *size,
                                        bytes,
                                    },
                                )
                            })
                            .collect();
                    std::thread::spawn(move || {
                        if let Err(e) = launcher_core::icons::install_os_icon(&images) {
                            tracing::warn!("the OS icon could not be updated: {e:#}");
                        }
                    });
                    status = "Theme applied, its icon installed.";
                }
                Err(e) => {
                    tracing::warn!("the theme icon could not be installed: {e:#}");
                }
            }
        }
        let request = ThemeRequest::of(&self.settings.data);
        self.save_settings_status(status, cx);
        step_theme(request, window, cx);
    }

    /// The Theme Maker tab: the form that writes a theme.json (the one
    /// file nobody wants to write by hand).
    fn render_theme_maker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let maker = &mut self.settings.maker;
        // The form seeds itself from the palette on screen the first
        // time it is shown.
        if maker.seed.is_empty() {
            let seed = self.settings.data.appearance.background_seed.clone();
            maker.seed = (!seed.is_empty()).then_some(seed).unwrap_or_else(|| "#6750A4".into());
            maker.background_color = maker.seed.clone();
        }
        let name_input = Self::ensure_settings_input(
            &mut self.settings.maker_name_input,
            window,
            cx,
            "The theme's name",
            maker.name.clone(),
            |this, value, cx| {
                this.settings.maker.name = value;
                cx.notify();
            },
        );
        let seed_input = Self::ensure_settings_input(
            &mut self.settings.maker_seed_input,
            window,
            cx,
            "The Material seed colour (#rrggbb)",
            maker.seed.clone(),
            |this, value, cx| {
                this.settings.maker.seed = value;
                cx.notify();
            },
        );
        let bg_input = Self::ensure_settings_input(
            &mut self.settings.maker_bg_input,
            window,
            cx,
            "The background colour (#rrggbb)",
            maker.background_color.clone(),
            |this, value, cx| {
                this.settings.maker.background_color = value;
                cx.notify();
            },
        );
        let name_input = TextField::new("java-set-maker-name", &name_input)
            .label("Name")
            .w(sx(260.0))
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);
        let seed_input = TextField::new("java-set-maker-seed", &seed_input)
            .label("Seed colour (#rrggbb)")
            .w(sx(180.0))
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);
        let bg_input = TextField::new("java-set-maker-bg", &bg_input)
            .label("Background colour (#rrggbb)")
            .w(sx(180.0))
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);
        let view = cx.entity().downgrade();
        let mode_row = div().flex().flex_row().child(
            ConnectedButtonGroup::new("java-set-maker-mode", "Mode")
                .options([("dark", "Dark"), ("light", "Light")])
                .selected(if maker.mode == 1 { "light" } else { "dark" })
                .segmented()
                .fit_content()
                .on_change(move |value, _window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.settings.maker.mode = if value == "light" { 1 } else { 0 };
                        cx.notify();
                    });
                }),
        );
        let view = cx.entity().downgrade();
        let contrast_row = div().flex().flex_row().child(
            ConnectedButtonGroup::new("java-set-maker-contrast", "Contrast")
                .options([
                    ("standard", "Standard"),
                    ("medium", "Medium"),
                    ("high", "High"),
                ])
                .selected(match maker.contrast {
                    1 => "medium",
                    2 => "high",
                    _ => "standard",
                })
                .segmented()
                .fit_content()
                .on_change(move |value, _window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.settings.maker.contrast = match value.as_ref() {
                            "medium" => 1,
                            "high" => 2,
                            _ => 0,
                        };
                        cx.notify();
                    });
                }),
        );
        let view = cx.entity().downgrade();
        let bg_row = div().flex().flex_row().child(
            ConnectedButtonGroup::new("java-set-maker-background", "Background")
                .options([
                    ("color", "Colour"),
                    ("picture", "Picture"),
                    ("wallpaper", "Wallpaper"),
                ])
                .selected(match maker.background {
                    1 => "picture",
                    2 => "wallpaper",
                    _ => "color",
                })
                .segmented()
                .fit_content()
                .on_change(move |value, _window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.settings.maker.background = match value.as_ref() {
                            "picture" => 1,
                            "wallpaper" => 2,
                            _ => 0,
                        };
                        cx.notify();
                    });
                }),
        );
        let icon_label = if maker.icon_path.is_empty() {
            "No icon".to_string()
        } else {
            std::path::Path::new(&maker.icon_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "icon.png".into())
        };
        let save_card = MaterialCard::new("java-set-maker-save", CardVariant::Filled)
            .rounded(radius(R_CARD))
            .w_full()
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(rem(12.0))
                    .p(rem(14.0))
                    .child(
                        m3_type(div().min_w_0(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .truncate()
                            .child(format!("Icon: {icon_label}")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(rem(8.0))
                            .child(
                                material_button("java-set-maker-icon-pick", ButtonVariant::Tonal)
                                    .icon(button_icon("add_photo_alternate"))
                                    .child("Choose icon…")
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.pick_maker_icon(cx);
                                    })),
                            )
                            .child(
                                material_button("java-set-maker-save-btn", ButtonVariant::Filled)
                                    .icon(button_icon("save"))
                                    .child("Save theme")
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.save_maker_theme(window, cx);
                                    })),
                            ),
                    ),
            );
        let error = maker.error.clone();
        let body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(12.0))
                    .child(name_input)
                    .child(seed_input),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(12.0))
                    .child(mode_row)
                    .child(contrast_row)
                    .child(bg_row),
            )
            .when(self.settings.maker.background == 0, |col| {
                col.child(bg_input)
            })
            .child(save_card)
            .when(!error.is_empty(), |col| {
                col.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ERROR))
                        .child(error),
                )
            });
        body.into_any_element()
    }

    /// The maker's icon picker: any image the OS's file picker accepts.
    fn pick_maker_icon(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose the theme's icon (a PNG)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        view.settings.maker.icon_path =
                            path.to_string_lossy().to_string();
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Write the maker's form out as a theme.json and apply it.
    fn save_maker_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let maker = &self.settings.maker;
        let theme = launcher_core::themepack::ThemePack {
            format: 1,
            name: maker.name.trim().to_string(),
            colors: launcher_core::themepack::ThemeColors {
                seed: maker.seed.trim().to_string(),
                mode: if maker.mode == 1 { "light".into() } else { "dark".into() },
                contrast: match maker.contrast {
                    1 => "medium".into(),
                    2 => "high".into(),
                    _ => "standard".into(),
                },
            },
            background: launcher_core::themepack::ThemeBackground {
                source: match maker.background {
                    1 => "picture".into(),
                    2 => "wallpaper".into(),
                    _ => "color".into(),
                },
                color: maker.background_color.trim().to_string(),
                picture: String::new(),
            },
            icon: String::new(),
            ui: launcher_core::themepack::ThemeUi::default(),
        };
        let folder = launcher_core::themepack::folder_name_for(&theme.name);
        // The icon lands inside the theme folder, then the theme points
        // at it — "assets/presets/icon/icon.png" is the place the folder
        // contract says.
        if !maker.icon_path.is_empty() {
            let icon_src = std::path::PathBuf::from(&maker.icon_path);
            if let Ok(bytes) = std::fs::read(&icon_src) {
                let icon_dir = launcher_core::themepack::themes_dir()
                    .map(|d| d.join(&folder).join("assets").join("presets").join("icon"));
                if let Some(dir) = icon_dir.ok() {
                    if std::fs::create_dir_all(&dir).is_ok() {
                        let _ = std::fs::write(dir.join("icon.png"), &bytes);
                    }
                }
            }
        }
        if let Err(e) = theme.save(&folder) {
            self.settings.maker.error = format!("{e:#}");
            cx.notify();
            return;
        }
        self.settings.maker.error.clear();
        theme.apply(&mut self.settings.data);
        // The theme's own icon (when the person picked one) installs as
        // the launcher's icon.
        if let Some(icon) = theme.icon_path(&folder) {
            if let Ok(pack) = launcher_core::themepack::install_theme_icon(&folder, &icon) {
                folamc_ui_kit::assets::set_icon_pack(&pack);
                self.settings.data.appearance.icon_pack = pack;
            }
        }
        let request = ThemeRequest::of(&self.settings.data);
        self.save_settings_status("Theme saved.", cx);
        step_theme(request, window, cx);
    }

    /// Settings ▸ Appearance ▸ Icon: the launcher icon packs (`folaico`).
    /// Every pack is a card — its own drawing on it — and the selection
    /// carries to the splash, the top bar, and the OS's own shortcuts.
    fn render_icon_packs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.settings.data.appearance.icon_pack.clone();
        let packs = folamc_ui_kit::assets::available_packs();
        let mut row = div().flex().flex_row().flex_wrap().gap(rem(12.0));
        for (idx, pack) in packs.iter().enumerate() {
            let selected = *pack == current;
            let uri = folamc_ui_kit::assets::pack_icon_uri(pack);
            let card = {
                let pack_for_click = pack.clone();
                MaterialCard::new(
                    SharedString::from(format!("java-set-icon-pack-{idx}")),
                    CardVariant::Filled,
                )
                .selected(selected)
                .rounded(radius(R_CARD))
                .w(sx(104.0))
                .flex_shrink_0()
                .pl(rem(14.0))
                .when(selected, |card| card.pr(sx(40.0)))
                .when(!selected, |card| card.pr(rem(14.0)))
                .pt(rem(12.0))
                .pb(rem(12.0))
                .accessibility_label(format!("Icon pack {pack}"))
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.apply_icon_pack(pack_for_click.clone(), cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(rem(8.0))
                        .when_some(uri, |col, uri| {
                            col.child(
                                img(SharedString::from(uri))
                                    .w(sx(48.0))
                                    .h(sx(48.0)),
                            )
                        })
                        .child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(pack.to_string()),
                        ),
                )
                .into_any_element()
            };
            row = row.child(super::dialogs::stagger_in(
                format!("java-set-icon-pack-enter-{idx}"),
                (idx as u64) * 45,
                card,
            ));
        }
        // The packs' own names say what they are; a pack folder the
        // person drops in appears here after a restart (its icons
        // resolve through the asset source without one).
        let hint = if packs.len() > 1 {
            format!(
                "{} packs. Your own live in launcher/assets/folaico/ \
                 (one folder per pack: 96/, 128/, 256/, 512/).",
                packs.len()
            )
        } else {
            "Your own packs live in launcher/assets/folaico/ — one folder \
             per pack (96/, 128/, 256/, 512/ with the pack's own PNGs)."
                .to_string()
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(row)
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(hint),
            );
        block_card(
            "java-set-icon-block",
            "apps",
            "Icon",
            "The launcher's own icon — the splash, the top bar, the shortcuts the OS keeps.",
            body,
        )
    }

    /// Pick the launcher icon pack: save it, point the in-app icon at it,
    /// and hand the OS's shortcuts the new drawing on a worker.
    fn apply_icon_pack(&mut self, pack: String, cx: &mut Context<Self>) {
        self.settings.data.appearance.icon_pack = pack.clone();
        folamc_ui_kit::assets::set_icon_pack(&pack);
        self.save_settings_status("Icon saved.", cx);
        cx.notify();
        let images: Vec<launcher_core::icons::IconImage> = [96u32, 128, 256, 512]
            .iter()
            .filter_map(|size| {
                folamc_ui_kit::assets::icon_bytes(&pack, *size).map(|bytes| {
                    launcher_core::icons::IconImage {
                        size: *size,
                        bytes,
                    }
                })
            })
            .collect();
        std::thread::spawn(move || {
            if let Err(e) = launcher_core::icons::install_os_icon(&images) {
                tracing::warn!("the OS icon could not be updated: {e:#}");
            }
        });
    }

    // ── Section: Launch settings ────────────────────────────────────────────

    fn render_settings_launch(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The landing page is a single choice too: the same connected
        // segmented group, so the selection pill travels between Home and
        // Discover (video 3) instead of two chips toggling separately.
        let page = self.settings.data.behavior.default_page.clone();
        let page_view = cx.entity().downgrade();
        let page_value: SharedString = if page == "discover" {
            "discover".into()
        } else {
            "home".into()
        };
        let page_row = div().flex().flex_row().items_center().child(
            ConnectedButtonGroup::new("java-set-page", "Open the launcher on")
                .options([("home", "Home"), ("discover", "Discover")])
                .icon("home", button_icon("home"))
                .icon("discover", button_icon("explore"))
                .selected(page_value)
                .segmented()
                .fit_content()
                .on_change(move |value, _window, cx| {
                    let _ = page_view.update(cx, |this, cx| {
                        if this.settings.data.behavior.default_page != value.as_ref() {
                            this.settings.data.behavior.default_page = value.to_string();
                            this.save_settings_status("Landing page saved.", cx);
                        }
                    });
                }),
        );

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Open the launcher on"),
            )
            .child(page_row)
            .child(MaterialDivider::new("java-set-launch-divider"))
            .child(switch_row(
                cx,
                "java-set-keep-open",
                "Keep the launcher open after launch",
                "The game launch pipeline reads this when it ships.",
                self.settings.data.behavior.keep_open_on_launch,
                |this, on, _window, cx| {
                    this.settings.data.behavior.keep_open_on_launch = *on;
                    this.save_settings_status("Launch behavior saved.", cx);
                },
            ))
            .child(switch_row(
                cx,
                "java-set-auto-update",
                "Refresh catalogs automatically on start",
                "Off means Discover starts from the cached data until you press Fetch again.",
                self.settings.data.auto_update,
                |this, on, _window, cx| {
                    this.settings.data.auto_update = *on;
                    this.save_settings_status("Update behavior saved.", cx);
                },
            ));

        block_card(
            "java-set-launch-block",
            "rocket_launch",
            "Launch settings",
            "What the launcher does when it opens and when a game starts.",
            body,
        )
    }

    // ── Section: Advanced features ──────────────────────────────────────────

    fn render_settings_advanced(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Discord Rich Presence: the switch flips the live worker on/off and
        // the optional application ID field (empty = built-in FolaMC app)
        // reconnects with the new client ID.
        let seed_client_id = self.settings.data.advanced.discord_client_id.clone();
        let discord_id_input = Self::ensure_settings_input(
            &mut self.settings.discord_client_id_input,
            window,
            cx,
            "Custom application ID (leave empty for the built-in one)",
            seed_client_id,
            |this, value, cx| {
                this.settings.data.advanced.discord_client_id = value.clone();
                crate::launcher::discord::set_client_id(&value);
                this.save_settings_now(cx);
            },
        );

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(switch_row(
                cx,
                "java-set-work-offline",
                "Work offline",
                "Start with only the cached catalog data — no network fetches until you ask.",
                self.settings.data.advanced.work_offline,
                |this, on, _window, cx| {
                    this.settings.data.advanced.work_offline = *on;
                    this.save_settings_status("Offline mode saved.", cx);
                },
            ))
            .child(switch_row(
                cx,
                "java-set-verbose-logs",
                "Verbose launcher logging",
                "Debug-level launcher logs from the next start (or set FOLAMC_LOG=verbose).",
                self.settings.data.advanced.verbose_logging,
                |this, on, _window, cx| {
                    this.settings.data.advanced.verbose_logging = *on;
                    this.save_settings_status(
                        "Logging preference saved — applies on the next start.",
                        cx,
                    );
                },
            ))
            .child(switch_row(
                cx,
                "java-set-snapshots-default",
                "Show snapshots by default",
                "The game version picker opens with Snapshots visible alongside releases.",
                self.settings.data.advanced.show_snapshots_default,
                |this, on, _window, cx| {
                    this.settings.data.advanced.show_snapshots_default = *on;
                    this.dialogs.version_show_snapshot = *on;
                    this.dialogs.version_choices_dirty = true;
                    this.save_settings_status("Version picker default saved.", cx);
                },
            ))
            .child(MaterialDivider::new("java-set-discord-divider"))
            .child(switch_row(
                cx,
                "java-set-discord-rpc",
                "Discord Rich Presence",
                "Show the launcher's current screen on your Discord profile (needs the Discord desktop app).",
                self.settings.data.advanced.discord_rich_presence,
                |this, on, _window, cx| {
                    this.settings.data.advanced.discord_rich_presence = *on;
                    crate::launcher::discord::set_enabled(*on);
                    this.save_settings_status(
                        if *on {
                            "Discord Rich Presence enabled."
                        } else {
                            "Discord Rich Presence disabled."
                        },
                        cx,
                    );
                },
            ))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Custom Discord application ID (optional)"),
            )
            .child(
                TextField::new("java-set-discord-client-id", &discord_id_input)
                    .label("Custom application ID (leave empty for the built-in one)")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "Leave empty to use FolaMC's built-in Discord application. To show your own application's name instead, create one at discord.com/developers/applications and paste its Application ID here.",
                    ),
            );

        block_card(
            "java-set-advanced-block",
            "tune",
            "Advanced features",
            "Power-user switches. Each one is wired to the behavior it names.",
            body,
        )
    }

    // ── Section: Resources — storage ────────────────────────────────────────

    fn render_settings_resources(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let report = self.settings.storage.clone();
        let scanning = self.settings.storage_scanning;
        let cache_busy = self.settings.cache_busy;

        let usage_body = match (&report, scanning) {
            (_, true) => div()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(8.0))
                .child(role_icon("sync", 18.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Measuring the launcher folders…"),
                ),
            (Some(r), false) => {
                let rows = [
                    ("Instances", r.instances),
                    ("Shared assets (jars, indexes, objects)", r.assets),
                    ("Catalog cache (JSON + icons)", r.catalog),
                ];
                let mut col = div().flex().flex_col().gap(sx(8.0));
                for (label, bytes) in rows {
                    col = col.child(info_row(label, human_bytes(bytes)));
                }
                col = col.child(MaterialDivider::new("java-set-store-divider"));
                col = col.child(info_row("Total launcher data", human_bytes(r.total())));
                col
            }
            (None, false) => div().flex().flex_row().items_center().gap(rem(8.0)).child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Not measured yet — press Rescan."),
            ),
        };

        let usage_block = block_card(
            "java-set-storage-block",
            "hard_drive",
            "Storage",
            "How much space the launcher's data folders use right now.",
            usage_body,
        );

        let clear_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "Safe to clear: everything here is a cache that re-downloads on \
                         demand.",
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(8.0))
                    .child(action_button(
                        cx,
                        "java-set-clear-icons",
                        "image",
                        if cache_busy == Some("icons") {
                            "Clearing…"
                        } else {
                            "Clear icon cache"
                        },
                        |this, _ev, _window, cx| this.clear_settings_cache("icons", cx),
                    ))
                    .child(action_button(
                        cx,
                        "java-set-clear-catalog",
                        "sync_disabled",
                        if cache_busy == Some("catalog") {
                            "Clearing…"
                        } else {
                            "Clear catalog cache"
                        },
                        |this, _ev, _window, cx| this.clear_settings_cache("catalog", cx),
                    ))
                    .child(action_button(
                        cx,
                        "java-set-rescan",
                        "refresh",
                        "Rescan",
                        |this, _ev, _window, cx| this.start_storage_scan(cx),
                    )),
            );

        let clear_block = block_card(
            "java-set-caches-block",
            "cleaning_services",
            "Caches",
            "Project icons and the catalog JSONs downloaded from Modrinth, CurseForge and Mojang.",
            clear_body,
        );

        let data_path = config::launcher_root()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unavailable".into());

        let folders_block = block_card(
            "java-set-folders-block",
            "folder",
            "Where the data lives",
            "The launcher keeps everything under the platform data folder.",
            div()
                .flex()
                .flex_col()
                .gap(sx(8.0))
                .child(info_row("Launcher data", data_path)),
        );

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(usage_block)
            .child(clear_block)
            .child(folders_block)
            .into_any_element()
    }

    // ── Section: Java installation ──────────────────────────────────────────

    fn render_settings_java_install(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.settings.java_tools_open {
            return self.render_java_downloader(window, cx);
        }

        // ── Java Manager: installed runtimes + Downloader entry ─────────────
        let mut installed_rows: Vec<(String, String, jm::JavaEntry)> = Vec::new();
        for provider in jm::PROVIDERS {
            if let Some(map) = self.settings.java_installed.java.installed.get(provider) {
                for (version, entry) in map {
                    installed_rows.push((provider.to_string(), version.clone(), entry.clone()));
                }
            }
        }
        for (provider, map) in &self.settings.java_installed.java.installed {
            if jm::PROVIDERS.contains(&provider.as_str()) {
                continue;
            }
            for (version, entry) in map {
                installed_rows.push((provider.clone(), version.clone(), entry.clone()));
            }
        }
        installed_rows.sort_by(|a, b| {
            let key = |item: &(String, String, jm::JavaEntry)| {
                (
                    jm::java_major(&item.2.version).unwrap_or(u32::MAX),
                    item.2.version.clone(),
                    item.0.clone(),
                    item.1.clone(),
                )
            };
            key(a).cmp(&key(b))
        });

        let list_busy = self.settings.java_installing_provider.is_some()
            || self.settings.java_removing.is_some()
            || self.settings.java_duplicating;
        let checked_count = self.settings.java_checked.len();

        // The M3 lists-spec column: own-container rows + the 4px sliver.
        let mut installed_list = m3_list();
        if installed_rows.is_empty() {
            installed_list = installed_list.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(sx(4.0))
                    .py(rem(10.0))
                    .child(role_icon("coffee", 32.0, ColorRole::OUTLINE))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("No managed Java installed yet."),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Press Download to open Java Downloader."),
                    ),
            );
        } else {
            for (idx, (provider, key, entry)) in installed_rows.iter().cloned().enumerate() {
                let row_view = cx.entity().downgrade();
                let provider_for_click = provider.clone();
                let key_for_click = key.clone();
                let is_checked = self
                    .settings
                    .java_checked
                    .contains(&(provider.clone(), key.clone()));

                let remove_id = format!("java-set-managed-delete-{idx}");
                let pressed = remove_id.clone();
                let delete = IconButton::new(remove_id.clone(), button_icon("delete"), "Delete Java")
                    .button_size(ButtonSize::ExtraSmall);
                let delete = if list_busy {
                    delete.disabled(true)
                } else {
                    delete.on_click(move |_, _window, cx| {
                        let provider = provider_for_click.clone();
                        let key = key_for_click.clone();
                        let _ = row_view.update(cx, |this, cx| {
                            this.ask_remove_settings_java(provider, key, &pressed, cx);
                        });
                    })
                };

                let check_view = cx.entity().downgrade();
                let provider_for_check = provider.clone();
                let key_for_check = key.clone();
                let checkbox = MaterialCheckbox::new(
                    format!("java-set-managed-check-{idx}"),
                    "Select Java installation",
                )
                .checked(is_checked)
                .disabled(list_busy)
                .on_change(move |state: &CheckboxState, _window, cx| {
                    let checked = *state == CheckboxState::Checked;
                    let provider = provider_for_check.clone();
                    let key = key_for_check.clone();
                    let _ = check_view.update(cx, |this, cx| {
                        this.toggle_java_checked(provider, key, checked, cx);
                    });
                });

                let display_version = if key == entry.version {
                    entry.version.clone()
                } else {
                    format!("{} (copy)", entry.version)
                };
                installed_list = installed_list.child(
                    MaterialCard::new(format!("java-set-managed-row-{idx}"), CardVariant::Filled)
                        .rounded(radius(R_LIST))
                        .w_full()
                        .h(sx(H_LIST_1LINE))
                        .selected(is_checked)
                        .child(
                            div()
                                .w_full()
                                .h_full()
                                .px(sp(SP_4))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(sp(SP_4))
                                .child(
                                    m3_type(div(), TypeRole::TitleSmall)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child(display_version),
                                )
                                .child(
                                    m3_type(div(), TypeRole::BodySmall)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .truncate()
                                        .child(provider_label(&provider)),
                                )
                                .child(div().flex_1())
                                .child(keyed_trigger(
                                    &self.settings.confirm_buttons,
                                    remove_id,
                                    delete,
                                ))
                                .child(checkbox),
                        ),
                );
            }
        }

        // Floating animated selection menu (appears while cards are checked).
        let floating_menu: Option<AnyElement> = if checked_count > 0 {
            let token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
            let animation =
                gpui_kit::Animation::new(std::time::Duration::from_millis(token.duration_ms))
                    .with_easing(folamc_ui_kit::xml::motion::easing(token));
            let mut delete_btn = material_button(JAVA_SELECTED_DELETE, ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(button_icon("delete"))
                .child("1. Delete")
                .disabled(list_busy);
            if !list_busy {
                delete_btn = delete_btn.on_click(cx.listener(|this, _, _, cx| {
                    this.ask_remove_checked_java(cx);
                }));
            }
            let mut duplicate_btn =
                material_button("java-set-selected-duplicate", ButtonVariant::Filled)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("content_copy"))
                    .child("2. Duplicate")
                    .disabled(list_busy);
            if !list_busy {
                duplicate_btn = duplicate_btn.on_click(cx.listener(|this, _, _, cx| {
                    this.duplicate_checked_java(cx);
                }));
            }
            Some(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .id("java-set-selected-menu-anim")
                            .with_animation(
                                "java-set-selected-menu-enter",
                                animation,
                                |el, delta| {
                                    el.mt(px(10.0 * (1.0 - delta)))
                                        .opacity(delta.clamp(0.0, 1.0))
                                },
                            )
                            .child(
                                MaterialCard::new(
                                    "java-set-selected-float-menu",
                                    CardVariant::Elevated,
                                )
                                .rounded(radius(R_CARD))
                                .w(sx(360.0))
                                .child(
                                    div()
                                        .w_full()
                                        .p(rem(10.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(rem(8.0))
                                        .child(
                                            m3_type(div(), TypeRole::LabelLarge)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(format!("{checked_count} selected")),
                                        )
                                        .child(div().flex_1())
                                        .child(keyed_trigger(
                                            &self.settings.confirm_buttons,
                                            JAVA_SELECTED_DELETE.into(),
                                            delete_btn,
                                        ))
                                        .child(duplicate_btn)
                                        .child(
                                            IconButton::new(
                                                "java-set-selected-close",
                                                button_icon("close"),
                                                "Close selection menu",
                                            )
                                            .button_size(ButtonSize::ExtraSmall)
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.clear_java_checked(cx);
                                                }),
                                            ),
                                        ),
                                ),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut download_btn = material_button("java-set-open-downloader", ButtonVariant::Filled)
            .button_size(ButtonSize::Small)
            .icon(button_icon("download"))
            .child("Download");
        if !list_busy {
            download_btn = download_btn.on_click(cx.listener(|this, _, _, cx| {
                this.open_java_downloader(None, None, cx);
            }));
        }
        let manager_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(rem(8.0))
                    .child(download_btn)
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Mojang has only the Java versions Minecraft needs. Adoptium and Azul have every version, including the newest."),
                    ),
            )
            .child(installed_list)
            .when_some(floating_menu, |el, menu| el.child(menu));
        let manager_block = block_card(
            "java-set-manager-installed-block",
            "coffee",
            "Java Manager",
            "Installed managed runtimes. Check a card to highlight it and open the floating menu.",
            manager_body,
        );

        // ── Java Installation: PrismLauncher-style Java Executable ──────────
        let seed_java = self.settings.data.java.java_path.clone();
        let java_exe_input = Self::ensure_settings_input(
            &mut self.settings.java_path_input,
            window,
            cx,
            "Path to the java executable",
            seed_java,
            |this, value, cx| {
                this.settings.data.java.java_path = value;
                this.save_settings_now(cx);
            },
        );

        let probe_line = match &self.settings.java_probe {
            Some((Some(path), Some(banner))) => format!("Detected: {path} — {banner}"),
            Some((Some(path), None)) => format!("{path} did not answer `java -version`."),
            Some((None, _)) => {
                "No Java runtime detected — press Detect or Browse.".to_string()
            }
            None if self.settings.java_probing => "Probing installed Java…".to_string(),
            None => "Press Detect or Test Settings to check your Java runtime.".to_string(),
        };
        let probe_state = match &self.settings.java_probe {
            Some((Some(_), Some(_))) => (true, false),
            Some((Some(_), None)) => (false, true),
            _ => (false, false),
        };

        let java_exec_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .gap(rem(8.0))
            .child(
                div().flex_1().min_w_0().child(
                    TextField::new("java-set-java-executable", &java_exe_input)
                        .label("Java Executable")
                        .w_full()
                        .variant(TextFieldVariant::Outlined)
                        .shape(TextFieldShape::Rounded),
                ),
            )
            .child(
                material_button("java-set-java-detect", ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("search"))
                    .child("Detect")
                    .on_click(cx.listener(|this, _, _, cx| this.detect_java_path(None, cx))),
            )
            .child(
                material_button("java-set-java-browse", ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("folder_open"))
                    .child("Browse")
                    .on_click(cx.listener(|this, _, _, cx| this.browse_java_path(None, cx))),
            );

        let probe_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap(rem(6.0))
            .child(role_icon(
                if probe_state.0 {
                    "check_circle"
                } else if probe_state.1 {
                    "error"
                } else {
                    "info"
                },
                16.0,
                if probe_state.0 {
                    ColorRole::PRIMARY
                } else if probe_state.1 {
                    ColorRole::ERROR
                } else {
                    ColorRole::ON_SURFACE_VARIANT
                },
            ))
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(if probe_state.1 {
                        ColorRole::ERROR
                    } else {
                        ColorRole::ON_SURFACE_VARIANT
                    }))
                    .flex_1()
                    .min_w_0()
                    .child(probe_line),
            );

        let checkbox_options = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .child(java_checkbox_row(
                cx,
                "java-set-skip-compat",
                "Skip Java compatibility checks",
                "Do not check that the selected Java version matches the game's requirements.",
                self.settings.data.java.skip_compatibility_checks,
                |this, on| this.settings.data.java.skip_compatibility_checks = on,
            ))
            .child(java_checkbox_row(
                cx,
                "java-set-skip-setup-prompt",
                "Skip Java setup prompt on startup",
                "Do not ask to set up Java when the launcher starts without a usable runtime.",
                self.settings.data.java.skip_java_setup_prompt,
                |this, on| this.settings.data.java.skip_java_setup_prompt = on,
            ))
            .child(java_checkbox_row(
                cx,
                "java-set-auto-pick",
                "Auto-detect Java version",
                "Use a matching installed runtime automatically when no pinned Java applies.",
                self.settings.data.java.auto_pick_runtime,
                |this, on| this.settings.data.java.auto_pick_runtime = on,
            ))
            .child(java_checkbox_row(
                cx,
                "java-set-auto-mojang",
                "Auto-download Mojang Java",
                "Download Mojang's Java runtime automatically when the selected version is missing.",
                self.settings.data.java.auto_download_mojang_java,
                |this, on| this.settings.data.java.auto_download_mojang_java = on,
            ));

        let mut pinned_rows = div().w_full().flex().flex_col().gap(rem(8.0));
        for major in JAVA_MAJOR_CHOICES {
            let pinned_input = self.ensure_pinned_java_input(major, window, cx);
            let row = div()
                .w_full()
                .flex()
                .flex_row()
                .items_end()
                .gap(rem(8.0))
                .child(
                    div().w(sx(64.0)).pb(sx(10.0)).child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(format!("Java {major}")),
                    ),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        TextField::new(format!("java-set-pinned-{major}"), &pinned_input)
                            .label(format!("Java {major} executable path"))
                            .w_full()
                            .variant(TextFieldVariant::Outlined)
                            .shape(TextFieldShape::Rounded),
                    ),
                )
                .child(
                    material_button(
                        format!("java-set-pinned-browse-{major}"),
                        ButtonVariant::Outlined,
                    )
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("folder_open"))
                    .child("Browse")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.browse_java_path(Some(major), cx)),
                    ),
                )
                .child(
                    material_button(
                        format!("java-set-pinned-detect-{major}"),
                        ButtonVariant::Outlined,
                    )
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("search"))
                    .child("Detect")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.detect_java_path(Some(major), cx)),
                    ),
                );
            pinned_rows = pinned_rows.child(row);
        }

        let pinned_section = div()
            .w_full()
            .pt(rem(4.0))
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Pinned Java Installations"),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Optional executable per Java major. Leave empty to auto-detect that version."),
            )
            .child(pinned_rows);

        let mut test_button = material_button("java-set-test-settings", ButtonVariant::Filled)
            .button_size(ButtonSize::Small)
            .icon(button_icon("play_arrow"))
            .child(if self.settings.java_testing {
                "Testing…"
            } else {
                "Test Settings"
            })
            .disabled(self.settings.java_testing);
        if !self.settings.java_testing {
            test_button =
                test_button.on_click(cx.listener(|this, _, _, cx| this.test_java_settings(cx)));
        }
        let test_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(10.0))
            .child(test_button)
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .flex_1()
                    .min_w_0()
                    .child("Runs java -version on the executable above and every pinned version."),
            );

        let mut installation_body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(java_exec_row)
            .child(probe_row)
            .child(checkbox_options)
            .child(pinned_section)
            .child(test_row);

        if let Some(lines) = &self.settings.java_test_results {
            let mut results = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(sx(4.0))
                .p(rem(10.0))
                .rounded(radius(R_LIST))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST));
            for (label, detail, ok) in lines {
                results = results.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(rem(8.0))
                        .child(role_icon(
                            if *ok { "check_circle" } else { "error" },
                            16.0,
                            if *ok {
                                ColorRole::PRIMARY
                            } else {
                                ColorRole::ERROR
                            },
                        ))
                        .child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .flex_shrink_0()
                                .child(format!("{label}:")),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(if *ok {
                                    ColorRole::ON_SURFACE_VARIANT
                                } else {
                                    ColorRole::ERROR
                                }))
                                .flex_1()
                                .min_w_0()
                                .child(detail.clone()),
                        ),
                );
            }
            installation_body = installation_body.child(results);
        }

        let installation_block = block_card(
            "java-set-installation-block",
            "terminal",
            "Java Installation",
            "Java executable, compatibility and update preferences.",
            installation_body,
        );

        // ── Pin a Managed Java ──────────────────────────────────────────────
        let pin_seed = self.settings.java_pin_query.clone();
        let pin_input = Self::ensure_settings_input(
            &mut self.settings.java_pin_input,
            window,
            cx,
            "Search Java version, e.g. 1.8 or 17",
            pin_seed,
            |this, value, cx| {
                this.settings.java_pin_query = value;
                cx.notify();
            },
        );
        let query = self.settings.java_pin_query.trim().to_string();
        let offered_majors = jm::offered_majors(self.settings.java_sources.as_ref());
        let query_major = Self::major_from_java_query(&query, &offered_majors);

        let mut pin_chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(rem(6.0));
        for major in offered_majors.iter().copied() {
            let selected = query_major == Some(major);
            pin_chips = pin_chips.child(
                material_button(
                    format!("java-set-pin-chip-{major}"),
                    if selected {
                        ButtonVariant::Filled
                    } else {
                        ButtonVariant::Outlined
                    },
                )
                .button_size(ButtonSize::ExtraSmall)
                .child(major.to_string())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_java_pin_query(major.to_string(), window, cx);
                })),
            );
        }

        let mut pin_matches = Vec::new();
        if !query.is_empty() {
            let q_low = query.to_ascii_lowercase();
            for (provider, key, entry) in installed_rows.iter().cloned() {
                let ver_low = entry.version.to_ascii_lowercase();
                let major = jm::java_major(&entry.version).or_else(|| jm::java_major(&key));
                let matches = ver_low.contains(&q_low)
                    || q_low.contains(&ver_low)
                    || (query_major.is_some() && major == query_major);
                if matches {
                    pin_matches.push((provider, key, entry));
                }
            }
        }

        let pinned_provider = self.settings.data.java.pinned_java_provider.clone();
        let pinned_key = self.settings.data.java.pinned_java_version.clone();
        let mut pin_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                TextField::new("java-set-pin-search", &pin_input)
                    .label("Search Java version, e.g. 1.8 or 17")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(pin_chips);

        if !pinned_provider.is_empty() && !pinned_key.is_empty() {
            let pinned_label = installed_rows
                .iter()
                .find(|(p, k, _)| p == &pinned_provider && k == &pinned_key)
                .map(|(_, _, e)| e.version.clone())
                .unwrap_or_else(|| pinned_key.clone());
            let mut clear_btn = material_button("java-set-pin-clear", ButtonVariant::Text)
                .button_size(ButtonSize::ExtraSmall)
                .child("Clear");
            clear_btn = clear_btn.on_click(cx.listener(|this, _, _, cx| {
                this.clear_pinned_java(cx);
            }));
            pin_body = pin_body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!(
                                "Pinned: {} · {}",
                                pinned_label,
                                provider_label(&pinned_provider)
                            )),
                    )
                    .child(clear_btn),
            );
        }

        let mut download_for_query = material_button("java-set-pin-download", ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(button_icon("download"))
            .child(if let Some(major) = query_major {
                format!("Download Java {major}")
            } else {
                "Download".to_string()
            });
        download_for_query = download_for_query.on_click(cx.listener(|this, _, _, cx| {
            this.download_for_pin_query(cx);
        }));

        if query.is_empty() {
            pin_body = pin_body.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "Search by major or version (e.g. 1.8) to pin an installed Java, or press Download to open Java Downloader.",
                    ),
            );
        } else if pin_matches.is_empty() {
            pin_body = pin_body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .flex_1()
                            .min_w_0()
                            .child(format!("No installed Java found for \"{query}\".")),
                    )
                    .child(download_for_query),
            );
        } else {
            for (idx, (provider, key, entry)) in pin_matches.into_iter().enumerate() {
                let selected = provider == pinned_provider && key == pinned_key;
                let select_provider = provider.clone();
                let select_key = key.clone();
                let mut select_btn = material_button(
                    format!("java-set-pin-select-{idx}"),
                    ButtonVariant::Outlined,
                )
                .button_size(ButtonSize::ExtraSmall)
                .child(if selected { "Pinned" } else { "Select" })
                .disabled(selected);
                if !selected {
                    select_btn = select_btn.on_click(cx.listener(move |this, _, _, cx| {
                        this.select_pinned_java(select_provider.clone(), select_key.clone(), cx);
                    }));
                }
                pin_body = pin_body.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(entry.version.clone()),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(provider_label(&provider)),
                        )
                        .child(div().flex_1())
                        .child(select_btn),
                );
            }
            pin_body = pin_body.child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(download_for_query),
            );
        }
        let pinned_block = block_card(
            "java-set-pinned-block",
            "push_pin",
            "Pin a Managed Java",
            "Search an installed managed runtime to pin it for a game version, or press Download to open Java Downloader.",
            pin_body,
        );

        let options_panel = self.render_settings_java_options(window, cx);
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(manager_block)
            .child(installation_block)
            .child(pinned_block)
            .child(options_panel)
            .into_any_element()
    }

    fn render_java_downloader(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now_ms = self.now_ms();
        let provider = self.settings.java_downloader_provider.clone();
        let sources = self.settings.java_sources.clone();
        let sources_loading = self.settings.java_sources_loading;
        let install_busy = self.settings.java_installing_provider.is_some();
        let installing_key = self.settings.java_installing_key.clone();
        let fraction = self.settings.java_install_fraction;
        let installed_map = self
            .settings
            .java_installed
            .java
            .installed
            .get(&provider)
            .cloned()
            .unwrap_or_default();

        let mut provider_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(rem(8.0));
        for p in JAVA_DOWNLOADER_PROVIDERS {
            let selected = p == provider.as_str();
            let p_owned = p.to_string();
            let btn = material_button(
                format!("java-dl-provider-{p}"),
                if selected {
                    ButtonVariant::Filled
                } else {
                    ButtonVariant::Outlined
                },
            )
            .button_size(ButtonSize::Small)
            .icon(button_icon("coffee"))
            .child(provider_label(p))
            .disabled(install_busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_settings_java_provider(p_owned.clone(), cx);
            }));
            provider_row = provider_row.child(btn);
        }

        let mut offers: Vec<(String, jm::JavaSourceEntry)> = sources
            .as_ref()
            .and_then(|s| s.java.source.get(&provider))
            .map(|m| m.iter().map(|(k, e)| (k.clone(), e.clone())).collect())
            .unwrap_or_default();
        offers.sort_by(|a, b| {
            let key_of = |(key, entry): &(String, jm::JavaSourceEntry)| {
                (
                    jm::java_major(&entry.version).unwrap_or(u32::MAX),
                    entry.version.clone(),
                    key.clone(),
                )
            };
            key_of(a).cmp(&key_of(b))
        });
        let offer_count = offers.len();

        // The M3 lists-spec column: own-container rows + the 4px sliver.
        let mut offer_list = m3_list();
        if offers.is_empty() {
            let empty_text = if sources_loading {
                format!("Loading {} versions…", provider_label(&provider))
            } else if sources.is_none() {
                "Provider catalog unavailable — press Refresh offers.".to_string()
            } else {
                format!(
                    "{} has no versions available for this platform right now.",
                    provider_label(&provider)
                )
            };
            offer_list = offer_list.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(sx(4.0))
                    .py(rem(10.0))
                    .child(role_icon("coffee", 32.0, ColorRole::OUTLINE))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(empty_text),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Pick another provider or refresh the catalog."),
                    ),
            );
        } else {
            for (idx, (key, entry)) in offers.iter().cloned().enumerate() {
                let major = jm::java_major(&entry.version).unwrap_or(0);
                let shown_version = if key == entry.version {
                    entry.version.clone()
                } else {
                    format!("{} [{}]", entry.version, key)
                };
                let installed = installed_map.contains_key(&key);
                let row_installing =
                    install_busy && installing_key.as_deref() == Some(key.as_str());
                let size_label = (entry.size > 0).then(|| format!("~{} MiB", entry.size));

                let provider_for_click = provider.clone();
                let key_for_click = key.clone();
                let mut install_btn =
                    material_button(format!("java-dl-install-{idx}"), ButtonVariant::Filled)
                        .button_size(ButtonSize::Small)
                        .icon(button_icon(if installed { "check" } else { "download" }))
                        .child(if row_installing {
                            "Installing…".to_string()
                        } else if installed {
                            "Installed".to_string()
                        } else {
                            "Install".to_string()
                        })
                        .disabled(installed || install_busy);
                if !installed && !install_busy {
                    install_btn = install_btn.on_click(cx.listener(move |this, _, _, cx| {
                        this.install_settings_java_offer(
                            provider_for_click.clone(),
                            key_for_click.clone(),
                            cx,
                        );
                    }));
                }

                let row = div()
                    .w_full()
                    .h_full()
                    .px(sp(SP_4))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(sp(SP_4))
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(shown_version),
                    )
                    .when(major > 0, |el| {
                        el.child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("Java {major}")),
                        )
                    })
                    .when_some(size_label, |el, label| {
                        el.child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(label),
                        )
                    })
                    .when(installed, |el| {
                        el.child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::PRIMARY))
                                .child("Already installed"),
                        )
                    })
                    .child(div().flex_1())
                    .child(install_btn);

                offer_list = offer_list.child(
                    MaterialCard::new(format!("java-dl-offer-{idx}"), CardVariant::Filled)
                        .rounded(radius(R_LIST))
                        .w_full()
                        .h(sx(H_LIST_1LINE))
                        .child(row),
                );
            }
        }

        let mut status_row = div().flex().flex_row().items_center().gap(rem(10.0));
        if install_busy {
            status_row = status_row
                .child(m3_circular_download(18.0, now_ms, fraction))
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("Installing… {}%", (fraction * 100.0) as u32)),
                );
        } else if sources_loading {
            status_row = status_row
                .child(m3_circular_download(18.0, now_ms, 0.0))
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Refreshing available Java versions…"),
                );
        } else if offer_count > 0 {
            status_row = status_row.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(format!(
                        "{} versions available from {}.",
                        offer_count,
                        provider_label(&provider)
                    )),
            );
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Provider"),
            )
            .child(provider_row)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(if offer_count > 0 {
                                format!("Available versions ({offer_count})")
                            } else {
                                "Available versions".to_string()
                            }),
                    )
                    .child(div().flex_1())
                    .child(action_button(
                        cx,
                        "java-dl-refresh",
                        "refresh",
                        if sources_loading {
                            "Loading offers…"
                        } else {
                            "Refresh offers"
                        },
                        |this, _ev, _window, cx| this.refresh_settings_java_sources(cx),
                    )),
            )
            .child(status_row)
            .when(install_busy, |d| {
                d.child(m3_linear_indicator(fraction, now_ms))
            })
            .child(offer_list);

        let downloader_card = block_card(
            "java-dl-card",
            "download",
            "Java Downloader",
            "Pick one of the 3 providers and install any Java version it offers into JavaManager.",
            body,
        );

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                div().flex().flex_row().items_center().gap(rem(10.0)).child(
                    material_button("java-dl-back", ButtonVariant::Text)
                        .button_size(ButtonSize::Small)
                        .icon(button_icon("arrow_back"))
                        .child("Back to Java Manager")
                        .disabled(install_busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_java_downloader(cx);
                        })),
                ),
            )
            .child(downloader_card)
            .into_any_element()
    }

    /// Confirmation dialog for removing a managed Java runtime.
    pub(super) fn render_java_remove_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Home again: the question leaves the tree, and nothing is asked for.
        if !self.travel_mounted(JAVA_REMOVE) {
            self.settings.java_remove_confirm = None;
        }
        let Some(items) = self.settings.java_remove_confirm.clone() else {
            return div().into_any_element();
        };
        let view = cx.entity().downgrade();
        let count = items.len();
        let title_line = if count == 1 {
            let (provider, version) = &items[0];
            format!("{} · Java {}", provider_label(provider), version)
        } else {
            format!("{count} Java runtimes")
        };
        let names_line = items
            .iter()
            .map(|(provider, version)| format!("{} · Java {version}", provider_label(provider)))
            .collect::<Vec<_>>()
            .join(",  ");
        let busy = self.settings.java_removing.is_some();

        let mut cancel_btn =
            material_button("java-set-manager-remove-cancel", ButtonVariant::Text).child("Cancel");
        if !busy {
            cancel_btn = cancel_btn.on_click(cx.listener(|this, _, _, cx| {
                this.cancel_remove_settings_java(cx);
            }));
        }
        let mut remove_btn =
            material_button("java-set-manager-remove-confirm", ButtonVariant::Filled)
                .icon(button_icon("delete"))
                .child(if busy { "Removing…" } else { "Remove" });
        if !busy {
            let items = items.clone();
            remove_btn = remove_btn.on_click(cx.listener(move |this, _, _, cx| {
                this.remove_settings_java_list(items.clone(), cx);
            }));
        }

        let surface = MaterialDialog::new(JAVA_REMOVE)
            .size(DialogSize::Small)
            .width(460.0)
            .headline(if count > 1 {
                "Remove Java runtimes?"
            } else {
                "Remove Java runtime?"
            })
            .action(cancel_btn)
            .action(remove_btn)
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(title_line),
                    )
                    .when(count > 1, |el| {
                        el.child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(names_line),
                        )
                    })
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                "This deletes the managed Java folder(s) from JavaManager and removes them from the installed list. Instances pointed at these runtimes will need another Java selected.",
                            ),
                    ),
            ))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.cancel_remove_settings_java(cx);
                    });
                }
            });
        // The question grows out of the button that asked for it and shrinks
        // back into it; the scrim travels with it.
        self.travel_layer(
            JAVA_REMOVE,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| this.cancel_remove_settings_java(cx),
            cx,
        )
    }

    // ── Section: Minecraft installation ─────────────────────────────────────

    fn render_settings_minecraft_install(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The download picker: first 30 releases from the cached manifest.
        let releases: Vec<String> = self
            .catalog
            .versions
            .iter()
            .filter(|v| v.kind == "release")
            .take(30)
            .map(|v| v.id.clone())
            .collect();
        let downloading = self.settings.jar_download.clone();
        let download_trigger = material_button("java-set-jar-download", ButtonVariant::Tonal)
            .button_size(ButtonSize::Small)
            .icon(button_icon("download"))
            .child(if let Some(v) = &downloading {
                format!("Downloading {v}…")
            } else {
                "Download client jar".to_string()
            });
        let download_menu = MaterialMenu::new("java-set-jar-download-menu")
            .max_height(360.0)
            .items(releases.iter().map(|version| {
                let view_item = cx.entity().downgrade();
                let picked = version.clone();
                MaterialMenuItem::new(picked.clone())
                    .leading(button_icon("deployed_code"))
                    .on_click(move |_, _window, cx| {
                        let picked = picked.clone();
                        let _ = view_item.update(cx, |this, cx| {
                            this.download_client_jar(picked, cx);
                        });
                    })
            }));
        let download_popup = div().flex().flex_row().child(self.suck_dropdown(
            "java-set-jar-download",
            suck_menu::SuckOrigin::tonal(),
            download_trigger,
            download_menu,
            cx,
        ));
        let no_manifest = releases.is_empty();

        let jars_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .when(no_manifest, |el| {
                el.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            "No cached Mojang manifest yet — open Discover or press \
                             Fetch again first, then the version picker fills up.",
                        ),
                )
            })
            .child(if self.settings.jars_scanning {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(role_icon("sync", 18.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Scanning the jar folder…"),
                    )
            } else if self.settings.jars.is_empty() {
                div().flex().items_center().child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("No client jars downloaded yet."),
                )
            } else {
                // The M3 lists-spec column: own-container rows + the 4px sliver.
                let mut list = m3_list();
                for (idx, (name, bytes)) in self.settings.jars.iter().enumerate() {
                    let view_row = cx.entity().downgrade();
                    let jar_name = name.clone();
                    list = list.child(
                        MaterialCard::new(format!("java-set-jar-row-{idx}"), CardVariant::Filled)
                            .rounded(radius(R_LIST))
                            .w_full()
                            .h(sx(H_LIST_1LINE))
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
                                    .child(
                                        m3_type(div(), TypeRole::BodyMedium)
                                            .text_color(color(ColorRole::ON_SURFACE))
                                            .truncate()
                                            .flex_1()
                                            .min_w_0()
                                            .child(name.clone()),
                                    )
                                    .child(
                                        m3_type(div(), TypeRole::LabelMedium)
                                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                            .child(human_bytes(*bytes)),
                                    )
                                    .child(
                                        IconButton::new(
                                            format!("java-set-jar-delete-{idx}"),
                                            button_icon("delete"),
                                            "Delete jar",
                                        )
                                        .button_size(ButtonSize::ExtraSmall)
                                        .on_click(
                                            move |_, _window, cx| {
                                                let _ = view_row.update(cx, |this, cx| {
                                                    this.delete_client_jar(jar_name.clone(), cx);
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    );
                }
                list
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(8.0))
                    .child(download_popup)
                    .child(action_button(
                        cx,
                        "java-set-jar-rescan",
                        "refresh",
                        "Rescan",
                        |this, _ev, _window, cx| this.start_jar_scan(cx),
                    )),
            );
        let jars_block = block_card(
            "java-set-jars-block",
            "deployed_code",
            "Client jars",
            "Minecraft client jars in the MultiMC-style maven layout; instances reuse them.",
            jars_body,
        );

        let jar_root = config::assets_download_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unavailable".into());
        let layout_block = block_card(
            "java-set-jars-layout-block",
            "folder",
            "Where jars are stored",
            "For example com/mojang/minecraft/1.21.4/minecraft-1.21.4.jar under this folder.",
            div()
                .flex()
                .flex_col()
                .gap(sx(8.0))
                .child(info_row("Jar folder", jar_root)),
        );

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(jars_block)
            .child(layout_block)
            .into_any_element()
    }

    // ── Section: Java options ───────────────────────────────────────────────

    fn render_settings_java_options(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let memory_auto = self.settings.data.java.memory_auto;

        // Memory sliders (min heap / max heap).
        let min_mem = Self::ensure_stepped_slider(
            &mut self.settings.min_mem_slider,
            cx,
            self.settings.data.java.min_memory_mb as f32,
            256.,
            16384.,
            256.,
            |this, mb, cx| {
                this.settings.data.java.min_memory_mb =
                    mb.min(this.settings.data.java.max_memory_mb);
                this.save_settings_now(cx);
            },
        );
        let max_mem = Self::ensure_stepped_slider(
            &mut self.settings.max_mem_slider,
            cx,
            self.settings.data.java.max_memory_mb as f32,
            256.,
            16384.,
            256.,
            |this, mb, cx| {
                this.settings.data.java.max_memory_mb =
                    mb.max(this.settings.data.java.min_memory_mb);
                this.save_settings_now(cx);
            },
        );
        let memory_body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(switch_row(
                cx,
                "java-set-memory-auto",
                "Use the Java default memory",
                "On: the JVM sizes the heap itself. Off: the sliders below apply (-Xms/-Xmx).",
                memory_auto,
                |this, on, _window, cx| {
                    this.settings.data.java.memory_auto = *on;
                    this.save_settings_status("Memory preference saved.", cx);
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(sx(6.0))
                    .when(!memory_auto, |el| {
                        el.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(rem(10.0))
                                .child(
                                    m3_type(div(), TypeRole::LabelLarge)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child("Minimum memory (-Xms)"),
                                )
                                .child(
                                    m3_type(div(), TypeRole::LabelMedium)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(format!(
                                            "{} MB",
                                            self.settings.data.java.min_memory_mb
                                        )),
                                ),
                        )
                        .child(MaterialSlider::new(&min_mem, "Minimum memory"))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(rem(10.0))
                                .child(
                                    m3_type(div(), TypeRole::LabelLarge)
                                        .text_color(color(ColorRole::ON_SURFACE))
                                        .child("Maximum memory (-Xmx)"),
                                )
                                .child(
                                    m3_type(div(), TypeRole::LabelMedium)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(format!(
                                            "{} MB",
                                            self.settings.data.java.max_memory_mb
                                        )),
                                ),
                        )
                        .child(MaterialSlider::new(&max_mem, "Maximum memory"))
                    }),
            );
        let memory_block = block_card(
            "java-set-memory-block",
            "memory",
            "Memory",
            "Heap sizes for the game JVM; 4 GB max works for most modpacks.",
            memory_body,
        );

        // PermGen (legacy Java 8 setups).
        let perm_gen = self.settings.data.java.perm_gen_mb;
        let perm_label = if perm_gen == 0 {
            "Default".to_string()
        } else {
            format!("{perm_gen} MB")
        };
        let perm_trigger = material_button("java-set-permgen", ButtonVariant::Outlined)
            .button_size(ButtonSize::Small)
            .child(format!("PermGen: {perm_label}"));
        let perm_menu = MaterialMenu::new("java-set-permgen-menu").items(
            [0u32, 128, 256, 512, 1024].iter().map(|mb| {
                let view_item = cx.entity().downgrade();
                let picked = *mb;
                let label = if picked == 0 {
                    "Default".to_string()
                } else {
                    format!("{picked} MB")
                };
                MaterialMenuItem::new(label)
                    .selected(picked == perm_gen)
                    .leading(button_icon("history"))
                    .on_click(move |_, _window, cx| {
                        let _ = view_item.update(cx, |this, cx| {
                            this.settings.data.java.perm_gen_mb = picked;
                            this.save_settings_status("PermGen saved.", cx);
                        });
                    })
            }),
        );
        let perm_popup = self.suck_dropdown(
            "java-set-permgen",
            suck_menu::SuckOrigin::outlined(),
            perm_trigger,
            perm_menu,
            cx,
        );
        let perm_block = block_card(
            "java-set-permgen-block",
            "history",
            "PermGen",
            "Only for legacy Java 8 setups (-XX:PermSize); modern JVMs use the default.",
            div().w_full().flex().flex_row().child(perm_popup),
        );

        // Window size.
        let seed_w = self.settings.data.java.window_width.to_string();
        let window_w_input = Self::ensure_settings_input(
            &mut self.settings.window_w_input,
            window,
            cx,
            "854",
            seed_w,
            |this, value, cx| {
                if let Ok(w) = value.trim().parse::<u32>() {
                    if w >= 1 {
                        this.settings.data.java.window_width = w;
                        this.save_settings_now(cx);
                    }
                }
            },
        );
        let seed_h = self.settings.data.java.window_height.to_string();
        let window_h_input = Self::ensure_settings_input(
            &mut self.settings.window_h_input,
            window,
            cx,
            "480",
            seed_h,
            |this, value, cx| {
                if let Ok(h) = value.trim().parse::<u32>() {
                    if h >= 1 {
                        this.settings.data.java.window_height = h;
                        this.save_settings_now(cx);
                    }
                }
            },
        );
        let window_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(sx(6.0))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Window width"),
                            )
                            .child(
                                TextField::new("java-set-window-w", &window_w_input)
                                    .label("Width")
                                    .w_full()
                                    .variant(TextFieldVariant::Outlined),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(sx(6.0))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Window height"),
                            )
                            .child(
                                TextField::new("java-set-window-h", &window_h_input)
                                    .label("Height")
                                    .w_full()
                                    .variant(TextFieldVariant::Outlined),
                            ),
                    ),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("The default is 854×480 — Minecraft's own default."),
            );
        let window_block = block_card(
            "java-set-window-block",
            "fullscreen",
            "Window",
            "The game window size on launch (fullscreen modes override it).",
            window_body,
        );

        // Launch args, wrapper, MangoHUD, plugins.
        let seed_args = self.settings.data.java.custom_args.clone();
        let args_input = Self::ensure_settings_input(
            &mut self.settings.args_input,
            window,
            cx,
            "Extra JVM args, space separated",
            seed_args,
            |this, value, cx| {
                this.settings.data.java.custom_args = value;
                this.save_settings_now(cx);
            },
        );
        let seed_wrapper = self.settings.data.java.launch_wrapper.clone();
        let wrapper_input = Self::ensure_settings_input(
            &mut self.settings.wrapper_input,
            window,
            cx,
            "e.g. prime-run, gamescope --",
            seed_wrapper,
            |this, value, cx| {
                this.settings.data.java.launch_wrapper = value;
                this.save_settings_now(cx);
            },
        );
        let seed_plugins = self.settings.data.java.plugins.clone();
        let plugins_input = Self::ensure_settings_input(
            &mut self.settings.plugins_input,
            window,
            cx,
            "Plugin jars/paths, comma separated",
            seed_plugins,
            |this, value, cx| {
                this.settings.data.java.plugins = value;
                this.save_settings_now(cx);
            },
        );
        let launch_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Launch args"),
            )
            .child(
                TextField::new("java-set-args", &args_input)
                    .label("Extra JVM args, space separated")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Launch wrapper"),
            )
            .child(
                TextField::new("java-set-wrapper", &wrapper_input)
                    .label("Wrapper command (e.g. prime-run, gamescope --)")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("The wrapper command prefixes the java invocation on launch."),
            )
            .child(switch_row(
                cx,
                "java-set-mangohud",
                "MangoHUD",
                "Wrap the game in MangoHUD on Linux (needs mangohud installed).",
                self.settings.data.java.mangohud,
                |this, on, _window, cx| {
                    this.settings.data.java.mangohud = *on;
                    this.save_settings_status("MangoHUD preference saved.", cx);
                },
            ))
            .child(switch_row(
                cx,
                "java-set-gamemode",
                "GameMode",
                "Launch through GameMode (gamemoderun) on Linux when available.",
                self.settings.data.java.gamemode,
                |this, on, _window, cx| {
                    this.settings.data.java.gamemode = *on;
                    this.save_settings_status("GameMode preference saved.", cx);
                },
            ))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Plugins"),
            )
            .child(
                TextField::new("java-set-plugins", &plugins_input)
                    .label("Plugin jars/paths, comma separated")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            );
        let launch_block = block_card(
            "java-set-launch-args-block",
            "tune",
            "Launching",
            "Launch args, launch wrapper, MangoHUD, GameMode and launch-time plugins.",
            launch_body,
        );

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(memory_block)
            .child(perm_block)
            .child(window_block)
            .child(launch_block)
            .into_any_element()
    }

    // ── Section: Mobile options (shown for the mobile engine only) ─────────

    fn render_settings_mobile_options(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The mobile-only badge: the desktop build shows these knobs for
        // reference; the controls are live only on Android/iOS builds
        // (gpui_kit::is_mobile() — a compile-time platform check).
        let on_mobile = gpui_kit::is_mobile();

        let res_scale = Self::ensure_stepped_slider(
            &mut self.settings.res_scale_slider,
            cx,
            self.settings.data.rust_engine.resolution_scale as f32,
            50.,
            200.,
            10.,
            |this, percent, cx| {
                this.settings.data.rust_engine.resolution_scale = percent;
                this.save_settings_now(cx);
            },
        );

        let seed_env = self.settings.data.rust_engine.renderer_env.clone();
        let env_input = Self::ensure_settings_input(
            &mut self.settings.rust_env_input,
            window,
            cx,
            "LIBGL_NOERROR=1",
            seed_env,
            |this, value, cx| {
                this.settings.data.rust_engine.renderer_env = value;
                this.save_settings_now(cx);
            },
        );

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(role_icon("mobile", 18.0, ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(if on_mobile {
                                "Mobile build — these options are live."
                            } else {
                                "Mobile only — the desktop build shows them for \
                                 reference; they apply to the Android engine."
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Resolution scale"),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "{}%",
                                self.settings.data.rust_engine.resolution_scale
                            )),
                    ),
            )
            .child(MaterialSlider::new(&res_scale, "Resolution scale"))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Renderer env overrides"),
            )
            .child(
                TextField::new("java-set-rust-env", &env_input)
                    .label("Environment variables (e.g. LIBGL_NOERROR=1)")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("KEY=VALUE per line — the Zalith-style renderer environment (LIBGL_* variables)."),
            );

        block_card(
            "java-set-mobile-block",
            "mobile",
            "Mobile options",
            "The fourth option group: knobs that only make sense on the mobile Rust engine.",
            body,
        )
    }

    // ── Section: Graphic engine (the Zalith renderer list) ──────────────────

    fn render_settings_graphic_engine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The renderer list researched from the Zalith launcher sources
        // (ZalithLauncher + ZalithLauncher2 `game/renderer/renderers/*.kt`):
        // the ids are Zalith's own renderer identifiers.
        const ZALITH_RENDERERS: [(&str, &str, &str); 8] = [
            (
                "opengles2",
                "GL4ES",
                "The default mobile renderer — gl4es wraps desktop OpenGL for phone GPUs.",
            ),
            (
                "opengles3",
                "Krypton Wrapper (NG GL4ES)",
                "Next-generation GL4ES with OpenGL ES 3, for modern Minecraft builds.",
            ),
            (
                "opengles3_mobileglues",
                "MobileGlES",
                "The MobileGlES OpenGL ES 3 renderer (a Zalith renderer plugin).",
            ),
            (
                "vulkan_zink",
                "Vulkan Zink",
                "Mesa Zink — desktop OpenGL on top of a Vulkan driver.",
            ),
            (
                "opengles3_desktopgl_zink_kopper",
                "Kopper Zink",
                "Zink + Kopper: Vulkan-backed desktop GL with window support.",
            ),
            (
                "gallium_virgl",
                "VirGL",
                "virglrenderer — a virtualized desktop GPU in software.",
            ),
            (
                "gallium_freedreno",
                "Freedreno (Adreno)",
                "Mesa Freedreno driver for Qualcomm Adreno GPUs.",
            ),
            (
                "gallium_panfrost",
                "Panfrost (Mali)",
                "Mesa Panfrost driver for ARM Mali GPUs.",
            ),
        ];

        let selected_renderer = self.settings.data.rust_engine.renderer.clone();
        let mut renderer_items: Vec<ListItem> = Vec::new();
        for (idx, (id, name, description)) in ZALITH_RENDERERS.iter().enumerate() {
            let view_item = cx.entity().downgrade();
            let picked = id.to_string();
            let picked_name = *name;
            renderer_items.push(
                ListItem::new(format!("java-set-renderer-{idx}"), *name)
                    .supporting(*description)
                    .trailing(ListTrailing::Radio(selected_renderer == *id))
                    .selected(selected_renderer == *id)
                    .on_click(move |_, _window, cx| {
                        let _ = view_item.update(cx, |this, cx| {
                            this.settings.data.rust_engine.renderer = picked.clone();
                            this.settings.status =
                                Some((format!("Graphic engine: {picked_name}"), false));
                            this.save_settings_now(cx);
                        });
                    }),
            );
        }
        let renderer_body = div()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .child(segmented_list(renderer_items));
        let renderer_block = block_card(
            "java-set-renderer-block",
            "auto_awesome",
            "Graphic engine",
            "The Zalith launcher renderer list — pick the GPU path the Rust engine uses.",
            renderer_body,
        );

        // Engine options pulled from Zalith's game settings.
        let engine_mem = Self::ensure_stepped_slider(
            &mut self.settings.rust_mem_slider,
            cx,
            self.settings.data.rust_engine.memory_mb as f32,
            256.,
            16384.,
            256.,
            |this, mb, cx| {
                this.settings.data.rust_engine.memory_mb = mb;
                this.save_settings_now(cx);
            },
        );
        let seed_args = self.settings.data.rust_engine.jvm_args.clone();
        let args_input = Self::ensure_settings_input(
            &mut self.settings.rust_args_input,
            window,
            cx,
            "Extra engine args, space separated",
            seed_args,
            |this, value, cx| {
                this.settings.data.rust_engine.jvm_args = value;
                this.save_settings_now(cx);
            },
        );

        let options_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Memory allocation"),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("{} MB", self.settings.data.rust_engine.memory_mb)),
                    ),
            )
            .child(MaterialSlider::new(&engine_mem, "Engine memory"))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Engine args"),
            )
            .child(
                TextField::new("java-set-rust-args", &args_input)
                    .label("Extra engine args, space separated")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(switch_row(
                cx,
                "java-set-rust-isolation",
                "Version isolation",
                "Each instance runs in its own working directory.",
                self.settings.data.rust_engine.version_isolation,
                |this, on, _window, cx| {
                    this.settings.data.rust_engine.version_isolation = *on;
                    this.save_settings_status("Version isolation saved.", cx);
                },
            ))
            .child(switch_row(
                cx,
                "java-set-rust-integrity",
                "Skip the game integrity check",
                "Start without re-checking the game files (Zalith ships the same switch).",
                self.settings.data.rust_engine.skip_integrity_check,
                |this, on, _window, cx| {
                    this.settings.data.rust_engine.skip_integrity_check = *on;
                    this.save_settings_status("Integrity check saved.", cx);
                },
            ))
            .child(switch_row(
                cx,
                "java-set-rust-autoruntime",
                "Auto-pick the java runtime",
                "Let the engine choose the detected runtime (Zalith's auto-pick).",
                self.settings.data.rust_engine.auto_pick_java_runtime,
                |this, on, _window, cx| {
                    this.settings.data.rust_engine.auto_pick_java_runtime = *on;
                    this.save_settings_status("Runtime pick saved.", cx);
                },
            ));
        let options_block = block_card(
            "java-set-rust-options-block",
            "tune",
            "Engine options",
            "The rest of Zalith's game settings, mapped onto this engine: memory, \
             args, version isolation, integrity check and runtime pick.",
            options_body,
        );

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(renderer_block)
            .child(options_block)
            .into_any_element()
    }

    // ── Section: Update — the launcher updater (pictures 7-8) ──────────
    //
    // The menu lives at the BOTTOM of the settings nav. It reads the
    // release page of the channel's OWN repo — FolaAssets on Release,
    // FolaAssets-BETA on Beta — and both pages serve full releases only
    // (a pre-release or a draft is never an update). Each release's tag
    // number (r3 / b4) is its version id. The menu shows the launcher's
    // version, the source repo, the latest published version with its
    // release date and the last time a check ran, and hands the install
    // to the bundled updater.

    /// Which repo this build checks: the BUILD's own channel is the
    /// floor — a Beta build checks (and hands the updater) the Beta
    /// channel no matter what the switch says, because its verid only
    /// means anything on the beta line (a Beta build comparing against
    /// Release ids is exactly how "0.1.1 beta -> 0.1.0 release" got
    /// offered as an update). On top of the floor, the "Get Beta
    /// Release" switch opts a RELEASE build into Beta; the reverse —
    /// a Beta build going back to Release — is the switch's own
    /// leave-Beta flow (a confirm dialog, then the Release install).
    pub(super) fn update_channel(&self) -> crate::launcher::update::UpdateChannel {
        if crate::version::is_beta() || self.settings.data.updater.beta_channel {
            crate::launcher::update::UpdateChannel::Beta
        } else {
            crate::launcher::update::UpdateChannel::Release
        }
    }

    /// Stamp the "Update source" line: the channel is about to change (or
    /// just did), so its slide-in animation starts now and the frame loop
    /// keeps frames coming while it runs.
    pub(super) fn touch_update_source(&mut self, cx: &mut Context<Self>) {
        self.settings.update.source_switched_ms = self.now_ms();
        cx.notify();
    }

    /// Check the channel's release page — FolaAssets on Release,
    /// FolaAssets-BETA on Beta — for a newer release of the current
    /// channel. Runs in the background and stores the result in
    /// the menu state + the persisted updater memory (last check / known
    /// latest).
    pub(super) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.settings.update.checking {
            return;
        }
        self.settings.update.checking = true;
        self.settings.update.error = None;
        // The toggle's own re-check says which channel it read.
        self.settings.update.status = None;
        let channel = self.update_channel();
        cx.notify();
        cx.spawn(async move |this, cx| {
            // reqwest futures need a live Tokio reactor at poll time; GPUI's
            // executors are smol-based, so the blocking twins (each with
            // their own runtime) run on the background executor.
            let index = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::update::fetch_index_blocking(channel)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.update.checking = false;
                match index {
                    Ok(index) => {
                        let latest = index.latest();
                        let version = latest.map(|r| r.version.clone());
                        let verid = latest.map(|r| r.verid);
                        // GitHub dates the release itself — no second
                        // request for the date line.
                        let date = latest.and_then(|r| r.date_added.clone());
                        match &version {
                            Some(latest) if crate::version::is_beta() == channel.is_beta() => {
                                if index.is_outdated(crate::version::verid()) {
                                    tracing::info!(
                                        "Update available — FolaMC {latest} (running {})",
                                        crate::version::version()
                                    );
                                } else {
                                    tracing::info!(
                                        "Up to date — FolaMC {latest} is the newest on the {} channel",
                                        channel.label()
                                    );
                                }
                            }
                            Some(latest) => tracing::info!(
                                "Update check — the {} channel's newest release is FolaMC {latest}",
                                channel.label()
                            ),
                            None => tracing::info!(
                                "Update check — the {} channel publishes no versions yet",
                                channel.label()
                            ),
                        }
                        this.settings.update.latest = version.clone();
                        this.settings.update.latest_verid = verid;
                        this.settings.update.release_date = date.clone();
                        this.settings.update.error = None;
                        // The picker's list: every release the channel
                        // publishes. A fresh list invalidates a manual
                        // pick made against the previous one.
                        this.settings.update.releases = index.releases.clone();
                        this.settings.update.picked = None;
                        // Remember the check for the next open (pictures
                        // 7-8: "last check : date", "version : x",
                        // "release date : date").
                        this.settings.data.updater.last_check =
                            Some(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
                        this.settings.data.updater.known_latest = version.clone();
                        this.settings.data.updater.known_latest_verid = verid;
                        this.settings.data.updater.known_release_date = date;
                        let _ = crate::launcher::data::save_settings(&this.settings.data);
                        if let Some(v) = &version {
                            // Channels are separate id sequences (`r21` and
                            // `b20` never compare) — the outdated verdict
                            // only runs when the BUILD's channel is the
                            // checked one (a Release build checking Beta,
                            // or a Beta build checking Release, is a
                            // channel switch, not an update or "latest").
                            if crate::version::is_beta() == channel.is_beta() {
                                if index.is_outdated(crate::version::verid()) {
                                    this.set_notice(
                                        format!(
                                            "Update available: FolaMC {v}{}",
                                            if channel.is_beta() { " (Beta)" } else { "" }
                                        ),
                                        false,
                                        cx,
                                    );
                                } else {
                                    this.settings.update.status =
                                        Some(("You are on the latest version.".into(), false));
                                }
                            } else {
                                // Cross-channel: no comparison — the page
                                // just offers the switch's install.
                                this.settings.update.status = Some((
                                    format!("Install the latest {} version.", channel.label()),
                                    false,
                                ));
                            }
                        } else {
                            this.settings.update.status = Some((
                                format!(
                                    "The {} channel ({}) publishes no versions yet.",
                                    channel.label(),
                                    channel.repo_name()
                                ),
                                false,
                            ));
                        }
                    }
                    Err(e) => {
                        tracing::warn!("update check failed: {e:#}");
                        this.settings.update.error = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Install the update through the bundled updater helper.
    ///
    /// The launcher writes the `update.info` hand-off file next to its own
    /// binary, starts `updater.exe` (Windows) / `updater` (Linux, macOS)
    /// from the same folder, and quits — the updater's own dialog takes
    /// over from there: it downloads the target release with the wavy
    /// progress bar ("Updating 0.1.0 -> 0.2.0 — % (byte / target byte)"),
    /// replaces the install the way the OS spec asks (Windows: what the
    /// installer's Update function did; Linux: the bin is deleted and the
    /// new one takes its place; macOS: the image's contents are copied
    /// over), then restarts FolaMC.
    pub(super) fn install_update(&mut self, cx: &mut Context<Self>) {
        // The target: the version the manual picker selected, else the
        // newest release the last check saw.
        let Some(update_verid) = self
            .settings
            .update
            .picked
            .as_ref()
            .map(|(verid, _)| *verid)
            .or(self.settings.update.latest_verid)
            .or(self.settings.data.updater.known_latest_verid)
        else {
            self.settings.update.status =
                Some(("Run a check first — no update version is known.".into(), true));
            cx.notify();
            return;
        };
        let update_version = self
            .settings
            .update
            .picked
            .as_ref()
            .map(|(_, version)| version.clone())
            .or_else(|| self.settings.update.latest.clone())
            .or_else(|| self.settings.data.updater.known_latest.clone())
            .unwrap_or_else(|| "unknown".into());

        // Where the launcher is INSTALLED — the updater ships beside it and
        // the update.info lands next to both. `update::install_dir()`
        // resolves through the AppImage runtime's APPIMAGE variable when
        // the launcher runs as an AppImage: `current_exe()` there points
        // INTO the read-only squashfs mount, whose folder is unwritable
        // (the "Could not write update.info: Read-only file system (os
        // error 30)" failure) and holds no updater to start.
        let Some(install_dir) = crate::launcher::update::install_dir().ok() else {
            self.settings.update.status = Some((
                "Could not resolve the FolaMC install folder.".into(),
                true,
            ));
            cx.notify();
            return;
        };

        let info = crate::launcher::update::UpdateInfo {
            // The updater fetches the artifact itself on this path.
            payload_path: None,
            curr_version_id: crate::version::verid(),
            curr_version: crate::version::version(),
            installed_date: self
                .settings
                .data
                .updater
                .installed_date
                .clone()
                .unwrap_or_default(),
            update_version_id: update_verid,
            update_version,
            // The channel the check resolved — the updater fetches this
            // channel's release page (FolaAssets / FolaAssets-BETA) and
            // installs the release whose tag number is `update_version_id`.
            channel: self.update_channel(),
        };
        if let Err(e) = crate::launcher::update::write_update_info(&install_dir, &info) {
            self.settings.update.status =
                Some((format!("Could not write update.info: {e:#}"), true));
            cx.notify();
            return;
        }

        // The bundled updater's name: an AppImage install ships
        // `updater.appimage` beside `folamc.appimage`; a plain binary
        // install (the platform zip, a dev build) ships `updater`.
        let updater = if cfg!(target_os = "windows") {
            install_dir.join("updater.exe")
        } else if std::env::var("APPIMAGE").is_ok() {
            install_dir.join("updater.appimage")
        } else {
            install_dir.join("updater")
        };
        let spawn = std::process::Command::new(&updater)
            .current_dir(&install_dir)
            .spawn();
        match spawn {
            Ok(_child) => {
                tracing::info!(
                    "updater started ({}) — quitting so it can replace this install",
                    updater.display()
                );
                // The updater's dialog takes over; this process must exit
                // so its binaries can be replaced.
                cx.quit();
            }
            Err(e) => {
                self.settings.update.status = Some((
                    format!(
                        "Could not start the updater at {}: {e} — install the update \
                         from the {} release page ({}).",
                        updater.display(),
                        self.update_channel().repo_name(),
                        self.update_channel().releases_page_url()
                    ),
                    true,
                ));
                cx.notify();
            }
        }
    }

    /// Install the newest release `channel` publishes, whatever it is —
    /// the shared engine under [`Self::install_update`] (the newest known
    /// version) and the channel flows: the latest Beta when a Release
    /// build joins Beta (and confirms), and the latest Release when any
    /// build leaves Beta — "newer than the running build" must NOT gate
    /// a channel switch (leaving Beta is a downgrade by design). The
    /// target is passed EXPLICITLY, never read off [`Self::update_channel`]:
    /// a Beta build's effective channel is Beta (the floor), so the
    /// leave-Beta flow could never resolve Release through it. Fetches
    /// the channel's index in the background, then hands off to the
    /// bundled updater exactly like `install_update`.
    pub(super) fn install_channel_release(
        &mut self,
        channel: crate::launcher::update::UpdateChannel,
        cx: &mut Context<Self>,
    ) {
        if self.settings.update.checking {
            return;
        }
        self.settings.update.checking = true;
        self.settings.update.status = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let index = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::update::fetch_index_blocking(channel)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.update.checking = false;
                match index {
                    Ok(index) => match index.latest() {
                        Some(target) => {
                            // Stage the target into the update menu's
                            // state (the Install hand-off reads it back),
                            // then hand off: the dialog or "off" flow this
                            // came from is a fresh install of the newest
                            // channel build, never a "no update" dead
                            // end. A manual pick must not hijack the
                            // staged channel target.
                            this.settings.update.latest = Some(target.version.clone());
                            this.settings.update.latest_verid = Some(target.verid);
                            this.settings.update.releases = index.releases.clone();
                            this.settings.update.picked = None;
                            this.settings.data.updater.known_latest =
                                Some(target.version.clone());
                            this.settings.data.updater.known_latest_verid = Some(target.verid);
                            let _ = crate::launcher::data::save_settings(&this.settings.data);
                            this.install_update(cx);
                        }
                        None => {
                            this.settings.update.status = Some((
                                format!(
                                    "The {} channel ({}) publishes no versions yet.",
                                    channel.label(),
                                    channel.repo_name()
                                ),
                                true,
                            ));
                        }
                    },
                    Err(e) => {
                        tracing::warn!("update check failed: {e:#}");
                        this.settings.update.error = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The beta-confirm dialog's "No": the switch flips back off — no
    /// install, no channel change the user didn't accept. On a Beta
    /// build the switch stays ON (the build's own channel is the
    /// floor); on a Release build it returns to the Release line.
    pub(super) fn cancel_beta_confirm(&mut self, cx: &mut Context<Self>) {
        self.settings.data.updater.beta_channel = false;
        self.settings.beta_confirm_open = false;
        self.travel_close(BETA_JOIN, cx);
        let stay = if crate::version::is_beta() {
            "Beta declined — this Beta build stays on the Beta channel."
        } else {
            // A Release build was on Beta for the length of the dialog:
            // the source line changes back, so its slide-in replays.
            self.touch_update_source(cx);
            "Beta declined — staying on the Release channel."
        };
        self.save_settings_status(stay, cx);
    }

    /// The beta-confirm dialog's "Yes": install the latest Beta now (the
    /// check the dialog opened with already named it; the hand-off below
    /// re-resolves it off the page, so a just-published Beta is picked up
    /// too).
    pub(super) fn accept_beta_confirm(&mut self, cx: &mut Context<Self>) {
        self.settings.beta_confirm_open = false;
        // The install is under way: the question leaves at once.
        self.travel_drop(BETA_JOIN);
        self.save_settings_status("Installing the latest Beta — the launcher will restart…", cx);
        self.install_channel_release(crate::launcher::update::UpdateChannel::Beta, cx);
    }

    /// The leave-beta dialog's "No": stay on Beta — no install, no
    /// channel change.
    pub(super) fn cancel_leave_beta_confirm(&mut self, cx: &mut Context<Self>) {
        self.settings.data.updater.beta_channel = true;
        self.settings.leave_beta_confirm_open = false;
        self.travel_close(BETA_LEAVE, cx);
        self.save_settings_status("Staying on the Beta channel.", cx);
    }

    /// The leave-beta dialog's "Yes": install the latest Release over
    /// this Beta build — the hand-off re-resolves the Release channel's
    /// newest, the updater swaps the install, and the relaunch lands on
    /// the Release line.
    pub(super) fn accept_leave_beta_confirm(&mut self, cx: &mut Context<Self>) {
        self.settings.data.updater.beta_channel = false;
        self.settings.leave_beta_confirm_open = false;
        // The install is under way: the question leaves at once.
        self.travel_drop(BETA_LEAVE);
        self.save_settings_status("Leaving Beta — installing the latest Release…", cx);
        self.install_channel_release(crate::launcher::update::UpdateChannel::Release, cx);
    }

    /// The "Install Beta?" confirm dialog (Settings ▸ Update — flipped the
    /// Get Beta Release switch on). Yes installs the latest Beta; No (or
    /// a dismissed dialog) flips the switch back off.
    pub(super) fn render_beta_confirm_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let beta = self
            .settings
            .update
            .latest
            .clone()
            .or_else(|| self.settings.data.updater.known_latest.clone())
            .filter(|_| self.update_channel().is_beta());
        let beta_verid = self
            .settings
            .update
            .latest_verid
            .or(self.settings.data.updater.known_latest_verid)
            .filter(|_| self.update_channel().is_beta());

        let mut no_btn =
            material_button("java-set-beta-confirm-no", ButtonVariant::Text).child("No");
        no_btn = no_btn.on_click(cx.listener(|this, _, _, cx| {
            this.cancel_beta_confirm(cx);
        }));
        let mut yes_btn = material_button("java-set-beta-confirm-yes", ButtonVariant::Filled)
            .icon(button_icon("system_update_alt"))
            .child("Yes — install Beta");
        yes_btn = yes_btn.on_click(cx.listener(|this, _, _, cx| {
            this.accept_beta_confirm(cx);
        }));

        let current = crate::version::version();
        // The track reads "(6)" — never "track 6" / "Beta track 6".
        let current_track = crate::version::track_label();
        let (target_line, note_line) = match (&beta, beta_verid) {
            (Some(b), Some(id)) => (
                format!("Install the latest Beta — {b} ({id})?"),
                format!(
                    "FolaMC {current} {current_track} is replaced by the newest Beta \
                     build: the launcher restarts as FolaMC (Beta) and checks the Beta channel \
                     from then on."
                ),
            ),
            _ => (
                "Install the latest Beta?".into(),
                "The Beta channel's newest build is still being read — Yes picks it up when \
                 the check lands."
                    .into(),
            ),
        };

        let surface = MaterialDialog::new(BETA_JOIN)
            .size(DialogSize::Small)
            .width(460.0)
            .headline("Join the Beta channel?")
            .action(no_btn)
            .action(yes_btn)
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(target_line),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(note_line),
                    ),
            ))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        // Dismissed = declined: the switch flips back off
                        // the same way the No button does.
                        if this.settings.beta_confirm_open {
                            this.cancel_beta_confirm(cx);
                        }
                    });
                }
            });
        // No control to grow out of (see the Get Beta Release switch): the
        // question fades in and out on the spring, the scrim with it.
        self.travel_layer(
            BETA_JOIN,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| {
                if !this.settings.beta_confirm_open {
                    return;
                }
                this.cancel_beta_confirm(cx);
            },
            cx,
        )
    }

    /// The "Leave the Beta channel?" confirm dialog (a BETA build's Get
    /// Beta Release switch flipped off). Yes installs the latest Release
    /// over this Beta build; No (or a dismissed dialog) stays on Beta.
    pub(super) fn render_leave_beta_confirm_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let current = crate::version::version();
        // The track reads "(6)" — never "track 6" / "Beta track 6".
        let current_track = crate::version::track_label();

        let mut no_btn =
            material_button("java-set-leave-beta-no", ButtonVariant::Text).child("No");
        no_btn = no_btn.on_click(cx.listener(|this, _, _, cx| {
            this.cancel_leave_beta_confirm(cx);
        }));
        let mut yes_btn =
            material_button("java-set-leave-beta-yes", ButtonVariant::Filled)
                .icon(button_icon("system_update_alt"))
                .child("Yes — install Release");
        yes_btn = yes_btn.on_click(cx.listener(|this, _, _, cx| {
            this.accept_leave_beta_confirm(cx);
        }));

        let target_line =
            "Leave the Beta channel — install the latest Release build?".to_string();
        let note_line = format!(
            "FolaMC {current} {current_track} is replaced by the newest \
             Release build: the launcher restarts on the stable line and checks the \
             Release channel from then on."
        );

        let surface = MaterialDialog::new(BETA_LEAVE)
            .size(DialogSize::Small)
            .width(460.0)
            .headline("Leave the Beta channel?")
            .action(no_btn)
            .action(yes_btn)
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(target_line),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(note_line),
                    ),
            ))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        // Dismissed = stay on Beta.
                        if this.settings.leave_beta_confirm_open {
                            this.cancel_leave_beta_confirm(cx);
                        }
                    });
                }
            });
        // No control to grow out of (see the Get Beta Release switch): the
        // question fades in and out on the spring, the scrim with it.
        self.travel_layer(
            BETA_LEAVE,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| {
                if !this.settings.leave_beta_confirm_open {
                    return;
                }
                this.cancel_leave_beta_confirm(cx);
            },
            cx,
        )
    }

    fn render_settings_update(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let channel = self.update_channel();
        let last_check = self
            .settings
            .data
            .updater
            .last_check
            .clone()
            .unwrap_or_else(|| "Never".into());
        let latest = self
            .settings
            .update
            .latest
            .clone()
            .or_else(|| self.settings.data.updater.known_latest.clone());
        let release_date = self
            .settings
            .update
            .release_date
            .clone()
            .or_else(|| self.settings.data.updater.known_release_date.clone());

        // The facts block: version / channel / source / latest / dates.
        // The Version row is the running build's animated chip — the
        // version line slides in and the track pill "(6)" pops in a beat
        // later (the kit's version_chip). Its id carries the section, so
        // the entrance replays every time this section is opened.
        let mut facts = div().flex().flex_col().gap(rem(10.0)).child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(sp(SP_3))
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Version"),
                )
                .child(folamc_ui_kit::gui::widgets::version_chip(
                    &format!("java-set-update-{SECTION_UPDATE}"),
                    &crate::version::display_version(),
                    &crate::version::track_number(),
                )),
        );
        facts = facts.child(info_row(
            "Target channel",
            if channel.is_beta() {
                "Beta — preview builds".into()
            } else {
                "Release — the stable line".into()
            },
        ));
        // The source line names the repo this channel reads. Its element
        // id carries the channel, so the one-shot slide-in replays on
        // every channel switch (a stable id would only play once); the
        // frame loop in `mod.rs` keeps frames coming while it runs.
        let source_token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
        let source_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
            source_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(source_token));
        let source_row = info_row(
            "Update source",
            format!("github.com/{}", channel.repo()),
        )
        .id(SharedString::from(format!(
            "java-set-update-source-{}",
            channel.key()
        )))
        .with_animation(
            "java-set-update-source",
            source_anim,
            move |el, delta| {
                let t = delta.clamp(0.0, 1.0);
                el.opacity(t).mr(px(28.0 * (1.0 - t)))
            },
        );
        facts = facts.child(source_row);
        facts = facts.child(info_row(
            "Latest version",
            match &latest {
                Some(v) => format!("FolaMC {v}"),
                None => "Unknown — run a check".into(),
            },
        ));
        facts = facts.child(info_row(
            "Release date",
            release_date.unwrap_or_else(|| "\u{2014}".into()),
        ));
        facts = facts.child(info_row("Last check", last_check));

        // The action row: one button — the update menu is a popup
        // (update_popup.rs): it reads the channel's releases, lists every
        // version with its notes, and hands the chosen one to the updater.
        // The channel switches below keep their own flows. The button wears
        // what the newest release means for this build (Check / Up to date /
        // Update available) from the last check's verid, if there was one.
        let known_verid = self
            .settings
            .update
            .latest_verid
            .or(self.settings.data.updater.known_latest_verid);
        let actions = div().flex().flex_row().flex_wrap().gap(rem(8.0)).child(
            update_popup::render_update_button(
                "java-set-update-open",
                if channel.is_beta() {
                    "Check for updates (Beta)".into()
                } else {
                    "Check for updates".into()
                },
                update_popup::UpdateReady::of(known_verid),
                cx.listener(|this, _, _, cx| this.open_update_popup(cx)),
            ),
        );

        let mut body = div().flex().flex_col().gap(rem(12.0))
            .child(facts)
            .child(actions);

        // Auto-check preference (the launcher polls the channel's release
        // page — FolaAssets on Release, FolaAssets-BETA on Beta — on start
        // when on; the catalog's auto_update switch stays separate).
        body = body.child(switch_row(
            cx,
            "java-set-auto-update",
            "Automatic checks",
            if channel.is_beta() {
                "Check FolaAssets-BETA for a newer version when the launcher starts."
            } else {
                "Check FolaAssets for a newer version when the launcher starts."
            },
            self.settings.data.updater.auto_check,
            |this, on, _window, cx| {
                this.settings.data.updater.auto_check = *on;
                this.save_settings_status("Update preference saved.", cx);
            },
        ));

        // The "Get Beta Release" switch — its CHECKED state is the
        // EFFECTIVE channel ([`Self::update_channel`]: the build's own
        // channel floored in), so a Beta build shows the switch ON the
        // way it actually behaves — it checks Beta, install hand-off
        // included.
        //
        // ON on a RELEASE build asks first (the dialog below): "yes"
        // installs the latest Beta right away — the launcher becomes a
        // Beta build (title "FolaMC (Beta)", beta comparisons) after the
        // updater's swap+restart; "No" (or dismissing the dialog) toggles
        // the switch back off. ON on a BETA build is a no-op — the build
        // already sits on the Beta channel.
        //
        // OFF on a RELEASE build installs the latest Release right away,
        // no dialog: leaving the beta opt-in always means "back to the
        // stable line". OFF on a BETA build cannot just flip a
        // preference — the BUILD itself is beta — so it opens the
        // leave-Beta dialog, and only its Yes installs the latest
        // Release.
        body = body.child(switch_row(
            cx,
            "java-set-update-beta",
            "Get Beta Release",
            "Read updates from FolaAssets-BETA instead of FolaAssets — preview builds are published there.",
            self.update_channel().is_beta(),
            |this, on, _window, cx| {
                // The switch's new state IS the effective channel, so a
                // change replays the source line's slide-in.
                if this.update_channel().is_beta() != *on {
                    this.touch_update_source(cx);
                }
                if *on {
                    if crate::version::is_beta() {
                        // The floor already puts this build on Beta —
                        // nothing to install. Keep the setting in sync
                        // so a later Release build inherits the choice.
                        this.settings.data.updater.beta_channel = true;
                        this.save_settings_status(
                            "This build already runs the Beta channel.",
                            cx,
                        );
                    } else {
                        // Flip on optimistically, then ask. "No" flips it
                        // back off; the check in the dialog runs on the
                        // beta channel either way so it names the real,
                        // latest Beta.
                        this.settings.data.updater.beta_channel = true;
                        this.save_settings_now(cx);
                        this.check_for_updates(cx);
                        this.settings.beta_confirm_open = true;
                        // The switch that asks is a row of its own (label,
                        // description and track), which no face can stand in
                        // for on the way back: with no origin the question
                        // fades in and out on the spring.
                        this.travel_open(BETA_JOIN, 20.0, ColorRole::SURFACE, None, cx);
                    }
                } else if crate::version::is_beta() {
                    // Leaving Beta swaps the running build for a Release
                    // one — a decision, not a preference flip.
                    this.settings.leave_beta_confirm_open = true;
                    // As the join question above: no origin, a fade.
                    this.travel_open(BETA_LEAVE, 20.0, ColorRole::SURFACE, None, cx);
                } else {
                    this.settings.data.updater.beta_channel = false;
                    this.save_settings_status("Leaving Beta — installing the latest Release…", cx);
                    // Off means "back to Release NOW": install the stable
                    // channel's newest build.
                    this.install_channel_release(
                        crate::launcher::update::UpdateChannel::Release,
                        cx,
                    );
                }
            },
        ));

        // Check error or install feedback.
        if let Some(err) = self.settings.update.error.clone() {
            body = body.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .child(format!("Check failed: {err}")),
            );
        }
        if let Some((msg, is_error)) = self.settings.update.status.clone() {
            body = body.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(if is_error {
                        ColorRole::ERROR
                    } else {
                        ColorRole::PRIMARY
                    }))
                    .child(msg),
            );
        }

        block_card(
            "java-set-update-block",
            "system_update",
            "Update",
            "The launcher reads its channel's release page — FolaAssets on Release, FolaAssets-BETA on Beta, full releases only — and the bundled updater downloads this platform's artifact from the newest release and swaps it in.",
            body,
        )
        .into_any_element()
    }

    // ── Section: Troubleshooting (for fixing) ───────────────────────────────

    fn render_settings_troubleshoot(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let fix_body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "One-click fixes for the three things that usually break: stale \
                         catalog data, missing instances and missing folders.",
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(8.0))
                    .child(action_button(
                        cx,
                        "java-set-fix-refetch",
                        "cloud_sync",
                        "Re-fetch catalogs",
                        |this, _ev, _window, cx| {
                            this.retry_fetch(cx);
                            this.settings.status =
                                Some(("Fetching every catalog again…".to_string(), false));
                            cx.notify();
                        },
                    ))
                    .child(action_button(
                        cx,
                        "java-set-fix-rescan",
                        "inventory_2",
                        "Re-scan instances",
                        |this, _ev, _window, cx| {
                            this.refresh_instances();
                            let count = this.instances.len();
                            this.settings.status =
                                Some((format!("Found {count} instance(s)."), false));
                            cx.notify();
                        },
                    ))
                    .child(action_button(
                        cx,
                        "java-set-fix-repair",
                        "build",
                        if self.settings.repairing {
                            "Repairing…"
                        } else {
                            "Repair folders"
                        },
                        |this, _ev, _window, cx| this.repair_launcher_folders(cx),
                    )),
            );

        let fix_block = block_card(
            "java-set-fix-block",
            "build",
            "Quick fixes",
            "Run these first when something looks wrong.",
            fix_body,
        );

        // System information: the facts a bug report needs.
        let version = crate::version::version();
        let os = match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            other => other,
        };
        let java_state = match self.java_runtime {
            JavaRuntimeState::Found => "Found (the log prints its path)",
            JavaRuntimeState::Missing => "Not found — install JDK 17 or 21",
            JavaRuntimeState::Unknown => "Probing…",
        };
        let data_path = crate::launcher::data::data_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unavailable".into());

        let info_col = div()
            .flex()
            .flex_col()
            .gap(sx(8.0))
            .child(info_row("Launcher version", format!("v{version}")))
            .child(info_row("Operating system", os.to_string()))
            .child(info_row("Java runtime", java_state.to_string()))
            .child(info_row("Data folder", data_path));

        let info_block = block_card(
            "java-set-info-block",
            "monitor_heart",
            "System information",
            "Everything a bug report needs, in one place.",
            info_col,
        );

        // The last fetch errors, when there were any — the exact messages
        // the catalog fetches produced.
        let errors_block: AnyElement = if self.fetch_errors.is_empty() {
            div().into_any_element()
        } else {
            let mut list = div().flex().flex_col().gap(sx(6.0));
            for (idx, err) in self.fetch_errors.iter().take(6).enumerate() {
                list = list.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                        .child(format!("{}. {err}", idx + 1)),
                );
            }
            div()
                .w_full()
                .rounded(sx(20.0))
                .p(rem(16.0))
                .bg(color(ColorRole::ERROR_CONTAINER))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(8.0))
                        .child(
                            m3_type(div(), TypeRole::TitleSmall)
                                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                                .child("Recent catalog errors"),
                        )
                        .child(list),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(fix_block)
            .child(info_block)
            .child(errors_block)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // NOTE: no `use super::*` here — it would import gpui-kit's custom
    // `test` attribute macro, which then shadows the built-in #[test]
    // (the same note as skin3d.rs).
    use super::{pad_hsv, theme_scheme_of, LauncherSettings};
    use gpui_kit::{point, px, Bounds};
    use crate::scale::sx;
    use gpui_kit_material::color::ColorRole;

    /// The kit's paint as the driver sees it (`Paint::advance` in
    /// gpui-kit-material): one blend that restarts from the colour on screen
    /// whenever the target differs from the last one it was given, and four
    /// frames to arrive.
    #[derive(Clone, Copy)]
    struct FakePaint {
        target: Option<u8>,
        from: f32,
        current: f32,
        clock: f32,
    }

    impl FakePaint {
        const A: u8 = 10;
        const B: u8 = 200;

        fn new() -> Self {
            Self {
                target: None,
                from: 0.0,
                current: 0.0,
                clock: 0.0,
            }
        }

        fn advance(&mut self, target: u8) -> bool {
            if self.target != Some(target) {
                self.from = self.current;
                self.target = Some(target);
                self.clock = 0.0;
            }
            let t = (self.clock / 4.0).min(1.0);
            self.current = self.from + (f32::from(target) - self.from) * t;
            self.clock += 1.0;
            self.from != f32::from(target) && t < 1.0
        }
    }

    #[test]
    fn two_frame_chains_freeze_the_paint_the_way_every_old_click_did() {
        let mut paint = FakePaint::new();
        // Chain A gets under way...
        assert!(paint.advance(FakePaint::A));
        // ...then a second click starts chain B. From here on every frame
        // runs both, and each retarget restarts the blend where it stands.
        let frozen = paint.current;
        assert!(paint.advance(FakePaint::B));
        for _ in 0..200 {
            assert!(paint.advance(FakePaint::A), "chain A never settles");
            assert!(paint.advance(FakePaint::B), "chain B never settles");
        }
        assert_eq!(paint.current, frozen, "the paint never moves again");
    }

    #[test]
    fn the_one_chain_lands_on_the_latest_target_with_one_frame_per_tick() {
        use super::ThemeStepper;
        let mut paint = FakePaint::new();
        let mut driver = ThemeStepper::new();
        let mut scheduled = 0;
        driver.request(FakePaint::A, || scheduled += 1);
        assert_eq!(scheduled, 1, "the first click starts the one chain");
        assert!(driver.tick(|target| paint.advance(target)));
        // A click mid-flight only stores its target: the live chain picks it
        // up on its next frame, so there is never a second chain to fight.
        driver.request(FakePaint::B, || scheduled += 1);
        assert_eq!(scheduled, 1, "no second frame chain");
        let mut ticks = 0;
        // Every tick is one frame of the blend, the arriving one included:
        // the kit reports the blend settled on the frame it lands, and that
        // tick is the one that ends the chain — so it is counted here too.
        while {
            ticks += 1;
            driver.tick(|target| paint.advance(target))
        } {
            assert!(ticks < 20, "the chain must settle");
        }
        assert_eq!(paint.current, f32::from(FakePaint::B), "the paint lands on the latest target");
        assert_eq!(ticks, 5, "the retarget's frame and four to arrive, one frame per tick");
        // The chain ended on that last tick, so the next click starts a new one.
        driver.request(FakePaint::A, || scheduled += 1);
        assert_eq!(scheduled, 2, "a click after the chain ended starts a fresh chain");
        assert!(driver.tick(|target| paint.advance(target)));
        assert_eq!(paint.target, Some(FakePaint::A));
        // Nothing left to step toward: the chain ends at once.
        while driver.tick(|target| paint.advance(target)) {}
        assert_eq!(paint.current, f32::from(FakePaint::A));
        assert!(!driver.tick(|target| paint.advance(target)), "a settled chain asks for no frame");
    }

    #[test]
    fn many_points_in_one_frame_build_the_scheme_once_and_land_on_the_last() {
        use super::{ThemeRequest, ThemeStepper};
        let request_of = |seed: &str| {
            let mut settings = LauncherSettings::default();
            settings.appearance.background_palettes = true;
            settings.appearance.background_seed = seed.into();
            ThemeRequest::of(&settings)
        };
        let mut driver = ThemeStepper::new();
        // Four points of a drag delivered before the frame ran (a release,
        // a hue or the hex field go through the same call, one at a time).
        for seed in ["#ff0000", "#00ff00", "#0000ff", "#ffffff"] {
            driver.request(request_of(seed), || ());
        }
        // The fake kit takes four frames to settle; every frame asks for the
        // scheme once.
        let mut builds = 0;
        let mut landed = None;
        let mut frames = 0;
        let tick = |driver: &mut ThemeStepper<ThemeRequest>, builds: &mut usize, landed: &mut Option<gpui_kit_material::color::Scheme>, frames: &mut i32| -> bool {
            driver.tick(|request| {
                *builds += 1;
                *landed = Some(request.scheme());
                *frames += 1;
                *frames < 4
            })
        };
        assert!(tick(&mut driver, &mut builds, &mut landed, &mut frames));
        assert_eq!(builds, 1, "four points, one build on their frame");
        assert_eq!(landed, Some(request_of("#ffffff").scheme()), "the build is the last point's");
        while tick(&mut driver, &mut builds, &mut landed, &mut frames) {}
        assert_eq!(builds, 4, "one build per frame, none after the chain settled");
        assert_eq!(landed, Some(request_of("#ffffff").scheme()), "the paint ends on the last point");
        // The next frame's point is a build of its own: a fresh chain, whose
        // blend starts over — the kit's clock restarts with a new target, as
        // `FakePaint`'s does — so the four frames count from its first.
        driver.request(request_of("#ff0000"), || ());
        frames = 0;
        assert!(tick(&mut driver, &mut builds, &mut landed, &mut frames));
        assert_eq!(builds, 5);
        assert_eq!(landed, Some(request_of("#ff0000").scheme()));
    }
    #[test]
    fn a_point_on_the_colour_pad_reads_as_saturation_and_value() {
        let pad = Bounds {
            origin: point(sx(40.0), sx(600.0)),
            size: gpui_kit::size(sx(400.0), sx(150.0)),
        };
        // The corners: white at the top left, the pure hue at the top
        // right, black along the bottom.
        assert_eq!(pad_hsv(point(sx(40.0), sx(600.0)), pad), (0.0, 1.0));
        assert_eq!(pad_hsv(point(sx(440.0), sx(600.0)), pad), (1.0, 1.0));
        assert_eq!(pad_hsv(point(sx(440.0), sx(750.0)), pad), (1.0, 0.0));
        assert_eq!(pad_hsv(point(sx(40.0), sx(750.0)), pad), (0.0, 0.0));
        // The middle.
        let (saturation, value) = pad_hsv(point(sx(240.0), sx(675.0)), pad);
        assert!((saturation - 0.5).abs() < 1e-6 && (value - 0.5).abs() < 1e-6);

        // Off the pad: the nearest edge, never a colour off the scale.
        assert_eq!(pad_hsv(point(px(-50.0), sx(900.0)), pad), (0.0, 0.0));
        assert_eq!(pad_hsv(point(sx(900.0), sx(10.0)), pad), (1.0, 1.0));

        // A pad not laid out yet (no size) reads as its top-left corner
        // rather than dividing by zero.
        let flat = Bounds {
            origin: point(sx(0.0), sx(0.0)),
            size: gpui_kit::size(sx(0.0), sx(0.0)),
        };
        assert_eq!(pad_hsv(point(sx(7.0), sx(9.0)), flat), (0.0, 1.0));
    }

    #[test]
    fn a_picked_colour_is_the_seed_the_palette_comes_from() {
        let mut settings = LauncherSettings::default();
        settings.appearance.background_palettes = true;
        settings.appearance.background_source = "color".into();
        use crate::launcher::palette;
        settings.appearance.background_seed =
            palette::seed_hex(palette::hsv_seed(210.0, 0.7, 0.9));
        let from_colour = theme_scheme_of(&settings);
        assert_ne!(
            from_colour.get(ColorRole::PRIMARY),
            theme_scheme_of(&LauncherSettings::default()).get(ColorRole::PRIMARY)
        );

        // The source only says where the seed came from: the same colour
        // paints the same palette whichever source is chosen.
        settings.appearance.background_source = "wallpaper".into();
        assert_eq!(theme_scheme_of(&settings), from_colour);

        // Another colour, another palette.
        settings.appearance.background_seed =
            palette::seed_hex(palette::hsv_seed(20.0, 0.8, 0.9));
        assert_ne!(
            theme_scheme_of(&settings).get(ColorRole::PRIMARY),
            from_colour.get(ColorRole::PRIMARY)
        );
    }

    #[test]
    fn background_palettes_switch_the_scheme_to_the_seed() {
        let mut settings = LauncherSettings::default();
        let named = theme_scheme_of(&settings);
        assert_eq!(named, theme_scheme_of(&LauncherSettings::default()));

        // Ticked, with a seed: the scheme is generated from it and differs
        // from the named palette it replaces.
        settings.appearance.background_palettes = true;
        settings.appearance.background_seed = "#b3261e".into();
        let seeded = theme_scheme_of(&settings);
        assert_ne!(seeded.get(ColorRole::PRIMARY), named.get(ColorRole::PRIMARY));

        // Ticked, but no usable seed yet: falls back to the named palette
        // rather than an undefined scheme.
        settings.appearance.background_seed = "not a colour".into();
        assert_eq!(theme_scheme_of(&settings), named);

        // Two different seeds give two different palettes.
        settings.appearance.background_seed = "#146c2e".into();
        let green = theme_scheme_of(&settings);
        assert_ne!(green.get(ColorRole::PRIMARY), seeded.get(ColorRole::PRIMARY));

        // And the mode still applies to the generated scheme.
        settings.appearance.mode = "light".into();
        assert!(!theme_scheme_of(&settings).is_dark());
        settings.appearance.mode = "dark".into();
        assert!(theme_scheme_of(&settings).is_dark());
    }
}
