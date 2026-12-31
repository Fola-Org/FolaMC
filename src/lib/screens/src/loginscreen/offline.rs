//! The card's one-field page — content only, no card wrapper, the way
//! `microsoft.rs` is: the card's own morph carries it in and out on the
//! shared spring.
//!
//! It is reached only from the welcome page's third pill, which exists only
//! in a build made with the switch on (`crate::env_switch_on`). The switch
//! is a `const fn`, not a `cfg`, so this module is compiled in every build
//! and nothing in it may warn while the switch is off: the page stays
//! reachable through `LoginScreen::Offline` all the time.

use crate::scale::sx;
use folamc_ui_kit::gui::role_icon;
use folamc_ui_kit::gui::widgets::m3_type;
use folamc_ui_kit::m3pill::{m3_pill, rgba_hex, M3PillState, M3PillVariant};
use folamc_ui_kit::xml::motion::{self, EXPRESSIVE_FAST_EFFECTS};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use std::time::Duration;

use super::{LoginScreen, LoginView};

/// What is wrong with a player name, if anything. The name is trimmed
/// first; it must be 3 to 16 characters, each a letter, a digit or an
/// underscore — the rule a Minecraft username follows.
pub(crate) fn offline_name_error(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let len = name.chars().count();
    if len < 3 {
        return Some("Enter at least 3 characters.");
    }
    if len > 16 {
        return Some("Use at most 16 characters.");
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("Use only letters, digits and underscores.");
    }
    None
}

/// An error on show. The generation keys the line's entrance, so an error
/// that replaces another enters again instead of swapping in place.
struct Status {
    text: String,
    generation: u64,
}

pub struct OfflineLogin {
    parent: WeakEntity<LoginView>,
    name_input: Entity<InputState>,
    btn_continue_pill: M3PillState,
    btn_back_pill: M3PillState,
    status: Option<Status>,
    status_gen: u64,
}

impl OfflineLogin {
    pub fn new(parent: WeakEntity<LoginView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx));
        // The Continue pill follows the field's value, so the page
        // re-renders on every keystroke; Enter in the field carries on like
        // the pill does.
        cx.observe(&name_input, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&name_input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.continue_offline(cx);
            }
        })
        .detach();
        Self {
            parent,
            name_input,
            btn_continue_pill: M3PillState::new(0.0),
            btn_back_pill: M3PillState::new(0.0),
            status: None,
            status_gen: 0,
        }
    }

    /// The name as it will be saved: what the field holds, trimmed.
    fn name(&self, cx: &App) -> String {
        self.name_input.read(cx).value().trim().to_string()
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.parent.upgrade() {
            parent.update(cx, |view, cx| view.navigate_to(LoginScreen::Welcome, cx));
        }
    }

    fn continue_offline(&mut self, cx: &mut Context<Self>) {
        let name = self.name(cx);
        // Inert until the name is valid — the pill is dimmed to say so.
        if offline_name_error(&name).is_some() {
            return;
        }
        self.save_profile(name, cx);
    }

    #[cfg(feature = "offline-login")]
    fn save_profile(&mut self, name: String, cx: &mut Context<Self>) {
        // The two calls the account menu's own entry makes (`dialogs.rs`,
        // `submit_offline_profile`): the session the launcher signs in
        // with, then the offline account the name is listed under.
        let session = crate::launcher::auth::AuthSession {
            mc_access_token: String::new(),
            ms_refresh_token: String::new(),
            username: name.clone(),
            uuid: uuid::Uuid::new_v4().to_string(),
            expires_at: 0,
        };
        if let Err(e) = crate::launcher::auth::save_session(&session) {
            self.show_status(format!("Could not save the session: {e}"), cx);
            return;
        }
        if let Err(e) = crate::launcher::data::save_offline_session(&name, &session.uuid) {
            self.show_status(format!("Could not save the account: {e}"), cx);
            return;
        }
        tracing::info!("Playing offline as {name}");
        // Where the Microsoft sign-in goes once it is done: the engine select.
        if let Some(parent) = self.parent.upgrade() {
            parent.update(cx, |login, cx| login.complete_sign_in(cx));
        }
    }

    #[cfg(not(feature = "offline-login"))]
    fn save_profile(&mut self, _name: String, cx: &mut Context<Self>) {
        // Not reachable — the switch reads the feature too — but the page
        // still says why nothing happened.
        self.show_status("This build cannot store this kind of profile.", cx);
    }

    fn show_status(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.status_gen = self.status_gen.wrapping_add(1);
        self.status = Some(Status {
            text: text.into(),
            generation: self.status_gen,
        });
        cx.notify();
    }
}

/// The status line, entering on the fast effects token: a fade and a 6px
/// rise. The animation element is keyed by the message's generation, so a
/// new error starts the entrance again, and it rests at its end state
/// under reduced motion — as the card's own motion does.
fn status_line(status: &Status) -> AnyElement {
    let token = EXPRESSIVE_FAST_EFFECTS;
    let enter = gpui_kit::Animation::new(Duration::from_millis(token.duration_ms))
        .with_easing(motion::easing(token));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(sx(8.0))
        .child(role_icon("error", f32::from(sx(16.0)), ColorRole::ERROR))
        .child(
            m3_type(div().min_w_0(), TypeRole::BodySmall)
                .text_color(color(ColorRole::ERROR))
                .child(status.text.clone()),
        )
        .with_animation(
            ElementId::NamedInteger("login-offline-status".into(), status.generation),
            enter,
            |el, delta| {
                let t = delta.clamp(0.0, 1.0);
                el.opacity(t).mt(sx(6.0) * (1.0 - t))
            },
        )
        .into_any_element()
}

impl Render for OfflineLogin {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name(cx);
        let name_ok = offline_name_error(&name).is_none();

        // The welcome page's filled pill without the logo. `m3_pill`'s clock
        // is vestigial — the kit's button owns its own timing.
        let continue_pill = m3_pill(
            "login-btn-continue",
            &mut self.btn_continue_pill,
            |v: &mut OfflineLogin| &mut v.btn_continue_pill,
            M3PillVariant::Filled {
                bg: 0x5B5FC7,
                fg: 0xFFFFFF,
            },
            Some(480.0),
            52.0,
            0.0,
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .text_size(sx(15.0))
                .text_color(rgba_hex(0xFFFFFF, 1.0))
                .child("Continue"),
            |this, _window, cx| this.continue_offline(cx),
            cx,
        );
        let back_pill = m3_pill(
            "login-btn-back",
            &mut self.btn_back_pill,
            |v: &mut OfflineLogin| &mut v.btn_back_pill,
            M3PillVariant::Text { fg: 0xCFC6FF },
            Some(160.0),
            44.0,
            0.0,
            div()
                .text_size(sx(14.0))
                .text_color(rgba_hex(0xCFC6FF, 1.0))
                .child("Back"),
            |this, _window, cx| this.go_back(cx),
            cx,
        );

        let mut page = div()
            .relative()
            .flex()
            .flex_col()
            .gap(sx(16.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(sx(10.0))
                    .child(role_icon("cloud_off", f32::from(sx(28.0)), ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::HeadlineSmall)
                            .text_size(sx(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Play offline"),
                    ),
            )
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "3 to 16 letters, digits or underscores. Servers may refuse an offline profile.",
                    ),
            )
            .child(
                TextField::new("login-offline-name", &self.name_input)
                    .label("Player name")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(sx(12.0))
                    .mt(sx(4.0))
                    .child(
                        div()
                            .opacity(if name_ok { 1.0 } else { 0.38 })
                            .child(continue_pill),
                    )
                    .child(back_pill),
            );
        if let Some(status) = &self.status {
            page = page.child(status_line(status));
        }
        page
    }
}

#[cfg(test)]
mod tests {
    // Explicit import, no glob: GPUI's `test` attribute macro shadows the
    // built-in one when `gpui_kit::*` is in scope.
    use super::offline_name_error;

    const ONLY_LETTERS: &str = "Use only letters, digits and underscores.";

    #[test]
    fn letters_digits_and_underscores_are_accepted() {
        assert_eq!(offline_name_error("Alex_01"), None);
        assert_eq!(offline_name_error("abc"), None, "three is the shortest");
        assert_eq!(
            offline_name_error(&"a".repeat(16)),
            None,
            "sixteen is the longest"
        );
        assert_eq!(
            offline_name_error("  Alex_01  "),
            None,
            "the name is trimmed first"
        );
    }

    #[test]
    fn too_short_and_too_long_are_refused() {
        assert_eq!(offline_name_error(""), Some("Enter at least 3 characters."));
        assert_eq!(
            offline_name_error("   "),
            Some("Enter at least 3 characters.")
        );
        assert_eq!(
            offline_name_error("ab"),
            Some("Enter at least 3 characters.")
        );
        assert_eq!(
            offline_name_error(&"a".repeat(17)),
            Some("Use at most 16 characters.")
        );
    }

    #[test]
    fn anything_else_is_refused() {
        assert_eq!(offline_name_error("with space"), Some(ONLY_LETTERS));
        assert_eq!(offline_name_error("émile"), Some(ONLY_LETTERS));
        assert_eq!(offline_name_error("na-me"), Some(ONLY_LETTERS));
        assert_eq!(offline_name_error("Alex.01"), Some(ONLY_LETTERS));
    }

    #[test]
    fn the_length_counts_characters_not_bytes() {
        // Sixteen characters, thirty-two bytes: refused for the letter,
        // not for the length.
        assert_eq!(offline_name_error(&"é".repeat(16)), Some(ONLY_LETTERS));
    }
}
