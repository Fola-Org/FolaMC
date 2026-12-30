//! Skins tab — Material 3 Expressive skin selector.
//!
//! Default skins are drawn as small blocky avatars (no external assets needed)
//! and saved skins can be picked from a local PNG through the portal picker.

use crate::scale::sx;
use gpui_kit::component::input::InputState;
use std::path::PathBuf;

use super::skin_create::SkinDraft;
use super::*;
use crate::launcher::saved_skins::{self, SavedSkin};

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

pub(super) const DEFAULT_SKIN_NAME: &str = "Custom skin";

/// What goes to the account: the PNG and its arm model.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct SkinUpload {
    png: Vec<u8>,
    slim: bool,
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
/// The idle turntable's speed.
const IDLE_SPIN_DEG_PER_MS: f64 = 16.0 / 1000.0;

/// Half-degree steps — coarser ones make the idle spin stutter.
pub(super) fn yaw_bucket(yaw: f32) -> i32 {
    (yaw * 2.0).round() as i32
}

/// One-degree steps of the stride.
pub(super) fn phase_bucket(walk_phase: f32) -> i32 {
    walk_phase.to_degrees().round() as i32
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
    /// The walk cycle: on/off (the preview walks by default) and its phase
    /// in radians — one stride is 2π, advanced by elapsed time.
    pub walking: bool,
    pub walk_phase: f32,
    /// When the walk and the idle spin last advanced.
    ticked_ms: f64,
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
    /// The upload to run once the current one ends, and the account it is
    /// meant for.
    upload_next: Option<(String, SkinUpload)>,
    /// The account name and the skin last uploaded to it.
    worn: Option<(String, SkinUpload)>,
    /// Bumped by an upload, so a fetch started earlier cannot bring the
    /// old skin back.
    account_revision: u64,
    saved_loaded: bool,
    /// The open Skin Creation popup and its name field.
    pub draft: Option<SkinDraft>,
    pub name_input: Option<Entity<InputState>>,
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
            ticked_ms: now_ms,
            account: None,
            account_avatar: None,
            account_figure: None,
            account_fetch_started: false,
            account_fetching: false,
            account_error: None,
            upload_busy: false,
            upload_next: None,
            worn: None,
            account_revision: 0,
            saved_loaded: false,
            draft: None,
            name_input: None,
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

    pub(super) fn select(&mut self, selection: SkinSelection, now_ms: f64) {
        if self.selection != selection {
            self.selection = selection;
            self.generation = self.generation.wrapping_add(1);
            self.preview_t = M3Motion::spatial(0.0, now_ms);
            self.preview_t.set_target(1.0, now_ms);
        }
    }

    pub(super) fn set_status(&mut self, status: Option<String>, is_error: bool) {
        self.upload_status = status;
        self.upload_error = is_error;
    }

    fn is_worn(&self, account: &str, upload: &SkinUpload) -> bool {
        self.worn
            .as_ref()
            .is_some_and(|(name, worn)| name == account && worn == upload)
    }

    /// The waiting upload, unless its account is no longer the active one
    /// or already wears the skin.
    fn take_next_upload(&mut self, active_account: Option<&str>) -> Option<SkinUpload> {
        let (account, upload) = self.upload_next.take()?;
        let wanted = active_account == Some(account.as_str()) && !self.is_worn(&account, &upload);
        wanted.then_some(upload)
    }

    /// The selected skin as an upload, or why it cannot be one.
    fn selected_upload(&self) -> Result<SkinUpload, String> {
        match self.selection {
            SkinSelection::Preset(i) => {
                let preset = &SKIN_PRESETS[i.min(SKIN_PRESETS.len() - 1)];
                folamc_ui_kit::assets::EmbeddedAssets::get(preset.asset)
                    .map(|file| SkinUpload {
                        png: file.data.to_vec(),
                        slim: preset.slim,
                    })
                    .ok_or_else(|| "The selected skin's PNG could not be read.".into())
            }
            SkinSelection::Saved(i) => self
                .saved
                .get(i)
                .and_then(|skin| {
                    let png = std::fs::read(saved_png_path(skin)?).ok()?;
                    Some(SkinUpload {
                        png,
                        slim: skin.slim,
                    })
                })
                .ok_or_else(|| "The selected skin's PNG could not be read.".into()),
            SkinSelection::Account => Err(
                "This is already the account's active skin — pick a preset or a saved skin first."
                    .into(),
            ),
        }
    }

    /// Put a skin on the Your-skin card. The 2D head avatar (the
    /// account-switcher chip) and the still 3D figure rasterize once here.
    fn show_account_skin(&mut self, name: String, path: PathBuf, slim: bool) {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Some(rgba) = crate::launcher::skins::head_avatar(&bytes, 8) {
                self.account_avatar = Some(avatar_image(rgba));
            }
        }
        if let Some(mut tex) = skin3d::SkinTexture::from_png(&path) {
            tex.slim = slim;
            self.account_figure = Some(skin3d::render_player_sized(&tex, 18.0, 6.0, 1.0, 96, 192));
        }
        self.account = Some(AccountSkinInfo { name, path, slim });
        // The big preview may be showing the account's previous skin.
        self.generation = self.generation.wrapping_add(1);
    }

    /// Drop a deleted skin; a selection behind it moves along.
    fn forget_saved(&mut self, index: usize, now_ms: f64) {
        self.saved.remove(index);
        if index < self.saved_frames.len() {
            self.saved_frames.remove(index);
        }
        match self.selection {
            SkinSelection::Saved(i) if i == index => self.select(SkinSelection::Preset(0), now_ms),
            SkinSelection::Saved(i) if i > index => self.selection = SkinSelection::Saved(i - 1),
            _ => {}
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// Advance the animation: the walk cycle's phase and the idle
    /// turntable. Returns true while anything animates (so the caller
    /// keeps requesting animation frames).
    pub fn is_animating(&mut self, now_ms: f64) -> bool {
        let _ = self.preview_t.sample(now_ms);
        let elapsed_ms = now_ms - self.ticked_ms;
        self.ticked_ms = now_ms;
        if self.walking {
            let strides = (elapsed_ms / WALK_STRIDE_MS).fract() as f32;
            self.walk_phase =
                (self.walk_phase + strides * std::f32::consts::TAU) % std::f32::consts::TAU;
        }
        if self.drag_last.is_none() && now_ms - self.last_interaction_ms > 4000.0 {
            let turned = (elapsed_ms * IDLE_SPIN_DEG_PER_MS) % 360.0;
            self.preview_yaw = (self.preview_yaw + turned as f32) % 360.0;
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
                    .and_then(|skin| {
                        let mut tex = SkinTexture::from_png(&saved_png_path(skin)?)?;
                        tex.slim = skin.slim;
                        Some(tex)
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
    /// re-rasterize; coarser steps show up as judder.
    pub fn frame_for_view(&mut self) -> Option<Arc<RenderImage>> {
        let yaw_bucket = yaw_bucket(self.preview_yaw);
        let pitch_bucket = (self.preview_pitch / 2.5).round() as i32;
        let zoom_bucket = (self.preview_zoom * 8.0).round() as i32;
        let phase_bucket = if self.walking {
            phase_bucket(self.walk_phase)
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
            let tex = SkinTexture::from_png(&saved_png_path(self.saved.get(idx)?)?)?;
            self.saved_frames[idx] = Some(skin3d::render_head(&tex, 22.0, 4.0, 72, 72));
        }
        self.saved_frames[idx].clone()
    }
}

/// The active account's name when skins can be uploaded to it.
fn active_microsoft_account() -> Option<String> {
    if crate::launcher::data::active_account_kind() != Some("microsoft") {
        return None;
    }
    crate::launcher::data::active_username()
}

fn saved_png_path(skin: &SavedSkin) -> Option<PathBuf> {
    Some(skin.png_path(&saved_skins::skins_dir().ok()?))
}

fn saved_skin_card(
    index: usize,
    skin: SavedSkin,
    selected: bool,
    thumb: Option<Arc<RenderImage>>,
    view: WeakEntity<JavaClientView>,
) -> AnyElement {
    let delete_view = view.clone();
    MaterialCard::new(format!("java-saved-skin-{index}"), CardVariant::Filled)
        .selected(selected)
        .rounded(sx(20.0))
        .w(sx(156.0))
        .h(sx(126.0))
        .accessibility_label(skin.name.clone())
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| this.wear_saved_skin(index, cx));
        })
        .child(
            div()
                .relative()
                .size_full()
                .p(rem(8.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(rem(6.0))
                .child(
                    div()
                        .size(sx(48.0))
                        .rounded(sx(12.0))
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
                        .max_w(sx(120.0))
                        .truncate()
                        .child(skin.name),
                )
                .child(
                    div().absolute().top(sx(4.0)).right(sx(4.0)).child(
                        IconButton::new(
                            format!("java-saved-skin-delete-{index}"),
                            button_icon("close"),
                            "Delete skin",
                        )
                        .button_size(ButtonSize::ExtraSmall)
                        .on_click(move |_, _, cx| {
                            // The card underneath would wear the skin.
                            cx.stop_propagation();
                            let _ = delete_view
                                .update(cx, |this, cx| this.delete_saved_skin(index, cx));
                        }),
                    ),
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
    /// Fetch the signed-in account's ACTIVE skin in the background: the
    /// launcher-core walk refreshes a stale Microsoft session first, then
    /// hits the profile API (session-server UUID fallback), downloads the
    /// texture into the on-disk cache and answers `(path, variant, name)`.
    /// The Your-skin card's avatar + figure are rasterized once on arrival.
    pub(super) fn fetch_account_skin(&mut self, cx: &mut Context<Self>) {
        self.skin_state.account_fetching = true;
        let revision = self.skin_state.account_revision;
        self.skin_state.account_error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::launcher::skins::fetch_account_skin_blocking() })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.skin_state.account_revision != revision {
                    return;
                }
                view.skin_state.account_fetching = false;
                match result {
                    Ok((path, variant, player)) => {
                        let slim = variant == crate::launcher::skins::SkinVariant::Slim;
                        view.skin_state.show_account_skin(player, path, slim);
                        // The skin may have been changed outside the launcher.
                        view.skin_state.worn = None;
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
    /// API. On success the Your-skin card shows what the account now wears.
    pub(super) fn upload_selected_skin(&mut self, cx: &mut Context<Self>) {
        let Some(account) = active_microsoft_account() else {
            self.skin_state.set_status(
                Some("Uploading needs your Microsoft account active — switch to it in the account menu first.".into()),
                true,
            );
            cx.notify();
            return;
        };
        let upload = match self.skin_state.selected_upload() {
            Ok(upload) => upload,
            Err(message) => {
                self.skin_state.set_status(Some(message), true);
                cx.notify();
                return;
            }
        };
        self.start_skin_upload(account, upload, cx);
    }

    /// Clicking a saved skin wears it: the account gets it too, unless it
    /// already has.
    fn wear_saved_skin(&mut self, index: usize, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.skin_state.select(SkinSelection::Saved(index), now);
        cx.notify();
        let Some(account) = active_microsoft_account() else {
            self.skin_state.set_status(
                Some("Preview only — wearing a skin needs your Microsoft account active.".into()),
                false,
            );
            return;
        };
        match self.skin_state.selected_upload() {
            // A click during another upload still has to win over it.
            Ok(upload)
                if self.skin_state.upload_busy || !self.skin_state.is_worn(&account, &upload) =>
            {
                self.start_skin_upload(account, upload, cx)
            }
            Ok(_) => {}
            Err(message) => self.skin_state.set_status(Some(message), true),
        }
    }

    /// One upload runs at a time; the latest request waits for its turn.
    fn start_skin_upload(&mut self, account: String, upload: SkinUpload, cx: &mut Context<Self>) {
        if self.skin_state.upload_busy {
            self.skin_state.upload_next = Some((account, upload));
            return;
        }
        self.skin_state.upload_busy = true;
        self.skin_state
            .set_status(Some("Uploading your skin…".into()), false);
        cx.spawn(async move |this, cx| {
            let sent = upload.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    use crate::launcher::skins::{cache_uploaded_skin, upload_skin_blocking};
                    upload_skin_blocking(&sent.png, sent.slim)?;
                    Ok::<_, anyhow::Error>(cache_uploaded_skin(&sent.png)?)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.skin_state.upload_busy = false;
                let active = active_microsoft_account();
                match result {
                    Ok(path) => {
                        tracing::info!(
                            "Skin uploaded — {} model",
                            if upload.slim { "slim" } else { "classic" }
                        );
                        view.skin_state
                            .set_status(Some("Your account now wears this skin.".into()), false);
                        // Shown from the uploaded file: Mojang can keep
                        // answering with the old skin for a while. After an
                        // account switch the card belongs to someone else.
                        if active.as_deref() == Some(account.as_str()) {
                            view.skin_state.account_revision += 1;
                            view.skin_state.account_fetching = false;
                            view.skin_state.account_error = None;
                            view.skin_state
                                .show_account_skin(account.clone(), path, upload.slim);
                        }
                        view.skin_state.worn = Some((account, upload));
                    }
                    Err(e) => {
                        view.skin_state
                            .set_status(Some(format!("Upload failed: {e:#}")), true);
                        tracing::error!("Skin upload failed: {e:#}");
                    }
                }
                let next = view.skin_state.take_next_upload(active.as_deref());
                if let (Some(account), Some(next)) = (active, next) {
                    view.start_skin_upload(account, next, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_saved_skins(&mut self) {
        let loaded = saved_skins::skins_dir().and_then(|dir| saved_skins::list(&dir));
        match loaded {
            Ok(skins) => self.skin_state.saved = skins,
            Err(e) => {
                tracing::warn!("Loading the saved skins failed: {e:#}");
                self.skin_state
                    .set_status(Some(format!("Couldn't load your saved skins: {e:#}")), true);
            }
        }
    }

    fn delete_saved_skin(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(skin) = self.skin_state.saved.get(index) else {
            return;
        };
        let removed =
            saved_skins::skins_dir().and_then(|dir| saved_skins::remove(&dir, &skin.id));
        match removed {
            Ok(()) => {
                tracing::info!("Saved skin deleted — {}", skin.id);
                let now = self.now_ms();
                self.skin_state.forget_saved(index, now);
            }
            Err(e) => {
                tracing::error!("Deleting the skin failed: {e:#}");
                self.skin_state
                    .set_status(Some(format!("Couldn't delete the skin: {e:#}")), true);
            }
        }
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
                .size(sx(56.0))
                .rounded(sx(12.0))
                .into_any_element(),
            None => div()
                .size(sx(56.0))
                .rounded(sx(12.0))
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
                .w(sx(48.0))
                .h(sx(96.0))
                .into_any_element(),
            None => div().into_any_element(),
        };

        MaterialCard::new("java-skin-account", CardVariant::Filled)
            .selected(selected)
            .rounded(sx(22.0))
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
                .w(sx(176.0))
                .h(sx(352.0))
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
            .w(sx(360.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(rem(16.0))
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
                            .w(sx(260.0))
                            .h(sx(360.0))
                            .rounded(sx(36.0))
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
                                let dy = f32::from(ev.delta.pixel_delta(sx(20.0)).y);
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
            // A short window scrolls the controls; the stage keeps the wheel
            // for its zoom.
            .child(
                smooth_scroll_list("java-skin-controls-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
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
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(rem(8.0))
                            .child(
                                // The walk cycle runs by default — the button
                                // parks the model for a still look.
                                material_button("java-skin-walk", ButtonVariant::Tonal)
                                    .button_size(ButtonSize::Small)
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
                                    .button_size(ButtonSize::Small)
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
                        |el, s| el.child(s.w_full().min_w_0()),
                    )
                    .child(
                        material_button("java-skin-edit", ButtonVariant::Tonal)
                            .button_size(ButtonSize::Small)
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
                    ),
            );

        // Right: Your skin + Saved skins + Default skins, one scrolling page.
        let mut right = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .pt(rem(24.0))
            .pr(rem(24.0))
            .pb(rem(20.0));

        // The account skin fetch runs once per Java-client lifetime — the
        // first visit of the Skins tab kicks it off (the Settings ▸ Account
        // section re-triggers it for its avatars). The card renders the
        // fetching state until the background walk answers.
        if !self.skin_state.account_fetch_started {
            self.skin_state.account_fetch_started = true;
            self.fetch_account_skin(cx);
        }
        right = right.child(self.render_account_skin_section(cx));

        if !self.skin_state.saved_loaded {
            self.skin_state.saved_loaded = true;
            self.load_saved_skins();
        }

        // Saved skins section.
        let mut saved_row = div().flex().flex_row().flex_wrap().gap(rem(10.0));
        // Add-skin drop card.
        saved_row = saved_row.child(
            MaterialCard::new("java-skin-add", CardVariant::Filled)
                .rounded(sx(20.0))
                .w(sx(156.0))
                .h(sx(126.0))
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
                                .size(sx(38.0))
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
                    .w(sx(48.0))
                    .h(sx(96.0))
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
                .rounded(sx(22.0))
                .w(sx(176.0))
                .h(sx(196.0))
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
                .child(grid),
        );

        // Bottom demo-account banner.
        let banner = MaterialCard::new("java-skin-banner", CardVariant::Filled)
            .rounded(sx(22.0))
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
                            .size(sx(36.0))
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
                                tracing::debug!("Skin sign-in clicked");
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
                    .child(
                        smooth_scroll_list("java-skins-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(right),
                    ),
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

#[cfg(test)]
mod tests {
    use super::{SavedSkin, SkinSelection, SkinState, SkinUpload, SKIN_PRESETS};

    fn state_with_saved(names: &[&str]) -> SkinState {
        let mut state = SkinState::new(0.0);
        state.saved = names
            .iter()
            .map(|name| SavedSkin {
                id: name.to_string(),
                name: name.to_string(),
                slim: false,
            })
            .collect();
        state
    }

    #[test]
    fn deleting_a_skin_keeps_the_selected_one_selected() {
        let mut state = state_with_saved(&["a", "b", "c"]);
        state.select(SkinSelection::Saved(2), 0.0);
        state.forget_saved(0, 0.0);
        assert_eq!(state.selection, SkinSelection::Saved(1));
        assert_eq!(state.saved[1].name, "c");
    }

    #[test]
    fn deleting_the_selected_skin_falls_back_to_a_default() {
        let mut state = state_with_saved(&["a", "b"]);
        state.select(SkinSelection::Saved(1), 0.0);
        state.forget_saved(1, 0.0);
        assert_eq!(state.selection, SkinSelection::Preset(0));
    }

    #[test]
    fn a_waiting_upload_never_reaches_another_account() {
        let upload = || SkinUpload {
            png: vec![1],
            slim: false,
        };
        let mut state = SkinState::new(0.0);
        for active in [Some("Bob"), None] {
            state.upload_next = Some(("Alice".into(), upload()));
            assert!(state.take_next_upload(active).is_none());
            assert!(state.upload_next.is_none());
        }

        state.upload_next = Some(("Alice".into(), upload()));
        assert!(state.take_next_upload(Some("Alice")).is_some());

        state.worn = Some(("Alice".into(), upload()));
        state.upload_next = Some(("Alice".into(), upload()));
        assert!(state.take_next_upload(Some("Alice")).is_none());
    }

    #[test]
    fn an_applied_skin_replaces_the_account_card_and_the_preview() {
        let dir = std::env::temp_dir().join(format!("folamc-worn-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = SkinState::new(0.0);
        state.selection = SkinSelection::Account;
        let mut wear = |preset: usize| {
            let file =
                folamc_ui_kit::assets::EmbeddedAssets::get(SKIN_PRESETS[preset].asset).unwrap();
            let path = dir.join(format!("{preset}.png"));
            std::fs::write(&path, &file.data).unwrap();
            state.show_account_skin("Player".into(), path, SKIN_PRESETS[preset].slim);
            let frame = state.frame_for_view().unwrap();
            (state.account.clone().unwrap().slim, frame.as_bytes(0).unwrap().to_vec())
        };

        let (steve_slim, steve) = wear(0);
        let (alex_slim, alex) = wear(1);

        let _ = std::fs::remove_dir_all(&dir);
        assert!(!steve_slim && alex_slim);
        assert!(steve != alex, "the preview kept the old skin");
    }
}
