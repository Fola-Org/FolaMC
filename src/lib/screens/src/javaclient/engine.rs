//! Which engine the client screens are showing. Java and Rust share one
//! view; each has its own instances, groups and running games.

use folamc_ui_kit::assets::Engine;
use gpui_kit::Context;

use super::gallery::GALLERY_NAV;
use super::JavaClientView;
use crate::launcher::java::instances::{self, InstanceConfig, InstanceEntry};
use crate::launcher::java::layout::{self, InstanceLayout};
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::{config, data};
use std::path::PathBuf;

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

/// The folder an engine keeps its instances in.
pub(super) fn instances_dir(engine: Engine) -> anyhow::Result<PathBuf> {
    match engine {
        Engine::Java => config::java_instances_dir(),
        Engine::Rust => config::rust_instances_dir(),
    }
}

pub(super) fn load_entries(engine: Engine) -> Vec<InstanceEntry> {
    match engine {
        Engine::Java => instances::load_java_instance_entries(),
        Engine::Rust => rust_instances::load_entries(),
    }
}

pub(super) fn load_layout(engine: Engine) -> InstanceLayout {
    match engine {
        Engine::Java => layout::load(),
        Engine::Rust => rust_instances::load_layout(),
    }
}

/// Create an instance for the engine its config names; returns its `rel`.
pub(super) fn create_instance(
    cfg: &InstanceConfig,
    group: Option<&str>,
) -> anyhow::Result<String> {
    match from_settings(Some(&cfg.engine)) {
        Engine::Java => instances::create_java_instance_in_group(cfg, group),
        Engine::Rust => rust_instances::create_in_group(cfg, group),
    }
}

/// One `T` for each engine: a Java and a Rust instance can have the same
/// folder name. Reads as the one of the engine on screen.
#[derive(Default)]
pub(super) struct PerEngine<T> {
    java: T,
    rust: T,
    shows_rust: bool,
}

impl<T: Default> PerEngine<T> {
    pub(super) fn shown(engine: Engine) -> Self {
        Self { shows_rust: engine == Engine::Rust, ..Default::default() }
    }
}

impl<T> PerEngine<T> {
    pub(super) fn show(&mut self, engine: Engine) {
        self.shows_rust = engine == Engine::Rust;
    }

    pub(super) fn of(&self, engine: Engine) -> &T {
        match engine {
            Engine::Java => &self.java,
            Engine::Rust => &self.rust,
        }
    }

    pub(super) fn of_mut(&mut self, engine: Engine) -> &mut T {
        match engine {
            Engine::Java => &mut self.java,
            Engine::Rust => &mut self.rust,
        }
    }
}

impl<T> std::ops::Deref for PerEngine<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.of(if self.shows_rust { Engine::Rust } else { Engine::Java })
    }
}

impl JavaClientView {
    /// The instances folder of the engine on screen.
    pub(super) fn instances_base(&self) -> anyhow::Result<PathBuf> {
        instances_dir(self.engine)
    }

    pub(super) fn save_layout(&self, layout: &InstanceLayout) {
        let saved = match self.engine {
            Engine::Java => layout::save(layout),
            Engine::Rust => rust_instances::save_layout(layout),
        };
        if let Err(e) = saved {
            tracing::warn!("saving the {} groups: {e}", label(self.engine));
        }
    }

    /// Rust instances are found by paths that mean the same on every system.
    pub(super) fn can_name_folder(&self, name: &str) -> bool {
        self.engine == Engine::Java || rust_instances::is_folder_name(name)
    }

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
        self.live_games.show(engine);
        self.open_instance = None;
        self.console_fullscreen = false;
        self.close_content_dialogs();
        self.play_menu_open = false;
        self.dropdown_open = false;
        self.open_menu = None;
        self.open_tile_menu_slug = None;
        self.open_group_menu_id = None;
        self.create_group_open = false;
        self.close_create_dialog(cx);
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
    fn equal_folder_names_stay_apart() {
        let mut names = PerEngine::<Vec<&str>>::default();
        names.of_mut(Engine::Rust).push("pack");

        assert!(names.is_empty() && names.of(Engine::Java).is_empty());
        names.show(Engine::Rust);
        assert_eq!(*names, ["pack"]);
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
