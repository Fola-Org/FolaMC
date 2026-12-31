//! The Skin Creation popup: names a picked PNG, previews it in 3D, picks
//! the arm model and saves it as one of the user's skins.

use crate::scale::sx;
use gpui_kit::component::input::InputState;
use gpui_kit::PathPromptOptions;

use super::skins::{SkinSelection, DEFAULT_SKIN_NAME};
use super::*;
use crate::launcher::saved_skins;

const UPLOAD_AFTER_LABEL: &str = "Upload skin after create";

/// The skin creator's site on the travel registry.
const SKIN_CREATE: &str = "java-skin-create-dialog";

/// A picked skin that is not saved yet.
pub(super) struct SkinDraft {
    png: Vec<u8>,
    texture: skin3d::SkinTexture,
    upload_after: bool,
    error: Option<String>,
    /// The file's name, until the name field takes it over.
    suggested_name: Option<String>,
    frame: Option<((i32, i32, bool), Arc<RenderImage>)>,
}

impl SkinDraft {
    /// `None` when the bytes are not a Minecraft skin.
    fn new(png: Vec<u8>, suggested_name: String) -> Option<Self> {
        let mut texture = skin3d::SkinTexture::decode(&png)?;
        texture.slim = texture.is_slim_texture();
        Some(Self {
            png,
            texture,
            upload_after: false,
            error: None,
            suggested_name: Some(suggested_name),
            frame: None,
        })
    }

    fn frame(&mut self, yaw: f32, walk_phase: f32) -> Arc<RenderImage> {
        let key = (
            skins::yaw_bucket(yaw),
            skins::phase_bucket(walk_phase),
            self.texture.slim,
        );
        match &self.frame {
            Some((cached, frame)) if *cached == key => frame.clone(),
            _ => {
                let frame = skin3d::render_player_posed(&self.texture, yaw, 6.0, 1.0, walk_phase);
                self.frame = Some((key, frame.clone()));
                frame
            }
        }
    }
}

/// The typed name, or a stand-in when it is blank.
fn skin_name(typed: &str) -> String {
    match typed.trim() {
        "" => DEFAULT_SKIN_NAME.to_string(),
        name => name.to_string(),
    }
}

impl JavaClientView {
    pub(super) fn pick_skin_file(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a Minecraft skin (.png)".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = skin_name(path.file_stem().and_then(|s| s.to_str()).unwrap_or(""));
            let png = std::fs::read(&path);
            let _ = this.update(cx, |view, cx| {
                match png.ok().and_then(|png| SkinDraft::new(png, name)) {
                    Some(draft) => {
                        view.skin_state.draft = Some(draft);
                        view.skin_state.set_status(None, false);
                        // No control to grow out of: the Add skin card that
                        // asked for the file is the skins page's own, and a
                        // file dialog came between — the creator fades in.
                        view.travel_open(SKIN_CREATE, 20.0, ColorRole::SURFACE, None, cx);
                    }
                    None => view.skin_state.set_status(
                        Some("That file is not a Minecraft skin — pick a 64x64 PNG.".into()),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancel, the close icon, Escape or the scrim: the creator fades out.
    /// The draft stays until it has left the tree — the dialog shows it on
    /// the way.
    fn close_skin_create(&mut self, cx: &mut Context<Self>) {
        if self.travel_closing(SKIN_CREATE) {
            return;
        }
        self.travel_close(SKIN_CREATE, cx);
    }

    fn submit_skin_create(&mut self, cx: &mut Context<Self>) {
        let typed = match self.skin_state.name_input.as_ref() {
            Some(input) => input.read(cx).value().to_string(),
            None => String::new(),
        };
        let now = self.now_ms();
        let Some(draft) = self.skin_state.draft.as_mut() else {
            return;
        };
        let saved = saved_skins::skins_dir().and_then(|dir| {
            saved_skins::add(&dir, &skin_name(&typed), &draft.png, draft.texture.slim)
        });
        match saved {
            Ok(skin) => {
                let upload_after = draft.upload_after;
                self.skin_state.draft = None;
                // Saved: the creator leaves at once.
                self.travel_drop(SKIN_CREATE);
                self.skin_state.saved.push(skin);
                let index = self.skin_state.saved.len() - 1;
                self.skin_state.select(SkinSelection::Saved(index), now);
                if upload_after {
                    self.upload_selected_skin(cx);
                }
            }
            Err(e) => {
                tracing::warn!("Saving the skin failed: {e:#}");
                draft.error = Some(format!("Couldn't save the skin: {e:#}"));
            }
        }
        cx.notify();
    }

    fn ensure_skin_name_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = self
            .skin_state
            .name_input
            .get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)))
            .clone();
        let suggested = self
            .skin_state
            .draft
            .as_mut()
            .and_then(|draft| draft.suggested_name.take());
        if let Some(name) = suggested {
            input.update(cx, |state, cx| state.set_value(name, window, cx));
        }
        input
    }

    pub(super) fn render_skin_create_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Home again: the creator leaves the tree, and the draft with it.
        if !self.travel_mounted(SKIN_CREATE) {
            self.skin_state.draft = None;
        }
        let input = self.ensure_skin_name_input(window, cx);
        let (yaw, walk_phase) = (self.skin_state.preview_yaw, self.skin_state.walk_phase);
        let Some(draft) = self.skin_state.draft.as_mut() else {
            return div().into_any_element();
        };
        let frame = draft.frame(yaw, walk_phase);
        let model = if draft.texture.slim { "slim" } else { "classic" };
        let view = cx.entity().downgrade();
        let section = |title: &'static str| {
            m3_type(div(), TypeRole::TitleSmall)
                .text_color(color(ColorRole::ON_SURFACE))
                .child(title)
        };

        let model_view = view.clone();
        let model_row = div().flex().flex_row().child(
            ConnectedButtonGroup::new("java-skin-create-model", "Type")
                .options([("slim", "Slim"), ("classic", "Classic")])
                .selected(model)
                .segmented()
                .fit_content()
                .on_change(move |value, _window, cx| {
                    let slim = value.to_string() == "slim";
                    let _ = model_view.update(cx, |this, cx| {
                        if let Some(draft) = this.skin_state.draft.as_mut() {
                            draft.texture.slim = slim;
                            cx.notify();
                        }
                    });
                }),
        );

        let upload_view = view.clone();
        let upload_box =
            MaterialCheckbox::new("java-skin-create-upload", UPLOAD_AFTER_LABEL)
                .checked(draft.upload_after)
                .on_change(move |state, _window, cx| {
                    let upload_after = matches!(state, CheckboxState::Checked);
                    let _ = upload_view.update(cx, |this, cx| {
                        if let Some(draft) = this.skin_state.draft.as_mut() {
                            draft.upload_after = upload_after;
                            cx.notify();
                        }
                    });
                });

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(12.0))
            .pt(rem(8.0))
            .child(
                TextField::new("java-skin-create-name", &input)
                    .label("Skin name")
                    .w_full()
                    .variant(TextFieldVariant::Outlined)
                    .shape(TextFieldShape::Rounded),
            )
            .child(section("Preview"))
            .child(
                div()
                    .w_full()
                    .h(sx(236.0))
                    .rounded(sx(28.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(ImageSource::Render(frame))
                            .w(sx(114.0))
                            .h(sx(228.0)),
                    ),
            )
            .child(section("Type"))
            .child(model_row)
            .child(section("Optional"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(upload_box)
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(UPLOAD_AFTER_LABEL),
                    ),
            )
            .when_some(
                super::dialogs::status_line(draft.error.clone(), true),
                |el, error| el.child(error),
            );

        let surface = MaterialDialog::new(SKIN_CREATE)
            .size(DialogSize::Medium)
            .width(440.0)
            .headline("Skin Creation")
            .close_button("Close")
            .content(dialog_content(body))
            .action(
                material_button("java-skin-create-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.close_skin_create(cx))),
            )
            .action(
                material_button("java-skin-create-submit", ButtonVariant::Filled)
                    .icon(button_icon("check"))
                    .child("Create")
                    .on_click(cx.listener(|this, _, _, cx| this.submit_skin_create(cx))),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_skin_create(cx));
            });
        // The creator fades in and out on the spring (see `pick_skin_file`),
        // the scrim with it. While it travels, a press on the scrim changes nothing.
        self.travel_layer(
            SKIN_CREATE,
            self.now_ms(),
            window,
            440.0,
            surface.into_any_element(),
            |this, cx| this.close_skin_create(cx),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{skin_name, SkinDraft};
    use crate::javaclient::skins::SKIN_PRESETS;

    fn preset_png(index: usize) -> Vec<u8> {
        folamc_ui_kit::assets::EmbeddedAssets::get(SKIN_PRESETS[index].asset)
            .unwrap()
            .data
            .to_vec()
    }

    #[test]
    fn a_draft_starts_with_the_arm_model_its_texture_shows() {
        let steve = SkinDraft::new(preset_png(0), "Steve".into()).unwrap();
        let alex = SkinDraft::new(preset_png(1), "Alex".into()).unwrap();
        assert!(!steve.texture.slim);
        assert!(alex.texture.slim);
    }

    #[test]
    fn files_that_are_not_skins_are_refused() {
        assert!(SkinDraft::new(b"not a png".to_vec(), "x".into()).is_none());
    }

    #[test]
    fn blank_names_get_a_stand_in() {
        assert_eq!(skin_name("  Knight "), "Knight");
        assert_eq!(skin_name("   "), "Custom skin");
    }
}
