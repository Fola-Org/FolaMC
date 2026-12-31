//! Modpack UI: the "Installing modpack" progress dialog and the
//! "Export Instance" popup.
//!
//! Import supports all four formats — `.mrpack`, `.zip`, `.fmcpack`,
//! `.fmczip` (fmcpack mimics mrpack: manifest + overrides, no jars;
//! fmczip mimics zip: everything bundled) — and installs into the new
//! instance before its game parts prepare.
//!
//! Export opens from the instance page's Edit dropdown: pick a format
//! (MRPACK / ZIP / FMCPACK / FMCZIP), tick the content sections (mods,
//! config, resource packs, shader packs, worlds, screenshots), then
//! Export opens the native save dialog for the path and the name.

use crate::scale::sx;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use super::*;
use super::dialogs::{travel_scaled, tracked_surface, Control, DialogTravel, Face};
use crate::launcher::java::modpack::{
    self, ExportSection, InstallReport, ModpackFormat,
};

/// The "Installing modpack" dialog's site on the travel registry: the root
/// mounts its layer while the dialog is asked for or on its way out.
pub(super) const MODPACK_JOB: &str = "java-modpack-job";

/// The "Installing modpack" dialog's state.
pub(super) struct ModpackJob {
    pub open: bool,
    /// The pack's display name.
    pub title: String,
    /// What is happening right now ("Extracting overrides…",
    /// "Downloading mods 3/12…").
    pub stage: String,
    /// 0..1 (download step); indeterminate while extracting.
    pub fraction: f32,
    /// The install's live progress counters (extract + download phases).
    pub progress: Option<(
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
    )>,
    /// Set when the install finished (the dialog stays until closed so
    /// the report — including skipped no-URL jars — is readable).
    pub report: Option<InstallReport>,
    pub error: Option<String>,
}

impl ModpackJob {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            title: String::new(),
            stage: String::new(),
            fraction: 0.0,
            progress: None,
            report: None,
            error: None,
        }
    }
}

/// The "Export Instance" popup's state.
pub(super) struct ExportDialog {
    pub open: bool,
    /// The popup's way in and out: out of the chevron of the instance
    /// page's split button, back into it when closed (`DialogTravel`).
    pub travel: DialogTravel,
    /// The instance being exported (rel path).
    pub rel: String,
    pub format: ModpackFormat,
    /// The selected content sections.
    pub sections: Vec<ExportSection>,
    pub busy: bool,
    pub error: Option<String>,
}

impl ExportDialog {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            travel: DialogTravel::default(),
            rel: String::new(),
            format: ModpackFormat::FmcZip,
            sections: vec![
                ExportSection::Mods,
                ExportSection::Config,
                ExportSection::ResourcePacks,
                ExportSection::ShaderPacks,
            ],
            busy: false,
            error: None,
        }
    }

    pub(super) fn toggle(&mut self, section: ExportSection) {
        if let Some(idx) = self.sections.iter().position(|s| *s == section) {
            self.sections.remove(idx);
        } else {
            self.sections.push(section);
        }
    }
}

impl JavaClientView {
    /// Install a picked modpack into a freshly-created instance (called
    /// by the destination flow's modpack branch): the pack's content
    /// first, then the game parts' prepare flow.
    pub(super) fn start_modpack_install(
        &mut self,
        rel: &str,
        name: &str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.modpack_job = ModpackJob {
            open: true,
            title: name.to_string(),
            stage: "Reading the pack…".into(),
            fraction: 0.0,
            progress: None,
            report: None,
            error: None,
        };
        // The dialog fades in on the spring: the install job opens it, and
        // no button's rect is recorded for it to grow out of.
        self.travel_open(MODPACK_JOB, 20.0, ColorRole::SURFACE, None, cx);

        let rel_owned = rel.to_string();
        let title = name.to_string();
        cx.spawn(async move |this, cx| {
            // Phase 1: inspect (which format, what manifest).
            let inspect_path = path.clone();
            let inspected = cx
                .background_executor()
                .spawn(async move { modpack::inspect_modpack_blocking(&inspect_path) })
                .await;
            let info = match inspected {
                Ok(info) => info,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.modpack_job.error = Some(format!("{e:#}"));
                        this.modpack_job.stage = "Could not read the pack".into();
                        cx.notify();
                    });
                    return;
                }
            };

            // Phase 2: install into the instance (extract + downloads),
            // with progress through shared atomics (the install runs on
            // the background executor; tick_modpack_job polls them).
            let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let total = Arc::new(std::sync::atomic::AtomicUsize::new(1));
            {
                let _ = this.update(cx, |this, cx| {
                    this.modpack_job.stage = "Extracting the pack…".into();
                    this.modpack_job.progress =
                        Some((Arc::clone(&done), Arc::clone(&total)));
                    cx.notify();
                });
            }
            let instance_dir = crate::launcher::config::java_instances_dir()
                .map(|base| base.join(&rel_owned))
                .map_err(|e| e.to_string());
            let install_result = match instance_dir {
                Err(e) => Err(anyhow::anyhow!(e)),
                Ok(dir) => {
                    let done_sink = Arc::clone(&done);
                    let total_sink = Arc::clone(&total);
                    cx.background_executor()
                        .spawn(async move {
                            modpack::install_modpack_blocking(
                                &dir,
                                &info,
                                &(move |finished, of| {
                                    done_sink.store(finished, Ordering::Relaxed);
                                    total_sink.store(of, Ordering::Relaxed);
                                }),
                            )
                        })
                        .await
                }
            };

            let _ = this.update(cx, |this, cx| {
                this.modpack_job.progress = None;
                match install_result {
                    Ok(report) => {
                        this.modpack_job.report = Some(report);
                        this.modpack_job.stage = "Modpack content installed".into();
                        this.modpack_job.fraction = 1.0;
                        // The game parts (client jar / index / loader) still
                        // need preparing — the pack only carries mods and
                        // configs. Hand over to the preparing flow like the
                        // custom-create branch does. The instance's config
                        // comes from disk (the destination dialog already
                        // closed and cleared its pending state).
                        let cfg_on_disk = crate::launcher::config::java_instances_dir()
                            .ok()
                            .and_then(|base| {
                                std::fs::read_to_string(
                                    base.join(&rel_owned).join("instance.json"),
                                )
                                .ok()
                            })
                            .and_then(|raw| {
                                serde_json::from_str::<
                                    crate::launcher::java::instances::InstanceConfig,
                                >(&raw)
                                .ok()
                            });
                        if let Some(cfg) = cfg_on_disk {
                            let loader = crate::launcher::java::loaders::LoaderKind::from_label(
                                &cfg.loader,
                            );
                            if loader
                                == crate::launcher::java::loaders::LoaderKind::Vanilla
                            {
                                this.start_vanilla_prepare(
                                    rel_owned.clone(),
                                    cfg.game_version.clone(),
                                    cx,
                                );
                            } else {
                                this.start_modded_prepare(
                                    rel_owned.clone(),
                                    loader,
                                    cfg.loader_version.clone(),
                                    cfg.game_version.clone(),
                                    cx,
                                );
                            }
                        }
                        tracing::info!("Modpack {title} installed into {rel_owned}");
                    }
                    Err(e) => {
                        this.modpack_job.error = Some(format!("{e:#}"));
                        this.modpack_job.stage = "The install failed".into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Tick the install job's progress label off the shared atomics
    /// (returns true while an install is live — keeps the frames coming).
    pub(super) fn tick_modpack_job(&mut self, _now_ms: f64) -> bool {
        let Some((done, total)) = self.modpack_job.progress.clone() else {
            return false;
        };
        if self.modpack_job.report.is_some() || self.modpack_job.error.is_some() {
            return false;
        }
        let finished = done.load(std::sync::atomic::Ordering::Relaxed);
        let of = total.load(std::sync::atomic::Ordering::Relaxed).max(1);
        self.modpack_job.stage = format!("Downloading mods {finished}/{of}…");
        self.modpack_job.fraction = (finished as f32 / of as f32).clamp(0.0, 1.0);
        true
    }

    /// Close the "Installing modpack" dialog — Escape, the close icon or the
    /// scrim: it fades out on the spring, and stays mounted until it has
    /// left. The install itself goes on.
    pub(super) fn close_modpack_job_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.modpack_job.open {
            return;
        }
        self.modpack_job.open = false;
        self.travel_close(MODPACK_JOB, cx);
    }

    /// The "Installing modpack" dialog: a compact progress surface (the
    /// m3 linear indicator + the stage label), then the report.
    pub(super) fn render_modpack_job_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let report = self.modpack_job.report.clone();
        let error = self.modpack_job.error.clone();

        let mut body = div().flex().flex_col().gap(rem(14.0));
        if report.is_none() && error.is_none() {
            body = body
                .child(
                    m3_type(div(), TypeRole::BodyMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(self.modpack_job.stage.clone()),
                )
                .child(super::preparing::m3_linear_indicator(
                    self.modpack_job.fraction,
                    self.now_ms(),
                ));
        } else if let Some(report) = &report {
            let mut rows = div().flex().flex_col().gap(rem(4.0));
            for line in [
                format!("{} bundled file(s) extracted", report.extracted),
                format!("{} file(s) downloaded", report.downloaded),
            ] {
                rows = rows.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(6.0))
                        .child(role_icon("check_circle", 16.0, ColorRole::PRIMARY))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(line),
                        ),
                );
            }
            if report.skipped_no_url > 0 {
                rows = rows.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(rem(6.0))
                        .child(role_icon("info", 16.0, ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .flex_1()
                                .child(format!(
                                    "{} file(s) were only referenced by the manifest with \
                                     no download URL (mrpack carries no jars) — drop their \
                                     jars into the instance's mods folder yourself.",
                                    report.skipped_no_url
                                )),
                        ),
                );
            }
            body = body.child(rows);
        }
        if let Some(error) = error {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .p(rem(12.0))
                    .rounded(sx(18.0))
                    .bg(color(ColorRole::ERROR_CONTAINER))
                    .child(role_icon("error", 18.0, ColorRole::ON_ERROR_CONTAINER))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                            .flex_1()
                            .min_w_0()
                            .child(error),
                    ),
            );
        }

        let dialog = MaterialDialog::new("java-modpack-job")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline(format!("Installing {}", self.modpack_job.title))
            .close_button("Close")
            .content(dialog_content(body))
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_modpack_job_dialog(cx));
            });
        // The dialog fades in on the spring and fades out again: no
        // button's rect is recorded for it to grow out of. While it
        // travels, a press on the scrim changes nothing.
        self.travel_layer(
            MODPACK_JOB,
            self.now_ms(),
            window,
            480.0,
            dialog.into_any_element(),
            |this, cx| this.close_modpack_job_dialog(cx),
            cx,
        )
    }

    // ─── Export ─────────────────────────────────────────────────────────

    /// Open the Export Instance popup (from the instance page's Edit
    /// dropdown).
    pub(super) fn open_export_dialog(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.export_dialog.open = true;
        // The popup grows out of the chevron of the split button whose
        // menu item was picked: the menu's trigger, as the menu last
        // recorded it. Nothing recorded is no origin — simply there.
        let origin = self
            .suck_menus
            .get("java-details-action-menu")
            .and_then(|menu| menu.trigger.lock().ok().and_then(|bounds| *bounds))
            .map(|bounds| Control {
                bounds,
                corner: 28.0,
                ink: color(ColorRole::PRIMARY),
                face: Some(Face::Chevron),
            });
        self.export_dialog.travel.show(self.now_ms(), origin);
        self.export_dialog.rel = rel.to_string();
        self.export_dialog.error = None;
        self.export_dialog.busy = false;
        cx.notify();
    }

    /// Export: the native save dialog for the path + name, then the
    /// archive write on the background executor.
    pub(super) fn submit_export_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.export_dialog.busy {
            return;
        }
        if self.engine == Engine::Rust {
            self.submit_rust_export(cx);
            return;
        }
        let rel = self.export_dialog.rel.clone();
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        let cfg = det.cfg.clone();
        let cfg_name = cfg.name.clone();
        let format = self.export_dialog.format;
        let sections = self.export_dialog.sections.clone();
        if sections.is_empty() {
            self.export_dialog.error = Some("Pick at least one content section.".into());
            cx.notify();
            return;
        }

        // The native save dialog: user's own path + their own file name.
        let suggested = format!(
            "{}.{}",
            slugish(&cfg.name),
            match format {
                ModpackFormat::Mrpack => "mrpack",
                ModpackFormat::FmcPack => "fmcpack",
                ModpackFormat::Zip => "zip",
                ModpackFormat::FmcZip => "fmczip",
                // An FTB pointer is imported, never exported; the arm only
                // keeps the match whole.
                ModpackFormat::FtbPack => "ftbpack",
            }
        );
        let home = crate::launcher::data::data_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&home, Some(&suggested));
        self.export_dialog.busy = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(dest))) = receiver.await {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let dir = crate::launcher::config::java_instances_dir()?.join(&rel);
                        modpack::export_modpack_blocking(&dir, &cfg, &dest, format, &sections)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.export_dialog.busy = false;
                    match result {
                        Ok(report) => {
                            this.export_dialog.open = false;
                            this.set_notice(
                                format!("Exported {cfg_name} — {}", report.path.display()),
                                false,
                                cx,
                            );
                            // Error notices stay until dismissed.
                            if let Some(warning) = report.unlinked_warning() {
                                this.set_notice(warning, true, cx);
                            }
                        }
                        Err(e) if this.export_dialog.open => {
                            this.export_dialog.error = Some(format!("{e:#}"));
                        }
                        Err(e) => {
                            this.set_notice(format!("Could not export {cfg_name}: {e:#}"), true, cx);
                        }
                    }
                    cx.notify();
                });
            } else {
                let _ = this.update(cx, |this, cx| {
                    this.export_dialog.busy = false;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The Export Instance popup's surface, its rect recorded: the format
    /// chips, the content checkboxes, then Export → the native save dialog.
    /// Drawn at whatever travel scale is in force when it is built.
    fn export_dialog_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let selected_format = self.export_dialog.format;
        let sections = self.export_dialog.sections.clone();
        let busy = self.export_dialog.busy;
        let is_rust = self.engine == Engine::Rust;

        let formats = [
            (ModpackFormat::Mrpack, "MRPACK", "Manifest + overrides, no jars"),
            (ModpackFormat::Zip, "ZIP", "Everything bundled, jars included"),
            (ModpackFormat::FmcPack, "FMCPACK", "FolaMC's mrpack shape"),
            (ModpackFormat::FmcZip, "FMCZIP", "FolaMC's zip shape"),
        ];
        let mut format_row = div().flex().flex_row().flex_wrap().gap(rem(8.0));
        for (format, label, _help) in formats {
            let is_selected = selected_format == format;
            let format_for_pick = format;
            format_row = format_row.child(
                FilterChip::new(
                    SharedString::from(format!("java-export-fmt-{label}")),
                    label,
                )
                .icon(button_icon(if format.bundles_jars() {
                    "inventory_2"
                } else {
                    "description"
                }))
                .selected(is_selected)
                .on_toggle({
                    let view = view.clone();
                    move |_next, _window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.export_dialog.format = format_for_pick;
                            cx.notify();
                        });
                    }
                }),
            );
        }
        if is_rust {
            format_row = div().child(
                FilterChip::new("java-export-fmt-HFMC", "HFMC")
                    .icon(button_icon("inventory_2"))
                    .selected(true),
            );
        }

        let mut checkboxes = div().flex().flex_col().gap(rem(6.0));
        let offered: &[ExportSection] = match self.engine {
            Engine::Java => &ExportSection::ALL,
            Engine::Rust => &super::rust_packs::EXPORT_SECTIONS,
        };
        for section in offered.iter().copied() {
            let checked = sections.contains(&section);
            let section_for_toggle = section;
            checkboxes = checkboxes.child(labelled(
                section.label(),
                MaterialCheckbox::new(
                    SharedString::from(format!(
                        "java-export-section-{}",
                        section.label().to_lowercase().replace(' ', "-")
                    )),
                    section.label(),
                )
                .checked(checked)
                .on_change({
                    let view = view.clone();
                    move |state, _window, cx| {
                        let on = matches!(state, CheckboxState::Checked);
                        let _ = view.update(cx, |this, cx| {
                            let was_on =
                                this.export_dialog.sections.contains(&section_for_toggle);
                            if on != was_on {
                                this.export_dialog.toggle(section_for_toggle);
                                cx.notify();
                            }
                        });
                    }
                }),
            ));
        }

        if is_rust {
            checkboxes = checkboxes.child(self.rust_export_mod_data(cx));
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .child(
                div().flex().flex_col().gap(rem(8.0)).child(
                    m3_type(div(), TypeRole::LabelLarge)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child("Format"),
                ).child(format_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Content to export"),
                    )
                    .child(checkboxes),
            )
            .children(if let Some(error) = self.export_dialog.error.clone() {
                Some(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        .p(rem(12.0))
                        .rounded(sx(18.0))
                        .bg(color(ColorRole::ERROR_CONTAINER))
                        .child(role_icon("error", 18.0, ColorRole::ON_ERROR_CONTAINER))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                                .flex_1()
                                .min_w_0()
                                .child(error),
                        ),
                )
            } else {
                None
            })
            .child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(if is_rust {
                        "HFMC names what comes from Horizon's list and bundles the rest. Worlds and screenshots stay here."
                    } else {
                        "MRPACK / FMCPACK reference the mods in their manifest without bundling the jars; ZIP / FMCZIP bundle everything you pick."
                    }),
            );

        let dialog = MaterialDialog::new("java-export-dialog")
            .size(DialogSize::Medium)
            .width(520.0)
            .headline("Export Instance")
            .close_button("Close")
            .content(dialog_content(body))
            .action(
                material_button("java-export-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_export_dialog(cx);
                    })),
            )
            .action(
                material_button("java-export-go", ButtonVariant::Filled)
                    .icon(button_icon("upload"))
                    .child(if busy { "Exporting…" } else { "Export" })
                    .when(busy, |b| b.disabled(true))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.submit_export_dialog(window, cx);
                    })),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_export_dialog(cx));
            });
        let rest = Arc::clone(&self.export_dialog.travel.rest);
        tracked_surface(dialog, "java-export-surface", rest)
    }

    /// The Export Instance popup's layer.
    pub(super) fn render_export_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The popup's rect is recorded whenever it is laid out; while the
        // spring runs the window carries it out of the chevron, and at rest
        // the plain layer draws it. Carried, it is drawn at the scale that
        // fits the window — so it is built under that scale, its design
        // pixels and all.
        let rest = Arc::clone(&self.export_dialog.travel.rest);
        let now = self.now_ms();
        let s = self.export_dialog.travel.fit_scale(now, window, 520.0, &rest);
        let dialog = travel_scaled(s, || self.export_dialog_surface(cx));
        let (dialog, enter, scrim) = self
            .export_dialog
            .travel
            .surface(now, window, 520.0, &rest, dialog);
        self.dialog_layer_scrim(
            "java-export-dialog",
            dialog,
            |this, cx| this.close_export_dialog(cx),
            enter,
            scrim,
            cx,
        )
    }

    /// Close the Export popup — its Cancel, the close icon, a press on the
    /// scrim, Escape: it shrinks back into the chevron it came out of, and
    /// stays mounted until the spring is home. A finished export leaves at
    /// once instead.
    pub(super) fn close_export_dialog(&mut self, cx: &mut Context<Self>) {
        self.export_dialog.travel.hide(self.now_ms());
        cx.notify();
    }
}

/// A checkbox with its text: the component only speaks its label.
pub(super) fn labelled(label: &'static str, checkbox: MaterialCheckbox) -> Div {
    div().flex().flex_row().items_center().gap(rem(10.0)).child(checkbox).child(
        m3_type(div().flex_1().min_w_0(), TypeRole::BodyMedium)
            .text_color(color(ColorRole::ON_SURFACE))
            .child(label),
    )
}

/// A filesystem-friendly version of an instance name for the suggested
/// export file name.
pub(super) fn slugish(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}
