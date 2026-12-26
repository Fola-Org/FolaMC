//! The FolaMC updater — the small progress dialog that swaps a running
//! install for the next release.
//!
//! The launcher writes an `update.info` hand-off file next to this binary
//! (its own folder = the install folder) and starts it right before
//! quitting. This dialog then reads the file, resolves the target release
//! on its channel's release page (FolaAssets on Release, FolaAssets-BETA
//! on Beta — full releases only), downloads it and replaces the install —
//! painting FolaMC's own M3E wavy progressbar the whole way:
//!
//! ```text
//! Updating — Beta
//! 0.1.1 -> 0.1.2
//! Beta channel — github.com/Fola-Org/FolaAssets-BETA
//! ─────────────────────────  %  (byte / target byte)
//! ```

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;
use folamc_ui_kit::gui::progress::m3e_linear_indicator;
use folamc_ui_kit::gui::role_icon;
use folamc_ui_kit::gui::widgets::m3_type;
use launcher_core::update::UpdateInfo;

mod assets;
mod pipeline;

/// The dialog's logical size — compact, like a system update popup (the
/// header's title, version and source lines, the bar, the counters, and a
/// two-line failure card fit without scrolling).
const WINDOW_W: f32 = 440.0;
const WINDOW_H: f32 = 264.0;

/// How long after boot the dialog keeps requesting frames on its own —
/// the header's entrance animations (the source line's slide-in) must
/// finish even when the pipeline fails on its first step.
const ENTER_MS: f64 = 650.0;

/// The what-where of the run, read once at boot.
struct Boot {
    install_dir: PathBuf,
    info: UpdateInfo,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    // `updater [--dir <install folder>]` — the default is the real install
    // folder: when THIS updater runs as an AppImage, `current_exe()` is the
    // read-only squashfs mount (`/tmp/.mount_…`), so the AppImage
    // runtime's APPIMAGE variable (the .appimage file's own path) points
    // the way — its parent is where the launcher wrote update.info. A
    // plain updater binary (the zip layout) lives in the install itself,
    // so its own folder is the fallback.
    let mut install_dir = launcher_core::update::install_dir().ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--dir" {
            if let Some(dir) = args.next() {
                install_dir = Some(PathBuf::from(dir));
            }
        }
    }
    let Some(install_dir) = install_dir else {
        anyhow::bail!("could not resolve the install folder (run the updater from the install)");
    };

    let info = launcher_core::update::read_update_info(&install_dir)?;
    tracing::info!(
        "FolaMC updater: {} ({}) -> {} ({}) — the {} channel, read from {} (installed in {})",
        info.curr_version,
        info.curr_version_id,
        info.update_version,
        info.update_version_id,
        info.channel.label(),
        info.channel.repo(),
        install_dir.display()
    );

    let boot = Boot { install_dir, info };

    gpui_kit::application()
        .with_assets(assets::UpdaterAssets::new())
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            assets::register_fonts(cx);

            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(
                            None,
                            gpui_kit::size(gpui_kit::px(WINDOW_W), gpui_kit::px(WINDOW_H)),
                            cx,
                        ),
                    )),
                    window_min_size: Some(gpui_kit::size(
                        gpui_kit::px(WINDOW_W),
                        gpui_kit::px(WINDOW_H),
                    )),
                    is_resizable: false,
                    titlebar: Some(gpui_kit::TitlebarOptions {
                        title: Some("FolaMC Updater".into()),
                        ..Default::default()
                    }),
                    app_id: Some("org.fola.folamc.updater".into()),
                    ..Default::default()
                },
                cx,
                move |_window, cx| {
                    cx.new(|cx| {
                        UpdaterView::new(
                            boot.install_dir.clone(),
                            boot.info.clone(),
                            cx,
                        )
                    })
                },
            )
            .expect("failed to open the updater window");
        });

    Ok(())
}

/// The dialog's state: the shared pipeline progress + the clock.
struct UpdaterView {
    install_dir: PathBuf,
    info: UpdateInfo,
    progress: pipeline::SharedProgress,
    started: bool,
    done_ms: Option<f64>,
    start_time: Instant,
    /// Set once the relaunch fired after Done.
    relaunched: bool,
}

impl UpdaterView {
    fn new(install_dir: PathBuf, info: UpdateInfo, _cx: &mut Context<Self>) -> Self {
        let progress: pipeline::SharedProgress = Arc::new(Mutex::new(pipeline::UpdateProgress {
            phase: pipeline::Phase::Resolving,
            done: 0,
            total: 0,
            error: None,
        }));
        Self {
            install_dir,
            info,
            progress,
            started: false,
            done_ms: None,
            start_time: Instant::now(),
            relaunched: false,
        }
    }

    fn now_ms(&self) -> f64 {
        self.start_time.elapsed().as_secs_f64() * 1000.0
    }

    /// Poll the pipeline: start it on the first frame, keep the frame loop
    /// alive while it runs, and after Done linger briefly (the full bar is
    /// actually seen), relaunch FolaMC and quit. A failure inside the
    /// entrance window keeps the frames coming until the header's
    /// animations have landed — the error card then appears on a settled
    /// dialog instead of cutting the slide-in short.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.started {
            self.started = true;
            let progress = self.progress.clone();
            let install_dir = self.install_dir.clone();
            let info = self.info.clone();
            std::thread::spawn(move || {
                if let Err(e) = pipeline::run(&install_dir, &info, progress) {
                    // The shared state already carries Failed + the message.
                    let _ = e;
                }
            });
            return true;
        }
        let snapshot = self.progress.lock().unwrap().phase;
        match snapshot {
            pipeline::Phase::Done => {
                if !self.relaunched {
                    self.relaunched = true;
                    if let Err(e) = pipeline::relaunch_launcher(&self.install_dir) {
                        tracing::warn!("restarting FolaMC: {e:#}");
                    }
                }
                let now = self.now_ms();
                let since = self.done_ms.get_or_insert(now);
                if now - *since > 1200.0 {
                    cx.quit();
                    return false;
                }
                true
            }
            pipeline::Phase::Failed => self.now_ms() < ENTER_MS,
            _ => true,
        }
    }
}

impl Render for UpdaterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tick(cx) {
            _window.request_animation_frame();
            cx.notify();
        }

        let state = self.progress.lock().unwrap().clone();
        let from = self.info.curr_version.clone();
        let to = self.info.update_version.clone();
        let channel = self.info.channel;
        let now_ms = self.now_ms();

        // The fraction: indeterminate while resolving (the bar runs as a
        // flat traveller), the byte ratio while downloading, pinned to 1.0
        // once the swap finished.
        let fraction = match state.phase {
            pipeline::Phase::Resolving => 0.0,
            pipeline::Phase::Downloading if state.total > 0 => {
                (state.done as f32 / state.total as f32).clamp(0.0, 1.0)
            }
            _ => 1.0,
        };

        // "— % (byte / target byte)" — the counters line the spec pins.
        let counters = match state.phase {
            pipeline::Phase::Resolving => {
                format!("Reading the {} releases…", channel.repo_name())
            }
            pipeline::Phase::Downloading if state.total > 0 => format!(
                "{}% ({} / {} bytes)",
                (fraction * 100.0).round() as u32,
                state.done,
                state.total
            ),
            pipeline::Phase::Downloading => format!("{} bytes", state.done),
            pipeline::Phase::Replacing => "Replacing the files…".to_string(),
            pipeline::Phase::Done => "100% — FolaMC is restarting…".to_string(),
            pipeline::Phase::Failed => "The update failed.".to_string(),
        };

        // The source line slides in from the right and settles under the
        // version line when the dialog opens (the expressive fast spatial
        // curve; `ENTER_MS` keeps the frames coming for it even when the
        // pipeline fails at once).
        let source_token = folamc_ui_kit::xml::motion::EXPRESSIVE_FAST_SPATIAL;
        let source_anim = gpui_kit::Animation::new(std::time::Duration::from_millis(
            source_token.duration_ms,
        ))
        .with_easing(folamc_ui_kit::xml::motion::easing(source_token));

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE))
            .px(px(24.0))
            .py(px(20.0))
            .gap(px(10.0))
            // "top left of screen will say Updating with detail (your
            // version) -> (target version)".
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        m3_type(div(), TypeRole::TitleMedium)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child(if channel.is_beta() {
                                "Updating — Beta"
                            } else {
                                "Updating"
                            }),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodyMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("{from} -> {to}")),
                    )
                    .child(
                        div()
                            .id("updater-source")
                            .with_animation(
                                "updater-source-enter",
                                source_anim,
                                move |el, delta| {
                                    let t = delta.clamp(0.0, 1.0);
                                    el.opacity(t).ml(px(28.0 * (1.0 - t)))
                                },
                            )
                            .child(
                                m3_type(div(), TypeRole::BodySmall)
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(format!(
                                        "{} channel — github.com/{}",
                                        channel.label(),
                                        channel.repo()
                                    )),
                            ),
                    ),
            )
            // The wavy M3E progressbar (the spec's amplitude profile:
            // flat to 10%, waving mid-progress, straight from 95%).
            .child(m3e_linear_indicator(now_ms, fraction, true))
            .child(
                m3_type(div(), TypeRole::LabelMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(counters),
            )
            // The failure card (the updater never dead-ends silently).
            .when(state.phase == pipeline::Phase::Failed, |el| {
                el.child(
                    div()
                        .w_full()
                        .rounded(px(12.0))
                        .bg(color(ColorRole::ERROR_CONTAINER))
                        .p(px(10.0))
                        .child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                                .child(
                                    state
                                        .error
                                        .clone()
                                        .unwrap_or_else(|| "The update failed.".into()),
                                ),
                        ),
                )
            })
            .when(state.phase == pipeline::Phase::Done, |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(role_icon(
                            "check_circle",
                            18.0,
                            ColorRole::PRIMARY,
                        ))
                        .child(
                            m3_type(div(), TypeRole::BodyMedium)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child("FolaMC updated — starting the launcher…"),
                        ),
                )
            })
    }
}
