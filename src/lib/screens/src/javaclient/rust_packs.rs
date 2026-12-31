//! Horizon modpacks: installing from the index, importing `.hfmc` and
//! `.hpack` files, and exporting `.hfmc`.

use std::path::Path;

use super::modpack_groupselect::DestinationPending;
use super::rust_content::{
    body_text, message_box, scrolling, section_label, COMING_SOON, NATIVE_MOD_WARNING, RUST_PACK,
};
use super::rust_page::plays_on;
use super::*;
use crate::launcher::java::launch::active_launch_account;
use crate::launcher::java::modpack::ExportSection;
use crate::launcher::rust::index::{load_index_blocking, LoadedIndex, Provider};
use crate::launcher::rust::instances as rust_instances;
use crate::launcher::rust::launch::require_account;
use crate::launcher::rust::modpack::{
    export_pack_blocking, import_pack_blocking, install_pack_blocking, native_mods_of,
    preview_pack_blocking, ExportOptions, PackFormat, PackOptions, PackPreview, PackReport,
};
use crate::launcher::rust::release::{default_engine_version, Cancelled};

const JAVA_PACKS: [&str; 4] = ["mrpack", "zip", "fmcpack", "fmczip"];
/// Worlds and screenshots never go into a Horizon modpack.
pub(super) const EXPORT_SECTIONS: [ExportSection; 4] = [
    ExportSection::Mods,
    ExportSection::Config,
    ExportSection::ResourcePacks,
    ExportSection::ShaderPacks,
];

#[derive(Clone, Debug)]
pub(super) enum PackSource {
    Index { id: String, version: String },
    File(PathBuf),
}

/// A modpack that was looked at and can be installed.
#[derive(Clone, Debug)]
pub(super) struct PackPlan {
    source: PackSource,
    preview: PackPreview,
    index: Arc<LoadedIndex>,
    allow_native: bool,
    /// The preview showing this plan is on its way back out: its close
    /// handlers do nothing until the preview has left the tree.
    closing: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum PackRoute {
    Java,
    Horizon,
    Refuse(&'static str),
}

/// What a picked modpack file is in this engine.
fn route(engine: Engine, path: &Path) -> PackRoute {
    let format = PackFormat::from_path(path);
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let is_java = JAVA_PACKS.iter().any(|known| extension.eq_ignore_ascii_case(known));
    match (engine, format) {
        (_, Some(PackFormat::Sfmc)) => PackRoute::Refuse(COMING_SOON),
        (Engine::Java, Some(_)) => {
            PackRoute::Refuse("This is a Rust modpack. Move to Rust to install it.")
        }
        (Engine::Java, None) => PackRoute::Java,
        (Engine::Rust, Some(_)) => PackRoute::Horizon,
        (Engine::Rust, None) if is_java => {
            PackRoute::Refuse("This is a Java modpack. Move to Java to install it.")
        }
        (Engine::Rust, None) => {
            PackRoute::Refuse("This is not a Rust modpack. They end in .hfmc or .hpack.")
        }
    }
}

fn preview_of(loaded: &LoadedIndex, source: &PackSource) -> anyhow::Result<PackPreview> {
    let (id, version) = match source {
        PackSource::File(path) => return preview_pack_blocking(&loaded.index, path),
        PackSource::Index { id, version } => (id, version),
    };
    let found = loaded.index.project(id).and_then(|p| Some((p, p.version(version)?)));
    let (project, version) =
        found.ok_or_else(|| anyhow::anyhow!("{id} is no longer in the Horizon index."))?;
    Ok(PackPreview {
        format: PackFormat::Hpack,
        name: project.name.clone(),
        version: version.version.clone(),
        description: project.summary.clone(),
        game_version: plays_on(&version.game).to_owned(),
        engine_version: String::new(),
        from_index: version.requirements().len(),
        bundled: 0,
        native_mods: native_mods_of(&loaded.index, version).into_iter().map(str::to_owned).collect(),
    })
}

/// What did not make it into the new instance.
fn left_out(report: &PackReport) -> Option<String> {
    let mut text = Vec::new();
    if !report.native_left_off.is_empty() {
        text.push(format!("Native mods that are off:\n{}", report.native_left_off.join("\n")));
    }
    if !report.missing.is_empty() {
        text.push(format!("No longer available:\n{}", report.missing.join("\n")));
    }
    (!text.is_empty()).then(|| text.join("\n\n"))
}

impl JavaClientView {
    pub(super) fn open_modpack_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match route(self.engine, &path) {
            PackRoute::Java => self.create_instance_from_modpack(path, cx),
            PackRoute::Horizon => self.open_rust_pack(PackSource::File(path), cx),
            PackRoute::Refuse(why) => self.set_notice(why, true, cx),
        }
    }

    /// Look into a modpack, then show what it brings. An account that can't
    /// play Horizon is told so before anything is downloaded.
    pub(super) fn open_rust_pack(&mut self, source: PackSource, cx: &mut Context<Self>) {
        let known = self.rust_content.index.clone();
        self.run_rust_task(
            "Reading the modpack".to_string(),
            move |task| {
                let account = active_launch_account(false).ok_or_else(|| {
                    anyhow::anyhow!(
                        "Sign in to download Horizon: add a Microsoft, Ely.By or offline \
                         account in Settings ▸ Account first."
                    )
                })?;
                require_account(&account)?;
                let index = match known {
                    Some(index) => index,
                    None => Arc::new(load_index_blocking(Provider::Horizon, false)?),
                };
                let preview = preview_of(&index, &source)?;
                anyhow::ensure!(!task.is_cancelled(), Cancelled);
                Ok(PackPlan { source, preview, index, allow_native: false, closing: false })
            },
            |this, plan, cx| match plan {
                Ok(plan) if this.engine == Engine::Rust => {
                    this.rust_content.page = None;
                    this.rust_content.pack = Some(plan);
                    // The page's Install button went with the page, and the
                    // task that read the pack closed on its own: nothing is
                    // left to grow out of, so the preview fades in.
                    this.travel_open(RUST_PACK, 20.0, ColorRole::SURFACE, None, cx);
                }
                Ok(_) => {}
                Err(e) => this.set_notice(format!("{e:#}"), true, cx),
            },
            cx,
        );
    }

    /// The preview's yes: pick the group next.
    fn accept_rust_pack(&mut self, allow_native: bool, cx: &mut Context<Self>) {
        let destination = &self.dialogs.group_select;
        if destination.open && !destination.is_open_for(Engine::Rust) {
            let text = "A Java modpack is waiting for its group. Finish or cancel it in Java mode first.";
            self.set_notice(text, true, cx);
            return;
        }
        let Some(plan) = self.rust_content.pack.take() else {
            return;
        };
        // The answer was given: the preview leaves at once.
        self.travel_drop(RUST_PACK);
        let preview = &plan.preview;
        let cfg = rust_instances::new_config(
            &preview.name,
            &preview.game_version,
            &preview.engine_version,
            0,
        );
        self.dialogs.group_select.pending = Some(DestinationPending { cfg, modpack: None });
        self.dialogs.group_select.rust_pack = Some(PackPlan { allow_native, ..plan });
        self.open_destination_dialog(cx);
    }

    pub(super) fn install_rust_pack(
        &mut self,
        plan: PackPlan,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_rust_task(
            format!("Installing {}", plan.preview.name),
            move |task| {
                let preview = &plan.preview;
                let engine_version = match preview.engine_version.as_str() {
                    "" => default_engine_version(task.cancel())?,
                    named => named.to_owned(),
                };
                let options = PackOptions {
                    name: None,
                    group: group.as_deref(),
                    engine_version: &engine_version,
                    allow_native: plan.allow_native,
                    cancel: Some(task.cancel()),
                };
                let report = |name: &str, done, total| task.report(name, done, total);
                let index = &plan.index.index;
                match &plan.source {
                    PackSource::File(path) => import_pack_blocking(index, path, &options, &report),
                    PackSource::Index { id, version } => {
                        let game = &preview.game_version;
                        install_pack_blocking(index, id, Some(version), game, &options, &report)
                    }
                }
            },
            |this, result, cx| match result {
                Ok(report) => this.rust_pack_installed(report, cx),
                Err(e) => this.set_notice(format!("Could not install the modpack: {e:#}"), true, cx),
            },
            cx,
        );
    }

    fn rust_pack_installed(&mut self, report: PackReport, cx: &mut Context<Self>) {
        self.refresh_instances();
        self.set_notice(format!("Installed {}.", report.name), false, cx);
        let rel = report.rel.clone();
        let prepare = move |this: &mut Self, cx: &mut Context<Self>| {
            let tile = this.instance_tiles.iter().find(|tile| tile.rel == rel);
            let cfg = tile.map(|tile| tile.cfg.clone());
            if let Some(cfg) = cfg.filter(|_| this.engine == Engine::Rust) {
                this.prepare_new_instance(rel, &cfg, cx);
            }
        };
        match left_out(&report) {
            Some(text) => {
                self.ask(format!("{} is installed", report.name), text, "Prepare", prepare, cx)
            }
            None => prepare(self, cx),
        }
    }

    /// Cancel, the scrim or Escape: the preview is on its way out. The plan
    /// stays until the preview has left the tree.
    fn close_rust_pack(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.rust_content.pack.as_mut() else {
            return;
        };
        // Already on its way out: a second close would push it again.
        if plan.closing {
            return;
        }
        plan.closing = true;
        self.travel_close(RUST_PACK, cx);
    }

    /// The modpack preview. Nothing it could grow out of is on screen once
    /// there is something to show, so it fades in; a close fades it out.
    pub(super) fn render_rust_pack(
        &mut self,
        window: &Window,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The preview has left the tree: the plan goes with it.
        if !self.travel_mounted(RUST_PACK) {
            self.rust_content.pack = None;
        }
        let preview = self.rust_content.pack.as_ref()?.preview.clone();
        let has_native = !preview.native_mods.is_empty();
        let mut facts = vec![format!("Minecraft {}", preview.game_version)];
        if !preview.engine_version.is_empty() {
            facts.push(format!("Horizon {}", preview.engine_version));
        }
        facts.push(format!("{} from Horizon's list", preview.from_index));
        if preview.bundled > 0 {
            facts.push(format!("{} files in the pack", preview.bundled));
        }
        let mut body = div().flex().flex_col().gap(rem(14.0));
        if !preview.description.is_empty() {
            body = body.child(body_text(preview.description.clone()));
        }
        body = body.child(body_text(facts.join(" · ")));
        if has_native {
            body = body
                .child(message_box("warning", NATIVE_MOD_WARNING, true))
                .child(section_label("Native mods"))
                .child(body_text(preview.native_mods.join(", ")));
        }
        let view = cx.entity().downgrade();
        let plain_label = if has_native { "Install with them off" } else { "Install" };
        let plain_variant = if has_native { ButtonVariant::Tonal } else { ButtonVariant::Filled };
        let mut dialog = MaterialDialog::new("java-rust-pack")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline(format!("{} {}", preview.name, preview.version).trim().to_string())
            .content(scrolling("java-rust-pack-scroll", room, body))
            .action(
                material_button("java-rust-pack-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.close_rust_pack(cx))),
            )
            .action(
                material_button("java-rust-pack-go", plain_variant)
                    .child(plain_label)
                    .on_click(cx.listener(|this, _, _, cx| this.accept_rust_pack(false, cx))),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_rust_pack(cx));
            });
        if has_native {
            dialog = dialog.action(
                material_button("java-rust-pack-native", ButtonVariant::Filled)
                    .child("Allow and install")
                    .on_click(cx.listener(|this, _, _, cx| this.accept_rust_pack(true, cx))),
            );
        }
        // The preview fades in and out on the spring, and the scrim travels
        // with it. While it travels back, a press on the scrim changes
        // nothing.
        Some(self.travel_layer(
            RUST_PACK,
            self.now_ms(),
            window,
            560.0,
            dialog.into_any_element(),
            |this, cx| this.close_rust_pack(cx),
            cx,
        ))
    }

    /// The export dialog's extra choice in Rust mode.
    pub(super) fn rust_export_mod_data(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = "Mod data (can hold passwords and other private things)";
        let checkbox = MaterialCheckbox::new("java-export-mod-data", label)
            .checked(self.rust_content.export_mod_data)
            .on_change(cx.listener(|this, state: &CheckboxState, _, cx| {
                this.rust_content.export_mod_data = matches!(state, CheckboxState::Checked);
                cx.notify();
            }));
        super::modpack::labelled(label, checkbox).into_any_element()
    }

    /// Write the open export dialog's instance as `.hfmc`.
    pub(super) fn submit_rust_export(&mut self, cx: &mut Context<Self>) {
        let rel = self.export_dialog.rel.clone();
        let Some(name) = self.open_instance.as_ref().map(|det| det.cfg.name.clone()) else {
            return;
        };
        let has = |section| self.export_dialog.sections.contains(&section);
        let options = ExportOptions {
            mods: has(ExportSection::Mods),
            resource_packs: has(ExportSection::ResourcePacks),
            shader_packs: has(ExportSection::ShaderPacks),
            settings: has(ExportSection::Config),
            mod_data: self.rust_content.export_mod_data,
        };
        if !(options.mod_data || EXPORT_SECTIONS.into_iter().any(has)) {
            self.export_dialog.error = Some("Pick at least one content section.".into());
            cx.notify();
            return;
        }
        let home = crate::launcher::data::data_dir().unwrap_or_else(|_| PathBuf::from("."));
        let suggested = format!("{}.hfmc", super::modpack::slugish(&name));
        let receiver = cx.prompt_for_new_path(&home, Some(&suggested));
        self.export_dialog.busy = true;
        self.export_dialog.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(dest))) => Some(
                    cx.background_executor()
                        .spawn(async move { export_pack_blocking(&rel, &dest, &options) })
                        .await,
                ),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.export_dialog.busy = false;
                match result {
                    None => {}
                    Some(Ok(report)) => {
                        this.export_dialog.open = false;
                        let text = format!("Exported {name} — {}", report.path.display());
                        this.set_notice(text, false, cx);
                        if !report.left_out.is_empty() {
                            this.tell("Left out of the export", report.left_out.join("\n"), cx);
                        }
                    }
                    Some(Err(e)) if this.export_dialog.open => {
                        this.export_dialog.error = Some(format!("{e:#}"));
                    }
                    Some(Err(e)) => {
                        this.set_notice(format!("Could not export {name}: {e:#}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{left_out, route, PackReport, PackRoute, COMING_SOON};
    use folamc_ui_kit::assets::Engine;
    use std::path::Path;

    #[test]
    fn each_engine_takes_its_own_modpacks() {
        let to = |engine, name: &str| route(engine, Path::new(name));
        for name in ["a.mrpack", "a.zip", "a.fmcpack", "a.FMCZIP"] {
            assert_eq!(to(Engine::Java, name), PackRoute::Java);
            assert!(matches!(to(Engine::Rust, name), PackRoute::Refuse(why) if why.contains("Java")));
        }
        for name in ["a.hfmc", "a.HPACK"] {
            assert_eq!(to(Engine::Rust, name), PackRoute::Horizon);
            assert!(matches!(to(Engine::Java, name), PackRoute::Refuse(why) if why.contains("Rust")));
        }
        for engine in [Engine::Java, Engine::Rust] {
            assert_eq!(to(engine, "a.sfmc"), PackRoute::Refuse(COMING_SOON));
        }
        assert!(matches!(to(Engine::Rust, "notes.txt"), PackRoute::Refuse(_)));
    }

    #[test]
    fn a_whole_modpack_has_nothing_to_report() {
        let whole = PackReport {
            rel: "a".into(),
            name: "A".into(),
            native_left_off: Vec::new(),
            missing: Vec::new(),
        };
        assert_eq!(left_out(&whole), None);
        let partly = PackReport { missing: vec!["Zoom 1.0".into()], ..whole };
        assert_eq!(left_out(&partly).unwrap(), "No longer available:\nZoom 1.0");
    }
}
