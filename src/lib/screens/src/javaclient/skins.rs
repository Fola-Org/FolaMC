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
    SkinPreset {
        name: "Steve",
        asset: "skins/steve.png",
        slim: false,
    },
    SkinPreset {
        name: "Alex",
        asset: "skins/alex.png",
        slim: true,
    },
    SkinPreset {
        name: "Ari",
        asset: "skins/ari.png",
        slim: false,
    },
    SkinPreset {
        name: "Efe",
        asset: "skins/efe.png",
        slim: false,
    },
    SkinPreset {
        name: "Kai",
        asset: "skins/kai.png",
        slim: false,
    },
    SkinPreset {
        name: "Makena",
        asset: "skins/makena.png",
        slim: false,
    },
    SkinPreset {
        name: "Noor",
        asset: "skins/noor.png",
        slim: false,
    },
    SkinPreset {
        name: "Sunny",
        asset: "skins/sunny.png",
        slim: false,
    },
    SkinPreset {
        name: "Zuri",
        asset: "skins/zuri.png",
        slim: false,
    },
];

#[derive(Clone)]
pub(super) struct SavedSkin {
    pub name: String,
    pub path: PathBuf,
}

/// The signed-in account's skin, fetched from Mojang (the profile API's
/// ACTIVE entry, cached on disk by launcher-core's skins module).
#[derive(Clone)]
pub(super) struct AccountSkinInfo {
    pub name: String,
    pub path: PathBuf,
    pub slim: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkinSelection {
    Preset(usize),
    Saved(usize),
    /// The signed-in account's ACTIVE skin (fetched + cached on disk).
    Account,
}

/// Time one full stride (both steps) takes.
pub(super) const WALK_STRIDE_MS: f64 = 1000.0;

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
    /// The walk cycle: on/off (the preview walks by default) and its phase
    /// in radians — one stride is 2π, advanced by elapsed time.
    pub walking: bool,
    pub walk_phase: f32,
    /// When the phase last advanced.
    walk_ticked_ms: f64,
    /// The signed-in account's skin, fetched from Mojang on first visit
    /// of the Skins tab (and on Refresh), cached on disk.
    pub account: Option<AccountSkinInfo>,
    /// The account's 2D head avatar (base face + hat overlay,
    /// nearest-neighbor upscale — the account-switcher chip).
    pub account_avatar: Option<Arc<RenderImage>>,
    /// The account's still 3D figure for the Your-skin card.
    pub account_figure: Option<Arc<RenderImage>>,
    /// Fetch lifecycle guards + the surfaced fetch error.
    pub account_fetch_started: bool,
    pub account_fetching: bool,
    pub account_error: Option<String>,
    /// The skin-upload status line (uploads + busy flag).
    pub upload_busy: bool,
    pub upload_status: Option<String>,
    pub upload_error: bool,
    /// Decoded texture of the current selection (cache keyed by selection).
    pub texture: Option<SkinTexture>,
    pub texture_key: Option<(SkinSelection, u64)>,
    /// Rendered frame cache; re-rendered only when the view bucket changes.
    pub frame: Option<Arc<RenderImage>>,
    pub frame_key: (u64, i32, i32, i32, i32),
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
            walking: true,
            walk_phase: 0.0,
            walk_ticked_ms: now_ms,
            account: None,
            account_avatar: None,
            account_figure: None,
            account_fetch_started: false,
            account_fetching: false,
            account_error: None,
            upload_busy: false,
            upload_status: None,
            upload_error: false,
            texture: None,
            texture_key: None,
            frame: None,
            frame_key: (u64::MAX, 0, 0, 0, 0),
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

    /// Advance the animation: the walk cycle's phase and the idle
    /// turntable. Returns true while anything animates (so the caller
    /// keeps requesting animation frames).
    pub fn is_animating(&mut self, now_ms: f64) -> bool {
        let _ = self.preview_t.sample(now_ms);
        let elapsed_ms = now_ms - self.walk_ticked_ms;
        self.walk_ticked_ms = now_ms;
        if self.walking {
            let strides = (elapsed_ms / WALK_STRIDE_MS).fract() as f32;
            self.walk_phase =
                (self.walk_phase + strides * std::f32::consts::TAU) % std::f32::consts::TAU;
        }
        if self.drag_last.is_none() && now_ms - self.last_interaction_ms > 4000.0 {
            // Gentle idle spin: ~16 deg/s. The frame cache re-renders at
            // ~6 fps worth of angle change, so this stays cheap.
            self.preview_yaw = (self.preview_yaw + 0.27) % 360.0;
            return true;
        }
        self.walking || self.preview_t.unsettled || self.drag_last.is_some()
    }

    /// Resolve the texture for the current selection (cached by selection).
    pub fn texture_for_selection(&mut self) -> Option<&SkinTexture> {
        let key = (self.selection, self.generation);
        if self.texture_key != Some(key) {
            let tex = match self.selection {
                SkinSelection::Preset(i) => Some(SkinTexture::from_preset(
                    &SKIN_PRESETS[i.min(SKIN_PRESETS.len() - 1)],
                )),
                SkinSelection::Saved(i) => self
                    .saved
                    .get(i)
                    .and_then(|s| SkinTexture::from_png(&s.path))
                    .map(|mut tex| {
                        // Saved PNGs carry no variant flag — detect the arm
                        // width from the atlas (classic paints the 4px arm
                        // strip, slim leaves its last column empty).
                        tex.slim = tex.is_slim_texture();
                        tex
                    }),
                SkinSelection::Account => {
                    let info = self.account.as_ref()?;
                    let mut tex = SkinTexture::from_png(&info.path)?;
                    // Mojang's own variant word for the ACTIVE skin wins.
                    tex.slim = info.slim;
                    Some(tex)
                }
            };
            self.texture = tex;
            self.texture_key = Some(key);
        }
        self.texture.as_ref()
    }

    /// Render (or reuse) the 3D frame for the current view angles and
    /// animation phase. Angles are bucketed so tiny changes do not
    /// re-rasterize; the walk phase buckets at 1 degree of
    /// stride — coarser steps show up as judder.
    pub fn frame_for_view(&mut self) -> Option<Arc<RenderImage>> {
        let yaw_bucket = (self.preview_yaw / 2.5).round() as i32;
        let pitch_bucket = (self.preview_pitch / 2.5).round() as i32;
        let zoom_bucket = (self.preview_zoom * 8.0).round() as i32;
        let phase_bucket = if self.walking {
            self.walk_phase.to_degrees().round() as i32
        } else {
            0
        };
        let key = (
            self.generation,
            yaw_bucket,
            pitch_bucket,
            zoom_bucket,
            phase_bucket,
        );
        if self.frame_key != key || self.frame.is_none() {
            // Make sure the texture cache is populated (ends the &mut borrow).
            self.texture_for_selection()?;
            let yaw = self.preview_yaw;
            let pitch = self.preview_pitch;
            let zoom = self.preview_zoom;
            let walking = self.walking;
            let phase = self.walk_phase;
            let frame = {
                let tex = self.texture.as_ref()?;
                if walking {
                    skin3d::render_player_posed(tex, yaw, pitch, zoom, phase)
                } else {
                    skin3d::render_player(tex, yaw, pitch, zoom)
                }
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
                this.skin_state.select(SkinSelection::Saved(index), now);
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
                                .child(role_icon("person", 22.0, ColorRole::ON_SURFACE_VARIANT))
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

/// Wrap an RGBA avatar image into a GPUI `RenderImage`. GPUI stores
/// processed pixels BGRA (the same swap the 3D renderer applies at
/// raster time), so the RGBA rows are swapped on the way in.
fn avatar_image(rgba: image::RgbaImage) -> Arc<RenderImage> {
    let (w, h) = rgba.dimensions();
    let raw = rgba.into_raw();
    let bgra: Vec<u8> = raw
        .chunks(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    let img = image::RgbaImage::from_raw(w, h, bgra).expect("the swap keeps the exact size");
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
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

    /// Fetch the signed-in account's ACTIVE skin in the background: the
    /// launcher-core walk refreshes a stale Microsoft session first, then
    /// hits the profile API (session-server UUID fallback), downloads the
    /// texture into the on-disk cache and answers `(path, variant, name)`.
    /// The Your-skin card's avatar + figure are rasterized once on arrival.
    pub(super) fn fetch_account_skin(&mut self, cx: &mut Context<Self>) {
        self.skin_state.account_fetching = true;
        self.skin_state.account_error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::launcher::skins::fetch_account_skin_blocking() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.skin_state.account_fetching = false;
                match result {
                    Ok((path, variant, player)) => {
                        let slim = variant == crate::launcher::skins::SkinVariant::Slim;
                        view.skin_state.account = Some(AccountSkinInfo {
                            name: player,
                            path: path.clone(),
                            slim,
                        });
                        // The 2D head avatar (the account-switcher chip) and
                        // the still 3D figure for the Your-skin card — one
                        // rasterization each, cached in the state.
                        if let Ok(bytes) = std::fs::read(&path) {
                            if let Some(rgba) = crate::launcher::skins::head_avatar(&bytes, 8) {
                                view.skin_state.account_avatar = Some(avatar_image(rgba));
                            }
                        }
                        if let Some(mut tex) = skin3d::SkinTexture::from_png(&path) {
                            tex.slim = slim;
                            view.skin_state.account_figure =
                                Some(skin3d::render_player_sized(&tex, 18.0, 6.0, 1.0, 96, 192));
                        }
                        view.skin_state.account_error = None;
                        tracing::info!(
                            "Fetched the account skin ({} model) into the Your-skin card",
                            if slim { "slim" } else { "classic" }
                        );
                    }
                    Err(e) => {
                        // "no session-server profile" is the EXPECTED answer
                        // for an offline-mode account (an OfflinePlayer:…
                        // UUID never had a Mojang profile) — the card keeps
                        // the default skin quietly instead of waving a
                        // warning that reads like a break.
                        if e.to_string().contains("no session-server profile") {
                            tracing::debug!("No session-server profile — keeping the default skin: {e:#}");
                        } else {
                            view.skin_state.account_error = Some(format!("{e}"));
                            tracing::warn!("Account skin fetch failed: {e}");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Upload the currently selected skin to the signed-in Microsoft
    /// account — the multipart POST carries the PNG plus its variant
    /// (classic 4px arms / slim 3px arms), straight to Mojang's services
    /// API. On success the account skin is re-fetched so the Your-skin
    /// card reflects what the account now wears.
    pub(super) fn upload_selected_skin(&mut self, cx: &mut Context<Self>) {
        if self.skin_state.upload_busy {
            return;
        }
        if crate::launcher::data::active_account_kind() != Some("microsoft") {
            self.skin_state.upload_status = Some(
                "Uploading needs your Microsoft account active — switch to it in the account menu first.".into(),
            );
            self.skin_state.upload_error = true;
            cx.notify();
            return;
        }
        let payload: Option<(Vec<u8>, bool)> = match self.skin_state.selection {
            SkinSelection::Preset(i) => {
                let preset = &SKIN_PRESETS[i.min(SKIN_PRESETS.len() - 1)];
                folamc_ui_kit::assets::EmbeddedAssets::get(preset.asset)
                    .map(|file| (file.data.to_vec(), preset.slim))
            }
            SkinSelection::Saved(i) => self.skin_state.saved.get(i).and_then(|s| {
                std::fs::read(&s.path).ok().map(|bytes| {
                    let slim = skin3d::SkinTexture::from_png(&s.path)
                        .map(|tex| tex.is_slim_texture())
                        .unwrap_or(false);
                    (bytes, slim)
                })
            }),
            SkinSelection::Account => {
                self.skin_state.upload_status = Some(
                    "This is already the account's active skin — pick a preset or a saved PNG first.".into(),
                );
                self.skin_state.upload_error = false;
                cx.notify();
                return;
            }
        };
        let Some((bytes, slim)) = payload else {
            self.skin_state.upload_status =
                Some("The selected skin's PNG could not be read.".into());
            self.skin_state.upload_error = true;
            cx.notify();
            return;
        };
        self.skin_state.upload_busy = true;
        self.skin_state.upload_error = false;
        self.skin_state.upload_status = Some("Uploading your skin…".into());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::launcher::skins::upload_skin_blocking(&bytes, slim) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.skin_state.upload_busy = false;
                match result {
                    Ok(()) => {
                        view.skin_state.upload_status = Some(
                            "Skin uploaded — Mojang activates it on your account within a minute.".into(),
                        );
                        view.skin_state.upload_error = false;
                        // Pull the freshly ACTIVE skin into the Your-skin card.
                        view.fetch_account_skin(cx);
                    }
                    Err(e) => {
                        view.skin_state.upload_status = Some(format!("Upload failed: {e}"));
                        view.skin_state.upload_error = true;
                        tracing::warn!("Skin upload failed: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The "Your skin" card at the top of the right column: the signed-in
    /// account's ACTIVE skin — the 2D head avatar (base face + hat overlay,
    /// nearest-neighbor upscale), the model figure and a refresh button.
    /// Clicking it wears the account's skin in the 3D preview.
    fn render_account_skin_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // No saved Microsoft account and nothing fetched → no card (the
        // demo-account banner below carries the sign-in path).
        let has_ms = crate::launcher::data::has_microsoft_account();
        if !has_ms && self.skin_state.account.is_none() {
            return div().into_any_element();
        }

        let selected = self.skin_state.selection == SkinSelection::Account;
        let fetching = self.skin_state.account_fetching;
        let error = self.skin_state.account_error.clone();
        let account = self.skin_state.account.clone();
        let avatar = self.skin_state.account_avatar.clone();
        let figure = self.skin_state.account_figure.clone();
        let view = cx.entity().downgrade();

        let avatar_el: AnyElement = match avatar {
            Some(frame) => img(ImageSource::Render(frame))
                .size(px(56.0))
                .rounded(px(12.0))
                .into_any_element(),
            None => div()
                .size(px(56.0))
                .rounded(px(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                .flex()
                .items_center()
                .justify_center()
                .child(role_icon("person", 26.0, ColorRole::ON_SURFACE_VARIANT))
                .into_any_element(),
        };

        let status_el: AnyElement = if fetching {
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("Fetching your skin from Mojang…")
                .into_any_element()
        } else if let Some(err) = error {
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!("Couldn't fetch: {err}"))
                .into_any_element()
        } else if let Some(a) = account.as_ref() {
            let model = if a.slim { "slim" } else { "classic" };
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!(
                    "{} · {} model · straight from your account",
                    a.name, model
                ))
                .into_any_element()
        } else {
            m3_type(div(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child("The ACTIVE skin on your account")
                .into_any_element()
        };

        let figure_el: AnyElement = match figure {
            Some(frame) => img(ImageSource::Render(frame))
                .w(px(48.0))
                .h(px(96.0))
                .into_any_element(),
            None => div().into_any_element(),
        };

        MaterialCard::new("java-skin-account", CardVariant::Filled)
            .selected(selected)
            .rounded(px(22.0))
            .w_full()
            .accessibility_label("Your skin")
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.skin_state.account.is_some() {
                        let now = this.now_ms();
                        this.skin_state.select(SkinSelection::Account, now);
                        cx.notify();
                    }
                });
            })
            .child(
                div()
                    .w_full()
                    .p(rem(14.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(14.0))
                    .child(avatar_el)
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
                                    .child("Your skin"),
                            )
                            .child(status_el),
                    )
                    .child(figure_el)
                    .child(
                        material_button("java-skin-account-refresh", ButtonVariant::Tonal)
                            .button_size(ButtonSize::Small)
                            .icon(button_icon("refresh"))
                            .child("Refresh")
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.fetch_account_skin(cx);
                            })),
                    ),
            )
            .into_any_element()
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
        let page_p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        let selection = self.skin_state.selection;
        let view = cx.entity().downgrade();

        // Left: large 3D preview (software-rendered player with the selected
        // skin applied — drag to rotate, scroll to zoom).
        let preview_figure: AnyElement = match self.skin_state.frame_for_view() {
            Some(frame) => img(ImageSource::Render(frame))
                // The render is 150x300 (exact 1:2) — display it at the
                // same aspect, sized against the 260x360 stage so the
                // player fills it (the old 144x288 left the model floating
                // small in the middle of the stage instead of centered in
                // a well-framed portrait).
                .w(px(176.0))
                .h(px(352.0))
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
            SkinSelection::Account => self
                .skin_state
                .account
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "Your skin".into()),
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
                                        let yaw = (this.skin_state.preview_yaw + dx * 0.6) % 360.0;
                                        let pitch = (this.skin_state.preview_pitch - dy * 0.4)
                                            .clamp(-30.0, 45.0);
                                        this.skin_state.preview_yaw = yaw;
                                        this.skin_state.preview_pitch = pitch;
                                        this.skin_state.drag_last = Some((
                                            f32::from(ev.position.x),
                                            f32::from(ev.position.y),
                                        ));
                                        this.skin_state.note_interaction(this.now_ms());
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
                                    let zoom = (this.skin_state.preview_zoom + dy.signum() * -0.08)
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
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .child(
                                // The walk cycle runs by default — the button
                                // parks the model for a still look.
                                material_button("java-skin-walk", ButtonVariant::Tonal)
                                    .button_size(ButtonSize::Medium)
                                    .icon(button_icon(if self.skin_state.walking {
                                        "stop"
                                    } else {
                                        "play_arrow"
                                    }))
                                    .child(if self.skin_state.walking {
                                        "Stop walking"
                                    } else {
                                        "Walk"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.skin_state.walking = !this.skin_state.walking;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                material_button("java-skin-upload", ButtonVariant::Filled)
                                    .button_size(ButtonSize::Medium)
                                    .icon(button_icon("upload_file"))
                                    .child("Upload to account")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.upload_selected_skin(cx);
                                    })),
                            ),
                    )
                    .when_some(
                        super::dialogs::status_line(
                            self.skin_state.upload_status.clone(),
                            self.skin_state.upload_error,
                        ),
                        |el, s| el.child(s),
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
                                    this.skin_state.select(SkinSelection::Preset(next), now);
                                    cx.notify();
                                }
                            })),
                    ),
            );

        // Right: Your skin + Saved skins + Default skins.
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

        // The account skin fetch runs once per Java-client lifetime — the
        // first visit of the Skins tab kicks it off (the Settings ▸ Account
        // section re-triggers it for its avatars). The card renders the
        // fetching state until the background walk answers.
        if !self.skin_state.account_fetch_started {
            self.skin_state.account_fetch_started = true;
            self.fetch_account_skin(cx);
        }
        right = right.child(self.render_account_skin_section(cx));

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
                                .child(role_icon("add", 22.0, ColorRole::ON_SECONDARY_CONTAINER)),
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
            saved_row = saved_row.child(saved_skin_card(i, skin, selected, thumb, view.clone()));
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
                        .child(role_icon(
                            "expand_more",
                            20.0,
                            ColorRole::ON_SURFACE_VARIANT,
                        ))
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
                        this.skin_state.select(SkinSelection::Preset(i), now);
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
                        // The avatar and its name sit centered in the card
                        // — justify_between pinned the figure to the top
                        // and the name to the bottom, leaving the model
                        // floating high with a dead gap in the middle.
                        .justify_center()
                        .gap(rem(10.0))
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
                        .child(role_icon(
                            "expand_more",
                            20.0,
                            ColorRole::ON_SURFACE_VARIANT,
                        ))
                        .child(
                            m3_type(div(), TypeRole::TitleMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child("Default skins"),
                        ),
                )
                .child(
                    // The smooth-scroll pane (gliding wheel) replaces the old
                    // raw overflow scroll container; same styles, same children.
                    smooth_scroll_list("java-skins-scroll")
                        .flex_1()
                        .min_h_0()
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
            // Frosty Glass: no surface of the page's own — the frosted
            // panel host behind it shows through.
            .when(
                !self.settings.data.appearance.frosty_glass,
                |el| el.bg(color(ColorRole::SURFACE)),
            )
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
            // The demo-account banner is the signed-out path: a signed-in
            // Microsoft account already saves and applies skins, so the
            // "sign in" call to action has nothing to say.
            .when(
                !crate::launcher::data::has_microsoft_account(),
                |el| el.child(div().px(rem(24.0)).pb(rem(16.0)).child(banner)),
            )
            .into_any_element()
    }
}
