//! Login flow with a single, unified Material 3 Expressive morph spring.
//!
//! Caelestia-style: one shared morph animation drives the card frame
//! (height + corner radius + tint) and the content cross-fade together.
//! The spring's overshoot past 1.0 IS the bounce — bounce and morph happen
//! in the same single motion, not as two phases.
//!
//! Accents use the Microsoft-style purple family (Fluent / M365 periwinkle
//! indigo), replacing the previous blue:
//! - light fill  `0xCFC6FF`   (was `0xB4C5FF` light blue)
//! - deep ink    `0x2B1C7B`   (was `0x002A78` navy)
//! - outline     `0x8379A8` / `0xC5BFE3` (was blue-gray pair)
//!
//! A third page (`offline.rs`) rides the same morph, and only in a build
//! made with the switch on (`crate::env_switch_on`): its pill is the one
//! door into it, and the welcome page leaves the pill's slot out of the
//! layout otherwise.

use crate::scale::sx;
use gpui_kit::base::{spring, Spring};
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use std::time::{Duration, Instant};

pub mod microsoft;
pub mod offline;

use self::microsoft::MicrosoftLogin;
use self::offline::OfflineLogin;
use crate::nav::RootNav;
use folamc_ui_kit::gui::button_icon;
use folamc_ui_kit::m3pill::{m3_pill, rgba_hex, M3PillState, M3PillVariant};
use folamc_ui_kit::xml::XmlScreen;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoginScreen {
    Welcome,
    Microsoft,
    /// The one-field page behind the build switch (`offline.rs`).
    Offline,
}

/// The Microsoft four-square logo mark (Fluent brand colors). `size` is
/// design pixels; the UI's scale applies to the mark, its gap and cells.
pub(crate) fn ms_logo(size: f32) -> Div {
    let gap = size * 0.08;
    let cell = (size - gap) / 2.0;
    let square = |hex: u32| div().size(sx(cell)).bg(rgba_hex(hex, 1.0));
    div()
        .size(sx(size))
        .flex()
        .flex_col()
        .gap(sx(gap))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(sx(gap))
                .child(square(0xF25022))
                .child(square(0x7FBA00)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(sx(gap))
                .child(square(0x00A4EF))
                .child(square(0xFFB900)),
        )
}

/// Decorative M3 Expressive shapes in Microsoft purple, painted behind the
/// login card content (low-alpha, non-interactive). Their sizes are design
/// pixels, drawn in the UI's scale.
pub(crate) fn login_shape_deco() -> impl IntoElement {
    use gpui_kit_material::shapes::{ShapeFrame, ShapeKind};

    div().absolute().inset_0().overflow_hidden().child(
        canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let scale = crate::scale::ui_scale();
                // Top-right cookie.
                let mut center = bounds.center();
                center.x = center.x + bounds.size.width * 0.5 - sx(46.0);
                center.y = center.y - bounds.size.height * 0.5 + sx(40.0);
                let frame = ShapeFrame {
                    rotation_degrees: 18.0,
                    ..ShapeFrame::still(ShapeKind::Cookie12Sided)
                };
                if let Some(path) = frame.path(center, 92.0 * scale) {
                    window.paint_path(path, rgba_hex(0x7A5AF8, 0.16));
                }
                // Bottom-left clover.
                let mut center = bounds.center();
                center.x = center.x - bounds.size.width * 0.5 + sx(34.0);
                center.y = center.y + bounds.size.height * 0.5 - sx(30.0);
                let frame = ShapeFrame {
                    rotation_degrees: -12.0,
                    ..ShapeFrame::still(ShapeKind::Clover4Leaf)
                };
                if let Some(path) = frame.path(center, 72.0 * scale) {
                    window.paint_path(path, rgba_hex(0xCFC6FF, 0.12));
                }
            },
        )
        .size_full(),
    )
}

fn screen_height(s: LoginScreen) -> f32 {
    match s {
        // The welcome card carries a third pill in a build made with the
        // switch on — 44 px and the column's 12 px gap — so it is that much
        // taller, and the actions never touch the card's foot.
        LoginScreen::Welcome if crate::env_switch_on() => 516.0,
        LoginScreen::Welcome => 460.0,
        LoginScreen::Microsoft => 640.0,
        // Shorter than the welcome card: one field and two pills, so the
        // morph into it is a contraction, not only a growth.
        LoginScreen::Offline => 420.0,
    }
}

const BASE_RADIUS: f32 = 24.0;
const MORPH_RADIUS_BUMP: f32 = 8.0;
const MORPH_DURATION_MS: u64 = 500;
/// Below 1.0 = underdamped = overshoot (~12% at 0.55), matching the
/// expressive spatial curve's overshoot in Caelestia's AppearanceConfig.
const MORPH_DAMPING: f32 = 0.55;

pub struct LoginView {
    parent: RootNav,
    screen: LoginScreen,
    prev_screen: LoginScreen,
    transitioning: bool,
    transition_timer: f32,
    transition_gen: u64,
    morph_id: Option<&'static str>,
    morph_initialized: bool,
    microsoft: Option<Entity<MicrosoftLogin>>,
    /// Made on the first visit to the Offline page and dropped on leaving
    /// it, like `microsoft` — the form starts empty every time.
    offline: Option<Entity<OfflineLogin>>,
    start_time: Instant,
    btn_ms_pill: M3PillState,
    btn_notnow_pill: M3PillState,
    btn_offline_pill: M3PillState,
    /// The welcome page, deserialized from `loginscreen.xml`.
    welcome_xml: XmlScreen,
    last_frame_time: Instant,
}

impl LoginView {
    pub fn new(parent: RootNav, _cx: &mut Context<Self>) -> Self {
        Self {
            parent,
            screen: LoginScreen::Welcome,
            prev_screen: LoginScreen::Welcome,
            transitioning: false,
            transition_timer: 0.0,
            transition_gen: 0,
            morph_id: None,
            morph_initialized: false,
            microsoft: None,
            offline: None,
            start_time: Instant::now(),
            btn_ms_pill: M3PillState::new(0.0),
            btn_notnow_pill: M3PillState::new(0.0),
            btn_offline_pill: M3PillState::new(0.0),
            welcome_xml: XmlScreen::parse(include_str!("loginscreen.xml")).unwrap_or_default(),
            last_frame_time: Instant::now(),
        }
    }

    pub fn navigate_to(&mut self, target: LoginScreen, cx: &mut Context<Self>) {
        if self.transitioning || target == self.screen {
            return;
        }
        self.prev_screen = self.screen;
        self.screen = target;
        self.transitioning = true;
        // Long enough for the 500 ms spring to fully settle including overshoot.
        self.transition_timer = 0.8;
        self.transition_gen = self.transition_gen.wrapping_add(1);
        // Fresh spring channel per transition so every morph starts at 0 -> 1.
        let leaked: &'static str =
            Box::leak(format!("login-morph-{}", self.transition_gen).into_boxed_str());
        self.morph_id = Some(leaked);
        self.morph_initialized = false;
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn show_welcome(&mut self, cx: &mut Context<Self>) {
        self.navigate_to(LoginScreen::Welcome, cx);
    }

    /// A Microsoft sign-in completed (device flow finished): move into the
    /// launcher with the mode-select morph.
    pub fn complete_sign_in(&mut self, cx: &mut Context<Self>) {
        self.parent.open_mode_select(cx);
    }

    fn ensure_microsoft(&mut self, cx: &mut Context<Self>) -> Entity<MicrosoftLogin> {
        if self.microsoft.is_none() {
            let parent = cx.entity().downgrade();
            self.microsoft = Some(cx.new(|_| MicrosoftLogin::new(parent)));
        }
        self.microsoft.clone().unwrap()
    }

    /// The Offline page, made on first use. Its text field needs the window
    /// to exist, so — unlike the Microsoft page — it cannot be made in
    /// `LoginView::new`.
    fn ensure_offline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<OfflineLogin> {
        if let Some(page) = self.offline.clone() {
            return page;
        }
        let parent = cx.entity().downgrade();
        let page = cx.new(|cx| OfflineLogin::new(parent, window, cx));
        self.offline = Some(page.clone());
        page
    }

    fn render_screen_content(
        &mut self,
        screen: LoginScreen,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match screen {
            LoginScreen::Welcome => self.render_welcome(now_ms, window, cx).into_any_element(),
            LoginScreen::Microsoft => self.ensure_microsoft(cx).into_any_element(),
            LoginScreen::Offline => self.ensure_offline(window, cx).into_any_element(),
        }
    }

    fn render_welcome(
        &mut self,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // M365 purple CTA with the Microsoft mark + white content.
        let ms_pill = m3_pill(
            "login-btn-ms",
            &mut self.btn_ms_pill,
            |v: &mut LoginView| &mut v.btn_ms_pill,
            M3PillVariant::Filled {
                bg: 0x5B5FC7,
                fg: 0xFFFFFF,
            },
            Some(480.0),
            52.0,
            now_ms,
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(sx(10.0))
                .text_size(sx(15.0))
                .text_color(rgba_hex(0xFFFFFF, 1.0))
                .child(ms_logo(17.0))
                .child("Sign in with Microsoft"),
            |this, _window, cx| {
                this.navigate_to(LoginScreen::Microsoft, cx);
            },
            cx,
        );

        let notnow_pill = m3_pill(
            "login-btn-notnow",
            &mut self.btn_notnow_pill,
            |v: &mut LoginView| &mut v.btn_notnow_pill,
            M3PillVariant::Text { fg: 0xCFC6FF },
            Some(160.0),
            44.0,
            now_ms,
            div()
                .text_size(sx(14.0))
                .text_color(rgba_hex(0xCFC6FF, 1.0))
                .child("Not now"),
            |this, _window, cx| {
                this.parent.open_mode_select(cx);
            },
            cx,
        );

        // The welcome page's layout, copy and entrances live in
        // `loginscreen.xml`; the pills stay real kit components with their
        // handlers and are handed to the screen as slots.
        self.welcome_xml
            .slot("ms-logo", ms_logo(21.0).into_any_element());
        self.welcome_xml
            .slot("microsoft-button", ms_pill.into_any_element());
        self.welcome_xml
            .slot("skip-button", notnow_pill.into_any_element());

        // The third way in exists only in a build made with the switch on.
        // It sits under the primary pill as an outlined one in the "Not now"
        // lavender, so the order stays: filled, outlined, text.
        if crate::env_switch_on() {
            let offline_pill = m3_pill(
                "login-btn-offline",
                &mut self.btn_offline_pill,
                |v: &mut LoginView| &mut v.btn_offline_pill,
                M3PillVariant::Outlined {
                    bg: 0x000000,
                    border: 0xCFC6FF,
                    fg: 0xCFC6FF,
                },
                Some(480.0),
                44.0,
                now_ms,
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(sx(10.0))
                    .text_size(sx(15.0))
                    .text_color(rgba_hex(0xCFC6FF, 1.0))
                    .child(button_icon("cloud_off"))
                    .child("Play offline"),
                |this, _window, cx| this.navigate_to(LoginScreen::Offline, cx),
                cx,
            );
            self.welcome_xml
                .slot("offline-button", offline_pill.into_any_element());
        } else {
            // The slot node is a div of its own: left empty it would still
            // stand between the two pills and the column's gap would double.
            self.welcome_xml.hide_slot("offline-button");
        }

        self.welcome_xml.render(window, cx)
    }
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

impl Render for LoginView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_now = Instant::now();
        let dt = frame_now.duration_since(self.last_frame_time).as_secs_f32();
        self.last_frame_time = frame_now;

        let now_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
        let pills_unsettled = self.btn_ms_pill.tick(now_ms)
            || self.btn_notnow_pill.tick(now_ms)
            || self.btn_offline_pill.tick(now_ms);
        if pills_unsettled {
            window.request_animation_frame();
            cx.notify();
        }

        // Advance / finish the transition timer.
        if self.transitioning {
            window.request_animation_frame();
            self.transition_timer -= dt;
            if self.transition_timer <= 0.0 {
                self.transitioning = false;
                self.morph_id = None;
                self.morph_initialized = false;
                match self.prev_screen {
                    LoginScreen::Microsoft => {
                        if self.screen != LoginScreen::Microsoft {
                            self.microsoft = None;
                        }
                    }
                    LoginScreen::Offline => {
                        if self.screen != LoginScreen::Offline {
                            self.offline = None;
                        }
                    }
                    LoginScreen::Welcome => {}
                }
            }
            cx.notify();
        }

        // ONE spring for the whole morph. Everything below derives from `p_raw`,
        // so the overshoot is the bounce and it happens in the same motion as
        // the frame resize / shape change.
        let mut p_raw: f32 = 1.0;
        if self.transitioning {
            if let Some(id) = self.morph_id {
                let policy = Spring::new(Duration::from_millis(MORPH_DURATION_MS))
                    .with_damping(MORPH_DAMPING);
                if !self.morph_initialized {
                    // Prime the fresh channel at 0.0 so the next call animates 0 -> 1.
                    let _ = spring(id, 0.0, policy, window, cx);
                    self.morph_initialized = true;
                    p_raw = 0.0;
                } else {
                    p_raw = spring(id, 1.0, policy, window, cx);
                }
            }
        }

        let p = p_raw.clamp(0.0, 1.0);

        let from_h = screen_height(self.prev_screen);
        let to_h = screen_height(self.screen);

        // Height uses the raw spring value, so overshoot past 1.0 becomes the
        // bounce; it settles back to `to_h` as the spring settles.
        let card_h = if self.transitioning {
            from_h + (to_h - from_h) * p_raw
        } else {
            to_h
        };

        // Shape morph: the corners swell mid-flight and settle back, driven by
        // the same spring pass, like M3 Expressive shape morphing.
        let radius_bump = (p * (1.0 - p) * 4.0).max(0.0);
        let card_radius = BASE_RADIUS + MORPH_RADIUS_BUMP * radius_bump;

        let base_bg = color(ColorRole::SURFACE_CONTAINER_HIGH);
        let morph_bg = color(ColorRole::SURFACE_CONTAINER_HIGHEST);
        let card_bg = lerp_rgba(base_bg, morph_bg, p);

        // Picture 1's "black box" fix: on dark themes the card sat on a
        // plain SURFACE page so both read as the same near-black slab and
        // the login menu looked like one opaque black box. Three changes:
        // 1. the page behind the card gets a soft vertical tonal wash
        //    (SURFACE -> SURFACE_CONTAINER_LOW) so the card clearly floats
        //    above it instead of merging into the page;
        // 2. the card wears a 1px OUTLINE_VARIANT border so its silhouette
        //    is always readable, light theme or dark;
        // 3. the card keeps the M3E purple shape deco, now clearly inside
        //    a framed, elevated surface.
        let page_bg = color(ColorRole::SURFACE);
        let page_bg_low = color(ColorRole::SURFACE_CONTAINER_LOW);
        let page_wash = lerp_rgba(page_bg, page_bg_low, 0.5);

        let mut card = div()
            .w(sx(560.0))
            .h(sx(card_h))
            .relative()
            .overflow_hidden()
            .rounded(sx(card_radius))
            .bg(card_bg)
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            // Microsoft-purple M3 Expressive shape decoration, painted
            // behind the content.
            .child(login_shape_deco());

        if self.transitioning {
            let old_content = self.render_screen_content(self.prev_screen, now_ms, window, cx);
            let new_content = self.render_screen_content(self.screen, now_ms, window, cx);

            // Content rides the same spring, so it can slightly overshoot too.
            let old_slide = -16.0 * p_raw;
            let new_slide = 16.0 * (1.0 - p_raw);

            card = card
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .p(sx(32.0))
                        .opacity((1.0 - p).max(0.0))
                        .mt(sx(old_slide))
                        .child(old_content),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .p(sx(32.0))
                        .opacity(p)
                        .mt(sx(new_slide))
                        .child(new_content),
                );
        } else {
            let current = self.render_screen_content(self.screen, now_ms, window, cx);
            card = card.child(div().absolute().inset_0().p(sx(32.0)).child(current));
        }

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            // The tonal wash page (see the black-box fix above): the card
            // floats on a gently graded surface instead of sinking into a
            // same-black page.
            .bg(page_wash)
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports, no glob: under `gpui_kit::*` GPUI's `test`
    // attribute macro shadows the built-in one.
    use super::{screen_height, LoginScreen};
    use crate::scale::{set_ui_scale, sx, ui_scale};
    use gpui_kit::px;

    /// The design heights, in design pixels: the welcome card is the
    /// documented 460 — 516 only in a build made with the switch on, where
    /// it carries a third pill.
    #[test]
    fn every_page_has_its_design_height() {
        let welcome = if crate::env_switch_on() { 516.0 } else { 460.0 };
        assert_eq!(screen_height(LoginScreen::Welcome), welcome);
        assert_eq!(screen_height(LoginScreen::Microsoft), 640.0);
        assert_eq!(screen_height(LoginScreen::Offline), 420.0);
    }

    /// The card is drawn in the UI's scale: at three quarters the welcome
    /// card is 345 px (387 with the third pill), the Microsoft card 480
    /// and the offline card 315.
    #[test]
    fn the_card_height_follows_the_ui_scale() {
        let before = ui_scale();
        set_ui_scale(0.75);
        let welcome = if crate::env_switch_on() { 387.0 } else { 345.0 };
        assert_eq!(sx(screen_height(LoginScreen::Welcome)), px(welcome));
        assert_eq!(sx(screen_height(LoginScreen::Microsoft)), px(480.0));
        assert_eq!(sx(screen_height(LoginScreen::Offline)), px(315.0));
        assert_eq!(sx(460.0), px(345.0));
        set_ui_scale(before);
    }
}
