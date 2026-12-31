//! Root view: transitions from Login into the Select Mode screen using
//! Material 3 Expressive spring morphing physics.

use gpui_kit::base::{spring, Spring};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use gpui_kit_material::shapes::{ShapeFrame, ShapeKind};
use std::time::Duration;

fn rgba_hex(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    rgba((hex << 8) | a)
}

use crate::lib::javaclient::JavaClientView;
use crate::lib::loginscreen::LoginView;
use crate::lib::modeselect::ModeSelectView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RootScreen {
    Login,
    ModeSelect,
    JavaClient,
}

pub struct RootView {
    screen: RootScreen,
    prev_screen: RootScreen,
    transitioning: bool,
    /// When the running morph began; it ends 0.85 s after this, however
    /// long the launcher was idle before it.
    transition_started: std::time::Instant,
    transition_gen: u64,
    morph_id: Option<&'static str>,
    morph_initialized: bool,
    login: Option<Entity<LoginView>>,
    mode_select: Option<Entity<ModeSelectView>>,
    java_client: Option<Entity<JavaClientView>>,
    splash_active: bool,
    splash_started: std::time::Instant,
    splash_icon_primed: bool,
    splash_content_primed: bool,
    /// The startup screen, deserialized from `startupscreen.xml`.
    splash_xml: folamc_ui_kit::xml::XmlScreen,
}

impl RootView {
    /// The screens' navigation handle: three closures capturing this view's
    /// entity, registered once and handed to every screen constructor.
    fn nav_handle(this: &WeakEntity<Self>) -> folamc_screens::nav::RootNav {
        use folamc_screens::nav::RootNav;
        let open = |target: RootTarget| {
            let weak = this.clone();
            move |cx: &mut gpui_kit::App| {
                let _ = weak.update(cx, |root, cx| match target {
                    RootTarget::ModeSelect => root.open_mode_select(cx),
                    RootTarget::Login => root.open_login(cx),
                    RootTarget::JavaClient => root.open_java_client(cx),
                });
            }
        };
        RootNav {
            open_mode_select: std::sync::Arc::new(open(RootTarget::ModeSelect)),
            open_login: std::sync::Arc::new(open(RootTarget::Login)),
            open_java_client: std::sync::Arc::new(open(RootTarget::JavaClient)),
        }
    }
}

#[derive(Clone, Copy)]
enum RootTarget {
    ModeSelect,
    Login,
    JavaClient,
}

impl RootView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let this = cx.entity().downgrade();
        let nav = Self::nav_handle(&this);

        // The returning-Microsoft jump: a signed-in Microsoft account skips
        // the login screen entirely — the launcher opens straight onto its
        // destination (JavaClient when an engine was chosen before,
        // ModeSelect otherwise), exactly where the login screen's own
        // buttons lead. The login screen stays for the first sign-in, the
        // "Not now" path and signed-out returns.
        let returning_microsoft = crate::launcher::data::has_microsoft_account();
        let engine_chosen = crate::launcher::data::load_settings()
            .map(|s| matches!(s.engine.as_deref(), Some("java" | "rust")))
            .unwrap_or(false);

        let (screen, login, mode_select, java_client) = if returning_microsoft {
            if engine_chosen {
                // Straight into the launcher: the Java client on its Home
                // tab, Discord presence included.
                let jc = cx.new(|cx| JavaClientView::new(nav.clone(), cx));
                jc.update(cx, |view, _cx| view.sync_discord_presence());
                (RootScreen::JavaClient, None, None, Some(jc))
            } else {
                crate::launcher::discord::set_activity(crate::launcher::discord::Activity::mode_select());
                let ms = cx.new(|cx| ModeSelectView::new(nav.clone(), cx));
                (RootScreen::ModeSelect, None, Some(ms), None)
            }
        } else {
            let login = cx.new(|cx| LoginView::new(nav.clone(), cx));
            (RootScreen::Login, Some(login), None, None)
        };

        // Refresh the returning user's account on the way in: the stored
        // session is silently refreshed in the background (the whole
        // Microsoft chain re-signed and persisted, the same walk as the
        // account manager's "Update profile"), so the launcher greets a
        // live account instead of a stale one. Best-effort — a failure
        // only logs (the sign-in itself still works until the token dies).
        if returning_microsoft {
            let refresh_token = crate::launcher::auth::load_session()
                .ok()
                .filter(|s| !s.ms_refresh_token.is_empty())
                .map(|s| s.ms_refresh_token);
            if let Some(refresh_token) = refresh_token {
                cx.spawn(async move |_this, _cx| {
                    let result = _cx
                        .background_executor()
                        .spawn(async move {
                            crate::launcher::auth::refresh_session_blocking(&refresh_token)
                        })
                        .await;
                    match result {
                        Ok(fresh) => {
                            let name = fresh.username.clone();
                            if let Err(e) = crate::launcher::auth::save_session(&fresh) {
                                tracing::warn!("Startup session save failed: {e}");
                            } else {
                                let _ = crate::launcher::data::save_microsoft_session(
                                    &fresh.username,
                                    &fresh.mc_access_token,
                                    &fresh.ms_refresh_token,
                                    &fresh.uuid,
                                );
                            }
                            tracing::info!("Account refreshed on login for {name}");
                        }
                        Err(e) => {
                            tracing::warn!("Startup account refresh failed: {e}");
                        }
                    }
                })
                .detach();
            }
        }

        Self {
            screen,
            prev_screen: screen,
            transitioning: false,
            transition_started: std::time::Instant::now(),
            transition_gen: 0,
            morph_id: None,
            morph_initialized: false,
            login,
            mode_select,
            java_client,
            splash_active: true,
            splash_started: std::time::Instant::now(),
            splash_icon_primed: false,
            splash_content_primed: false,
            splash_xml: folamc_ui_kit::xml::XmlScreen::parse(include_str!("startupscreen.xml",))
                .unwrap_or_default(),
        }
    }

    /// Close the login UI and open Select Mode with a morph + bounce spring.
    pub fn open_mode_select(&mut self, cx: &mut Context<Self>) {
        if self.transitioning || self.screen == RootScreen::ModeSelect {
            return;
        }
        // A user-driven navigation ends the splash NOW. While the splash
        // overlay fades out, the login card underneath is already
        // clickable — and a "Not now" click landing during the splash
        // froze the transition timer (the splash branch returns before
        // the timer ticks), so the engine-select entrance played UNDER
        // the splash and the whole login→mode morph replayed a second
        // time once it ended (video 2: "click Not now too fast and the
        // animation starts 2 times"). Ending the splash here runs the
        // morph exactly once.
        self.splash_active = false;
        self.begin_transition(self.screen, RootScreen::ModeSelect);

        if self.mode_select.is_none() {
            let this = cx.entity().downgrade();
            let nav = Self::nav_handle(&this);
            self.mode_select = Some(cx.new(|cx| ModeSelectView::new(nav, cx)));
        }
        crate::launcher::discord::set_activity(crate::launcher::discord::Activity::mode_select());
        self.transition_started = std::time::Instant::now();
        cx.notify();
    }

    /// Leave the screen for `to`. Only the pairs a render branch draws
    /// morph — Login→ModeSelect, ModeSelect→JavaClient and
    /// JavaClient→ModeSelect; any other pair (Logout's JavaClient→Login)
    /// switches at once instead of blocking navigation for a morph that
    /// never shows. True when a morph runs.
    fn begin_transition(&mut self, from: RootScreen, to: RootScreen) -> bool {
        let drawn = matches!(
            (from, to),
            (RootScreen::Login, RootScreen::ModeSelect)
                | (RootScreen::ModeSelect, RootScreen::JavaClient)
                | (RootScreen::JavaClient, RootScreen::ModeSelect)
        );
        self.prev_screen = from;
        self.screen = to;
        self.transitioning = drawn;
        self.morph_id = None;
        self.morph_initialized = false;
        if drawn {
            self.transition_gen = self.transition_gen.wrapping_add(1);
            self.morph_id = Some(Box::leak(
                format!("root-morph-{}", self.transition_gen).into_boxed_str(),
            ));
        }
        drawn
    }

    /// Return to the login screen (used by Logout): no morph is drawn for
    /// it, so the switch is at once.
    pub fn open_login(&mut self, cx: &mut Context<Self>) {
        if self.transitioning || self.screen == RootScreen::Login {
            return;
        }
        // Same splash rule as open_mode_select: a user-driven navigation
        // always beats the fade-out.
        self.splash_active = false;
        crate::launcher::discord::set_activity(crate::launcher::discord::Activity::login());
        self.begin_transition(self.screen, RootScreen::Login);
        // Recreate the login view (it was dropped when leaving Login).
        if self.login.is_none() {
            let this = cx.entity().downgrade();
            let nav = Self::nav_handle(&this);
            self.login = Some(cx.new(|cx| LoginView::new(nav, cx)));
        }
        self.transition_started = std::time::Instant::now();
        cx.notify();
    }

    pub fn open_java_client(&mut self, cx: &mut Context<Self>) {
        if self.transitioning || self.screen == RootScreen::JavaClient {
            return;
        }
        // Same splash rule as open_mode_select: a user-driven navigation
        // always beats the fade-out (a "Choose Java"/"Choose Rust" click
        // can land while the returning user's first screen is still
        // fading in under the splash).
        self.splash_active = false;
        self.begin_transition(self.screen, RootScreen::JavaClient);
        if self.java_client.is_none() {
            let this = cx.entity().downgrade();
            let nav = Self::nav_handle(&this);
            self.java_client = Some(cx.new(|cx| JavaClientView::new(nav, cx)));
        } else if let Some(java_client) = self.java_client.clone() {
            // Already created (returning from Select Mode): show the engine
            // picked there and put its current screen back on Discord.
            java_client.update(cx, |view, cx| {
                view.sync_engine(cx);
                view.sync_discord_presence();
            });
        }
        self.transition_started = std::time::Instant::now();
        cx.notify();
    }
}

impl Drop for RootView {
    fn drop(&mut self) {
        // Clear the Discord card instead of waiting for the pipe to die.
        crate::launcher::discord::shutdown();
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.splash_active {
            let now_ms = self.splash_started.elapsed().as_secs_f64() * 1000.0;

            let icon_policy = Spring::new(Duration::from_millis(820)).with_damping(0.56);
            let icon_p_raw = if !self.splash_icon_primed {
                let _ = spring("splash-icon-pop", 0.0, icon_policy, window, cx);
                self.splash_icon_primed = true;
                0.0
            } else {
                spring("splash-icon-pop", 1.0, icon_policy, window, cx)
            };

            let content_policy = Spring::new(Duration::from_millis(960)).with_damping(0.78);
            let content_p_raw = if now_ms < 1150.0 {
                0.0
            } else if !self.splash_content_primed {
                let _ = spring("splash-content-up", 0.0, content_policy, window, cx);
                self.splash_content_primed = true;
                0.0
            } else {
                spring("splash-content-up", 1.0, content_policy, window, cx)
            };
            let content_p = content_p_raw.clamp(0.0, 1.0);

            let drop_t = ((now_ms - 1150.0) / 1900.0).max(0.0) as f32;
            let icon_scale = 0.70 + 0.30 * icon_p_raw;

            if now_ms > 3500.0 {
                self.splash_active = false;
            }
            window.request_animation_frame();
            cx.notify();

            let vp = window.viewport_size();
            let vp_h: f32 = vp.height.into();
            let content_slide = (1.0 - content_p) * (vp_h * 0.45);

            let screen_el = match self.screen {
                RootScreen::Login => div()
                    .size_full()
                    .when_some(self.login.clone(), |el, l| el.child(l))
                    .into_any_element(),
                RootScreen::ModeSelect => div()
                    .size_full()
                    .when_some(self.mode_select.clone(), |el, ms| el.child(ms))
                    .into_any_element(),
                RootScreen::JavaClient => div()
                    .size_full()
                    .when_some(self.java_client.clone(), |el, jc| el.child(jc))
                    .into_any_element(),
            };

            // The startup screen is declarative: `startupscreen.xml` owns the
            // icon/wordmark stack and its M3 Expressive entrances. The host
            // feeds the launcher icon asset and the splash timer's exit
            // progress, so the splash stays one XML screen end to end.
            self.splash_xml.set("splash.exit", drop_t.clamp(0.0, 1.0));
            self.splash_xml.slot(
                "icon",
                crate::lib::assets::launcher_icon(112.0 * icon_scale, 1280.0, 1.0)
                    .into_any_element(),
            );
            let splash = self.splash_xml.render(window, cx);

            return div()
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(color(ColorRole::SURFACE))
                // Occludes: the splash takes every click while it is up.
                .child(div().absolute().inset_0().occlude().child(splash))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .mt(px(content_slide))
                        .opacity(content_p)
                        .child(screen_el),
                )
                .into_any_element();
        }

        // The morph runs its 0.85 s from the moment it began (`transition_started`), not
        // from the last frame drawn: after an idle launcher that gap used to end a
        // transition on its very first frame.
        if self.transitioning {
            if self.transition_started.elapsed().as_secs_f32() >= 0.85 {
                self.transitioning = false;
                self.morph_id = None;
                self.morph_initialized = false;
                if self.screen == RootScreen::ModeSelect {
                    self.login = None;
                }
            }
            window.request_animation_frame();
            cx.notify();
        }

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();

        let mut p_raw: f32 = 1.0;
        if self.transitioning {
            if let Some(id) = self.morph_id {
                let policy = Spring::new(Duration::from_millis(550)).with_damping(0.55);
                if !self.morph_initialized {
                    let _ = spring(id, 0.0, policy, window, cx);
                    self.morph_initialized = true;
                    p_raw = 0.0;
                } else {
                    p_raw = spring(id, 1.0, policy, window, cx);
                }
            }
        }
        let p = p_raw.clamp(0.0, 1.0);

        if self.transitioning
            && self.prev_screen == RootScreen::Login
            && self.screen == RootScreen::ModeSelect
        {
            let frame_w = 560.0 + (vp_w - 560.0) * p_raw;
            let frame_h = 460.0 + (vp_h - 460.0) * p_raw;
            let frame_r = (24.0 * (1.0 - p)).max(0.0);

            return div()
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(color(ColorRole::SURFACE))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity((1.0 - p).max(0.0))
                        .mt(px(20.0 * p))
                        .when_some(self.login.clone(), |el, login| el.child(login)),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(p)
                        .child(
                            div()
                                .w(px(frame_w.max(1.0)))
                                .h(px(frame_h.max(1.0)))
                                .rounded(px(frame_r))
                                .overflow_hidden()
                                .when_some(self.mode_select.clone(), |el, ms| {
                                    el.child(div().size_full().child(ms))
                                }),
                        ),
                )
                // Nothing under the morph is pressed until it has ended: the layers
                // take no clicks while they are invisible.
                .child(div().absolute().inset_0().occlude())
                .into_any_element();
        }

        let is_mode_to_java = self.transitioning
            && self.prev_screen == RootScreen::ModeSelect
            && self.screen == RootScreen::JavaClient;
        let is_java_to_mode = self.transitioning
            && self.prev_screen == RootScreen::JavaClient
            && self.screen == RootScreen::ModeSelect;

        if is_mode_to_java || is_java_to_mode {
            window.request_animation_frame();
            let bounce = p_raw;
            let ease = p;

            // Rounded frame expands/collapses with spring overshoot
            let frame_inset = (28.0 * (1.0 - bounce)).max(0.0);
            let frame_radius = (32.0 * (1.0 - bounce)).clamp(0.0, 40.0);
            let slide = if is_mode_to_java {
                -18.0 * (1.0 - bounce)
            } else {
                18.0 * (1.0 - bounce)
            };

            // M3 Expressive morphing shape veil (Cookie12Sided <-> SoftBurst)
            let veil = {
                let target_x = if is_mode_to_java {
                    vp_w * (0.62 - 0.12 * ease)
                } else {
                    vp_w * (0.50 + 0.10 * ease)
                };
                let target_y = vp_h * 0.50;
                let side_factor = 0.38 + 1.18 * bounce;
                let side = vp_w.max(vp_h) * side_factor;
                let rot = if is_mode_to_java {
                    -14.0 + 20.0 * bounce
                } else {
                    8.0 - 18.0 * bounce
                };
                let t = ease;
                let main_alpha = 0.85 * (1.0 - ease).powi(2);
                let halo_alpha = 0.30 * (1.0 - ease);

                div().absolute().inset_0().overflow_hidden().child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let mut center = bounds.center();
                            center.x = px(target_x);
                            center.y = px(target_y);
                            let (from, to, main_hex, halo_hex) = if is_mode_to_java {
                                (
                                    ShapeKind::Cookie12Sided,
                                    ShapeKind::SoftBurst,
                                    0x28418F,
                                    0xB4C5FF,
                                )
                            } else {
                                (
                                    ShapeKind::SoftBurst,
                                    ShapeKind::Cookie9Sided,
                                    0x3B1E1C,
                                    0xFFB4A8,
                                )
                            };
                            let frame = ShapeFrame {
                                rotation_degrees: rot,
                                ..ShapeFrame::morph(from, to, t)
                            };
                            if let Some(path) = frame.path(center, side) {
                                window.paint_path(path, rgba_hex(main_hex, main_alpha));
                            }
                            if halo_alpha > 0.004 {
                                let halo = ShapeFrame {
                                    rotation_degrees: -rot * 0.6,
                                    ..ShapeFrame::still(ShapeKind::SoftBurst)
                                };
                                if let Some(path) = halo.path(center, side * 0.82) {
                                    window.paint_path(path, rgba_hex(halo_hex, halo_alpha));
                                }
                            }
                        },
                    )
                    .size_full(),
                )
            };

            let old_layer = if is_mode_to_java {
                div()
                    .absolute()
                    .left(px(frame_inset * 0.5))
                    .top(px(frame_inset * 0.5 + slide * 0.35))
                    .right(px(frame_inset * 0.5))
                    .bottom(px(frame_inset * 0.5))
                    .rounded(px(frame_radius))
                    .overflow_hidden()
                    .opacity((1.0 - ease).max(0.0))
                    .when_some(self.mode_select.clone(), |el, ms| el.child(ms))
            } else {
                div()
                    .absolute()
                    .left(px(frame_inset * 0.5))
                    .top(px(frame_inset * 0.5 - slide * 0.35))
                    .right(px(frame_inset * 0.5))
                    .bottom(px(frame_inset * 0.5))
                    .rounded(px(frame_radius))
                    .overflow_hidden()
                    .opacity((1.0 - ease).max(0.0))
                    .when_some(self.java_client.clone(), |el, jc| el.child(jc))
            };

            let new_layer = if is_mode_to_java {
                div()
                    .absolute()
                    .left(px(frame_inset))
                    .top(px(frame_inset + slide * 0.65))
                    .right(px(frame_inset))
                    .bottom(px(frame_inset))
                    .rounded(px(frame_radius))
                    .overflow_hidden()
                    .opacity(ease)
                    .when_some(self.java_client.clone(), |el, jc| el.child(jc))
            } else {
                div()
                    .absolute()
                    .left(px(frame_inset))
                    .top(px(frame_inset - slide * 0.65))
                    .right(px(frame_inset))
                    .bottom(px(frame_inset))
                    .rounded(px(frame_radius))
                    .overflow_hidden()
                    .opacity(ease)
                    .when_some(self.mode_select.clone(), |el, ms| el.child(ms))
            };

            return div()
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(color(ColorRole::SURFACE))
                .child(veil)
                .child(old_layer)
                .child(new_layer)
                // Nothing under the morph is pressed until it has ended: the layers
                // take no clicks while they are invisible.
                .child(div().absolute().inset_0().occlude())
                .into_any_element();
        }

        match self.screen {
            RootScreen::Login => div()
                .size_full()
                .when_some(self.login.clone(), |el, login| el.child(login))
                .into_any_element(),
            RootScreen::ModeSelect => div()
                .size_full()
                .when_some(self.mode_select.clone(), |el, ms| el.child(ms))
                .into_any_element(),
            RootScreen::JavaClient => div()
                .size_full()
                .when_some(self.java_client.clone(), |el, jc| el.child(jc))
                .into_any_element(),
        }
    }
}
