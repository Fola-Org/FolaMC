//! Settings ▸ Horizon and Settings ▸ Sunrise.

use super::*;
use crate::launcher::rust::options::{WINDOW_HEIGHTS, WINDOW_WIDTHS};
use std::ops::RangeInclusive;

/// The live controls of Settings ▸ Horizon.
#[derive(Default)]
pub(in crate::javaclient) struct HorizonUi {
    width_input: Option<Entity<InputState>>,
    height_input: Option<Entity<InputState>>,
}

/// What was typed as a window side, when it is one the game can use.
fn parse_side(text: &str, allowed: &RangeInclusive<u32>) -> Option<u32> {
    text.trim().parse().ok().filter(|side| allowed.contains(side))
}

impl JavaClientView {
    /// Save a typed window side; one the game cannot use is named and not saved.
    fn set_horizon_side(
        &mut self,
        text: &str,
        name: &str,
        allowed: RangeInclusive<u32>,
        field: fn(&mut crate::launcher::data::HorizonSettings) -> &mut u32,
        cx: &mut Context<Self>,
    ) {
        let Some(side) = parse_side(text, &allowed) else {
            let (from, to) = (allowed.start(), allowed.end());
            self.settings.status =
                Some((format!("The window {name} must be from {from} to {to}."), true));
            cx.notify();
            return;
        };
        let saved = field(&mut self.settings.data.horizon);
        if *saved != side {
            *saved = side;
            self.save_settings_status("Window size saved.", cx);
        }
    }

    fn horizon_side_field(
        id: &'static str,
        label: &'static str,
        input: &Entity<InputState>,
    ) -> Div {
        div().flex_1().child(
            TextField::new(id, input)
                .label(label)
                .w_full()
                .variant(TextFieldVariant::Outlined),
        )
    }

    fn render_horizon_window_size(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (width, height) = (
            self.settings.data.horizon.window_width,
            self.settings.data.horizon.window_height,
        );
        let width_input = Self::ensure_settings_input(
            &mut self.settings.horizon.width_input,
            window,
            cx,
            "1280",
            width.to_string(),
            |this, text, cx| {
                this.set_horizon_side(&text, "width", WINDOW_WIDTHS, |h| &mut h.window_width, cx);
            },
        );
        let height_input = Self::ensure_settings_input(
            &mut self.settings.horizon.height_input,
            window,
            cx,
            "720",
            height.to_string(),
            |this, text, cx| {
                this.set_horizon_side(&text, "height", WINDOW_HEIGHTS, |h| &mut h.window_height, cx);
            },
        );
        div()
            .w_full()
            .flex()
            .flex_row()
            .gap(rem(12.0))
            .child(Self::horizon_side_field("java-set-horizon-w", "Width", &width_input))
            .child(Self::horizon_side_field("java-set-horizon-h", "Height", &height_input))
    }

    pub(super) fn render_settings_horizon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_custom = self.settings.data.horizon.custom_window_size;
        let size_fields = is_custom.then(|| self.render_horizon_window_size(window, cx));
        let body = div()
            .flex()
            .flex_col()
            .gap(rem(10.0))
            .child(switch_row(
                cx,
                "java-set-horizon-size",
                "Set the window size",
                "Off: Horizon picks its own size, 1280×720.",
                is_custom,
                |this, on, _window, cx| {
                    this.settings.data.horizon.custom_window_size = *on;
                    this.save_settings_status("Window size saved.", cx);
                },
            ))
            .children(size_fields)
            .child(switch_row(
                cx,
                "java-set-horizon-fullscreen",
                "Start in fullscreen",
                "Off: the game uses the choice in its own Video Settings.",
                self.settings.data.horizon.fullscreen,
                |this, on, _window, cx| {
                    this.settings.data.horizon.fullscreen = *on;
                    this.save_settings_status("Fullscreen preference saved.", cx);
                },
            ));
        let count_me = switch_row(
            cx,
            "java-set-horizon-count",
            "Count me as a player",
            "On: once a minute the game sends its version, your system (such as Windows), whether your world is open to others, and a random number that changes every start. No account, name or world.",
            self.settings.data.horizon.count_me,
            |this, on, _window, cx| {
                this.settings.data.horizon.count_me = *on;
                this.save_settings_status("Player count preference saved.", cx);
            },
        );
        div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .child(block_card(
                "java-set-horizon-window-block",
                "fullscreen",
                "Window",
                "How the window of every Horizon instance opens.",
                body,
            ))
            .child(block_card(
                "java-set-horizon-data-block",
                "public",
                "Horizon's player count",
                "Horizon shows how many people play right now on playhorizon.dev.",
                count_me,
            ))
            .into_any_element()
    }

    pub(super) fn render_settings_sunrise(&self) -> AnyElement {
        empty_state(
            "light_mode",
            "Coming in 0.1.3",
            "Sunrise and its settings will be here.",
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's `test` would shadow #[test].
    use super::{parse_side, WINDOW_HEIGHTS, WINDOW_WIDTHS};

    #[test]
    fn a_half_typed_size_is_not_saved() {
        for text in ["", "1", "12", "128", "wide", "-1280", "99999999999"] {
            assert_eq!(parse_side(text, &WINDOW_WIDTHS), None, "{text}");
        }
        assert_eq!(parse_side(" 1280 ", &WINDOW_WIDTHS), Some(1280));
        assert_eq!(parse_side("240", &WINDOW_HEIGHTS), Some(240));
    }
}
