//! The "Preparing …" dialogs — the download flows that run when an
//! instance is created — and the Instances tab (real folder groups).
//!
//! Groups are **real folders**: `launcher/java/instances/<group>/<instance>`
//! (a groupless instance sits directly under `instances/`). The group's
//! name is its folder name, so moving an instance between groups is a
//! folder move and the layout survives on disk by itself.
//!
//! Dialogs:
//! - **Preparing Minecraft** (Vanilla): client jar → asset index → objects.
//! - **Preparing Fabric / NeoForge / Forge / Quilt**: vanilla checks, then
//!   the loader jar + companion libraries (+ installer for the Forge
//!   family), then the same finalize step.
//!
//! Every dialog has real M3 motion: a rotating circular download indicator
//! (canvas-painted arc, spins while a step runs), a determinate linear
//! bar with an eased fill for finished fractions, an indeterminate
//! shimmer before the first byte lands, and the kit's SlideUp entrance.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;
use crate::launcher::java::assets::{self, ProgressHandle};
use crate::launcher::java::layout;
use crate::launcher::java::loaders::{self, LoaderKind, LoaderProgress};
use folamc_ui_kit::gui::widgets::menu_select;
use gpui_kit_material::prelude::{material_button, ButtonVariant};

/// One row of the preparing dialog.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StepStatus {
    Pending,
    /// Running with fraction 0..1 (0 = indeterminate until the first byte).
    Running(f32),
    Done,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PreparingStep {
    pub label: String,
    pub status: StepStatus,
}

/// Which flow is running (the title and the step set follow it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrepareFlow {
    Vanilla,
    Modded(LoaderKind),
}

impl PrepareFlow {
    pub(super) fn title(self) -> String {
        match self {
            PrepareFlow::Vanilla => "Preparing Minecraft".to_string(),
            PrepareFlow::Modded(k) => format!("Preparing {}", k.label()),
        }
    }
}

/// The whole preparing-dialog state (one flow at a time).
pub(super) struct PreparingState {
    pub open: bool,
    pub flow: PrepareFlow,
    /// The instance folder (relative to `java/instances/`, including any
    /// group folder) the flow belongs to.
    pub rel_dir: Option<String>,
    pub game_version: String,
    pub loader_version: String,
    pub steps: Vec<PreparingStep>,
    /// Vanilla progress handle (Vanilla flows only).
    pub vanilla_progress: Option<ProgressHandle>,
    /// Loader progress handle (modded flows only).
    pub loader_progress: Option<LoaderProgress>,
    pub running: bool,
    pub error: Option<String>,
    pub jar_path: Option<PathBuf>,
}

impl PreparingState {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            flow: PrepareFlow::Vanilla,
            rel_dir: None,
            game_version: String::new(),
            loader_version: String::new(),
            steps: Vec::new(),
            vanilla_progress: None,
            loader_progress: None,
            running: false,
            error: None,
            jar_path: None,
        }
    }

    fn reset(
        &mut self,
        flow: PrepareFlow,
        rel_dir: Option<String>,
        game_version: String,
        loader_version: String,
    ) {
        self.open = true;
        self.flow = flow;
        self.rel_dir = rel_dir;
        self.game_version = game_version.clone();
        self.loader_version = loader_version.clone();
        self.error = None;
        self.jar_path = None;
        self.running = true;
        self.steps = match flow {
            PrepareFlow::Vanilla => vec![
                PreparingStep {
                    label: format!("Download Minecraft {game_version} jar"),
                    status: StepStatus::Running(0.0),
                },
                PreparingStep {
                    label: "Download the Minecraft index".to_string(),
                    status: StepStatus::Pending,
                },
                PreparingStep {
                    label: "Download assets into objects".to_string(),
                    status: StepStatus::Pending,
                },
            ],
            PrepareFlow::Modded(kind) => {
                let lv = if loader_version.is_empty() {
                    "latest".to_string()
                } else {
                    loader_version.clone()
                };
                vec![
                    PreparingStep {
                        label: format!("Check the Minecraft {game_version} jar"),
                        status: StepStatus::Pending,
                    },
                    PreparingStep {
                        label: format!("Check the Minecraft {game_version} index"),
                        status: StepStatus::Pending,
                    },
                    PreparingStep {
                        label: format!("Download {} {lv} jar", kind.label()),
                        status: StepStatus::Running(0.0),
                    },
                ]
            }
        };
    }

    /// Read the progress handles into the step list (every tick while the
    /// dialog is open).
    pub(super) fn sync_steps(&mut self) {
        if !self.open || !self.running {
            return;
        }
        match self.flow {
            PrepareFlow::Vanilla => {
                let Some(handle) = &self.vanilla_progress else {
                    return;
                };
                let snap = handle.snapshot();
                if snap.jar_done {
                    self.mark_done(0);
                    self.steps[1].status = if snap.index_done {
                        StepStatus::Done
                    } else {
                        StepStatus::Running(0.5)
                    };
                    let frac = if snap.objects_total == 0 {
                        if snap.index_done { 1.0 } else { 0.0 }
                    } else {
                        (snap.objects_done as f32 / snap.objects_total as f32).clamp(0.0, 1.0)
                    };
                    self.steps[2].status = if snap.index_done && frac >= 1.0 {
                        StepStatus::Done
                    } else if snap.index_done {
                        StepStatus::Running(frac)
                    } else {
                        StepStatus::Pending
                    };
                }
            }
            PrepareFlow::Modded(_) => {
                let Some(progress) = &self.loader_progress else {
                    return;
                };
                let (done, total) = progress.snapshot();
                if total == 0 {
                    return;
                }
                let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
                self.steps[0].status = StepStatus::Done;
                self.steps[1].status = StepStatus::Done;
                self.steps[2].status = if frac >= 1.0 {
                    StepStatus::Done
                } else {
                    StepStatus::Running(frac)
                };
            }
        }
    }

    fn mark_done(&mut self, idx: usize) {
        if let Some(step) = self.steps.get_mut(idx) {
            step.status = StepStatus::Done;
        }
    }

    pub(super) fn finish(&mut self, jar_path: Option<PathBuf>) {
        self.running = false;
        for step in &mut self.steps {
            step.status = StepStatus::Done;
        }
        self.jar_path = jar_path;
        self.open = false;
    }

    pub(super) fn fail(&mut self, message: String) {
        self.running = false;
        self.error = Some(message.clone());
        if let Some(step) = self
            .steps
            .iter_mut()
            .find(|s| matches!(s.status, StepStatus::Running(_)))
        {
            step.status = StepStatus::Failed(message);
        }
    }
}

/// A fresh current-thread tokio runtime for one blocking helper call
/// (launcher-core's download stack is async; the callers are not).
fn tokio_rt() -> anyhow::Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

// ─── Entry points (on JavaClientView) ──────────────────────────────────────

impl JavaClientView {
    /// Start the vanilla flow for a freshly created instance. `rel_dir` is
    /// the instance folder relative to `java/instances/` (may include a
    /// group folder).
    pub(super) fn start_vanilla_prepare(
        &mut self,
        rel_dir: String,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.preparing.reset(
            PrepareFlow::Vanilla,
            Some(rel_dir.clone()),
            game_version.clone(),
            String::new(),
        );
        let handle = ProgressHandle::new();
        self.dialogs.preparing.vanilla_progress = Some(handle.clone());
        self.dialogs.preparing.loader_progress = None;
        cx.notify();

        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                assets::prepare_vanilla_blocking(&game_version, true, &handle)
            });
            let report = result.await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.preparing.running = false;
                match report {
                    Ok(report) => {
                        let _ = instances::update_instance_by_rel(&rel_dir, |cfg| {
                            cfg.prepared = true;
                            cfg.processors_pending = false;
                        });
                        let gv = this.dialogs.preparing.game_version.clone();
                        this.dialogs.preparing.finish(Some(report.jar_path));
                        this.refresh_instances();
                        this.open_java_picker_with_version(rel_dir, gv, cx);
                    }
                    Err(e) => {
                        tracing::error!("Vanilla prepare failed: {e}");
                        this.dialogs.preparing.fail(format!("{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Start a modded flow for a freshly created instance.
    pub(super) fn start_modded_prepare(
        &mut self,
        rel_dir: String,
        loader: LoaderKind,
        loader_version: String,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.preparing.reset(
            PrepareFlow::Modded(loader),
            Some(rel_dir.clone()),
            game_version.clone(),
            loader_version.clone(),
        );
        let progress = LoaderProgress::new();
        self.dialogs.preparing.loader_progress = Some(progress.clone());
        self.dialogs.preparing.vanilla_progress = None;
        cx.notify();

        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                if assets::needs_client_jar(&game_version) {
                    crate::launcher::downloads::download_client_jar_blocking(&game_version)
                        .map_err(|e| anyhow::anyhow!(e))?;
                }
                if assets::needs_index(&game_version) {
                    let rt = tokio_rt()?;
                    rt.block_on(assets::download_index(&game_version))?;
                }
                loaders::install_loader_blocking(
                    loader,
                    &loader_version,
                    &game_version,
                    &LoaderProgress::new(),
                )
            });
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.preparing.running = false;
                match result {
                    Ok(()) => {
                        let _ = instances::update_instance_by_rel(&rel_dir, |cfg| {
                            cfg.prepared = true;
                            cfg.processors_pending = loader.defers_processors();
                        });
                        let gv = this.dialogs.preparing.game_version.clone();
                        this.dialogs.preparing.finish(None);
                        this.refresh_instances();
                        this.open_java_picker_with_version(rel_dir, gv, cx);
                    }
                    Err(e) => {
                        tracing::error!("{} prepare failed: {e}", loader.label());
                        this.dialogs.preparing.fail(format!("{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn retry_prepare(&mut self, cx: &mut Context<Self>) {
        let Some(rel_dir) = self.dialogs.preparing.rel_dir.clone() else {
            return;
        };
        let flow = self.dialogs.preparing.flow;
        let game_version = self.dialogs.preparing.game_version.clone();
        let loader_version = self.dialogs.preparing.loader_version.clone();
        match flow {
            PrepareFlow::Vanilla => self.start_vanilla_prepare(rel_dir, game_version, cx),
            PrepareFlow::Modded(kind) => {
                self.start_modded_prepare(rel_dir, kind, loader_version, game_version, cx)
            }
        }
    }

    pub(super) fn close_preparing(&mut self, cx: &mut Context<Self>) {
        self.dialogs.preparing.open = false;
        cx.notify();
    }

    pub(super) fn tick_preparing(&mut self) -> bool {
        if !self.dialogs.preparing.open {
            return false;
        }
        self.dialogs.preparing.sync_steps();
        self.dialogs.preparing.running
    }
}

// ─── Java picker state ─────────────────────────────────────────────────────

/// The finalize "Do you want to install Java?" dialog state.
pub(super) struct JavaPickerState {
    pub open: bool,
    pub rel_dir: Option<String>,
    pub game_version: String,
    pub wanted_major: Option<u32>,
    pub sources: Option<crate::launcher::java::javamanager::JavaSources>,
    pub installing_provider: Option<String>,
    pub install_fraction: f32,
    /// Selected provider id in the dropdown (mojang/azul/adoptium).
    pub selected_provider: String,
    /// Selected Java version key in the dropdown for the selected provider.
    pub selected_version: String,
}

impl JavaPickerState {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            rel_dir: None,
            game_version: String::new(),
            wanted_major: None,
            sources: None,
            installing_provider: None,
            install_fraction: 0.0,
            selected_provider: \"mojang\".to_string(),
            selected_version: String::new(),
        }
    }
}

pub(super) use crate::launcher::java::javamanager as jm;

impl JavaClientView {
    /// Open the Java picker for `rel_dir`, resolving the wanted major from
    /// the instance's game version and refreshing `javasource.json` when
    /// stale. Skipped when a matching Java is already installed.
    pub(super) fn open_java_picker_with_version(
        &mut self,
        rel_dir: String,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        let wanted_major = crate::launcher::java::catalog::java_major_for_version(&game_version)
            .or_else(|| {
                crate::launcher::java::javamanager::java_major(&game_version)
                    .map(|m| m as u32)
            })
            .or(Some(17));
        if let Some(major) = wanted_major {
            if jm::find_installed_with_major(major).is_some() {
                return;
            }
        }

                let sources = jm::load_sources().ok();
        let default_provider = \"mojang\".to_string();
        let default_version = sources
            .as_ref()
            .and_then(|s| s.java.source.get(\"mojang\"))
            .and_then(|m| m.keys().next().cloned())
            .unwrap_or_default();
        self.dialogs.java_picker = JavaPickerState {
            open: true,
            rel_dir: Some(rel_dir),
            game_version,
            wanted_major,
            sources,
            installing_provider: None,
            install_fraction: 0.0,
            selected_provider: default_provider,
            selected_version: default_version,
        };
        if jm::sources_stale() {
            let exec = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let refreshed = exec
                    .spawn(async move {
                        crate::launcher::java::javamanager::refresh_sources_blocking()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                                        if let Ok(sources) = refreshed {
                        let selected_provider = this.dialogs.java_picker.selected_provider.clone();
                        let selected_version = this.dialogs.java_picker.selected_version.clone();
                        let has_selected = sources
                            .java
                            .source
                            .get(&selected_provider)
                            .and_then(|m| m.get(&selected_version))
                            .is_some();
                        this.dialogs.java_picker.sources = Some(sources.clone());
                        if !has_selected {
                            let fallback_version = sources
                                .java
                                .source
                                .get(&selected_provider)
                                .and_then(|m| m.keys().next().cloned())
                                .unwrap_or_default();
                            this.dialogs.java_picker.selected_version = fallback_version;
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

        pub(super) fn select_java_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        self.dialogs.java_picker.selected_provider = provider.clone();
        let next_version = self
            .dialogs
            .java_picker
            .sources
            .as_ref()
            .and_then(|s| s.java.source.get(&provider))
            .and_then(|m| m.keys().next().cloned())
            .unwrap_or_default();
        self.dialogs.java_picker.selected_version = next_version;
        cx.notify();
    }

    pub(super) fn select_java_version(&mut self, version: String, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        self.dialogs.java_picker.selected_version = version;
        cx.notify();
    }

    pub(super) fn install_selected_java(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        let provider = self.dialogs.java_picker.selected_provider.clone();
        let Some(sources) = self.dialogs.java_picker.sources.clone() else {
            return;
        };
        let selected_version = self.dialogs.java_picker.selected_version.clone();
        let entry = sources
            .java
            .source
            .get(&provider)
            .and_then(|m| {
                if !selected_version.is_empty() {
                    m.get(&selected_version).cloned()
                } else {
                    m.values().next().cloned()
                }
            });
        let Some(entry) = entry else {
            return;
        };
        let version = if selected_version.is_empty() {
            entry.version.clone()
        } else {
            selected_version
        };
        let Some(rel_dir) = self.dialogs.java_picker.rel_dir.clone() else {
            return;
        };

        self.dialogs.java_picker.installing_provider = Some(provider.clone());
        self.dialogs.java_picker.install_fraction = 0.0;
        cx.notify();

        let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let total = Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.java_picker_progress = Some((Arc::clone(&progress), Arc::clone(&total)));

        let exec = cx.background_executor().clone();
        let link = entry.download_link.clone();
        let provider_for_install = provider.clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                jm::install_with_progress(&provider_for_install, &version, &link, {
                    let progress = Arc::clone(&progress);
                    let total = Arc::clone(&total);
                    move |done, tot| {
                        progress.store(done, std::sync::atomic::Ordering::Relaxed);
                        total.store(tot, std::sync::atomic::Ordering::Relaxed);
                    }
                })
            });
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.java_picker.installing_provider = None;
                this.java_picker_progress = None;
                match result {
                    Ok(entry) => {
                        if let Some(exe) = jm::installed_java_exe(&provider, &entry.version) {
                            let _ = instances::update_instance_by_rel(&rel_dir, |cfg| {
                                cfg.java_path = Some(exe.to_string_lossy().to_string());
                            });
                        }
                        this.refresh_instances();
                        this.set_notice(format!(\"Java {} installed\", entry.version), false, cx);
                        this.dialogs.java_picker.open = false;
                    }
                    Err(e) => {
                        tracing::error!(\"Java install failed: {e}\");
                        this.set_notice(format!(\"Java install failed: {e}\"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Backward-compatible name used by older code paths.
    pub(super) fn pick_java_provider(&mut self, provider: &'static str, cx: &mut Context<Self>) {
        self.select_java_provider(provider.to_string(), cx);
        self.install_selected_java(cx);
    }
        pub(super) fn render_java_picker_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        let picker = &self.dialogs.java_picker;
        let wanted_major = picker.wanted_major.unwrap_or(17);
        let installing = picker.installing_provider.clone();
        let progress_frac = picker.install_fraction;
        let sources = picker.sources.clone();
        let game_version = picker.game_version.clone();
        let selected_provider = picker.selected_provider.clone();
        let selected_version = picker.selected_version.clone();
        let busy = installing.is_some();

        let subtitle = format!(
            "Minecraft {} needs Java {}. Choose a provider and version, then install.",
            if game_version.is_empty() { "?".to_string() } else { game_version },
            wanted_major
        );

        let provider_labels: Vec<&str> = PROVIDERS.iter().map(|p| provider_label(p)).collect();
        let provider_active = PROVIDERS
            .iter()
            .position(|p| *p == selected_provider.as_str())
            .unwrap_or(0);
        let provider_value = provider_label(&selected_provider).to_string();

        let provider_popup = menu_select(
            "java-picker-provider",
            "Provider",
            "coffee",
            &provider_value,
            &provider_labels,
            provider_active,
            self.open_menu == Some("java-picker-provider-popup"),
            cx.listener(|this, open: &bool, _, cx| {
                this.set_menu_open("java-picker-provider-popup", *open, cx);
            }),
            &view,
            |this, idx, _window, cx| {
                if let Some(provider) = PROVIDERS.get(idx) {
                    this.select_java_provider((*provider).to_string(), cx);
                }
            },
        );

        let mut version_keys: Vec<String> = sources
            .as_ref()
            .and_then(|s| s.java.source.get(&selected_provider))
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        version_keys.sort();
        version_keys.reverse();
        let version_labels: Vec<String> = if version_keys.is_empty() {
            vec![format!("Java {} (loading...)", wanted_major)]
        } else {
            version_keys
                .iter()
                .map(|v| format!("Java {}", v))
                .collect()
        };
        let version_label_refs: Vec<&str> = version_labels.iter().map(|s| s.as_str()).collect();
        let version_active = if version_keys.is_empty() {
            0
        } else {
            version_keys
                .iter()
                .position(|v| v == &selected_version)
                .unwrap_or(0)
        };
        let version_value = if version_keys.is_empty() {
            if sources.is_none() { "Loading versions...".to_string() } else { format!("Java {}", wanted_major) }
        } else {
            format!("Java {}", version_keys.get(version_active).cloned().unwrap_or_else(|| selected_version.clone()))
        };

        let version_popup = menu_select(
            "java-picker-version",
            "Version",
            "deployed_code",
            &version_value,
            &version_label_refs,
            version_active,
            self.open_menu == Some("java-picker-version-popup"),
            cx.listener(|this, open: &bool, _, cx| {
                this.set_menu_open("java-picker-version-popup", *open, cx);
            }),
            &view,
            {
                let version_keys = version_keys.clone();
                move |this, idx, _window, cx| {
                    if let Some(version) = version_keys.get(idx) {
                        this.select_java_version(version.clone(), cx);
                    }
                }
            },
        );

        let selected_entry = sources
            .as_ref()
            .and_then(|s| s.java.source.get(&selected_provider))
            .and_then(|m| {
                if !selected_version.is_empty() {
                    m.get(&selected_version).or_else(|| m.values().next())
                } else {
                    m.values().next()
                }
            });
        let detail_line = match selected_entry {
            Some(entry) => {
                let mut v = format!("Selected: {} � Java {}", provider_label(&selected_provider), entry.version);
                if entry.size > 0 { v.push_str(&format!(" � ~{} MiB", entry.size))); }
                v
            }
            None => "Loading available Java versions from providers...".to_string(),
        };

        let mut status_row = div().flex().flex_row().items_center().gap(rem(10.0));
        if busy {
            status_row = status_row
                .child(m3_circular_download(18.0, now_ms, progress_frac))
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("Installing... {}%", (progress_frac * 100.0) as u32)),
                );
        } else if sources.is_none() {
            status_row = status_row
                .child(m3_circular_download(18.0, now_ms, 0.0))
                .child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child("Loading providers..."),
                );
        } else {
            status_row = status_row.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(detail_line),
            );
        }

                let can_install = !busy && selected_entry.is_some();
        let cancel_btn = material_button("java-picker-cancel", ButtonVariant::Text)
            .label("Cancel")
            .when(!busy, |b| b.on_click(cx.listener(|this, _, _, cx| this.close_java_picker(cx))));
        let mut install_btn = material_button("java-picker-install", ButtonVariant::Filled)
            .label(if busy { "Installing..." } else { "Install" });
        if can_install {
            install_btn = install_btn.on_click(cx.listener(|this, _, _, cx| this.install_selected_java(cx)));
        }

        let actions = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(rem(12.0))
            .pt(rem(8.0))
            .child(cancel_btn)
            .child(install_btn);

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(20.0))
            .p(px(28.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(subtitle),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(6.0))
                            .child(m3_type(div(), TypeRole::LabelLarge).text_color(color(ColorRole::ON_SURFACE)).child("Provider"))
                            .child(provider_popup),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(rem(6.0))
                            .child(m3_type(div(), TypeRole::LabelLarge).text_color(color(ColorRole::ON_SURFACE)).child("Version"))
                            .child(version_popup),
                    )
                    .child(status_row)
                    .when(busy, |d| d.child(m3_linear_indicator(progress_frac, now_ms))),
            )
            .child(actions);

        MaterialDialog::new("java-picker-dialog")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Do you want to install Java?")
            .animation(DialogAnimation::SlideUp)
            .modal(self.dialogs.java_picker.open)
            .content(div().p(rem(4.0)).child(body))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.dialogs.java_picker.installing_provider.is_none() {
                            this.close_java_picker(cx);
                        }
                    });
                }
            })
    }
}
const PROVIDERS: [&str; 3] = ["mojang", "azul", "adoptium"];

fn provider_label(provider: &str) -> &'static str {
    match provider {
        "mojang" => "Mojang",
        "azul" => "Azul",
        _ => "Adoptium",
    }
}

// ─── Group dialogs (create + Edit Group List with drag banners) ────────────

impl JavaClientView {
    pub(super) fn open_create_group_dialog(&mut self, cx: &mut Context<Self>) {
        self.create_group_open = true;
        cx.notify();
    }

    pub(super) fn render_create_group_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let input = Self::ensure_group_input(&mut self.create_group_input, window, cx);
        let field = TextField::new("java-create-group-input", &input)
            .w_full()
            .placeholder("Group name")
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);
        MaterialDialog::new("java-create-group-dialog")
            .size(DialogSize::Small)
            .width(380.0)
            .headline("Create group")
            .close_button("Cancel")
            .animation(DialogAnimation::SlideUp)
            .modal(self.create_group_open)
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("A group is a real folder under instances/ — instances you drag into it live there."),
                    )
                    .child(field),
            )
            .action(
                material_button("java-create-group-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.create_group_open = false;
                        cx.notify();
                    })),
            )
            .action(
                material_button("java-create-group-ok", ButtonVariant::Filled)
                    .icon(button_icon("create_new_folder"))
                    .child("Create")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_create_group(cx);
                    })),
            )
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.create_group_open = false;
                        cx.notify();
                    });
                }
            })
    }

    /// Edit Group List: every group as a **full-width banner** you hold and
    /// drag to reorder (the banners snap under the pointer), with the
    /// up/down buttons as a keyboard-friendly alternative.
    pub(super) fn render_group_list_editor(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        let groups = group_folders(&self.instances_layout);
        let dragging = self.banner_drag.clone();

        // Bounds are re-recorded every paint (the canvas sees the real
        // banner box); clear before the loop, each banner appends.
        let bounds_slot = Arc::clone(&self.banner_bounds);
        if let Ok(mut slot) = bounds_slot.lock() {
            slot.clear();
        }
        let mut banners = div().flex().flex_col().gap(rem(10.0));
        for (idx, group) in groups.iter().enumerate() {
            let g = group.clone();
            let g_press = group.clone();
            let banner_slot = Arc::clone(&bounds_slot);
            let banner_name = group.clone();
            let is_dragging = dragging.as_ref().map(|d| &d.name) == Some(group);
            let held = self
                .banner_hold
                .as_ref()
                .map(|h| h.name == *group && h.held_ms > 250.0)
                .unwrap_or(false);
            let _ = now_ms;
            banners = banners.child(
                div()
                    .id(SharedString::from(
                        format!("java-banner-{group}").leak(),
                    ))
                    .w_full()
                    .h(px(56.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .pl(rem(14.0))
                    .pr(rem(8.0))
                    .rounded(px(16.0))
                    .bg(color(if is_dragging {
                        ColorRole::SECONDARY_CONTAINER
                    } else {
                        ColorRole::SURFACE_CONTAINER_HIGH
                    }))
                    .border_1()
                    .border_color(color(if held || is_dragging {
                        ColorRole::PRIMARY
                    } else {
                        ColorRole::OUTLINE_VARIANT
                    }))
                    .shadow_lg()
                    .when(is_dragging, |b| b.opacity(0.92))
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.banner_pressed(&g_press, ev.position, idx, cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.banner_released(cx);
                        }),
                    )
                    .relative()
                    .child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds, _, _window, _| {
                                if let Ok(mut slot) = banner_slot.lock() {
                                    slot.retain(|(n, _, _)| n != &banner_name);
                                    slot.push((
                                        banner_name.clone(),
                                        bounds.origin.y,
                                        bounds.size.height,
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(role_icon("drag_indicator", 18.0, ColorRole::ON_SURFACE_VARIANT))
                    .child(role_icon("folder", 18.0, ColorRole::PRIMARY))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child(group.clone()),
                            ),
                    )
                    .child(
                        IconButton::new(
                            SharedString::from(format!("java-group-up-{idx}").leak()),
                            button_icon("arrow_upward"),
                            "Move up",
                        )
                        .button_size(ButtonSize::Small)
                        .disabled(idx == 0)
                        .on_click(cx.listener({
                            let g = g.clone();
                            move |this, _, _, cx| this.move_group(&g, -1, cx)
                        })),
                    )
                    .child(
                        IconButton::new(
                            SharedString::from(format!("java-group-down-{idx}").leak()),
                            button_icon("arrow_downward"),
                            "Move down",
                        )
                        .button_size(ButtonSize::Small)
                        .disabled(idx == groups.len().saturating_sub(1))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_group(&g, 1, cx);
                        })),
                    ),
            );
        }

        MaterialDialog::new("java-group-list-editor")
            .size(DialogSize::Medium)
            .width(520.0)
            .headline("Edit Group List")
            .close_button("Done")
            .animation(DialogAnimation::SlideUp)
            .modal(self.group_editor_open)
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(14.0))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Hold a banner and drag it to reorder the groups — the Instances tab follows this order."),
                    )
                    .child(banners),
            )
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.group_editor_open = false;
                        cx.notify();
                    });
                }
            })
    }

    /// Banner press: start the hold timer; drag activates after 250 ms.
    pub(super) fn banner_pressed(
        &mut self,
        group: &str,
        position: Point<Pixels>,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        let _ = position;
        self.banner_hold = Some(BannerHold {
            name: group.to_string(),
            idx,
            held_ms: 0.0,
        });
        cx.notify();
    }

    pub(super) fn banner_released(&mut self, cx: &mut Context<Self>) {
        // Apply the reorder: the dragged banner takes the index of the
        // banner under the release pointer.
        if let Some(drag) = self.banner_drag.take() {
            let groups = group_folders(&self.instances_layout);
            let mut ids: Vec<String> = groups.clone();
            if let Some(from) = ids.iter().position(|g| g == &drag.name) {
                ids.remove(from);
                let to = drag.target_idx.min(ids.len());
                ids.insert(to, drag.name.clone());
                let mut lay = self.instances_layout.clone();
                layout::set_group_order_by_name(&mut lay, &ids);
                let _ = layout::save(&lay);
                self.instances_layout = lay;
            }
        }
        self.banner_hold = None;
        cx.notify();
    }

    pub(super) fn tick_banner_hold(&mut self, position: Point<Pixels>) -> bool {
        let Some(hold) = &mut self.banner_hold else {
            return false;
        };
        hold.held_ms += 16.0;
        if hold.held_ms > 250.0 {
            self.banner_drag = Some(BannerDrag {
                name: hold.name.clone(),
                target_idx: hold.idx,
            });
        }
        if let Some(drag) = &mut self.banner_drag {
            // Update the target index from the pointer Y against the
            // recorded banner bounds.
            let y = f32::from(position.y);
            let mut target = 0usize;
            if let Ok(bounds) = self.banner_bounds.lock() {
                for (i, (_, oy, oh)) in bounds.iter().enumerate() {
                    if y >= f32::from(*oy) && y <= f32::from(*oy) + f32::from(*oh) {
                        target = i;
                    }
                }
            }
            drag.target_idx = target;
            return true;
        }
        false
    }

    pub(super) fn move_group(&mut self, group: &str, dir: i32, cx: &mut Context<Self>) {
        let groups = group_folders(&self.instances_layout);
        let Some(at) = groups.iter().position(|g| g == group) else {
            return;
        };
        let target = at as i32 + dir;
        if target < 0 || target as usize >= groups.len() {
            return;
        }
        let mut ids = groups.clone();
        ids.swap(at, target as usize);
        let mut lay = self.instances_layout.clone();
        layout::set_group_order_by_name(&mut lay, &ids);
        let _ = layout::save(&lay);
        self.instances_layout = lay;
        cx.notify();
    }

    /// Context menus + small dialogs, mounted once (above the content).
    pub(super) fn render_instance_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tile_menu = if self.open_tile_menu_slug.is_some() {
            self.render_tile_menu(cx)
        } else {
            div().into_any_element()
        };
        let group_menu = if self.open_group_menu_id.is_some() {
            self.render_group_menu(cx)
        } else {
            div().into_any_element()
        };
        let create_group = if self.create_group_open {
            self.render_create_group_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let group_editor = if self.group_editor_open {
            self.render_group_list_editor(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // The drag ghost: while a tile drag is active, a labeled chip
        // follows the pointer (the source tile dims in the grid).
        let ghost = if let Some(drag) = &self.tile_drag {
            if drag.active {
                let (x, y) = (f32::from(drag.position.x), f32::from(drag.position.y));
                let name = drag.rel.rsplit('/').next().unwrap_or(&drag.rel).to_string();
                Some(
                    div()
                        .absolute()
                        .left(px(x - 90.0))
                        .top(px(y - 64.0))
                        .px(rem(12.0))
                        .py(rem(8.0))
                        .rounded(px(14.0))
                        .bg(color(ColorRole::SECONDARY_CONTAINER))
                        .shadow_lg()
                        .opacity(0.96)
                        .flex()
                        .items_center()
                        .gap(rem(6.0))
                        .child(role_icon(
                            "drag_indicator",
                            14.0,
                            ColorRole::ON_SECONDARY_CONTAINER,
                        ))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                                .child(name),
                        )
                        .into_any_element(),
                )
            } else {
                None
            }
        } else {
            None
        };
        div()
            .size_full()
            .absolute()
            .inset_0()
            .child(tile_menu)
            .child(group_menu)
            .child(create_group)
            .child(group_editor)
            .when_some(ghost, |el, g| el.child(g))
            .into_any_element()
    }

    pub(super) fn ensure_group_input(
        slot: &mut Option<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(existing) = slot {
            return existing.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Group name"));
        *slot = Some(input.clone());
        input
    }
}

/// A banner being held (before the drag threshold).
#[derive(Clone, Debug)]
pub(super) struct BannerHold {
    pub name: String,
    pub idx: usize,
    pub held_ms: f64,
}

/// A banner being dragged.
#[derive(Clone, Debug)]
pub(super) struct BannerDrag {
    pub name: String,
    pub target_idx: usize,
}
