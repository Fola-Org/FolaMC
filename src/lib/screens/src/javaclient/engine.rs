//! Which engine the client screens are showing. Java and Rust share one
//! view; Rust mode has its own (still empty) instances and can't start
//! anything until the Rust engine is wired in.

use folamc_ui_kit::assets::Engine;
use gpui_kit::Context;

use super::gallery::GALLERY_NAV;
use super::JavaClientView;
use crate::launcher::data;

const RUST_UNAVAILABLE: &str = "The Rust engine isn't available yet.";

pub(super) fn from_settings(engine: Option<&str>) -> Engine {
    match engine {
        Some("rust") => Engine::Rust,
        _ => Engine::Java,
    }
}

fn settings_id(engine: Engine) -> &'static str {
    match engine {
        Engine::Java => "java",
        Engine::Rust => "rust",
    }
}

pub(super) fn label(engine: Engine) -> &'static str {
    match engine {
        Engine::Java => "Java",
        Engine::Rust => "Rust",
    }
}

pub(super) fn other(engine: Engine) -> Engine {
    match engine {
        Engine::Java => Engine::Rust,
        Engine::Rust => Engine::Java,
    }
}

impl JavaClientView {
    /// The top bar's "Move to …" button: remember the other engine, show it.
    pub(super) fn switch_engine(&mut self, cx: &mut Context<Self>) {
        let next = other(self.engine);
        let saved = data::load_settings().and_then(|mut settings| {
            settings.engine = Some(settings_id(next).into());
            data::save_settings(&settings)
        });
        if let Err(e) = saved {
            self.set_notice(
                format!("Could not switch to {}: {e}", label(next)),
                true,
                cx,
            );
            return;
        }
        self.sync_engine(cx);
    }

    /// Show the engine saved in settings (engine select may have changed it
    /// while this view was off screen).
    pub fn sync_engine(&mut self, cx: &mut Context<Self>) {
        let Ok(settings) = data::load_settings() else {
            return;
        };
        let engine = from_settings(settings.engine.as_deref());
        self.settings.data.engine = settings.engine;
        if engine == self.engine {
            return;
        }
        self.engine = engine;
        self.open_instance = None;
        self.console_fullscreen = false;
        self.play_menu_open = false;
        self.dropdown_open = false;
        self.open_menu = None;
        self.open_tile_menu_slug = None;
        self.open_group_menu_id = None;
        self.create_group_open = false;
        self.dialogs.create_open = false;
        self.dialogs.import_open = false;
        self.gallery = Self::new_gallery(engine, cx);
        if self.selected_nav == GALLERY_NAV {
            self.gallery.update(cx, |gallery, cx| gallery.tab_opened(cx));
        }
        self.refresh_instances();
        self.note_content_changed(self.now_ms());
        cx.notify();
    }

    /// True in Rust mode, after telling the user why nothing happens. Every
    /// action that creates, fills or starts an instance asks this first, so
    /// Rust mode never touches the Java instances.
    pub(super) fn rust_mode_blocks(&mut self, cx: &mut Context<Self>) -> bool {
        if self.engine != Engine::Rust {
            return false;
        }
        if !self.notices.iter().any(|noti| noti.msg == RUST_UNAVAILABLE) {
            self.set_notice(RUST_UNAVAILABLE, true, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_choice_reopens_the_same_engine() {
        for engine in [Engine::Java, Engine::Rust] {
            assert!(from_settings(Some(settings_id(engine))) == engine);
        }
    }

    #[test]
    fn no_or_unknown_choice_is_java() {
        assert!(from_settings(None) == Engine::Java);
        assert!(from_settings(Some("bedrock")) == Engine::Java);
    }

    #[test]
    fn the_switch_button_names_the_other_engine() {
        assert_eq!(label(other(Engine::Java)), "Rust");
        assert_eq!(label(other(Engine::Rust)), "Java");
    }
}
