//! Material 3 Expressive dialogs for the Java client:
//! - Create instance (choose type → custom setup, with catalog search)
//! - Icon editor (customize icon background/symbol)
//! - Import instance (launcher paths + portal folder picker)
//! - Upload modpack (portal file picker)
//!
//! The dialogs are real `MaterialDialog`s from `gpui-kit-material`, and every
//! control is a kit component (`MaterialCard`, `FilterChip`, `TextField`,
//! `IconButton`, `MaterialButton`). Create instance and the Icon editor are
//! mounted in FolaMC's own dialog layer (`dialog_layer_with`, preparing.rs):
//! the Icon editor is one window that grows out of the Create dialog's big
//! icon and shrinks back into it (`container_transform`) — taking the
//! icon's colour at the icon and showing the icon inside it on the way
//! back — instead of a kit modal sliding up over it.
//! icon and shrinks back into it (`reveal_between`), instead of a kit modal
//! sliding up over it. A Discover project's popup grows the same way out of
//! the card's Install button (`install_travel`, for both engines).

use crate::scale::sx;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::InputState;
use gpui_kit::PathPromptOptions;
use std::path::PathBuf;
use std::rc::Rc;

use super::preparing::{container_transform, dialog_surface, fading, unseen, Scrim, Travel};
use super::update_popup::PopupMotion;
use super::*;
use crate::launcher::java::catalog::{CatalogItem, CatalogSource};
use crate::launcher::java::instances::{self, InstanceConfig};
// The Instance Group Select — its own component (modpack_groupselect):
// the destination dialog's pending creation now lives there.
use super::modpack_groupselect::{DestinationPending, ModpackGroupSelect};

const ICON_BACKGROUNDS: [u32; 12] = [
    0xF25C6A, 0xF28C4B, 0xF5D35A, 0x9BE564, 0x4FCB6B, 0x4A7CF3, 0x7A5AF8, 0xB46CF4, 0xF06FCF,
    0x39C6C9, 0x8C8C8C, 0xFFB74D,
];

const ICON_SYMBOLS: [&str; 26] = [
    "deployed_code",
    "inventory_2",
    "extension",
    "swords",
    "shield",
    "diamond",
    "forest",
    "water_drop",
    "pets",
    "rocket_launch",
    "auto_awesome",
    "star",
    "bolt",
    "castle",
    "science",
    "build",
    "savings",
    "emoji_events",
    "egg",
    "cookie",
    "sports_esports",
    "anchor",
    "local_fire_department",
    "public",
    "palette",
    "storage",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CreatePage {
    Choose,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoaderKind {
    Vanilla,
    Fabric,
    NeoForge,
    Forge,
    Quilt,
}

impl LoaderKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "Vanilla",
            LoaderKind::Fabric => "Fabric",
            LoaderKind::NeoForge => "NeoForge",
            LoaderKind::Forge => "Forge",
            LoaderKind::Quilt => "Quilt",
        }
    }

    fn from_catalog_loader(loader: &str) -> Self {
        match loader {
            "Fabric" => LoaderKind::Fabric,
            "NeoForge" => LoaderKind::NeoForge,
            "Forge" => LoaderKind::Forge,
            "Quilt" => LoaderKind::Quilt,
            _ => LoaderKind::Vanilla,
        }
    }
}

/// The sign-in method the Add-account dialog hosts. The Settings ▸ Account
/// section lists accounts only; every sign-in flow lives in this dialog,
/// entered from the "Add account" menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AddAccountMethod {
    Microsoft,
    ElyBy,
    #[cfg(feature = "offline-login")]
    Offline,
}

impl AddAccountMethod {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Microsoft => "Microsoft account",
            Self::ElyBy => "Ely.By account",
            #[cfg(feature = "offline-login")]
            Self::Offline => "Offline profile",
        }
    }

    /// The menu glyph for the method.
    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Microsoft => "login",
            Self::ElyBy => "key",
            #[cfg(feature = "offline-login")]
            Self::Offline => "cloud_off",
        }
    }
}

pub(super) struct JavaDialogs {
    pub create_open: bool,
    /// The Create instance dialog's way in and out: out of the button that
    /// opened it, back into it when closed (`DialogTravel`).
    pub create_travel: DialogTravel,
    /// The Home page's buttons that open a dialog, their rects by key: the
    /// dialog grows out of the one that was clicked.
    pub home_button_bounds: KeyedRestingBounds,
    pub page: CreatePage,
    pub page_t: M3Motion,
    pub import_open: bool,
    /// The Import dialog's way in and out (`DialogTravel`).
    pub import_travel: DialogTravel,

    /// The Add-account dialog: one menu entry per login method; the chosen
    /// method's form is hosted inside the dialog.
    pub add_account_open: bool,
    /// The Add-account dialog's way in and out (`DialogTravel`).
    pub add_account_travel: DialogTravel,
    pub add_account_method: AddAccountMethod,

    /// Ely.By sign-in form + offline profile name (dialog-owned inputs).
    pub ely_user_input: Option<Entity<InputState>>,
    pub ely_pass_input: Option<Entity<InputState>>,
    pub ely_otp_input: Option<Entity<InputState>>,
    pub ely_busy: bool,
    #[cfg(feature = "offline-login")]
    pub offline_name_input: Option<Entity<InputState>>,

    /// In-flight add-account device flow (shared with the login screen's
    /// `auth::spawn_device_flow` protocol). Settings ▸ Account renders the
    /// code card from this state.
    pub add_account_gen: u64,
    pub add_account_code: Option<String>,
    pub add_account_status: Option<String>,
    pub add_account_error: bool,
    pub add_account_busy: bool,

    pub search_input: Option<Entity<InputState>>,
    pub search_query: String,
    pub name_input: Option<Entity<InputState>>,
    pub import_path_input: Option<Entity<InputState>>,

    pub loader: LoaderKind,
    /// Selected loader version ("" = latest available).
    pub loader_version: String,
    pub game_version: String,
    pub version_picker_open: bool,
    pub version_search_input: Option<Entity<InputState>>,
    pub version_search_query: String,
    pub version_panel_t: M3Motion,
    pub version_choices_dirty: bool,
    pub version_choices_cache: Vec<(String, String)>,
    pub version_choices_total: usize,
    pub version_show_release: bool,
    pub version_show_snapshot: bool,
    pub version_show_beta: bool,
    pub version_show_alpha: bool,
    pub search_results: Vec<Rc<CatalogItem>>,
    pub search_results_total: usize,
    pub search_results_query: String,
    pub search_results_dirty: bool,
    /// Generation counter for the catalog search debounce (perf/1).
    pub search_debounce_gen: usize,

    pub icon_seed: u32,
    pub icon_bg_idx: usize,
    pub icon_symbol_idx: usize,
    pub icon_image: Option<PathBuf>,

    pub icon_editor_open: bool,
    /// The editor is asked for and on its way back into the Create dialog's
    /// icon (Cancel, Save, the close icon): still mounted, until the travel
    /// below has settled at the icon.
    pub icon_editor_closing: bool,
    /// The editor's travel between two rects: 0 at the Create dialog's big
    /// icon preview, 1 at the editor's own, on the bouncy spring — the
    /// window grows out of the icon, a touch past the editor, and back.
    pub icon_editor_t: M3Motion,
    /// Where the Create dialog's big icon preview rests: the editor's
    /// window starts there and shrinks back into it.
    pub icon_preview_bounds: RestingBounds,
    /// Where the editor rests when it is simply there: what its window
    /// grows towards.
    pub icon_editor_bounds: RestingBounds,
    /// The preparing dialog's rest: its size, recorded by the layer that carries it.
    pub preparing_bounds: RestingBounds,
    /// The way in and out of every other dialog, by the dialog's site: the
    /// spring, the control it grows out of and its own rect.
    pub travels: std::collections::HashMap<&'static str, DialogTravel>,
    /// Where each site's trigger rested, by site (written by
    /// `JavaClientView::travel_trigger`).
    pub travel_origins: std::collections::HashMap<&'static str, RestingBounds>,
    pub editor_bg_idx: usize,
    pub editor_symbol_idx: usize,
    pub editor_image: Option<PathBuf>,
    /// A background colour the user picked herself, when it is not one of
    /// the palette's: the icon's colour is this, else the palette swatch.
    pub icon_custom_bg: Option<u32>,
    pub editor_custom_bg: Option<u32>,
    /// The "Pick color" picker's state (the kit's ColorPicker), made on the
    /// editor's first render (it needs a window).
    pub color_picker: Option<Entity<ColorPickerState>>,
    /// When the editor last opened — the preview's morph reads this clock.
    pub icon_editor_opened_ms: f64,

    pub import_add_mode: bool,
    pub import_paths: Vec<PathBuf>,
    pub pending_import_path: Option<PathBuf>,
    pub status: Option<String>,
    pub status_error: bool,

    /// The Instance Group Select component (modpack_groupselect): the
    /// group — or No group — a new instance is created in, chosen
    /// before completing creation (plan §3.1).
    pub group_select: ModpackGroupSelect,
    /// Where the Create instance dialog's surface rests: what the Choose a
    /// destination window grows out of and shrinks back into.
    pub create_dialog_bounds: RestingBounds,
    /// Where that picker rests: what its window grows towards.
    pub destination_bounds: RestingBounds,

    /// perf/4: busy flags while instance creation/import runs on the
    /// background executor.
    pub creating: bool,
    pub importing: bool,

    /// The "Preparing …" dialog (the create flow's download steps).
    pub preparing: preparing::PreparingState,
    /// The finalize "Do you want to install Java?" dialog.
    pub java_picker: preparing::JavaPickerState,
    /// The create dialog's choices in Rust mode.
    pub rust: super::rust_create::RustCreate,
}

impl JavaDialogs {
    pub(super) fn new(now_ms: f64) -> Self {
        Self {
            create_open: false,
            create_travel: DialogTravel::default(),
            home_button_bounds: Arc::default(),
            page: CreatePage::Choose,
            page_t: M3Motion::spatial(1.0, now_ms),
            import_open: false,
            import_travel: DialogTravel::default(),
            add_account_open: false,
            add_account_travel: DialogTravel::default(),
            add_account_method: AddAccountMethod::Microsoft,
            ely_user_input: None,
            ely_pass_input: None,
            ely_otp_input: None,
            ely_busy: false,
            #[cfg(feature = "offline-login")]
            offline_name_input: None,
            add_account_gen: 0,
            add_account_code: None,
            add_account_status: None,
            add_account_error: false,
            add_account_busy: false,
            search_input: None,
            search_query: String::new(),
            name_input: None,
            import_path_input: None,
            loader: LoaderKind::Vanilla,
            loader_version: String::new(),
            game_version: String::new(),
            version_picker_open: false,
            version_search_input: None,
            version_search_query: String::new(),
            version_panel_t: M3Motion::spatial(0.0, now_ms),
            version_choices_dirty: true,
            version_choices_cache: Vec::new(),
            version_choices_total: 0,
            version_show_release: true,
            version_show_snapshot: false,
            version_show_beta: false,
            version_show_alpha: false,
            search_results: Vec::new(),
            search_results_total: 0,
            search_results_query: String::new(),
            search_results_dirty: true,
            search_debounce_gen: 0,
            icon_seed: 0x1234_5678,
            icon_bg_idx: 2,
            icon_symbol_idx: 0,
            icon_image: None,
            icon_editor_open: false,
            icon_editor_closing: false,
            icon_editor_t: M3Motion::bouncy(0.0, now_ms),
            icon_preview_bounds: Arc::default(),
            icon_editor_bounds: Arc::default(),
            preparing_bounds: Arc::default(),
            travels: std::collections::HashMap::new(),
            travel_origins: std::collections::HashMap::new(),
            editor_bg_idx: 2,
            editor_symbol_idx: 0,
            editor_image: None,
            icon_custom_bg: None,
            editor_custom_bg: None,
            color_picker: None,
            icon_editor_opened_ms: 0.0,
            import_add_mode: false,
            import_paths: Vec::new(),
            pending_import_path: None,
            status: None,
            status_error: false,
            group_select: ModpackGroupSelect::new(),
            create_dialog_bounds: Arc::default(),
            destination_bounds: Arc::default(),
            creating: false,
            importing: false,
            preparing: preparing::PreparingState::new(),
            java_picker: preparing::JavaPickerState::new(),
            rust: Default::default(),
        }
    }

    pub(super) fn tick(&mut self, now_ms: f64) -> bool {
        // Every dialog on the registry (the sites without a field of their own).
        let registry_moving = self.travels.values_mut().any(|travel| travel.tick(now_ms));
        let _ = self.page_t.sample(now_ms);
        let _ = self.version_panel_t.sample(now_ms);
        // The Icon editor's window: once it has shrunk back into the icon,
        // the editor leaves the tree.
        let _ = self.icon_editor_t.sample(now_ms);
        if self.icon_editor_closing && self.icon_editor_t.is_settled() {
            self.icon_editor_closing = false;
        }
        // The Create, Import and Add-account dialogs travel on the bouncy
        // spring — out of the button that opened them, and back into it;
        // once one is back, it leaves the tree (its `open` flag goes here).
        let mut moving = false;
        for (travel, open) in [
            (&mut self.create_travel, &mut self.create_open),
            (&mut self.import_travel, &mut self.import_open),
            (&mut self.add_account_travel, &mut self.add_account_open),
        ] {
            moving |= travel.tick(now_ms);
            if !travel.motion.open {
                *open = false;
            }
        }
        if moving {
            return true;
        }
        registry_moving
            || self.page_t.unsettled
            || self.version_panel_t.unsettled
            || !self.icon_editor_t.is_settled()
            // The Create instance dialog and its destination picker are one
            // window changing shape: the picker leaves once it has shrunk back.
            || self.group_select.settle(now_ms)
    }

    /// The Icon editor is on screen: open, or shrinking back into the
    /// Create dialog's icon.
    pub(super) fn icon_editor_shown(&self) -> bool {
        self.icon_editor_open || self.icon_editor_closing
    }

    /// The Create instance dialog is mounted: open, and not put away for
    /// the fullscreen version picker. The root mounts its layer on this, and
    /// the destination picker's window carries the dialog's content only
    /// while it does — a dialog that is not on screen has nothing to come
    /// back to.
    pub(super) fn create_dialog_shown(&self) -> bool {
        self.create_open && !self.version_picker_open
    }

    /// The editor leaves at once, its travel forgotten (the Create dialog
    /// it grows out of is closing under it): the next opening starts from
    /// the icon again.
    pub(super) fn drop_icon_editor(&mut self, now_ms: f64) {
        self.icon_editor_open = false;
        self.icon_editor_closing = false;
        self.icon_editor_t = M3Motion::bouncy(0.0, now_ms);
    }

    fn next_rand(&mut self, max: usize) -> usize {
        if max == 0 {
            return 0;
        }
        self.icon_seed = self
            .icon_seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.icon_seed as usize) % max
    }

    fn randomize_main_icon(&mut self) {
        self.icon_bg_idx = self.next_rand(ICON_BACKGROUNDS.len());
        self.icon_symbol_idx = self.next_rand(ICON_SYMBOLS.len());
        self.icon_image = None;
        self.icon_custom_bg = None;
    }

    fn randomize_editor_icon(&mut self) {
        self.editor_bg_idx = self.next_rand(ICON_BACKGROUNDS.len());
        self.editor_symbol_idx = self.next_rand(ICON_SYMBOLS.len());
        self.editor_image = None;
        self.editor_custom_bg = None;
    }

    /// The dialog's icon colour: her own pick, else the palette's swatch.
    fn icon_bg_hex(&self) -> u32 {
        icon_background(self.icon_custom_bg, self.icon_bg_idx)
    }

    /// The editor's icon colour, the same way.
    fn editor_bg_hex(&self) -> u32 {
        icon_background(self.editor_custom_bg, self.editor_bg_idx)
    }

    /// Give the editor a colour: one of the palette's selects that swatch
    /// (so it shows as chosen); anything else is her own pick.
    fn set_editor_colour(&mut self, hex: u32) {
        match palette_swatch_of(hex) {
            Some(index) => {
                self.editor_custom_bg = None;
                self.editor_bg_idx = index;
            }
            None => self.editor_custom_bg = Some(hex & 0xFF_FFFF),
        }
    }
}

/// The icon's background colour: the picked one when there is one, else the
/// palette's swatch at `idx`.
pub(super) fn icon_background(custom: Option<u32>, idx: usize) -> u32 {
    custom.unwrap_or(ICON_BACKGROUNDS[idx % ICON_BACKGROUNDS.len()])
}

/// The palette swatch that is exactly `hex`, if there is one.
pub(super) fn palette_swatch_of(hex: u32) -> Option<usize> {
    ICON_BACKGROUNDS.iter().position(|swatch| *swatch == hex & 0xFF_FFFF)
}

/// How far the editor's preview has grown, 0 (the Create dialog's icon
/// size) to 1 (the editor's), `elapsed_ms` after the editor opened: the
/// expressive bouncy arrival — it grows past full size and settles back.
pub(super) fn editor_morph(elapsed_ms: f64) -> f32 {
    let t = (elapsed_ms / EDITOR_MORPH_MS).clamp(0.0, 1.0) as f32;
    let c1 = 1.30158_f32;
    let c3 = c1 + 1.0;
    let u = t - 1.0;
    1.0 + c3 * u * u * u + c1 * u * u
}

/// How long the preview's growth takes.
pub(super) const EDITOR_MORPH_MS: f64 = 460.0;

/// `#RRGGBB` for the instance file.
pub(super) fn hex_text(hex: u32) -> String {
    format!("#{:06X}", hex & 0xFF_FFFF)
}

/// The Hsla of an opaque `0xRRGGBB` colour.
pub(super) fn hsla_of(hex: u32) -> Hsla {
    Hsla::from(hex_rgba(hex & 0xFF_FFFF, 1.0))
}

/// The opaque `0xRRGGBB` colour of an Hsla. Icon backgrounds are solid, so
/// the alpha is not kept.
pub(super) fn hex_of(color: Hsla) -> u32 {
    let c = color.to_rgb();
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(c.r) << 16) | (channel(c.g) << 8) | channel(c.b)
}

/// Where a dialog's surface — or a thing a dialog grows out of — rested
/// when it was last painted, in window coordinates. A canvas inside it
/// records this every frame it is painted; a travel (`container_transform`)
/// reads it.
pub(super) type RestingBounds = Arc<Mutex<Option<Bounds<Pixels>>>>;

/// The canvas that records what it is painted over: absolute, filling the
/// box it is put in, so that box should be exactly the surface's size.
pub(super) fn bounds_recorder(slot: RestingBounds) -> AnyElement {
    canvas(
        move |bounds, _, _| {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// [`bounds_recorder`] for a surface the plain layer centres — the Preparing
/// dialog, the Rust job's Status Menu: it records where a surface of the size
/// it measures *rests*, centred in `viewport` ([`resting_rect`]), never where
/// it was laid out this frame. A travel carries the surface at an offset, and
/// a rect recorded mid-flight would become the next frame's target: the
/// window would drift towards the pill and the hand-over would jump. Like
/// every recorder it is absolute, filling the box it is put in — so that box
/// must be exactly the surface's size ([`tracked_surface`]). Put in a box
/// that is absolute itself (`inset_0` inside the plain layer's centred
/// wrapper) it measured nothing: the wrapper had no in-flow child to size
/// it, so it was a 0×0 point at the window's centre, the surface was laid
/// out from that point towards the bottom-right (the owner's off-centre
/// Preparing dialog), and the window travelled to a dot at the centre.
pub(super) fn resting_bounds_recorder(slot: RestingBounds, viewport: Size<Pixels>) -> AnyElement {
    canvas(
        move |bounds, _, _| {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(resting_rect(bounds.size, viewport));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Where each of many things rested when it was last painted, by key: the
/// Discover cards' Install buttons share one of these. A canvas in each
/// button records its own rect under the row's id, so the project's popup
/// grows out of the button that was clicked — not whichever one painted
/// last, which is all a single [`RestingBounds`] could say.
pub(super) type KeyedRestingBounds = Arc<Mutex<HashMap<String, Bounds<Pixels>>>>;

/// [`bounds_recorder`] for a [`KeyedRestingBounds`] slot: what it is painted
/// over is recorded under `key`.
pub(super) fn keyed_bounds_recorder(slots: KeyedRestingBounds, key: String) -> AnyElement {
    canvas(
        move |bounds, _, _| {
            let mut slots = slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match slots.get_mut(&key) {
                Some(recorded) => *recorded = bounds,
                None => {
                    slots.insert(key, bounds);
                }
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// A dialog surface that records where it rests: the wrapper is exactly
/// the surface's size, so the canvas inside records the surface's own
/// bounds at its own place — laid out at rest by the plain layer, or at
/// the same place by the frame before a travel (`unseen`, which lays out
/// a popup the plain layer has not placed yet exactly where it will).
pub(super) fn tracked_surface(
    surface: impl IntoElement,
    selector: &'static str,
    bounds: RestingBounds,
) -> AnyElement {
    div()
        .relative()
        .debug_selector(move || selector.into())
        .child(surface)
        .child(bounds_recorder(bounds))
        .into_any_element()
}

/// The kit dialog's corner, which the kit fixes at 28 px whatever the
/// dialog's size: what a window that grows into one of its dialogs rounds
/// to.
pub(super) const DIALOG_CORNER: f32 = 28.0;

/// The corner of a Discover card's Install button: a small button is a
/// 40 dp pill.
const INSTALL_CORNER: f32 = 20.0;

/// Where a dialog rests in the window before the plain layer has laid it
/// out there — what a window growing out of a control travels to. The size
/// is the dialog's own, as the canvas inside it recorded it
/// ([`tracked_surface`]; [`dialog_rest_size`]): while the window carries the
/// dialog its place is not its resting one, but its size is exact, and the
/// canvas has it from the first frame the dialog is laid out. The width is
/// the kit's, never the caller's `width` — a Medium dialog is 560 dp
/// however its caller names it, and a dialog with a `max_width` narrows
/// with the window — and a window of another width carried the dialog cut,
/// or beside a margin of its own, for the whole settle of the spring. Only
/// before the dialog has ever been laid out is the rect `width` wide (in
/// rems), leaving the viewport 100 px above and below — a frame at which
/// the window is still the control's size, so that rect is never seen.
/// Centred, as the plain layer centres a dialog ([`resting_rect`]), whatever
/// the recorded width: the plain layer clamps nothing, and neither does this.
pub(super) fn dialog_rest_rect(
    window: &Window,
    width: f32,
    recorded: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let viewport = window.viewport_size();
    let nominal_width = rem(width).to_pixels(window.rem_size());
    resting_rect(dialog_rest_size(nominal_width, viewport, recorded), viewport)
}

/// The size a window takes for a dialog: the one recorded inside it — of
/// its place nothing is used, for the reason [`resting_rect`] gives. Until
/// anything was recorded, `nominal_width` and a height that leaves
/// `viewport` 100 px above and below, never below zero.
pub(super) fn dialog_rest_size(
    nominal_width: Pixels,
    viewport: Size<Pixels>,
    recorded: Option<Bounds<Pixels>>,
) -> Size<Pixels> {
    recorded.map_or_else(
        || size(nominal_width, px((f32::from(viewport.height) - 200.0).max(0.0))),
        |rest| rest.size,
    )
}

/// Where a surface of `size` rests when the plain layer centres it in the
/// window — what a window travels to when what it carries is centred at
/// rest. The size is exact on any frame the surface is laid out, even one
/// where the window carries it; its *place* on such a frame is not (see
/// [`tracked_surface`]), so a travel takes the recorded size and this rule,
/// never the recorded rect.
pub(super) fn resting_rect(size: Size<Pixels>, viewport: Size<Pixels>) -> Bounds<Pixels> {
    let origin = point(
        px((f32::from(viewport.width) - f32::from(size.width)) / 2.0),
        px((f32::from(viewport.height) - f32::from(size.height)) / 2.0),
    );
    Bounds { origin, size }
}

/// A dialog's surface (`dialog`, already wrapped by [`tracked_surface`])
/// seen through the window that grows out of a Discover card's Install
/// button (`origin`) into the dialog's own rect (`to`), placed at the
/// spring's raw value `u`: the button at 0, the dialog at 1.
pub(super) fn install_travel(
    origin: Bounds<Pixels>,
    to: Bounds<Pixels>,
    u: f32,
    window: &Window,
    dialog: AnyElement,
) -> AnyElement {
    let corner = f32::from(rem(INSTALL_CORNER).to_pixels(window.rem_size()));
    container_transform(
        Travel::new(origin, to, corner, DIALOG_CORNER, dialog)
            // The window is the button at 0 and the popup at 1: the tonal
            // button's colour first, the popup's surface last, so neither
            // hand-over has a seam.
            .ink(
                color(ColorRole::SECONDARY_CONTAINER),
                color(ColorRole::SURFACE_CONTAINER_HIGH),
            )
            // The button's own face rides at its place in the window: the
            // window is still the button as it leaves, and is the button
            // again before it has arrived.
            .back(origin, install_button_face())
            .at(u),
    )
}

/// The Discover card's Install button as a travel draws it at the button's
/// place inside the window (`Travel::back`): the same button, doing nothing.
fn install_button_face() -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            material_button("java-install-face", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(button_icon("add"))
                .child("Install"),
        )
        .into_any_element()
}

/// One dialog's way in and out: the spring (`PopupMotion`), the control it
/// grows out of, and its own rect. The dialog is mounted while
/// `motion.open`; the client's tick (`JavaDialogs::tick`) drops it once the
/// way back has settled.
#[derive(Default)]
pub(super) struct DialogTravel {
    pub motion: PopupMotion,
    /// None when no control opened the dialog (a key, a job): it is then
    /// simply there, and simply gone.
    pub origin: Option<Control>,
    /// The dialog's own rect, recorded whenever it is laid out.
    pub rest: RestingBounds,
}

/// The control a dialog grows out of: where it rested, its corner (in rems)
/// and its container colour — what the window is where it starts — and its
/// face, which the window shows again on the way back. And the popup's
/// surface at the other end, `ink_to` and `elevation`: what the window is,
/// and the shadow it rests in, where it arrives. Every popup a control
/// opens here is a kit dialog ([`dialog_surface`]), so that is what
/// [`Control::new`] gives it.
#[derive(Clone)]
pub(super) struct Control {
    pub bounds: Bounds<Pixels>,
    pub corner: f32,
    pub ink: Rgba,
    pub face: Option<Face>,
    /// The popup's surface colour: what the window is at the popup.
    pub ink_to: Rgba,
    /// The shadow the popup rests in: the window's to paint.
    pub elevation: Vec<BoxShadow>,
}

/// A control's face as the travel draws it (`Travel::back`): the kit's own
/// component under an id of its own and with no click target — the real
/// control is still on the page under the layer, and nothing else may carry
/// its id.
#[derive(Clone)]
pub(super) enum Face {
    Button {
        id: &'static str,
        variant: ButtonVariant,
        size: ButtonSize,
        icon: Option<&'static str>,
        trailing: bool,
        label: String,
        /// The account trigger's status chip: its dot and its label.
        chip: Option<(u32, String)>,
    },
    /// A split button whose menu is not open.
    Split {
        id: &'static str,
        label: &'static str,
        more: &'static str,
        icon: &'static str,
        variant: ButtonVariant,
        size: ButtonSize,
    },
    /// The chevron segment of a filled split button.
    Chevron,
}

impl Face {
    fn draw(&self) -> AnyElement {
        match self {
            Self::Button { id, variant, size, icon, trailing, label, chip } => {
                let mut button = material_button(*id, *variant).button_size(*size);
                if let Some(icon) = icon {
                    button = button.icon(button_icon(icon));
                    if *trailing {
                        button = button.icon_position(ButtonIconPosition::Trailing);
                    }
                }
                let mut button = button.child(label.clone());
                if let Some((dot, text)) = chip {
                    button = button.child(status_chip(*dot, text));
                }
                button.into_any_element()
            }
            Self::Split { id, label, more, icon, variant, size } => SplitButton::new(*id, *label, *more)
                .icon(button_icon(icon))
                .variant(*variant)
                .button_size(*size)
                .into_any_element(),
            Self::Chevron => div()
                .size_full()
                .rounded_tl(sx(16.0))
                .rounded_bl(sx(16.0))
                .rounded_tr(sx(28.0))
                .rounded_br(sx(28.0))
                .bg(color(ColorRole::PRIMARY))
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon("expand_more", 24.0, ColorRole::ON_PRIMARY))
                .into_any_element(),
        }
    }
}

impl Control {
    /// A control that opens a kit dialog: the window is the control's
    /// colour at the control and the dialog's surface at the dialog.
    pub(super) fn new(bounds: Bounds<Pixels>, corner: f32, ink: Rgba, face: Option<Face>) -> Self {
        let (ink_to, elevation) = dialog_surface();
        Self { bounds, corner, ink, face, ink_to, elevation }
    }

    /// The travel between this control and the popup's own rect (`to`): the
    /// window is the control's colour at the control and the popup's
    /// surface at the popup, in the shadow the popup rests in, and shows
    /// the control's face on the way back. `rem_size` is the window's, for
    /// the control's corner.
    fn travel_to(&self, to: Bounds<Pixels>, rem_size: Pixels, dialog: AnyElement) -> Travel {
        let corner = f32::from(rem(self.corner).to_pixels(rem_size));
        let mut travel = Travel::new(self.bounds, to, corner, DIALOG_CORNER, dialog)
            .ink(self.ink, self.ink_to)
            .elevation(self.elevation.clone());
        if let Some(face) = &self.face {
            travel = travel.back(self.bounds, face.draw());
        }
        travel
    }

    /// A dialog seen through the window between this control and the
    /// dialog's own rect (`to`), at the spring's raw value `u`.
    fn travel(
        &self,
        to: Bounds<Pixels>,
        u: f32,
        window: &Window,
        dialog: AnyElement,
    ) -> AnyElement {
        container_transform(self.travel_to(to, window.rem_size(), dialog).at(u))
    }
}

impl DialogTravel {
    /// Mount the dialog and start its way out of `origin`.
    pub(super) fn show(&mut self, now_ms: f64, origin: Option<Control>) {
        self.origin = origin;
        self.motion.show(now_ms);
    }

    /// Close: the window shrinks back into the control it came out of.
    pub(super) fn hide(&mut self, now_ms: f64) {
        self.motion.hide(now_ms);
    }

    /// The dialog leaves at once, its travel forgotten: a path that closes
    /// on its own has no way back into the control.
    pub(super) fn drop(&mut self) {
        *self = Self::default();
    }

    /// True while the dialog moves or has just left the tree.
    pub(super) fn tick(&mut self, now_ms: f64) -> bool {
        self.motion.tick(now_ms)
    }

    /// The dialog's surface for its layer, whether the layer's own entrance
    /// plays, and the scrim: the plain dialog at rest, or with no control
    /// to come out of; while the spring runs, the window that carries it,
    /// and the scrim travels with it — it deepens as the window grows out
    /// of the control and lifts as it shrinks back in. A dialog with no
    /// control fades with the spring on its way out. `rest` is the dialog's
    /// recorded rect — its size from the first frame of a travel, its whole
    /// rect once the plain layer has placed it.
    pub(super) fn surface(
        &mut self,
        now_ms: f64,
        window: &Window,
        width: f32,
        rest: &RestingBounds,
        dialog: AnyElement,
    ) -> (AnyElement, bool, Scrim) {
        let resting = !self.motion.closing && self.motion.is_settled();
        match (self.origin.clone(), resting) {
            (Some(control), false) => {
                let recorded = rest.lock().ok().and_then(|recorded| *recorded);
                let Some(recorded) = recorded else {
                    // The frame before a travel: the popup has never been
                    // laid out, so the window has no rect of its own to grow
                    // towards. It is laid out where the plain layer puts it,
                    // unseen, and records its size there (`tracked_surface`);
                    // the window runs from the next frame towards that. Grown
                    // towards the caller's named width instead, it carried
                    // the popup beside a margin of window for the whole
                    // first travel — the first time a popup opened, every
                    // time (the Icon editor has always started this way).
                    return (unseen(dialog), false, Scrim::Travel { shade: 1.0, at: 0.0 });
                };
                let to = dialog_rest_rect(window, width, Some(recorded));
                let u = self.motion.at(now_ms);
                (control.travel(to, u, window, dialog), false, Scrim::Travel { shade: 1.0, at: u })
            }
            (None, false) => {
                let u = self.motion.at(now_ms);
                (fading(dialog, u), true, Scrim::Travel { shade: 1.0, at: u })
            }
            _ => (dialog, true, Scrim::Shade(1.0)),
        }
    }
}

/// The Create dialog's big icon preview: the rect the Icon editor's window
/// grows out of.
pub(super) const CREATE_ICON_SIZE: f32 = 80.0;
pub(super) const CREATE_ICON_CORNER: f32 = 24.0;

pub(super) fn field_label(text: &'static str) -> Div {
    m3_type(div(), TypeRole::LabelLarge)
        .text_color(color(ColorRole::ON_SURFACE))
        .child(text)
}

pub(super) fn status_line(status: Option<String>, is_error: bool) -> Option<Div> {
    let msg = status?;
    let role = if is_error {
        ColorRole::ERROR
    } else {
        ColorRole::PRIMARY
    };
    let icon_name = if is_error { "error" } else { "info" };
    Some(
        m3_type(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(8.0))
                .child(role_icon(icon_name, 16.0, role))
                .child(div().min_w_0().child(msg)),
            TypeRole::BodySmall,
        )
        .text_color(color(role)),
    )
}

fn render_icon_preview(
    bg_hex: u32,
    symbol_idx: usize,
    image: Option<&PathBuf>,
    size: f32,
    radius: f32,
    icon_size: f32,
) -> AnyElement {
    let hex = bg_hex & 0xFF_FFFF;
    let symbol_name = ICON_SYMBOLS[symbol_idx % ICON_SYMBOLS.len()];
    let mut el = div()
        .size(sx(size))
        .rounded(sx(radius))
        .bg(hex_rgba(hex, 1.0))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0();
    if let Some(path) = image {
        el = el.child(
            img(path.clone())
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon(
                            "broken_image",
                            icon_size * 0.8,
                            ColorRole::ON_PRIMARY,
                        ))
                        .into_any_element()
                }),
        );
    } else {
        // Use a dark ink that stays legible over the bright icon palette.
        el = el.child(
            MaterialIcon::from(symbol(symbol_name))
                .size(sx(icon_size))
                .color(rgba(0x211A2EFF)),
        );
    }
    el.into_any_element()
}

/// Hover feedback for dialog text buttons (Cancel / Back). The stock
/// MaterialButton draws no state layer for its Text variant, so the
/// destination dialog's Cancel read as dead on hover. This wraps the
/// button in a rounded container that washes its background at 8% on
/// hover — the same state layer Material 3 specifies.
pub(super) fn hover_text_button(button: impl IntoElement) -> impl IntoElement {
    div()
        .id(ElementId::Name(SharedString::from("hoverable-text-btn")))
        .rounded(sx(20.0))
        .hover(|d| d.bg(color(ColorRole::ON_SURFACE).opacity(0.08)))
        .child(button)
}

/// M3E entrance stagger for dialog content (rows/cards slide in one
/// after another instead of popping in dead) — same anatomy as the
/// preparing dialog's step rows.
pub(super) fn stagger_in(id: impl Into<ElementId>, delay_ms: u64, child: impl IntoElement) -> AnyElement {
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(delay_ms + 200))
        .with_easing(folamc_ui_kit::xml::motion::easing(
            folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL,
        ));
    let gate = if delay_ms == 0 {
        0.0
    } else {
        (delay_ms as f32 / (delay_ms + 200) as f32).clamp(0.0, 0.9)
    };
    div()
        .with_animation(id, anim, move |el, d| {
            // Unclamped t: the spring overshoot past 1.0 is the bounce.
            let t = if gate > 0.0 {
                (d - gate) / (1.0 - gate)
            } else {
                d
            };
            el.opacity(t.clamp(0.0, 1.0)).mt(px(8.0 * (1.0 - t)))
        })
        .child(child)
        .into_any_element()
}

/// A full-width M3 filled action card used for the four create options.
fn option_card(
    id: &'static str,
    symbol_name: &'static str,
    title: &'static str,
    subtitle: &'static str,
    view: WeakEntity<JavaClientView>,
    action: impl Fn(&mut JavaClientView, &mut Window, &mut Context<JavaClientView>) + 'static,
) -> AnyElement {
    let action = Rc::new(action);
    MaterialCard::new(id, CardVariant::Filled)
        .rounded(sx(20.0))
        .h_full()
        .accessibility_label(title)
        .on_click(move |_, window, cx| {
            let action = action.clone();
            let _ = view.update(cx, |this, cx| action(this, window, cx));
        })
        .child(
            div()
                .p(rem(14.0))
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(
                    div()
                        .size(rem(42.0))
                        .rounded(sx(15.0))
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon(
                            symbol_name,
                            23.0,
                            ColorRole::ON_SECONDARY_CONTAINER,
                        )),
                )
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(title),
                )
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(subtitle),
                ),
        )
        .into_any_element()
}

impl JavaClientView {
    pub(super) fn open_create_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_create_dialog_from(None, cx);
    }

    /// The slot a site's trigger records its rect in, made on first use.
    fn travel_slot(&mut self, site: &'static str) -> RestingBounds {
        self.dialogs.travel_origins.entry(site).or_default().clone()
    }

    /// A dialog's trigger — the button that opens it — wrapped so its rect
    /// is recorded for `site` every frame it paints. The wrapper is exactly
    /// the trigger's size, so a trigger inside a row keeps its place.
    pub(super) fn travel_trigger(
        &mut self,
        site: &'static str,
        trigger: impl IntoElement,
    ) -> AnyElement {
        let slot = self.travel_slot(site);
        div().relative().child(trigger).child(bounds_recorder(slot)).into_any_element()
    }

    /// Open `site`'s dialog out of the trigger that was pressed: the
    /// trigger's rect, corner and colour are where the window starts, and
    /// `face` is what it shows there on the way back (the trigger's looks
    /// under an id of its own). A trigger that has never painted leaves the
    /// dialog no origin: it fades in instead.
    pub(super) fn travel_open(
        &mut self,
        site: &'static str,
        corner: f32,
        ink: ColorRole,
        face: Option<Face>,
        cx: &mut Context<Self>,
    ) {
        let origin = self
            .dialogs
            .travel_origins
            .get(site)
            .and_then(|slot| slot.lock().ok())
            .and_then(|slot| *slot)
            .map(|bounds| Control::new(bounds, corner, color(ink), face));
        let now = self.now_ms();
        self.dialogs.travels.entry(site).or_default().show(now, origin);
        cx.notify();
    }

    /// Close `site`'s dialog: back into its trigger, or away at once when
    /// it had none. The dialog stays mounted until the window has arrived.
    pub(super) fn travel_close(&mut self, site: &'static str, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.dialogs.travels.entry(site).or_default().hide(now);
        cx.notify();
    }

    /// A path that closes `site`'s dialog on its own: it leaves at once.
    pub(super) fn travel_drop(&mut self, site: &'static str) {
        if let Some(travel) = self.dialogs.travels.get_mut(site) {
            travel.drop();
        }
    }

    /// Whether `site`'s dialog is mounted: asked for, or on its way back.
    pub(super) fn travel_mounted(&self, site: &str) -> bool {
        self.dialogs.travels.get(site).is_some_and(|travel| travel.motion.open)
    }

    /// `site`'s dialog for its layer: the dialog as the plain layer draws it
    /// at rest, the window that carries it while it travels, and the scrim
    /// that travels with it.
    pub(super) fn travel_layer(
        &mut self,
        site: &'static str,
        now_ms: f64,
        window: &Window,
        width: f32,
        dialog: AnyElement,
        close: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rest = self.dialogs.travels.entry(site).or_default().rest.clone();
        let tracked = tracked_surface(dialog, site, Arc::clone(&rest));
        let (surface, enter, scrim) = match self.dialogs.travels.get_mut(site) {
            Some(travel) => travel.surface(now_ms, window, width, &rest, tracked),
            None => (tracked, true, Scrim::Shade(1.0)),
        };
        self.dialog_layer_scrim(site, surface, close, enter, scrim, cx)
    }

    /// The Home page's button recorded under `key`, as a dialog's origin:
    /// its rect, its corner and colour, and the face the travel shows on
    /// the way back. None until the button has painted once.
    fn home_control(
        &self,
        key: &str,
        corner: f32,
        ink: ColorRole,
        face: Option<Face>,
    ) -> Option<Control> {
        let bounds = self
            .dialogs
            .home_button_bounds
            .lock()
            .ok()
            .and_then(|buttons| buttons.get(key).copied())?;
        Some(Control::new(bounds, corner, color(ink), face))
    }

    /// The trigger of the menu that is open, as a dialog's origin. An
    /// item's handler runs before the menu is dismissed, so the menu that
    /// opened the dialog is still open here.
    fn menu_control(&self, face: impl Fn(&'static str) -> Option<Face>) -> Option<Control> {
        let (site, menu) = self.suck_menus.iter().find(|(_, menu)| menu.open)?;
        let bounds = menu.trigger.lock().ok().and_then(|bounds| *bounds)?;
        Some(Control::new(bounds, 12.0, color(ColorRole::SECONDARY_CONTAINER), face(site)))
    }

    /// The Create instance dialog out of the Home page's Create instance
    /// split button.
    pub(super) fn open_create_dialog_from_home(&mut self, cx: &mut Context<Self>) {
        let origin = self.home_control(
            "create",
            28.0,
            ColorRole::PRIMARY,
            Some(Face::Split {
                id: "java-create-split-face",
                label: "Create instance",
                more: "More create options",
                icon: "add",
                variant: ButtonVariant::Filled,
                size: ButtonSize::Medium,
            }),
        );
        self.open_create_dialog_from(origin, cx);
    }

    /// The Import dialog out of the Home page's Import button.
    pub(super) fn open_import_dialog_from_home(&mut self, cx: &mut Context<Self>) {
        let origin = self.home_control(
            "import",
            16.0,
            ColorRole::SECONDARY_CONTAINER,
            Some(Face::Button {
                id: "java-import-launcher-face",
                variant: ButtonVariant::Tonal,
                size: ButtonSize::Medium,
                icon: Some("download"),
                trailing: false,
                label: "Import from launcher".into(),
                chip: None,
            }),
        );
        self.open_import_dialog_from(origin, cx);
    }

    /// The Create instance dialog, growing out of `origin` (None: simply
    /// there — opened by the rail's button or the quick-create key).
    pub(super) fn open_create_dialog_from(
        &mut self,
        origin: Option<Control>,
        cx: &mut Context<Self>,
    ) {
        if self.engine == Engine::Rust {
            // A new instance starts with the Minecraft version: the Horizon
            // build appears once it is chosen.
            self.dialogs.rust.reset_choice();
            self.load_rust_builds(cx);
        }
        let now = self.now_ms();
        // The Create instance dialog takes the window. The Create group
        // dialog's layer mounts above this one (`render_instance_overlays`
        // is a later child of the root than `render_create_dialog`), so a
        // Create group dialog still on screen — open, or shrinking back
        // into its button — would sit on top of Create instance until its
        // travel ended: "Create instance shows the Create group dialog,
        // then flickers into its form". It leaves at once.
        self.drop_create_group_dialog();
        self.dialogs.create_open = true;
        self.dialogs.create_travel.show(now, origin);
        self.dialogs.page = CreatePage::Choose;
        self.dialogs.page_t = M3Motion::spatial(0.0, now);
        self.dialogs.page_t.set_target(1.0, now);
        self.dialogs.version_picker_open = false;
        self.dialogs.version_choices_dirty = true;
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        self.note_content_changed(now);
        cx.notify();
    }

    /// Close the Create instance dialog — its X, Cancel, a press on the
    /// scrim, Escape: it shrinks back into the button it came out of, and
    /// stays mounted until the spring is home (`JavaDialogs::tick`).
    pub(super) fn close_create_dialog(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.dialogs.version_picker_open = false;
        // The Create dialog is going too: there is nothing left for the
        // editor to shrink into, so it leaves with it.
        self.dialogs.drop_icon_editor(now);
        self.dialogs.create_travel.hide(now);
        cx.notify();
    }

    pub(super) fn set_create_page(&mut self, page: CreatePage, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.dialogs.page = page;
        self.dialogs.page_t = M3Motion::spatial(0.0, now);
        self.dialogs.page_t.set_target(1.0, now);
        self.dialogs.version_picker_open = false;
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        self.note_content_changed(now);
        cx.notify();
    }

    pub(super) fn open_import_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_import_dialog_from(None, cx);
    }

    /// The Import dialog, growing out of `origin`.
    pub(super) fn open_import_dialog_from(
        &mut self,
        origin: Option<Control>,
        cx: &mut Context<Self>,
    ) {
        // Other launchers only have Java instances; Rust ones come as files.
        if self.engine == Engine::Rust {
            self.pick_modpack(cx);
            return;
        }
        let now = self.now_ms();
        self.dialogs.import_open = true;
        self.dialogs.import_travel.show(now, origin);
        self.dialogs.import_add_mode = false;
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        cx.notify();
    }

    /// Close the Import dialog: it shrinks back into the button it came out
    /// of, and stays mounted until the spring is home.
    fn close_import_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialogs.import_add_mode = false;
        self.dialogs.import_travel.hide(self.now_ms());
        cx.notify();
    }

    /// The import is done: the dialog leaves at once, its travel forgotten.
    fn drop_import_dialog(&mut self) {
        self.dialogs.import_travel.drop();
        self.dialogs.import_open = false;
    }

    /// Start the Microsoft device-code flow to add another account. Results
    /// land in the CODE/STATUS/SIGNED_IN protocol state (rendered by both
    /// the account dialog and the Settings ▸ Account section).
    pub(super) fn start_add_account(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.add_account_busy {
            return;
        }
        self.dialogs.add_account_gen = self.dialogs.add_account_gen.wrapping_add(1);
        let gen = self.dialogs.add_account_gen;
        self.dialogs.add_account_busy = true;
        self.dialogs.add_account_code = None;
        self.dialogs.add_account_status = Some("Requesting code...".into());
        self.dialogs.add_account_error = false;
        let (tx, rx) = mpsc::channel::<(u64, String)>();
        crate::launcher::auth::spawn_device_flow(gen, tx);
        cx.spawn(async move |this, cx| {
            loop {
                if this.upgrade().is_none() {
                    break;
                }
                let mut finished = false;
                loop {
                    match rx.try_recv() {
                        Ok((msg_gen, msg)) => {
                            let _ = this.update(cx, |this, cx| {
                                if this.dialogs.add_account_gen != msg_gen {
                                    return;
                                }
                                if let Some(code) = msg.strip_prefix("CODE:") {
                                    if let Some((user_code, _uri)) = code.split_once(':') {
                                        this.dialogs.add_account_code = Some(user_code.to_string());
                                        this.dialogs.add_account_status =
                                            Some("Enter the code at microsoft.com/link".into());
                                    }
                                } else if let Some(status) = msg.strip_prefix("STATUS:") {
                                    this.dialogs.add_account_status = Some(status.to_string());
                                    this.dialogs.add_account_error = true;
                                } else if let Some(name) = msg.strip_prefix("SIGNED_IN:") {
                                    this.dialogs.add_account_busy = false;
                                    this.dialogs.add_account_code = None;
                                    this.dialogs.add_account_status = None;
                                    this.dialogs.add_account_error = false;
                                    this.set_notice(format!("Signed in as {name}"), false, cx);
                                    // The flow only runs from the Add-account
                                    // dialog — close it so the user lands
                                    // back on Settings ▸ Account with the
                                    // result on its status line.
                                    if this.dialogs.add_account_open {
                                        this.dialogs.add_account_open = false;
                                        this.settings.status =
                                            Some((format!("Signed in as {name}."), false));
                                    }
                                }
                                cx.notify();
                            });
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            finished = true;
                            break;
                        }
                    }
                }
                if finished {
                    let _ = this.update(cx, |this, cx| {
                        this.dialogs.add_account_busy = false;
                        cx.notify();
                    });
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
        })
        .detach();
        cx.notify();
    }

    // ── Add-account dialog — one entry per login method ─────────────────────
    //
    // The Settings ▸ Account section lists accounts only; Microsoft, Ely.By
    // and offline sign-in are entries of the "Add account" menu and their
    // forms live in this dialog.

    /// Open the Add-account dialog on one of the login methods.
    pub(super) fn open_add_account_dialog(
        &mut self,
        method: AddAccountMethod,
        cx: &mut Context<Self>,
    ) {
        // The dialog grows out of the trigger of the menu whose item was
        // picked: the top bar's account menu, or Settings ▸ Account's.
        let status = crate::launcher::data::account_status();
        let username =
            crate::launcher::data::active_username().unwrap_or_else(|| "Not signed in".into());
        let origin = self.menu_control(|site| match site {
            "java-account" => Some(Face::Button {
                id: "java-account-face",
                variant: ButtonVariant::Tonal,
                size: ButtonSize::Small,
                icon: Some("account_circle"),
                trailing: true,
                label: username.clone(),
                chip: Some((status.dot_hex(), status.label().to_string())),
            }),
            "java-set-add-account" => Some(Face::Button {
                id: "java-set-add-account-face",
                variant: ButtonVariant::Tonal,
                size: ButtonSize::Small,
                icon: Some("person_add"),
                trailing: true,
                label: "Add account".into(),
                chip: None,
            }),
            _ => None,
        });
        self.dialogs.add_account_open = true;
        self.dialogs.add_account_method = method;
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        self.dialogs.add_account_travel.show(self.now_ms(), origin);
        cx.notify();
    }

    /// Close the Add-account dialog: it shrinks back into the menu's trigger.
    pub(super) fn close_add_account_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialogs.add_account_travel.hide(self.now_ms());
        cx.notify();
    }

    fn ensure_ely_user_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.ely_user_input.is_none() {
            let input =
                cx.new(|cx| InputState::new(window, cx));
            self.dialogs.ely_user_input = Some(input);
        }
        self.dialogs.ely_user_input.clone().unwrap()
    }

    fn ensure_ely_pass_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.ely_pass_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.dialogs.ely_pass_input = Some(input);
        }
        self.dialogs.ely_pass_input.clone().unwrap()
    }

    fn ensure_ely_otp_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.ely_otp_input.is_none() {
            let input =
                cx.new(|cx| InputState::new(window, cx));
            self.dialogs.ely_otp_input = Some(input);
        }
        self.dialogs.ely_otp_input.clone().unwrap()
    }

    #[cfg(feature = "offline-login")]
    fn ensure_offline_name_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.offline_name_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.dialogs.offline_name_input = Some(input);
        }
        self.dialogs.offline_name_input.clone().unwrap()
    }

    /// Sign in with Ely.By on the background executor (Yggdrasil
    /// username+password, optional OTP). On success the account is saved
    /// into the Users store, becomes the active profile and the dialog
    /// closes; errors land on the dialog's status line.
    ///
    /// Any player may sign in with Ely.By — no Microsoft account is needed
    /// first.
    pub(super) fn submit_elyby_login(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.ely_busy {
            return;
        }
        let username = self
            .dialogs
            .ely_user_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let password = self
            .dialogs
            .ely_pass_input
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        let otp = self
            .dialogs
            .ely_otp_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if username.is_empty() || password.is_empty() {
            self.dialogs.status =
                Some("Enter your Ely.By username and password first.".to_string());
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        self.dialogs.ely_busy = true;
        self.dialogs.status = Some("Signing in to Ely.by…".to_string());
        self.dialogs.status_error = false;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::elyby::authenticate_blocking(&username, &password, &otp)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.ely_busy = false;
                match result {
                    Ok(session) => {
                        let name = session.name.clone();
                        if let Err(e) = crate::launcher::data::save_elyby_session(
                            &session.name,
                            &session.access_token,
                            &session.client_token,
                            &session.uuid,
                        ) {
                            tracing::error!("Could not save the Ely.By session: {e}");
                            this.dialogs.status = Some(format!("Could not save the session: {e}"));
                            this.dialogs.status_error = true;
                        } else {
                            let _ = crate::launcher::data::switch_active_account(&name);
                            tracing::info!("Signed in to Ely.by as {name}");
                            this.dialogs.add_account_open = false;
                            this.settings.status =
                                Some((format!("Signed in to Ely.by as {name}."), false));
                            // Clear the form (passwords never persist).
                            this.dialogs.ely_user_input = None;
                            this.dialogs.ely_pass_input = None;
                            this.dialogs.ely_otp_input = None;
                        }
                    }
                    Err(e) => {
                        tracing::error!("Ely.By sign-in failed: {e}");
                        this.dialogs.status = Some(format!("Ely.By sign-in failed: {e}"));
                        this.dialogs.status_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Add an offline profile from the dialog (unlocked by any premium
    /// account, enforced by the offline body it is entered from).
    #[cfg(feature = "offline-login")]
    pub(super) fn submit_offline_profile(&mut self, cx: &mut Context<Self>) {
        let name = self
            .dialogs
            .offline_name_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            self.dialogs.status = Some("Enter a username for the offline profile.".to_string());
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        let session = crate::launcher::auth::AuthSession {
            mc_access_token: String::new(),
            ms_refresh_token: String::new(),
            username: name.clone(),
            uuid: uuid::Uuid::new_v4().to_string(),
            expires_at: 0,
        };
        if let Err(e) = crate::launcher::auth::save_session(&session) {
            self.dialogs.status = Some(format!("Could not save the session: {e}"));
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        if let Err(e) = crate::launcher::data::save_offline_session(&name, &session.uuid) {
            self.dialogs.status = Some(format!("Could not save the offline account: {e}"));
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        tracing::info!("Switched to offline session for {name}");
        self.dialogs.add_account_open = false;
        self.dialogs.offline_name_input = None;
        self.settings.status = Some((format!("Playing offline as {name}."), false));
        cx.notify();
    }

    /// What each sign-in method says about itself, under its name. One
    /// sentence each, with single spaces: the window wraps a line of text
    /// at its spaces, and a run of spaces inside it shows as a hole with
    /// the next word flung to the far end of the line.
    pub(super) const ADD_ACCOUNT_MICROSOFT_INTRO: &str = "Sign in with a device code: FolaMC shows a code, you open microsoft.com/link on any device and enter it — the account is added here.";
    pub(super) const ADD_ACCOUNT_ELYBY_INTRO: &str =
        "Ely.By is a free Minecraft account service — sign in with your Ely.By username and password.";
    pub(super) const ADD_ACCOUNT_OFFLINE_INTRO: &str =
        "Play without signing in each time. Multiplayer servers may not accept an offline profile.";
    /// Every sign-in method's introduction (the test below reads it).
    #[cfg(test)]
    pub(super) const ADD_ACCOUNT_INTROS: [&'static str; 3] =
        [Self::ADD_ACCOUNT_MICROSOFT_INTRO, Self::ADD_ACCOUNT_ELYBY_INTRO, Self::ADD_ACCOUNT_OFFLINE_INTRO];

    pub(super) fn render_add_account_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let method = self.dialogs.add_account_method;
        let body = match method {
            AddAccountMethod::Microsoft => self.render_add_account_microsoft(cx),
            AddAccountMethod::ElyBy => self.render_add_account_elyby(window, cx),
            #[cfg(feature = "offline-login")]
            AddAccountMethod::Offline => self.render_add_account_offline(window, cx),
        };
        // Method identity line — the chosen entry, always visible above
        // the form so the user knows which menu item they picked.
        let method_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(8.0))
            .child(role_icon(method.icon(), 18.0, ColorRole::PRIMARY))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(method.label().to_string()),
            );
        let body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(method_row)
            .child(body);

        let dialog = MaterialDialog::new("java-add-account-dialog")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline("Add an account")
            .close_button("Close")
            .content(dialog_content(body))
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_add_account_dialog(cx));
            });
        // The popup's rect is recorded whenever it is laid out; while the
        // spring runs, the window carries it out of the menu's trigger, and
        // at rest the plain layer draws it.
        let rest = Arc::clone(&self.dialogs.add_account_travel.rest);
        let dialog = tracked_surface(dialog, "java-add-account-surface", Arc::clone(&rest));
        let now = self.now_ms();
        let (dialog, enter, scrim) = self
            .dialogs
            .add_account_travel
            .surface(now, window, 480.0, &rest, dialog);
        self.dialog_layer_scrim(
            "java-add-account-dialog",
            dialog,
            |this, cx| this.close_add_account_dialog(cx),
            enter,
            scrim,
            cx,
        )
    }

    fn render_add_account_microsoft(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.dialogs.add_account_busy;
        let code = self.dialogs.add_account_code.clone();
        let status = self.dialogs.add_account_status.clone();

        let mut body = div().flex().flex_col().gap(rem(10.0)).child(
            m3_type(div(), TypeRole::BodyMedium)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(Self::ADD_ACCOUNT_MICROSOFT_INTRO),
        );
        if busy {
            if let Some(code) = code {
                body = body.child(
                    div()
                        .w_full()
                        .rounded(sx(16.0))
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .p(rem(12.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(sx(8.0))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                .child("Open microsoft.com/link and enter this code:"),
                        )
                        .child(
                            m3_type(div(), TypeRole::HeadlineSmall)
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                .child(code),
                        ),
                );
            }
            if let Some(status) = status {
                body = body.child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(status),
                );
            }
        } else {
            body = body.child(
                material_button("java-add-account-ms-start", ButtonVariant::Filled)
                    .icon(button_icon("login"))
                    .child("Start device sign-in")
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.start_add_account(cx);
                    })),
            );
        }
        body.into_any_element()
    }

    fn render_add_account_elyby(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let user = Self::ensure_ely_user_input(self, window, cx);
        let pass = Self::ensure_ely_pass_input(self, window, cx);
        let otp = Self::ensure_ely_otp_input(self, window, cx);
        // Mask the password field (idempotent, same call every render).
        if let Some(input) = self.dialogs.ely_pass_input.clone() {
            input.update(cx, |state, cx| state.set_masked(true, window, cx));
        }
        let busy = self.dialogs.ely_busy;
        let status = status_line(self.dialogs.status.clone(), self.dialogs.status_error);

        let mut body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(Self::ADD_ACCOUNT_ELYBY_INTRO),
            )
            .child(
                TextField::new("java-add-ely-user", &user)
                    .label("Username or email")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                TextField::new("java-add-ely-pass", &pass)
                    .label("Password")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                TextField::new("java-add-ely-otp", &otp)
                    .label("Two-factor code (optional)")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .when_some(status, |el, s| el.child(s));
        if busy {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(role_icon("sync", 16.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Signing in…"),
                    ),
            );
        } else {
            body = body.child(
                material_button("java-add-ely-submit", ButtonVariant::Filled)
                    .icon(button_icon("key"))
                    .child("Sign in with Ely.by")
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.submit_elyby_login(cx);
                    })),
            );
        }
        body.into_any_element()
    }

    #[cfg(feature = "offline-login")]
    fn render_add_account_offline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = status_line(self.dialogs.status.clone(), self.dialogs.status_error);

        let name = Self::ensure_offline_name_input(self, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(Self::ADD_ACCOUNT_OFFLINE_INTRO),
            )
            .child(
                TextField::new("java-add-offline-name", &name)
                    .label("Player name")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .when_some(status, |el, s| el.child(s))
            .child(
                material_button("java-add-offline-submit", ButtonVariant::Filled)
                    .icon(button_icon("cloud_off"))
                    .child("Create offline profile")
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.submit_offline_profile(cx);
                    })),
            )
            .into_any_element()
    }

    /// Make a saved account the active profile.
    pub(super) fn switch_account(&mut self, name: String, cx: &mut Context<Self>) {
        match crate::launcher::data::switch_active_account(&name) {
            Ok(()) => {
                self.set_notice(format!("Switched to {name}"), false, cx);
            }
            Err(e) => {
                tracing::error!("Could not switch account: {e}");
                self.set_notice(format!("Could not switch account: {e}"), true, cx);
            }
        }
        cx.notify();
    }

    /// Refresh the active Microsoft profile token ("Update profile"). The
    /// token is also refreshed when starting Minecraft, so this is a manual
    /// escape hatch for a "Need refresh" status.
    pub(super) fn update_profile(&mut self, cx: &mut Context<Self>) {
        let session = match crate::launcher::auth::load_session() {
            Ok(s) => s,
            Err(e) => {
                self.set_notice(format!("No session to refresh: {e}"), true, cx);
                cx.notify();
                return;
            }
        };
        if session.ms_refresh_token.is_empty() {
            self.set_notice("No Microsoft refresh token saved.", true, cx);
            cx.notify();
            return;
        }
        let refresh_token = session.ms_refresh_token.clone();
        self.set_notice("Refreshing profile…", false, cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { crate::launcher::auth::refresh_session_blocking(&refresh_token) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(new_session) => {
                        let name = new_session.username.clone();
                        if let Err(e) = crate::launcher::auth::save_session(&new_session) {
                            tracing::error!("Session save failed: {e}");
                            this.set_notice(format!("Could not save session: {e}"), true, cx);
                        } else {
                            let _ = crate::launcher::data::save_microsoft_session(
                                &new_session.username,
                                &new_session.mc_access_token,
                                &new_session.ms_refresh_token,
                                &new_session.uuid,
                            );
                            this.set_notice(format!("Profile refreshed as {name}"), false, cx);
                        }
                    }
                    Err(e) => {
                        tracing::error!("Profile refresh failed: {e}");
                        this.set_notice(format!("Could not refresh profile: {e}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Sign out: clears the active session and returns to the login screen.
    /// Saved accounts stay in the account manager.
    pub(super) fn logout(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = crate::launcher::data::clear_active_session() {
            tracing::error!("Could not clear session: {e}");
            self.set_notice(format!("Could not sign out: {e}"), true, cx);
            cx.notify();
            return;
        }
        tracing::info!("Signed out");
        self.parent.open_login(cx);
    }

    fn ensure_search_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.search_input.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
            });
            cx.observe(&input, |this, input, cx| {
                let value = input.read(cx).value().to_string();
                if this.dialogs.search_query != value {
                    this.dialogs.search_query = value;
                    // perf/1: a keystroke must not restart the entrance
                    // stagger; the catalog search itself is debounced.
                    this.dialogs.search_debounce_gen =
                        this.dialogs.search_debounce_gen.wrapping_add(1);
                    let gen = this.dialogs.search_debounce_gen;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.dialogs.search_debounce_gen == gen {
                                this.dialogs.search_results_dirty = true;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                }
            })
            .detach();
            self.dialogs.search_input = Some(input);
        }
        self.dialogs.search_input.clone().unwrap()
    }

    fn ensure_name_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.name_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.dialogs.name_input = Some(input);
        }
        self.dialogs.name_input.clone().unwrap()
    }

    fn ensure_version_search_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.version_search_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            cx.observe(&input, |this, input, cx| {
                let value = input.read(cx).value().to_string();
                if this.dialogs.version_search_query != value {
                    this.dialogs.version_search_query = value;
                    this.dialogs.version_choices_dirty = true;
                    cx.notify();
                }
            })
            .detach();
            self.dialogs.version_search_input = Some(input);
        }
        self.dialogs.version_search_input.clone().unwrap()
    }

    fn ensure_import_path_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.import_path_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.dialogs.import_path_input = Some(input);
        }
        self.dialogs.import_path_input.clone().unwrap()
    }

    pub(super) fn pick_modpack(&mut self, cx: &mut Context<Self>) {
        let prompt = match self.engine {
            Engine::Java => "Select a modpack (.mrpack, .zip, .fmcpack, .fmczip)",
            Engine::Rust => "Select a modpack (.hfmc, .hpack)",
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        view.open_modpack_file(path, cx);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn pick_icon_file(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select an image for the instance icon".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        if view.dialogs.icon_editor_open {
                            view.dialogs.editor_image = Some(path.clone());
                        }
                        view.dialogs.icon_image = Some(path.clone());
                        view.dialogs.status = Some(format!("Icon selected: {}", path.display()));
                        view.dialogs.status_error = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn pick_import_folder(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select launcher folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        view.dialogs.pending_import_path = Some(path);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// The Create dialog's big icon as it is painted there: the palette's
    /// swatch (or her own pick) under the symbol, or the picture she
    /// uploaded, at the Create dialog's size and corner. The dialog's click
    /// target and rect recorder wrap it; the Icon editor's window draws the
    /// same icon inside itself on the way back into it
    /// (`render_icon_editor_dialog`), so at the icon the window shows what
    /// the Create dialog shows, pixel for pixel.
    fn create_icon_preview(&self) -> AnyElement {
        render_icon_preview(
            self.dialogs.icon_bg_hex(),
            self.dialogs.icon_symbol_idx,
            self.dialogs.icon_image.as_ref(),
            CREATE_ICON_SIZE,
            CREATE_ICON_CORNER,
            36.0,
        )
    }

    /// Open the Icon editor: its window grows out of the Create dialog's big
    /// icon preview on the bouncy spring. It mounts from the first frame,
    /// revealed through that window (`render_icon_editor_dialog`).
    pub(super) fn open_icon_editor(&mut self, cx: &mut Context<Self>) {
        self.dialogs.editor_bg_idx = self.dialogs.icon_bg_idx;
        self.dialogs.editor_symbol_idx = self.dialogs.icon_symbol_idx;
        self.dialogs.editor_image = self.dialogs.icon_image.clone();
        self.dialogs.editor_custom_bg = self.dialogs.icon_custom_bg;
        let now = self.now_ms();
        self.dialogs.icon_editor_open = true;
        self.dialogs.icon_editor_closing = false;
        // From wherever the travel is: an editor asked for again while it
        // is still shrinking turns around mid-flight instead of starting
        // over at the icon.
        self.dialogs.icon_editor_t.set_target(1.0, now);
        self.dialogs.icon_editor_opened_ms = now;
        cx.notify();
    }

    /// Cancel, the close icon, Save and Escape: the editor's window shrinks
    /// back into the Create dialog's icon preview. The editor stays mounted
    /// until the spring has settled there (`JavaDialogs::tick` unmounts it).
    pub(super) fn close_icon_editor(&mut self, cx: &mut Context<Self>) {
        if !self.dialogs.icon_editor_open {
            return;
        }
        self.dialogs.icon_editor_open = false;
        self.dialogs.icon_editor_closing = true;
        self.dialogs.icon_editor_t.depart(0.0, self.now_ms());
        cx.notify();
    }

    pub(super) fn save_icon_editor(&mut self, cx: &mut Context<Self>) {
        self.dialogs.icon_bg_idx = self.dialogs.editor_bg_idx;
        self.dialogs.icon_symbol_idx = self.dialogs.editor_symbol_idx;
        self.dialogs.icon_image = self.dialogs.editor_image.clone();
        self.dialogs.icon_custom_bg = self.dialogs.editor_custom_bg;
        self.dialogs.status = Some("Icon updated".into());
        self.dialogs.status_error = false;
        self.close_icon_editor(cx);
    }

    pub(super) fn create_instance_from_modpack(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.dialogs.creating {
            return;
        }
        // All four formats ship through here (.mrpack / .zip / .fmcpack /
        // .fmczip). Inspect first: the manifest (mrpack-style) or the
        // bundled fola.instance.json tells the game version + loader, so
        // the created instance is right before anything installs.
        let file_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Modpack")
            .to_string();
        self.dialogs.creating = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let inspect_path = path.clone();
            let inspected = cx
                .background_executor()
                .spawn(async move {
                    crate::launcher::java::modpack::inspect_modpack_blocking(&inspect_path)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.creating = false;
                let info = match inspected {
                    Ok(info) => info,
                    Err(e) => {
                        this.set_notice(format!("Could not read the modpack: {e:#}"), true, cx);
                        cx.notify();
                        return;
                    }
                };
                // The manifest first (mrpack/fmcpack + bundled exports
                // that carried one), then the fola.instance.json marker,
                // then the file name fallbacks.
                let manifest = info.manifest.as_ref();
                let marker = info.instance_cfg.as_ref();
                let name = manifest
                    .filter(|m| !m.name.is_empty())
                    .map(|m| m.name.clone())
                    .or_else(|| marker.map(|c| c.name.clone()))
                    .unwrap_or_else(|| file_name);
                let game_version = manifest
                    .filter(|m| !m.game_version.is_empty())
                    .map(|m| m.game_version.clone())
                    .or_else(|| marker.map(|c| c.game_version.clone()))
                    .unwrap_or_else(|| FALLBACK_GAME_VERSIONS[0].into());
                let loader = manifest
                    .filter(|m| m.loader != "Vanilla" && !m.loader.is_empty())
                    .map(|m| m.loader.clone())
                    .or_else(|| {
                        marker
                            .map(|c| c.loader.clone())
                            .filter(|l| l != "Modpack" && !l.is_empty())
                    })
                    .unwrap_or_else(|| "Vanilla".into());
                let loader_version = manifest
                    .filter(|m| !m.loader_version.is_empty())
                    .map(|m| m.loader_version.clone())
                    .or_else(|| {
                        marker
                            .map(|c| c.loader_version.clone())
                            .filter(|v| v != "Stable" && !v.is_empty())
                    })
                    .unwrap_or_default();
                let seed = name
                    .bytes()
                    .fold(17u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
                let mut cfg = InstanceConfig::new_java(&name, &loader, game_version, "Stable", seed);
                if !loader_version.is_empty() {
                    cfg.loader_version = loader_version;
                }
                cfg.modpack_file = Some(path.to_string_lossy().to_string());
                // §3.1: the destination (an existing group, a new group, or No
                // group) is chosen before the instance is created.
                this.dialogs.group_select.pending =
                    Some(DestinationPending {
                    cfg,
                    modpack: Some(path),
                });
                this.open_destination_dialog(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_custom_instance(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.creating {
            return;
        }
        if self.engine == Engine::Rust {
            self.submit_rust_instance(cx);
            return;
        }
        let loader = self.dialogs.loader;
        let version = if self.dialogs.game_version.trim().is_empty() {
            self.catalog
                .versions
                .first()
                .map(|v| v.id.clone())
                .unwrap_or_else(|| FALLBACK_GAME_VERSIONS[0].to_string())
        } else {
            self.dialogs.game_version.clone()
        };
        let typed = self
            .dialogs
            .name_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let name = if typed.is_empty() {
            format!("{} {}", loader.label(), version)
        } else {
            typed
        };
        // Resolve the selected loader version ("" = latest listed build).
        let loader_builds = self
            .catalog
            .loader_versions
            .for_loader(loader.label(), &version);
        let loader_version = if !self.dialogs.loader_version.is_empty() {
            self.dialogs.loader_version.clone()
        } else {
            loader_builds
                .first()
                .cloned()
                .unwrap_or_else(|| "Latest".to_string())
        };
        let cfg = InstanceConfig::new_java(
            name.clone(),
            loader.label(),
            version.clone(),
            loader_version.clone(),
            self.dialogs.icon_seed,
        );
        self.choose_destination(cfg, cx);
    }

    /// Give the new instance the dialog's icon and ask for its group.
    pub(super) fn choose_destination(&mut self, mut cfg: InstanceConfig, cx: &mut Context<Self>) {
        cfg.icon_bg = Some(hex_text(self.dialogs.icon_bg_hex()));
        cfg.icon_symbol =
            Some(ICON_SYMBOLS[self.dialogs.icon_symbol_idx % ICON_SYMBOLS.len()].to_string());
        cfg.icon_image = self
            .dialogs
            .icon_image
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());
        // §3.1: before completing creation, ask where the instance should
        // live — an existing group, a new one, or No group. The dialog
        // takes over; the actual create + prepare run on confirm.
        self.dialogs.group_select.pending =
            Some(DestinationPending { cfg, modpack: None });
        self.open_destination_dialog(cx);
    }

    fn ensure_version_choices(&mut self) {
        if !self.dialogs.version_choices_dirty {
            return;
        }
        let filter = self.dialogs.version_search_query.trim().to_lowercase();
        if self.engine == Engine::Rust {
            let choices = self.dialogs.rust.choices(&filter);
            self.dialogs.version_choices_total = choices.len();
            self.dialogs.version_choices_cache = choices;
            self.dialogs.version_choices_dirty = false;
            return;
        }
        let is_vanilla = self.dialogs.loader == LoaderKind::Vanilla;
        let mut all = Vec::new();
        if !self.catalog.versions.is_empty() {
            for v in &self.catalog.versions {
                let include = if is_vanilla {
                    match v.kind.as_str() {
                        "release" => self.dialogs.version_show_release,
                        "snapshot" => self.dialogs.version_show_snapshot,
                        "old_beta" => self.dialogs.version_show_beta,
                        "old_alpha" => self.dialogs.version_show_alpha,
                        _ => false,
                    }
                } else {
                    v.kind == "release"
                };
                if !include {
                    continue;
                }
                if !filter.is_empty() && !v.id.to_lowercase().contains(&filter) {
                    continue;
                }
                let label = match v.kind.as_str() {
                    "release" => "Release".to_string(),
                    "snapshot" => "Snapshot".to_string(),
                    "old_beta" => "Old Beta".to_string(),
                    "old_alpha" => "Old Alpha".to_string(),
                    other => other.to_string(),
                };
                all.push((v.id.clone(), label));
            }
        } else {
            for v in FALLBACK_GAME_VERSIONS {
                if filter.is_empty() || v.to_lowercase().contains(&filter) {
                    all.push((v.to_string(), "Release".to_string()));
                }
            }
        }
        self.dialogs.version_choices_total = all.len();
        self.dialogs.version_choices_cache = all;
        self.dialogs.version_choices_dirty = false;
    }

    fn select_game_version(
        &mut self,
        version: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine == Engine::Rust {
            self.dialogs.rust.version = version;
        } else {
            self.dialogs.game_version = version;
        }
        self.dialogs.version_picker_open = false;
        // Per-game-version loader lists (Forge, NeoForge) change with the
        // game version; fall back to the latest build.
        self.dialogs.loader_version = String::new();
        self.dialogs.version_search_query.clear();
        self.dialogs.version_choices_dirty = true;
        if let Some(input) = self.dialogs.version_search_input.clone() {
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        }
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        cx.notify();
    }

    pub(super) fn toggle_version_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if self.dialogs.version_picker_open {
            self.dialogs.version_picker_open = false;
        } else {
            self.dialogs.version_picker_open = true;
            self.dialogs.version_search_query.clear();
            if let Some(input) = self.dialogs.version_search_input.clone() {
                input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
            }
            self.dialogs.version_panel_t = M3Motion::spatial(0.0, now);
            self.dialogs.version_panel_t.set_target(1.0, now);
            self.dialogs.version_choices_dirty = true;
        }
        cx.notify();
    }

    fn configure_from_catalog(
        &mut self,
        item: Rc<CatalogItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.loader = LoaderKind::from_catalog_loader(item.primary_loader());
        let available: Vec<String> = self.catalog.versions.iter().map(|v| v.id.clone()).collect();
        if let Some(found) = item
            .versions
            .iter()
            .rev()
            .find(|v| available.is_empty() || available.iter().any(|a| a == *v))
        {
            self.dialogs.game_version = found.clone();
        } else if let Some(last) = item.versions.last() {
            self.dialogs.game_version = last.clone();
        }
        self.dialogs.icon_symbol_idx = match item.kind {
            crate::launcher::java::catalog::CatalogKind::Modpack => 1,
            crate::launcher::java::catalog::CatalogKind::Mod => 2,
            // Shader packs + resource packs + data packs:
            // "auto_awesome" / "palette" / "storage".
            crate::launcher::java::catalog::CatalogKind::Shader => 10,
            // Resource packs + data packs: "palette" / "storage" (the two
            // slots appended at the end of the list).
            crate::launcher::java::catalog::CatalogKind::ResourcePack => 24,
            crate::launcher::java::catalog::CatalogKind::DataPack => 25,
        };
        if let Some(accent) = item.accent {
            // Pick the nearest palette swatch to the project's accent color.
            let target_r = (accent >> 16) & 0xFF;
            let target_g = (accent >> 8) & 0xFF;
            let target_b = accent & 0xFF;
            let mut best = 0usize;
            let mut best_dist = u32::MAX;
            for (i, hex) in ICON_BACKGROUNDS.iter().enumerate() {
                let r = (hex >> 16) & 0xFF;
                let g = (hex >> 8) & 0xFF;
                let b = hex & 0xFF;
                let dist = (r as i32 - target_r as i32).unsigned_abs()
                    + (g as i32 - target_g as i32).unsigned_abs()
                    + (b as i32 - target_b as i32).unsigned_abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = i;
                }
            }
            self.dialogs.icon_bg_idx = best;
            // Nearest swatch for the palette's selection; her icon keeps the
            // project's own colour when the palette has no such swatch.
            self.dialogs.icon_custom_bg = (accent != ICON_BACKGROUNDS[best]).then_some(accent);
        }
        self.dialogs.icon_image = None;
        if let Some(input) = self.dialogs.name_input.clone() {
            input.update(cx, |state, cx| {
                state.set_value(item.title.clone(), window, cx);
            });
        }
        self.dialogs.version_choices_dirty = true;
        self.set_create_page(CreatePage::Custom, cx);
        self.dialogs.status = Some(format!(
            "Loaded {} from {} — choose options and create.",
            item.title,
            item.source.label()
        ));
        self.dialogs.status_error = false;
        cx.notify();
    }

    fn add_import_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self
            .dialogs
            .import_path_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if typed.is_empty() {
            self.dialogs.status = Some("Enter or pick a launcher folder.".into());
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        let path = PathBuf::from(&typed);
        if !path.exists() {
            self.dialogs.status = Some(format!("Folder not found: {typed}"));
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        if !self.dialogs.import_paths.contains(&path) {
            self.dialogs.import_paths.push(path);
        }
        self.dialogs.import_add_mode = false;
        self.dialogs.status = None;
        self.dialogs.status_error = false;
        if let Some(input) = self.dialogs.import_path_input.clone() {
            input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        }
        cx.notify();
    }

    fn submit_import(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.importing {
            return;
        }
        if self.dialogs.import_paths.is_empty() {
            self.dialogs.status = Some("Add a launcher path first.".into());
            self.dialogs.status_error = true;
            cx.notify();
            return;
        }
        let paths = self.dialogs.import_paths.clone();
        // perf/4: the import scans directories on disk; run it on the
        // background executor and batch the status update at the end.
        self.dialogs.importing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { instances::import_launcher_paths(&paths) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.importing = false;
                match result {
                    Ok(imported) => {
                        tracing::info!("Imported {} instance(s)", imported.len());
                        this.refresh_instances();
                        this.dialogs.import_paths.clear();
                        this.set_notice(
                            format!("Imported {} instance(s).", imported.len()),
                            false,
                            cx,
                        );
                        this.drop_import_dialog();
                    }
                    Err(e) => {
                        tracing::error!("Import failed: {e}");
                        this.dialogs.status = Some(format!("Import failed: {e}"));
                        this.dialogs.status_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn tick_dialogs(&mut self, now_ms: f64) -> bool {
        self.dialogs.tick(now_ms)
    }

    /// The Create instance dialog's surface: the kit dialog on the page it
    /// is on, wrapped so that its rect is recorded (`tracked_surface`). Its
    /// layer draws it (`render_create_dialog`), and so does the destination
    /// picker's window on its way back into it
    /// (`render_modpack_groupselect`) — the same element, so the pixels do
    /// not change when the window hands the dialog back to its layer.
    pub(super) fn create_dialog_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let page = self.dialogs.page;
        let body = match page {
            CreatePage::Choose => self.render_choose_page(window, cx),
            CreatePage::Custom => self.render_custom_page(window, cx),
        };
        // The kit caps the dialog SURFACE to the window, but the content
        // never scrolled — on a short window the body ran past the cap and
        // the last option card ("Import instance") was clipped away. The
        // body now scrolls inside the capped surface, bounded to the
        // viewport height minus the headline/actions/margins.
        // `overflow_y_scroll` is a StatefulInteractiveElement method, so
        // the body carries an id — same as every scrolling console in
        // details.rs.
        let vh = f32::from(window.viewport_size().height);
        let scroll_cap = px((vh - 300.0).max(320.0));
        let body = div()
            .id("java-create-dialog-body")
            .w_full()
            .max_h(scroll_cap)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(body);

        let mut dialog = MaterialDialog::new("java-create-dialog")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Create instance")
            .close_button("Close")
            .content(dialog_content(body))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_create_dialog(cx));
                }
            });

        if page == CreatePage::Custom {
            dialog = dialog
                .action(
                    material_button("java-custom-back", ButtonVariant::Text)
                        .icon(button_icon("arrow_back"))
                        .child("Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_create_page(CreatePage::Choose, cx);
                        })),
                )
                .action(
                    material_button("java-custom-create", ButtonVariant::Filled)
                        .icon(button_icon("add"))
                        .child(if self.dialogs.creating {
                            "Creating…"
                        } else {
                            "Create instance"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_custom_instance(cx);
                        })),
                );
        }
        tracked_surface(
            dialog,
            "java-create-surface",
            Arc::clone(&self.dialogs.create_dialog_bounds),
        )
    }

    /// The Create instance dialog's layer.
    pub(super) fn render_create_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Mounted is not visible. While Choose a destination travels, the
        // two are one window changing shape (`render_modpack_groupselect`)
        // and the Create instance dialog is drawn only inside that window:
        // built twice in one frame — here and in the window — its fields and
        // buttons would carry the same ids. This layer keeps the scrim (the
        // picker's layer draws none of its own). At rest the dialog is this
        // layer's again: plainly with the picker closed, and under the open
        // picker at the travel's end opacity — nothing, since mounted is not
        // visible — so it never sticks out from behind the picker at full
        // strength, and never unmounts to replay its rise.
        let surface: AnyElement = if self.destination_travel().is_some() {
            div().into_any_element()
        } else {
            let surface = self.create_dialog_element(window, cx);
            match self.dialogs.group_select.travel_for(self.engine) {
                Some(u) => {
                    div().opacity((1.0 - u).clamp(0.0, 1.0)).child(surface).into_any_element()
                }
                None => surface,
            }
        };

        // While the spring runs the window carries the dialog out of the
        // button that opened it and back into it; at rest the plain layer
        // draws it, with no second entrance (the same id). With no origin —
        // the rail's button, the quick-create key — it is simply there.
        let (surface, enter, scrim) = if self.destination_travel().is_some() {
            // The destination picker's window carries this dialog meanwhile;
            // the layer draws the scrim alone, and it travels with the
            // picker (the picker's own layer says how much).
            (surface, true, Scrim::Travel { shade: 1.0, at: 1.0 })
        } else {
            let now = self.now_ms();
            let rest = Arc::clone(&self.dialogs.create_dialog_bounds);
            self.dialogs
                .create_travel
                .surface(now, window, 560.0, &rest, surface)
        };

        // FolaMC's dialog layer (`dialog_layer` in preparing.rs): centered,
        // its scrim the travel's.
        self.dialog_layer_scrim(
            "java-create-dialog",
            surface,
            |this, cx| this.close_create_dialog(cx),
            enter,
            scrim,
            cx,
        )
    }

    fn render_choose_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let search_input = self.ensure_search_input(window, cx);
        let page_t = self.dialogs.page_t.sample(self.now_ms());
        let page_p = page_t.clamp(0.0, 1.0);
        let view = cx.entity().downgrade();
        let query = self.dialogs.search_query.clone();

        let search_field = TextField::new("java-create-search", &search_input)
            .label("Search mods and modpacks")
            .w_full()
            .leading_icon(role_icon("search", 22.0, ColorRole::ON_SURFACE_VARIANT))
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);

        let mut container = div()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .px(rem(24.0))
            .pt(rem(8.0))
            .pb(rem(8.0))
            .mt(px(10.0 * (1.0 - page_p)))
            .opacity((0.3 + 0.7 * page_p).clamp(0.0, 1.0))
            // The search looks through the Java catalog.
            .when(self.engine == Engine::Java, |container| {
                container
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Already know what you want to play?"),
                    )
                    .child(search_field)
            });

        let trimmed = match self.engine {
            Engine::Java => query.trim().to_string(),
            Engine::Rust => String::new(),
        };
        if !trimmed.is_empty() {
            // perf/1: only re-filter when the debounced search actually marked
            // the results dirty — not on every keystroke render.
            if self.dialogs.search_results_dirty {
                // perf/2: search_all clones only the top 16 matches now and
                // reports the total separately.
                let (all, total_matches) = self.catalog.search_all(&trimmed);
                self.dialogs.search_results_total = total_matches;
                self.dialogs.search_results = all.into_iter().map(Rc::new).collect();
                self.dialogs.search_results_query = trimmed.clone();
                self.dialogs.search_results_dirty = false;
            }
            let results = self.dialogs.search_results.clone();
            let total_matches = self.dialogs.search_results_total;
            container = container.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Search results"),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("{} matches", total_matches)),
                    ),
            );

            if results.is_empty() {
                container = container.child(
                    MaterialCard::new("java-search-empty", CardVariant::Filled)
                        .rounded(sx(18.0))
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .p(rem(16.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(rem(10.0))
                                .child(role_icon(
                                    "search_off",
                                    22.0,
                                    ColorRole::ON_SURFACE_VARIANT,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(sx(2.0))
                                        .child(
                                            m3_type(div(), TypeRole::TitleSmall)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child("No matches in the fetched catalog"),
                                        )
                                        .child(
                                            m3_type(div(), TypeRole::BodySmall)
                                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                                .child("Try a mod, modpack, author, category or version name."),
                                        ),
                                ),
                        ),
                );
            } else {
                let now = self.now_ms();
                // The M3 lists-spec column: own-container rows + the 4px
                // sliver (the scroll cap stays). The smooth-scroll pane
                // (gliding wheel) replaces the old raw overflow scroll.
                let mut list = smooth_scroll_list("java-search-results")
                    .max_h(rem(320.0))
                    .flex()
                    .flex_col()
                    .gap(px(LIST_ROW_GAP))
                    .pb(rem(4.0));
                for (index, item) in results.into_iter().enumerate() {
                    let (raw_p, _eased_p) = self.content_anim_progress(now, index);
                    let item_for_click = Rc::clone(&item);
                    let view_item = view.clone();
                    let icon_el = if let Some(path) = item
                        .icon_url
                        .as_deref()
                        .and_then(|url| self.icon_path_for(url))
                    {
                        img(path)
                            .size(sx(42.0))
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(role_icon(
                                "deployed_code",
                                20.0,
                                ColorRole::ON_SURFACE_VARIANT,
                            ))
                            .into_any_element()
                    };
                    let row = MaterialCard::new(
                        format!(
                            "java-search-result-{}-{}-{}",
                            item.source.label(),
                            item.kind.storage_label(),
                            item.id
                        ),
                        CardVariant::Filled,
                    )
                    .rounded(radius(R_LIST))
                    .w_full()
                    .accessibility_label(item.title.clone())
                    .on_click(move |_, window, cx| {
                        let item = item_for_click.clone();
                        let _ = view_item.update(cx, |this, cx| {
                            this.configure_from_catalog(item, window, cx);
                        });
                    })
                    .child(
                        div()
                            .w_full()
                            // The lists spec's baseline leading padding.
                            .px(sp(SP_4))
                            .py(sx(8.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(sp(SP_4))
                            .child(
                                div()
                                    .size(sx(42.0))
                                    .rounded(sx(12.0))
                                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_el),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(sx(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(sx(6.0))
                                            .child(
                                                m3_type(div(), TypeRole::TitleSmall)
                                                    .text_color(color(ColorRole::ON_SURFACE))
                                                    .truncate()
                                                    .child(item.title.clone()),
                                            )
                                                .child(
                                                    div()
                                                        .px(sx(8.0))
                                                        .py(sx(3.0))
                                                        .rounded_full()
                                                    .bg(color(match item.source {
                                                        CatalogSource::Modrinth => {
                                                            ColorRole::SECONDARY_CONTAINER
                                                        }
                                                        CatalogSource::CurseForge => {
                                                            ColorRole::TERTIARY_CONTAINER
                                                        }
                                                        CatalogSource::Ftb => ColorRole::PRIMARY_CONTAINER,
                                                    }))
                                                    .child(
                                                        m3_type(div(), TypeRole::LabelSmall)
                                                            .text_color(color(match item.source {
                                                                CatalogSource::Modrinth => {
                                                                    ColorRole::ON_SECONDARY_CONTAINER
                                                                }
                                                                CatalogSource::CurseForge => {
                                                                    ColorRole::ON_TERTIARY_CONTAINER
                                                                }
                                                                CatalogSource::Ftb => ColorRole::ON_PRIMARY_CONTAINER,
                                                            }))
                                                            .child(item.source.label()),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        m3_type(div(), TypeRole::BodySmall)
                                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                            .truncate()
                                            .child(format!(
                                                "{} • {} • {} downloads",
                                                item.author,
                                                item.kind.label(),
                                                format_count(item.downloads)
                                            )),
                                    ),
                            )
                            .child(role_icon(
                                "arrow_forward",
                                18.0,
                                ColorRole::ON_SURFACE_VARIANT,
                            )),
                    );
                    list = list.child(div().opacity(raw_p.clamp(0.0, 1.0)).child(row));
                }
                container = container.child(list);
            }
            return container.into_any_element();
        }

        // Default chooser: divider + four option cards.
        let is_java = self.engine == Engine::Java;
        let custom_card = {
            let v = view.clone();
            stagger_in(
                "java-opt-custom-enter",
                0,
                option_card(
                    "java-opt-custom",
                    "tune",
                    "Custom setup",
                    match self.engine {
                        Engine::Java => "Start from scratch by picking an engine and game version.",
                        Engine::Rust => "Start from scratch by picking a Horizon version.",
                    },
                    v,
                    |this, _window, cx| this.set_create_page(CreatePage::Custom, cx),
                ),
            )
        };
        let modpack_card = {
            let v = view.clone();
            stagger_in(
                "java-opt-modpack-enter",
                45,
                option_card(
                    "java-opt-modpack",
                    "explore",
                    "Start from a mod or modpack",
                    "Choose a project and we'll use its latest version.",
                    v,
                    |this, _window, cx| {
                        this.dialogs.create_open = false;
                        this.set_selected_nav(2, cx);
                    },
                ),
            )
        };
        let upload_card = {
            let v = view.clone();
            stagger_in(
                "java-opt-upload-enter",
                90,
                option_card(
                    "java-opt-upload",
                    "upload_file",
                    "Upload a modpack",
                    match self.engine {
                        Engine::Java => "Install a modpack from an .mrpack file on your device.",
                        Engine::Rust => "Install a modpack from an .hfmc or .hpack file on your device.",
                    },
                    v,
                    |this, _window, cx| this.pick_modpack(cx),
                ),
            )
        };
        let import_card = {
            let v = view.clone();
            stagger_in(
                "java-opt-import-enter",
                135,
                option_card(
                    "java-opt-import",
                    "inventory_2",
                    "Import instance",
                    "Import an instance from Prism, CurseForge, or similar.",
                    v,
                    |this, _window, cx| {
                        this.dialogs.create_open = false;
                        this.open_import_dialog(cx);
                    },
                ),
            )
        };

        let row = |left: AnyElement, right: AnyElement| {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(rem(12.0))
                .child(div().flex_1().min_w_0().child(left))
                .child(div().flex_1().min_w_0().child(right))
        };

        container
            .when(is_java, |container| container.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .flex_1()
                            .child(MaterialDivider::new("java-create-or-l")),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("or"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(MaterialDivider::new("java-create-or-r")),
                    ),
            ))
            .child(
                m3_type(div(), TypeRole::TitleSmall)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Choose instance type"),
            )
            .child(row(custom_card, modpack_card))
            .child(match is_java {
                true => row(upload_card, import_card),
                // Other launchers have no Rust instances to import.
                false => row(upload_card, div().into_any_element()),
            })
            .into_any_element()
    }

    fn render_custom_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = self.now_ms();
        let page_t = self.dialogs.page_t.sample(now);
        let page_p = page_t.clamp(0.0, 1.0);

        let name_input = self.ensure_name_input(window, cx);
        let view = cx.entity().downgrade();
        let is_rust = self.engine == Engine::Rust;
        let loader = self.dialogs.loader;
        let version = if is_rust {
            self.rust_version_label()
        } else if self.dialogs.game_version.trim().is_empty() {
            self.catalog
                .versions
                .iter()
                .find(|v| v.kind == "release")
                .map(|v| v.id.clone())
                .unwrap_or_else(|| FALLBACK_GAME_VERSIONS[0].to_string())
        } else {
            self.dialogs.game_version.clone()
        };
        // The big icon opens the Icon editor, whose window grows out of it
        // and shrinks back into it: a click here is the Customize button,
        // and the canvas records the icon's rect for that travel.
        let preview = div()
            .id("java-custom-icon")
            .relative()
            .cursor_pointer()
            .debug_selector(|| "java-custom-icon".into())
            .on_click(cx.listener(|this, _, _, cx| this.open_icon_editor(cx)))
            .child(self.create_icon_preview())
            .child(bounds_recorder(Arc::clone(&self.dialogs.icon_preview_bounds)));

        let icon_buttons = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(rem(8.0))
            .child(
                material_button("java-custom-upload", ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("upload"))
                    .child("Upload")
                    .on_click(cx.listener(|this, _, _, cx| this.pick_icon_file(cx))),
            )
            .child(
                material_button("java-custom-random", ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("casino"))
                    .child("Randomize")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dialogs.randomize_main_icon();
                        this.dialogs.status = Some("Randomized icon".into());
                        this.dialogs.status_error = false;
                        cx.notify();
                    })),
            )
            .child(
                material_button("java-custom-palette", ButtonVariant::Outlined)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("palette"))
                    .child("Customize")
                    .on_click(cx.listener(|this, _, _, cx| this.open_icon_editor(cx))),
            );

        let loaders = [
            LoaderKind::Vanilla,
            LoaderKind::Fabric,
            LoaderKind::NeoForge,
            LoaderKind::Forge,
            LoaderKind::Quilt,
        ];
        let mut loader_row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for (i, kind) in loaders.into_iter().enumerate() {
            let selected = loader == kind;
            let view_chip = view.clone();
            loader_row = loader_row.child(
                FilterChip::new(format!("java-loader-{i}"), kind.label())
                    .selected(selected)
                    .on_toggle(move |_next, _window, cx| {
                        let _ = view_chip.update(cx, |this, cx| {
                            this.dialogs.loader = kind;
                            this.dialogs.version_choices_dirty = true;
                            cx.notify();
                        });
                    }),
            );
        }

        if is_rust {
            loader_row = self.render_rust_providers(cx);
        }

        // m3/5: proper outlined-select anatomy — value left-aligned taking the
        // full width, chevron trailing with a fixed gap.
        let version_button = material_button("java-version-button", ButtonVariant::Outlined)
            .w_full()
            .button_size(ButtonSize::Medium)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div().flex_1(), TypeRole::BodyLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(version.clone()),
                    )
                    .child(button_icon("expand_more")),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_version_picker(window, cx);
            }));

        let version_field = if is_rust {
            // Two fields, game version then engine version: the Minecraft
            // version first, then the Horizon build that plays it (see
            // `render_rust_version_control`). The control carries its own
            // field labels, as the engine fields below carry theirs.
            self.render_rust_version_control(cx)
        } else {
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(field_label("Game version"))
                .child(version_button)
        };

        // Version type flags (Vanilla only — modloaders stay on releases).
        let mut flags_row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        let flag_defs = [
            ("Release", self.dialogs.version_show_release, 0usize),
            ("Snapshots", self.dialogs.version_show_snapshot, 1usize),
            ("Beta", self.dialogs.version_show_beta, 2usize),
            ("Alpha", self.dialogs.version_show_alpha, 3usize),
        ];
        for (label, selected, flag_idx) in flag_defs {
            let view_chip = view.clone();
            flags_row = flags_row.child(
                FilterChip::new(format!("java-vflag-{flag_idx}"), label)
                    .selected(selected)
                    .on_toggle(move |_next, _window, cx| {
                        let _ = view_chip.update(cx, |this, cx| {
                            match flag_idx {
                                0 => {
                                    this.dialogs.version_show_release =
                                        !this.dialogs.version_show_release
                                }
                                1 => {
                                    this.dialogs.version_show_snapshot =
                                        !this.dialogs.version_show_snapshot
                                }
                                2 => {
                                    this.dialogs.version_show_beta = !this.dialogs.version_show_beta
                                }
                                _ => {
                                    this.dialogs.version_show_alpha =
                                        !this.dialogs.version_show_alpha
                                }
                            }
                            if !this.dialogs.version_show_release
                                && !this.dialogs.version_show_snapshot
                                && !this.dialogs.version_show_beta
                                && !this.dialogs.version_show_alpha
                            {
                                this.dialogs.version_show_release = true;
                            }
                            this.dialogs.version_choices_dirty = true;
                            cx.notify();
                        });
                    }),
            );
        }

        // Loader version: a real version list for Fabric / Forge / Quilt /
        // NeoForge, fetched from each loader's metadata API and filtered by
        // the selected game version. Vanilla keeps the version type flags.
        let loader_version_section = if is_rust {
            self.render_rust_note()
        } else if loader == LoaderKind::Vanilla {
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(field_label("Game version type"))
                .child(flags_row)
        } else {
            let loader_builds = self
                .catalog
                .loader_versions
                .for_loader(loader.label(), &version);
            let selected_build = if !self.dialogs.loader_version.is_empty()
                && loader_builds
                    .iter()
                    .any(|v| v == &self.dialogs.loader_version)
            {
                self.dialogs.loader_version.clone()
            } else {
                loader_builds.first().cloned().unwrap_or_default()
            };
            let builds_label = if selected_build.is_empty() {
                if loader_builds.is_empty() {
                    "Latest".to_string()
                } else {
                    "Latest".to_string()
                }
            } else {
                selected_build.clone()
            };
            let lv_trigger = material_button("java-loader-version", ButtonVariant::Outlined)
                .w_full()
                .button_size(ButtonSize::Medium)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(12.0))
                        .child(
                            m3_type(div().flex_1(), TypeRole::BodyLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(format!("{} {}", loader.label(), builds_label)),
                        )
                        .child(button_icon("expand_more")),
                );
            let lv_menu = MaterialMenu::new("java-loader-version-menu")
                .max_height(360.0)
                .items(loader_builds.iter().take(80).map(|build| {
                    let view_item = view.clone();
                    let picked = build.clone();
                    MaterialMenuItem::new(picked.clone())
                        .selected(picked == selected_build)
                        .leading(button_icon("extension"))
                        .on_click(move |_, _, cx| {
                            let _ = view_item.update(cx, |this, cx| {
                                this.dialogs.loader_version = picked.clone();
                                cx.notify();
                            });
                        })
                }));
            // Picture 3: the picker sits ABOVE its trigger, on the trigger's
            // end edge — the trigger is at the bottom of the dialog. It grows
            // out of the field (`suck_menu`).
            let lv_popup = self.suck_dropdown(
                "java-loader-version",
                suck_menu::SuckOrigin::field(),
                lv_trigger,
                lv_menu,
                cx,
            );
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(field_label("Engine version"))
                .child(lv_popup)
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(if loader_builds.is_empty() {
                            "No engine list cached yet — the default build is used.".to_string()
                        } else {
                            format!("{} builds for {}", loader_builds.len(), version)
                        }),
                )
        };

        let status = status_line(self.dialogs.status.clone(), self.dialogs.status_error);

        div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .px(rem(24.0))
            .pt(rem(8.0))
            .pb(rem(8.0))
            .mt(px(6.0 * (1.0 - page_p)))
            .opacity((0.3 + 0.7 * page_p).clamp(0.0, 1.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    // m3/5: centre the preview against the field column instead
                    // of top-aligning an 80px icon with short text.
                    .items_center()
                    .gap(rem(14.0))
                    .child(div().flex_shrink_0().child(preview))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(rem(8.0))
                            .child(
                                TextField::new("java-custom-name", &name_input)
                                    .label("Instance name")
                                    .w_full()
                                    .variant(TextFieldVariant::Outlined)
                                    .shape(TextFieldShape::Rounded),
                            )
                            .child(icon_buttons),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .child(field_label(if is_rust { "Provider" } else { "Engine" }))
                    .child(loader_row),
            )
            .child(version_field)
            .child(loader_version_section)
            // m3/5: fixed-height status slot so appearing status text does not
            // shift the fields above it.
            .child(
                div()
                    .min_h(rem(20.0))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .when_some(status, |el, s| el.child(s)),
            )
            .into_any_element()
    }

    /// The Icon editor: a window that grows out of the Create dialog's big
    /// icon preview and shrinks back into it on the bouncy spring. The
    /// editor — the kit dialog's surface, with no modal of its own — is
    /// mounted from the first frame of the opening until the shrink has
    /// settled. While the travel runs the window carries it
    /// (`container_transform`), laid out once at its own size, so when the
    /// spring settles the plain layer takes over with no jump and no second
    /// entrance (the same id). The window is the icon at the icon: its
    /// colour is the icon's there and the editor's surface at the editor,
    /// and on its way back it shows the icon itself — the same element the
    /// Create dialog paints — so the glyph is back inside the window well
    /// before it arrives, instead of a dark box closing on an empty circle.
    /// The layer's scrim deepens as the window grows and lifts as it
    /// shrinks: the Create dialog's own scrim is all that is left on the
    /// frame the editor leaves.
    ///
    /// It used to be a kit modal that slid up over the Create dialog and
    /// faded out in place: its window never moved.
    pub(super) fn render_icon_editor_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.dialogs.icon_editor_shown() {
            return div().into_any_element();
        }
        let view_dialog = cx.entity().downgrade();
        // The kit caps a modal dialog's surface to the window; this surface
        // is not a modal any more, so the body takes the Create dialog's
        // scroll cap (the headline and actions stay reachable on a short or
        // zoomed window).
        let vh = f32::from(window.viewport_size().height);
        let scroll_cap = px((vh - 300.0).max(320.0));
        let body = div()
            .id("java-icon-editor-body")
            .w_full()
            .max_h(scroll_cap)
            .overflow_y_scroll()
            .child(self.render_icon_editor_body(window, cx));
        let dialog = MaterialDialog::new("java-icon-editor-dialog")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Icon editor")
            .close_button("Close")
            .content(dialog_content(body))
            .action(
                material_button("java-editor-cancel", ButtonVariant::Text)
                    .icon(button_icon("close"))
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.close_icon_editor(cx))),
            )
            .action(
                material_button("java-editor-save", ButtonVariant::Filled)
                    .icon(button_icon("save"))
                    .child("Save icon")
                    .on_click(cx.listener(|this, _, _, cx| this.save_icon_editor(cx))),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view_dialog.update(cx, |this, cx| this.close_icon_editor(cx));
            });
        let editor = tracked_surface(
            dialog,
            "icon-editor-surface",
            Arc::clone(&self.dialogs.icon_editor_bounds),
        );
        // At rest the editor is the plain layer's. Otherwise the window
        // carries it between the icon's rect and its own, placed by the
        // spring's raw value: it grows a touch past the editor as it lands,
        // and a touch past the icon on the way back. The window returns to
        // the Create dialog's own icon — its colour at the icon (the
        // editor's surface at the editor), and the icon itself drawn at the
        // icon's place inside it, fading out as the window leaves and back
        // in as it returns. On the first opening the editor has never been
        // laid out: that frame lays it out where the plain layer puts it,
        // unseen, and records how big it is; the window runs from the next
        // frame. Its target is that size where the plain layer centres it,
        // never the rect the travel itself laid the editor at — which moved
        // every frame, so the window chased it, landed low and to the right
        // of the editor's place, and jumped to the centre when the plain
        // layer took over (the owner's "some popup moves for some reason").
        let u = self.dialogs.icon_editor_t.value;
        let (preview, size) = (
            self.dialogs.icon_preview_bounds.lock().ok().and_then(|b| *b),
            self.dialogs.icon_editor_bounds.lock().ok().and_then(|b| *b),
        );
        let resting = self.dialogs.icon_editor_open && self.dialogs.icon_editor_t.is_settled();
        let (surface, enter, scrim) = match (resting, preview, size) {
            (true, _, _) | (_, None, _) => (editor, true, Scrim::Shade(1.0)),
            // The frame before a travel: laid out where the plain layer
            // puts it, unseen, under no scrim yet.
            (false, Some(_), None) => (unseen(editor), false, Scrim::Travel { shade: 1.0, at: 0.0 }),
            (false, Some(preview), Some(recorded)) => {
                let rest = resting_rect(recorded.size, window.viewport_size());
                let icon = self.dialogs.icon_bg_hex() & 0xFF_FFFF;
                (
                    container_transform(
                        Travel::new(
                            preview,
                            rest,
                            f32::from(sx(CREATE_ICON_CORNER)),
                            DIALOG_CORNER,
                            editor,
                        )
                            .ink(hex_rgba(icon, 1.0), color(ColorRole::SURFACE_CONTAINER_HIGH))
                            .at(u)
                            .back(preview, self.create_icon_preview()),
                    ),
                    false,
                    Scrim::Travel { shade: 1.0, at: u },
                )
            }
        };
        self.dialog_layer_scrim(
            "java-icon-editor-dialog",
            surface,
            Self::close_icon_editor,
            enter,
            scrim,
            cx,
        )
    }

    /// The "Pick color" picker's state, made (and listened to) on first use.
    fn ensure_color_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ColorPickerState> {
        if let Some(picker) = self.dialogs.color_picker.clone() {
            return picker;
        }
        let picker = cx.new(|cx| ColorPickerState::new(window, cx));
        cx.subscribe(&picker, |this, _, event: &ColorPickerEvent, cx| {
            if let ColorPickerEvent::Change(Some(color)) = event {
                let hex = hex_of(*color);
                this.dialogs.set_editor_colour(hex);
                cx.notify();
            }
        })
        .detach();
        self.dialogs.color_picker = Some(picker.clone());
        picker
    }

    /// The editor's content: the preview growing in from the Create
    /// dialog's icon (the container transform), then the palette with the
    /// "Pick color" picker and the symbols, each arriving a beat later.
    fn render_icon_editor_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hex = self.dialogs.editor_bg_hex();
        let custom = self.dialogs.editor_custom_bg;
        let bg_idx = self.dialogs.editor_bg_idx;
        let symbol_idx = self.dialogs.editor_symbol_idx;
        let image = self.dialogs.editor_image.clone();
        let morph = editor_morph(self.now_ms() - self.dialogs.icon_editor_opened_ms);
        let scale = |full: f32, rest: f32| rest + (full - rest) * morph;
        let opacity = morph.clamp(0.0, 1.0);

        let preview = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(rem(10.0))
            .opacity(opacity)
            // The big preview grows from the Create dialog's icon (80 px)
            // to the editor's (132 px).
            .child(render_icon_preview(
                hex,
                symbol_idx,
                image.as_ref(),
                scale(132.0, 80.0),
                scale(38.0, 24.0),
                scale(62.0, 36.0),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(render_icon_preview(hex, symbol_idx, image.as_ref(), 34.0, 10.0, 17.0))
                    .child(render_icon_preview(hex, symbol_idx, image.as_ref(), 24.0, 8.0, 12.0))
                    .child(render_icon_preview(hex, symbol_idx, image.as_ref(), 18.0, 6.0, 9.0)),
            )
            .child(
                material_button("java-editor-random", ButtonVariant::Tonal)
                    .button_size(ButtonSize::Small)
                    .icon(button_icon("casino"))
                    .child("Randomize")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dialogs.randomize_editor_icon();
                        cx.notify();
                    })),
            );

        // Background palette swatches. A colour of her own leaves none of
        // them chosen.
        let mut bg_grid = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for (i, swatch_hex) in ICON_BACKGROUNDS.iter().enumerate() {
            let selected = custom.is_none() && i == bg_idx;
            let view_bg = cx.entity().downgrade();
            let mut swatch = div()
                .size_full()
                .rounded(sx(12.0))
                .bg(hex_rgba(*swatch_hex, 1.0))
                .flex()
                .items_center()
                .justify_center();
            if selected {
                swatch = swatch.child(
                    div()
                        .size(sx(22.0))
                        .rounded_full()
                        .bg(hex_rgba(0x211A2E, 0.72))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon("check", 15.0, ColorRole::ON_PRIMARY)),
                );
            }
            let card = MaterialCard::new(format!("java-editor-bg-{i}"), CardVariant::Filled)
                .rounded(sx(14.0))
                .w(sx(44.0))
                .h(sx(44.0))
                .selected(selected)
                .accessibility_label(format!("Background color {}", i + 1))
                .on_click(move |_, _, cx| {
                    let _ = view_bg.update(cx, |this, cx| {
                        // A palette swatch is always the palette's own colour.
                        this.dialogs.editor_custom_bg = None;
                        this.dialogs.editor_bg_idx = i;
                        cx.notify();
                    });
                })
                .child(div().size_full().p(sx(3.0)).child(swatch));
            bg_grid = bg_grid.child(stagger_in(
                ElementId::NamedInteger("java-editor-bg-enter".into(), i as u64),
                140 + 18 * i as u64,
                card,
            ));
        }

        // "Pick color": the kit's colour picker (its popover carries the
        // spectrum, a hex field and the sliders), with the palette as its
        // featured colours. It follows the editor's colour, and a change
        // from it becomes the editor's colour.
        let picker = self.ensure_color_picker(window, cx);
        if picker.read(cx).value().map(hex_of) != Some(hex) {
            picker.update(cx, |state, cx| state.set_value(hsla_of(hex), window, cx));
        }
        let featured: Vec<Hsla> = ICON_BACKGROUNDS.iter().map(|h| hsla_of(*h)).collect();
        let pick = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(10.0))
            .child(
                ColorPicker::new(&picker)
                    .label("Pick color")
                    .featured_colors(featured),
            )
            .when(custom.is_some(), |el| {
                el.child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("Your color {}", hex_text(hex))),
                )
            });
        let pick = stagger_in(
            ElementId::NamedInteger("java-editor-pick-enter".into(), 0),
            140 + 18 * ICON_BACKGROUNDS.len() as u64,
            pick,
        );

        // Symbol grid.
        let mut symbol_grid = div().flex().flex_row().flex_wrap().gap(rem(7.0));
        for (i, sym_name) in ICON_SYMBOLS.iter().enumerate() {
            let selected = i == symbol_idx && image.is_none();
            let view_sym = cx.entity().downgrade();
            let mut tile = div()
                .size_full()
                .rounded(sx(12.0))
                .bg(if selected {
                    color(ColorRole::SECONDARY_CONTAINER)
                } else {
                    color(ColorRole::SURFACE_CONTAINER_HIGH)
                })
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon(
                    sym_name,
                    22.0,
                    if selected {
                        ColorRole::ON_SECONDARY_CONTAINER
                    } else {
                        ColorRole::ON_SURFACE_VARIANT
                    },
                ));
            if selected {
                tile = tile.child(
                    div()
                        .absolute()
                        .top(sx(2.0))
                        .right(sx(2.0))
                        .size(sx(13.0))
                        .rounded_full()
                        .bg(color(ColorRole::PRIMARY))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon("check", 9.0, ColorRole::ON_PRIMARY)),
                );
            }
            let card = MaterialCard::new(format!("java-editor-symbol-{i}"), CardVariant::Filled)
                .rounded(sx(14.0))
                .w(sx(44.0))
                .h(sx(44.0))
                .accessibility_label(*sym_name)
                .on_click(move |_, _, cx| {
                    let _ = view_sym.update(cx, |this, cx| {
                        this.dialogs.editor_symbol_idx = i;
                        this.dialogs.editor_image = None;
                        cx.notify();
                    });
                })
                .child(div().size_full().p(sx(3.0)).child(tile));
            symbol_grid = symbol_grid.child(stagger_in(
                ElementId::NamedInteger("java-editor-symbol-enter".into(), i as u64),
                360 + 12 * i.min(20) as u64,
                card,
            ));
        }

        let body = div()
            .flex()
            .flex_row()
            .gap(rem(18.0))
            .px(rem(24.0))
            .pt(rem(8.0))
            .pb(rem(8.0))
            .child(
                div()
                    .w(sx(160.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(rem(10.0))
                    .child(preview),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(8.0))
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Background"),
                            )
                            .child(bg_grid)
                            .child(pick),
                    )
                    .child(MaterialDivider::new("java-editor-divider"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(8.0))
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Symbol"),
                            )
                            .child(symbol_grid),
                    ),
            );
        body.into_any_element()
    }

    pub(super) fn render_import_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let input = self.ensure_import_path_input(window, cx);
        if let Some(path) = self.dialogs.pending_import_path.take() {
            let value = path.to_string_lossy().to_string();
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
        let view = cx.entity().downgrade();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .px(rem(24.0))
            .pt(rem(8.0))
            .pb(rem(8.0))
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Launcher instances"),
            );

        if !self.dialogs.import_paths.is_empty() {
            // The M3 lists-spec column: own-container rows + the 4px sliver.
            let mut list = m3_list();
            for (i, path) in self.dialogs.import_paths.iter().enumerate() {
                let view_row = view.clone();
                list = list.child(
                    MaterialCard::new(format!("java-import-row-{i}"), CardVariant::Filled)
                        .rounded(radius(R_LIST))
                        .w_full()
                        .h(sx(H_LIST_1LINE))
                        .child(
                            div()
                                .w_full()
                                .h_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(sp(SP_4))
                                .px(sp(SP_4))
                                .child(role_icon("folder", 20.0, ColorRole::PRIMARY))
                                .child(
                                    div().flex_1().min_w_0().overflow_hidden().child(
                                        m3_type(div(), TypeRole::BodyMedium)
                                            .text_color(color(ColorRole::ON_SURFACE))
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(path.to_string_lossy().to_string()),
                                    ),
                                )
                                .child(
                                    IconButton::new(
                                        format!("java-import-remove-{i}"),
                                        button_icon("close"),
                                        "Remove launcher path",
                                    )
                                    .button_size(ButtonSize::ExtraSmall)
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = view_row.update(cx, |this, cx| {
                                                if i < this.dialogs.import_paths.len() {
                                                    this.dialogs.import_paths.remove(i);
                                                    cx.notify();
                                                }
                                            });
                                        },
                                    ),
                                ),
                        ),
                );
            }
            body = body.child(list);
        }

        if !self.dialogs.import_add_mode {
            body = body.child(
                material_button("java-import-add-path", ButtonVariant::Outlined)
                    .w_full()
                    .button_size(ButtonSize::Medium)
                    .icon(button_icon("add"))
                    .child("Add launcher path")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dialogs.import_add_mode = true;
                        cx.notify();
                    })),
            );
        } else {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        IconButton::new(
                            "java-import-pick-folder",
                            button_icon("folder_open"),
                            "Choose launcher folder",
                        )
                        .variant(IconButtonVariant::Tonal)
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_import_folder(cx))),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            TextField::new("java-import-path-input", &input)
                                .label("Launcher path")
                                .w_full()
                                .variant(TextFieldVariant::Outlined)
                                .shape(TextFieldShape::Rounded),
                        ),
                    )
                    .child(
                        material_button("java-import-add-confirm", ButtonVariant::Filled)
                            .button_size(ButtonSize::Medium)
                            .child("Add")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_import_path(window, cx);
                            })),
                    ),
            );
        }

        // m3/5: fixed-height status slot so the import status never shifts the
        // rows above it.
        body = body.child(
            div()
                .min_h(rem(20.0))
                .flex()
                .flex_col()
                .justify_center()
                .when_some(
                    status_line(self.dialogs.status.clone(), self.dialogs.status_error),
                    |el, s| el.child(s),
                ),
        );

        let view_dialog = view;
        let dialog = MaterialDialog::new("java-import-dialog")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Import instance")
            .close_button("Close")
            .content(dialog_content(body))
            .action(
                material_button("java-import-back", ButtonVariant::Text)
                    .icon(button_icon("arrow_back"))
                    .child("Back")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.dialogs.import_add_mode {
                            this.dialogs.import_add_mode = false;
                            cx.notify();
                        } else {
                            this.close_import_dialog(cx);
                        }
                    })),
            )
            .action(
                material_button("java-import-submit", ButtonVariant::Filled)
                    .icon(button_icon("download"))
                    .child(if self.dialogs.importing {
                        "Importing…"
                    } else {
                        "Import"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.submit_import(cx))),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view_dialog.update(cx, |this, cx| this.close_import_dialog(cx));
            });
        // The popup's rect is recorded whenever it is laid out; while the
        // spring runs the window carries it out of the button that opened
        // it, and at rest the plain layer draws it.
        let rest = Arc::clone(&self.dialogs.import_travel.rest);
        let dialog = tracked_surface(dialog, "java-import-surface", Arc::clone(&rest));
        let now = self.now_ms();
        let (dialog, enter, scrim) = self
            .dialogs
            .import_travel
            .surface(now, window, 560.0, &rest, dialog);
        self.dialog_layer_scrim(
            "java-import-dialog",
            dialog,
            |this, cx| this.close_import_dialog(cx),
            enter,
            scrim,
            cx,
        )
    }

    /// Fullscreen game-version picker: every version
    /// the manifest has is listed — no truncation, no "search to narrow"
    /// hint. Search stays as an optional filter.
    pub(super) fn render_version_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = self.now_ms();
        let panel_p = self.dialogs.version_panel_t.sample(now).clamp(0.0, 1.0);
        let search = self.ensure_version_search_input(window, cx);
        let is_rust = self.engine == Engine::Rust;
        let is_vanilla = !is_rust && self.dialogs.loader == LoaderKind::Vanilla;
        self.ensure_version_choices();
        let total = self.dialogs.version_choices_total;
        let loading_versions = match self.engine {
            Engine::Java => self.loading_minecraft,
            Engine::Rust => self.dialogs.rust.is_loading,
        };

        // Type filter chips (Vanilla only; modloaders are release-only).
        let mut flags_row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        if is_vanilla {
            let flag_defs = [
                ("Release", self.dialogs.version_show_release, 0usize),
                ("Snapshots", self.dialogs.version_show_snapshot, 1usize),
                ("Beta", self.dialogs.version_show_beta, 2usize),
                ("Alpha", self.dialogs.version_show_alpha, 3usize),
            ];
            for (label, selected, flag_idx) in flag_defs {
                let view_chip = cx.entity().downgrade();
                flags_row = flags_row.child(
                    FilterChip::new(format!("java-vpick-flag-{flag_idx}"), label)
                        .selected(selected)
                        .on_toggle(move |_next, _window, cx| {
                            let _ = view_chip.update(cx, |this, cx| {
                                match flag_idx {
                                    0 => {
                                        this.dialogs.version_show_release =
                                            !this.dialogs.version_show_release
                                    }
                                    1 => {
                                        this.dialogs.version_show_snapshot =
                                            !this.dialogs.version_show_snapshot
                                    }
                                    2 => {
                                        this.dialogs.version_show_beta =
                                            !this.dialogs.version_show_beta
                                    }
                                    _ => {
                                        this.dialogs.version_show_alpha =
                                            !this.dialogs.version_show_alpha
                                    }
                                }
                                if !this.dialogs.version_show_release
                                    && !this.dialogs.version_show_snapshot
                                    && !this.dialogs.version_show_beta
                                    && !this.dialogs.version_show_alpha
                                {
                                    this.dialogs.version_show_release = true;
                                }
                                this.dialogs.version_choices_dirty = true;
                                cx.notify();
                            });
                        }),
                );
            }
        }

        let search_field = TextField::new("java-vpick-search", &search)
            .label("Search versions")
            .w_full()
            .leading_icon(role_icon("search", 22.0, ColorRole::ON_SURFACE_VARIANT))
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);

        // Virtualized: only the visible version rows are laid out / painted.
        let choices_count = self.dialogs.version_choices_cache.len();
        let version_list = uniform_list(
            "java-vpick-list",
            choices_count,
            cx.processor(
                move |this: &mut JavaClientView,
                      range: Range<usize>,
                      _window: &mut Window,
                      cx: &mut Context<JavaClientView>| {
                    let view = cx.entity().downgrade();
                    let current = match this.engine {
                        Engine::Java => this.dialogs.game_version.clone(),
                        Engine::Rust => this.dialogs.rust.selected_version(),
                    };
                    range
                        .map(|idx| {
                            let (ver, kind_label) = this.dialogs.version_choices_cache[idx].clone();
                            let selected = ver == current;
                            let ver_label = ver.clone();
                            let view_row = view.clone();
                            MaterialCard::new(format!("java-vpick-row-{idx}"), CardVariant::Filled)
                                .rounded(radius(R_LIST))
                                .selected(selected)
                                .w_full()
                                .h(sx(H_LIST_1LINE))
                                .accessibility_label(ver.clone())
                                .on_click(move |_, window, cx| {
                                    let ver = ver.clone();
                                    let _ = view_row.update(cx, |this, cx| {
                                        this.select_game_version(ver, window, cx);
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
                                        .justify_between()
                                        .gap(sp(SP_4))
                                        .child(
                                            m3_type(div(), TypeRole::BodyLarge)
                                                .text_color(color(ColorRole::ON_SURFACE))
                                                .child(ver_label),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(sp(SP_4))
                                                .child(
                                                    m3_type(div(), TypeRole::LabelSmall)
                                                        .text_color(color(
                                                            ColorRole::ON_SURFACE_VARIANT,
                                                        ))
                                                        .child(kind_label),
                                                )
                                                .when(selected, |el| {
                                                    el.child(role_icon(
                                                        "check",
                                                        18.0,
                                                        ColorRole::PRIMARY,
                                                    ))
                                                }),
                                        ),
                                )
                                .into_any_element()
                        })
                        .map(|card| {
                            // uniform_list rows have no gap support: fixed
                            // height = 48dp row + the 4px spec sliver.
                            div().h(sx(H_LIST_1LINE + LIST_ROW_GAP)).child(card).into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .flex_1()
        .min_h_0()
        .pb(rem(16.0));

        // m3/5 + picture 2: while the manifest is still loading (or the
        // filters hide every row) the same flex slot shows a real loading /
        // empty state instead of a dead black area.
        let list_slot: AnyElement = if choices_count == 0 {
            let (icon_name, message) = if loading_versions {
                (
                    "progress_activity",
                    match self.engine {
                        Engine::Java => "Loading versions from Mojang…".to_string(),
                        Engine::Rust => "Loading the Horizon versions…".to_string(),
                    },
                )
            } else {
                (
                    "search_off",
                    "No versions match the current filters.".to_string(),
                )
            };
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(rem(10.0))
                        .child(role_icon(icon_name, 32.0, ColorRole::PRIMARY))
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(message),
                        ),
                )
                .into_any_element()
        } else {
            version_list.into_any_element()
        };

        div()
            .size_full()
            .absolute()
            .inset_0()
            .bg(color(ColorRole::SURFACE))
            .opacity((0.2 + 0.8 * panel_p).clamp(0.0, 1.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .h(sx(72.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .px(rem(24.0))
                    .child(
                        IconButton::new(
                            "java-vpick-back",
                            button_icon("arrow_back"),
                            "Back to create instance",
                        )
                        .button_size(ButtonSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dialogs.version_picker_open = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        m3_type(div(), TypeRole::TitleLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(if is_rust {
                                if self.dialogs.rust.minecraft.is_empty() {
                                    "Select Horizon version".to_string()
                                } else {
                                    format!(
                                        "Select Horizon version for Minecraft {}",
                                        self.dialogs.rust.minecraft
                                    )
                                }
                            } else {
                                "Select game version".to_string()
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .when(loading_versions, |el| {
                                el.child(role_icon("sync", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            })
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(format!("{total} versions")),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .px(rem(24.0))
                    .pb(rem(12.0))
                    .child(div().flex_1().min_w_0().child(search_field))
                    .when(is_vanilla, |el| el.child(flags_row)),
            )
            .child(
                // m3/5: the list needs the full flex chain — a plain block
                // wrapper (div defaults to block layout) collapses the
                // virtualized rows to zero height, which is why picture 2
                // counted "105 versions" but painted nothing.
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .px(rem(24.0))
                    .child(list_slot),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod icon_editor_tests {
    // No `use super::*` — see version.rs for why.
    use super::{
        editor_morph, hex_text, icon_background, palette_swatch_of, EDITOR_MORPH_MS,
        ICON_BACKGROUNDS,
    };

    /// A colour of her own wins over the palette; without one the palette's
    /// swatch is the icon's colour, and the index wraps.
    #[test]
    fn a_picked_colour_wins_over_the_palette() {
        assert_eq!(icon_background(None, 2), ICON_BACKGROUNDS[2]);
        assert_eq!(icon_background(Some(0x12_3456), 2), 0x12_3456);
        assert_eq!(
            icon_background(None, ICON_BACKGROUNDS.len()),
            ICON_BACKGROUNDS[0]
        );
    }

    /// Picking the exact colour of a palette swatch selects that swatch
    /// (so it shows as chosen); any other colour is her own.
    #[test]
    fn a_palette_colour_picked_again_selects_its_swatch() {
        assert_eq!(palette_swatch_of(ICON_BACKGROUNDS[5]), Some(5));
        assert_eq!(palette_swatch_of(0x12_3456), None);
        assert_eq!(
            palette_swatch_of(0x100_0000 | ICON_BACKGROUNDS[5]),
            Some(5),
            "stray high bits are not part of the colour"
        );
    }

    /// The instance file's form: `#` and six upper-case hex digits.
    #[test]
    fn hex_text_is_six_upper_case_digits() {
        assert_eq!(hex_text(0x4A_7CF3), "#4A7CF3");
        assert_eq!(hex_text(0x00_00FF), "#0000FF");
        assert_eq!(hex_text(0x00_0001), "#000001");
    }

    /// The preview starts at the Create dialog's icon, grows past the
    /// editor's size and settles back on it (the bouncy arrival).
    #[test]
    fn the_preview_grows_past_full_size_and_settles() {
        assert_eq!(editor_morph(0.0), 0.0);
        assert_eq!(editor_morph(EDITOR_MORPH_MS), 1.0);
        assert_eq!(editor_morph(10_000.0), 1.0, "long after opening it rests");
        assert_eq!(editor_morph(-50.0), 0.0, "before opening it has not begun");
        let peak = (1..20)
            .map(|k| editor_morph(EDITOR_MORPH_MS * k as f64 / 20.0))
            .fold(0.0_f32, |a, b| a.max(b));
        assert!(peak > 1.02, "the growth overshoots (peak {peak})");
        assert!(peak < 1.2, "but not by much (peak {peak})");
    }
}

#[cfg(test)]
mod add_account_intro_tests {
    use super::JavaClientView;

    /// A line of text is wrapped at its spaces: a run of spaces inside an
    /// introduction shows as a hole, with the next word flung to the end of
    /// the line. Each introduction is one sentence with single spaces.
    #[test]
    fn no_sign_in_introduction_carries_a_run_of_spaces() {
        for intro in JavaClientView::ADD_ACCOUNT_INTROS {
            assert!(!intro.contains("  "), "a run of spaces in {intro:?}");
            assert_eq!(intro.trim(), intro, "padded at an end: {intro:?}");
            assert!(intro.ends_with('.'), "{intro:?}");
        }
    }
}

#[cfg(test)]
mod resting_rect_tests {
    // No `use super::*` — see version.rs for why.
    use super::{dialog_rest_size, resting_rect};
    use gpui_kit::{point, px, size, Bounds};

    /// A window takes the dialog's recorded size — its width too, never
    /// the caller's nominal one — whatever place it was recorded at, and
    /// `resting_rect` centres it.
    #[test]
    fn a_dialog_window_takes_the_recorded_width_not_the_nominal_one() {
        let viewport = size(px(1000.0), px(800.0));
        let recorded = Bounds::new(point(px(-999.0), px(77.0)), size(px(300.0), px(200.0)));
        let rest = resting_rect(dialog_rest_size(px(560.0), viewport, Some(recorded)), viewport);
        assert_eq!((rest.origin.x, rest.origin.y), (px(350.0), px(300.0)));
        assert_eq!((rest.size.width, rest.size.height), (px(300.0), px(200.0)));
    }

    /// Before the dialog was ever laid out the rect is the nominal width,
    /// leaving the window 100 px above and below (and no less than nothing).
    #[test]
    fn an_unlaid_dialog_falls_back_to_its_nominal_width() {
        let viewport = size(px(1000.0), px(800.0));
        let nominal = dialog_rest_size(px(560.0), viewport, None);
        assert_eq!((nominal.width, nominal.height), (px(560.0), px(600.0)));
        let tiny = dialog_rest_size(px(560.0), size(px(1000.0), px(120.0)), None);
        assert_eq!(tiny.height, px(0.0));
    }

    /// A recorded width wider than the viewport is kept, centred past both
    /// edges: the plain layer clamps nothing (a kit dialog it centres is
    /// never narrowed by the window), so the window's rect does not either.
    #[test]
    fn a_recorded_width_wider_than_the_viewport_is_kept() {
        let viewport = size(px(1000.0), px(800.0));
        let recorded = Bounds::new(point(px(0.0), px(0.0)), size(px(1200.0), px(200.0)));
        let rest = resting_rect(dialog_rest_size(px(560.0), viewport, Some(recorded)), viewport);
        assert_eq!(rest.size.width, px(1200.0));
        assert_eq!(rest.origin.x, px(-100.0));
    }

    /// A centred surface rests at the viewport's middle less half its size:
    /// the rect a window travels to, from the size the canvas recorded and
    /// the plain layer's own rule — never from where a travel laid it.
    #[test]
    fn a_centred_surface_rests_in_the_middle() {
        let rest = resting_rect(size(px(400.0), px(300.0)), size(px(1100.0), px(720.0)));
        assert_eq!((rest.origin.x, rest.origin.y), (px(350.0), px(210.0)));
        assert_eq!((rest.size.width, rest.size.height), (px(400.0), px(300.0)));
        // Taller than the viewport: centred all the same, above the top.
        let tall = resting_rect(size(px(400.0), px(900.0)), size(px(1100.0), px(720.0)));
        assert_eq!(tall.origin.y, px(-90.0));
    }
}

#[cfg(test)]
mod control_travel_tests {
    // No `use super::*` — see version.rs for why.
    use super::{DIALOG_CORNER, Control, dialog_surface};
    use gpui_kit::{Bounds, IntoElement, Rgba, div, point, px, size};

    /// The window a control's dialog travels in is the control's colour at
    /// the control and the kit dialog's surface at the dialog, in the shadow
    /// the kit dialog rests in — whatever control opened it.
    #[test]
    fn the_window_takes_the_dialogs_surface_at_the_dialog() {
        let tonal = Rgba { r: 0.8, g: 0.6, b: 0.2, a: 1.0 };
        let control = Control::new(
            Bounds { origin: point(px(10.0), px(20.0)), size: size(px(120.0), px(40.0)) },
            16.0,
            tonal,
            None,
        );
        let to = Bounds { origin: point(px(300.0), px(200.0)), size: size(px(560.0), px(400.0)) };
        // The kit's rem is 14 px: at that size the control's corner is its own in pixels.
        let travel = control.travel_to(to, px(14.0), div().into_any_element());
        let (ink_to, elevation) = dialog_surface();
        assert_eq!(travel.ink_from, tonal, "the control's colour at the control");
        assert_eq!(travel.ink_to, ink_to, "the kit dialog's surface at the dialog");
        assert_eq!(travel.elevation.len(), elevation.len(), "and the shadow it rests in");
        assert!(!travel.elevation.is_empty());
        assert_eq!((travel.radius_from, travel.radius_to), (16.0, DIALOG_CORNER));
        assert!(travel.back.is_none(), "a control with no face shows none on the way back");
    }
}
