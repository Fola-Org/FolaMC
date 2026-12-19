//! Skins tab — Material 3 Expressive skin selector.
//!
//! Default skins are drawn as small blocky avatars (no external assets needed)
//! and saved skins can be picked from a local PNG through the portal picker.

use gpui_kit::PathPromptOptions;
use std::path::PathBuf;

use super::*;

#[derive(Clone, Copy)]
pub(super) struct SkinPreset {
    pub name: &'static str,
    /// Embedded 64x64 texture under `src/lib/assets/` (see [`EmbeddedAssets`]).
    pub asset: &'static str,
    /// Slim (3px) arm model, as used by Alex in Minecraft.
    pub slim: bool,
}

/// Minecraft's official default skins, embedded from the vanilla client
/// (`assets/minecraft/textures/entity/player/...`) so the cards show the
/// real Steve, Alex, Ari, Efe, Kai, Makena, Noor, Sunny and Zuri skins
/// instead of hand-drawn approximations.
pub(super) const SKIN_PRESETS: [SkinPreset; 9] = [
    SkinPreset { name: "Steve", asset: "skins/steve.png", slim: false },
    SkinPreset { name: "Alex", asset: "skins/alex.png", slim: true },
    SkinPreset { name: "Ari", asset: "skins/ari.png", slim: false },
    SkinPreset { name: "Efe", asset: "skins/efe.png", slim: false },
    SkinPreset { name: "Kai", asset: "skins/kai.png", slim: false },
    SkinPreset { name: "Makena", asset: "skins/makena.png", slim: false },
    SkinPreset { name: "Noor", asset: "skins/noor.png", slim: false },
    SkinPreset { name: "Sunny", asset: "skins/sunny.png", slim: false },
    SkinPreset { name: "Zuri", asset: "skins/zuri.png", slim: false },
];

#[derive(Clone)]
pub(super) struct SavedSkin {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkinSelection {
    Preset(usize),
    Saved(usize),
}

pub(super) struct SkinState {
    pub selection: SkinSelection,
    pub saved: Vec<SavedSkin>,
    pub preview_t: M3Motion,
    /// 3D preview: turntable yaw (degrees).
    pub preview_yaw: f32,
    /// 3D preview: vertical tilt (degrees, positive looks down).
    pub preview_pitch: f32,
    /// 3D preview: zoom multiplier.
    pub preview_zoom: f32,
    /// Pointer position of the last drag frame, while dragging.
    pub drag_last: Option<(f32, f32)>,
    /// Idle spin resumes a few seconds after the last interaction.
    pub last_interaction_ms: f64,
    /// Decoded texture of the current selection (cache keyed by selection).
    pub texture: Option<SkinTexture>,
    pub texture_key: Option<(SkinSelection, u64)>,
    /// Rendered frame cache; re-rendered only when the view bucket changes.
    pub frame: Option<Arc<RenderImage>>,
    pub frame_key: (u64, i32, i32, i32),
    pub generation: u64,
    /// Small static 3D renders for the default-skins cards, one per
    /// preset, rasterized once on first use (the cards are 3D like the
    /// big preview — no flat blocky avatars anymore).
    pub preset_frames: Vec<Option<Arc<RenderImage>>>,
    /// Head-only renders for the saved-skins cards, cached by saved index.
    pub saved_frames: Vec<Option<Arc<RenderImage>>>,
}

impl SkinState {
    pub fn new(now_ms: f64) -> Self {
        Self {
            selection: SkinSelection::Preset(0),
            saved: Vec::new(),
            preview_t: M3Motion::spatial(1.0, now_ms),
            preview_yaw: 18.0,
            preview_pitch: 6.0,
            preview_zoom: 1.0,
            drag_last: None,
            last_interaction_ms: 0.0,
            texture: None,
            texture_key: None,
            frame: None,
            frame_key: (u64::MAX, 0, 0, 0),
            generation: 0,
            preset_frames: vec![None; SKIN_PRESETS.len()],
            saved_frames: Vec::new(),
        }
    }

    fn select(&mut self, selection: SkinSelection, now_ms: f64) {
        if self.selection != selection {
            self.selection = selection;
            self.generation = self.generation.wrapping_add(1);
            self.preview_t = M3Motion::spatial(0.0, now_ms);
            self.preview_t.set_target(1.0, now_ms);
        }
    }

    /// Advance the idle turntable spin. Returns true while animating.
    pub fn is_animating(&mut self, now_ms: f64) -> bool {
        let _ = self.preview_t.sample(now_ms);
        if self.drag_last.is_none() && now_ms - self.last_interaction_ms > 4000.0 {
            // Gentle idle spin: ~16 deg/s. The frame cache re-renders at
            // ~6 fps worth of angle change, so this stays cheap.
            self.preview_yaw = (self.preview_yaw + 0.27) % 360.0;
            return true;
        }
        self.preview_t.unsettled || self.drag_last.is_some()
    }

    /// Resolve the texture for the current selection (cached by selection).
    pub fn texture_for_selection(&mut self) -> Option<&SkinTexture> {
        let key = (self.selection, self.generation);
        if self.texture_key != Some(key) {
            let tex = match self.selection {
                SkinSelection::Preset(i) => {
                    Some(SkinTexture::from_preset(&SKIN_PRESETS[i.min(SKIN_PRESETS.len() - 1)]))
                }
                SkinSelection::Saved(i) => self
                    .saved
                    .get(i)
                    .and_then(|s| SkinTexture::from_png(&s.path)),
            };
            self.texture = tex;
            self.texture_key = Some(key);
        }
        self.texture.as_ref()
    }

    /// Render (or reuse) the 3D frame for the current view angles. Angles are
    /// bucketed so tiny changes do not re-rasterize.
    pub fn frame_for_view(&mut self) -> Option<Arc<RenderImage>> {
        let yaw_bucket = (self.preview_yaw / 2.5).round() as i32;
        let pitch_bucket = (self.preview_pitch / 2.5).round() as i32;
        let zoom_bucket = (self.preview_zoom * 8.0).round() as i32;
        let key = (self.generation, yaw_bucket, pitch_bucket, zoom_bucket);
        if self.frame_key != key || self.frame.is_none() {
            // Make sure the texture cache is populated (ends the &mut borrow).
            self.texture_for_selection()?;
            let yaw = self.preview_yaw;
            let pitch = self.preview_pitch;
            let zoom = self.preview_zoom;
            let frame = {
                let tex = self.texture.as_ref()?;
                skin3d::render_player(tex, yaw, pitch, zoom)
            };
            self.frame = Some(frame);
            self.frame_key = key;
        }
        self.frame.clone()
    }

    pub(super) fn note_interaction(&mut self, now_ms: f64) {
        self.last_interaction_ms = now_ms;
    }

    /// The small 3D avatar for the default-skins card `idx`, rasterized
    /// once (fixed yaw/pitch like the preview's default view) and cached
    /// for the lifetime of the tab.
    pub(super) fn preset_frame(&mut self, idx: usize) -> Option<Arc<RenderImage>> {
        let idx = idx.min(SKIN_PRESETS.len() - 1);
        if self.preset_frames[idx].is_none() {
            let tex = SkinTexture::from_preset(&SKIN_PRESETS[idx]);
            self.preset_frames[idx] =
                Some(skin3d::render_player_sized(&tex, 18.0, 6.0, 1.0, 48, 96));
        }
        self.preset_frames[idx].clone()
    }

    /// Head-only render for the saved-skin card `idx`, cached for the
    /// lifetime of the tab. The old card showed the raw 64x64 texture sheet,
    /// which looked like a random crop; this shows the actual player face.
    pub(super) fn saved_frame(&mut self, idx: usize) -> Option<Arc<RenderImage>> {
        if self.saved_frames.len() <= idx {
            self.saved_frames.resize(idx + 1, None);
        }
        if self.saved_frames[idx].is_none() {
            let tex = SkinTexture::from_png(&self.saved.get(idx)?.path)?;
            self.saved_frames[idx] = Some(skin3d::render_head(&tex, 22.0, 4.0, 72, 72));
        }
        self.saved_frames[idx].clone()
    }
}

fn saved_skin_card(
    index: usize,
    skin: SavedSkin,
    selected: bool,
    thumb: Option<Arc<RenderImage>>,
    view: WeakEntity<JavaClientView>,
) -> AnyElement {
    MaterialCard::new(format!("java-saved-skin-{index}"), CardVariant::Filled)
        .selected(selected)
        .rounded(px(20.0))
        .w(px(156.0))
        .h(px(126.0))
        .accessibility_label(skin.name.clone())
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                let now = this.now_ms();
                this.skin_state
                    .select(SkinSelection::Saved(index), now);
                cx.notify();
            });
        })
        .child(
            div()
                .size_full()
                .p(rem(8.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(rem(6.0))
                .child(
                    div()
                        .size(px(48.0))
                        .rounded(px(12.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match thumb {
                            Some(frame) => img(ImageSource::Render(frame))
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                                .into_any_element(),
                            None => div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(role_icon(
                                    "person",
                                    22.0,
                                    ColorRole::ON_SURFACE_VARIANT,
                                ))
                                .into_any_element(),
                        }),
                )
                .child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .max_w(px(120.0))
                        .truncate()
                        .child(skin.name),
                ),
        )
        .into_any_element()
}

impl JavaClientView {
    fn pick_skin_file(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a Minecraft skin (.png)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        let name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Custom skin")
                            .to_string();
                        let idx = view.skin_state.saved.len();
                        view.skin_state.saved.push(SavedSkin {
                            name: name.clone(),
                            path,
                        });
                        let now = view.now_ms();
                        view.skin_state.select(SkinSelection::Saved(idx), now);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn render_skins_tab(
        &mut self,
        now_ms: f64,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = self.now_ms();
        let _ = self.skin_state.is_animating(now);
        let preview_p = self.skin_state.preview_t.sample(now_ms).clamp(0.0, 1.0);
        // Same nav-switch entrance as Home/Discover: the page fades/settles
        // in when the rail selects Skins, without re-running on skin clicks.
        let page_p = self
            .content_anim_progress(now_ms, 0)
            .1
            .clamp(0.0, 1.0);
        let selection = self.skin_state.selection;
        let view = cx.entity().downgrade();

        // Left: large 3D preview (software-rendered player with the selected
        // skin applied — drag to rotate, scroll to zoom).
        let preview_figure: AnyElement = match self.skin_state.frame_for_view() {
            Some(frame) => img(ImageSource::Render(frame))
                // The render is 150x300 (exact 1:2) — display it at the same
                // aspect so the player is never squashed.
                .w(px(144.0))
                .h(px(288.0))
                .into_any_element(),
            None => div()
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon("person", 64.0, ColorRole::ON_SURFACE_VARIANT))
                .into_any_element(),
        };

        let selected_name = match selection {
            SkinSelection::Preset(i) => SKIN_PRESETS[i].name.to_string(),
            SkinSelection::Saved(i) => self
                .skin_state
                .saved
                .get(i)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Custom skin".into()),
        };

        let preview_panel = div()
            .w(px(360.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            // Same page padding as the other tabs — the preview column is
            // not glued to the left window edge anymore.
            .pl(rem(24.0))
            .py(rem(26.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        // 3D stage: drag to rotate, scroll to zoom.
                        div()
                            .id("java-skin-3d-stage")
                            .w(px(260.0))
                            .h(px(360.0))
                            .rounded(px(36.0))
                            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                    this.skin_state.drag_last =
                                        Some((f32::from(ev.position.x), f32::from(ev.position.y)));
                                    this.skin_state.note_interaction(this.now_ms());
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                    this.skin_state.drag_last = None;
                                    this.skin_state.note_interaction(this.now_ms());
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                                // Rotate only while the left button is actually
                                // held — a real drag, not mouse hover. A
                                // stale drag_last (button released outside
                                // the stage) is cleared here too, so the
                                // model never keeps following the mouse.
                                match (this.skin_state.drag_last, ev.dragging()) {
                                    (Some((lx, ly)), true) => {
                                        let dx = f32::from(ev.position.x) - lx;
                                        let dy = f32::from(ev.position.y) - ly;
                                        let yaw = (this.skin_state.preview_yaw
                                            + dx * 0.6)
                                            % 360.0;
                                        let pitch =
                                            (this.skin_state.preview_pitch - dy * 0.4)
                                                .clamp(-30.0, 45.0);
                                        this.skin_state.preview_yaw = yaw;
                                        this.skin_state.preview_pitch = pitch;
                                        this.skin_state.drag_last = Some((
                                            f32::from(ev.position.x),
                                            f32::from(ev.position.y),
                                        ));
                                        this.skin_state
                                            .note_interaction(this.now_ms());
                                        cx.notify();
                                    }
                                    (Some(_), false) => {
                                        // Drag ended outside the stage: forget
                                        // the anchor instead of orbiting with
                                        // a hovering pointer.
                                        this.skin_state.drag_last = None;
                                        cx.notify();
                                    }
                                    _ => {}
                                }
                            }))
                            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                                let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                                if dy.abs() > f32::EPSILON {
                                    let zoom = (this.skin_state.preview_zoom
                                        + dy.signum() * -0.08)
                                        .clamp(0.6, 1.8);
                                    this.skin_state.preview_zoom = zoom;
                                    this.skin_state.note_interaction(this.now_ms());
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .mt(px(8.0 * (1.0 - preview_p)))
                                    .opacity((0.25 + 0.75 * preview_p).clamp(0.0, 1.0))
                                    .child(preview_figure),
                            ),
                    )
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(selected_name),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Drag to rotate · scroll to zoom"),
                    )
                    .child(
                        material_button("java-skin-edit", ButtonVariant::Tonal)
                            .button_size(ButtonSize::Medium)
                            .icon(button_icon("edit"))
                            .child("Edit skin")
                            .on_click(cx.listener(|this, _, _, cx| {
                                // Cycle through the default skins; a saved skin
                                // keeps its 3D preview while editing.
                                let now = this.now_ms();
                                if let SkinSelection::Preset(i) = this.skin_state.selection {
                                    let next = (i + 1) % SKIN_PRESETS.len();
                                    this.skin_state
                                        .select(SkinSelection::Preset(next), now);
                                    cx.notify();
                                }
                            })),
                    ),
            );

        // Right: Saved skins + Default skins.
        let mut right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .pt(rem(24.0))
            .pr(rem(24.0))
            .pb(rem(8.0));

        // Saved skins section.
        let mut saved_row = div().flex().flex_row().flex_wrap().gap(rem(10.0));
        // Add-skin drop card.
        saved_row = saved_row.child(
            MaterialCard::new("java-skin-add", CardVariant::Filled)
                .rounded(px(20.0))
                .w(px(156.0))
                .h(px(126.0))
                .accessibility_label("Add skin")
                .on_click(cx.listener(|this, _, _, cx| this.pick_skin_file(cx)))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(rem(4.0))
                        .child(
                            div()
                                .size(px(38.0))
                                .rounded_full()
                                .bg(color(ColorRole::SECONDARY_CONTAINER))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(role_icon(
                                    "add",
                                    22.0,
                                    ColorRole::ON_SECONDARY_CONTAINER,
                                )),
                        )
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child("Add skin"),
                        )
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Pick a PNG file"),
                        ),
                ),
        );
        let saved_snapshot = self.skin_state.saved.clone();
        for (i, skin) in saved_snapshot.into_iter().enumerate() {
            let selected = selection == SkinSelection::Saved(i);
            let thumb = self.skin_state.saved_frame(i);
            saved_row = saved_row.child(saved_skin_card(
                i,
                skin,
                selected,
                thumb,
                view.clone(),
            ));
        }

        right = right.child(
            div()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(role_icon("expand_more", 20.0, ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Saved skins"),
                        ),
                )
                .child(saved_row),
        );

        // Default skins grid.
        let mut grid = div().flex().flex_row().flex_wrap().gap(rem(12.0));
        for (i, preset) in SKIN_PRESETS.iter().enumerate() {
            let selected = selection == SkinSelection::Preset(i);
            let view_card = view.clone();
            let slug = preset.name.to_lowercase();
            // The card avatar is the same software-3D render as the big
            // preview, at card scale (rasterized once, cached in the
            // state) — no flat blocky figures.
            let avatar_el: AnyElement = match self.skin_state.preset_frame(i) {
                Some(frame) => img(ImageSource::Render(frame))
                    .w(px(48.0))
                    .h(px(96.0))
                    .into_any_element(),
                None => div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(role_icon("person", 24.0, ColorRole::ON_SURFACE_VARIANT))
                    .into_any_element(),
            };
            let card = MaterialCard::new(format!("java-skin-preset-{i}"), CardVariant::Filled)
                .selected(selected)
                .rounded(px(22.0))
                .w(px(176.0))
                .h(px(196.0))
                .accessibility_label(preset.name)
                .on_click(move |_, _, cx| {
                    let _ = view_card.update(cx, |this, cx| {
                        let now = this.now_ms();
                        this.skin_state
                            .select(SkinSelection::Preset(i), now);
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .size_full()
                        .relative()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_between()
                        .py(rem(14.0))
                        .child(avatar_el)
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(preset.name),
                        )
                        .debug_selector(|| format!("skin-card-{slug}")),
                );
            grid = grid.child(card);
        }

        right = right.child(
            div()
                .flex()
                .flex_col()
                .gap(rem(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .child(role_icon("expand_more", 20.0, ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Default skins"),
                        ),
                )
                .child(
                    div()
                        .id("java-skins-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pb(rem(12.0))
                        .child(grid),
                ),
        );

        // Bottom demo-account banner.
        let banner = MaterialCard::new("java-skin-banner", CardVariant::Filled)
            .rounded(px(22.0))
            .w_full()
            .child(
                div()
                    .w_full()
                    .p(rem(14.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .size(px(36.0))
                            .rounded_full()
                            .bg(color(ColorRole::TERTIARY_CONTAINER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(role_icon(
                                "info",
                                20.0,
                                ColorRole::ON_TERTIARY_CONTAINER,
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
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("Editing with a demo account"),
                            )
                            .child(
                                m3_type(div(), TypeRole::BodySmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(
                                        "Sign in to your Minecraft account to save and apply skins!",
                                    ),
                            ),
                    )
                    .child(
                        material_button("java-skin-signin", ButtonVariant::Filled)
                            .button_size(ButtonSize::Medium)
                            .icon(button_icon("login"))
                            .child("Sign in to Microsoft")
                            .on_click(cx.listener(|_, _, _, _| {
                                tracing::info!("Skin sign-in clicked");
                            })),
                    ),
            );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(color(ColorRole::SURFACE))
            .opacity((0.35 + 0.65 * page_p).clamp(0.0, 1.0))
            .pt(px(8.0 * (1.0 - page_p)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap(rem(8.0))
                    .child(preview_panel)
                    .child(right),
            )
            .child(div().px(rem(24.0)).pb(rem(16.0)).child(banner))
            .into_any_element()
    }
}
