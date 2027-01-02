//! "Edit instance" for a Rust instance: its icon, its name and the Horizon
//! version it plays. The dialog itself is the Java one.

use crate::scale::sx;
use gpui_kit::component::input::InputState;

use super::*;
use crate::launcher::java::launch::{resolve_icon, IconRef};
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::rust::play;
use crate::launcher::rust::release::channel_of;

const VERSION_MENU: &str = "rust-edit-version";

/// The editor's values, written into the instance.
struct Edit {
    name: String,
    /// Empty: keep the icon.
    icon: String,
    version: String,
    minecraft: String,
}

impl Edit {
    fn apply(self, cfg: &mut InstanceConfig) {
        cfg.name = self.name;
        if cfg.loader_version != self.version {
            cfg.loader_version = self.version;
            cfg.game_version = self.minecraft;
            cfg.prepared = false;
        }
        if self.icon.is_empty() {
            return;
        }
        match resolve_icon(&self.icon) {
            IconRef::Preset { symbol, bg } => {
                cfg.icon_symbol = Some(symbol.to_string());
                cfg.icon_bg = Some(format!("#{bg:06X}"));
                cfg.icon_image = None;
            }
            IconRef::File(path) => cfg.icon_image = Some(path.to_string_lossy().to_string()),
        }
    }
}

impl JavaClientView {
    pub(super) fn open_rust_editor(
        &mut self,
        rel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        // The editor opens on the line the instance's build is from, so
        // its chips say the truth about it from the first draw.
        self.dialogs.rust.channel = channel_of(&det.cfg.loader_version);
        self.load_rust_builds(cx);
        let mut make_input = |value: String| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value, window, cx);
                input
            })
        };
        let name = make_input(det.cfg.name.clone());
        let unused = Some(make_input(String::new()));
        self.profile_editor = ProfileEditor {
            open: true,
            rel: rel.to_string(),
            name_input: Some(name),
            jar_input: unused.clone(),
            index_input: unused.clone(),
            lwjgl_input: unused.clone(),
            log_input: unused.clone(),
            loader_input: unused,
            icon: det.cfg.icon_image.clone().unwrap_or_default(),
            rust_version: Some(det.cfg.loader_version.clone()),
            ..ProfileEditor::new()
        };
        cx.notify();
    }

    pub(super) fn submit_rust_editor(&mut self, version: String, cx: &mut Context<Self>) {
        let rel = self.profile_editor.rel.clone();
        let current = play::engine_version(&rel).unwrap_or_default();
        if version != current && self.is_busy_rust(&rel, cx) {
            return;
        }
        let editor = &mut self.profile_editor;
        let name = editor
            .name_input
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            editor.error = Some("The instance needs a name.".into());
            cx.notify();
            return;
        }
        let edit = Edit {
            name,
            icon: editor.icon.trim().to_string(),
            minecraft: self.dialogs.rust.minecraft_of(&version),
            version,
        };
        let saved = rust_instances::update(&editor.rel, |cfg| edit.apply(cfg));
        match saved {
            Ok(()) => {
                self.profile_editor.leave();
                self.refresh_instances();
                self.set_notice("Instance updated.", false, cx);
            }
            Err(e) => self.profile_editor.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    /// The icon the instance has now, while the editor keeps it.
    pub(super) fn render_kept_icon(&self) -> AnyElement {
        let cfg = self.open_instance.as_ref().map(|det| &det.cfg);
        let symbol_name = cfg.and_then(|cfg| cfg.icon_symbol.clone());
        let bg = cfg
            .and_then(|cfg| cfg.icon_bg.as_deref())
            .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
            .unwrap_or(0x7A5AF8);
        div()
            .size(rem(44.0))
            .rounded(sx(16.0))
            .bg(hex_rgba(bg, 1.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                MaterialIcon::from(symbol(symbol_name.as_deref().unwrap_or("deployed_code")))
                    .size(sx(22.0))
                    .color(rgba(0x211A2EFF)),
            )
            .into_any_element()
    }

    /// The editor's Horizon version row: the channel chips that choose the
    /// line, and every build of it — whatever Minecraft version it plays,
    /// since changing an instance's build may change the version it plays.
    pub(super) fn render_rust_version_row(
        &mut self,
        mut choices: Vec<(String, String)>,
        now: f64,
        version: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        // Every build of the chosen channel; the one the instance is on is
        // in the row whatever its own channel.
        if !choices.iter().any(|(choice, _)| choice == version) {
            choices.push((version.to_string(), String::new()));
        }
        let view = cx.entity().downgrade();
        let menu = MaterialMenu::new("rust-edit-version-menu")
            .max_height(360.0)
            .items(choices.into_iter().map(|(choice, _)| {
                let id = SharedString::from(format!("rust-edit-version-{choice}"));
                let is_current = choice == version;
                menu_item(id, "history", is_current, &view, move |this, _, cx| {
                    this.profile_editor.rust_version = Some(choice.clone());
                    this.profile_editor.loader_menu_open = false;
                    cx.notify();
                })
            }));
        let trigger = menu_trigger("rust-edit-version-trigger", version.to_string(), "expand_more");
        let popup = suck_menu::dropdown(
            &mut self.suck_menus,
            now,
            VERSION_MENU,
            suck_menu::SuckOrigin::tonal(),
            trigger,
            menu,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(rem(6.0))
            .child(
                m3_type(div(), TypeRole::LabelLarge)
                    .text_color(color(ColorRole::ON_SURFACE))
                    .child("HORIZON VERSION"),
            )
            .child(popup)
            .child(self.render_rust_channel_chips(cx))
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        "Another version is prepared again before you play. It can have another \
                         Minecraft version, and an older one may not open your worlds.",
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{rust_instances, Edit};

    fn edit(icon: &str, version: &str) -> Edit {
        Edit {
            name: "New".into(),
            icon: icon.into(),
            version: version.into(),
            minecraft: "26.5".into(),
        }
    }

    #[test]
    fn a_rename_keeps_the_icon_and_the_preparation() {
        let mut cfg = rust_instances::new_config("Old", "26.4.1", "one", 7);
        cfg.prepared = true;
        let before = cfg.clone();

        edit("", "one").apply(&mut cfg);

        assert_eq!(cfg.name, "New");
        assert!(cfg.prepared && cfg.game_version == "26.4.1");
        assert_eq!((cfg.icon_symbol, cfg.icon_bg), (before.icon_symbol, before.icon_bg));
    }

    #[test]
    fn another_version_has_to_be_prepared() {
        let mut cfg = rust_instances::new_config("Old", "26.4.1", "one", 7);
        cfg.prepared = true;

        edit("launcher:1", "two").apply(&mut cfg);

        assert!(!cfg.prepared);
        assert_eq!((cfg.loader_version.as_str(), cfg.game_version.as_str()), ("two", "26.5"));
        assert!(cfg.icon_symbol.is_some() && cfg.icon_image.is_none());
    }
}
