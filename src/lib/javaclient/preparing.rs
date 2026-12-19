//! The "Preparing …" dialogs — the download flows that run when an
//! instance is created:
//!
//! - **Preparing Minecraft** (Vanilla): client jar → asset index → objects.
//! - **Preparing Fabric / NeoForge / Forge / Quilt**: loader jar +
//!   companion libraries (+ the installer jar for the Forge family), with
//!   the vanilla index/jar checked first, then the same finalize step.
//!
//! One `MaterialDialog` owns the whole flow: a step list (each row with an
//! M3 linear progress / check / spinner), polled from the tick loop — the
//! downloads run on the background executor and publish into progress
//! handles. When every step lands, the dialog closes and the Java picker
//! (§ dialogs::render_java_picker_dialog) opens.

use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::launcher::java::assets::{self, ProgressHandle};
use crate::launcher::java::loaders::{self, LoaderKind, LoaderProgress};

/// One row of the preparing dialog.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StepStatus {
    Pending,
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
    /// The instance slug the flow belongs to (set `prepared` when done).
    pub slug: Option<String>,
    /// The game version + loader version being prepared (the Java picker
    /// and the failure banner show them).
    pub game_version: String,
    pub loader_version: String,
    pub steps: Vec<PreparingStep>,
    /// Vanilla progress handle (Vanilla flows only).
    pub vanilla_progress: Option<ProgressHandle>,
    /// Loader progress handle (modded flows only).
    pub loader_progress: Option<LoaderProgress>,
    /// True while the background executor is still running the flow.
    pub running: bool,
    /// Set when the flow failed (the failed step + this banner show it).
    pub error: Option<String>,
    /// Result of a successful run: where the client jar landed (the Java
    /// picker's context line).
    pub jar_path: Option<PathBuf>,
}

impl PreparingState {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            flow: PrepareFlow::Vanilla,
            slug: None,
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

    fn reset(&mut self, flow: PrepareFlow, slug: Option<String>, game_version: String, loader_version: String) {
        self.open = true;
        self.flow = flow;
        self.slug = slug;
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

    /// Read the progress handles into the step list (called every tick
    /// while the dialog is open).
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
                // Step 1 — jar.
                if snap.jar_done {
                    self.mark_done(0);
                    self.steps[1].status = if snap.index_done {
                        StepStatus::Done
                    } else {
                        StepStatus::Running(0.5)
                    };
                    // Step 3 — objects.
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
                // Steps 1–2 (vanilla checks) complete before the loader
                // downloads report; step 3 mirrors the fraction.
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

    /// Mark the flow finished (all steps done, `prepared` on the instance).
    pub(super) fn finish(&mut self, jar_path: Option<PathBuf>) {
        self.running = false;
        for step in &mut self.steps {
            step.status = StepStatus::Done;
        }
        self.jar_path = jar_path;
        self.open = false;
    }

    /// Mark the flow failed; `message` lands on the failed step + banner.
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

// ─── Entry points (on JavaClientView) ──────────────────────────────────────

/// A fresh current-thread tokio runtime for one blocking helper call
/// (launcher-core's download stack is async; the callers are not).
fn tokio_rt() -> anyhow::Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread().enable_all().build()?)
}

impl JavaClientView {
    /// Start the vanilla flow for a freshly created instance.
    pub(super) fn start_vanilla_prepare(
        &mut self,
        slug: String,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.preparing.reset(
            PrepareFlow::Vanilla,
            Some(slug.clone()),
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
                        let _ = instances::update_instance(&slug, |cfg| {
                            cfg.prepared = true;
                            cfg.processors_pending = false;
                        });
                        this.dialogs.preparing.finish(Some(report.jar_path));
                        this.refresh_instances();
                        // Finalize: the Java picker opens for the new instance.
                        this.open_java_picker_with_version(
                            &slug,
                            this.dialogs.preparing.game_version.clone(),
                            cx,
                        );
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
        slug: String,
        loader: LoaderKind,
        loader_version: String,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.preparing.reset(
            PrepareFlow::Modded(loader),
            Some(slug.clone()),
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
                // Step A — vanilla jar + index (objects deferred to first
                // launch: the modded flow checks, not downloads).
                if assets::needs_client_jar(&game_version) {
                    crate::launcher::downloads::download_client_jar_blocking(&game_version)
                        .map_err(|e| anyhow::anyhow!(e))?;
                }
                let _handle_unused = ProgressHandle::new();
                let gv = game_version.clone();
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        if assets::needs_index(&gv) {
                            let rt = tokio_rt();
                            if let Ok(rt) = rt {
                                let _ = rt.block_on(assets::download_index(&gv));
                            }
                        }
                    });
                });
                // Step B — the loader jar + libraries (+ installer).
                loaders::install_loader_blocking(loader, &loader_version, &game_version, &loaders::LoaderProgress::new())
            });
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                this.dialogs.preparing.running = false;
                match result {
                    Ok(()) => {
                        let _ = instances::update_instance(&slug, |cfg| {
                            cfg.prepared = true;
                            cfg.processors_pending = loader.defers_processors();
                        });
                        this.dialogs.preparing.finish(None);
                        this.refresh_instances();
                        let gv = this.dialogs.preparing.game_version.clone();
                        this.open_java_picker_with_version(&slug, gv, cx);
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

    /// Retry a failed flow with the same parameters.
    pub(super) fn retry_prepare(&mut self, cx: &mut Context<Self>) {
        let slug = self.dialogs.preparing.slug.clone();
        let flow = self.dialogs.preparing.flow;
        let game_version = self.dialogs.preparing.game_version.clone();
        let loader_version = self.dialogs.preparing.loader_version.clone();
        let Some(slug) = slug else { return };
        match flow {
            PrepareFlow::Vanilla => self.start_vanilla_prepare(slug, game_version, cx),
            PrepareFlow::Modded(kind) => {
                self.start_modded_prepare(slug, kind, loader_version, game_version, cx)
            }
        }
    }

    /// Cancel / close the preparing dialog. The instance stays (it can be
    /// re-prepared later from its tile menu); `prepared` stays false.
    pub(super) fn close_preparing(&mut self, cx: &mut Context<Self>) {
        self.dialogs.preparing.open = false;
        cx.notify();
    }

    /// Poll the preparing progress every frame while the dialog is open.
    pub(super) fn tick_preparing(&mut self) -> bool {
        if !self.dialogs.preparing.open {
            return false;
        }
        self.dialogs.preparing.sync_steps();
        self.dialogs.preparing.running
    }
}

// ─── Java picker state + handlers ──────────────────────────────────────────

/// The finalize "Do you want to install Java?" dialog state.
pub(super) struct JavaPickerState {
    pub open: bool,
    /// The instance slug whose Java is being picked.
    pub slug: Option<String>,
    pub game_version: String,
    /// The Java major the game version wants (17 / 21).
    pub wanted_major: Option<u32>,
    /// `javasource.json` (refreshed live when stale).
    pub sources: Option<crate::launcher::java::javamanager::JavaSources>,
    /// Provider currently installing ("mojang" / "azul" / "adoptium").
    pub installing_provider: Option<String>,
    /// 0..1 install progress of the installing provider.
    pub install_fraction: f32,
}

impl JavaPickerState {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            slug: None,
            game_version: String::new(),
            wanted_major: None,
            sources: None,
            installing_provider: None,
            install_fraction: 0.0,
        }
    }
}

pub(super) use crate::launcher::java::javamanager as jm;

impl JavaClientView {
    /// Open the Java picker for `slug`, resolving the wanted major from the
    /// instance's game version and refreshing `javasource.json` when stale.
    pub(super) fn open_java_picker_with_version(
        &mut self,
        slug: &str,
        game_version: String,
        cx: &mut Context<Self>,
    ) {
        // The wanted major comes from the catalog's per-version javaVersion
        // (fallback: parse the version string; final fallback 17).
        let wanted_major =
            crate::launcher::java::catalog::java_major_for_version(&game_version)
                .or_else(|| {
                    crate::launcher::java::javamanager::java_major(&game_version)
                        .map(|m| m as u32)
                })
                .or(Some(17));

        // Skip the picker entirely when a matching Java is already present.
        if let Some(major) = wanted_major {
            if jm::find_installed_with_major(major).is_some() {
                return;
            }
        }

        self.dialogs.java_picker = JavaPickerState {
            open: true,
            slug: Some(slug.to_string()),
            game_version,
            wanted_major,
            sources: jm::load_sources().ok(),
            installing_provider: None,
            install_fraction: 0.0,
        };
        // Refresh the sources in the background when stale.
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
                        this.dialogs.java_picker.sources = Some(sources);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Install the picked provider's recommended Java, then bind the
    /// instance to it. Runs on the background executor with polled
    /// progress; the dialog stays open showing the bar.
    pub(super) fn pick_java_provider(&mut self, provider: &'static str, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        let Some(sources) = self.dialogs.java_picker.sources.clone() else {
            return;
        };
        let Some((version, entry)) = sources
            .java
            .source
            .get(provider)
            .and_then(|m| m.iter().next().map(|(k, v)| (k.clone(), v.clone())))
        else {
            return;
        };
        let Some(slug) = self.dialogs.java_picker.slug.clone() else {
            return;
        };

        self.dialogs.java_picker.installing_provider = Some(provider.to_string());
        self.dialogs.java_picker.install_fraction = 0.0;
        cx.notify();

        // The install reports through a shared atomic; the tick loop
        // mirrors it into install_fraction while the dialog is open.
        let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let total = Arc::new(std::sync::atomic::AtomicU64::new(0));
        self.java_picker_progress = Some((Arc::clone(&progress), Arc::clone(&total)));

        let exec = cx.background_executor().clone();
        let link = entry.download_link.clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                jm::install_with_progress(provider, &version, &link, {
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
                        // Bind the instance to the new java executable.
                        if let Some(exe) = jm::installed_java_exe(provider, &entry.version) {
                            let _ = instances::update_instance(&slug, |cfg| {
                                cfg.java_path = Some(exe.to_string_lossy().to_string());
                            });
                        }
                        this.refresh_instances();
                        this.set_notice(
                            format!("Java {} installed", entry.version),
                            false,
                            cx,
                        );
                        this.dialogs.java_picker.open = false;
                    }
                    Err(e) => {
                        tracing::error!("Java install failed: {e}");
                        this.dialogs.status =
                            Some(format!("Java install failed: {e}"));
                        this.dialogs.status_error = true;
                        // The picker stays open so another provider can be tried.
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_java_picker(&mut self, cx: &mut Context<Self>) {
        self.dialogs.java_picker.open = false;
        self.dialogs.java_picker.installing_provider = None;
        cx.notify();
    }

    /// Mirror the polled install progress into the dialog each frame.
    pub(super) fn tick_java_picker(&mut self) -> bool {
        if let Some((done, total)) = &self.java_picker_progress {
            let d = done.load(std::sync::atomic::Ordering::Relaxed);
            let t = total.load(std::sync::atomic::Ordering::Relaxed);
            self.dialogs.java_picker.install_fraction = if t == 0 {
                0.0
            } else {
                (d as f32 / t as f32).clamp(0.0, 1.0)
            };
            true
        } else {
            false
        }
    }
}

// ─── The Instances tab ─────────────────────────────────────────────────────

pub(super) use crate::launcher::java::layout;
pub(super) use crate::launcher::java::layout::InstanceLayout;

impl JavaClientView {
    /// The persisted tile layout (reloaded on entry; groups/tiles mutate
    /// through the context menus and drags).
    fn instances_layout(&self) -> InstanceLayout {
        self.instances_layout.clone()
    }

    /// The Instances tab: the "Create group" header, one group section per
    /// persisted group (collapsible, right-click menu), and the bottom
    /// "No group" section. Tiles open the instance's context: for now the
    /// same notice path the Home card uses (the instance view menu lands
    /// with the launch pipeline).
    pub(super) fn render_instances_tab(
        &mut self,
        now_ms: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        self.instances_layout = layout::load();
        let live_slugs: Vec<String> = self
            .instance_entries
            .iter()
            .map(|e| e.slug.clone())
            .collect();
        let mut lay = self.instances_layout();
        layout::prune(&mut lay, &live_slugs);

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .opacity((0.3 + 0.7 * p).clamp(0.0, 1.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(4.0))
                    .child(
                        m3_type(div(), TypeRole::HeadlineMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("Instances"),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "{} instance(s) · right-click a tile or a group for actions",
                                live_slugs.len()
                            )),
                    ),
            )
            .child(
                action_button(cx, "java-instances-create-group", "create_new_folder", "Create group", {
                    |this, _ev, _window, cx| this.open_create_group_dialog(cx)
                }),
            );

        let mut body = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rem(18.0))
            .overflow_hidden();

        // One section per group (display order), then the groupless ones.
        for group in &lay.groups {
            let members = layout::group_member_slugs(&lay, &group.id);
            let group_id = group.id.clone();
            let collapsed = group.collapsed;
            let mut section = div().w_full().flex().flex_col().gap(rem(10.0));
            section = section.child(
                div()
                    .id(SharedString::from(format!("java-instances-group-{group_id}").leak()))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .p(rem(8.0))
                    .rounded(px(12.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            this.open_group_menu(&group_id, cx);
                        }),
                    )
                    .child(role_icon(
                        if collapsed { "expand_more" } else { "expand_less" },
                        16.0,
                        ColorRole::ON_SURFACE_VARIANT,
                    ))
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(group.name.clone()),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelSmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("{} · right-click for actions", members.len())),
                    ),
            );
            if !collapsed {
                let tiles = self.render_instance_tiles(&members, cx);
                section = section.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(rem(10.0))
                        .children(tiles),
                );
            }
            body = body.child(section);
        }

        // The groupless section (the bottom, as the spec fixes).
        let groupless = layout::groupless_slugs(&lay);
        if !groupless.is_empty() || lay.groups.is_empty() {
            let tiles = self.render_instance_tiles(&groupless, cx);
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(10.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .p(rem(8.0))
                            .child(role_icon("folder_open", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(if lay.groups.is_empty() {
                                        "Instances".to_string()
                                    } else {
                                        "No group".to_string()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(rem(10.0))
                            .children(tiles),
                    ),
            );
        }

        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .gap(rem(16.0))
            .px(rem(28.0))
            .pt(rem(20.0))
            .child(header)
            .child(body)
            .into_any_element()
    }

    /// One tile per instance slug (display order), each with a right-click
    /// context menu (Open / Rename / Delete).
    fn render_instance_tiles(
        &mut self,
        slugs: &[String],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        slugs
            .iter()
            .enumerate()
            .filter_map(|(_idx, slug)| {
                let entry = self.instance_entries.iter().find(|e| &e.slug == slug)?;
                let cfg = &entry.cfg;
                let bg = cfg
                    .icon_bg
                    .as_deref()
                    .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
                    .unwrap_or(0x6750A4);
                let symbol_name = cfg.icon_symbol.as_deref().unwrap_or("deployed_code");
                let slug_id: &'static str =
                    Box::leak(format!("java-instance-tile-{slug}").into_boxed_str());
                let slug_for_menu = slug.clone();
                let prepared_tag = if cfg.prepared {
                    "Ready".to_string()
                } else {
                    "Preparing…".to_string()
                };
                Some(
                    div()
                        .id(slug_id)
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, _, cx| {
                                this.open_tile_menu(&slug_for_menu, cx);
                            }),
                        )
                        .child(
                    MaterialCard::new(slug_id, CardVariant::Filled)
                        .rounded(px(16.0))
                        .w(px(196.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .w_full()
                                .p(rem(12.0))
                                .flex()
                                .flex_col()
                                .gap(rem(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(rem(10.0))
                                        .child(
                                            div()
                                                .size(rem(36.0))
                                                .rounded(px(13.0))
                                                .bg(hex_rgba(bg, 1.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    MaterialIcon::from(symbol(symbol_name))
                                                        .size(px(19.0))
                                                        .color(Hsla::from(hex_rgba(
                                                            0xFFFFFF,
                                                            1.0,
                                                        ))),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(rem(1.0))
                                                .child(
                                                    div().overflow_hidden().child(
                                                        m3_type(div(), TypeRole::TitleSmall)
                                                            .text_color(color(ColorRole::ON_SURFACE))
                                                            .child(cfg.name.clone()),
                                                    ),
                                                )
                                                .child(
                                                    m3_type(div(), TypeRole::BodySmall)
                                                        .text_color(color(
                                                            ColorRole::ON_SURFACE_VARIANT,
                                                        ))
                                                        .child(format!(
                                                            "{} · {}",
                                                            cfg.loader, cfg.game_version
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    m3_type(div(), TypeRole::BodySmall)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child(prepared_tag),
                                ),
                        ),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

// ─── Instances tab menus + create group ────────────────────────────────────

impl JavaClientView {
    /// Right-click on a tile: the M3 context menu (Open / Rename / Delete /
    /// Move to group entries live in the group dialog for now).
    pub(super) fn open_tile_menu(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.open_tile_menu_slug = Some(slug.to_string());
        self.open_menu = Some("java-tile-menu");
        cx.notify();
    }

    /// Right-click on a group header: Collapse/Expand, Delete, Edit Group List.
    pub(super) fn open_group_menu(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.open_group_menu_id = Some(group_id.to_string());
        self.open_menu = Some("java-group-menu");
        cx.notify();
    }

    /// The tile context menu popup (rendered by the tab while open).
    pub(super) fn render_tile_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let Some(slug) = self.open_tile_menu_slug.clone() else {
            return div().into_any_element();
        };
        let menu = MaterialMenu::new("java-tile-menu-items")
            .item({
                let view = view.clone();
                let slug_open = slug.clone();
                MaterialMenuItem::new("Open instance")
                    .leading(button_icon("open_in_new"))
                    .on_click(move |_, _, cx| {
                        let slug = slug_open.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.open_tile_menu_slug = None;
                            this.set_notice(
                                format!("Opening {slug} — the launch pipeline lands next session"),
                                false,
                                cx,
                            );
                            cx.notify();
                        });
                    })
            })
            .item({
                let view = view.clone();
                let slug_del = slug.clone();
                MaterialMenuItem::new("Delete instance")
                    .leading(button_icon("delete"))
                    .on_click(move |_, _, cx| {
                        let slug = slug_del.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.open_tile_menu_slug = None;
                            this.delete_instance_tile(&slug, cx);
                        });
                    })
            });
        MenuPopup::new("java-tile-menu", action_button_static("tile-menu-trigger", "more_vert", "Menu"), menu)
            .open(self.open_menu == Some("java-tile-menu"))
            .on_open_change({
                let view = view.clone();
                move |open: &bool, _window, cx| {
                    if !open {
                        let _ = view.update(cx, |this, cx| {
                            this.open_tile_menu_slug = None;
                            this.open_menu = None;
                            cx.notify();
                        });
                    }
                }
            })
            .into_any_element()
    }

    /// The group context menu popup (Collapse/Expand, Delete, Edit Group List).
    pub(super) fn render_group_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let Some(group_id) = self.open_group_menu_id.clone() else {
            return div().into_any_element();
        };
        let collapsed = self
            .instances_layout
            .groups
            .iter()
            .find(|g| g.id == group_id)
            .map(|g| g.collapsed)
            .unwrap_or(false);
        let toggle_label = if collapsed { "Expand" } else { "Collapse" };
        let menu = MaterialMenu::new("java-group-menu-items")
            .item({
                let view = view.clone();
                let gid = group_id.clone();
                MaterialMenuItem::new(toggle_label)
                    .leading(button_icon(if collapsed { "expand_more" } else { "expand_less" }))
                    .on_click(move |_, _, cx| {
                        let gid = gid.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.open_group_menu_id = None;
                            this.toggle_group_collapse(&gid, cx);
                        });
                    })
            })
            .item({
                let view = view.clone();
                let gid = group_id.clone();
                MaterialMenuItem::new("Delete group")
                    .leading(button_icon("delete"))
                    .on_click(move |_, _, cx| {
                        let gid = gid.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.open_group_menu_id = None;
                            this.delete_instance_group(&gid, cx);
                        });
                    })
            })
            .item({
                let view = view.clone();
                MaterialMenuItem::new("Edit Group List")
                    .leading(button_icon("tune"))
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.open_group_menu_id = None;
                            this.open_group_list_editor(cx);
                        });
                    })
            });
        MenuPopup::new(
            "java-group-menu",
            action_button_static("group-menu-trigger", "more_vert", "Menu"),
            menu,
        )
        .open(self.open_menu == Some("java-group-menu"))
        .on_open_change({
            let view = view.clone();
            move |open: &bool, _window, cx| {
                if !open {
                    let _ = view.update(cx, |this, cx| {
                        this.open_group_menu_id = None;
                        this.open_menu = None;
                        cx.notify();
                    });
                }
            }
        })
        .into_any_element()
    }

    /// Collapse/expand one group (persisted).
    pub(super) fn toggle_group_collapse(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let mut lay = self.instances_layout();
        if let Some(g) = lay.groups.iter_mut().find(|g| g.id == group_id) {
            g.collapsed = !g.collapsed;
        }
        if layout::save(&lay).is_ok() {
            self.instances_layout = lay;
        }
        cx.notify();
    }

    /// Delete a group — its tiles fall to "No group" (bottom), preserving
    /// their relative order.
    pub(super) fn delete_instance_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let mut lay = self.instances_layout();
        layout::delete_group(&mut lay, group_id);
        if layout::save(&lay).is_ok() {
            self.instances_layout = lay;
            self.set_notice("Group deleted — its tiles moved to No group", false, cx);
        }
        cx.notify();
    }

    /// Delete one instance (tile menu): remove the folder + layout entries.
    pub(super) fn delete_instance_tile(&mut self, slug: &str, cx: &mut Context<Self>) {
        let dir = match instances::instance_dir_of(slug) {
            Ok(dir) => dir,
            Err(e) => {
                self.set_notice(format!("Could not find instance: {e}"), true, cx);
                return;
            }
        };
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {
                let mut lay = self.instances_layout();
                lay.order.retain(|s| s != slug);
                lay.group_of.remove(slug);
                let _ = layout::save(&lay);
                self.refresh_instances();
                self.set_notice(format!("Deleted instance {slug}"), false, cx);
            }
            Err(e) => {
                tracing::error!("Deleting instance {slug}: {e}");
                self.set_notice(format!("Could not delete instance {slug}: {e}"), true, cx);
            }
        }
        cx.notify();
    }

    /// Create-group dialog open (a small MaterialDialog with one input).
    pub(super) fn open_create_group_dialog(&mut self, cx: &mut Context<Self>) {
        self.create_group_open = true;
        cx.notify();
    }

    /// The Edit Group List dialog (the banner reorder list) opens here;
    /// the drag-reorder lands with the pointer work below.
    pub(super) fn open_group_list_editor(&mut self, cx: &mut Context<Self>) {
        self.create_group_open = false;
        // The editor is a dialog listing groups; reordering lands via
        // move-before actions (right-click on a banner → Move up/down) —
        // hold-and-drag lands with the pointer integration pass.
        self.group_editor_open = true;
        cx.notify();
    }

    /// Commit the create-group dialog.
    pub(super) fn submit_create_group(&mut self, cx: &mut Context<Self>) {
        let name = self
            .create_group_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let mut lay = self.instances_layout();
        layout::add_group(&mut lay, &name);
        if layout::save(&lay).is_ok() {
            self.instances_layout = lay;
            self.set_notice(format!("Group {name} created — drag tiles into it"), false, cx);
        }
        self.create_group_open = false;
        cx.notify();
    }
}

// ─── Group dialogs + context menu popups (mounted by mod.rs) ───────────────

/// A static-id menu trigger button (the popup anchor; invisible in flow —
/// the popups are controlled and positioned by the kit).
pub(super) fn action_button_static(id: &'static str, icon: &str, label: &str) -> MaterialButton {
    material_button(id, ButtonVariant::Text)
        .button_size(ButtonSize::Small)
        .icon(button_icon(icon))
        .child(label.to_string())
}

impl JavaClientView {
    /// The create-group mini dialog.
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
            .width(360.0)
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
                            .child("Name the group — tiles can then be moved into it."),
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
                    .icon(button_icon("add"))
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

    /// The Edit Group List dialog: every group as a long banner row with
    /// Move up / Move down (the hold-and-drag reorder lands with the
    /// pointer pass; the order these buttons write is the same one).
    pub(super) fn render_group_list_editor(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let mut banners = div().flex().flex_col().gap(rem(8.0));
        let ids: Vec<String> = self
            .instances_layout
            .groups
            .iter()
            .map(|g| g.id.clone())
            .collect();
        for (idx, group) in self.instances_layout.groups.clone().iter().enumerate() {
            let id_up = group.id.clone();
            let id_down = group.id.clone();
            banners = banners.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .p(rem(10.0))
                    .rounded(px(14.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child(group.name.clone()),
                            ),
                    )
                    .child(
                        IconButton::new(
                            SharedString::from(format!("java-group-up-{idx}").leak()),
                            button_icon("arrow_upward"),
                            "Move up",
                        )
                        .disabled(idx == 0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_group(&id_up, -1, cx);
                        })),
                    )
                    .child(
                        IconButton::new(
                            SharedString::from(format!("java-group-down-{idx}").leak()),
                            button_icon("arrow_downward"),
                            "Move down",
                        )
                        .disabled(idx == ids.len().saturating_sub(1))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_group(&id_down, 1, cx);
                        })),
                    ),
            );
        }
        MaterialDialog::new("java-group-list-editor")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline("Edit Group List")
            .close_button("Done")
            .animation(DialogAnimation::SlideUp)
            .modal(self.group_editor_open)
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(12.0))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("The display order of the group sections — reorder to change the tab's priority."),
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

    /// Move one group up (-1) / down (+1) in the display order.
    pub(super) fn move_group(&mut self, group_id: &str, dir: i32, cx: &mut Context<Self>) {
        let mut lay = self.instances_layout();
        let Some(at) = lay.groups.iter().position(|g| g.id == group_id) else {
            return;
        };
        let target = at as i32 + dir;
        if target < 0 || target as usize >= lay.groups.len() {
            return;
        }
        lay.groups.swap(at, target as usize);
        if layout::save(&lay).is_ok() {
            self.instances_layout = lay;
        }
        cx.notify();
    }

    /// The context menu popups + small dialogs, mounted once by mod.rs
    /// (above the other dialogs so right-click menus paint over them).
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
        div()
            .size_full()
            .child(tile_menu)
            .child(group_menu)
            .child(create_group)
            .child(group_editor)
            .into_any_element()
    }
}

impl JavaClientView {
    /// Lazily create the create-group input (the same pattern the other
    /// dialog inputs use).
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
