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

use crate::scale::sx;
use gpui_kit::component::input::InputState;

use super::dialogs::{resting_rect, travel_fit_scale, travel_scaled, 
    hover_text_button, stagger_in, status_line, tracked_surface, CreatePage, DIALOG_CORNER,
};
use super::preparing::{container_transform, unseen, Travel};
use super::*;
use crate::launcher::java::instances::InstanceConfig;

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
pub(super) struct ModpackGroupSelect {
    /// The picker is mounted: open, or on its way back into the Create
    /// instance dialog (`closing`). It is the same window as that dialog in
    /// its other shape, so mounted is not the same as visible: while the
    /// window travels, the Create dialog is drawn inside it and its own
    /// layer keeps only the scrim.
    pub open: bool,
    /// Cancel: the window is shrinking back into the Create instance
    /// dialog. The picker keeps what it shows until it has arrived.
    pub closing: bool,
    /// Where the one window is between its two shapes: 0 at the Create
    /// instance dialog's rect, 1 at the picker's, on the bouncy spring.
    pub t: M3Motion,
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
    /// The Horizon modpack to install; it creates its instance itself.
    pub rust_pack: Option<super::rust_packs::PackPlan>,
}

impl ModpackGroupSelect {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            closing: false,
            t: M3Motion::bouncy(0.0, 0.0),
            pending: None,
            group: None,
            new_group: false,
            new_group_input: None,
            error: None,
            rust_pack: None,
        }
    }

    /// Open, with an instance for `engine` — also while it shrinks back:
    /// the Create dialog's state stays consistent until the window is home.
    pub(super) fn is_open_for(&self, engine: Engine) -> bool {
        let pending = self.pending.as_ref().map(|p| p.cfg.engine.as_str());
        self.open && engine::from_settings(pending) == engine
    }

    /// The instance the pending creation configures ("the new instance"
    /// when nothing is pending yet).
    pub(super) fn pending_name(&self) -> String {
        self.pending
            .as_ref()
            .map(|p| p.cfg.name.clone())
            .unwrap_or_else(|| "the new instance".to_string())
    }

    /// Where the one window is while the picker is open for `engine`: the
    /// travel's value (0 at the Create dialog's rect, 1 at the picker's).
    /// The Create dialog's layer reads it for how much of the dialog shows
    /// beneath the picker at rest; whether the window is on the move is
    /// `JavaClientView::destination_travel`.
    pub(super) fn travel_for(&self, engine: Engine) -> Option<f32> {
        self.is_open_for(engine).then_some(self.t.value)
    }

    /// The picker leaves at once — its instance is being created, or the
    /// Create dialog closed under it. The pending creation is dropped and
    /// the travel forgotten: the next opening grows out of the Create
    /// dialog again.
    pub(super) fn close(&mut self, now_ms: f64) {
        self.open = false;
        self.closing = false;
        self.t = M3Motion::bouncy(0.0, now_ms);
        self.pending = None;
        self.rust_pack = None;
        self.error = None;
    }

    /// Cancel — the pending creation is dropped and the one window shrinks
    /// back into the Create instance dialog. The picker stays mounted (and
    /// keeps what it shows) until the spring has settled there.
    pub(super) fn shrink(&mut self, now_ms: f64) {
        if !self.open {
            return;
        }
        self.closing = true;
        self.error = None;
        // The way back starts at once (`M3Motion::depart`).
        self.t.depart(0.0, now_ms);
    }

    /// Advance the travel. `true` while the window is still moving (a
    /// frame is worth asking for). Once a shrink has settled the picker
    /// leaves: its pending creation goes with it.
    pub(super) fn settle(&mut self, now_ms: f64) -> bool {
        let _ = self.t.sample(now_ms);
        if self.closing && self.t.is_settled() {
            self.close(now_ms);
            return false;
        }
        !self.t.is_settled()
    }
}

impl JavaClientView {
    /// Show the Instance Group Select for the pending instance (defaults
    /// to No group; zero groups work — Create new group and No group are
    /// always offered). The pending creation is set by the caller (the
    /// create flow or the pack install) before opening.
    pub(super) fn open_destination_dialog(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        let select = &mut self.dialogs.group_select;
        select.open = true;
        select.closing = false;
        select.group = None;
        select.new_group = false;
        select.error = None;
        // The one window grows out of the Create instance dialog on the
        // bouncy spring — from wherever the travel is: a picker asked for
        // again while it is still shrinking turns around mid-flight.
        select.t.set_target(1.0, now);
        cx.notify();
    }

    /// Cancel the group select (Cancel, the scrim, Escape): the pending
    /// creation is dropped and the one window shrinks back into the Create
    /// instance dialog, which is drawn inside it on the way.
    pub(super) fn close_destination_dialog(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.dialogs.group_select.shrink(now);
        cx.notify();
    }

    /// The one window is travelling between the Create instance dialog and
    /// the picker, and where it is (0 at the Create dialog's rect, 1 at the
    /// picker's). The picker is open for this engine, its spring is on the
    /// move, and its rect is known — the frame before that only lays the
    /// picker out. `None` at either end, where the plain layers draw both
    /// dialogs, and on the Choose page, whose dialog stays in its layer
    /// (see `render_modpack_groupselect`): the Create dialog's layer asks
    /// this, and keeps only its scrim while the window carries the dialog.
    pub(super) fn destination_travel(&self) -> Option<f32> {
        let select = &self.dialogs.group_select;
        let laid_out = self
            .dialogs
            .destination_bounds
            .lock()
            .ok()
            .and_then(|bounds| *bounds)
            .is_some();
        let custom = self.dialogs.page == CreatePage::Custom;
        (select.is_open_for(self.engine) && !select.t.is_settled() && laid_out && custom)
            .then_some(select.t.value)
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
        if !self.can_name_folder(name) {
            return Err(format!("{name} can't be a group name"));
        }
        if existing.iter().any(|g| g == name) {
            return Err(format!("Group {name} already exists"));
        }
        if let Ok(base) = self.instances_base() {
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
            let existing = self.group_folders();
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
            if let Ok(base) = self.instances_base() {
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
            self.save_layout(&lay);
            self.instances_layout = lay;
            group = Some(typed);
        }
        if let Some(pack) = self.dialogs.group_select.rust_pack.take() {
            self.dialogs.group_select.close(self.now_ms());
            self.close_create_dialog(cx);
            self.install_rust_pack(pack, group, cx);
            return;
        }
        let cfg = pending.cfg.clone();
        let created = cfg.clone();
        let name = cfg.name.clone();
        let modpack = pending.modpack.clone();
        // perf/4: create on the background executor; show busy state
        // instead of freezing the frame.
        self.dialogs.creating = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { engine::create_instance(&cfg, group.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.creating = false;
                match result {
                    Ok(rel) => {
                        tracing::info!("Created instance '{}' at instances/{}", name, rel);
                        this.dialogs.group_select.close(this.now_ms());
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
                                this.prepare_new_instance(rel, &created, cx);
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
    /// selected destination is clearly marked before confirming. Its
    /// surface, its rect recorded; drawn at whatever travel scale is in
    /// force when it is built ([`Self::render_modpack_groupselect`]).
    fn destination_surface(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let groups = self.group_folders();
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

        // The kit caps a modal dialog's surface to the window; this surface
        // is not a modal any more, so the body takes the Create dialog's
        // scroll cap: the headline and the actions stay reachable.
        let vh = f32::from(window.viewport_size().height);
        let scroll_cap = px((vh - 300.0).max(320.0));
        let mut dialog = MaterialDialog::new("java-modpack-groupselect")
            .size(DialogSize::Medium)
            .width(460.0)
            // Picture 5's 'Size': on a narrow window the 560dp basic
            // dialog swallowed nearly the whole surface — the destination
            // menu now never grows past the window less its margins.
            .max_width(f32::from(window.bounds().size.width) - 48.0)
            .headline("Choose a destination")
            .content(
                dialog_content(
                    div()
                        .id("java-dest-body")
                        .max_h(scroll_cap)
                        .overflow_y_scroll()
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
            );
        if creating {
            dialog = dialog.action(
                material_button("java-dest-busy", ButtonVariant::Tonal)
                    .icon(button_icon("progress_activity"))
                    .child("Creating..."),
            );
        }
        // The picker's size is recorded whenever it is laid out; its place
        // while the window carries it is not its resting one, so the window
        // travels to that size where the plain layer centres it
        // (`resting_rect`), never to the rect a travel laid it at.
        tracked_surface(dialog, "destination-surface", Arc::clone(&self.dialogs.destination_bounds))
    }

    /// The Instance Group Select dialog's layer: at rest the picker is the
    /// plain layer's; while the spring runs the window carries it between
    /// the Create dialog's rect and its own, placed by the spring's raw
    /// value (it grows a touch past the picker as it lands, and a touch
    /// inside the Create dialog on the way back). While the Create instance
    /// dialog is on screen, the window carries that dialog too, at its own
    /// rect (`back`): shown again as the window shrinks into it, so its
    /// fields are back well before the window arrives, and gone once the
    /// window has left it — the picker's content cross-fades with it inside
    /// the one window. The dialog's own layer draws nothing of it meanwhile
    /// (the same ids twice in a frame), only the scrim. On the first opening
    /// the picker has never been laid out: that frame lays it out where the
    /// plain layer puts it, unseen, and records where it rests; the window
    /// runs from the next frame. Carried, the picker is drawn at the scale
    /// that fits the window — built under the same scale, its design pixels
    /// and all.
    pub(super) fn render_modpack_groupselect(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Carried, the picker is drawn at the scale that fits the window.
        let (u, create, rest, resting) = {
            let select = &self.dialogs.group_select;
            (
                select.t.value,
                self.dialogs.create_dialog_bounds.lock().ok().and_then(|b| *b),
                self.dialogs.destination_bounds.lock().ok().and_then(|b| *b),
                !select.closing && select.t.is_settled(),
            )
        };
        let s = match (resting, create, rest) {
            (false, Some(create), Some(recorded)) => {
                let rest = resting_rect(recorded.size, window.viewport_size());
                Some(travel_fit_scale(create, rest, u))
            }
            _ => None,
        };
        let picker = travel_scaled(s, || self.destination_surface(window, cx));
        let (surface, enter) = match (resting, create, rest) {
            (true, _, _) | (false, None, _) => (picker, true),
            // The frame before a travel: laid out where the plain layer
            // puts it, unseen, under no scrim yet.
            (false, Some(_), None) => (unseen(picker), false),
            (false, Some(create), Some(recorded)) => {
                let rest = resting_rect(recorded.size, window.viewport_size());
                let mut travel =
                    Travel::new(create, rest, DIALOG_CORNER, DIALOG_CORNER, picker).at(u);
                // The Custom page only: its fields have no entrance
                // animation. The Choose page's cards enter through one whose
                // state belongs to their place in the tree, so moved into
                // the window and back they would play again each time —
                // there the dialog stays in its layer, as before.
                if self.dialogs.create_dialog_shown() && self.dialogs.page == CreatePage::Custom {
                    travel = travel.back(create, self.create_dialog_element(window, cx));
                }
                (container_transform(travel), false)
            }
        };
        // One scrim, constant: the Create instance dialog's layer beneath
        // carries it, this layer only takes the click. A click on it
        // cancels unless an instance is being created, as Escape does.
        self.dialog_layer_over(
            "java-modpack-groupselect",
            surface,
            |this, cx| {
                if !this.dialogs.creating {
                    this.close_destination_dialog(cx);
                }
            },
            enter,
            0.0,
            cx,
        )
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
                .rounded(sx(12.0))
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
