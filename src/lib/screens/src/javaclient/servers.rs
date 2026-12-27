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
    /// The hosting Settings tab's MOTD editor.
    pub settings_motd: Option<Entity<InputState>>,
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
        // The inputs re-seed from the next wizard's defaults — a stale
        // field must never leak into a fresh wizard.
        self.server_inputs = Default::default();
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
            // The Instances page's own rails — same page padding everywhere.
            .px(rem(28.0))
            .pt(rem(20.0))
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
        // The kit caps the dialog surface but leaves content padding to
        // the caller — every other dialog wears `dialog_content`'s side
        // rails, and so does this one (the wizard used to sit flush
        // against the dialog's left and right edges).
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
                                    wizard.category = category;
                                    // Land on the first software of the
                                    // family that has an index, so the
                                    // pickers fill immediately.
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
            .map(|index| index.loader_versions_for_picker(&wizard.mc_version))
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
            (None, Some(live)) => Some(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .child(format!(
                        "{live} is not answering and no cached index exists — check the connection and reopen the wizard."
                    )),
            ),
            (None, None) => Some(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("No verified direct source yet — this software waits for its index on FolaAssets."),
            ),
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

        // Everything below runs off the UI thread: pin the exact engine
        // artifact (a live source lists versions with an empty URL —
        // resolve_build pins it here, one request), ensure the shared
        // store, then write the host folder with the PINNED file name.
        let software = wizard.software;
        let mc_version = wizard.mc_version.clone();
        let label = software.label();
        let was_label = label.to_string();
        let was_mc = mc_version.clone();
        let sheet_line = format!("Preparing {label} {mc_version}…");
        let (tx, rx) = std::sync::mpsc::channel::<CreateMsg>();
        std::thread::spawn(move || {
            let pinned = if index_build.url.trim().is_empty() {
                launcher_core::server::sources::resolve_build(
                    software,
                    &index_build.mc_version,
                    index_build.loader_version.as_deref(),
                )
            } else {
                Ok(index_build.clone())
            };
            let build = match pinned {
                Ok(build) => build,
                Err(err) => {
                    let _ = tx.send(CreateMsg::Done(Err(err.to_string())));
                    return;
                }
            };
            let mut progress = |downloaded: u64, total: u64| {
                let _ = tx.send(CreateMsg::Progress(downloaded, total));
            };
            if let Err(err) = launcher_core::server::store::ensure(software, &build, &mut progress) {
                let _ = tx.send(CreateMsg::Done(Err(err.to_string())));
                return;
            }
            let host = launcher_core::server::ServerHost {
                name,
                software,
                mc_version,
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
                engine_file: build.filename.clone(),
            };
            let outcome = launcher_core::server::host::create(&host)
                .map(|_| ())
                .map_err(|err| err.to_string());
            let _ = tx.send(CreateMsg::Done(outcome));
        });
        self.server_creating = Some(Creating {
            line: sheet_line,
            downloaded: 0,
            total: 0,
        });
        self.close_server_wizard(cx);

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

// ─── The hosting menu ──────────────────────────────────────────────────────

/// A running server process + its tailed output.
pub(super) struct ServerProc {
    pub child: std::process::Child,
    pub logs: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// The host this process belongs to.
    pub host: String,
}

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

    /// Start the open host's engine — the SHARED jar, run in the host's
    /// own folder so the world and properties land there.
    pub(super) fn start_server(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.open_server.clone() else {
            return;
        };
        if self.server_proc.is_some() {
            self.set_notice("The server is already running.", true, cx);
            return;
        }
        let Ok(host) = launcher_core::server::host::load(&name) else {
            self.set_notice("The server's manifest could not be read.", true, cx);
            return;
        };
        let Ok(host_path) = launcher_core::server::host_dir(&name) else {
            self.set_notice("The server's folder could not be resolved.", true, cx);
            return;
        };
        let engine = launcher_core::server::store::engine_path(
            host.software,
            &host.engine_version,
            &host.engine_file,
        );
        let Ok(engine) = engine else {
            self.set_notice("The shared engine could not be resolved.", true, cx);
            return;
        };
        if !engine.is_file() {
            self.set_notice(
                "The shared engine is missing — recreate the server to download it.",
                true,
                cx,
            );
            return;
        }

        let mut command = if host.software.java_based() {
            let Some((java, _major, _label)) =
                crate::launcher::java::javamanager::detect_any_java()
            else {
                self.set_notice("No Java runtime found — install one in Settings.", true, cx);
                return;
            };
            let mut command = std::process::Command::new(java);
            command.arg("-Xms1G").arg("-Xmx2G").arg("-jar").arg(&engine).arg("nogui");
            command
        } else {
            let mut command = std::process::Command::new(&engine);
            command.arg("nogui");
            command
        };
        command
            .current_dir(&host_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .stdin(std::process::Stdio::null());

        match command.spawn() {
            Ok(mut child) => {
                let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                // Every tailed line lands in the console's own format:
                // [07:33:55] [SERVER] : message (the log format the user
                // showed), stdout and stderr alike.
                let stamp_line = |line: String| {
                    format!(
                        "[{}] [SERVER] : {line}",
                        chrono::Local::now().format("%H:%M:%S")
                    )
                };
                if let Some(stdout) = child.stdout.take() {
                    let logs = logs.clone();
                    std::thread::spawn(move || {
                        use std::io::BufRead;
                        let reader = std::io::BufReader::new(stdout);
                        for line in reader.lines().map_while(Result::ok) {
                            let mut buffer = logs.lock().unwrap();
                            if buffer.len() > 500 {
                                buffer.remove(0);
                            }
                            buffer.push(stamp_line(line));
                        }
                    });
                }
                if let Some(stderr) = child.stderr.take() {
                    let logs = logs.clone();
                    std::thread::spawn(move || {
                        use std::io::BufRead;
                        let reader = std::io::BufReader::new(stderr);
                        for line in reader.lines().map_while(Result::ok) {
                            let mut buffer = logs.lock().unwrap();
                            if buffer.len() > 500 {
                                buffer.remove(0);
                            }
                            buffer.push(stamp_line(line));
                        }
                    });
                }
                self.server_proc = Some(ServerProc {
                    child,
                    logs,
                    host: name.clone(),
                });
                self.server_host_tab = 1;
                self.set_notice(format!("Started — {name}"), false, cx);
            }
            Err(err) => {
                self.set_notice(format!("The server did not start — {err}"), true, cx);
            }
        }
    }

    /// Stop the running server process.
    pub(super) fn stop_server(&mut self, cx: &mut Context<Self>) {
        let Some(mut proc) = self.server_proc.take() else {
            return;
        };
        let name = proc.host.clone();
        let _ = proc.child.kill();
        let _ = proc.child.wait();
        self.set_notice(format!("Stopped — {name}"), false, cx);
    }

    /// Save the Settings tab's edits: rewrite the manifest and the
    /// properties file from the edited host.
    pub(super) fn save_server_settings(&mut self, edited: launcher_core::server::ServerHost, cx: &mut Context<Self>) {
        let name = edited.name.clone();
        let dir = launcher_core::server::host_dir(&name);
        let Ok(dir) = dir else {
            self.set_notice("The server's folder could not be resolved.", true, cx);
            return;
        };
        let manifest = dir.join(launcher_core::server::host::HOST_MANIFEST_NAME);
        let write_manifest = serde_json::to_string_pretty(&edited)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(&manifest, text).map_err(|e| e.to_string()));
        let write_props = std::fs::write(
            dir.join("server.properties"),
            launcher_core::server::host::properties_text(&edited),
        )
        .map_err(|e| e.to_string());
        match write_manifest.and(write_props) {
            Ok(()) => {
                self.set_notice(format!("Saved — {name}"), false, cx);
                self.reload_server_hosts(cx);
            }
            Err(err) => {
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
        let running = self
            .server_proc
            .as_ref()
            .map(|proc| proc.host == name)
            .unwrap_or(false);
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
                                .child(if running { "Running" } else { "Stopped" }),
                        ),
                ),
            )
            .child(if running {
                material_button("java-server-stop", ButtonVariant::Filled)
                    .icon(button_icon("stop"))
                    .child("Stop")
                    .on_click(cx.listener(|this, _, _, cx| this.stop_server(cx)))
            } else {
                material_button("java-server-start", ButtonVariant::Filled)
                    .icon(button_icon("play_arrow"))
                    .child("Start")
                    .on_click(cx.listener(|this, _, _, cx| this.start_server(cx)))
            });

        // The hosting navigation — vertical, the Instance menu's theme.
        let mut nav = div().flex().flex_col().gap(rem(4.0));
        for (idx, (label, icon)) in HOST_TABS.iter().enumerate() {
            let selected = idx == active_tab;
            nav = nav.child(
                div()
                    .id(format!("java-server-host-tab-{idx}"))
                    .px(rem(14.0))
                    .py(rem(10.0))
                    .rounded(px(14.0))
                    .cursor_pointer()
                    .bg(if selected {
                        color(ColorRole::SECONDARY_CONTAINER)
                    } else {
                        gpui_kit::rgb(0x000000).alpha(0.0)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.server_host_tab = idx as u8;
                        if idx == 2 {
                            this.refresh_server_files();
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(10.0))
                            .child(role_icon(
                                icon,
                                18.0,
                                if selected {
                                    ColorRole::ON_SECONDARY_CONTAINER
                                } else {
                                    ColorRole::ON_SURFACE_VARIANT
                                },
                            ))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(if selected {
                                        color(ColorRole::ON_SECONDARY_CONTAINER)
                                    } else {
                                        color(ColorRole::ON_SURFACE_VARIANT)
                                    })
                                    .child(label.to_string()),
                            ),
                    ),
            );
        }

        let content = match active_tab {
            0 => self.render_server_overview(&host, cx),
            1 => self.render_server_console(&name, cx),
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
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap(rem(16.0))
                    .child(div().flex().flex_col().child(nav))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(content)),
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
            ("Minecraft", host.mc_version.clone()),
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
            .id("java-server-overview")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(list)
            .into_any_element()
    }

    /// Console — the live server output.
    fn render_server_console(&mut self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let lines: Vec<String> = match self.server_proc.as_ref() {
            Some(proc) if proc.host == name => proc.logs.lock().map(|l| l.clone()).unwrap_or_default(),
            _ => Vec::new(),
        };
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
            let mut col = div().flex().flex_col().gap(px(2.0)).p(rem(12.0));
            for line in lines.iter().rev().take(200).rev() {
                col = col.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(line.clone()),
                );
            }
            div()
                .id("java-server-console")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(col)
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .rounded(px(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .flex()
            .flex_col()
            .child(body)
            .into_any_element()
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
                    .rounded(px(12.0))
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
                div().flex().flex_row().flex_wrap().gap(rem(8.0)).child(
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
                ).child(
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

/// The category's icon for the segmented strip — all catalog-confirmed
/// Material Symbols.
fn category_icon(category: launcher_core::server::SoftwareCategory) -> &'static str {
    match category {
        launcher_core::server::SoftwareCategory::Official => "shield",
        launcher_core::server::SoftwareCategory::Plugin => "extension",
        launcher_core::server::SoftwareCategory::OptimizedPlugin => "bolt",
        launcher_core::server::SoftwareCategory::Modded => "deployed_code",
        launcher_core::server::SoftwareCategory::Hybrid => "science",
        launcher_core::server::SoftwareCategory::RustBased => "swords",
    }
}
