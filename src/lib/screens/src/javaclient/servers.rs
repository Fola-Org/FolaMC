//! The Server tab — the hosting panel's landing page plus the
//! create-server wizard (pages in `servers_wizard.rs` follow in their own
//! parts) and the hosting menu.
//!
//! The tab has the same page anatomy as Home/Instances: a headline row
//! (title + support line) over the content. Empty: a centered "Create
//! server" hero card. With hosts: server cards with an Instances-style
//! stagger entrance. The wizard is a `MaterialDialog` with the same shell
//! as Create instance.

use gpui_kit::component::input::InputState;

use super::*;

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
    /// The loaded version indexes, per software (filled on open).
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
            indexes: Vec::new(),
        }
    }
}

impl ServerWizard {
    /// The exact build the current picks resolve to, if the index has it.
    pub fn build(&self) -> Option<&launcher_core::server::catalog::SoftwareBuild> {
        let (_, index) = self.indexes.iter().find(|(s, _)| *s == self.software)?;
        if self.mc_version.is_empty() {
            return None;
        }
        index.find(&self.mc_version, self.loader_version.as_deref())
    }

}

/// The creation worker's messages to the UI.
enum CreateMsg {
    Progress(u64, u64),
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
}

impl JavaClientView {
    /// Reload the Server tab's host list from disk.
    pub(super) fn reload_server_hosts(&mut self, cx: &mut Context<Self>) {
        self.server_hosts = launcher_core::server::host::list().unwrap_or_default();
        cx.notify();
    }

    /// Open the create-server wizard on the Software Select page.
    pub(super) fn open_server_wizard(&mut self, cx: &mut Context<Self>) {
        let mut wizard = ServerWizard::default();
        // Warm the indexes for every software so the version pickers
        // have data the moment a card is picked.
        let channel = self.update_channel();
        wizard.indexes = launcher_core::server::ServerSoftware::ALL
            .iter()
            .filter_map(|software| {
                launcher_core::server::catalog::load_index(*software, channel)
                    .ok()
                    .map(|index| (*software, index))
            })
            .collect();
        // Land on the first category that actually has an index, so the
        // wizard never opens on an empty page.
        if let Some((software, _)) = wizard.indexes.first() {
            wizard.software = *software;
            wizard.category = software.category();
        }
        self.server_wizard = Some(wizard);
        cx.notify();
    }

    /// Close the wizard.
    pub(super) fn close_server_wizard(&mut self, cx: &mut Context<Self>) {
        self.server_wizard = None;
        cx.notify();
    }

    /// The Server tab.
    pub(super) fn render_servers_tab(&mut self, now_ms: f64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            .child(
                material_button("java-servers-create", ButtonVariant::Tonal)
                    .icon(button_icon("add"))
                    .child("Create server")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_server_wizard(cx);
                    })),
            );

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
                        .px(px(56.0))
                        .py(px(48.0))
                        .rounded(px(32.0))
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
                                .max_w(px(420.0))
                                .child(
                                    "Pick the software, name the server, and FolaMC writes the \
                                     host folder — the engine jar is downloaded once and shared.",
                                ),
                        )
                        .child(
                            material_button("java-servers-empty-create", ButtonVariant::Filled)
                                .icon(button_icon("add"))
                                .child("Create server")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_server_wizard(cx);
                                })),
                        ),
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

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .pl(rem(4.0))
            .child(header)
            .child(body)
            .when(self.server_wizard.is_some(), |col| {
                col.child(self.render_server_wizard(window, cx))
            })
            .child(self.render_server_creating(now_ms, cx))
            .into_any_element()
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
        let server = launcher_core::server::ServerSoftware::Vanilla;
        let _ = server;
        div()
            .id(format!("java-server-card-{}", host.name))
            .w(px(304.0))
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .p(px(20.0))
            .rounded(px(24.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .cursor_pointer()
            .opacity((0.25 + 0.75 * stagger).clamp(0.0, 1.0))
            .mt(px(14.0 * (1.0 - stagger)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_server_host(&name, cx);
            }))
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
                            .size(px(10.0))
                            .rounded_full()
                            .bg(color(ColorRole::PRIMARY)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(6.0))
                    .child(
                        div()
                            .px(rem(8.0))
                            .py(rem(2.0))
                            .rounded(px(8.0))
                            .bg(color(ColorRole::SECONDARY_CONTAINER))
                            .child(
                                m3_type(div(), TypeRole::LabelSmall)
                                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                    .child(host.software.label()),
                            ),
                    )
                    .child(
                        div()
                            .px(rem(8.0))
                            .py(rem(2.0))
                            .rounded(px(8.0))
                            .bg(color(ColorRole::SECONDARY_CONTAINER))
                            .child(
                                m3_type(div(), TypeRole::LabelSmall)
                                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                    .child(host.mc_version.clone()),
                            ),
                    ),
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
                .map(|w| w.build().is_some())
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
                .action(create.on_click(cx.listener(|this, _, _, cx| {
                    this.submit_server_create(cx);
                })));
        }

        // Frosty Glass wears the wizard too (the create dialog's shape).
        let frosty_on = self.settings.data.appearance.frosty_glass;
        let frosty_settings = self.settings.data.appearance.frosty.clone();
        let surface: AnyElement = if frosty_on {
            let scheme = gpui_kit_material::theme::scheme().with_role(
                ColorRole::SURFACE_CONTAINER_HIGH,
                gpui_kit_material::color::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                },
            );
            div()
                .relative()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .rounded(px(28.0))
                        .child(self.frost_bg.render(&frosty_settings)),
                )
                .child(Scope::new("java-server-wizard-frost").scheme(scheme).child(dialog))
                .into_any_element()
        } else {
            dialog.into_any_element()
        };

        self.dialog_layer(
            "java-server-wizard",
            surface,
            |this, cx| this.close_server_wizard(cx),
            cx,
        )
    }

    /// Page 0 — Software Select: the category chips, the software cards,
    /// and the Minecraft (+ modloader) version pickers.
    fn render_server_software_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let wizard = self.server_wizard.clone().unwrap_or_default();

        // The category chips.
        let mut chips = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for category in launcher_core::server::SoftwareCategory::ALL {
            let selected = wizard.category == category;
            chips = chips.child(
                FilterChip::new(
                    SharedString::from(
                        format!("java-server-cat-{}", category.label()).leak(),
                    ),
                    category.label(),
                )
                .selected(selected)
                .on_toggle(cx.listener(move |this, _next, _window, cx| {
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.category = category;
                        // Land on the first software of the family that
                        // has an index, so the pickers fill immediately.
                        if let Some((software, _)) = wizard
                            .indexes
                            .iter()
                            .find(|(s, _)| s.category() == category)
                        {
                            wizard.software = *software;
                            wizard.mc_version = String::new();
                            wizard.loader_version = None;
                        }
                    }
                    cx.notify();
                })),
            );
        }

        // The software cards of the picked family.
        let mut cards = div().flex().flex_row().flex_wrap().gap(rem(10.0));
        for software in launcher_core::server::ServerSoftware::ALL
            .into_iter()
            .filter(|s| s.category() == wizard.category)
        {
            let selected = wizard.software == software;
            let has_index = wizard.indexes.iter().any(|(s, _)| *s == software);
            let label = software.label();
            cards = cards.child(
                MaterialCard::new(
                    SharedString::from(format!("java-server-sw-{}", software.slug()).leak()),
                    CardVariant::Filled,
                )
                .selected(selected)
                .rounded(px(16.0))
                .px(rem(14.0))
                .py(rem(10.0))
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.software = software;
                        wizard.mc_version = String::new();
                        wizard.loader_version = None;
                    }
                    cx.notify();
                }))
                .child(
                    div().flex().flex_col().gap(rem(2.0)).child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(label),
                    ).when(!has_index, |col| {
                        col.child(
                            m3_type(div(), TypeRole::LabelSmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Index offline"),
                        )
                    }),
                ),
            );
        }

        // The version pickers for the picked software.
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
            .map(|index| index.loader_versions(&wizard.mc_version))
            .unwrap_or_default();

        // The Minecraft version outlined-select.
        let mc_trigger = material_button("java-server-mc-version", ButtonVariant::Outlined)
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
                            .child(if wizard.mc_version.is_empty() {
                                "Minecraft version".to_string()
                            } else {
                                wizard.mc_version.clone()
                            }),
                    )
                    .child(button_icon("expand_more")),
            );
        let mc_menu = MaterialMenu::new("java-server-mc-version-menu")
            .max_height(320.0)
            .items(mc_versions.iter().take(60).map(|version| {
                let picked = version.clone();
                let selected = picked == wizard.mc_version;
                MaterialMenuItem::new(picked.clone())
                    .selected(selected)
                    .leading(button_icon("deployed_code"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(wizard) = this.server_wizard.as_mut() {
                            wizard.mc_version = picked.clone();
                            wizard.loader_version = None;
                        }
                        cx.notify();
                    }))
            }));
        let mc_popup = MenuPopup::new("java-server-mc-version-popup", mc_trigger, mc_menu)
            .anchor(Anchor::BottomRight)
            .open(self.open_menu == Some("java-server-mc-version-popup"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.set_menu_open("java-server-mc-version-popup", *open, cx);
            }));

        // The modloader version outlined-select (Modded/Hybrid only).
        let loader_section = if wizard.software.takes_loader() {
            let lv_trigger = material_button("java-server-loader-version", ButtonVariant::Outlined)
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
                                .child(wizard.loader_version.clone().unwrap_or_else(|| {
                                    "Modloader version".to_string()
                                })),
                        )
                        .child(button_icon("expand_more")),
                );
            let lv_menu = MaterialMenu::new("java-server-loader-version-menu")
                .max_height(320.0)
                .items(loader_versions.iter().take(60).map(|version| {
                    let picked = version.clone();
                    let selected = Some(picked.clone()) == wizard.loader_version;
                    MaterialMenuItem::new(picked.clone())
                        .selected(selected)
                        .leading(button_icon("extension"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(wizard) = this.server_wizard.as_mut() {
                                wizard.loader_version = Some(picked.clone());
                            }
                            cx.notify();
                        }))
                }));
            let lv_popup = MenuPopup::new("java-server-loader-version-popup", lv_trigger, lv_menu)
                .anchor(Anchor::BottomRight)
                .open(self.open_menu == Some("java-server-loader-version-popup"))
                .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                    this.set_menu_open("java-server-loader-version-popup", *open, cx);
                }));
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child("Modloader version"),
                )
                .child(lv_popup)
                .into_any_element()
        } else {
            div().into_any_element()
        };

        let index_hint = if index.is_some() {
            None
        } else {
            Some(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .child("The version index for this software is unavailable — check your connection and reopen the wizard."),
            )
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
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("Minecraft version"),
            )
            .child(mc_popup)
            .child(loader_section)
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
        ).child(
            FilterChip::new("java-server-world-existing", "Existing World")
                .selected(wizard.world_existing)
                .on_toggle(cx.listener(|this, _next, _window, cx| {
                    if let Some(wizard) = this.server_wizard.as_mut() {
                        wizard.world_existing = true;
                    }
                    cx.notify();
                })),
        );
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
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(paths))) = receiver.await {
                                        if let Some(path) = paths.into_iter().next() {
                                            let _ = this.update(cx, |this, cx| {
                                                if let Some(wizard) = this.server_wizard.as_mut() {
                                                    wizard.world_source = path.display().to_string();
                                                }
                                                cx.notify();
                                            });
                                        }
                                    }
                                })
                                .detach();
                                let _ = (this, window);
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
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Read the Minecraft EULA at https://aka.ms/MinecraftEULA"),
                    ),
            )
            .into_any_element()
    }

    /// Create the host: validate, ensure the shared engine, write the
    /// host folder, refresh the list, land a toast. (The animated
    /// background pipeline — the wavy progress sheet — lands in the
    /// creation-flow part; this is the direct path it replaces.)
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
        let Some(build) = wizard.build().cloned() else {
            self.set_notice(
                "Server not created — pick the software and a Minecraft version first.",
                true,
                cx,
            );
            return;
        };
        let host = launcher_core::server::ServerHost {
            name,
            software: wizard.software,
            mc_version: wizard.mc_version.clone(),
            loader_version: wizard.loader_version.clone(),
            motd: wizard.motd.clone(),
            world: if wizard.world_existing {
                launcher_core::server::WorldChoice::Existing {
                    source: wizard.world_source.clone(),
                }
            } else {
                launcher_core::server::WorldChoice::New
            },
            seed: wizard.seed.clone(),
            game_mode: wizard.game_mode,
            difficulty: wizard.difficulty,
            join: wizard.join,
            offline_accounts: wizard.offline_accounts,
            eula_accepted: true,
            created_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            engine_version: build.version.clone(),
            engine_file: if build.filename.trim().is_empty() {
                build
                    .url
                    .rsplit('/')
                    .find(|s| !s.is_empty())
                    .unwrap_or("server.jar")
                    .to_string()
            } else {
                build.filename.clone()
            },
        };
        // The shared store + the host write run off the UI thread; the
        // tab shows the wavy progress sheet while they work.
        let software = wizard.software;
        let mc_version = wizard.mc_version.clone();
        let label = software.label();
        let (tx, rx) = std::sync::mpsc::channel::<CreateMsg>();
        std::thread::spawn(move || {
            let mut progress = |downloaded: u64, total: u64| {
                let _ = tx.send(CreateMsg::Progress(downloaded, total));
            };
            if let Err(err) = launcher_core::server::store::ensure(software, &build, &mut progress) {
                let _ = tx.send(CreateMsg::Done(Err(err.to_string())));
                return;
            }
            let outcome = launcher_core::server::host::create(&host)
                .map(|_| ())
                .map_err(|err| err.to_string());
            let _ = tx.send(CreateMsg::Done(outcome));
        });
        self.server_creating = Some(Creating {
            line: format!("Preparing {label} {mc_version}…"),
            downloaded: 0,
            total: 0,
        });
        self.close_server_wizard(cx);

        // Poll the worker from the UI: progress updates the sheet, Done
        // refreshes the list and lands the toast.
        let was_label = label.to_string();
        let was_mc = mc_version.clone();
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
                                this.reload_server_hosts(cx);
                                this.set_notice(
                                    format!("Server created — {was_label} {was_mc}"),
                                    false,
                                    cx,
                                );
                            }
                            Err(err) => {
                                this.set_notice(format!("Server not created — {err}"), true, cx);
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
                SharedString::from(format!("{id_prefix}-{idx}").leak()),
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

// ─── The hosting detail (basic shell — the full hosting menu follows) ──────

impl JavaClientView {
    /// Open a server card's hosting view.
    pub(super) fn open_server_host(&mut self, name: &str, cx: &mut Context<Self>) {
        self.open_server = Some(name.to_string());
        cx.notify();
    }

    /// Back to the server list.
    pub(super) fn close_server_host(&mut self, cx: &mut Context<Self>) {
        self.open_server = None;
        cx.notify();
    }

    /// The open server's view — the hosting menu's shell with the
    /// Overview facts (Console / Files / Settings land in the hosting
    /// menu part).
    pub(super) fn render_server_host_view(&mut self, now_ms: f64, cx: &mut Context<Self>) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        let name = self.open_server.clone().unwrap_or_default();
        let host = launcher_core::server::host::load(&name).ok();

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
            );

        let body: AnyElement = match host {
            Some(host) => {
                let facts = [
                    ("Software", host.software.label().to_string()),
                    ("Minecraft", host.mc_version.clone()),
                    (
                        "Modloader",
                        host.loader_version.clone().unwrap_or_else(|| "—".to_string()),
                    ),
                    ("World", match &host.world {
                        launcher_core::server::WorldChoice::New => "New world".to_string(),
                        launcher_core::server::WorldChoice::Existing { source } => {
                            format!("Copied from {source}")
                        }
                    }),
                    ("Game mode", host.game_mode.label().to_string()),
                    ("Difficulty", host.difficulty.label().to_string()),
                    ("Who can join", host.join.label().to_string()),
                    (
                        "Offline accounts",
                        if host.offline_accounts { "Allowed".to_string() } else { "Blocked".to_string() },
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
                            .rounded(px(16.0))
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
                    .id("java-server-host-facts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(list)
                    .into_any_element()
            }
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    m3_type(div(), TypeRole::BodyLarge)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("This server's manifest could not be read."),
                )
                .into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .pl(rem(4.0))
            .child(header)
            .child(body)
            .into_any_element()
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
            format!("{} · the engine is downloaded once and shared", mib(creating.downloaded))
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
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .p(px(28.0))
                    .rounded(px(28.0))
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
