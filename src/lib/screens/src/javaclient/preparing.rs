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

use crate::scale::sx;
use super::dialogs::{DIALOG_CORNER, Face};
use gpui_kit_material::tokens::elevation;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;
use crate::launcher::java::assets::{self, ProgressHandle};
use crate::launcher::java::layout;
use crate::launcher::java::loaders::{self, LoaderKind, LoaderProgress};
use crate::launcher::rust::instances as rust_instances;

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
    /// Numbers for the right end of the row while it runs, e.g.
    /// "451 / 5129 files · 9%"; empty when there is nothing to count.
    pub detail: String,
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

/// "9%" — floor, so 100% only shows once the step is really done.
fn pct(fraction: f32) -> u32 {
    (fraction.clamp(0.0, 1.0) * 100.0).floor() as u32
}

/// The caption for a step that counts files: "451 / 5129 files · 8%".
pub(super) fn files_caption(done: u64, total: u64) -> String {
    let percent = pct(done as f32 / total as f32);
    format!("{done} / {total} files · {percent}%")
}

/// The caption for the client-jar step: it is one file, so it shows its
/// byte progress ("25.1 MB / 25.6 MB · 98%") once the manifest size is
/// known; nothing before the first byte.
fn jar_caption(bytes: u64, total: u64) -> String {
    if total == 0 {
        return String::new();
    }
    let fraction = (bytes as f32 / total as f32).clamp(0.0, 1.0);
    format!(
        "{} / {} · {}%",
        super::settings::human_bytes(bytes),
        super::settings::human_bytes(total),
        pct(fraction)
    )
}

/// Where the preparing dialog is.
///
/// "Download in background" and the dialog's X do not just hide it: the
/// dialog *sinks* into the top bar's pill, the way the Rust job's popup
/// does (`rust_job::JobPhase`). It stays mounted while it sinks and while
/// it rises again out of the pill, seen through a window that is the pill
/// at one end and the dialog at the other; only in the pill is it gone, and
/// the flow keeps running there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreparePhase {
    Open,
    /// Leaving for the pill.
    Sinking,
    /// In the pill; the flow keeps running.
    Background,
    /// Coming back out of the pill.
    Rising,
}

/// The whole preparing-dialog state (one flow at a time).
pub(super) struct PreparingState {
    /// The dialog is mounted: open, and on its way to or from the pill.
    pub open: bool,
    pub phase: PreparePhase,
    /// How far the current travel is: 0 at the dialog's own bounds, 1 at
    /// the pill's (for a sink), and the other way for a rise.
    pub phase_t: M3Motion,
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
            phase: PreparePhase::Background,
            phase_t: M3Motion::spatial(0.0, 0.0),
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
        self.phase = PreparePhase::Open;
        self.phase_t = M3Motion::spatial(0.0, 0.0);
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
                    detail: String::new(),
                },
                PreparingStep {
                    label: "Download the Minecraft libraries".to_string(),
                    status: StepStatus::Pending,
                    detail: String::new(),
                },
                PreparingStep {
                    label: "Download the Minecraft index".to_string(),
                    status: StepStatus::Pending,
                    detail: String::new(),
                },
                PreparingStep {
                    label: "Download assets into objects".to_string(),
                    status: StepStatus::Pending,
                    detail: String::new(),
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
                        detail: String::new(),
                    },
                    PreparingStep {
                        label: format!("Check the Minecraft {game_version} libraries"),
                        status: StepStatus::Pending,
                        detail: String::new(),
                    },
                    PreparingStep {
                        label: format!("Check the Minecraft {game_version} index"),
                        status: StepStatus::Pending,
                        detail: String::new(),
                    },
                    PreparingStep {
                        label: format!("Download {} {lv} jar", kind.label()),
                        status: StepStatus::Running(0.0),
                        detail: String::new(),
                    },
                ]
            }
        };
    }

    /// Read the progress handles into the step list (every tick while the
    /// flow runs, even when the dialog is minimized to the top-bar pill).
    pub(super) fn sync_steps(&mut self) {
        if !self.running {
            return;
        }
        match self.flow {
            PrepareFlow::Vanilla => {
                let Some(handle) = &self.vanilla_progress else {
                    return;
                };
                let snap = handle.snapshot();
                // The jar step now reports a REAL fraction while the jar
                // streams in (0 stays the flat indeterminate run bar; the
                // linear indicator goes wavy from 10%).
                let jar_frac = if snap.jar_total > 0 {
                    (snap.jar_bytes as f32 / snap.jar_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.steps[0].status = if snap.jar_done {
                    StepStatus::Done
                } else {
                    StepStatus::Running(jar_frac)
                };
                self.steps[0].detail = if snap.jar_done {
                    String::new()
                } else {
                    jar_caption(snap.jar_bytes, snap.jar_total)
                };
                if snap.jar_done {
                    // The libraries step walks every jar with a sha1 check —
                    // no byte stream to show, just the running bar.
                    self.steps[1].status = if snap.libs_done {
                        StepStatus::Done
                    } else {
                        StepStatus::Running(0.0)
                    };
                    self.steps[1].detail = String::new();
                }
                if snap.jar_done && snap.libs_done {
                    self.steps[2].status = if snap.index_done {
                        StepStatus::Done
                    } else {
                        StepStatus::Running(0.5)
                    };
                    let frac = if snap.objects_total == 0 {
                        if snap.index_done {
                            1.0
                        } else {
                            0.0
                        }
                    } else {
                        (snap.objects_done as f32 / snap.objects_total as f32).clamp(0.0, 1.0)
                    };
                    // Files for the asset step: "451 / 5129 files · 8%", the
                    // count the user marked in picture 4.
                    self.steps[3].detail = if snap.objects_total == 0 || snap.index_done && frac >= 1.0 {
                        String::new()
                    } else {
                        files_caption(snap.objects_done, snap.objects_total)
                    };
                    self.steps[3].status = if snap.index_done && frac >= 1.0 {
                        StepStatus::Done
                    } else if snap.index_done {
                        StepStatus::Running(frac)
                    } else {
                        StepStatus::Pending
                    };
                }
            }
            PrepareFlow::Modded(_) => {
                // The vanilla "check" steps stream with real byte fractions
                // while the jar/index download (the loader drives step 3).
                if let Some(handle) = &self.vanilla_progress {
                    let snap = handle.snapshot();
                    if snap.jar_done {
                        self.mark_done(0);
                        self.steps[0].detail = String::new();
                    } else if snap.jar_total > 0 {
                        let jar_frac =
                            (snap.jar_bytes as f32 / snap.jar_total as f32).clamp(0.0, 1.0);
                        self.steps[0].status = StepStatus::Running(jar_frac);
                        self.steps[0].detail = jar_caption(snap.jar_bytes, snap.jar_total);
                    }
                    if snap.jar_done && snap.libs_done {
                        self.mark_done(1);
                    }
                    if snap.index_done {
                        self.mark_done(2);
                    }
                }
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
                self.steps[2].status = StepStatus::Done;
                self.steps[3].detail = if frac >= 1.0 {
                    String::new()
                } else {
                    // The loader step fetches jars: "3 / 12 files · 25%".
                    files_caption(done, total)
                };
                self.steps[3].status = if frac >= 1.0 {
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
            step.detail = String::new();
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
            // The numbers belong to the running row only; a frozen
            // "217 / 5129 files · 4%" next to the error would be noise.
            step.detail = String::new();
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
                let background = !this.dialogs.preparing.open;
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
                        if background {
                            this.set_notice(
                                "Preparation finished — you can now play the instance.",
                                false,
                                cx,
                            );
                        }
                        this.open_java_picker_with_version(rel_dir, gv, cx);
                    }
                    Err(e) => {
                        let message = format!("{e}");
                        tracing::error!("Vanilla prepare failed: {message}");
                        if background {
                            this.set_notice(format!("Preparation failed: {message}"), true, cx);
                        }
                        this.dialogs.preparing.fail(message);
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
        // The vanilla check steps (jar/index) stream byte fractions too —
        // the handle lives on the dialog state and is passed into the
        // background flow below.
        let vanilla = ProgressHandle::new();
        self.dialogs.preparing.vanilla_progress = Some(vanilla.clone());
        cx.notify();

        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = exec.spawn(async move {
                if assets::needs_client_jar(&game_version) {
                    crate::launcher::downloads::download_client_jar_blocking_with(
                        &game_version,
                        Some(&vanilla),
                    )
                    .map_err(|e| anyhow::anyhow!(e))?;
                } else {
                    vanilla.set_jar_done();
                }
                // The version's own libraries (launchwrapper + LWJGL era,
                // guava/brigadier era) — a sha1-verified walk when
                // everything is already on disk.
                if let Err(e) = crate::launcher::downloads::download_libraries_blocking(
                    &game_version,
                ) {
                    tracing::warn!("libraries for {game_version}: {e}");
                }
                vanilla.set_libs_done();
                if assets::needs_index(&game_version) {
                    let rt = tokio_rt()?;
                    rt.block_on(assets::download_index(&game_version))?;
                    vanilla.set_index_done();
                } else {
                    vanilla.set_index_done();
                }
                // Pass the SAME handle the dialog polls — a fresh one here
                // would leave the loader step at zero until the install
                // finished.
                loaders::install_loader_blocking(loader, &loader_version, &game_version, &progress)
            });
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                let background = !this.dialogs.preparing.open;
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
                        if background {
                            this.set_notice(
                                "Preparation finished — you can now play the instance.",
                                false,
                                cx,
                            );
                        }
                        this.open_java_picker_with_version(rel_dir, gv, cx);
                    }
                    Err(e) => {
                        let message = format!("{e}");
                        tracing::error!("{} prepare failed: {message}", loader.label());
                        if background {
                            this.set_notice(format!("Preparation failed: {message}"), true, cx);
                        }
                        this.dialogs.preparing.fail(message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The "Preparing …" dialog downloads an instance's game parts, then for
    /// Java the Java picker finalizes.
    pub(super) fn prepare_new_instance(
        &mut self,
        rel: String,
        cfg: &InstanceConfig,
        cx: &mut Context<Self>,
    ) {
        if cfg.engine == rust_instances::ENGINE {
            self.start_rust_job(super::rust_job::JobKind::Prepare, &rel, cx);
            return;
        }
        // An already-preparing instance re-opens its dialog instead of
        // starting a second download over the same folder.
        if self.dialogs.preparing.running {
            if self.dialogs.preparing.rel_dir.as_deref() == Some(rel.as_str()) {
                // Out of the top bar's pill if that is where it was.
                self.dialogs.preparing.rise(self.now_ms());
                cx.notify();
            } else {
                self.set_notice(
                    "Another instance is still being prepared — check the progress pill.",
                    true,
                    cx,
                );
            }
            return;
        }
        let version = cfg.game_version.clone();
        match LoaderKind::from_label(&cfg.loader) {
            LoaderKind::Vanilla => self.start_vanilla_prepare(rel, version, cx),
            loader => {
                self.start_modded_prepare(rel, loader, cfg.loader_version.clone(), version, cx)
            }
        }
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

    /// "Download in background", the X, Escape: a running flow's dialog
    /// sinks into the top bar's pill and the flow keeps running there. A
    /// flow that has finished or failed has nothing to keep running, and its
    /// dialog leaves at once.
    pub(super) fn close_preparing(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if self.dialogs.preparing.running {
            self.dialogs.preparing.sink(now);
        } else {
            self.dialogs.preparing.leave();
        }
        cx.notify();
    }

    /// Advance the preparing dialog's travel, then its steps. True while
    /// frames are worth asking for: the dialog is on its way, or a flow is
    /// running.
    pub(super) fn tick_preparing(&mut self, now_ms: f64) -> bool {
        let travelling = self.dialogs.preparing.settle(now_ms);
        if !self.dialogs.preparing.running {
            return travelling;
        }
        self.dialogs.preparing.sync_steps();
        true
    }
}

impl PreparingState {
    /// Start the sink into the pill. The spring starts where the dialog is
    /// and leaves at once (`M3Motion::depart`), so the first frame of the
    /// sink already moves.
    pub(super) fn sink(&mut self, now_ms: f64) {
        if !self.open || self.phase != PreparePhase::Open {
            return;
        }
        self.phase = PreparePhase::Sinking;
        self.phase_t = M3Motion::spatial(0.0, now_ms);
        self.phase_t.depart(1.0, now_ms);
    }

    /// Start the rise out of the pill, on the bouncy spring.
    pub(super) fn rise(&mut self, now_ms: f64) {
        if self.open {
            return;
        }
        self.open = true;
        self.phase = PreparePhase::Rising;
        self.phase_t = M3Motion::bouncy(1.0, now_ms);
        self.phase_t.set_target(0.0, now_ms);
    }

    /// A flow that stopped: its dialog leaves on this frame.
    pub(super) fn leave(&mut self) {
        self.open = false;
        self.phase = PreparePhase::Background;
    }

    /// Advance the travel by its spring. True while the dialog is on its
    /// way to or from the pill.
    pub(super) fn settle(&mut self, now_ms: f64) -> bool {
        let _ = self.phase_t.sample(now_ms);
        match self.phase {
            // Landed in the pill.
            PreparePhase::Sinking if self.phase_t.is_settled() => {
                self.phase = PreparePhase::Background;
                self.open = false;
                false
            }
            // Fully risen: the window is the dialog's own bounds.
            PreparePhase::Rising if self.phase_t.is_settled() => {
                self.phase = PreparePhase::Open;
                false
            }
            PreparePhase::Sinking | PreparePhase::Rising => true,
            PreparePhase::Open | PreparePhase::Background => false,
        }
    }

    /// Where the window is between the pill (0) and the dialog (1): the `u`
    /// of `Travel::new(pill, rest)` and the `at` of the dialog layer's
    /// scrim. The spring's own value runs the other way — 0 at the dialog,
    /// 1 at the pill — and this is its complement, the same number both
    /// ways, so the sink is the rise run backwards.
    pub(super) fn travel(&self) -> f32 {
        1.0 - self.phase_t.value
    }
}

// ─── Java picker state ─────────────────────────────────────────────────────

/// The finalize "Do you want to install Java?" dialog state.
pub(super) struct JavaPickerState {
    pub open: bool,
    /// The instance folder the picker finalizes (relative to instances/).
    pub rel_dir: Option<String>,
    pub game_version: String,
    pub wanted_major: Option<u32>,
    pub sources: Option<crate::launcher::java::javamanager::JavaSources>,
    pub installing_provider: Option<String>,
    pub install_fraction: f32,
    /// Provider id selected in the Provider dropdown (mojang/azul/adoptium).
    pub selected_provider: String,
    /// Version key selected in the Version dropdown for that provider.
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
            selected_provider: "mojang".to_string(),
            selected_version: String::new(),
        }
    }
}

pub(super) use crate::launcher::java::javamanager as jm;

/// The cached version key to preselect for the instance's wanted Java major.
fn preferred_source_version(
    sources: &jm::JavaSources,
    provider: &str,
    wanted_major: Option<u32>,
) -> String {
    jm::preferred_offer(sources, provider, wanted_major)
        .map(|(key, _)| key.clone())
        .unwrap_or_default()
}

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
                crate::launcher::java::javamanager::java_major(&game_version).map(|m| m as u32)
            })
            .or(Some(17));
        if let Some(major) = wanted_major {
            if jm::find_installed_with_major(major).is_some() {
                return;
            }
        }

        let sources = jm::load_sources().ok();
        let default_provider = "mojang".to_string();
        let default_version = sources
            .as_ref()
            .map(|s| preferred_source_version(s, &default_provider, wanted_major))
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
            selected_version: default_version.clone(),
        };
        // The Preparing dialog has just closed over it: no button opened the
        // picker, so it has no origin and fades in with the spring.
        self.travel_open(JAVA_PICKER, 20.0, ColorRole::SURFACE, None, cx);
        if jm::sources_stale() {
            let exec = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let refreshed =
                    exec.spawn(async move {
                        crate::launcher::java::javamanager::refresh_sources_blocking()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Ok(sources) = refreshed {
                        let selected_provider = this.dialogs.java_picker.selected_provider.clone();
                        let selected_version = this.dialogs.java_picker.selected_version.clone();
                        let still_valid = sources
                            .java
                            .source
                            .get(&selected_provider)
                            .and_then(|m| m.get(&selected_version))
                            .is_some();
                        this.dialogs.java_picker.sources = Some(sources.clone());
                        // An untouched preselection follows the fresh catalog,
                        // which may now have the wanted major.
                        if !still_valid || selected_version == default_version {
                            let fallback_version = preferred_source_version(
                                &sources,
                                &selected_provider,
                                this.dialogs.java_picker.wanted_major,
                            );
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

    /// Change the selected provider and refresh the version choices to that
    /// provider's catalog (preferring the major required by the instance).
    pub(super) fn select_java_provider(&mut self, provider: String, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        self.dialogs.java_picker.selected_provider = provider.clone();
        let wanted_major = self.dialogs.java_picker.wanted_major;
        let next_version = self
            .dialogs
            .java_picker
            .sources
            .as_ref()
            .map(|s| preferred_source_version(s, &provider, wanted_major))
            .unwrap_or_default();
        self.dialogs.java_picker.selected_version = next_version;
        cx.notify();
    }

    /// Change the selected version without touching the provider choice.
    pub(super) fn select_java_version(&mut self, version: String, cx: &mut Context<Self>) {
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        self.dialogs.java_picker.selected_version = version;
        cx.notify();
    }

    /// Install the provider + version currently chosen in the two dropdowns.
    pub(super) fn install_selected_java(&mut self, cx: &mut Context<Self>) {
        // The picker is fading out: its Install button still shows, but the
        // question was closed.
        if !self.dialogs.java_picker.open {
            return;
        }
        if self.dialogs.java_picker.installing_provider.is_some() {
            return;
        }
        let provider = self.dialogs.java_picker.selected_provider.clone();
        let selected_version = self.dialogs.java_picker.selected_version.clone();
        let Some(sources) = self.dialogs.java_picker.sources.clone() else {
            return;
        };
        let versions = sources.java.source.get(&provider);
        let (version, entry) = if !selected_version.is_empty() {
            let Some(entry) = versions.and_then(|m| m.get(&selected_version)) else {
                return;
            };
            (selected_version, entry.clone())
        } else {
            let Some((key, entry)) = versions.and_then(|m| m.iter().next()) else {
                return;
            };
            (key.clone(), entry.clone())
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
                        this.set_notice(format!("Java {} installed", entry.version), false, cx);
                        // The install has landed — a path that closes the
                        // picker on its own: it leaves at once.
                        this.dialogs.java_picker.open = false;
                        this.travel_drop(JAVA_PICKER);
                    }
                    Err(e) => {
                        tracing::error!("Java install failed: {e}");
                        this.set_notice(format!("Java install failed: {e}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancel, Escape or the scrim: the picker fades out with the spring. It
    /// stays mounted, taking no press, until its travel has settled. (The
    /// install, once it has landed, is a path that closes on its own: the
    /// picker then leaves at once.)
    pub(super) fn close_java_picker(&mut self, cx: &mut Context<Self>) {
        // Already on its way out: a press on the scrim, or on the Cancel
        // button the picker still shows, changes nothing.
        if !self.dialogs.java_picker.open {
            return;
        }
        self.dialogs.java_picker.open = false;
        self.dialogs.java_picker.installing_provider = None;
        self.travel_close(JAVA_PICKER, cx);
    }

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

// ─── The Instances tab — real folder groups ────────────────────────────────

/// One tile: an instance folder relative to `java/instances/`.
#[derive(Clone, Debug)]
pub(super) struct InstanceTile {
    /// `"<group>/<name>"` or `"<name>"`.
    pub rel: String,
    pub group: Option<String>,
    pub cfg: instances::InstanceConfig,
}

/// Scan an engine's instances folder into tiles: every direct child with an
/// `instance.json` is a groupless instance; every sub-folder of a group
/// folder with an `instance.json` is a grouped one. Group folders are
/// recognized by having **no** `instance.json` of their own.
pub(super) fn scan_instance_tiles(base: &Path) -> Vec<InstanceTile> {
    let mut tiles = Vec::new();
    let Ok(entries) = std::fs::read_dir(base) else {
        return tiles;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if path.join("instance.json").is_file() {
            if let Some(cfg) = read_instance_cfg(&path) {
                tiles.push(InstanceTile {
                    rel: name,
                    group: None,
                    cfg,
                });
            }
            continue;
        }
        // A group folder: every child with an instance.json is a tile.
        let Ok(children) = std::fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            let cpath = child.path();
            if !cpath.is_dir() || !cpath.join("instance.json").is_file() {
                continue;
            }
            let cname = child.file_name().to_string_lossy().to_string();
            if let Some(cfg) = read_instance_cfg(&cpath) {
                tiles.push(InstanceTile {
                    rel: format!("{name}/{cname}"),
                    group: Some(name.clone()),
                    cfg,
                });
            }
        }
    }
    tiles.sort_by(|a, b| b.cfg.created_at.cmp(&a.cfg.created_at));
    tiles
}

fn read_instance_cfg(dir: &Path) -> Option<instances::InstanceConfig> {
    let raw = std::fs::read_to_string(dir.join("instance.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

/// The group folders on disk, in display order (persisted order in
/// `instances-layout.json`; new folders append).
fn group_folders(base: &Path, lay: &layout::InstanceLayout) -> Vec<String> {
    let mut on_disk: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(base) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && !p.join("instance.json").is_file() {
                on_disk.push(entry.file_name().to_string_lossy().to_string());
            }
        }
    }
    on_disk.sort();
    // Persisted order first, then any new folders alphabetically.
    let mut ordered: Vec<String> = lay
        .groups
        .iter()
        .map(|g| g.name.clone())
        .filter(|n| on_disk.contains(n))
        .collect();
    for name in &on_disk {
        if !ordered.contains(name) {
            ordered.push(name.clone());
        }
    }
    ordered
}

impl JavaClientView {
    /// The groups of the current engine.
    pub(super) fn group_folders(&self) -> Vec<String> {
        self.instances_base()
            .map(|base| group_folders(&base, &self.instances_layout))
            .unwrap_or_default()
    }

    /// The Instances tab: header, one section per group folder (real
    /// folders under `java/instances/`), and the bottom "No group" section.
    pub(super) fn render_instances_tab(
        &mut self,
        now_ms: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.content_anim_progress(now_ms, 0).1.clamp(0.0, 1.0);
        let groups = self.group_folders();
        let tiles = self.instance_tiles.clone();
        // §4: while a tile drag is armed, the group section under the
        // pointer highlights as a valid drop target (bounds were recorded
        // at paint time, so the highlight lags at most one frame).
        let drag_active = self.tile_drag.as_ref().map(|d| d.active).unwrap_or(false);
        let drag_position = self.tile_drag.as_ref().map(|d| d.position);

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
                                "{} instance(s) in {} group(s) · right-click a tile or a group header for actions",
                                tiles.len(),
                                groups.len()
                            )),
                    ),
            )
            // The button records where it rests: the dialog grows out of it.
            .child(self.travel_trigger(
                CREATE_GROUP,
                material_button("java-instances-create-group", ButtonVariant::Tonal)
                    .icon(button_icon("create_new_folder"))
                    .child("Create group")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_create_group_dialog(cx);
                    })),
            ));

        // ── Sections: one per group, then the groupless tiles ──
        let mut sections: Vec<AnyElement> = Vec::new();
        let mut tile_base = 0usize;
        let mut section_idx = 0usize;
        for group in &groups {
            let members: Vec<InstanceTile> = tiles
                .iter()
                .filter(|t| t.group.as_deref() == Some(group.as_str()))
                .cloned()
                .collect();
            let collapsed = self
                .instances_layout
                .groups
                .iter()
                .find(|g| &g.name == group)
                .map(|g| g.collapsed)
                .unwrap_or(false);
            let group_name = group.clone();
            let group_for_menu = group.clone();
            let hover = drag_active
                && drag_position
                    .and_then(|pos| self.group_section_at(pos))
                    .as_deref()
                    == Some(group.as_str());

            // The folder's reveal on the spatial spring: the layout says
            // where it should end (collapsed or open), the spring travels
            // there from wherever it is. A folder seen for the first time
            // starts at rest in its layout's state.
            let reveal = {
                let target = if collapsed { 0.0 } else { 1.0 };
                let motion = self
                    .group_reveals
                    .entry(group.clone())
                    .or_insert_with(|| M3Motion::spatial(target, now_ms));
                motion.set_target(target, now_ms);
                motion.sample(now_ms)
            };

            // The header: a full-width banner (click toggles collapse,
            // right-click opens the M3 menu anchored *here*).
            let header_row = div()
                .id(SharedString::from(
                    format!("java-instances-group-{group}").leak(),
                ))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(10.0))
                .pl(rem(14.0))
                .pr(rem(10.0))
                .py(rem(10.0))
                .rounded(sx(14.0))
                .bg(color(if hover {
                    ColorRole::SECONDARY_CONTAINER
                } else {
                    ColorRole::SURFACE_CONTAINER
                }))
                .cursor_pointer()
                .on_click(cx.listener({
                    let g = group_name.clone();
                    move |this, _, _, cx| this.toggle_group_collapse(&g, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        // Position the context menu where the click landed,
                        // clamped so the popup can't leave the window.
                        let (x, y) = clamp_menu_anchor(
                            window,
                            ev.position.x.into(),
                            ev.position.y.into(),
                        );
                        this.group_menu_anchor = Some((x, y));
                        this.open_group_menu(&group_for_menu, cx);
                    }),
                )
                // The chevron turns half a round as the folder opens.
                .child(
                    role_icon("expand_more", 18.0, ColorRole::ON_SURFACE_VARIANT)
                        .rotate(reveal.clamp(0.0, 1.0) * std::f32::consts::PI),
                )
                .child(role_icon("folder", 18.0, ColorRole::PRIMARY))
                .child(
                    m3_type(div(), TypeRole::TitleMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(group.clone()),
                )
                .child(div().flex_1())
                .child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("{}", members.len())),
                );

            // Every group section records its bounds at paint time (the
            // canvas runs with the real layout box) so a tile drag can
            // hit-test which group the pointer is over.
            let bounds_slot = Arc::clone(&self.group_section_bounds);
            let bounds_name = group.clone();
            let mut section = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(rem(8.0))
                .relative()
                .child(header_row)
                .child(
                    canvas(
                        move |_, _, _| {},
                        move |bounds, _, _window, _| {
                            if let Ok(mut slot) = bounds_slot.lock() {
                                slot.retain(|(n, _, _)| n != &bounds_name);
                                slot.push((bounds_name.clone(), bounds.origin, bounds.size));
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                );

            // While the folder is open, or on its way there or back, its
            // tiles row is on screen: the row keeps its natural height and
            // a veil over it shows `reveal` of it (the height scales and
            // the tiles fade), so the folder unfolds instead of snapping.
            // Fully closed, the row is not built at all — so opening it
            // again replays every tile's entrance.
            if row_on_screen(reveal, collapsed) {
                // The tiles row — also the drop target for dragging a tile
                // into this group.
                let tiles_row = self.render_instance_tiles(&members, tile_base, cx);
                tile_base += members.len();
                let natural = self
                    .group_row_heights
                    .lock()
                    .ok()
                    .and_then(|heights| heights.get(group).copied());
                let measure_slot = Arc::clone(&self.group_row_heights);
                let measure_name = group.clone();
                let inner = div()
                    .w_full()
                    .min_h(sx(96.0))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(rem(10.0))
                    .px(rem(6.0))
                    .relative()
                    .children(tiles_row)
                    // The row's natural height, read at paint (the canvas
                    // fills the row, which is never squeezed by the veil).
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, _window, _| {
                                if let Ok(mut heights) = measure_slot.lock() {
                                    heights.insert(
                                        measure_name.clone(),
                                        f32::from(bounds.size.height),
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                let shown = reveal.clamp(0.0, 1.0);
                let mut veil = div().w_full().overflow_hidden().opacity(shown);
                if let Some(height) = reveal_height(reveal, natural) {
                    veil = veil.h(px(height));
                }
                section = section.child(veil.child(inner));
            }
            // Section entrance: each section slides in 60ms after the
            // previous one (the tab-level "all animations" pass).
            let sec_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
                60 * section_idx as u64 + 200,
            ))
            .with_easing(folamc_ui_kit::xml::motion::easing(
                folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL,
            ));
            let sec_gate = if section_idx == 0 {
                0.0
            } else {
                (60.0 * section_idx as f32 / (60.0 * section_idx as f32 + 200.0)).clamp(0.0, 0.9)
            };
            sections.push(
                div()
                    .with_animation(
                        SharedString::from(format!("java-instances-section-{group}").leak()),
                        sec_anim,
                        move |el, d| {
                            // Unclamped t: the bouncy easing overshoots past
                            // 1.0 so the section springs past its rest point
                            // (the M3E bounce); only opacity is clamped.
                            let t = if sec_gate > 0.0 {
                                (d - sec_gate) / (1.0 - sec_gate)
                            } else {
                                d
                            };
                            el.opacity(t.clamp(0.0, 1.0)).mt(px(10.0 * (1.0 - t)))
                        },
                    )
                    .child(section)
                    .into_any_element(),
            );
            section_idx += 1;
        }

        // The groupless section (bottom).
        let groupless: Vec<InstanceTile> = tiles
            .iter()
            .filter(|t| t.group.is_none())
            .cloned()
            .collect();
        if !groupless.is_empty() || groups.is_empty() {
            let tiles_row = self.render_instance_tiles(&groupless, tile_base, cx);
            let label = if groups.is_empty() {
                "Instances".to_string()
            } else {
                "No group".to_string()
            };
            // §4: the groupless area is a real drop target — its bounds
            // are recorded at paint time under the sentinel name, and it
            // highlights while the dragged tile hovers it.
            let hover_groupless = drag_active
                && drag_position
                    .and_then(|pos| self.group_section_at(pos))
                    .as_deref()
                    == Some(GROUPLESS_TARGET);
            let bounds_slot = Arc::clone(&self.group_section_bounds);
            sections.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(rem(8.0))
                    .relative()
                    .rounded(sx(14.0))
                    .when(hover_groupless, |s| {
                        s.bg(color(ColorRole::SECONDARY_CONTAINER))
                    })
                    .child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds, _, _window, _| {
                                if let Ok(mut slot) = bounds_slot.lock() {
                                    slot.retain(|(n, _, _)| n != GROUPLESS_TARGET);
                                    slot.push((
                                        GROUPLESS_TARGET.to_string(),
                                        bounds.origin,
                                        bounds.size,
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .pl(rem(6.0))
                            .child(role_icon("folder_off", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_h(sx(96.0))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(rem(10.0))
                            .px(rem(6.0))
                            .children(tiles_row),
                    )
                    .into_any_element(),
            );
        } else {
            // No groupless area is rendered: drop its stale bounds so a
            // release here cannot resolve to a section that is not on
            // screen anymore.
            if let Ok(mut slot) = self.group_section_bounds.lock() {
                slot.retain(|(n, _, _)| n != GROUPLESS_TARGET);
            }
        }

        // The empty state when there is nothing at all.
        if tiles.is_empty() && groups.is_empty() {
            sections.push(
                empty_state(
                    "inventory_2",
                    "No instances yet",
                    "Create one with the + button, or import from another launcher.",
                )
                .into_any_element(),
            );
        }

        div()
            .w_full()
            .h_full()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(rem(14.0))
            .px(rem(28.0))
            .pt(rem(20.0))
            // The Main menu's rotating-shape background animation, on the
            // Instance menu too (painted behind the groups + tiles).
            .child(self.instances_bg.render())
            .child(header)
            .child(
                // The smooth-scroll pane (gliding wheel) replaces the old
                // raw overflow scroll container; same styles, same children.
                smooth_scroll_list("java-instances-scroll")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(rem(14.0))
                    .children(sections),
            )
            .into_any_element()
    }

    /// The tile grid for one section. Every tile is a real MaterialCard
    /// with a press-and-hold drag handle and a right-click menu.
    fn render_instance_tiles(
        &mut self,
        tiles: &[InstanceTile],
        base_index: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        tiles
            .iter()
            .enumerate()
            .map(|(sec_i, tile)| {
                let gi = base_index + sec_i;
                // A tile that just moved across groups pops in on the
                // bouncy spring — the drop dive lands into this.
                let just_landed = self
                    .recently_moved
                    .as_ref()
                    .map(|(r, _)| r == &tile.rel)
                    .unwrap_or(false);
                let cfg = &tile.cfg;
                let bg = cfg
                    .icon_bg
                    .as_deref()
                    .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
                    .unwrap_or(0x6750A4);
                let symbol_name = cfg.icon_symbol.as_deref().unwrap_or("deployed_code");
                let rel = tile.rel.clone();
                let rel_for_press = rel.clone();
                let rel_for_menu = rel.clone();
                let dragging = self.tile_drag.as_ref().map(|d| &d.rel) == Some(&rel);

                let card = MaterialCard::new(
                    SharedString::from(format!("java-tile-{rel}").leak()),
                    CardVariant::Filled,
                )
                .rounded(sx(16.0))
                // The tile grows to fill its row (wrapping under the 196dp
                // minimum when the window is narrow) — the Instances tab
                // spans the full window width instead of stopping at one
                // fixed-width column of tiles.
                .flex_1()
                .min_w(sx(196.0))
                .when(dragging, |c| c.opacity(0.55))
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
                                        .rounded(sx(13.0))
                                        .bg(hex_rgba(bg, 1.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            MaterialIcon::from(symbol(symbol_name))
                                                .size(sx(19.0))
                                                .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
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
                                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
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
                                .child(if cfg.prepared {
                                    "Ready".to_string()
                                } else {
                                    "Not prepared".to_string()
                                }),
                        ),
                );

                let hit = div()
                    .id(SharedString::from(format!("java-tile-hit-{rel}").leak()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.tile_pressed(&rel_for_press, ev.position, cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.tile_released(cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            let (x, y) = clamp_menu_anchor(
                                window,
                                ev.position.x.into(),
                                ev.position.y.into(),
                            );
                            this.tile_menu_anchor = Some((x, y));
                            this.open_tile_menu(&rel_for_menu, cx);
                        }),
                    )
                    .child(card);
                let hit: AnyElement = if just_landed {
                    let land_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(260))
                        .with_easing(folamc_ui_kit::xml::motion::easing(
                            folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL,
                        ));
                    div()
                        .with_animation(
                            SharedString::from(format!("java-tile-landed-{rel}").leak()),
                            land_anim,
                            |el, d| {
                                // Unclamped: the landing bounces past rest.
                                el.opacity(d.clamp(0.0, 1.0)).mt(px(8.0 * (1.0 - d)))
                            },
                        )
                        .child(hit)
                        .into_any_element()
                } else {
                    div().child(hit).into_any_element()
                };
                // Per-tile entrance stagger (runs once per mount — tab
                // switches restart it, re-renders don't).
                let delay_ms = 40 * gi as u64;
                let enter_anim =
                    gpui_kit::Animation::new(std::time::Duration::from_millis(delay_ms + 180))
                        .with_easing(folamc_ui_kit::xml::motion::easing(
                            folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL,
                        ));
                let gate = if delay_ms == 0 {
                    0.0
                } else {
                    (delay_ms as f32 / (delay_ms + 180) as f32).clamp(0.0, 0.9)
                };
                div()
                    .with_animation(
                        SharedString::from(format!("java-tile-enter-{rel}").leak()),
                        enter_anim,
                        move |el, d| {
                            // Unclamped t: overshoot past 1.0 is the bounce.
                            let t = if gate > 0.0 {
                                (d - gate) / (1.0 - gate)
                            } else {
                                d
                            };
                            el.opacity(t.clamp(0.0, 1.0)).mt(px(10.0 * (1.0 - t)))
                        },
                    )
                    .child(hit)
                    .into_any_element()
            })
            .collect()
    }
}

// ─── Tile drag (press-and-hold, Win 8/8.1 style) ───────────────────────────

/// The sentinel section name recorded for the "No group" area — a real
/// group folder can never be named "" on disk, so it cannot collide.
const GROUPLESS_TARGET: &str = "";

/// How tall the veil over a group's tiles row is: the row's natural height
/// times the reveal, held between fully closed and fully open (the spring
/// may overshoot either end). `None` until the first paint has measured
/// the row — the row then lays out at its natural height, which is what
/// gets measured.
pub(super) fn reveal_height(reveal: f32, natural: Option<f32>) -> Option<f32> {
    natural.map(|height| height * reveal.clamp(0.0, 1.0))
}

/// Whether a group's tiles row is built at all: while the folder is open
/// or travelling (either way); a folder that has fully closed shows no
/// row, so opening it again replays the tiles' entrances.
pub(super) fn row_on_screen(reveal: f32, collapsed: bool) -> bool {
    reveal > 0.001 || !collapsed
}

/// An in-flight tile drag: the card jumps to the pointer (Finder-style
/// pickup) on the ghost springs; releasing over a group header / section
/// dives the ghost into that section and moves the instance folder.
#[derive(Clone, Debug)]
pub(super) struct TileDrag {
    pub rel: String,
    pub position: Point<Pixels>,
    /// Where the press began — >6px of travel from here starts the drag
    /// immediately (quick grabs sometimes never picked up before).
    pub press: Point<Pixels>,
    /// Grows while held; the drag also starts after ~250 ms of hold.
    pub held_ms: f64,
    pub active: bool,
}

/// The landing animation: after a release the ghost card jumps off the
/// mouse and dives into the destination section (or fades in place when
/// the drop landed outside every target).
#[derive(Clone, Debug)]
pub(super) struct TileDropAnim {
    pub rel: String,
    pub from: Point<Pixels>,
    pub to: Point<Pixels>,
    pub started_ms: f64,
    pub duration_ms: f64,
}

impl JavaClientView {
    /// Left button down on a tile: start the hold timer (the drag begins
    /// after the hold threshold, or immediately on significant movement).
    /// The ghost springs park at the press point so the pickup glides to
    /// the cursor instead of teleporting.
    pub(super) fn tile_pressed(
        &mut self,
        rel: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let now = self.now_ms();
        self.tile_drag = Some(TileDrag {
            rel: rel.to_string(),
            position,
            press: position,
            held_ms: 0.0,
            active: false,
        });
        self.ghost_x = M3Motion::spatial(f32::from(position.x), now);
        self.ghost_y = M3Motion::spatial(f32::from(position.y), now);
        cx.notify();
    }

    /// Mouse move while a tile is pressed: after the hold threshold the
    /// drag becomes active and the ghost card chases the pointer on the
    /// spatial springs (a little expressive lag — "it's on the mouse").
    pub(super) fn tile_drag_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(drag) = &mut self.tile_drag {
            drag.position = position;
            if !drag.active {
                // Start on hold OR >6px of travel from the press point, so
                // a decisive grab always picks the card up immediately.
                let dx = f32::from(position.x - drag.press.x);
                let dy = f32::from(position.y - drag.press.y);
                if dx * dx + dy * dy > 36.0 || drag.held_ms > 250.0 {
                    drag.active = true;
                }
            }
            if drag.active {
                // The ghost sticks to the mouse: the old spring chase
                // (stiffness 380) lagged frames behind on fast moves
                // ("turtle/snake"), so pin the value directly.
                self.ghost_x.value = f32::from(position.x);
                self.ghost_y.value = f32::from(position.y);
                self.ghost_x.to = f32::from(position.x);
                self.ghost_y.to = f32::from(position.y);
                self.ghost_x.unsettled = false;
                self.ghost_y.unsettled = false;
            }
        } else {
            self.ghost_x.set_target(f32::from(position.x), now);
            self.ghost_y.set_target(f32::from(position.y), now);
        }
        let ghost_live = self.tile_drag.as_ref().map(|d| d.active).unwrap_or(false)
            || self.tile_drop_anim.is_some();
        if ghost_live {
            cx.notify();
        }
    }

    /// Advance the hold timer (called from the tick loop).
    pub(super) fn tick_tile_drag(&mut self, _now_ms: f64) -> bool {
        let Some(drag) = &mut self.tile_drag else {
            return false;
        };
        if !drag.active {
            drag.held_ms += 16.0;
            drag.held_ms >= 250.0
        } else {
            true
        }
    }

    /// Left button up: if the drag was active, drop the tile into the
    /// group section under the pointer — into "No group" over its section,
    /// or nowhere at all when released outside every drop target (§4:
    /// the card stays where it was). A plain click (the drag never armed)
    /// opens the instance's details view (§6).
    pub(super) fn tile_released(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.tile_drag.take() else {
            return;
        };
        let now = self.now_ms();
        if !drag.active {
            // A plain click (no hold threshold, no movement) opens the
            // instance's details view instead of doing nothing.
            self.open_instance_details(&drag.rel, cx);
            return;
        }
        let target = self.group_section_at(drag.position);
        match &target {
            // The No-group section: the tile moves out of any group.
            Some(g) if g == GROUPLESS_TARGET => {
                self.move_instance_to_group(&drag.rel, None, cx);
            }
            Some(g) => self.move_instance_to_group(&drag.rel, Some(g.clone()), cx),
            // Released outside every drop target: cancel — the card is
            // restored to its original location (§4) and the ghost fades
            // out right where the release happened.
            None => {
                self.set_notice("Dropped outside a group — left where it was", false, cx);
                self.tile_drop_anim = Some(TileDropAnim {
                    rel: drag.rel.clone(),
                    from: drag.position,
                    to: drag.position,
                    started_ms: now,
                    duration_ms: 160.0,
                });
                cx.notify();
                return;
            }
        }
        // Success: the ghost jumps OFF the mouse and dives into the
        // destination section; the landed tile pops in underneath.
        let to = self
            .section_center(target.as_deref())
            .unwrap_or(drag.position);
        self.tile_drop_anim = Some(TileDropAnim {
            rel: drag.rel.clone(),
            from: drag.position,
            to,
            started_ms: now,
            duration_ms: 260.0,
        });
        self.recently_moved = Some((drag.rel.clone(), now));
        cx.notify();
    }

    /// Center of the group section with `name` (the drop target the ghost
    /// dives into). `GROUPLESS_TARGET` ("") resolves like any section.
    fn section_center(&self, name: Option<&str>) -> Option<Point<Pixels>> {
        let name = name?;
        let bounds = self.group_section_bounds.lock().ok()?;
        for (n, origin, size) in bounds.iter() {
            if n == name {
                return Some(point(
                    px(f32::from(origin.x) + f32::from(size.width) / 2.0),
                    px(f32::from(origin.y) + f32::from(size.height) / 2.0),
                ));
            }
        }
        None
    }

    /// Which group section (by name) contains `position`, if any. The
    /// group headers + tile rows record their bounds during render.
    fn group_section_at(&self, position: Point<Pixels>) -> Option<String> {
        let mut best: Option<String> = None;
        let Ok(bounds) = self.group_section_bounds.lock() else {
            return None;
        };
        for (name, origin, size) in bounds.iter() {
            let x0 = f32::from(origin.x);
            let y0 = f32::from(origin.y);
            let x1 = x0 + f32::from(size.width);
            let y1 = y0 + f32::from(size.height);
            let (px_, py_) = (f32::from(position.x), f32::from(position.y));
            if px_ >= x0 && px_ <= x1 && py_ >= y0 && py_ <= y1 {
                best = Some(name.clone());
            }
        }
        best
    }

    /// First free "{name} 2"-style name in the destination directory, so
    /// the Rename action always has somewhere to land.
    fn suggest_instance_name(dest: &std::path::Path, name: &str) -> String {
        for n in 2..100 {
            let candidate = format!("{name} {n}");
            if !dest.join(&candidate).exists() {
                return candidate;
            }
        }
        format!("{name} {}", std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() % 1000)
            .unwrap_or(0))
    }

    /// The "Instance exists" dialog's Rename action: move the instance
    /// into the destination under a suffixed name ("{name} 2", "{name} 3", …).
    pub(super) fn rename_dup_move(&mut self, cx: &mut Context<Self>) {
        // On its way out the dialog still shows its Rename button, but the
        // question was closed: the folder must not move now.
        if self.dup_move_closing {
            return;
        }
        let Some(dup) = self.dup_move.take() else {
            return;
        };
        if self.is_busy_rust(&dup.rel, cx) {
            self.leave_dup_move();
            return;
        }
        let Ok(base) = self.instances_base() else {
            self.leave_dup_move();
            return;
        };
        let name = dup.rel.rsplit('/').next().unwrap_or(&dup.rel).to_string();
        let from = base.join(&dup.rel);
        let dest_dir = match &dup.group {
            Some(g) => base.join(g),
            None => base.clone(),
        };
        // Custom rename (video 1): the typed name wins; the suggested
        // suffix is only the fallback for an empty field. Path separators
        // in a folder name would escape the destination group.
        let typed = self
            .dup_move_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let typed = typed.replace(&['/', '\\'][..], " ");
        let new_name = if typed.is_empty() {
            Self::suggest_instance_name(&dest_dir, &name)
        } else {
            typed
        };
        if !self.can_name_folder(&new_name) {
            self.set_notice(format!("{new_name} can't be an instance folder"), true, cx);
            self.dup_move = Some(dup);
            return;
        }
        let to = dest_dir.join(&new_name);
        if !from.is_dir() {
            self.leave_dup_move();
            return;
        }
        if to.exists() {
            self.set_notice(
                format!("\u{201c}{new_name}\u{201d} already exists in {}", dup.group_label()),
                true,
                cx,
            );
            // Keep the dialog open so the name can be corrected.
            self.dup_move = Some(dup);
            cx.notify();
            return;
        }
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::rename(&from, &to) {
            Ok(()) => {
                self.leave_dup_move();
                self.refresh_instances();
                self.set_notice(
                    format!("Moved {name} into {} as {new_name}", dup.group_label()),
                    false,
                    cx,
                );
            }
            Err(e) => {
                tracing::error!("moving {} as {new_name}: {e}", dup.rel);
                self.set_notice(format!("Could not move {name}: {e}"), true, cx);
                self.leave_dup_move();
            }
        }
        cx.notify();
    }

    /// A path that closes the "Instance exists" question on its own — the
    /// move was made, or could not be: the question leaves at once, with
    /// no way back, and the name field goes with it.
    fn leave_dup_move(&mut self) {
        self.dup_move = None;
        self.dup_move_input = None;
        self.dup_move_closing = false;
        self.travel_drop(DUP_MOVE);
    }

    /// The "Instance exists" dialog's Cancel (also the scrim): the question
    /// fades out with the spring. It stays mounted, taking no press, until
    /// its travel has settled — `render_instance_overlays` clears it then.
    pub(super) fn dismiss_dup_move(&mut self, cx: &mut Context<Self>) {
        // Not asked, or already on its way out: nothing to send away.
        if self.dup_move.is_none() || self.dup_move_closing {
            return;
        }
        self.dup_move_closing = true;
        self.travel_close(DUP_MOVE, cx);
    }

    /// The "Instance exists" popup: an instance with the same name is
    /// already in the destination group. Cancel keeps everything as it
    /// was; Rename moves the copy in under the typed (or suggested) name.
    /// It rides FolaMC's own dialog layer: centered on the window, with
    /// the scrim fade + surface rise that kit modals never played, and an
    /// editable name field instead of a fixed "Rename to X" button.
    pub(super) fn render_dup_move_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let Some(dup) = self.dup_move.as_ref() else {
            return div().into_any_element();
        };
        let name = dup.rel.rsplit('/').next().unwrap_or(&dup.rel).to_string();
        let Ok(base) = self.instances_base() else {
            return div().into_any_element();
        };
        let dest_dir = match &dup.group {
            Some(g) => base.join(g),
            None => base.clone(),
        };
        let suggested = Self::suggest_instance_name(&dest_dir, &name);
        // Fresh input per open, pre-filled with the suggested name so the
        // old flow is still one click — but the field is editable.
        if self.dup_move_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |state, cx| {
                state.set_value(&suggested, window, cx);
            });
            self.dup_move_input = Some(input);
        }
        let input = self.dup_move_input.clone().unwrap();
        let group_label = dup.group_label();
        let surface = MaterialDialog::new("java-instance-exists")
            .size(DialogSize::Medium)
            .width(460.0)
            .headline("Instance exists")
            .close_button("Cancel")
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(10.0))
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!(
                                "An instance named \u{201c}{name}\u{201d} is already in {group_label}. Rename the moved copy to keep both?"
                            )),
                    )
                    .child(
                        TextField::new("java-dup-rename-input", &input)
                            .label("New name")
                            .w_full()
                            .variant(TextFieldVariant::Outlined)
                            .shape(TextFieldShape::Rounded),
                    ),
            ))
            .action(
                material_button("java-dup-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dismiss_dup_move(cx);
                    })),
            )
            .action(
                material_button("java-dup-rename", ButtonVariant::Filled)
                    .icon(button_icon("drive_file_rename_outline"))
                    .child("Rename")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rename_dup_move(cx);
                    })),
            )
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.dismiss_dup_move(cx));
                }
            });
        // Out of the drop that found the clash, from no button: the dialog
        // fades in, and fades out again once it is sent away.
        self.travel_layer(
            DUP_MOVE,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| this.dismiss_dup_move(cx),
            cx,
        )
    }

    /// Move an instance folder into `group` (None = the instances root).
    pub(super) fn move_instance_to_group(
        &mut self,
        rel: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy_rust(rel, cx) {
            return;
        }
        let Ok(base) = self.instances_base() else {
            return;
        };
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let from = base.join(rel);
        let to = match &group {
            Some(g) => base.join(g).join(&name),
            None => base.join(&name),
        };
        if from == to || !from.is_dir() {
            return;
        }
        if to.exists() {
            // Same name in the same group: ask instead of dead-ending with
            // a toast. Cancel keeps everything as it was; Rename moves the
            // copy in under a suffixed name.
            self.dup_move = Some(DupMove {
                rel: rel.to_string(),
                group: group.clone(),
            });
            self.dup_move_closing = false;
            // Out of the drop that found the clash: no button opened it, so
            // the dialog has no origin and fades in with the spring.
            self.travel_open(DUP_MOVE, 20.0, ColorRole::SURFACE, None, cx);
            return;
        }
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::rename(&from, &to) {
            Ok(()) => {
                // Keep the empty group folder (an empty group is legal);
                // remove the source group folder only when the user asked.
                self.refresh_instances();
                self.set_notice(
                    match &group {
                        Some(g) => format!("Moved {name} into {g}"),
                        None => format!("Moved {name} to No group"),
                    },
                    false,
                    cx,
                );
            }
            Err(e) => {
                tracing::error!("moving {rel}: {e}");
                self.set_notice(format!("Could not move {name}: {e}"), true, cx);
            }
        }
    }

    /// Create a group folder on disk + the persisted order entry.
    pub(super) fn submit_create_group(&mut self, cx: &mut Context<Self>) {
        let name = self
            .create_group_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            return;
        }
        if !self.can_name_folder(&name) {
            self.set_notice(format!("{name} can't be a group name"), true, cx);
            return;
        }
        let Ok(base) = self.instances_base() else {
            return;
        };
        let dir = base.join(&name);
        if dir.exists() {
            self.set_notice(format!("Group {name} already exists"), true, cx);
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.set_notice(format!("Could not create group {name}: {e}"), true, cx);
            return;
        }
        let mut lay = self.instances_layout.clone();
        layout::add_group_named(&mut lay, &name);
        self.save_layout(&lay);
        self.instances_layout = lay;
        self.refresh_instances();
        // The group is made: the dialog leaves at once.
        self.create_group_open = false;
        self.travel_drop(CREATE_GROUP);
        self.set_notice(
            format!("Group {name} created — hold a tile and drag it in"),
            false,
            cx,
        );
        cx.notify();
    }

    /// Delete a group folder (its instances move to the root = No group).
    pub(super) fn delete_instance_group(&mut self, group: &str, cx: &mut Context<Self>) {
        if self.is_busy_rust(group, cx) {
            return;
        }
        let Ok(base) = self.instances_base() else {
            return;
        };
        let dir = base.join(group);
        // Move every child instance folder up to the root first.
        if let Ok(children) = std::fs::read_dir(&dir) {
            for child in children.flatten() {
                let name = child.file_name().to_string_lossy().to_string();
                let target = base.join(&name);
                if !target.exists() {
                    let _ = std::fs::rename(child.path(), target);
                }
            }
        }
        match std::fs::remove_dir(&dir) {
            Ok(()) => {
                let mut lay = self.instances_layout.clone();
                layout::delete_group_by_name(&mut lay, group);
                self.save_layout(&lay);
                self.instances_layout = lay;
                self.refresh_instances();
                self.set_notice(
                    format!("Group {group} deleted — its tiles moved to No group"),
                    false,
                    cx,
                );
            }
            Err(e) => {
                self.set_notice(format!("Could not delete group {group}: {e}"), true, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_group_collapse(&mut self, group: &str, cx: &mut Context<Self>) {
        let mut lay = self.instances_layout.clone();
        layout::toggle_group_by_name(&mut lay, group);
        self.save_layout(&lay);
        self.instances_layout = lay;
        cx.notify();
    }

    /// Delete one instance (its folder under instances/).
    pub(super) fn delete_instance_tile(&mut self, rel: &str, cx: &mut Context<Self>) {
        if self.is_busy_rust(rel, cx) {
            return;
        }
        let Ok(base) = self.instances_base() else {
            return;
        };
        let dir = base.join(rel);
        if !dir.is_dir() {
            return;
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {
                self.refresh_instances();
                self.set_notice(
                    format!("Deleted {}", rel.rsplit('/').next().unwrap_or(rel)),
                    false,
                    cx,
                );
            }
            Err(e) => {
                self.set_notice(format!("Could not delete {rel}: {e}"), true, cx);
            }
        }
        cx.notify();
    }
}

/// The M3E menu entrance: fade + a 6px drop toward the anchor on the
/// fast-effects token — context menus and dropdowns never pop in dead.
/// Clamp a context-menu anchor so the popup stays inside the window even
/// when the user right-clicks near an edge (MenuPopup used to re-fit it;
/// our own surface needs this up front).
fn clamp_menu_anchor(window: &Window, x: f32, y: f32) -> (f32, f32) {
    let vp = window.viewport_size();
    (
        x.min(f32::from(vp.width) - 248.0).max(0.0),
        y.min(f32::from(vp.height) - 208.0).max(0.0),
    )
}

/// The context-menu entrance: 320 ms on the bouncy spatial token with the
/// overshoot UNCLAMPED, so the menu drops past its rest point and springs
/// back — the reference video's anchored grow, with real bounce. (The
/// external MenuPopup clips its height to a clamped reveal, which can
/// never overshoot, and fades on the fast token — hence one-frame pops.)
pub(super) fn context_menu_enter(id: impl Into<ElementId>, child: impl IntoElement) -> AnyElement {
    let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(320)).with_easing(
        folamc_ui_kit::xml::motion::easing(
            folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL,
        ),
    );
    div()
        .with_animation(id, anim, |el, d| {
            el.opacity(d.clamp(0.0, 1.0)).mt(px(-8.0 * (1.0 - d)))
        })
        .child(child)
        .into_any_element()
}

/// A context menu's two layers in one wrapper, in a fixed order:
/// 1. the full-window catcher (click anywhere to close), then
/// 2. the menu surface at the click point.
/// They are SIBLINGS on purpose. When the surface was the catcher's
/// child, a press on a menu item bubbled to the catcher, which closed
/// the menu before the release could land on the item — the click fell
/// through to the tile underneath (video 2: "Edit Group List" opened an
/// instance instead). The surface also stops propagation so nothing
/// below the layer reacts to presses inside the menu.
impl JavaClientView {
    /// A context menu's two layers in one wrapper, in a fixed order:
    /// 1. the full-window catcher (click anywhere to close), then
    /// 2. the menu surface at the click point.
    /// They are SIBLINGS on purpose. When the surface was the catcher's
    /// child, a press on a menu item bubbled to the catcher, which closed
    /// the menu before the release could land on the item — the click fell
    /// through to the tile underneath (video 2: "Edit Group List" opened
    /// an instance instead). The surface stops propagation so no handler
    /// below the layer reacts to presses inside the menu.
    pub(super) fn context_menu_layer(
        &self,
        enter_id: &'static str,
        x: f32,
        y: f32,
        menu: impl IntoElement,
        close: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .child(
                div()
                    .absolute()
                    .size_full()
                    .top_0()
                    .left_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| close(this, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| close(this, cx)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(context_menu_enter(
                        enter_id,
                        div()
                            .rounded(sx(16.0))
                            .bg(color(ColorRole::SURFACE_CONTAINER))
                            .shadow_xl()
                            .child(menu),
                    )),
            )
            .into_any_element()
    }

    /// A dialog's full-window layer, drawn by FolaMC instead of the kit's
    /// Dialog host: an occluding scrim (click anywhere to dismiss) with
    /// the centered dialog surface on top. Every dialog now travels or
    /// fades (see the registry in `dialogs.rs`), so this is the layer a
    /// popup with no travel of its own still mounts through; the two
    /// middlemen nobody calls any more (`dialog_layer`,
    /// `dialog_layer_with`) left with them.
    ///
    /// Why not `MaterialDialog::modal`: a kit modal overlay mounted
    /// already-open adopts its motion channel's first target instantly
    /// (gpui-base transitions adopt the first value), so its SlideUp never
    /// played — every dialog popped in dead (video 1). This layer's
    /// GPUI element animations replay on every mount: the scrim fades on
    /// the fast-effects token while the surface rises on the bouncy
    /// spatial token, with the real overshoot. Occluding also means the
    /// page underneath can never be clicked through (video 2's
    /// fall-through). The surface stops propagation, so a press inside the
    /// dialog never reaches the scrim (the context-menu layer's fix).
    /// `shade` is how much of the scrim's darkening shows, 0 to 1, for as
    /// long as the layer is mounted. A layer stacked on another of
    /// FolaMC's dialog layers takes 0: the layer beneath carries the one
    /// scrim (the Create instance dialog under Choose a destination), and
    /// this one only takes the click. A popup that travels takes
    /// [`Self::dialog_layer_travel`] instead, so its scrim moves with its
    /// window.
    pub(super) fn dialog_layer_over(
        &self,
        enter_id: &'static str,
        surface: impl IntoElement,
        close: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        enter: bool,
        shade: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.dialog_layer_beside(enter_id, surface, close, enter, Scrim::Shade(shade), None, cx)
    }

    /// [`Self::dialog_layer_over`] for a popup whose window travels: the
    /// scrim is the travel's. It is `shade` under the popup at rest, lifts
    /// as the window shrinks back into its control and deepens again as the
    /// window grows out of it, so the page is never left dimmed behind a
    /// popup that is already gone, nor dimmed before one has arrived.
    /// `at` is the spring's raw value: 0 at the control, 1 at the popup.
    pub(super) fn dialog_layer_travel(
        &self,
        enter_id: &'static str,
        surface: impl IntoElement,
        close: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        enter: bool,
        shade: f32,
        at: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.dialog_layer_beside(enter_id, surface, close, enter, Scrim::Travel { shade, at }, None, cx)
    }

    /// A layer with its scrim given whole: what a [`DialogTravel`] hands
    /// back for its dialog.
    pub(super) fn dialog_layer_scrim(
        &self,
        enter_id: &'static str,
        surface: impl IntoElement,
        close: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        enter: bool,
        scrim: Scrim,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.dialog_layer_beside(enter_id, surface, close, enter, scrim, None, cx)
    }

    /// [`Self::dialog_layer_over`] for a layer over another of FolaMC's
    /// dialog layers *which stays in use* — the Build Status panel over the
    /// Status Menu, two windows the player can both press. `kept` is the
    /// other dialog's window this frame: a press inside it is left to the
    /// dialog beneath (this layer neither takes it nor closes on it), and
    /// this layer's root does not block what lies under it, so the dialog
    /// beneath keeps its presses and its hover. Without `kept` the layer is
    /// exactly [`Self::dialog_layer_over`]: it takes every press in the
    /// window, and nothing under it is reached.
    pub(super) fn dialog_layer_beside(
        &self,
        enter_id: &'static str,
        surface: impl IntoElement,
        close: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        enter: bool,
        scrim: Scrim,
        kept: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Scrim fade: the fast-effects token, like the kit's overlay fade.
        let fade_token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_EFFECTS;
        let fade = gpui_kit::Animation::new(std::time::Duration::from_millis(
            fade_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(fade_token));
        // Surface rise: bouncy spatial, overshoot unclamped.
        let rise = gpui_kit::Animation::new(std::time::Duration::from_millis(300)).with_easing(
            folamc_ui_kit::xml::motion::easing(folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL),
        );
        // How much of the scrim shows this frame, and whether the layer's
        // own mount fade carries it. A travelling scrim is placed by the
        // travel, frame by frame: a mount fade on top of it would darken
        // the page a second time, over the travel's own deepening.
        let (scrim_shade, travel_at) = match scrim {
            Scrim::Shade(shade) => (shade.clamp(0.0, 1.0), None),
            Scrim::Travel { shade, at } => (shade.clamp(0.0, 1.0), Some(at)),
        };
        // The press is the scrim's alone: a layer stacked on another of
        // these layers cancels itself, never the dialog under it (the kit's
        // scrim stops the press the same way). Except a press on a dialog
        // the layer keeps: that one is the dialog's own, and is left to it.
        let scrim = div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .bg(color(ColorRole::SCRIM).opacity(0.32 * scrim_shade))
            // The travelling scrim lifts and deepens with its window.
            .when_some(travel_at, |scrim, at| scrim.opacity(travel_shade(at)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if kept.is_some_and(|kept| kept.contains(&ev.position)) {
                    return;
                }
                cx.stop_propagation();
                close(this, cx);
            }));
        // While a travel runs (`enter` is false) the surface wrapper spans
        // the window: an absolute child places itself against its parent,
        // and a wrapper whose only child was the absolute reveal laid out as
        // a 0×0 box in the centre of the window — so the pill's dialog landed
        // at the window's centre plus its offset, and jumped to its place
        // when the plain layer took over. A wrapper that spans the window
        // must not swallow the scrim's clicks, so it stops nothing itself:
        // the surface stops the press where it is (`reveal_between` does,
        // and so must any other surface given here). A plain surface is
        // centred in it exactly as the entering layer centres it — by the
        // surface's own size, which is why a surface at rest must be a box
        // its content sizes (`tracked_surface`), never an absolute one: an
        // absolute child gives the entering wrapper no size, and the wrapper
        // centres a 0×0 point with the surface hung off it to the right and
        // down.
        let spans_window = !enter;
        // The layer's mount fade plays for a scrim of one shade only. The
        // animation element stays in the tree either way — the same id at
        // the same place — so a layer that starts travelling and is later
        // handed to the plain entrance does not replay it.
        let mount_fade = travel_at.is_none();
        div()
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .flex()
            .items_center()
            .justify_center()
            // An occluding root ends every hit test under it, the kept
            // dialog's own window included, so a layer that keeps that
            // dialog usable goes without one. What lies under the dialog
            // beneath is still blocked: by that dialog's own layer.
            .when(kept.is_none(), |el| el.occlude())
            .with_animation(
                SharedString::from(format!("{enter_id}-fade").leak()),
                fade,
                move |el, d| {
                    if mount_fade {
                        el.opacity(d.clamp(0.0, 1.0))
                    } else {
                        el
                    }
                },
            )
            .child(scrim)
            .child(
                div()
                    .when(spans_window, |el| el.absolute().inset_0())
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!spans_window, stops_presses)
                    .with_animation(enter_id, rise, move |el, d| {
                        if enter {
                            el.opacity(d.clamp(0.0, 1.0)).mt(px(28.0 * (1.0 - d)))
                        } else {
                            el
                        }
                    })
                    .child(surface),
            )
            .into_any_element()
    }
}

/// A dialog surface's press handling: a press inside the dialog never
/// reaches the scrim behind it (the context-menu layer's fix). Only the
/// box that is exactly the surface's size may carry it — a box that spans
/// the window would close the dialog on every click.
pub(crate) fn stops_presses(el: Div) -> Div {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
}

/// One morph primitive for every popup travel — the container transform.
/// The window that shows a popup where the travel has got to between two
/// rectangles: the control the popup comes out of (`from`) and the popup's
/// own bounds (`to`). `u` is the travel: 0 at `from`, 1 at `to`. Give it
/// raw — the bouncy spring goes past 1 (or below 0), and the window grows
/// past `to` and settles back: that is the bounce.
///
/// What makes it read as the control *becoming* the popup, never as a box
/// laid over the page (the overlay the owner saw on every travel):
///
/// - The window's **colour travels too**: the origin's at `u = 0`, the
///   popup's surface at `u = 1`. At either end the window *is* that
///   rectangle, in its place, its corner and its colour, so the hand-over
///   to the real control (or the real popup) has no seam.
/// - The popup's content is **carried by the window**. It is laid out once,
///   at its final size, and anchored to the side of the window that faces
///   the origin (top, bottom, left, right — or centred where the origin
///   sits on the popup's axis), so it is in place the moment the window
///   arrives. It shows only as the window lands (the last 4% of the way)
///   and is gone again before the window moves back: until then the window
///   is smaller than the popup and of another shape, and would show the
///   popup cut off beside a strip of window.
/// - Optionally the **origin's own content** (`back`) is drawn at the
///   origin's place inside the window, shown while the window returns to
///   the origin: the Icon editor shrinking into the icon shows the icon
///   again before the window has arrived, and the destination picker
///   shrinking into Create instance shows Create instance's fields on the
///   way. It is a picture of the origin, and takes no press.
/// - The **window carries the popup's shadow** — the shadow the popup
///   rests in (`Travel::elevation`, the kit dialog's level 3 unless the
///   popup says otherwise), painted under the window and coming in with
///   the popup's content ([`window_shadow`]). An element's own shadow is
///   painted before its own clip, so the window's `overflow_hidden` does
///   not cut it. A popup that rests flat, or brings its own shadow (the
///   menu layer's), gives `elevation::level0()`.
/// - The carried popup is **clipped to its own rectangle** (`dialog-carried`,
///   the popup's size and corner). The kit dialog paints its own level-3
///   shadow, and at the bounce the window is larger than the dialog:
///   unclipped, that shadow painted in the window's margin and the morph
///   read as two pages. Inside the clip the dialog's own surface covers it.
///
/// The sheet over the carried content while it is not fully shown: the
/// window's last child, so it is painted over the content and heard
/// first.
fn press_guard() -> Div {
    div()
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// The caller must mount the result in a box that spans the window — the
/// window places itself against its parent — and must not wrap it in any
/// other box: [`JavaClientView::dialog_layer_with`] with `enter = false`
/// is that box. The window stops presses on itself.
pub(crate) fn container_transform(travel: Travel) -> AnyElement {
    let Travel {
        from,
        to,
        radius_from,
        radius_to,
        ink_from,
        ink_to,
        elevation,
        u,
        content,
        back,
    } = travel;
    let rect = window_at(from, to, radius_from, radius_to, u);
    let (x, y, w, h, radius) = (rect.x, rect.y, rect.w, rect.h, rect.radius);
    let (anchor_x, anchor_y) = anchor(from, to);
    // The carried content: at its final size, placed on the window's
    // anchored side. Before `to` the window is smaller than the content,
    // so the offset is negative on the far side and the window clips that
    // side; past `to` (the bounce) it is positive and the window shows a
    // margin of its own colour on the anchored side.
    let (content_left, content_top) = (
        (w - f32::from(to.size.width)) * anchor_x,
        (h - f32::from(to.size.height)) * anchor_y,
    );
    let t = u.clamp(0.0, 1.0);
    stops_presses(div())
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .rounded(px(radius))
        .overflow_hidden()
        .debug_selector(|| "dialog-reveal".into())
        .bg(mix(ink_from, ink_to, t))
        .when(!elevation.is_empty(), |window| {
            window.shadow(window_shadow(&elevation, u))
        })
        .when_some(back, |window, back| {
            let Back { bounds, content } = back;
            window.child(
                div()
                    .absolute()
                    .left(px(f32::from(bounds.origin.x) - x))
                    .top(px(f32::from(bounds.origin.y) - y))
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .opacity(back_opacity(u))
                    .child(content)
                    // The origin's content is a picture of what the window
                    // has left, not the control itself: the window's press
                    // handling runs only after a child has had the event, so
                    // a cover over the picture takes the press first and the
                    // picture's buttons never do. The popup's content is
                    // painted after it and keeps its own presses.
                    .child(div().absolute().inset_0().occlude()),
            )
        })
        .child(
            div()
                .absolute()
                .left(px(content_left))
                .top(px(content_top))
                .w(to.size.width)
                .h(to.size.height)
                // A flex container, so the popup inside is a flex item and
                // keeps its own size. As a block child it stretched to this
                // box's width — the window's target — so the canvas that
                // records the popup's size recorded the target instead
                // (`tracked_surface`): the first time a popup opened, with
                // nothing recorded yet, the window kept the width its
                // caller named for the whole travel, 60 dp beside a Create
                // server dialog that is 560 wide. On the cross axis the
                // item is not stretched either: the first frame's target
                // height is a placeholder.
                .flex()
                .flex_row()
                .items_start()
                // The popup's own rectangle, and nothing outside it: the
                // kit dialog's own shadow ends here, inside the window.
                .rounded(px(radius_to))
                .overflow_hidden()
                .debug_selector(|| "dialog-carried".into())
                .opacity(content_opacity(u))
                .child(content),
        )
        // The carried popup takes no press until it is fully shown: gpui
        // hit-tests an invisible element like a visible one, so a dialog's
        // buttons would answer a click meant for the page while the window
        // is still travelling. A sheet over the content keeps it, as the
        // menu's does (`suck_menu::press_guard`).
        .when(content_opacity(u) < 1.0, |window| window.child(press_guard()))
        .into_any_element()
}

/// What the kit dialog's surface is made of: the colour of its container
/// (`MaterialDialog` paints surface-container-high) and the shadow it rests
/// in (the kit's level 3). The client never sets a dialog's container, so
/// every dialog it mounts is this. [`Travel::new`] makes the window this at
/// the popup: the bounce grows the window past the popup, and the margin
/// that shows is the window's own colour — invisible only where that is
/// exactly the popup's. A travel that carries anything else gives its own
/// colour (`.ink`) and the shadow it rests in (`.elevation`).
pub(crate) fn dialog_surface() -> (Rgba, Vec<BoxShadow>) {
    (color(ColorRole::SURFACE_CONTAINER_HIGH), elevation::level3())
}

/// A popup travel: where the window starts and ends, what it is made of,
/// and what it shows. Built with [`Travel::new`] and its builders.
pub(crate) struct Travel {
    pub from: Bounds<Pixels>,
    pub to: Bounds<Pixels>,
    pub radius_from: f32,
    pub radius_to: f32,
    /// The origin's container colour: what the window is at `u = 0`.
    pub ink_from: Rgba,
    /// The popup's surface colour: what the window is at `u = 1`.
    pub ink_to: Rgba,
    /// The shadow the popup rests in — the window's to paint, since at
    /// rest the window is the popup. The kit dialog's level 3 unless the
    /// popup is another surface (`.elevation`).
    pub elevation: Vec<BoxShadow>,
    /// The spring's raw value: 0 at `from`, 1 at `to`, past either at the
    /// bounce.
    pub u: f32,
    /// The popup, laid out once at its final size; the window carries it.
    pub content: AnyElement,
    /// The origin's own content at the origin's place, shown as the window
    /// returns to it.
    pub back: Option<Back>,
}

/// The origin's content for a [`Travel`]: the element and the rectangle it
/// occupies on screen (normally `from`).
pub(crate) struct Back {
    pub bounds: Bounds<Pixels>,
    pub content: AnyElement,
}

impl Travel {
    /// A travel between two rectangles whose window is a kit dialog's
    /// surface at the popup — its colour and the shadow it rests in
    /// ([`dialog_surface`]) — and that colour at the origin too. `.ink`
    /// gives the origin its own colour, or a popup that is not a kit
    /// dialog its own; `.elevation` gives such a popup the shadow it rests
    /// in; `.back` shows the origin's content on the way back.
    pub fn new(
        from: Bounds<Pixels>,
        to: Bounds<Pixels>,
        radius_from: f32,
        radius_to: f32,
        content: AnyElement,
    ) -> Self {
        let (surface, elevation) = dialog_surface();
        Self {
            from,
            to,
            radius_from,
            radius_to,
            ink_from: surface,
            ink_to: surface,
            elevation,
            u: 0.0,
            content,
            back: None,
        }
    }

    /// The window's colour at the origin (`ink_from`) and at the popup
    /// (`ink_to`).
    pub fn ink(mut self, from: Rgba, to: Rgba) -> Self {
        self.ink_from = from;
        self.ink_to = to;
        self
    }

    /// The shadow the popup rests in, for the window to paint: at rest the
    /// window is the popup and clips what it carries, so the popup's own
    /// shadow never shows. The kit dialog's level 3 unless the popup says
    /// otherwise — a filled card rests flat (`elevation::level0()`).
    pub fn elevation(mut self, elevation: Vec<BoxShadow>) -> Self {
        self.elevation = elevation;
        self
    }

    /// Where the travel is: the spring's raw value.
    pub fn at(mut self, u: f32) -> Self {
        self.u = u;
        self
    }

    /// The origin's own content, drawn at `bounds` inside the window while
    /// the window returns to it — a picture of the origin, taking no press.
    /// Nothing else on screen may carry its ids in the same frame: give it
    /// the origin's looks without its click target, or keep the origin's
    /// own layer from drawing it meanwhile.
    pub fn back(mut self, bounds: Bounds<Pixels>, content: AnyElement) -> Self {
        self.back = Some(Back { bounds, content });
        self
    }
}

/// The window's rectangle at `u`: each edge and the corner are
/// `a + (b - a) · u`, so a raw spring value past 1 grows it past `to` (the
/// bounce) and one below 0 leaves it on `from`. Width, height and
/// corner never go negative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowAt {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

pub(crate) fn window_at(
    from: Bounds<Pixels>,
    to: Bounds<Pixels>,
    radius_from: f32,
    radius_to: f32,
    u: f32,
) -> WindowAt {
    // The window is never past the control it comes from: a spring value
    // below 0 (the overshoot of `M3Motion::depart`) leaves it exactly on the
    // control, instead of sliding off it as a sliver.
    let u = u.max(0.0);
    let between = |a: f32, b: f32| a + (b - a) * u;
    WindowAt {
        x: between(f32::from(from.origin.x), f32::from(to.origin.x)),
        y: between(f32::from(from.origin.y), f32::from(to.origin.y)),
        w: between(f32::from(from.size.width), f32::from(to.size.width)).max(0.0),
        h: between(f32::from(from.size.height), f32::from(to.size.height)).max(0.0),
        radius: between(radius_from, radius_to).max(0.0),
    }
}

/// How much of the popup's content shows at `u`: nothing until the window has
/// all but landed (0.96), all of it at rest. Until then the window is smaller
/// than the content and of another shape, and would show the content cut off
/// beside a flat strip of window — the boxes every travel used to show. The
/// same curve both ways: on the way back the content is gone before the window
/// moves.
pub(crate) fn content_opacity(u: f32) -> f32 {
    if u <= 0.96 {
        0.0
    } else if u >= 1.0 {
        1.0
    } else {
        (u - 0.96) / 0.04
    }
}

/// The shadow the window paints under the popup it carries: the popup's
/// own resting shadow (`elevation`, the kit dialog's level 3 unless the
/// popup says otherwise), its alpha following [`content_opacity`] — none
/// until the window has all but landed, all of it at rest — so the shadow
/// arrives with the popup's content and leaves with it, and at rest is the
/// popup's own: the hand-over to the plain popup has no seam. A raw spring
/// value past either end stays on that end. An empty `elevation` is a popup
/// that rests flat, or brings its own shadow: none is painted.
pub(crate) fn window_shadow(elevation: &[BoxShadow], u: f32) -> Vec<BoxShadow> {
    let shown = content_opacity(u);
    elevation
        .iter()
        .map(|layer| {
            let mut layer = layer.clone();
            layer.color.a *= shown;
            layer
        })
        .collect()
}

/// How much of the origin's content shows at `u`: all of it below 0.6,
/// none above 0.9 — the window has left the origin by then. Both curves
/// test their ends by comparison rather than trust the quotient: in single
/// precision `(0.9 - 0.6) / 0.30` is 0.9999998, and the origin's face was
/// never quite whole at the origin.
pub(crate) fn back_opacity(u: f32) -> f32 {
    if u <= 0.6 {
        1.0
    } else if u >= 0.9 {
        0.0
    } else {
        (0.9 - u) / 0.30
    }
}

/// Where the carried content sits in the window, per axis: 0 at the
/// window's start (top, left), 1 at its end (bottom, right), 0.5 centred.
/// The origin picks the side: the content is anchored to the side the
/// origin is on, so that is the part the window shows first; when the
/// origin lies on the popup's axis (within 15 % of its size of its centre)
/// the content is centred on that axis instead.
pub(crate) fn anchor(from: Bounds<Pixels>, to: Bounds<Pixels>) -> (f32, f32) {
    let axis = |from_lo: f32, from_size: f32, to_lo: f32, to_size: f32| -> f32 {
        let (from_mid, to_mid) = (from_lo + from_size / 2.0, to_lo + to_size / 2.0);
        let offset = (from_mid - to_mid).abs();
        if offset <= to_size * 0.15 {
            0.5
        } else if from_mid < to_mid {
            0.0
        } else {
            1.0
        }
    };
    (
        axis(
            f32::from(from.origin.x),
            f32::from(from.size.width),
            f32::from(to.origin.x),
            f32::from(to.size.width),
        ),
        axis(
            f32::from(from.origin.y),
            f32::from(from.size.height),
            f32::from(to.origin.y),
            f32::from(to.size.height),
        ),
    )
}

/// Two colours, mixed by `t` (each channel on its own). `t` is held
/// between 0 and 1, so a raw spring value past either end stays on that
/// end's colour.
pub(crate) fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }
}

/// A popup laid out where the plain layer puts it and shown as nothing:
/// the frame before a travel, while the popup has never been laid out and
/// the window has no rect of its own to grow towards. Every travel starts
/// with this frame (`DialogTravel::surface`, the Icon editor, the Discover
/// and Rust pages' popups). Mounted like this (`dialog_layer_over` with
/// `enter` false centres it as the plain layer does) it records its own
/// size (`tracked_surface`), and the window runs from the next frame
/// towards that. Grown towards the origin's rect instead — the only one
/// known on that frame — the window would land the popup on the origin and
/// it would jump to its place when the plain layer took over; grown
/// towards a width the caller named, it carried the popup beside a margin
/// of window for the whole first travel. No travel names a width.
pub(crate) fn unseen(surface: impl IntoElement) -> AnyElement {
    div().opacity(0.0).child(surface).into_any_element()
}

/// What dims the page behind a popup layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scrim {
    /// One shade of the scrim for as long as the layer is mounted, faded
    /// in by the layer's own entrance. For a popup that is simply there —
    /// one no control opened, or one stacked on another layer's scrim.
    Shade(f32),
    /// The scrim of a popup that travels: `shade` under the popup at rest,
    /// lifting as its window shrinks into the control it came out of and
    /// deepening as it grows back out. `at` is the spring's raw value — 0
    /// at the control, 1 at the popup, past either at the bounce.
    Travel { shade: f32, at: f32 },
}

/// How much of a travelling scrim shows at `at`: nothing while the window
/// is still the control, all of it under the popup at rest, and the square
/// of the travel in between. The square runs ahead of the window on the way
/// back — more than half the dim is gone by half the travel, so the page is
/// readable again while the window is still shrinking — and behind it on
/// the way out, so the page darkens as the popup grows rather than before
/// it. The raw spring value goes past either end at the bounce; both stay
/// on their end.
pub(crate) fn travel_shade(at: f32) -> f32 {
    let t = at.clamp(0.0, 1.0);
    t * t
}

/// A popup with no control to return to, on its way out: shown as plain as
/// at rest, and as transparent as the spring has left it. The layer's
/// spring unmounts it when it has settled; without this it sat whole and
/// opaque until then and left in one frame.
pub(crate) fn fading(surface: impl IntoElement, at: f32) -> AnyElement {
    div().opacity(at.clamp(0.0, 1.0)).child(surface).into_any_element()
}

// ─── Context menus (anchored at the pointer) ───────────────────────────────

impl JavaClientView {
    pub(super) fn open_tile_menu(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.open_tile_menu_slug = Some(rel.to_string());
        self.open_menu = Some("java-tile-menu-popup");
        cx.notify();
    }

    pub(super) fn open_group_menu(&mut self, group: &str, cx: &mut Context<Self>) {
        self.open_group_menu_id = Some(group.to_string());
        self.open_menu = Some("java-group-menu-popup");
        cx.notify();
    }

    /// The tile context menu — an M3 menu positioned at the pointer.
    pub(super) fn render_tile_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(rel) = self.open_tile_menu_slug.clone() else {
            return div().into_any_element();
        };
        let view = cx.entity().downgrade();
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        let rel_move = rel.clone();
        let rel_del = rel.clone();
        let rel_open = rel.clone();
        let (x, y) = self.tile_menu_anchor.unwrap_or((0.0, 0.0));
        let menu = MaterialMenu::new("java-tile-menu-items").items([
            menu_item(format!("Open {name}"), "open_in_new", false, &view, {
                move |this, _window, cx| {
                    this.open_tile_menu_slug = None;
                    this.open_menu = None;
                    this.open_instance_details(&rel_open, cx);
                }
            }),
            menu_item(
                "Move to No group",
                "folder_off",
                false,
                &view,
                move |this, _window, cx| {
                    this.open_tile_menu_slug = None;
                    this.open_menu = None;
                    this.move_instance_to_group(&rel_move, None, cx);
                },
            )
            .divider(true),
            menu_item(
                "Delete instance",
                "delete",
                false,
                &view,
                move |this, _window, cx| {
                    this.open_tile_menu_slug = None;
                    this.open_menu = None;
                    this.delete_instance_tile(&rel_del, cx);
                },
            ),
        ]);
        self.context_menu_layer(
            "java-tile-menu-enter",
            x,
            y,
            menu,
            |this, cx| {
                this.open_tile_menu_slug = None;
                this.open_menu = None;
                cx.notify();
            },
            cx,
        )
    }

    /// The group header context menu — Collapse/Expand, Delete, Edit Group List.
    pub(super) fn render_group_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.open_group_menu_id.clone() else {
            return div().into_any_element();
        };
        let view = cx.entity().downgrade();
        let collapsed = self
            .instances_layout
            .groups
            .iter()
            .find(|g| g.name == group)
            .map(|g| g.collapsed)
            .unwrap_or(false);
        let (x, y) = self.group_menu_anchor.unwrap_or((0.0, 0.0));
        let menu = MaterialMenu::new("java-group-menu-items").items([
            menu_item(
                if collapsed { "Expand" } else { "Collapse" },
                if collapsed {
                    "expand_more"
                } else {
                    "expand_less"
                },
                false,
                &view,
                {
                    let g = group.clone();
                    move |this, _window, cx| {
                        this.open_group_menu_id = None;
                        this.open_menu = None;
                        this.toggle_group_collapse(&g, cx);
                    }
                },
            ),
            menu_item("Delete group", "delete", false, &view, {
                let g = group.clone();
                move |this, _window, cx| {
                    this.open_group_menu_id = None;
                    this.open_menu = None;
                    this.delete_instance_group(&g, cx);
                }
            })
            .divider(true),
            menu_item(
                "Edit Group List",
                "tune",
                false,
                &view,
                |this, _window, cx| {
                    this.open_group_menu_id = None;
                    this.open_menu = None;
                    this.open_group_list_editor(cx);
                },
            ),
        ]);
        self.context_menu_layer(
            "java-group-menu-enter",
            x,
            y,
            menu,
            |this, cx| {
                this.open_group_menu_id = None;
                this.open_menu = None;
                cx.notify();
            },
            cx,
        )
    }
}

// ─── The Preparing dialog — real M3 motion ─────────────────────────────────

impl JavaClientView {
    /// The "Preparing …" dialog: step rows with a spinning circular
    /// indicator on the active step, checks on done ones, an animated
    /// linear bar (determinate with eased fill, indeterminate shimmer
    /// before the first byte), and Retry/Cancel on failure.
    pub(super) fn render_preparing_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        let preparing = &self.dialogs.preparing;
        let running = preparing.running;
        let error = preparing.error.clone();
        let title = if running || error.is_none() {
            preparing.flow.title()
        } else {
            format!("{} — something went wrong", preparing.flow.title())
        };

        let mut body = div().flex().flex_col().gap(rem(16.0)).child(render_steps(&preparing.steps, now_ms));
        if let Some(message) = &error {
            body = body.child(
                div()
                    .w_full()
                    .rounded(sx(12.0))
                    .bg(color(ColorRole::ERROR_CONTAINER))
                    .p(rem(10.0))
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                            .child(message.clone()),
                    ),
            );
        }

        // X / Escape minimizes a running flow to the top-bar pill; the
        // download itself is not cancelled.
        let mut dialog = MaterialDialog::new("java-preparing-dialog")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline(title)
            .close_button("Close")
            .content(dialog_content(body))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_preparing(cx));
                }
            });

        if running {
            // "Download in background" sinks the dialog into the pill.
            dialog = dialog.action(super::dialogs::hover_text_button(
                material_button("java-preparing-background", ButtonVariant::Tonal)
                    .icon(button_icon("download"))
                    .child("Download in background")
                    .on_click(cx.listener(|this, _, _, cx| this.close_preparing(cx))),
            ));
        } else {
            dialog = dialog
                .action(super::dialogs::hover_text_button(
                    material_button("java-preparing-cancel", ButtonVariant::Text)
                        .child("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_preparing(cx);
                        })),
                ))
                .action(
                    material_button("java-preparing-retry", ButtonVariant::Filled)
                        .icon(button_icon("refresh"))
                        .child("Retry")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.retry_prepare(cx);
                        })),
                );
        }
        // The dialog's size is recorded whenever it is laid out; where it
        // rests is that size centred in the window (`resting_rect`), the
        // plain layer's rule — never a place a travel laid it at. The
        // wrapper is exactly the dialog's size, as `tracked_surface`'s is,
        // with the recorder absolute inside it: the plain layer centres the
        // wrapper by the dialog's real size, and the carried box lays the
        // dialog out at its top-left, where the travel's rect has it.
        let rest = Arc::clone(&self.dialogs.preparing_bounds);
        let viewport = window.viewport_size();
        let tracked = div()
            .relative()
            .debug_selector(|| "java-preparing-surface".into())
            .child(dialog)
            .child(super::dialogs::resting_bounds_recorder(rest, viewport))
            .into_any_element();
        // At rest the dialog is the plain layer's. While it travels it is
        // seen through the window between the top bar's pill and its own
        // rect, carrying its steps: the pill's tonal colour at the pill,
        // the dialog's surface at the dialog, the scrim the travel's. With
        // no pill on screen yet there is nothing to travel between, and the
        // dialog is simply there.
        let preparing = &self.dialogs.preparing;
        let travelling = matches!(preparing.phase, PreparePhase::Sinking | PreparePhase::Rising);
        let (surface, enter, at) = match (
            travelling,
            self.job_pill_bounds.lock().ok().and_then(|b| *b),
            self.dialogs.preparing_bounds.lock().ok().and_then(|b| *b),
        ) {
            (true, Some(pill), Some(rest)) => (
                container_transform(
                    Travel::new(pill, rest, f32::from(sx(18.0)), DIALOG_CORNER, tracked)
                        .ink(color(ColorRole::SECONDARY_CONTAINER), color(ColorRole::SURFACE_CONTAINER_HIGH))
                        .at(preparing.travel()),
                ),
                false,
                preparing.travel(),
            ),
            _ => (tracked, true, 1.0),
        };
        // Closing means something only at rest: a press on the scrim or the
        // Close button while the window travels would turn it around.
        self.dialog_layer_travel(
            "java-preparing-dialog",
            surface,
            |this, cx| {
                if this.dialogs.preparing.phase == PreparePhase::Open {
                    this.close_preparing(cx);
                }
            },
            enter,
            1.0,
            at,
            cx,
        )
    }
}

/// The step rows of a preparing dialog.
pub(super) fn render_steps(steps: &[PreparingStep], now_ms: f64) -> Div {
    let mut steps_col = div().flex().flex_col().gap(rem(14.0));
    // The bouncy entrance token for the step rows (M3E expressive
    // damping 0.65 — rows land with the jelly overshoot).
    let bouncy_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
    for (step_idx, step) in steps.iter().enumerate() {
        let (icon_el, frac, is_running) = match &step.status {
            StepStatus::Pending => (
                role_icon("schedule", 20.0, ColorRole::ON_SURFACE_VARIANT).into_any_element(),
                None,
                false,
            ),
            StepStatus::Running(f) => {
                // The circular download animation — spins while the
                // step runs; the arc length grows with the fraction.
                (
                    m3_circular_download(22.0, now_ms, *f).into_any_element(),
                    Some(*f),
                    true,
                )
            }
            StepStatus::Done => (
                role_icon("check_circle", 20.0, ColorRole::PRIMARY).into_any_element(),
                None,
                false,
            ),
            StepStatus::Failed(_) => (
                role_icon("error", 20.0, ColorRole::ERROR).into_any_element(),
                None,
                false,
            ),
        };

        let mut row = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rem(8.0))
            .opacity(match &step.status {
                StepStatus::Pending => 0.55,
                _ => 1.0,
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(12.0))
                    .child(
                        div()
                            .size(sx(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_el),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyLarge)
                            .text_color(color(match &step.status {
                                StepStatus::Failed(_) => ColorRole::ERROR,
                                _ => ColorRole::ON_SURFACE,
                            }))
                            .child(step.label.clone()),
                    )
                    .child(div().flex_1())
                    .when(!step.detail.is_empty(), |row| {
                        // Picture 4: the numbers at the right end of the
                        // active row — "451 / 5129 files · 8%".
                        row.child(
                            m3_type(div(), TypeRole::LabelMedium)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(step.detail.clone()),
                        )
                    }));

        if is_running {
            // The M3 Expressive linear indicator under the active row.
            row = row.child(m3_linear_indicator(*frac.as_ref().unwrap_or(&0.0), now_ms));
        }
        if let StepStatus::Failed(message) = &step.status {
            row = row.child(
                m3_type(div(), TypeRole::BodySmall)
                    .text_color(color(ColorRole::ERROR))
                    .child(message.clone()),
            );
        }
        // Every step row enters on the bouncy spring, staggered 90ms
        // apart — appear + slide-up with overshoot, never a static pop.
        let delay_ms = 90 * step_idx as u64;
        let row_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
            delay_ms + bouncy_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(bouncy_token));
        let gate = if delay_ms == 0 {
            0.0
        } else {
            (delay_ms as f32 / (delay_ms + bouncy_token.duration_ms) as f32).clamp(0.0, 0.9)
        };
        steps_col = steps_col.child(
            div()
                .id(SharedString::from(format!("preparing-step-row-{step_idx}")))
                .with_animation("preparing-step-enter", row_anim, move |el, delta| {
                    // Unclamped t: rows spring past their rest offset.
                    let t = if gate > 0.0 {
                        (delta - gate) / (1.0 - gate)
                    } else {
                        delta
                    };
                    el.mt(px(8.0 * (1.0 - t))).opacity(t.clamp(0.0, 1.0))
                })
                .child(row),
        );
    }
    steps_col
}

/// The circular download indicator: the MUI "circular with track" ring —
/// a visible track, a ~270° round-capped arc riding it while the byte
/// count is unknown, and a value × 360° gauge once bytes arrive.
pub(super) fn m3_circular_download(size: f32, now_ms: f64, fraction: f32) -> impl IntoElement {
    if fraction > 0.0 {
        folamc_ui_kit::gui::progress::m3e_circular_indicator(size, now_ms, Some(fraction), true)
    } else {
        folamc_ui_kit::gui::progress::m3e_circular_indicator(size, now_ms, None, true)
    }
}

/// The M3 Expressive linear indicator delegates to the GUI kit's spec
/// implementation — the real token numbers (4dp stroke, 3dp amplitude,
/// 40dp wavelength, the 4dp track gap and the stop dot): flat to 10%
/// of progress, waving through the middle, straight again from 95%;
/// indeterminate (travelling wave) when `fraction` is ~0.
pub(super) fn m3_linear_indicator(fraction: f32, now_ms: f64) -> AnyElement {
    folamc_ui_kit::gui::progress::m3e_linear_indicator(now_ms, fraction, true)
}

// ─── The Java picker dialog ────────────────────────────────────────────────

impl JavaClientView {
    pub(super) fn render_java_picker_dialog(
        &mut self,
        window: &mut Window,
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

        let subtitle = format!(
            "Minecraft {} needs Java {wanted_major}. Choose a provider and any Java version it offers, then install.",
            if game_version.is_empty() {
                "—".to_string()
            } else {
                game_version
            }
        );

        let selected_provider = picker.selected_provider.clone();
        let selected_version = picker.selected_version.clone();
        let busy = installing.is_some();

        // Two stacked M3 dropdowns replace the row of provider cards.
        let provider_labels: Vec<&str> = PROVIDERS.iter().map(|p| provider_label(p)).collect();
        let provider_active = PROVIDERS
            .iter()
            .position(|p| *p == selected_provider.as_str())
            .unwrap_or(0);
        let provider_value = provider_label(&selected_provider);
        let provider_popup = menu_select(
            "java-picker-provider",
            "Provider",
            "coffee",
            provider_value,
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

        let provider_map = sources
            .as_ref()
            .and_then(|s| s.java.source.get(&selected_provider));
        let mut version_keys: Vec<String> = provider_map
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        // Order the choices by Java major (8, 17, 21, 25, latest …).
        version_keys.sort_by(|a, b| {
            let key_of = |key: &str| {
                let entry = provider_map.and_then(|m| m.get(key));
                let major = entry
                    .and_then(|e| jm::java_major(&e.version))
                    .unwrap_or(u32::MAX);
                let version = entry.map(|e| e.version.clone()).unwrap_or_default();
                (major, version)
            };
            key_of(a).cmp(&key_of(b))
        });
        let latest_major = provider_map
            .map(|m| {
                m.values()
                    .filter_map(|e| jm::java_major(&e.version))
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let version_labels: Vec<String> = if version_keys.is_empty() {
            vec![format!("Java {wanted_major}")]
        } else {
            version_keys
                .iter()
                .map(|key| {
                    let entry = provider_map.and_then(|m| m.get(key));
                    let major = entry.and_then(|e| jm::java_major(&e.version)).unwrap_or(0);
                    let shown = entry.map(|e| e.version.as_str()).unwrap_or(key.as_str());
                    if major > 0 && major == latest_major {
                        format!("Java {major} - {shown} (Latest)")
                    } else if major > 0 {
                        format!("Java {major} - {shown}")
                    } else {
                        format!("Java {shown}")
                    }
                })
                .collect()
        };
        let version_label_refs: Vec<&str> = version_labels.iter().map(|s| s.as_str()).collect();
        let version_active = version_keys
            .iter()
            .position(|v| v == &selected_version)
            .unwrap_or(0);
        let version_value = version_label_refs
            .get(version_active)
            .copied()
            .unwrap_or("Loading versions...");
        let version_keys_for_menu = version_keys.clone();
        let version_popup = menu_select(
            "java-picker-version",
            "Version",
            "deployed_code",
            version_value,
            &version_label_refs,
            version_active,
            self.open_menu == Some("java-picker-version-popup"),
            cx.listener(|this, open: &bool, _, cx| {
                this.set_menu_open("java-picker-version-popup", *open, cx);
            }),
            &view,
            move |this, idx, _window, cx| {
                if let Some(version) = version_keys_for_menu.get(idx) {
                    this.select_java_version(version.clone(), cx);
                }
            },
        );

        let selected_entry = provider_map.and_then(|m| {
            if selected_version.is_empty() {
                m.values().next()
            } else {
                m.get(&selected_version).or_else(|| m.values().next())
            }
        });
        let detail_line = match selected_entry {
            Some(entry) => {
                let mut v = format!(
                    "Selected: {} - Java {}",
                    provider_label(&selected_provider),
                    entry.version
                );
                if entry.size > 0 {
                    v.push_str(&format!(" - ~{} MiB", entry.size));
                }
                v
            }
            None => "Loading available Java versions...".to_string(),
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

        // The picker's controls enter on the bouncy spring (a short
        // slide-up with the M3E overshoot) instead of snapping with the
        // dialog surface.
        let bouncy_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let body_anim =
            gpui_kit::Animation::new(std::time::Duration::from_millis(bouncy_token.duration_ms))
                .with_easing(folamc_ui_kit::xml::motion::easing(bouncy_token));
        let body = div()
            .id("java-picker-body")
            .flex()
            .flex_col()
            .gap(rem(20.0))
            .p(sx(28.0))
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
                    .child(provider_popup)
                    .child(version_popup)
                    .child(status_row)
                    .when(busy, |d| {
                        d.child(m3_linear_indicator(progress_frac, now_ms))
                    }),
            )
            .with_animation("java-picker-body-enter", body_anim, |el, delta| {
                // Unclamped delta: the body overshoots upward, then settles.
                el.mt(px(10.0 * (1.0 - delta)))
                    .opacity(delta.clamp(0.0, 1.0))
            });

        let can_install = !busy && selected_entry.is_some();
        let mut cancel_btn =
            material_button("java-picker-cancel", ButtonVariant::Text).child("Cancel");
        if !busy {
            cancel_btn =
                cancel_btn.on_click(cx.listener(|this, _, _, cx| this.close_java_picker(cx)));
        }
        let mut install_btn = material_button("java-picker-install", ButtonVariant::Filled)
            .child(if busy { "Installing..." } else { "Install" });
        if can_install {
            install_btn =
                install_btn.on_click(cx.listener(|this, _, _, cx| this.install_selected_java(cx)));
        }

        let dialog = MaterialDialog::new("java-picker-dialog")
            .size(DialogSize::Medium)
            .width(560.0)
            .headline("Do you want to install Java?")
            .action(cancel_btn)
            .action(install_btn)
            .content(dialog_content(body))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_java_picker(cx));
                }
            });
        // After the Preparing dialog, from no button: the picker fades in,
        // and out again once it is sent away. While a JDK download is in
        // flight the scrim takes the press and does nothing, as it never
        // dismissed the dialog and hid the install progress.
        self.travel_layer(
            JAVA_PICKER,
            now_ms,
            window,
            dialog.into_any_element(),
            |this, cx| {
                if !this.dialogs.java_picker.open
                    || this.dialogs.java_picker.installing_provider.is_some()
                {
                    return;
                }
                this.close_java_picker(cx);
            },
            cx,
        )
    }
}

const PROVIDERS: [&str; 3] = ["mojang", "azul", "adoptium"];

pub(super) fn provider_label(provider: &str) -> &'static str {
    match provider {
        "mojang" => "Mojang",
        "azul" => "Azul",
        _ => "Adoptium",
    }
}

// ─── Group dialogs (create + Edit Group List with drag banners) ────────────

/// The Create group dialog's site on the travel registry.
const CREATE_GROUP: &str = "java-create-group-dialog";
/// The Edit Group List dialog's site.
const GROUP_EDITOR: &str = "java-group-list-editor";
/// The "Instance exists" question's site.
const DUP_MOVE: &str = "java-instance-exists";
/// The Java picker's site.
const JAVA_PICKER: &str = "java-picker-dialog";

impl JavaClientView {
    /// Edit Group List, out of the group header's menu: no button of its own
    /// is under it, so the dialog has no origin — it fades in with the spring.
    pub(super) fn open_group_list_editor(&mut self, cx: &mut Context<Self>) {
        self.group_editor_open = true;
        self.travel_open(GROUP_EDITOR, 20.0, ColorRole::SURFACE, None, cx);
    }

    /// Done, the scrim or Escape: the dialog fades out with the spring.
    /// Closing mid-drag must not leave a stale hold or drag behind.
    pub(super) fn close_group_list_editor(&mut self, cx: &mut Context<Self>) {
        self.banner_hold = None;
        self.banner_drag = None;
        self.group_editor_open = false;
        self.travel_close(GROUP_EDITOR, cx);
    }

    pub(super) fn open_create_group_dialog(&mut self, cx: &mut Context<Self>) {
        self.create_group_open = true;
        // Out of the Create group button: its tonal pill is the window's
        // start, and its face is what the window shows on the way back.
        self.travel_open(
            CREATE_GROUP,
            20.0,
            ColorRole::SECONDARY_CONTAINER,
            Some(Face::Button {
                id: "java-instances-create-group-face",
                variant: ButtonVariant::Tonal,
                size: ButtonSize::Small,
                icon: Some("create_new_folder"),
                trailing: false,
                label: "Create group".into(),
                chip: None,
            }),
            cx,
        );
    }

    /// Cancel, Escape, the close icon or the scrim: the dialog shrinks back
    /// into the Create group button.
    pub(super) fn close_create_group_dialog(&mut self, cx: &mut Context<Self>) {
        self.create_group_open = false;
        self.travel_close(CREATE_GROUP, cx);
    }

    /// The Create group dialog is on screen: open, or on its way back into
    /// its button.
    pub(super) fn create_group_shown(&self) -> bool {
        self.create_group_open || self.travel_mounted(CREATE_GROUP)
    }

    /// One of the Instances page's dialogs is on screen. Their layers mount
    /// above the client root's dialog layers (`render` in mod.rs mounts
    /// `render_instance_overlays` after `render_create_dialog`), so a
    /// dialog opened under one of them shows beneath it: the quick-create
    /// key leaves them be, like every other open dialog.
    pub(super) fn instances_dialog_shown(&self) -> bool {
        self.create_group_shown()
            || self.group_editor_open
            || self.travel_mounted(GROUP_EDITOR)
            || self.dup_move.is_some()
    }

    /// The dialog leaves at once, its travel forgotten. Its layer mounts
    /// above the Create instance dialog's (`render` in mod.rs mounts
    /// `render_instance_overlays` after `render_create_dialog`), so a
    /// Create group dialog left on screen — open, or shrinking back into
    /// its button — would sit on top of Create instance until its travel
    /// ended.
    pub(super) fn drop_create_group_dialog(&mut self) {
        self.create_group_open = false;
        self.travel_drop(CREATE_GROUP);
    }

    pub(super) fn render_create_group_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let input = Self::ensure_group_input(&mut self.create_group_input, window, cx);
        let field = TextField::new("java-create-group-input", &input)
            .label("Group name")
            .w_full()
            .variant(TextFieldVariant::Outlined)
            .shape(TextFieldShape::Rounded);
        let surface = MaterialDialog::new("java-create-group-dialog")
            .size(DialogSize::Small)
            .width(380.0)
            .headline("Create group")
            .close_button("Cancel")
            .content(dialog_content(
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
            ))
            .action(
                material_button("java-create-group-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_create_group_dialog(cx);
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
                    let _ = view.update(cx, |this, cx| this.close_create_group_dialog(cx));
                }
            });
        // The dialog grows out of the Create group button and shrinks back
        // into it; the scrim travels with it. While the window travels, a
        // press on the scrim changes nothing.
        self.travel_layer(
            CREATE_GROUP,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| {
                if !this.create_group_open {
                    return;
                }
                this.close_create_group_dialog(cx);
            },
            cx,
        )
    }

    /// Edit Group List: every group as a **full-width banner** you hold and
    /// drag to reorder (the banners snap under the pointer), with the
    /// up/down buttons as a keyboard-friendly alternative.
    pub(super) fn render_group_list_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        let groups = self.group_folders();
        let dragging = self.banner_drag.clone();

        // Bounds are re-recorded every paint (the canvas sees the real
        // banner box); clear before the loop, each banner appends.
        let bounds_slot = Arc::clone(&self.banner_bounds);
        if let Ok(mut slot) = bounds_slot.lock() {
            slot.clear();
        }
        // The moved banner's settle spring (runs once after a reorder).
        let settle_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(240))
            .with_easing(folamc_ui_kit::xml::motion::easing(
                folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL,
            ));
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
                .map(|h| h.name == *group && (h.held_ms(now_ms) > 250.0 || h.moved_far()))
                .unwrap_or(false);
            // Make-room shift: banners between the dragged banner's home
            // index and the live drop target slide one row (56px + gap) so
            // the gap visibly follows the ghost. The dragged banner itself
            // stays parked (its ghost rides the pointer).
            let home_idx = self.banner_hold.as_ref().map(|h| h.idx);
            let shift: f32 = match (dragging.as_ref(), home_idx) {
                (Some(drag), Some(from)) if !is_dragging && idx != from => {
                    if from < drag.target_idx && idx > from && idx <= drag.target_idx {
                        -66.0
                    } else if drag.target_idx < from && idx >= drag.target_idx && idx < from {
                        66.0
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            // The banner that just moved settles on the bouncy spring.
            let just_settled = self
                .recent_group_move
                .as_ref()
                .map(|(g, t)| g == group && now_ms - *t < 450.0)
                .unwrap_or(false);
            let banner = div()
                .id(SharedString::from(format!("java-banner-{group}").leak()))
                .w_full()
                .h(sx(56.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(10.0))
                .pl(rem(14.0))
                .pr(rem(8.0))
                .rounded(sx(16.0))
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
                .child(role_icon(
                    "drag_indicator",
                    18.0,
                    ColorRole::ON_SURFACE_VARIANT,
                ))
                .child(role_icon("folder", 18.0, ColorRole::PRIMARY))
                .child(
                    div().flex_1().min_w_0().child(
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
                );
            let row = if shift != 0.0 {
                div().mt(sx(shift)).child(banner)
            } else {
                div().child(banner)
            };
            let row: AnyElement = if just_settled {
                div()
                    .with_animation(
                        SharedString::from(format!("java-banner-settle-{group}").leak()),
                        settle_anim.clone(),
                        move |el, d| {
                            let t = d.clamp(0.0, 1.0);
                            el.opacity(t).mt(px(6.0 * (1.0 - t)))
                        },
                    )
                    .child(row)
                    .into_any_element()
            } else {
                div().child(row).into_any_element()
            };
            banners = banners.child(row);
        }

        let surface = MaterialDialog::new("java-group-list-editor")
            .size(DialogSize::Medium)
            .width(520.0)
            .headline("Edit Group List")
            .close_button("Done")
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(14.0))
                    // This dialog now paints in FolaMC's own layer (in-tree,
                    // not the kit's window-level host), so the root view's
                    // listeners WOULD see events again — the surface wrapper
                    // in `dialog_layer` stops propagation for them, and
                    // these content handlers still track the banner drag.
                    // Without them the banner drag can never arm or track,
                    // which is why Group Priority looked dead.
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                        if this.banner_hold.is_some()
                            && this.tick_banner_hold(ev.position)
                        {
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            // The release can land anywhere over the dialog,
                            // not only over a banner row.
                            if this.banner_hold.is_some() || this.banner_drag.is_some() {
                                this.banner_released(cx);
                            }
                        }),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("Hold a banner and drag it to reorder the groups — the Instances tab follows this order."),
                    )
                    .child(banners),
            ))
            .on_dismiss({
                let view = view.clone();
                move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_group_list_editor(cx));
                }
            });
        // Out of the group header's menu, from no button: the dialog fades
        // in, and out again once it is sent away.
        self.travel_layer(
            GROUP_EDITOR,
            self.now_ms(),
            window,
            surface.into_any_element(),
            |this, cx| {
                // Already on its way out: the scrim takes the press and
                // does nothing.
                if !this.group_editor_open {
                    return;
                }
                this.close_group_list_editor(cx);
            },
            cx,
        )
    }

    /// Banner press: park the ghost at the banner; the drag arms after a
    /// 250 ms hold or 6px of travel (the frame loop arms a still hold —
    /// see `arm_banner_drag`).
    pub(super) fn banner_pressed(
        &mut self,
        group: &str,
        position: Point<Pixels>,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        let now = self.now_ms();
        self.banner_hold = Some(BannerHold {
            name: group.to_string(),
            idx,
            pressed_ms: now,
            press: position,
            position,
        });
        // Park the ghost springs on the banner so the pickup glides from
        // it to the cursor instead of teleporting.
        self.ghost_x = M3Motion::spatial(f32::from(position.x), now);
        self.ghost_y = M3Motion::spatial(f32::from(position.y), now);
        cx.notify();
    }

    pub(super) fn banner_released(&mut self, cx: &mut Context<Self>) {
        // Apply the reorder: the dragged banner takes the index of the
        // banner under the release pointer.
        if let Some(drag) = self.banner_drag.take() {
            let groups = self.group_folders();
            let mut ids: Vec<String> = groups.clone();
            if let Some(from) = ids.iter().position(|g| g == &drag.name) {
                ids.remove(from);
                let to = drag.target_idx.min(ids.len());
                ids.insert(to, drag.name.clone());
                let mut lay = self.instances_layout.clone();
                layout::set_group_order_by_name(&mut lay, &ids);
                self.save_layout(&lay);
                self.instances_layout = lay;
                // The moved banner settles on the bouncy spring after the
                // list reorders.
                self.recent_group_move = Some((drag.name.clone(), self.now_ms()));
            }
        }
        self.banner_hold = None;
        cx.notify();
    }

    /// Arm the banner drag once the hold has lasted long enough (or the
    /// pointer already moved far). Returns whether it JUST armed.
    ///
    /// Called from mouse moves AND the frame loop: the old timer only
    /// advanced on mouse-move events, so a still hold never armed and the
    /// dragged banner never appeared (video 1).
    pub(super) fn arm_banner_drag(&mut self, now: f64) -> bool {
        let Some(hold) = self.banner_hold.as_ref() else {
            return false;
        };
        if self.banner_drag.is_some() {
            return false;
        }
        let held = now - hold.pressed_ms;
        let moved_far = hold.moved_far();
        if held <= 250.0 && !moved_far {
            return false;
        }
        // Freeze the list geometry NOW, while the recorded row bounds are
        // still unperturbed (the make-room shift only exists once a drag
        // is live). The target index then reads the frozen numbers, so it
        // can no longer feed back into the bounds and jitter — the old
        // bounds-derived target made the whole list glitch the moment a
        // drag started (video 1).
        let groups_len = self.group_folders().len();
        let (origin_y, pitch) = match self.banner_bounds.lock().ok().map(|b| b.clone()) {
            Some(bounds) if bounds.len() >= 2 => {
                let first = f32::from(bounds[0].1);
                let second = f32::from(bounds[1].1);
                (first, (second - first).max(1.0))
            }
            Some(bounds) if !bounds.is_empty() => (f32::from(bounds[0].1), banner_pitch()),
            _ => (0.0, banner_pitch()),
        };
        let idx = hold.idx.min(groups_len.saturating_sub(1));
        self.banner_drag = Some(BannerDrag {
            name: hold.name.clone(),
            target_idx: idx,
            origin_y,
            pitch,
        });
        true
    }

    pub(super) fn tick_banner_hold(&mut self, position: Point<Pixels>) -> bool {
        let now = self.now_ms();
        let mut changed = false;
        if let Some(hold) = &mut self.banner_hold {
            hold.position = position;
        }
        changed |= self.arm_banner_drag(now);
        // The ghost pins to the pointer — the same direct pin the tile
        // ghost uses. The old spring chase read as a "snake" that lagged
        // frames behind on fast moves (video 1).
        self.ghost_x.value = f32::from(position.x);
        self.ghost_x.to = f32::from(position.x);
        self.ghost_x.unsettled = false;
        self.ghost_y.value = f32::from(position.y);
        self.ghost_y.to = f32::from(position.y);
        self.ghost_y.unsettled = false;
        let last_group = self.group_folders().len().saturating_sub(1);
        if let Some(drag) = &mut self.banner_drag {
            // Target index from the FROZEN geometry — stable while the
            // rows shift around the ghost. The pointer picks the row whose
            // center it is nearest to.
            let y_rel = f32::from(position.y) - drag.origin_y;
            // Half the row as it is drawn: the pointer picks the row whose
            // centre it is nearest to, and the row is scaled with the UI.
            let half_row = f32::from(sx(BANNER_ROW_H)) / 2.0;
            let target = (((y_rel - half_row) / drag.pitch).round() as i32)
                .clamp(0, last_group as i32) as usize;
            if target != drag.target_idx {
                drag.target_idx = target;
                changed = true;
            }
        }
        changed
    }

    pub(super) fn move_group(&mut self, group: &str, dir: i32, cx: &mut Context<Self>) {
        let groups = self.group_folders();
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
        self.save_layout(&lay);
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
        let create_group = if self.create_group_shown() {
            self.render_create_group_dialog(window, cx)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let group_editor = if self.group_editor_open || self.travel_mounted(GROUP_EDITOR) {
            self.render_group_list_editor(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        // The "Instance exists" question, sent away: once its travel has
        // settled it is gone, and the name field it held goes with it.
        if self.dup_move.is_some() && self.dup_move_closing && !self.travel_mounted(DUP_MOVE) {
            self.dup_move = None;
            self.dup_move_closing = false;
            self.dup_move_input = None;
        }
        let dup_move = if self.dup_move.is_some()
            && (!self.dup_move_closing || self.travel_mounted(DUP_MOVE))
        {
            self.render_dup_move_dialog(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let now = self.now_ms();
        // The drag ghost: the CARD itself is on the mouse (Finder-style
        // pickup — it slid from the press point to the cursor on the
        // ghost springs), drawn above every other layer. On release it
        // jumps off the mouse and dives into the destination section.
        let ghost = if let Some(anim) = &self.tile_drop_anim {
            let t = (((now - anim.started_ms) / anim.duration_ms).clamp(0.0, 1.0)) as f32;
            // Ease-out cubic: fast dive, soft landing.
            let e = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
            let x = f32::from(anim.from.x) + (f32::from(anim.to.x) - f32::from(anim.from.x)) * e;
            let y = f32::from(anim.from.y) + (f32::from(anim.to.y) - f32::from(anim.from.y)) * e;
            Some(self.render_drag_ghost_card(x, y, (1.0 - 0.85 * t).clamp(0.15, 1.0)))
        } else if self.tile_drag.as_ref().map(|d| d.active).unwrap_or(false) {
            Some(self.render_drag_ghost_card(
                f32::from(self.ghost_x.value),
                f32::from(self.ghost_y.value),
                1.0,
            ))
        } else {
            None
        };
        // The group-editor banner ghost: the held banner rides the pointer
        // from the moment the grab reads as a drag (short hold or 6px of
        // travel) — video 1: click-and-hold showed nothing until the old
        // per-event timer crossed 250 ms, which a still hold never did.
        // The position is the live pointer (pinned, no spring lag).
        let banner_ghost = self.banner_hold.as_ref().and_then(|hold| {
            if hold.held_ms(now) <= 120.0 && !hold.moved_far() {
                return None;
            }
            let x = f32::from(hold.position.x);
            let y = f32::from(hold.position.y);
            Some(
                div()
                    .absolute()
                    .left(px(x - f32::from(sx(120.0))))
                    .top(px(y - f32::from(sx(28.0))))
                    .w(sx(240.0))
                    .h(sx(BANNER_ROW_H))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .pl(rem(14.0))
                    .rounded(sx(16.0))
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .border_1()
                    .border_color(color(ColorRole::PRIMARY))
                    .shadow_xl()
                    .child(role_icon(
                        "drag_indicator",
                        18.0,
                        ColorRole::ON_SECONDARY_CONTAINER,
                    ))
                    .child(role_icon("folder", 18.0, ColorRole::PRIMARY))
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                            .child(hold.name.clone()),
                    )
                    .into_any_element(),
            )
        });
        div()
            .size_full()
            .absolute()
            .inset_0()
            .child(tile_menu)
            .child(group_menu)
            .child(create_group)
            .child(group_editor)
            .child(dup_move)
            .when_some(banner_ghost, |el, g| el.child(g))
            .when_some(ghost, |el, g| el.child(g))
            .into_any_element()
    }

    /// The drag ghost card — a mini version of the instance card riding
    /// the pointer, with a primary ring + heavy shadow so it clearly reads
    /// as "grabbed". The pickup pop (fast fade-in on the cursor) runs once
    /// per drag; the springs carry the position.
    fn render_drag_ghost_card(&self, x: f32, y: f32, opacity: f32) -> AnyElement {
        let rel = self
            .tile_drag
            .as_ref()
            .map(|d| d.rel.clone())
            .or_else(|| self.tile_drop_anim.as_ref().map(|a| a.rel.clone()))
            .unwrap_or_default();
        let tile = self.instance_tiles.iter().find(|t| t.rel == rel);
        let (name, meta, symbol_name, bg, prepared) = match tile {
            Some(t) => (
                t.cfg.name.clone(),
                format!("{} · {}", t.cfg.loader, t.cfg.game_version),
                t.cfg
                    .icon_symbol
                    .clone()
                    .unwrap_or_else(|| "deployed_code".to_string()),
                t.cfg
                    .icon_bg
                    .as_deref()
                    .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
                    .unwrap_or(0x6750A4),
                t.cfg.prepared,
            ),
            None => (
                "Moving…".to_string(),
                String::new(),
                "deployed_code".to_string(),
                0x6750A4,
                false,
            ),
        };
        let card = div()
            .w(sx(196.0))
            .rounded(sx(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .border_1()
            .border_color(color(ColorRole::PRIMARY))
            .shadow_xl()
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
                                    .rounded(sx(13.0))
                                    .bg(hex_rgba(bg, 1.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        MaterialIcon::from(symbol(&symbol_name))
                                            .size(sx(19.0))
                                            .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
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
                                                .child(name),
                                        ),
                                    )
                                    .child(
                                        m3_type(div(), TypeRole::BodySmall)
                                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                            .child(meta),
                                    ),
                            ),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::PRIMARY))
                            .child(if prepared {
                                "Ready — release to drop"
                            } else {
                                "Release to drop"
                            }),
                    ),
            );
        // The pickup pop: the card fades in fast at the cursor (the ghost
        // springs already carry it from the press point to the mouse).
        let anim = gpui_kit::Animation::new(std::time::Duration::from_millis(140)).with_easing(
            folamc_ui_kit::xml::motion::easing(folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_EFFECTS),
        );
        div()
            .absolute()
            .left(px(x - f32::from(sx(98.0))))
            .top(px(y - f32::from(sx(44.0))))
            .opacity(opacity.clamp(0.0, 1.0))
            .child(
                div()
                    .with_animation("java-tile-ghost-pickup", anim, |el, d| {
                        el.opacity(d.clamp(0.0, 1.0))
                    })
                    .child(card),
            )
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
        let input = cx.new(|cx| InputState::new(window, cx));
        *slot = Some(input.clone());
        input
    }
}

/// A banner being held (before the drag threshold).
#[derive(Clone, Debug)]
pub(super) struct BannerHold {
    pub name: String,
    pub idx: usize,
    /// When the press started — the hold timer reads real elapsed time
    /// from the frame loop, not "+16 ms per mouse-move event" (a still
    /// hold used to never arm).
    pub pressed_ms: f64,
    /// Where the press began — >6px of travel starts the drag without
    /// waiting out the 250 ms hold.
    pub press: Point<Pixels>,
    /// The live pointer position — the ghost pins to it every frame.
    pub position: Point<Pixels>,
}

impl BannerHold {
    pub(super) fn held_ms(&self, now: f64) -> f64 {
        now - self.pressed_ms
    }

    /// Whether the pointer traveled more than 6px from the press point —
    /// the same decisive-grab threshold the tile drag uses.
    pub(super) fn moved_far(&self) -> bool {
        let dx = f32::from(self.position.x - self.press.x);
        let dy = f32::from(self.position.y - self.press.y);
        dx * dx + dy * dy > 36.0
    }
}

/// A banner being dragged, with the list geometry frozen when it armed:
/// the first row's top edge and the row pitch (both window px). The target
/// index math reads these frozen numbers so the make-room shift can never
/// feed back into the hit-testing (the old bounds-derived target jittered).
#[derive(Clone, Debug)]
pub(super) struct BannerDrag {
    pub name: String,
    pub target_idx: usize,
    pub origin_y: f32,
    pub pitch: f32,
}

/// A move blocked by an existing instance with the same name in the
/// destination group — the "Instance exists" dialog resolves it.
#[derive(Clone, Debug)]
pub(super) struct DupMove {
    pub rel: String,
    pub group: Option<String>,
}

impl DupMove {
    fn group_label(&self) -> String {
        self.group
            .clone()
            .unwrap_or_else(|| "No group".to_string())
    }
}

/// Banner geometry (video 1's drag): the row height is fixed at 56px and
/// the row gap comes from the theme rem, so 66px is the expected pitch;
/// arming a drag snapshots the real pitch and falls back to this.
const BANNER_ROW_H: f32 = 56.0;
const BANNER_PITCH: f32 = BANNER_ROW_H + 10.0;

/// The pitch the drag counts the pointer's row in when the banners on
/// screen cannot say it themselves (fewer than two of them painted): the
/// design pitch at the UI's scale, the pitch the rows are really drawn at.
fn banner_pitch() -> f32 {
    BANNER_PITCH * crate::scale::ui_scale()
}

#[cfg(test)]
mod reveal_tests {
    // No `use super::*` — see version.rs for why.
    use super::{reveal_height, row_on_screen};

    /// The veil is exactly the row at rest, and the spring's overshoot
    /// never shows more than the row or less than nothing.
    #[test]
    fn the_veil_is_the_row_times_the_reveal_within_its_ends() {
        assert_eq!(reveal_height(1.0, Some(140.0)), Some(140.0));
        assert_eq!(reveal_height(0.0, Some(140.0)), Some(0.0));
        assert_eq!(reveal_height(0.5, Some(140.0)), Some(70.0));
        assert_eq!(
            reveal_height(1.04, Some(140.0)),
            Some(140.0),
            "an overshoot past open shows the row, not more than it"
        );
        assert_eq!(
            reveal_height(-0.03, Some(140.0)),
            Some(0.0),
            "an overshoot past closed shows nothing"
        );
        assert_eq!(
            reveal_height(1.0, None),
            None,
            "an unmeasured row is not squeezed: the first paint measures it"
        );
    }

    /// The row is built while the folder is open or moving; a folder that
    /// has fully closed builds none, so the next open replays the tiles.
    #[test]
    fn the_row_leaves_the_tree_only_once_the_folder_has_closed() {
        assert!(row_on_screen(1.0, false), "open at rest");
        assert!(row_on_screen(0.6, true), "closing: still travelling");
        assert!(row_on_screen(0.3, false), "opening: still travelling");
        assert!(row_on_screen(0.002, true), "just short of closed");
        assert!(!row_on_screen(0.0, true), "closed at rest");
        assert!(!row_on_screen(-0.02, true), "closed, overshooting");
        assert!(row_on_screen(0.0, false), "open asks for 0: still on screen");
    }
}

#[cfg(test)]
mod travel_tests {
    // No `use super::*` — see version.rs for why.
    use super::{Travel, anchor, back_opacity, content_opacity, dialog_surface, mix, travel_shade, window_at, window_shadow};
    use gpui_kit_material::tokens::elevation;
    use gpui_kit::{Bounds, IntoElement, Pixels, Rgba, div, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    /// The scrim is the travel's: none while the window is the control, all
    /// of it under the popup at rest, and ahead of the window in between —
    /// three quarters of the dim is gone by half the travel, so the page
    /// reads again while the window is still shrinking. The bounce past
    /// either end stays on that end.
    #[test]
    fn the_scrim_follows_the_travel() {
        assert_eq!(travel_shade(0.0), 0.0);
        assert_eq!(travel_shade(1.0), 1.0);
        assert_eq!(travel_shade(-0.2), 0.0, "past the control on the bounce: none");
        assert_eq!(travel_shade(1.15), 1.0, "past the popup on the bounce: all");
        let mut last = 0.0;
        for step in 1..10 {
            let at = step as f32 / 10.0;
            let shade = travel_shade(at);
            assert!(shade > last, "the scrim deepens all the way: {at} -> {shade}");
            assert!(shade < at, "ahead of the window: {at} -> {shade}");
            last = shade;
        }
        assert_eq!(travel_shade(0.5), 0.25);
    }

    /// Each edge and the corner are `a + (b - a) · u`, and a raw spring
    /// value past 1 grows the window past the popup — the bounce.
    #[test]
    fn the_window_follows_the_spring_raw() {
        let (pill, popup) = (
            rect(500.0, 20.0, 200.0, 40.0),
            rect(400.0, 200.0, 400.0, 300.0),
        );
        let start = window_at(pill, popup, 18.0, 28.0, 0.0);
        assert_eq!(
            (start.x, start.y, start.w, start.h, start.radius),
            (500.0, 20.0, 200.0, 40.0, 18.0)
        );
        let end = window_at(pill, popup, 18.0, 28.0, 1.0);
        assert_eq!(
            (end.x, end.y, end.w, end.h, end.radius),
            (400.0, 200.0, 400.0, 300.0, 28.0)
        );
        let half = window_at(pill, popup, 18.0, 28.0, 0.5);
        assert_eq!(
            (half.x, half.y, half.w, half.h),
            (450.0, 110.0, 300.0, 170.0)
        );
        let past = window_at(pill, popup, 18.0, 28.0, 1.1);
        assert!(
            past.w > 400.0 && past.h > 300.0,
            "the bounce grows past the popup: {:?}",
            past
        );
        // Below 0 nothing goes negative.
        let under = window_at(pill, popup, 18.0, 28.0, -1.0);
        assert_eq!((under.w, under.h, under.radius), (200.0, 40.0, 18.0));
    }

    /// The content is anchored to the side the origin is on, and centred
    /// where the origin lies on the popup's axis.
    #[test]
    fn the_content_is_anchored_toward_its_origin() {
        let popup = rect(400.0, 200.0, 400.0, 300.0);
        // The pill: above the popup, on its axis → centred, top.
        assert_eq!(anchor(rect(500.0, 20.0, 200.0, 40.0), popup), (0.5, 0.0));
        // The icon preview: left of the popup and below its middle → left, bottom.
        assert_eq!(anchor(rect(100.0, 450.0, 72.0, 72.0), popup), (0.0, 1.0));
        // A button at the popup's top-right → right, top.
        assert_eq!(anchor(rect(900.0, 100.0, 80.0, 40.0), popup), (1.0, 0.0));
        // Create instance around the picker's place → centred both ways.
        assert_eq!(anchor(rect(380.0, 150.0, 440.0, 400.0), popup), (0.5, 0.5));
    }

    /// The popup's content shows only as the window lands, and is gone
    /// again before the window returns to the origin.
    #[test]
    fn the_content_shows_only_as_the_window_lands() {
        assert_eq!(content_opacity(0.0), 0.0, "the window is still the control");
        assert_eq!(content_opacity(0.5), 0.0, "never while the window is smaller than the popup");
        assert_eq!(content_opacity(0.96), 0.0);
        assert!(content_opacity(0.98) > 0.49 && content_opacity(0.98) < 0.51);
        assert_eq!(content_opacity(1.0), 1.0, "all of it at rest");
        assert_eq!(content_opacity(1.1), 1.0, "the bounce changes nothing");

        assert_eq!(
            back_opacity(0.0),
            1.0,
            "at the origin the window is the control"
        );
        assert_eq!(back_opacity(0.6), 1.0);
        assert!(back_opacity(0.75) > 0.49 && back_opacity(0.75) < 0.51);
        assert_eq!(back_opacity(0.9), 0.0, "the window has left the origin");
        assert_eq!(back_opacity(1.0), 0.0);
    }

    /// The window's colour is the origin's at 0 and the popup's at 1, each
    /// channel on its own, and never leaves the two.
    #[test]
    fn the_window_takes_the_colours_of_both_ends() {
        let origin = Rgba { r: 0.9, g: 0.8, b: 0.2, a: 1.0 };
        let popup = Rgba { r: 0.1, g: 0.2, b: 0.4, a: 0.5 };
        assert!((mix(origin, popup, 0.0).r - 0.9).abs() < 1e-6, "the origin's at 0");
        assert!((mix(origin, popup, 1.0).b - 0.4).abs() < 1e-6, "the popup's at 1");
        let half = mix(origin, popup, 0.5);
        assert!((half.r - 0.5).abs() < 1e-5 && (half.g - 0.5).abs() < 1e-5, "{half:?}");
        assert!((half.b - 0.3).abs() < 1e-5 && (half.a - 0.75).abs() < 1e-5, "{half:?}");
        // A raw spring value past either end stays on the colour there.
        assert!((mix(origin, popup, 1.1).b - 0.4).abs() < 1e-6);
        assert!((mix(origin, popup, -0.2).r - 0.9).abs() < 1e-6);
    }

    /// A travel's window is a kit dialog's surface at the popup — the
    /// dialog's colour and the shadow it rests in — unless the popup says
    /// otherwise. The bounce grows the window past the popup, and the margin
    /// that shows must be the popup's own colour.
    #[test]
    fn the_window_is_the_kit_dialog_at_the_popup_unless_told_otherwise() {
        let (ink, shadow) = dialog_surface();
        let (from, to) = (rect(0.0, 0.0, 80.0, 40.0), rect(400.0, 200.0, 400.0, 300.0));
        let travel = Travel::new(from, to, 20.0, 28.0, div().into_any_element());
        assert_eq!(travel.ink_from, ink, "a dialog's own window starts in its colour too");
        assert_eq!(travel.ink_to, ink);
        assert_eq!(travel.elevation.len(), shadow.len());
        assert!(!travel.elevation.is_empty(), "a kit dialog rests at level 3, which paints a shadow");

        let card = Rgba { r: 0.2, g: 0.3, b: 0.4, a: 1.0 };
        let flat = Travel::new(from, to, 20.0, 28.0, div().into_any_element())
            .ink(ink, card)
            .elevation(Vec::new());
        assert_eq!(flat.ink_from, ink);
        assert_eq!(flat.ink_to, card, "another surface gives its own colour");
        assert!(flat.elevation.is_empty(), "and the shadow it rests in: a filled card's is none");
    }

    /// The window paints the popup's shadow — the kit dialog's level 3 —
    /// and it comes in with the popup's content: none until the window has
    /// all but landed, all of it at rest, and the bounce changes nothing. A
    /// popup that rests flat paints none at any point of the way.
    #[test]
    fn the_window_carries_the_popup_shadow() {
        let full = elevation::level3();
        assert_eq!(full.len(), 2, "the kit dialog's two layers");
        let alpha = |u: f32| window_shadow(&full, u)[0].color.a;
        assert_eq!(window_shadow(&full, 0.5).len(), 2, "the layers stay, so nothing pops at either end");
        assert_eq!(alpha(0.0), 0.0, "the window is still the control");
        assert_eq!(alpha(0.5), 0.0, "none while the popup's content is hidden");
        assert_eq!(alpha(0.96), 0.0);
        let half = alpha(0.98);
        assert!(half > 0.49 * full[0].color.a && half < 0.51 * full[0].color.a, "{half}");
        assert_eq!(alpha(1.0), full[0].color.a, "at rest it is the kit dialog's own");
        assert_eq!(alpha(-0.2), 0.0, "past the control on the bounce: none");
        assert_eq!(alpha(1.15), full[0].color.a, "past the popup on the bounce: all");
        let mut last = 0.0;
        for step in 0..=20 {
            let at = 0.96 + step as f32 / 500.0;
            let a = alpha(at);
            assert!(a >= last, "never less as the window lands: {at} -> {a}");
            last = a;
        }
        let geometry = |shadows: &[gpui_kit::BoxShadow]| {
            shadows.iter().map(|s| (s.offset.y, s.blur_radius, s.spread_radius)).collect::<Vec<_>>()
        };
        assert_eq!(geometry(&window_shadow(&full, 0.5)), geometry(&full), "only the alpha travels");
        assert!(window_shadow(&elevation::level0(), 1.0).is_empty(), "a flat popup: no shadow at rest");
    }
}

#[cfg(test)]
mod preparing_phase_tests {
    // No `use super::*` — see version.rs for why.
    use super::{PreparePhase, PreparingState};
    use crate::javaclient::set_reduce_motion;

    /// Sample `state` on 16 ms frames for two seconds from `from_ms`, by
    /// which either travel is at rest. The spring is analytical, so a frame
    /// sampled twice is not moved twice.
    fn settled_travel(state: &mut PreparingState, from_ms: f64) {
        for t in 0..120 {
            state.settle(from_ms + f64::from(t) * 16.0);
        }
    }

    /// "Download in background" sinks a running flow's dialog into the
    /// pill: it stays mounted while it travels and is gone once it has
    /// landed; a click on the pill brings it back out the same way; a flow
    /// that has stopped leaves at once. The sink leaves with a push
    /// (`M3Motion::depart`): its first frame already covers a sixth of the
    /// way, where a spring easing out of rest covers 4 % — moving at once,
    /// not in a lurch.
    #[test]
    fn the_dialog_sinks_into_the_pill_and_rises_out_of_it() {
        set_reduce_motion(false);
        let mut state = PreparingState::new();
        state.reset(super::PrepareFlow::Vanilla, None, "1.21".into(), String::new());
        assert!(state.open && state.phase == PreparePhase::Open);
        assert_eq!(state.travel(), 1.0, "at rest the window is the dialog's");

        state.sink(1_000.0);
        assert!(state.open, "mounted while it sinks");
        assert_eq!(state.phase, PreparePhase::Sinking);
        assert!(state.settle(1_016.0), "travelling on the first frame");
        // `travel()` is 0 at the pill and 1 at the dialog, so the way gone
        // from the dialog is its complement.
        let gone = 1.0 - state.travel();
        assert!(gone > 0.1, "leaves the dialog at once: {}", gone);
        assert!(gone < 0.3, "and not in a lurch: {}", gone);
        settled_travel(&mut state, 1_000.0);
        assert_eq!(state.phase, PreparePhase::Background);
        assert!(!state.open, "gone once it is in the pill");
        assert!(state.travel().abs() < 0.001, "at the pill: {}", state.travel());

        // A second sink while it is already in the pill starts nothing new.
        state.sink(3_000.0);
        assert_eq!(state.phase, PreparePhase::Background);

        state.rise(3_000.0);
        assert!(state.open && state.phase == PreparePhase::Rising);
        assert!(state.settle(3_016.0), "travelling on the first frame");
        settled_travel(&mut state, 3_000.0);
        assert_eq!(state.phase, PreparePhase::Open);
        assert!(state.open, "back at rest, mounted");
        assert!((state.travel() - 1.0).abs() < 0.001, "at the dialog again");

        state.leave();
        assert!(!state.open && state.phase == PreparePhase::Background);
        set_reduce_motion(false);
    }
}
