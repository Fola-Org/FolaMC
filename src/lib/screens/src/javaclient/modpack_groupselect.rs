//! **modpack_groupselect** — the Instance Group Select, its own component.
//!
//! The "Choose a destination" dialog (plan §3.1): every existing group,
//! the always-present **No group**, and **Create new group** — the
//! selected destination is clearly marked before confirming. It used to
//! live inside `dialogs`; it now owns its state (`ModpackGroupSelect`),
//! its rows and its whole render, so the flow that needs a group pick
//! (create-instance, Modrinth pack install, modpack upload) opens one
//! component instead of reaching into dialog state.
//!
//! Confirming resolves the group (creating the new one when asked),
//! creates the instance inside it on the background executor, then hands
//! off exactly like the old direct path — the custom flow runs the
//! prepare steps; the modpack flow reports the install.

use gpui_kit::component::input::InputState;

use super::dialogs::{hover_text_button, stagger_in, status_line};
use super::*;
use crate::launcher::java::instances::{self, InstanceConfig};

/// A fully-configured instance creation waiting for its destination
/// group (plan §3.1). `modpack` is Some for the "Upload modpack" flow
/// (the .mrpack path); the custom-setup flow instead runs the prepare
/// steps once the destination is confirmed.
#[derive(Clone, Debug)]
pub(super) struct DestinationPending {
    pub cfg: InstanceConfig,
    pub modpack: Option<PathBuf>,
}

/// The Instance Group Select component's state (plan §3.1): the group —
/// or No group — a new instance is created in, chosen before completing
/// creation.
#[derive(Default)]
pub(super) struct ModpackGroupSelect {
    /// The dialog is mounted.
    pub open: bool,
    /// The fully-configured instance waiting for its destination (the
    /// custom-setup flow or an uploaded modpack).
    pub pending: Option<DestinationPending>,
    /// The selected destination: Some(group), or None = No group.
    pub group: Option<String>,
    /// True while the "Create new group" option is selected.
    pub new_group: bool,
    pub new_group_input: Option<Entity<InputState>>,
    /// Inline validation (empty / invalid / duplicate group names).
    pub error: Option<String>,
}

impl ModpackGroupSelect {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Open for the pending instance — defaults to No group. Works with
    /// zero groups (Create new group and No group are always offered).
    pub(super) fn open_for(&mut self, pending: DestinationPending) {
        self.open = true;
        self.pending = Some(pending);
        self.group = None;
        self.new_group = false;
        self.error = None;
    }

    /// Cancel — the pending creation is dropped and the create dialog
    /// (still open underneath) comes back.
    pub(super) fn close(&mut self) {
        self.open = false;
        self.pending = None;
        self.error = None;
    }

    /// The instance the pending creation configures ("the new instance"
    /// when nothing is pending yet).
    pub(super) fn pending_name(&self) -> String {
        self.pending
            .as_ref()
            .map(|p| p.cfg.name.clone())
            .unwrap_or_else(|| "the new instance".to_string())
    }
}

impl JavaClientView {
    /// Show the Instance Group Select for the pending instance (defaults
    /// to No group; zero groups work — Create new group and No group are
    /// always offered). The pending creation is set by the caller (the
    /// create flow or the pack install) before opening.
    pub(super) fn open_destination_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialogs.group_select.open = true;
        self.dialogs.group_select.group = None;
        self.dialogs.group_select.new_group = false;
        self.dialogs.group_select.error = None;
        cx.notify();
    }

    /// Cancel the group select — the pending creation is dropped and the
    /// create dialog (still open underneath) comes back.
    fn close_destination_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialogs.group_select.close();
        cx.notify();
    }

    /// Pick an existing group (None = No group) as the destination.
    fn select_destination_group(&mut self, group: Option<String>, cx: &mut Context<Self>) {
        self.dialogs.group_select.group = group;
        self.dialogs.group_select.new_group = false;
        self.dialogs.group_select.error = None;
        cx.notify();
    }

    /// Switch to the "Create new group" destination (reveals the name
    /// input); picking any other option switches back out of it.
    fn toggle_destination_new_group(&mut self, cx: &mut Context<Self>) {
        self.dialogs.group_select.new_group = !self.dialogs.group_select.new_group;
        self.dialogs.group_select.error = None;
        cx.notify();
    }

    /// Validate a new group name against the launcher's naming rules:
    /// non-empty, no path separators, no parent hops, no duplicate folder.
    fn validate_destination_group_name(
        &self,
        name: &str,
        existing: &[String],
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a group name".into());
        }
        if name.contains("..") || name.contains('/') || name.contains('\\') {
            return Err("Group names cannot contain / \\ or ..".into());
        }
        if existing.iter().any(|g| g == name) {
            return Err(format!("Group {name} already exists"));
        }
        if let Ok(base) = crate::launcher::config::java_instances_dir() {
            if base.join(name).exists() {
                return Err(format!("{name} already exists in instances/"));
            }
        }
        Ok(())
    }

    /// Confirm the destination: resolve the group (creating the new one
    /// when asked), create the instance inside it on the background
    /// executor, then hand off exactly like the old direct path — the
    /// custom flow runs the prepare steps; the modpack flow reports the
    /// install.
    fn submit_destination(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.dialogs.group_select.pending.clone() else {
            self.close_destination_dialog(cx);
            return;
        };
        let mut group = self.dialogs.group_select.group.clone();
        if self.dialogs.group_select.new_group {
            let existing = preparing::group_folders(&self.instances_layout);
            let typed = self
                .dialogs
                .group_select
                .new_group_input
                .as_ref()
                .map(|i| i.read(cx).value().trim().to_string())
                .unwrap_or_default();
            if let Err(msg) = self.validate_destination_group_name(&typed, &existing) {
                self.dialogs.group_select.error = Some(msg);
                cx.notify();
                return;
            }
            // Create the group folder + its persisted order entry, then
            // place the instance inside it.
            if let Ok(base) = crate::launcher::config::java_instances_dir() {
                let dir = base.join(&typed);
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    self.dialogs.group_select.error =
                        Some(format!("Could not create group {typed}: {e}"));
                    cx.notify();
                    return;
                }
            }
            let mut lay = self.instances_layout.clone();
            crate::launcher::java::layout::add_group_named(&mut lay, &typed);
            let _ = crate::launcher::java::layout::save(&lay);
            self.instances_layout = lay;
            group = Some(typed);
        }
        let cfg = pending.cfg.clone();
        let loader_label = cfg.loader.clone();
        let loader_version = cfg.loader_version.clone();
        let version = cfg.game_version.clone();
        let name = cfg.name.clone();
        let modpack = pending.modpack.clone();
        // perf/4: create on the background executor; show busy state
        // instead of freezing the frame.
        self.dialogs.creating = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { instances::create_java_instance_in_group(&cfg, group.as_deref()) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.creating = false;
                match result {
                    Ok(rel) => {
                        tracing::info!("Created instance '{}' at instances/{}", name, rel);
                        this.dialogs.group_select.close();
                        this.close_create_dialog(cx);
                        this.refresh_instances();
                        match modpack {
                            Some(pack_path) => {
                                // The real install: pack content first (the
                                // "Installing …" dialog), then the game
                                // parts' prepare flow takes over inside it.
                                this.start_modpack_install(&rel, &name, pack_path, cx);
                            }
                            None => {
                                this.set_notice(format!("Created instance {name}"), false, cx);
                                // The prepare flow takes over: the
                                // "Preparing …" dialog downloads the game's
                                // parts, then the Java picker finalizes.
                                let loader = crate::launcher::java::loaders::LoaderKind::from_label(
                                    &loader_label,
                                );
                                if loader == crate::launcher::java::loaders::LoaderKind::Vanilla {
                                    this.start_vanilla_prepare(rel, version.clone(), cx);
                                } else {
                                    this.start_modded_prepare(
                                        rel,
                                        loader,
                                        loader_version.clone(),
                                        version.clone(),
                                        cx,
                                    );
                                }
                            }
                        }
                    }
                    Err(e) => {
                        tracing::error!("Failed to create instance: {e}");
                        this.dialogs.group_select.error =
                            Some(format!("Could not create instance: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_destination_group_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if self.dialogs.group_select.new_group_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            self.dialogs.group_select.new_group_input = Some(input);
        }
        self.dialogs.group_select.new_group_input.clone().unwrap()
    }

    /// The Instance Group Select dialog (§3.1): every existing group, the
    /// always-present **No group**, and **Create new group** — the
    /// selected destination is clearly marked before confirming.
    pub(super) fn render_modpack_groupselect(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let groups = preparing::group_folders(&self.instances_layout);
        let selected = self.dialogs.group_select.group.clone();
        let new_group = self.dialogs.group_select.new_group;
        let error = self.dialogs.group_select.error.clone();
        let creating = self.dialogs.creating;
        let pending_name = self.dialogs.group_select.pending_name();

        // The M3 lists-spec column: own-container rows + the 4px sliver.
        let mut rows = m3_list();
        let mut row_idx = 0usize;

        // Every existing group (each row slides in 45ms after the last —
        // the group-selection list animates like every other page).
        for group in &groups {
            let members = self
                .instance_tiles
                .iter()
                .filter(|t| t.group.as_deref() == Some(group.as_str()))
                .count();
            let is_sel = !new_group && selected.as_deref() == Some(group.as_str());
            let g = group.clone();
            let card = MaterialCard::new(
                SharedString::from(format!("java-dest-group-{group}").leak()),
                CardVariant::Filled,
            )
            .rounded(radius(R_LIST))
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.select_destination_group(Some(g.clone()), cx);
                    });
                }
            })
            .child(destination_row_body(
                "folder",
                group.clone(),
                format!("{members} instance(s) — a group folder under instances/"),
                is_sel,
            ));
            rows = rows.child(stagger_in(
                SharedString::from(format!("java-dest-row-{group}").leak()),
                45 * row_idx as u64,
                card,
            ));
            row_idx += 1;
        }

        // No group — always offered, even with zero groups.
        let no_group_sel = !new_group && selected.is_none();
        let no_group_card = MaterialCard::new("java-dest-nogroup", CardVariant::Filled)
            .rounded(radius(R_LIST))
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.select_destination_group(None, cx);
                    });
                }
            })
            .child(destination_row_body(
                "folder_off",
                "No group".to_string(),
                "Place the instance at the top level, outside any group".to_string(),
                no_group_sel,
            ));
        rows = rows.child(stagger_in(
            "java-dest-row-nogroup",
            45 * row_idx as u64,
            no_group_card,
        ));
        row_idx += 1;

        // Create new group — reveals the name input when selected.
        let new_group_sel = new_group;
        let new_group_card = MaterialCard::new("java-dest-newgroup", CardVariant::Filled)
            .rounded(radius(R_LIST))
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.toggle_destination_new_group(cx);
                    });
                }
            })
            .child(destination_row_body(
                "create_new_folder",
                "Create new group".to_string(),
                "Make a new group folder and put the instance in it".to_string(),
                new_group_sel,
            ));
        rows = rows.child(stagger_in(
            "java-dest-row-newgroup",
            45 * row_idx as u64,
            new_group_card,
        ));

        if new_group {
            let input = self.ensure_destination_group_input(window, cx);
            let field = TextField::new("java-dest-new-group-input", &input)
                .label("Group name")
                .w_full()
                .variant(TextFieldVariant::Outlined)
                .shape(TextFieldShape::Rounded);
            rows = rows.child(field);
        }
        if let Some(error) = error {
            if let Some(line) = status_line(Some(error), true) {
                rows = rows.child(line);
            }
        }

        let mut dialog = MaterialDialog::new("java-modpack-groupselect")
            .size(DialogSize::Medium)
            .width(460.0)
            // Picture 5's 'Size': on a narrow window the 560dp basic
            // dialog swallowed nearly the whole surface — the destination
            // menu now never grows past the window less its margins.
            .max_width(f32::from(window.bounds().size.width) - 48.0)
            .headline("Choose a destination")
            .animation(DialogAnimation::SlideUp)
            .modal(self.dialogs.group_select.open)
            .content(
                dialog_content(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rem(12.0))
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!(
                                    "Where should {pending_name} live? You can move it later by dragging its tile."
                                )),
                        )
                        .child(rows),
                ),
            )
            .action(
                hover_text_button(
                    material_button("java-dest-cancel", ButtonVariant::Text)
                        .child("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_destination_dialog(cx);
                        })),
                ),
            )
            .action(
                material_button("java-dest-create", ButtonVariant::Filled)
                    .icon(button_icon(if new_group {
                        "create_new_folder"
                    } else {
                        "add"
                    }))
                    .child(if new_group { "Create group + instance" } else { "Create instance" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_destination(cx);
                    })),
            )
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.dialogs.creating {
                            this.close_destination_dialog(cx);
                        }
                    });
                }
            })
            // While "Creating..." is in flight the scrim stays locked: a
            // stray click outside the dialog must not abort a running
            // creation (same progress-preservation rule as preparing).
            .dismiss_on_scrim(!creating);
        if creating {
            dialog = dialog.action(
                material_button("java-dest-busy", ButtonVariant::Tonal)
                    .icon(button_icon("progress_activity"))
                    .child("Creating..."),
            );
        }
        dialog
    }
}

/// One destination-option row body (§3.1): a leading icon badge, the
/// title + supporting line, and a clear selected/unselected radio glyph
/// so the chosen destination is obvious before confirming.
fn destination_row_body(
    symbol_name: &'static str,
    title: String,
    subtitle: String,
    selected: bool,
) -> Div {
    // The selection mark pops in whenever it flips (the animation id
    // changes with the state, so the old mark unmounts and the new
    // one runs its entrance once).
    let mark_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(200)).with_easing(
        folamc_ui_kit::xml::motion::easing(folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_EFFECTS),
    );
    div()
        .w_full()
        // The lists-spec's two-line row anatomy: 16dp leading/trailing
        // padding, 16dp between the leading badge and the text block —
        // and 12dp ABOVE AND BELOW the content (picture 5's 'Size': the
        // 34dp badge and the two text lines used to fill the row edge
        // to edge, with ~1.5dp of air, so every row read as crammed).
        .px(sp(SP_4))
        .py(sp(SP_3))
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
                    symbol_name,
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
                            .child(title),
                    ),
                )
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .with_animation(
                    SharedString::from(if selected {
                        "java-dest-mark-on"
                    } else {
                        "java-dest-mark-off"
                    }),
                    mark_anim,
                    |el, d| {
                        let t = d.clamp(0.0, 1.0);
                        el.opacity(t).mt(px(2.0 * (1.0 - t)))
                    },
                )
                .child(role_icon(
                    if selected {
                        "check_circle"
                    } else {
                        "radio_button_unchecked"
                    },
                    20.0,
                    if selected {
                        ColorRole::PRIMARY
                    } else {
                        ColorRole::OUTLINE
                    },
                )),
        )
}
