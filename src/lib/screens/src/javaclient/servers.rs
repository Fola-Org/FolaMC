//! The Server tab — the hosting panel's landing page plus the
//! create-server wizard (pages in `servers_wizard.rs` follow in their own
//! parts) and the hosting menu.
//!
//! The tab has the same page anatomy as Home/Instances: a headline row
//! (title + support line) over the content. Empty: a centered "Create
//! server" hero card. With hosts: server cards with an Instances-style
//! stagger entrance. The wizard is a `MaterialDialog` with the same shell
//! as Create instance.

use crate::scale::sx;
use gpui_kit::component::input::{InputEvent, InputState};

use super::*;
use super::dialogs::{Control, Face};

/// The create-server wizard's live state.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct ServerWizard {
    /// 0 = Software Select · 1 = Setup.
    pub page: u8,
    /// The picked software family.
    pub category: launcher_core::server::SoftwareCategory,
    /// The picked software.
    pub software: launcher_core::server::ServerSoftware,
    /// The picked Minecraft version ("" = none picked yet).
    pub mc_version: String,
    /// The modloader build version (Modded/Hybrid only).
    pub loader_version: Option<String>,
    /// The typed server name.
    pub name: String,
    /// The typed message of the day.
    pub motd: String,
    /// New world vs an existing folder copied in.
    pub world_existing: bool,
    /// The existing world's folder path.
    pub world_source: String,
    /// The typed seed.
    pub seed: String,
    pub game_mode: launcher_core::server::GameMode,
    pub difficulty: launcher_core::server::Difficulty,
    pub join: launcher_core::server::JoinPolicy,
    pub offline_accounts: bool,
    pub eula: bool,
    /// Software whose version list could not be loaded, with the reason.
    pub failed: Vec<(launcher_core::server::ServerSoftware, String)>,
    /// The loaded version indexes, per software (they arrive after opening).
    pub indexes: Vec<(launcher_core::server::ServerSoftware, launcher_core::server::catalog::SoftwareIndex)>,
}

impl Default for ServerWizard {
    fn default() -> Self {
        Self {
            page: 0,
            category: launcher_core::server::SoftwareCategory::Official,
            software: launcher_core::server::ServerSoftware::Vanilla,
            mc_version: String::new(),
            loader_version: None,
            name: String::new(),
            motd: "A FolaMC server".to_string(),
            world_existing: false,
            world_source: String::new(),
            seed: String::new(),
            game_mode: launcher_core::server::GameMode::Survival,
            difficulty: launcher_core::server::Difficulty::Easy,
            join: launcher_core::server::JoinPolicy::Friends,
            offline_accounts: false,
            eula: false,
            failed: Vec::new(),
            indexes: Vec::new(),
        }
    }
}

impl ServerWizard {
    /// The exact build the current picks resolve to, if the index has it.
    pub fn build(&self) -> Option<&launcher_core::server::catalog::SoftwareBuild> {
        if self.mc_version.is_empty()
            || (self.software.takes_loader() && self.loader_version.is_none())
        {
            return None;
        }
        self.index()?
            .find(&self.mc_version, self.loader_version.as_deref())
    }

    fn index(&self) -> Option<&launcher_core::server::catalog::SoftwareIndex> {
        self.indexes
            .iter()
            .find(|(software, _)| *software == self.software)
            .map(|(_, index)| index)
    }

    /// Pick a software on its newest version, dropping the answers it
    /// cannot honour.
    pub fn pick_software(&mut self, software: launcher_core::server::ServerSoftware) {
        self.software = software;
        self.category = software.category();
        self.world_existing &= software.supports_existing_world();
        if !software.supports_whitelist() {
            self.join = launcher_core::server::JoinPolicy::Everyone;
        }
        let newest = self
            .index()
            .and_then(|index| index.mc_versions().into_iter().next())
            .unwrap_or_default();
        self.pick_mc_version(newest);
    }

    /// Switch to a category's first available software. The version answers
    /// reset cleanly and fill as soon as that software's index is loaded.
    pub fn pick_category(&mut self, category: launcher_core::server::SoftwareCategory) {
        if let Some(software) = launcher_core::server::ServerSoftware::ALL
            .into_iter()
            .find(|s| s.category() == category && s.unavailable_reason().is_none())
        {
            self.pick_software(software);
        }
    }

    /// Pick a Minecraft version with its newest modloader.
    pub fn pick_mc_version(&mut self, mc_version: String) {
        self.loader_version = self
            .index()
            .filter(|_| !mc_version.is_empty() && self.software.takes_loader())
            .and_then(|index| {
                index
                    .loader_versions_for_picker(&mc_version)
                    .into_iter()
                    .next()
            });
        self.mc_version = mc_version;
        if self.difficulty == launcher_core::server::Difficulty::Hardcore
            && !self.software.supports_hardcore(&self.mc_version)
        {
            self.difficulty = launcher_core::server::Difficulty::Hard;
        }
    }

    /// A version list arrived (or did not).
    pub fn index_loaded(
        &mut self,
        software: launcher_core::server::ServerSoftware,
        result: Result<launcher_core::server::catalog::SoftwareIndex, String>,
    ) {
        match result {
            Ok(index) => self.indexes.push((software, index)),
            Err(reason) => self.failed.push((software, reason)),
        }
        if self.software == software && self.mc_version.is_empty() {
            self.pick_software(software);
        }
    }

    /// The host these answers describe; the engine is filled in once it
    /// is in the shared store.
    fn host(&self, name: String) -> launcher_core::server::ServerHost {
        launcher_core::server::ServerHost {
            name,
            software: self.software,
            mc_version: self.mc_version.clone(),
            loader_version: self.loader_version.clone(),
            motd: self.motd.clone(),
            world: if self.world_existing {
                launcher_core::server::WorldChoice::Existing {
                    source: self.world_source.trim().to_string(),
                }
            } else {
                launcher_core::server::WorldChoice::New
            },
            seed: self.seed.clone(),
            game_mode: self.game_mode,
            difficulty: self.difficulty,
            join: self.join,
            offline_accounts: self.offline_accounts,
            eula_accepted: self.eula,
            created_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            engine_version: String::new(),
            engine_file: String::new(),
        }
    }
}

/// How near its end the console still counts as scrolled to the bottom.
pub(super) const CONSOLE_FOLLOW_SLACK: Pixels = px(24.0);
/// How many lines the console lays out: the newest ones.
const CONSOLE_SHOWN_LINES: usize = 200;
/// The console's monospace face, the build log's.
fn console_face() -> &'static str {
    if cfg!(windows) {
        "Consolas"
    } else {
        "monospace"
    }
}
const MINECRAFT_EULA_URL: &str = "https://aka.ms/MinecraftEULA";

/// The creation worker's messages to the UI.
enum CreateMsg {
    Progress(u64, u64),
    /// The engine is in the store; the host folder is being set up.
    Installing,
    Done(Result<(), String>),
}

/// A host creation in flight — the progress sheet.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Creating {
    /// The human line ("Downloading Paper 1.21.4…").
    pub line: String,
    /// (downloaded, total) — total 0 while unknown.
    pub downloaded: u64,
    pub total: u64,
}

/// The wizard's text inputs, kept alive across re-renders.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct ServerInputs {
    pub name: Option<Entity<InputState>>,
    pub motd: Option<Entity<InputState>>,
    pub seed: Option<Entity<InputState>>,
    pub world_source: Option<Entity<InputState>>,
    /// The hosting Settings tab's MOTD editor.
    pub settings_motd: Option<Entity<InputState>>,
    /// The hosting Console tab's command line.
    pub command: Option<Entity<InputState>>,
}

/// The Create server wizard's site on the travel registry.
const SERVER_WIZARD: &str = "java-server-wizard";
/// The tab header's Create server button, a tonal one: the wizard grows out
/// of it, and back into it when closed.
const SERVER_CREATE: &str = "java-servers-create";
/// The empty tab's Create server button, a filled one: the other place the
/// wizard grows out of. Both record their rect under a key of their own, so
/// the wizard always grows out of the one that was pressed.
const SERVER_CREATE_EMPTY: &str = "java-servers-empty-create";

impl JavaClientView {
    /// Reload the Server tab's host list from disk.
    pub(super) fn reload_server_hosts(&mut self, cx: &mut Context<Self>) {
        self.server_hosts = launcher_core::server::host::list().unwrap_or_default();
        cx.notify();
    }

    /// Open the create-server wizard on the Software Select page, out of the
    /// tab header's Create server button.
    pub(super) fn open_server_wizard(&mut self, cx: &mut Context<Self>) {
        self.open_server_wizard_out_of(SERVER_CREATE, cx);
    }

    /// [`Self::open_server_wizard`] out of the Create server button that was
    /// pressed (`trigger`: its key on the travel registry). A button that
    /// never painted leaves the wizard no origin: it fades in instead.
    pub(super) fn open_server_wizard_out_of(
        &mut self,
        trigger: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.server_wizard = Some(ServerWizard::default());
        self.server_wizard_run += 1;
        let run = self.server_wizard_run;
        let channel = self.update_channel();
        // The wizard grows out of the button that was pressed: its rect,
        // corner and colour are where the window starts, and its own face
        // is what the window shows on the way back (under an id of its own).
        let filled = trigger == SERVER_CREATE_EMPTY;
        let origin = self
            .dialogs
            .travel_origins
            .get(trigger)
            .and_then(|slot| slot.lock().ok())
            .and_then(|rect| *rect)
            .map(|bounds| Control::new(
                bounds,
                20.0,
                color(if filled {
                    ColorRole::PRIMARY
                } else {
                    ColorRole::SECONDARY_CONTAINER
                }),
                Some(Face::Button {
                    id: if filled {
                        "java-servers-empty-create-face"
                    } else {
                        "java-servers-create-face"
                    },
                    variant: if filled {
                        ButtonVariant::Filled
                    } else {
                        ButtonVariant::Tonal
                    },
                    size: ButtonSize::Small,
                    icon: Some("add"),
                    trailing: false,
                    label: "Create server".into(),
                    chip: None,
                }),
            ));
        let now = self.now_ms();
        self.dialogs
            .travels
            .entry(SERVER_WIZARD)
            .or_default()
            .show(now, origin);
        // Every version list loads in the background; the pickers fill as
        // the answers arrive.
        for software in launcher_core::server::ServerSoftware::ALL
            .into_iter()
            .filter(|software| software.unavailable_reason().is_none())
        {
            let loading = cx.background_executor().spawn(async move {
                launcher_core::server::catalog::load_index(software, channel)
                    .map_err(|err| format!("{err:#}"))
            });
            cx.spawn(async move |this, cx| {
                let result = loading.await;
                let _ = this.update(cx, |this, cx| {
                    if this.server_wizard_run != run {
                        return;
                    }
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.index_loaded(software, result);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Close the wizard — Cancel, Escape, the close icon or the scrim: it
    /// shrinks back into the Create server button it came out of. Its
    /// answers stay mounted until the window has arrived (the tab forgets
    /// them then, `render_servers_tab`); the version pickers leave at once.
    pub(super) fn close_server_wizard(&mut self, cx: &mut Context<Self>) {
        // Already on its way back: a press on the scrim changes nothing.
        if self
            .dialogs
            .travels
            .get(SERVER_WIZARD)
            .is_some_and(|travel| travel.motion.closing)
        {
            return;
        }
        self.close_server_version_pickers();
        self.travel_close(SERVER_WIZARD, cx);
    }

    /// The wizard leaves the tree at once — a server is being created: its
    /// answers, its inputs and its pickers go with it.
    fn forget_server_wizard(&mut self) {
        self.server_wizard = None;
        // The inputs re-seed from the next wizard's defaults — a stale
        // field must never leak into a fresh wizard.
        self.server_inputs = Default::default();
        self.close_server_version_pickers();
    }

    fn close_server_version_pickers(&mut self) {
        if matches!(
            self.open_menu,
            Some("java-server-mc-version-popup" | "java-server-loader-version-popup")
        ) {
            self.open_menu = None;
        }
    }

    /// The Server tab.
    pub(super) fn render_servers_tab(&mut self, now_ms: f64, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        let hosts = self.server_hosts.clone();
        let store_mib = launcher_core::server::store::store_size() / (1024 * 1024);

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .opacity((0.3 + 0.7 * p).clamp(0.0, 1.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(4.0))
                    .child(
                        m3_type(div(), TypeRole::HeadlineMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Servers"),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "{} hosted · shared store {} MiB",
                                hosts.len(),
                                store_mib
                            )),
                    ),
            )
            .child(self.travel_trigger(
                SERVER_CREATE,
                material_button("java-servers-create", ButtonVariant::Tonal)
                    .icon(button_icon("add"))
                    .child("Create server")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_server_wizard(cx);
                    })),
            ));

        let body: AnyElement = if hosts.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("java-servers-empty")
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(rem(12.0))
                        .px(sx(56.0))
                        .py(sx(48.0))
                        .rounded(sx(32.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                        .with_animation(
                            "java-servers-empty-enter",
                            gpui_kit::Animation::new(std::time::Duration::from_millis(
                                folamc_ui_kit::xml::motion::EXPRESSIVE_DEFAULT_SPATIAL.duration_ms,
                            ))
                            .with_easing(folamc_ui_kit::xml::motion::easing(
                                folamc_ui_kit::xml::motion::EXPRESSIVE_DEFAULT_SPATIAL,
                            )),
                            |el, delta| {
                                let d = delta.clamp(0.0, 1.0);
                                el.opacity(d).mt(px(24.0 * (1.0 - d)))
                            },
                        )
                        .child(role_icon("dns", 56.0, ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            m3_type(div(), TypeRole::TitleLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child("Host your own world"),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .text_align(gpui_kit::TextAlign::Center)
                                .max_w(sx(420.0))
                                .child(
                                    "Pick the software, name the server, and FolaMC writes the \
                                     host folder — the engine jar is downloaded once and shared.",
                                ),
                        )
                        .child(self.travel_trigger(
                            SERVER_CREATE_EMPTY,
                            material_button("java-servers-empty-create", ButtonVariant::Filled)
                                .icon(button_icon("add"))
                                .child("Create server")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_server_wizard_out_of(SERVER_CREATE_EMPTY, cx);
                                })),
                        )),
                )
                .into_any_element()
        } else {
            let mut grid = div().flex().flex_row().flex_wrap().gap(rem(12.0));
            for (idx, host) in hosts.iter().enumerate() {
                let stagger = self.content_anim_progress(now_ms, idx + 1).1.clamp(0.0, 1.0);
                grid = grid.child(self.render_server_card(host, stagger, cx));
            }
            div()
                .id("java-servers-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(grid)
                .into_any_element()
        };

        // A wizard that was closed stays mounted until its window is back in
        // the button it came out of; then its answers leave with it.
        if self.server_wizard.is_some() && !self.travel_mounted(SERVER_WIZARD) {
            self.forget_server_wizard();
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            // The Instances page's own rails — same page padding everywhere.
            .px(rem(28.0))
            .pt(rem(20.0))
            .child(header)
            .child(body)
            .child(self.render_server_creating(now_ms, cx))
            .into_any_element()
    }

    /// The Create server wizard's layer, mounted by the client's root beside
    /// its other layers — never from inside the tab. A full-window layer
    /// (`absolute`, inset 0) is positioned against the nearest positioned
    /// ancestor, the client root, while gpui-fast reads its place as its
    /// parent's origin plus its offset: mounted inside the tab's column it
    /// was drawn at the column's origin (right of the rail, under the top
    /// bar) while its window travelled in window coordinates, so the wizard
    /// rested off-centre and its window sank back beside the Create server
    /// button instead of into it. Mounted here, its parent is its containing
    /// block and the two agree. Up while the wizard is, and until its window
    /// is back in the button (`render_servers_tab` forgets it then).
    pub(super) fn render_server_wizard_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.server_wizard.is_some() || self.travel_mounted(SERVER_WIZARD) {
            self.render_server_wizard(window, cx)
        } else {
            div().into_any_element()
        }
    }

    /// One server card — the Instances tile's look: name, software chip,
    /// version, MOTD, join policy, status dot.
    fn render_server_card(
        &mut self,
        host: &launcher_core::server::ServerHost,
        stagger: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = host.name.clone();
        let status_role = if self.server_running(&host.name) {
            ColorRole::PRIMARY
        } else {
            ColorRole::OUTLINE_VARIANT
        };
        // The card is the kit's own `MaterialCard` (M3 Expressive: filled
        // surface-container, ripple from the press point, hover/press state
        // layers) — never a hand-painted div. Its radius is the card token,
        // and its content sits on an inner wrapper so the padding insets
        // the visible surface, not the ripple.
        let chip = |label: String| {
            div()
                .px(rem(8.0))
                .py(rem(2.0))
                .rounded(sx(8.0))
                .bg(color(ColorRole::SECONDARY_CONTAINER))
                .child(
                    m3_type(div(), TypeRole::LabelSmall)
                        .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        .child(label),
                )
        };
        MaterialCard::new(
            SharedString::from(format!("java-server-card-{}", host.name)),
            CardVariant::Filled,
        )
        .rounded(radius(R_CARD))
        .w(sx(304.0))
        .flex_shrink_0()
        .accessibility_label(format!("Open server {}", host.name))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_server_host(&name, cx);
        }))
        // Motion: the same Instances-style stagger entrance the raw card
        // had — fade and settle from above — kept on the Material card.
        .opacity((0.25 + 0.75 * stagger).clamp(0.0, 1.0))
        .mt(px(14.0 * (1.0 - stagger)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .p(rem(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(host.name.clone()),
                        )
                        .child(
                            div()
                                .size(sx(10.0))
                                .rounded_full()
                                .bg(color(status_role)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(rem(6.0))
                        .child(chip(host.software.label().to_string()))
                        .child(chip(host.mc_version.clone())),
                )
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .truncate()
                        .child(if host.motd.is_empty() {
                            "No message of the day".to_string()
                        } else {
                            host.motd.clone()
                        }),
                )
                .child(
                    m3_type(div(), TypeRole::LabelSmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!(
                            "{} · {}",
                            host.difficulty.label(),
                            host.join.label()
                        )),
                ),
        )
        .into_any_element()
    }
}

// ─── The wizard's text inputs ──────────────────────────────────────────────

impl JavaClientView {
    /// Keep one wizard text input alive across re-renders (the settings
    /// pages' own pattern: create once, observe every keystroke).
    fn ensure_server_input(
        slot: &mut Option<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        initial: String,
        apply: fn(&mut Self, String, &mut Context<Self>),
    ) -> Entity<InputState> {
        if let Some(input) = slot {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |state, cx| {
            state.set_value(initial, window, cx);
        });
        cx.observe(&input, move |this, input, cx| {
            let value = input.read(cx).value().to_string();
            apply(this, value, cx);
        })
        .detach();
        *slot = Some(input.clone());
        input
    }

    /// The wizard's Server name field.
    fn server_name_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let initial = self
            .server_wizard
            .as_ref()
            .map(|w| w.name.clone())
            .unwrap_or_default();
        Self::ensure_server_input(
            &mut self.server_inputs.name,
            window,
            cx,
            initial,
            |this, value, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.name = value;
                }
                cx.notify();
            },
        )
    }

    /// The wizard's Message of the day field.
    fn server_motd_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let initial = self
            .server_wizard
            .as_ref()
            .map(|w| w.motd.clone())
            .unwrap_or_default();
        Self::ensure_server_input(
            &mut self.server_inputs.motd,
            window,
            cx,
            initial,
            |this, value, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.motd = value;
                }
                cx.notify();
            },
        )
    }

    /// The wizard's Seed field.
    fn server_seed_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let initial = self
            .server_wizard
            .as_ref()
            .map(|w| w.seed.clone())
            .unwrap_or_default();
        Self::ensure_server_input(
            &mut self.server_inputs.seed,
            window,
            cx,
            initial,
            |this, value, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.seed = value;
                }
                cx.notify();
            },
        )
    }

    /// The wizard's existing-world folder field.
    fn server_world_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let initial = self
            .server_wizard
            .as_ref()
            .map(|w| w.world_source.clone())
            .unwrap_or_default();
        Self::ensure_server_input(
            &mut self.server_inputs.world_source,
            window,
            cx,
            initial,
            |this, value, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.world_source = value;
                }
                cx.notify();
            },
        )
    }
}

// ─── The wizard dialog ─────────────────────────────────────────────────────

impl JavaClientView {
    /// The Create server dialog — page 0 is Software Select, page 1 is
    /// Setup. The same Material shell as Create instance.
    pub(super) fn render_server_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.server_wizard.as_ref().map(|w| w.page).unwrap_or(0);
        let body = match page {
            0 => self.render_server_software_page(cx),
            _ => self.render_server_setup_page(window, cx),
        };
        // The kit caps the dialog surface but leaves content padding to
        // the caller — every other dialog wears `dialog_content`'s side
        // rails, and so does this one (the wizard used to sit flush
        // against the dialog's left and right edges).
        //
        // The scroll cap is Create instance's (`dialogs.rs`): FolaMC's own
        // dialog layer mounts the kit surface as a specimen, which has no
        // height cap of its own, so on a short or zoomed window the card
        // ran past the window on both sides — the EULA checkbox that gates
        // the Create button was clipped away. The body now scrolls inside
        // the window height minus the headline, the action row and the
        // margins. The wizard's chrome (headline, close button, one or two
        // actions) is the same height as Create instance's Custom page, so
        // the same 300 px reserve holds. `overflow_y_scroll` needs an id,
        // and the selector lets a view test measure the body.
        let vh = f32::from(window.viewport_size().height);
        let scroll_cap = px((vh - 300.0).max(320.0));
        let body = div()
            .id("java-server-wizard-body")
            .debug_selector(|| "java-server-wizard-body".into())
            .w_full()
            .min_w_0()
            .max_h(scroll_cap)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(body);
        let body = dialog_content(body);

        let mut dialog = MaterialDialog::new("java-server-wizard")
            .size(DialogSize::Medium)
            .width(620.0)
            .headline("Create server")
            .close_button("Close")
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(body),
            )
            .on_dismiss({
                let view = cx.entity().downgrade();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_server_wizard(cx));
                }
            });

        if page == 0 {
            let ready = self
                .server_wizard
                .as_ref()
                .map(|w| w.software.unavailable_reason().is_none() && w.build().is_some())
                .unwrap_or(false);
            let mut next = material_button("java-server-wizard-next", ButtonVariant::Filled)
                .icon(button_icon("arrow_forward"))
                .child("Continue");
            if !ready {
                next = next.disabled(true);
            }
            dialog = dialog.action(next.on_click(cx.listener(|this, _, _, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.page = 1;
                }
                cx.notify();
            })));
        } else {
            let name_ok = self
                .server_wizard
                .as_ref()
                .map(|w| launcher_core::server::validate_host_name(&w.name).is_ok())
                .unwrap_or(false);
            let eula_ok = self
                .server_wizard
                .as_ref()
                .map(|w| w.eula)
                .unwrap_or(false);
            let mut create = material_button("java-server-wizard-create", ButtonVariant::Filled)
                .icon(button_icon("add"))
                .child("Create Server");
            if !(name_ok && eula_ok) {
                create = create.disabled(true);
            }
            dialog = dialog
                .action(
                    material_button("java-server-wizard-back", ButtonVariant::Text)
                        .icon(button_icon("arrow_back"))
                        .child("Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(wizard) = this.server_wizard.as_mut() {
                                wizard.page = 0;
                            }
                            cx.notify();
                        })),
                )
                // The wrapper's selector lets a view test find the action row.
                .action(
                    div()
                        .debug_selector(|| "java-server-wizard-create-action".into())
                        .child(create.on_click(cx.listener(|this, _, _, cx| {
                            this.submit_server_create(cx);
                        }))),
                );
        }

        // The selector lets a view test measure the whole card.
        let surface: AnyElement = div()
            .debug_selector(|| "java-server-wizard-surface".into())
            .child(dialog)
            .into_any_element();

        // The wizard grows out of the Create server button that was pressed
        // and shrinks back into it; the scrim travels with it. While the
        // window travels, a press on the scrim changes nothing.
        self.travel_layer(
            SERVER_WIZARD,
            self.now_ms(),
            window,
            surface,
            |this, cx| this.close_server_wizard(cx),
            cx,
        )
    }

    /// Page 0 — Software Select: the category chips, the software cards,
    /// and the Minecraft (+ modloader) version pickers.
    fn render_server_software_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let wizard = self.server_wizard.clone().unwrap_or_default();

        // The category badge — the Instance menu's connected segmented
        // strip (the Discover tab bar's exact anatomy): persistent icons,
        // radio semantics, edge-to-edge fill. Never a loose chip row.
        let mut category_group = ConnectedButtonGroup::new(
            "java-server-cats",
            "Software families",
        );
        {
            let view = cx.entity().downgrade();
            let selected_cat = wizard.category;
            let cat_index = launcher_core::server::SoftwareCategory::ALL
                .iter()
                .position(|c| *c == selected_cat)
                .unwrap_or(0);
            category_group = category_group
                .options(
                    launcher_core::server::SoftwareCategory::ALL.iter().enumerate().map(|(i, c)| {
                        (SharedString::from(i.to_string()), c.label())
                    }),
                )
                .selected(SharedString::from(cat_index.to_string()))
                .segmented()
                .on_change(move |value: &SharedString, _window, cx| {
                    let picked = value.as_ref();
                    let _ = view.update(cx, |this, cx| {
                        if let Ok(i) = picked.parse::<usize>() {
                            if let Some(category) =
                                launcher_core::server::SoftwareCategory::ALL.get(i).copied()
                            {
                                if let Some(wizard) = this.server_wizard.as_mut() {
                                    wizard.pick_category(category);
                                }
                                this.open_menu = None;
                                cx.notify();
                            }
                        }
                    });
                });
            for (i, category) in launcher_core::server::SoftwareCategory::ALL.iter().enumerate() {
                category_group =
                    category_group.icon(SharedString::from(i.to_string()), button_icon(category_icon(*category)));
            }
        }
        let chips = div()
            .id("java-server-cats-scroll")
            .w_full()
            .flex()
            .overflow_x_scroll()
            .flex_row()
            .items_center()
            .pb(rem(2.0))
            .child(category_group);

        // The software cards of the picked family.
        // The row may be narrower than a card's label: the cards wrap, and a
        // card too wide for the row shrinks to its minimum and truncates
        // its label instead of pushing the row past the dialog.
        let mut cards = div().flex().flex_row().flex_wrap().gap(rem(10.0)).min_w_0();
        for software in launcher_core::server::ServerSoftware::ALL
            .into_iter()
            .filter(|s| s.category() == wizard.category)
        {
            let selected = wizard.software == software;
            let state = if software.unavailable_reason().is_some() {
                Some("Not available yet")
            } else if wizard.failed.iter().any(|(s, _)| *s == software) {
                Some("Versions unavailable")
            } else {
                None
            };
            let label = software.label();
            let slug = software.slug();
            // The card: a column of the label and its state line. The kit's
            // selected card draws its check-circle at the top-end corner (24
            // px, 8 px from the edge), so the SELECTED card keeps that corner
            // clear — its end padding holds the check's room. A card that is
            // not selected reserves nothing: its rails match and the label
            // reads centred. A card never grows past the row; one wider than
            // the row shrinks to its minimum and its label truncates with an
            // ellipsis rather than wrapping or clipping.
            let card = MaterialCard::new(
                SharedString::from(format!("java-server-sw-{}", software.slug())),
                CardVariant::Filled,
            )
            .selected(selected)
            .rounded(sx(16.0))
            .pl(rem(14.0))
            .when(selected, |card| card.pr(sx(40.0)))
            .when(!selected, |card| card.pr(rem(14.0)))
            .pt(rem(10.0))
            .pb(rem(10.0))
            .min_h(sx(56.0))
            .min_w(sx(96.0))
            .max_w_full()
            .accessibility_label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.pick_software(software);
                }
                this.open_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(rem(2.0))
                    .min_w_0()
                    .child(
                        m3_type(
                            div()
                                .min_w_0()
                                .truncate()
                                .debug_selector(move || format!("java-server-sw-label-{slug}")),
                            TypeRole::LabelLarge,
                        )
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(label),
                    )
                    .when_some(state, |col, state| {
                        col.child(
                            m3_type(div().min_w_0().truncate(), TypeRole::LabelSmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(state),
                        )
                    }),
            );
            // Motion: a card that becomes the selection gives a small
            // jelly pop — its padding swells past the resting value on the
            // bouncy easing and springs back. The wrapper's id carries the
            // selected state, so the pop replays on every change of it.
            cards = cards.child(
                div()
                    .id(SharedString::from(format!("java-server-sw-pop-{slug}-{selected}")))
                    .debug_selector(move || format!("java-server-sw-card-{slug}"))
                    .with_animation(
                        "java-server-sw-pop",
                        gpui_kit::Animation::new(std::time::Duration::from_millis(360)).with_easing(
                            folamc_ui_kit::xml::motion::easing(
                                folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL,
                            ),
                        ),
                        |el, delta| {
                            // Only the overshoot moves anything: the card
                            // rests at 0 and swells while the easing is past 1.
                            let swell = (delta - 1.0).max(0.0) * 10.0;
                            el.pt(px(swell)).pb(px(swell))
                        },
                    )
                    .child(card),
            );
        }

        // The version pickers for the picked software. Unavailable software
        // has no version list — hide the pickers instead of leaving empty
        // dropdowns behind, and disable any picker with no entries to show.
        let index = wizard
            .indexes
            .iter()
            .find(|(s, _)| *s == wizard.software)
            .map(|(_, index)| index.clone());
        let mc_versions = index
            .as_ref()
            .map(|index| index.mc_versions())
            .unwrap_or_default();
        let loader_versions = index
            .as_ref()
            .map(|index| index.loader_versions_for_picker(&wizard.mc_version))
            .unwrap_or_default();

        let version_section = if wizard.software.unavailable_reason().is_some() {
            None
        } else {
            // The Minecraft version outlined-select.
            let mc_trigger = material_button("java-server-mc-version", ButtonVariant::Outlined)
                .w_full()
                .button_size(ButtonSize::Medium)
                .when(mc_versions.is_empty(), |b| b.disabled(true))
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
                                .child(if wizard.mc_version.is_empty() {
                                    wizard.software.version_label().to_string()
                                } else {
                                    wizard.mc_version.clone()
                                }),
                        )
                        .child(button_icon("expand_more")),
                );
            let mc_menu = MaterialMenu::new("java-server-mc-version-menu")
                .max_height(320.0)
                .items(mc_versions.iter().map(|version| {
                    let picked = version.clone();
                    let selected = picked == wizard.mc_version;
                    MaterialMenuItem::new(picked.clone())
                        .selected(selected)
                        .leading(button_icon("deployed_code"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(wizard) = this.server_wizard.as_mut() {
                                wizard.pick_mc_version(picked.clone());
                            }
                            this.open_menu = None;
                            cx.notify();
                        }))
                }));
            let mc_popup = self.suck_dropdown(
                "java-server-mc-version",
                suck_menu::SuckOrigin::field(),
                mc_trigger,
                mc_menu,
                cx,
            );

            // The modloader version outlined-select (Modded/Hybrid only).
            let loader_section = if wizard.software.takes_loader() {
                let lv_trigger =
                    material_button("java-server-loader-version", ButtonVariant::Outlined)
                        .w_full()
                        .button_size(ButtonSize::Medium)
                        .when(loader_versions.is_empty(), |b| b.disabled(true))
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
                                        // The loader's name with its build, as the
                                        // instance dialog shows an engine's: "Fabric 0.16.14".
                                        .child(match &wizard.loader_version {
                                            Some(build) => format!("{} {build}", wizard.software.label()),
                                            None => format!("{} version", wizard.software.label()),
                                        })
                                )
                                .child(button_icon("expand_more")),
                        );
                let lv_menu = MaterialMenu::new("java-server-loader-version-menu")
                    .max_height(320.0)
                    .items(loader_versions.iter().map(|version| {
                        let picked = version.clone();
                        let selected = Some(picked.clone()) == wizard.loader_version;
                        MaterialMenuItem::new(format!("{} {picked}", wizard.software.label()))
                            .selected(selected)
                            .leading(button_icon("extension"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(wizard) = this.server_wizard.as_mut() {
                                    wizard.loader_version = Some(picked.clone());
                                }
                                this.open_menu = None;
                                cx.notify();
                            }))
                    }));
                let lv_popup = self.suck_dropdown(
                    "java-server-loader-version",
                    suck_menu::SuckOrigin::field(),
                    lv_trigger,
                    lv_menu,
                    cx,
                );
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(8.0))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(format!("{} version", wizard.software.label())),
                        )
                        .child(lv_popup),
                )
            } else {
                None
            };

            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Minecraft version"),
                    )
                    .child(mc_popup)
                    .when_some(loader_section, |col, loader| col.child(loader))
                    .into_any_element(),
            )
        };

        let index_hint = match (&index, launcher_core::server::sources::live_source_label(wizard.software)) {
            (Some(index), live) => Some(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(format!(
                        "Versions from {} · {} live entries{}",
                        live.unwrap_or("the FolaAssets index"),
                        index.builds.len(),
                        if index.loader_versions.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} loaders", index.loader_versions.len())
                        }
                    )),
            ),
            (None, live) => {
                let failure = wizard
                    .failed
                    .iter()
                    .find(|(software, _)| *software == wizard.software);
                let (role, line) = match (wizard.software.unavailable_reason(), failure) {
                    (Some(reason), _) => (
                        ColorRole::ON_SURFACE_VARIANT,
                        format!("{} is not available yet — {reason}.", wizard.software.label()),
                    ),
                    (None, Some((_, reason))) => (
                        ColorRole::ERROR,
                        format!("The versions could not be loaded — {reason}"),
                    ),
                    (None, None) => (
                        ColorRole::ON_SURFACE_VARIANT,
                        format!("Loading versions from {}…", live.unwrap_or("the FolaAssets index")),
                    ),
                };
                Some(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(role))
                        .child(line),
                )
            }
        };

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Software"),
            )
            .child(chips)
            .child(cards)
            .when_some(version_section, |col, versions| col.child(versions))
            .when_some(index_hint, |col, hint| col.child(hint))
            .into_any_element()
    }
}

// ─── Page 1 — Setup ────────────────────────────────────────────────────────

impl JavaClientView {
    /// Page 1 — Setup: the server's identity, world, rules, who may join,
    /// the offline switch and the EULA gate.
    fn render_server_setup_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let wizard = self.server_wizard.clone().unwrap_or_default();
        let name_input = self.server_name_input(window, cx);
        let motd_input = self.server_motd_input(window, cx);
        let seed_input = self.server_seed_input(window, cx);

        // World: New | Existing — segmented chips + the folder field.
        let world_row = div().flex().flex_row().flex_wrap().gap(rem(8.0)).child(
            FilterChip::new("java-server-world-new", "New World")
                .selected(!wizard.world_existing)
                .on_toggle(cx.listener(|this, _next, _window, cx| {
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.world_existing = false;
                    }
                    cx.notify();
                })),
        )
        .when(wizard.software.supports_existing_world(), |row| {
            row.child(
                FilterChip::new("java-server-world-existing", "Existing World")
                    .selected(wizard.world_existing)
                    .on_toggle(cx.listener(|this, _next, _window, cx| {
                        if let Some(wizard) = this.server_wizard.as_mut() {
                            wizard.world_existing = true;
                        }
                        cx.notify();
                    })),
            )
        });
        let world_picker = if wizard.world_existing {
            let world_input = self.server_world_input(window, cx);
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(
                    div().flex().flex_row().gap(rem(8.0)).items_end().child(
                        div().flex_1().child(
                            TextField::new("java-server-world-source", &world_input)
                                .label("Existing world folder")
                                .w_full(),
                        ),
                    ).child(
                        material_button("java-server-world-browse", ButtonVariant::Outlined)
                            .icon(button_icon("folder_open"))
                            .child("Browse")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let receiver = cx.prompt_for_paths(PathPromptOptions {
                                    files: false,
                                    directories: true,
                                    multiple: false,
                                    prompt: Some("Select a world folder".into()),
                                });
                                let input = this.server_inputs.world_source.clone();
                                cx.spawn_in(window, async move |_this, cx| {
                                    if let Ok(Ok(Some(paths))) = receiver.await {
                                        if let (Some(path), Some(input)) =
                                            (paths.into_iter().next(), input)
                                        {
                                            // The field's observer hands
                                            // the path to the wizard.
                                            let _ = input.update_in(cx, |state, window, cx| {
                                                state.set_value(
                                                    path.display().to_string(),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }
                                })
                                .detach();
                            })),
                    ),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // Game mode + difficulty + join policy segmented rows.
        let game_mode_row = segmented_choice_row(
            "java-server-gamemode",
            "Game Mode",
            launcher_core::server::GameMode::ALL
                .iter()
                .map(|g| (g.label(), *g == wizard.game_mode)),
            cx.entity().downgrade(),
            |this, picked, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.game_mode = launcher_core::server::GameMode::ALL
                        .iter()
                        .copied()
                        .find(|g| g.label() == picked)
                        .unwrap_or(launcher_core::server::GameMode::Survival);
                }
                cx.notify();
            },
        );
        let hardcore_ok = wizard
            .software
            .supports_hardcore(&wizard.mc_version);
        let difficulty_row = segmented_choice_row(
            "java-server-difficulty",
            "Difficulty",
            launcher_core::server::Difficulty::ALL
                .iter()
                .filter(|d| **d != launcher_core::server::Difficulty::Hardcore || hardcore_ok)
                .map(|d| (d.label(), *d == wizard.difficulty)),
            cx.entity().downgrade(),
            |this, picked, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.difficulty = launcher_core::server::Difficulty::ALL
                        .iter()
                        .copied()
                        .find(|d| d.label() == picked)
                        .unwrap_or(launcher_core::server::Difficulty::Easy);
                }
                cx.notify();
            },
        );
        let join_row = segmented_choice_row(
            "java-server-join",
            "Who can join the server",
            [launcher_core::server::JoinPolicy::Friends, launcher_core::server::JoinPolicy::Everyone]
                .iter()
                .filter(|j| !j.white_list() || wizard.software.supports_whitelist())
                .map(|j| (j.label(), *j == wizard.join)),
            cx.entity().downgrade(),
            |this, picked, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.join = if picked == launcher_core::server::JoinPolicy::Everyone.label() {
                        launcher_core::server::JoinPolicy::Everyone
                    } else {
                        launcher_core::server::JoinPolicy::Friends
                    };
                }
                cx.notify();
            },
        );

        let view = cx.entity().downgrade();
        let offline_checkbox = MaterialCheckbox::new("java-server-offline", "Allow offline accounts")
            .checked(wizard.offline_accounts)
            .on_change(move |state: &CheckboxState, _window, cx| {
                let on = *state == CheckboxState::Checked;
                let _ = view.update(cx, |this, cx| {
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.offline_accounts = on;
                    }
                    cx.notify();
                });
            });
        let view_eula = cx.entity().downgrade();
        let eula_checkbox = MaterialCheckbox::new(
            "java-server-eula",
            "I agree to the Minecraft EULA",
        )
        .checked(wizard.eula)
        .on_change(move |state: &CheckboxState, _window, cx| {
            let on = *state == CheckboxState::Checked;
            let _ = view_eula.update(cx, |this, cx| {
                if let Some(wizard) = this.server_wizard.as_mut() {
                    wizard.eula = on;
                }
                cx.notify();
            });
        });

        let name_error = if wizard.name.trim().is_empty() {
            None
        } else {
            launcher_core::server::validate_host_name(&wizard.name)
                .err()
                .map(|e| e.to_string())
        };

        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Server detail"),
            )
            .child(
                TextField::new("java-server-name", &name_input)
                    .label("Server name")
                    .w_full(),
            )
            .when_some(name_error, |col, err| {
                col.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ERROR))
                        .child(err),
                )
            })
            .child(
                TextField::new("java-server-motd", &motd_input)
                    .label("Message of the day")
                    .w_full(),
            )
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("World"),
            )
            .child(world_row)
            .child(world_picker)
            .child(
                TextField::new("java-server-seed", &seed_input)
                    .label("Seed (optional)")
                    .w_full(),
            )
            .child(game_mode_row)
            .child(difficulty_row)
            .child(join_row)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Optional"),
                    )
                    .child(offline_checkbox),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(4.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("License"),
                    )
                    .child(eula_checkbox)
                    .child(
                        div().flex().child(
                            material_button("java-server-eula-read", ButtonVariant::Text)
                                .icon(button_icon("open_in_new"))
                                .child("Read it")
                                .on_click(|_, _, cx| cx.open_url(MINECRAFT_EULA_URL)),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// Create the host: validate, pin the exact engine build, ensure the
    /// shared store, write the host folder, refresh the list, land a toast.
    pub(super) fn submit_server_create(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.server_wizard.clone() else {
            return;
        };
        let name = match launcher_core::server::validate_host_name(&wizard.name) {
            Ok(name) => name,
            Err(err) => {
                self.set_notice(format!("Server not created — {err}"), true, cx);
                return;
            }
        };
        if !wizard.eula {
            self.set_notice("Server not created — the Minecraft EULA must be accepted.", true, cx);
            return;
        }
        let Some(index_build) = wizard.build().cloned() else {
            self.set_notice(
                "Server not created — pick the software and a Minecraft version first.",
                true,
                cx,
            );
            return;
        };

        let draft = wizard.host(name);
        let was_name = draft.name.clone();
        if let Err(err) = launcher_core::server::host::validate(&draft) {
            self_set_error(self, &err.to_string(), cx);
            return;
        }

        // Everything below runs off the UI thread: get the engine into the
        // shared store, then write the host folder around it.
        let software = wizard.software;
        let mc_version = wizard.mc_version.clone();
        let label = software.label();
        let was_label = label.to_string();
        let was_mc = mc_version.clone();
        let sheet_line = format!("Preparing {label} {mc_version}…");
        let (tx, rx) = std::sync::mpsc::channel::<CreateMsg>();
        std::thread::spawn(move || {
            let mut progress = |downloaded: u64, total: u64| {
                let _ = tx.send(CreateMsg::Progress(downloaded, total));
            };
            let outcome = launcher_core::server::store::ensure(
                software,
                &index_build,
                draft.loader_version.as_deref(),
                &mut progress,
            )
            .and_then(|engine| {
                let engine_file = engine
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                let _ = tx.send(CreateMsg::Installing);
                launcher_core::server::host::create(&launcher_core::server::ServerHost {
                    engine_version: engine.version,
                    engine_file,
                    ..draft
                })
            })
            .map(|_| ())
            .map_err(|err| err.to_string());
            let _ = tx.send(CreateMsg::Done(outcome));
        });
        self.server_creating = Some(Creating {
            line: sheet_line,
            downloaded: 0,
            total: 0,
        });
        // A server is being created: the wizard leaves at once, its way
        // back into the button forgotten.
        self.forget_server_wizard();
        self.travel_drop(SERVER_WIZARD);
        cx.notify();

        // Poll the worker from the UI: progress updates the sheet, Done
        // refreshes the list and lands the toast.
        let view = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            loop {
                let mut finished: Option<Result<(), String>> = None;
                loop {
                    match rx.try_recv() {
                        Ok(CreateMsg::Progress(downloaded, total)) => {
                            let _ = view.update(cx, |this, cx| {
                                if let Some(creating) = this.server_creating.as_mut() {
                                    creating.downloaded = downloaded;
                                    creating.total = total;
                                }
                                cx.notify();
                            });
                        }
                        Ok(CreateMsg::Installing) => {
                            let line = format!("Setting up {was_label} {was_mc}…");
                            let _ = view.update(cx, |this, cx| {
                                if let Some(creating) = this.server_creating.as_mut() {
                                    creating.line = line;
                                }
                                cx.notify();
                            });
                        }
                        Ok(CreateMsg::Done(result)) => {
                            finished = Some(result);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            finished = Some(Err("the creation worker stopped".to_string()));
                            break;
                        }
                    }
                }
                if let Some(result) = finished {
                    let _ = view.update(cx, |this, cx| {
                        this.server_creating = None;
                        match result {
                            Ok(()) => {
                                tracing::info!("Server created — {was_name} ({was_label} {was_mc})");
                                this.reload_server_hosts(cx);
                                this.set_notice(
                                    format!("Server created — {was_label} {was_mc}"),
                                    false,
                                    cx,
                                );
                            }
                            Err(err) => {
                                tracing::error!("Server not created — {err}");
                                self_set_error(this, &err, cx);
                            }
                        }
                    });
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
            }
        })
        .detach();
    }
}

/// The Done-error arm (kept as a fn so the closure above stays readable).
fn self_set_error(this: &mut JavaClientView, err: &str, cx: &mut Context<JavaClientView>) {
    this.set_notice(format!("Server not created — {err}"), true, cx);
}

/// A labelled row of choice chips (segmented single-select).
fn segmented_choice_row(
    id_prefix: &str,
    label: &str,
    choices: impl Iterator<Item = (&'static str, bool)>,
    view: WeakEntity<JavaClientView>,
    apply: fn(&mut JavaClientView, &'static str, &mut Context<JavaClientView>),
) -> AnyElement {
    let mut row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
    for (idx, (choice, selected)) in choices.enumerate() {
        let picked = choice;
        let view = view.clone();
        row = row.child(
            FilterChip::new(
                SharedString::from(format!("{id_prefix}-{idx}")),
                choice,
            )
            .selected(selected)
            .on_toggle(move |_next, _window, cx| {
                let _ = view.update(cx, |this, cx| apply(this, picked, cx));
            }),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(rem(8.0))
        .child(
            m3_type(div(), TypeRole::LabelLarge)
                .text_color(color(ColorRole::ON_SURFACE))
                .child(label.to_string()),
        )
        .child(row)
        .into_any_element()
}

// ─── The hosting menu ──────────────────────────────────────────────────────

/// One entry of the host folder listing (the Files tab).
#[derive(Clone, PartialEq, Debug)]
pub(super) struct HostFile {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

/// The hosting navigation — a server-hosting panel's tabs in the
/// Instance menu's theme.
const HOST_TABS: [(&str, &str); 4] = [
    ("Overview", "home"),
    ("Console", "terminal"),
    ("Files", "folder"),
    ("Settings", "settings"),
];

impl JavaClientView {
    /// Open a server card's hosting view.
    pub(super) fn open_server_host(&mut self, name: &str, cx: &mut Context<Self>) {
        self.open_server = Some(name.to_string());
        self.server_host_tab = 0;
        // The fields re-seed from this host, never from the last one.
        self.server_inputs.settings_motd = None;
        self.server_inputs.command = None;
        self.server_console_scroll = ScrollHandle::new();
        self.server_console_seen = 0;
        self.server_console_follow = true;
        self.refresh_server_files();
        cx.notify();
    }

    /// Back to the server list (the process keeps running).
    pub(super) fn close_server_host(&mut self, cx: &mut Context<Self>) {
        self.open_server = None;
        cx.notify();
    }

    /// Snapshot the open host's folder for the Files tab.
    fn refresh_server_files(&mut self) {
        self.server_files.clear();
        let Some(name) = self.open_server.clone() else {
            return;
        };
        let Ok(dir) = launcher_core::server::host_dir(&name) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut files: Vec<HostFile> = entries
            .flatten()
            .map(|entry| {
                let is_dir = entry.path().is_dir();
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                HostFile {
                    name: entry.file_name().to_string_lossy().to_string(),
                    size,
                    is_dir,
                }
            })
            .collect();
        files.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        self.server_files = files;
    }

    /// Save the Settings tab's edits: rewrite the manifest and the
    /// properties file from the edited host.
    pub(super) fn save_server_settings(&mut self, edited: launcher_core::server::ServerHost, cx: &mut Context<Self>) {
        let name = edited.name.clone();
        match launcher_core::server::host::save(&edited) {
            Ok(()) => {
                tracing::info!("Server settings saved — {name}");
                self.set_notice(format!("Saved — {name}"), false, cx);
                self.reload_server_hosts(cx);
            }
            Err(err) => {
                tracing::error!("Server settings not saved — {name}: {err}");
                self.set_notice(format!("Not saved — {err}"), true, cx);
            }
        }
    }

    /// The open server's hosting menu — a hosting navigation bar
    /// (Overview / Console / Files / Settings) in the Instance menu's
    /// theme, with Start / Stop.
    pub(super) fn render_server_host_view(&mut self, now_ms: f64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        let name = self.open_server.clone().unwrap_or_default();
        let host = launcher_core::server::host::load(&name).ok();
        let running = self.server_running(&name);
        let stopping = self.server_process(&name).is_some_and(|proc| proc.is_stopping());
        let status = match (running, stopping, self.server_starting) {
            (true, true, _) => "Stopping",
            (true, false, _) => "Running",
            (false, _, true) => "Starting",
            (false, _, false) => "Stopped",
        };
        let active_tab = self.server_host_tab as usize;

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(rem(12.0))
            .opacity((0.3 + 0.7 * p).clamp(0.0, 1.0))
            .child(
                material_button("java-server-host-back", ButtonVariant::Text)
                    .icon(button_icon("arrow_back"))
                    .child("Servers")
                    .on_click(cx.listener(|this, _, _, cx| this.close_server_host(cx))),
            )
            .child(
                m3_type(div(), TypeRole::HeadlineSmall)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child(name.clone()),
            )
            .child(
                div().flex_1().child(
                    div()
                        .px(rem(10.0))
                        .py(rem(3.0))
                        .rounded_full()
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .child(
                            m3_type(div(), TypeRole::LabelSmall)
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                .child(status),
                        ),
                ),
            )
            .child(if running {
                material_button("java-server-stop", ButtonVariant::Filled)
                    .icon(button_icon("stop"))
                    .child("Stop")
                    .disabled(stopping)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_server(cx)))
            } else {
                material_button("java-server-start", ButtonVariant::Filled)
                    .icon(button_icon("play_arrow"))
                    .child("Start")
                    .disabled(self.server_starting)
                    .on_click(cx.listener(|this, _, _, cx| this.start_server(cx)))
            });

        // The hosting navigation — the Instance menu's own segmented strip.
        let view = cx.entity().downgrade();
        let mut nav = ConnectedButtonGroup::new("java-server-host-tabs", "Server sections")
            .options(HOST_TABS.iter().map(|(label, _)| (*label, *label)))
            .selected(HOST_TABS[active_tab.min(HOST_TABS.len() - 1)].0)
            .segmented()
            .on_change(move |value: &SharedString, _window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let picked = HOST_TABS.iter().position(|(label, _)| *label == value.as_ref());
                    if let Some(tab) = picked {
                        this.server_host_tab = tab as u8;
                        this.refresh_server_files();
                        cx.notify();
                    }
                });
            });
        for (label, icon) in HOST_TABS {
            nav = nav.icon(label, button_icon(icon));
        }

        let content = match active_tab {
            0 => self.render_server_overview(&host, cx),
            1 => self.render_server_console(&name, window, cx),
            2 => self.render_server_files(cx),
            _ => self.render_server_settings(host.as_ref(), window, cx),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            // The Instances page's own rails — same page padding everywhere.
            .px(rem(28.0))
            .pt(rem(20.0))
            .child(header)
            .child(
                div()
                    .id("java-server-host-tabs-row")
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(nav),
            )
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .pb(rem(20.0))
                    .child(content),
            )
            .into_any_element()
    }

    /// Overview — the host's facts.
    fn render_server_overview(
        &mut self,
        host: &Option<launcher_core::server::ServerHost>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = cx;
        let Some(host) = host else {
            return m3_type(div(), TypeRole::BodyLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("This server's manifest could not be read.")
                .into_any_element();
        };
        let facts = [
            ("Software", host.software.label().to_string()),
            (host.software.version_label(), host.mc_version.clone()),
            (
                "Modloader",
                host.loader_version.clone().unwrap_or_else(|| "—".to_string()),
            ),
            ("Engine", format!("{} (shared)", host.engine_file)),
            (
                "World",
                match &host.world {
                    launcher_core::server::WorldChoice::New => "New world".to_string(),
                    launcher_core::server::WorldChoice::Existing { source } => {
                        format!("Copied from {source}")
                    }
                },
            ),
            ("Game mode", host.game_mode.label().to_string()),
            ("Difficulty", host.difficulty.label().to_string()),
            ("Who can join", host.join.label().to_string()),
            (
                "Offline accounts",
                if host.offline_accounts {
                    "Allowed".to_string()
                } else {
                    "Blocked".to_string()
                },
            ),
            (
                "Folder",
                launcher_core::server::host_dir(&host.name)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
        ];
        let mut list = div().flex().flex_col().gap(rem(8.0));
        for (label, value) in facts {
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(rem(16.0))
                    .py(rem(10.0))
                    .rounded(sx(16.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(label),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(value),
                    ),
            );
        }
        div()
            .id("java-server-overview")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(list)
            .into_any_element()
    }

    /// Console — the live server output.
    fn render_server_console(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = self.server_running(name);
        // Only the newest lines are copied out of the log — not the whole
        // buffer, every frame — with the index the first of them has had
        // since the server started, so each line keeps one id (and so one
        // entrance) for as long as it is on screen.
        let (first_index, lines): (u64, Vec<String>) = self
            .server_process(name)
            .and_then(|proc| {
                proc.logs
                    .lock()
                    .ok()
                    .map(|log| log.tail(CONSOLE_SHOWN_LINES))
            })
            .unwrap_or_default();
        // Following the newest output. The view follows while it sits at
        // the bottom; scrolling up stops the following so the lines can be
        // read, and scrolling back to the bottom resumes it. Whether this
        // frame has new lines is decided here, and the scroll to the very
        // end happens after the frame is laid out (the canvas below the
        // list): until then the list's real height is not known, and a
        // scroll asked for here would land one batch of lines short.
        let scroll = self.server_console_scroll.clone();
        let at_bottom = scroll.offset().y <= CONSOLE_FOLLOW_SLACK - scroll.max_offset().y;
        let received = self.server_process(name).map_or(0, |proc| proc.received());
        let fresh = received != self.server_console_seen;
        self.server_console_seen = received;
        self.server_console_follow = at_bottom;
        let following = self.server_console_follow;

        let body: AnyElement = if lines.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("The console is quiet — start the server to see its output here."),
                )
                .into_any_element()
        } else {
            let line_token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
            let mut col = div().flex().flex_col().gap(sx(2.0)).p(rem(12.0));
            for (i, line) in lines.iter().enumerate() {
                // `[07:33:55] [SERVER] : message`: the stamp and tag read
                // muted, the message itself in the console's normal ink.
                let (meta, text) = line.split_once(" : ").unwrap_or(("", line.as_str()));
                col = col.child(
                    div()
                        .id(SharedString::from(format!(
                            "java-server-console-line-{}",
                            first_index + i as u64
                        )))
                        .w_full()
                        .min_w_0()
                        // A line rises into place once, as it arrives.
                        .with_animation(
                            "java-server-console-line-in",
                            gpui_kit::Animation::new(std::time::Duration::from_millis(
                                line_token.duration_ms,
                            ))
                            .with_easing(folamc_ui_kit::xml::motion::easing(line_token)),
                            |el, delta| {
                                let d = delta.clamp(0.0, 1.0);
                                el.opacity(d).mt(px(-6.0 * (1.0 - d)))
                            },
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .font_family(console_face())
                                .text_color(color(ColorRole::ON_SURFACE))
                                .when(!meta.is_empty(), |el| {
                                    el.child(
                                        m3_type(div(), TypeRole::BodySmall)
                                            .font_family(console_face())
                                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                            .child(format!("{meta} : ")),
                                    )
                                })
                                .child(text.to_string()),
                        ),
                );
            }
            let list = div()
                .id("java-server-console")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.server_console_scroll)
                .child(col);
            // After the list is laid out and painted, land a following
            // view on the new very end, and ask for the frame that shows it.
            let land = canvas(
                move |_, _, _| {},
                move |_, _, window, _| {
                    if fresh && following {
                        scroll.scroll_to_bottom();
                        window.refresh();
                    }
                },
            )
            .absolute()
            .inset_0();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(list)
                .child(land)
                // Scrolled up: the way back to the newest output. It drops
                // in with a bounce; a click follows the output again.
                .when(!following, |pane| {
                    let jump_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
                    pane.child(
                        div()
                            .absolute()
                            .right(sx(14.0))
                            .bottom(sx(14.0))
                            .id("java-server-console-jump")
                            .debug_selector(|| "java-server-console-jump".into())
                            .with_animation(
                                "java-server-console-jump-in",
                                gpui_kit::Animation::new(std::time::Duration::from_millis(
                                    jump_token.duration_ms,
                                ))
                                .with_easing(folamc_ui_kit::xml::motion::easing(jump_token)),
                                |el, delta| {
                                    // Unclamped: the spring drops past its
                                    // place and springs back.
                                    el.opacity(delta.clamp(0.0, 1.0))
                                        .mb(px(28.0 * (1.0 - delta)))
                                },
                            )
                            .child(
                                material_button(
                                    "java-server-console-jump-button",
                                    ButtonVariant::Tonal,
                                )
                                .icon(button_icon("vertical_align_bottom"))
                                .child("Latest")
                                .on_click(cx.listener(|this, _, window, _| {
                                    this.server_console_follow = true;
                                    this.server_console_scroll.scroll_to_bottom();
                                    window.refresh();
                                })),
                            ),
                    )
                })
                .into_any_element()
        };
        let command_input = self.server_command_input(window, cx);
        let input_for_send = command_input.clone();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded(sx(16.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .flex()
                    .flex_col()
                    .child(body),
            )
            .when(running, |col| {
                col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                TextField::new("java-server-command", &command_input)
                                    .label("Command, like: whitelist add PlayerName")
                                    .w_full(),
                            ),
                        )
                        .child(
                            material_button("java-server-command-send", ButtonVariant::Filled)
                                .icon(button_icon("send"))
                                .child("Send")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.submit_server_command(&input_for_send, window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    /// The console's command line; Enter sends it.
    fn server_command_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = &self.server_inputs.command {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_server_command(input, window, cx);
            }
        })
        .detach();
        self.server_inputs.command = Some(input.clone());
        input
    }

    fn submit_server_command(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = input.read(cx).value().to_string();
        self.send_server_command(&command, cx);
        input.update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Files — the host folder's listing + open-folder.
    fn render_server_files(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let files = self.server_files.clone();
        let mut list = div().flex().flex_col().gap(rem(4.0));
        for file in &files {
            let size = if file.is_dir {
                "folder".to_string()
            } else {
                format!("{} B", file.size)
            };
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .px(rem(12.0))
                    .py(rem(8.0))
                    .rounded(sx(12.0))
                    .child(role_icon(
                        if file.is_dir { "folder" } else { "description" },
                        18.0,
                        ColorRole::ON_SURFACE_VARIANT,
                    ))
                    .child(
                        m3_type(div().flex_1(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(file.name.clone()),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelSmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(size),
                    ),
            );
        }
        let name = self.open_server.clone().unwrap_or_default();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(
                material_button("java-server-open-folder", ButtonVariant::Tonal)
                    .icon(button_icon("folder_open"))
                    .child("Open server folder")
                    .on_click(cx.listener(move |_this, _, _window, cx| {
                        if let Ok(dir) = launcher_core::server::host_dir(&name) {
                            cx.spawn(async move |_this, _cx| {
                                let _ = gallery_files::reveal_in_file_manager(&dir);
                            })
                            .detach();
                        }
                    })),
            )
            .child(
                div()
                    .id("java-server-files")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }

    /// Settings — the mutable properties: MOTD (with a Save), the join
    /// policy and offline accounts (applied and saved instantly).
    fn render_server_settings(
        &mut self,
        host: Option<&launcher_core::server::ServerHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(host) = host.cloned() else {
            return m3_type(div(), TypeRole::BodyLarge)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("This server's manifest could not be read.")
                .into_any_element();
        };
        let view = cx.entity().downgrade();
        let join = host.join;
        let running = self.server_running(&host.name);
        let supports_whitelist = host.software.supports_whitelist();
        let offline = host.offline_accounts;
        let motd_input = Self::ensure_server_input(
            &mut self.server_inputs.settings_motd,
            window,
            cx,
            host.motd.clone(),
            |this, _value, cx| {
                // The value is read at Save time; no per-keystroke write.
                let _ = this;
                cx.notify();
            },
        );
        let motd_for_save = motd_input.clone();
        div()
            .id("java-server-settings")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(
                m3_type(div(), TypeRole::TitleMedium)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Server rules"),
            )
            .when(running, |col| {
                col.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Changes apply the next time the server starts."),
                )
            })
            .child(
                TextField::new("java-server-set-motd", &motd_input)
                    .label("Message of the day")
                    .w_full(),
            )
            .child(
                material_button("java-server-set-save-motd", ButtonVariant::Filled)
                    .icon(button_icon("save"))
                    .child("Save message of the day")
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        let value = motd_for_save.read(cx).value().to_string();
                        this.apply_server_setting(|host| host.motd = value, cx);
                    })),
            )
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Who can join the server"),
            )
            .child(
                div().flex().flex_row().flex_wrap().gap(rem(8.0)).when(supports_whitelist, |row| {
                    row.child(
                    FilterChip::new("java-server-set-join-friends", "Friend only")
                        .selected(join == launcher_core::server::JoinPolicy::Friends)
                        .on_toggle({
                            let view = view.clone();
                            move |_next, _window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.apply_server_setting(
                                        |host| {
                                            host.join = launcher_core::server::JoinPolicy::Friends;
                                        },
                                        cx,
                                    );
                                });
                            }
                        }),
                    )
                }).child(
                    FilterChip::new("java-server-set-join-everyone", "Everyone with the address")
                        .selected(join == launcher_core::server::JoinPolicy::Everyone)
                        .on_toggle({
                            let view = view.clone();
                            move |_next, _window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.apply_server_setting(
                                        |host| {
                                            host.join = launcher_core::server::JoinPolicy::Everyone;
                                        },
                                        cx,
                                    );
                                });
                            }
                        }),
                ),
            )
            .child(
                MaterialCheckbox::new("java-server-set-offline", "Allow offline accounts")
                    .checked(offline)
                    .on_change({
                        let view = view.clone();
                        move |state: &CheckboxState, _window, cx| {
                            let on = *state == CheckboxState::Checked;
                            let _ = view.update(cx, |this, cx| {
                                this.apply_server_setting(|host| host.offline_accounts = on, cx);
                            });
                        }
                    }),
            )
            .into_any_element()
    }

    /// Apply one settings edit to the stored host draft and save it.
    fn apply_server_setting(
        &mut self,
        edit: impl FnOnce(&mut launcher_core::server::ServerHost),
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.open_server.clone() else {
            return;
        };
        let Ok(mut host) = launcher_core::server::host::load(&name) else {
            return;
        };
        edit(&mut host);
        self.save_server_settings(host, cx);
    }
}

impl JavaClientView {
    /// The creation progress sheet — a centered card over a scrim with
    /// the wavy indicator while the shared engine downloads.
    pub(super) fn render_server_creating(&mut self, now_ms: f64, cx: &mut Context<Self>) -> AnyElement {
        let Some(creating) = self.server_creating.clone() else {
            return div().into_any_element();
        };
        let fraction = if creating.total > 0 {
            (creating.downloaded as f32 / creating.total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0));
        let detail = if creating.total > 0 {
            format!(
                "{} of {} · the engine is downloaded once and shared",
                mib(creating.downloaded),
                mib(creating.total)
            )
        } else if creating.downloaded > 0 {
            format!(
                "{} · the engine is downloaded once and shared",
                mib(creating.downloaded)
            )
        } else {
            "The engine is downloaded once and shared by every host.".to_string()
        };
        let _ = cx;
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgb(0x000000).alpha(0.4))
            .child(
                div()
                    .id("java-server-creating-card")
                    .w(sx(460.0))
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .p(sx(28.0))
                    .rounded(sx(28.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .shadow_lg()
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(creating.line.clone()),
                    )
                    .child(preparing::m3_linear_indicator(fraction, now_ms))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(detail),
                    ),
            )
            .into_any_element()
    }
}

/// The category's icon for the segmented strip — all catalog-confirmed
/// Material Symbols.
fn category_icon(category: launcher_core::server::SoftwareCategory) -> &'static str {
    match category {
        launcher_core::server::SoftwareCategory::Official => "shield",
        launcher_core::server::SoftwareCategory::OptimizedPlugin => "bolt",
        launcher_core::server::SoftwareCategory::Modded => "deployed_code",
        launcher_core::server::SoftwareCategory::Hybrid => "science",
        launcher_core::server::SoftwareCategory::RustBased => "swords",
    }
}

#[cfg(test)]
mod tests {
    use super::ServerWizard;
    use launcher_core::server::catalog::{SoftwareBuild, SoftwareIndex};
    use launcher_core::server::{Difficulty, JoinPolicy, ServerSoftware};

    fn index(software: ServerSoftware, builds: &[(&str, Option<&str>)]) -> SoftwareIndex {
        SoftwareIndex {
            software: software.slug().to_string(),
            updated_unix: 0,
            builds: builds
                .iter()
                .map(|(mc_version, loader)| SoftwareBuild {
                    version: mc_version.to_string(),
                    mc_version: mc_version.to_string(),
                    loader_version: loader.map(str::to_string),
                    url: "https://x/engine.jar".to_string(),
                    sha256: String::new(),
                    size: 0,
                    filename: "engine.jar".to_string(),
                })
                .collect(),
            loader_versions: Vec::new(),
        }
    }

    #[test]
    fn a_picked_software_lands_on_its_newest_versions() {
        let mut wizard = ServerWizard::default();
        let forge = index(
            ServerSoftware::Forge,
            &[("1.20.1", Some("47.4.0")), ("1.21.4", Some("54.0.1")), ("1.21.4", Some("54.1.0"))],
        );
        wizard.index_loaded(ServerSoftware::Forge, Ok(forge));
        wizard.pick_software(ServerSoftware::Forge);
        assert_eq!(wizard.mc_version, "1.21.4");
        assert_eq!(wizard.loader_version.as_deref(), Some("54.1.0"));
        assert!(wizard.build().is_some());
        wizard.loader_version = None;
        assert!(wizard.build().is_none(), "a modded server needs its modloader");
    }

    #[test]
    fn versions_that_arrive_late_fill_the_open_page() {
        let mut wizard = ServerWizard::default();
        assert!(wizard.build().is_none());
        let vanilla = index(ServerSoftware::Vanilla, &[("26.4.1", None)]);
        wizard.index_loaded(ServerSoftware::Vanilla, Ok(vanilla));
        assert_eq!(wizard.mc_version, "26.4.1");
    }

    #[test]
    fn a_software_without_versions_never_keeps_the_last_ones() {
        let mut wizard = ServerWizard::default();
        let vanilla = index(ServerSoftware::Vanilla, &[("26.4.1", None)]);
        wizard.index_loaded(ServerSoftware::Vanilla, Ok(vanilla));
        assert_eq!(wizard.mc_version, "26.4.1");
        wizard.pick_software(ServerSoftware::Bedrock);
        assert_eq!(wizard.software, ServerSoftware::Bedrock);
        assert!(wizard.software.unavailable_reason().is_some());
        assert!(wizard.mc_version.is_empty());
        assert!(wizard.loader_version.is_none());
        assert!(wizard.build().is_none());
    }

    #[test]
    fn switching_categories_picks_an_available_default() {
        use launcher_core::server::SoftwareCategory;

        let mut wizard = ServerWizard::default();
        let forge = index(ServerSoftware::Forge, &[("1.21.4", Some("54.1.0"))]);
        wizard.index_loaded(ServerSoftware::Forge, Ok(forge));
        wizard.pick_category(SoftwareCategory::Modded);
        assert_eq!(wizard.category, SoftwareCategory::Modded);
        assert_eq!(wizard.software, ServerSoftware::Forge);
        assert_eq!(wizard.mc_version, "1.21.4");
        assert_eq!(wizard.loader_version.as_deref(), Some("54.1.0"));

        // Switching to a loader-less family clears the modloader answer.
        let paper = index(ServerSoftware::Paper, &[("1.21.4", None)]);
        wizard.index_loaded(ServerSoftware::Paper, Ok(paper));
        wizard.pick_category(SoftwareCategory::OptimizedPlugin);
        assert_eq!(wizard.software, ServerSoftware::Paper);
        assert_eq!(wizard.mc_version, "1.21.4");
        assert!(wizard.loader_version.is_none());
        assert!(wizard.build().is_some());

        // A category whose index has not arrived yet waits for it to fill.
        wizard.pick_category(SoftwareCategory::Hybrid);
        assert_eq!(wizard.software, ServerSoftware::Arclight);
        assert!(wizard.mc_version.is_empty());
        assert!(wizard.build().is_none());
        let arclight = index(
            ServerSoftware::Arclight,
            &[("1.21.1", Some("neoforge-1.0.1"))],
        );
        wizard.index_loaded(ServerSoftware::Arclight, Ok(arclight));
        assert_eq!(wizard.mc_version, "1.21.1");
        assert_eq!(wizard.loader_version.as_deref(), Some("neoforge-1.0.1"));
        assert!(wizard.build().is_some());
    }

    #[test]
    fn answers_the_software_cannot_honour_are_dropped() {
        let mut wizard = ServerWizard {
            difficulty: Difficulty::Hardcore,
            world_existing: true,
            ..Default::default()
        };
        wizard.pick_software(ServerSoftware::Steel);
        assert_eq!(wizard.difficulty, Difficulty::Hard);
        assert_eq!(wizard.join, JoinPolicy::Everyone);
        assert!(!wizard.world_existing);
    }
}
