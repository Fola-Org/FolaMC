//! The launch pipeline's UI side: the "Launching Minecraft" popup, the
//! running game processes with their live console streams, and the
//! instance's visual `<instancename>.json` editor.
//!
//! The flow (the spec the Play button implements):
//!
//! 1. **Load** the instance's `<instancename>.json` (the launcher writes
//!    the defaults the first time; after that the file is the user's).
//! 2. **Check the connection**. Online → the active Microsoft account's
//!    token is refreshed before launch. Offline → the offline flow: with
//!    no signed-in account the launch cancels; with a Microsoft account
//!    the user may create an offline profile for this session and play.
//! 3. **Start** the client jar with the instance folder as its home and
//!    switch to the Console tab — the game's output streams there live.

use crate::scale::sx;
use gpui_kit::component::input::InputState;
use gpui_kit::PathPromptOptions;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::*;
use crate::launcher::java::assets::ProgressHandle;
use crate::launcher::java::launch::{self, LaunchProfile, LAUNCHER_ICON_PRESETS};
use super::dialogs::{
    dialog_rest_rect, install_travel, travel_fit_scale, travel_scaled, tracked_surface,
    RestingBounds,
};
use super::preparing::fading;
use super::update_popup::PopupMotion;

/// The console keeps at most this many lines per running game.
const CONSOLE_LINE_CAP: usize = 1000;
/// How many lines the console tab paints.
pub(super) const CONSOLE_VISIBLE: usize = 200;

fn empty_profile() -> LaunchProfile {
    LaunchProfile {
        icon: String::new(),
        name: String::new(),
        client_jar_file: String::new(),
        index: String::new(),
        lwjgl: String::new(),
        log: String::new(),
        modloader: None,
        modloader_version: None,
    }
}

/// A game's console: its last lines, and a count of every line ever
/// added. The count is what tells the client that the console on screen
/// has something new to show — the lines alone cannot: the ring drops its
/// oldest line once it is full, so its length stops changing.
#[derive(Default)]
pub(super) struct ConsoleLines {
    rows: Vec<String>,
    revision: u64,
}

impl ConsoleLines {
    /// The last `visible` lines, oldest first.
    pub(super) fn snapshot(&self, visible: usize) -> Vec<String> {
        self.rows[self.rows.len().saturating_sub(visible)..].to_vec()
    }

    /// How many lines were added so far.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }
}

/// Add a line to a game's console, dropping the oldest past the cap.
pub(super) fn push_capped(buf: &Arc<Mutex<ConsoleLines>>, line: impl Into<String>) {
    if let Ok(mut buf) = buf.lock() {
        buf.rows.push(line.into());
        let overflow = buf.rows.len().saturating_sub(CONSOLE_LINE_CAP);
        if overflow > 0 {
            buf.rows.drain(0..overflow);
        }
        buf.revision = buf.revision.wrapping_add(1);
    }
}

/// The game-output noise filter — the launch log's diet. The old clients
/// spew lines nobody acts on: jinput's permission failure for every
/// `/dev/input/eventN` device (a 17-line wall per launch on most Linux
/// boxes), the java.util.logging headers those come wrapped in, and the
/// blank separators around them — which buried the game's real output.
/// Lines are dropped verbatim, never rewritten; everything else (even
/// LWJGL's own INFO lines) streams as before.
fn console_noise(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed.contains("Failed to open device")
        || trimmed.contains("net.java.games.input.ControllerEnvironment")
}

// ─── A running game ─────────────────────────────────────────────────────────

/// One live game process, keyed by the instance's rel folder. The reader
/// threads append to `lines`; the UI tick polls `child` for exit.
#[derive(Clone)]
pub(super) struct LiveGame {
    pub rel: String,
    pub name: String,
    pub pid: u32,
    /// The child handle (`None` once it exited — the handle is dropped).
    pub child: Arc<Mutex<Option<std::process::Child>>>,
    /// The game's merged stdout + stderr (a capped ring that counts its
    /// lines).
    pub lines: Arc<Mutex<ConsoleLines>>,
    /// The pre-1.6 local MinecraftResources gateway this game runs with
    /// (`None` for every modern launch). Stopped when the game exits; the
    /// gateway's own idle timeout is the backstop if that is ever missed.
    pub gateway: Option<launcher_core::java::legacy_gateway::LegacyGateway>,
    /// What only a Rust game has.
    pub rust: Option<Arc<super::rust_console::RustGame>>,
}

impl LiveGame {
    pub(super) fn is_running(&self) -> bool {
        self.child
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }

    /// Drop the handle of a game that exited and say so in its console.
    /// Returns what the player should know about the end.
    fn poll_exit(&self) -> Option<String> {
        let mut child = self.child.lock().ok()?;
        let status = child.as_mut()?.try_wait().ok()??;
        if self.rust.as_ref().is_some_and(|game| !game.has_last_lines()) {
            return None;
        }
        *child = None;
        // The pre-1.6 sound gateway outlived its job — the game's boot was
        // the only phase that talked to the bucket.
        if let Some(gateway) = &self.gateway {
            gateway.stop();
        }
        let code = match status.code() {
            Some(code) => format!("code {code}"),
            None => "a signal".into(),
        };
        push_capped(&self.lines, format!("[FolaMC] The game exited ({code})."));
        tracing::info!("Game exited — {} (pid {}): {code}", self.name, self.pid);
        let message = self.rust.as_ref()?.exit_message(status.code())?;
        push_capped(&self.lines, format!("[FolaMC] {message}"));
        Some(message)
    }
}

// ─── The launching popup's state ────────────────────────────────────────────

/// The "Launching Minecraft" popup's site on the travel registry: the root
/// mounts its layer while the popup is asked for or on its way out.
pub(super) const LAUNCHING_DIALOG: &str = "java-launching-dialog";

/// One phase of the launch flow (the popup renders it as a step row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LaunchStep {
    /// Reading `<instancename>.json`.
    Profile,
    /// Probing connectivity.
    Connection,
    /// Refreshing the Microsoft token / resolving the offline profile.
    Account,
    /// Fetching the libraries and assets that are missing.
    Files,
    /// Spawning the game process.
    Starting,
}

impl LaunchStep {
    fn label(self) -> &'static str {
        match self {
            LaunchStep::Profile => "Read the launch profile",
            LaunchStep::Connection => "Check the connection",
            LaunchStep::Account => "Prepare the account",
            LaunchStep::Files => "Check the game files",
            LaunchStep::Starting => "Start the game",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            LaunchStep::Profile => "Reading the instance's own launch profile file",
            LaunchStep::Connection => "Deciding online / offline mode",
            LaunchStep::Account => "Refreshing the Microsoft token or switching offline",
            LaunchStep::Files => "Downloading the game files that are missing",
            LaunchStep::Starting => "Launching the client jar with this instance as its home",
        }
    }

    fn ordinal(self) -> usize {
        match self {
            LaunchStep::Profile => 0,
            LaunchStep::Connection => 1,
            LaunchStep::Account => 2,
            LaunchStep::Files => 3,
            LaunchStep::Starting => 4,
        }
    }
}

/// One launch as the "Launching Minecraft" popup shows it.
#[derive(Clone)]
pub(super) struct LaunchUi {
    /// The launch still works towards a game (false once it failed or
    /// waits for the offline prompt).
    pub running: bool,
    pub step: LaunchStep,
    /// The downloads of the [`LaunchStep::Files`] step.
    pub files: ProgressHandle,
    /// The profile step 1 loaded (kept for the offline prompt's continue).
    pub profile: Option<LaunchProfile>,
    pub error: Option<String>,
    /// Offline + Microsoft account → the create-offline-profile form.
    #[cfg(feature = "offline-login")]
    pub offline_prompt: bool,
    #[cfg(feature = "offline-login")]
    pub offline_input: Option<Entity<InputState>>,
}

impl LaunchUi {
    fn new() -> Self {
        Self {
            running: true,
            step: LaunchStep::Profile,
            files: ProgressHandle::new(),
            profile: None,
            error: None,
            #[cfg(feature = "offline-login")]
            offline_prompt: false,
            #[cfg(feature = "offline-login")]
            offline_input: None,
        }
    }
}

/// How a launch ended when nothing went wrong.
enum LaunchEnd {
    /// The game runs.
    Started,
    /// Offline with a Microsoft account: the popup asks for a player name.
    #[cfg(feature = "offline-login")]
    OfflinePrompt,
}

/// The launches by instance `rel`. Closing the popup only hides it: the
/// launch goes on, and Play brings the popup back instead of starting a
/// second one.
#[derive(Default)]
pub(super) struct Launches {
    by_rel: HashMap<String, LaunchUi>,
    shown: Option<String>,
    /// What the popup showed as it was closed: it stays mounted, fading,
    /// until its window has left (`JavaClientView::travel_mounted`).
    leaving: Option<LaunchUi>,
}

impl Launches {
    /// Show the popup of `rel`; true when a new launch has to run for it.
    pub(super) fn begin(&mut self, rel: &str) -> bool {
        self.close();
        self.leaving = None;
        self.shown = Some(rel.to_string());
        if self.by_rel.get(rel).is_some_and(|ui| ui.running) {
            return false;
        }
        self.by_rel.insert(rel.to_string(), LaunchUi::new());
        true
    }

    /// Continue the launch of `rel` that stopped at the offline prompt;
    /// false when it already continues.
    #[cfg(feature = "offline-login")]
    fn resume(&mut self, rel: &str) -> bool {
        match self.by_rel.get_mut(rel) {
            Some(ui) if !ui.running => {
                ui.running = true;
                ui.error = None;
                true
            }
            _ => false,
        }
    }

    /// The launch of `rel` is over. Returns the error when no popup shows it.
    fn end(&mut self, rel: &str, outcome: Result<LaunchEnd, String>) -> Option<String> {
        let shown = self.shown.as_deref() == Some(rel);
        match outcome {
            Ok(LaunchEnd::Started) => {
                self.by_rel.remove(rel);
                if shown {
                    self.shown = None;
                }
                None
            }
            #[cfg(feature = "offline-login")]
            Ok(LaunchEnd::OfflinePrompt) if !shown => {
                self.by_rel.remove(rel);
                Some("You are offline — press Play again to pick a player name.".into())
            }
            #[cfg(feature = "offline-login")]
            Ok(LaunchEnd::OfflinePrompt) => {
                if let Some(ui) = self.by_rel.get_mut(rel) {
                    ui.running = false;
                    ui.offline_prompt = true;
                }
                None
            }
            Err(error) if shown => {
                if let Some(ui) = self.by_rel.get_mut(rel) {
                    ui.running = false;
                    ui.error = Some(error);
                }
                None
            }
            Err(error) => {
                self.by_rel.remove(rel);
                Some(error)
            }
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    fn shown(&self) -> Option<&LaunchUi> {
        self.by_rel.get(self.shown.as_ref()?)
    }

    fn get_mut(&mut self, rel: &str) -> Option<&mut LaunchUi> {
        self.by_rel.get_mut(rel)
    }

    /// The popup's content while it is on its way out, after a close.
    fn leaving(&self) -> Option<&LaunchUi> {
        self.leaving.as_ref()
    }

    /// Hide the popup; only a launch that still runs is kept. What it showed
    /// is kept apart for its way out.
    fn close(&mut self) {
        if let Some(rel) = self.shown.take() {
            self.leaving = self.by_rel.get(&rel).cloned();
            if self.by_rel.get(&rel).is_some_and(|ui| !ui.running) {
                self.by_rel.remove(&rel);
            }
        }
    }
}

// ─── The visual profile editor's state ──────────────────────────────────────

/// The visual `<instancename>.json` editor: one row per field of the
/// profile file (icon, name, jar, index, LWJGL, log) — never a raw text
/// area.
pub(super) struct ProfileEditor {
    pub open: bool,
    pub rel: String,
    pub profile: LaunchProfile,
    pub name_input: Option<Entity<InputState>>,
    pub jar_input: Option<Entity<InputState>>,
    pub index_input: Option<Entity<InputState>>,
    pub lwjgl_input: Option<Entity<InputState>>,
    pub log_input: Option<Entity<InputState>>,
    /// The MODLOADER row: the selected loader label + its version field.
    pub loader: String,
    pub loader_input: Option<Entity<InputState>>,
    /// True while the loader's version menu is open.
    pub loader_menu_open: bool,
    /// The current ICON value (`launcher:N` or a file path).
    pub icon: String,
    /// A path picked by a Browse… action, waiting to be written into its
    /// input on the next render (the async picker has no Window; the
    /// render does).
    pub pending: Option<(&'static str, String)>,
    pub error: Option<String>,
    pub saving: bool,
    /// The Horizon version, for a Rust instance: it has no other fields than
    /// this, its icon and its name.
    pub rust_version: Option<String>,
    /// The dialog's way in and out (`PopupMotion`): mounted while `open`.
    pub motion: PopupMotion,
    /// The chevron the dialog grows out of, and shrinks back into: the Play
    /// split button's, as its menu's site last painted it. Opened another
    /// way, there is none and the dialog takes the plain entrance.
    pub origin: Option<Bounds<Pixels>>,
    /// The dialog's own rect, as its canvas last recorded it.
    pub rest_bounds: RestingBounds,
}

impl ProfileEditor {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            rel: String::new(),
            profile: empty_profile(),
            name_input: None,
            jar_input: None,
            index_input: None,
            lwjgl_input: None,
            log_input: None,
            loader: String::new(),
            loader_input: None,
            loader_menu_open: false,
            icon: String::new(),
            pending: None,
            error: None,
            saving: false,
            rust_version: None,
            motion: PopupMotion::default(),
            origin: None,
            rest_bounds: Arc::default(),
        }
    }

    /// The editor leaves at once — a save — its travel forgotten: nothing
    /// travels back into the chevron, and the next opening grows out of it
    /// again.
    pub(super) fn leave(&mut self) {
        self.open = false;
        self.motion = PopupMotion::default();
    }
}

// ─── The launch flow ────────────────────────────────────────────────────────

impl JavaClientView {
    /// Play: run the launch pipeline for the open instance's `rel`.
    pub(super) fn start_launch(&mut self, rel: &str, cx: &mut Context<Self>) {
        if self.engine == Engine::Rust {
            self.start_rust_job(super::rust_job::JobKind::Play, rel, cx);
            return;
        }
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        if let Some(live) = self.live_games.get(rel) {
            if live.is_running() {
                self.set_notice(
                    format!(
                        "{} is already running — its console is on the Console tab.",
                        live.name
                    ),
                    true,
                    cx,
                );
                return;
            }
        }
        // Do not launch an instance whose preparation is still streaming;
        // re-open its progress dialog instead (or point at the pill).
        if self.dialogs.preparing.running {
            if self.dialogs.preparing.rel_dir.as_deref() == Some(rel) {
                // Out of the top bar's pill if that is where it was.
                self.dialogs.preparing.rise(self.now_ms());
                cx.notify();
            } else {
                self.set_notice(
                    "A preparation is still running — check the progress pill in the top bar.",
                    true,
                    cx,
                );
            }
            return;
        }
        let cfg = det.cfg.clone();
        cx.notify();
        let started = self.launches.begin(rel);
        // The popup fades in on the spring: no button's rect is recorded
        // for it, so it has nothing to grow out of (the Play split button
        // keeps only its chevron's rect, for the menu).
        self.travel_open(LAUNCHING_DIALOG, 20.0, ColorRole::SURFACE, None, cx);
        if !started {
            return;
        }

        let rel = rel.to_string();
        cx.spawn(async move |this, cx| {
            let outcome = Self::run_launch(&this, &rel, cfg, cx).await;
            let _ = this.update(cx, |this, cx| this.end_launch(&rel, outcome, cx));
        })
        .detach();
    }

    /// Every launch ends here, whatever came of it.
    fn end_launch(
        &mut self,
        rel: &str,
        outcome: Result<LaunchEnd, String>,
        cx: &mut Context<Self>,
    ) {
        let was_open = self.launches.is_open();
        if let Some(error) = self.launches.end(rel, outcome) {
            self.set_notice(format!("{rel} could not start: {error}"), true, cx);
        }
        if was_open && !self.launches.is_open() {
            // The game is up: the popup leaves at once, nothing fades.
            self.travel_drop(LAUNCHING_DIALOG);
        }
        cx.notify();
    }

    /// Close the popup — Cancel, Escape, the close icon or the scrim: it
    /// fades out on the spring. The launch goes on; Play brings the popup
    /// back instead of starting a second one.
    pub(super) fn close_launching_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.launches.is_open() {
            return;
        }
        self.launches.close();
        self.travel_close(LAUNCHING_DIALOG, cx);
    }

    fn set_launch_step(this: &WeakEntity<Self>, rel: &str, step: LaunchStep, cx: &mut AsyncApp) {
        let _ = this.update(cx, |this, cx| {
            if let Some(ui) = this.launches.get_mut(rel) {
                ui.step = step;
            }
            cx.notify();
        });
    }

    /// The launch itself, up to the running game.
    async fn run_launch(
        this: &WeakEntity<Self>,
        rel: &str,
        cfg: InstanceConfig,
        cx: &mut AsyncApp,
    ) -> Result<LaunchEnd, String> {
        // ── Step 1: read (or initialise) the launch profile.
        let rel_for_profile = rel.to_string();
        let cfg_for_profile = cfg.clone();
        let profile = cx
            .background_executor()
            .spawn(async move {
                let dir = crate::launcher::config::java_instances_dir()?.join(&rel_for_profile);
                launch::load_or_init_profile(&dir, &cfg_for_profile)
            })
            .await
            .map_err(|e| format!("Could not read the launch profile: {e:#}"))?;
        let _ = this.update(cx, |this, _| {
            if let Some(ui) = this.launches.get_mut(rel) {
                ui.profile = Some(profile.clone());
            }
        });

        // ── Step 2: connectivity.
        Self::set_launch_step(this, rel, LaunchStep::Connection, cx);
        let online = cx
            .background_executor()
            .spawn(async move { launch::internet_online() })
            .await;

        // ── Step 3: the account.
        Self::set_launch_step(this, rel, LaunchStep::Account, cx);
        let account = if online {
            // Microsoft tokens expire hourly — a refresh before launch
            // keeps the session valid.
            cx.background_executor()
                .spawn(async move { launch::refresh_active_account_blocking() })
                .await
                .map_err(|e| e.to_string())?
        } else {
            // No signed-in account → cancel. A Microsoft account → offer
            // creating an offline profile for this session (opt-in
            // `offline-login` only; without it, reject it instead of
            // silently launching it as a legacy session). An existing
            // offline / Ely.By account plays as-is.
            match crate::launcher::data::active_account_kind() {
                #[cfg(feature = "offline-login")]
                Some("microsoft") => return Ok(LaunchEnd::OfflinePrompt),
                #[cfg(not(feature = "offline-login"))]
                Some("microsoft") => {
                    return Err("You are offline and offline profiles are not enabled in this build — the launch was cancelled.".into());
                }
                Some(_) => launch::active_launch_account(true).ok_or(
                    "You are offline and no account is signed in — the launch was cancelled.",
                )?,
                None => {
                    return Err("You are offline and not logged in with a Microsoft account — the launch was cancelled.".into());
                }
            }
        };
        Self::finish_launch(this, rel, cfg, profile, account, cx).await
    }

    /// The offline prompt's "Play offline" — create the offline profile
    /// and continue the flow with it.
    #[cfg(feature = "offline-login")]
    pub(super) fn confirm_offline_launch(&mut self, cx: &mut Context<Self>) {
        let Some(rel) = self.launches.shown.clone() else {
            return;
        };
        let Some(ui) = self.launches.shown() else {
            return;
        };
        let name = ui
            .offline_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let Some(profile) = ui.profile.clone() else {
            return;
        };
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        if !self.launches.resume(&rel) {
            return;
        }
        let cfg = det.cfg.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { launch::offline_account_named(&name) })
                .await;
            let outcome = match result {
                Ok(account) => Self::finish_launch(&this, &rel, cfg, profile, account, cx).await,
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| this.end_launch(&rel, outcome, cx));
        })
        .detach();
    }

    /// The steps shared by the online and offline branches: fetch missing
    /// game files, build the plan, spawn the game with the instance folder as its home, and
    /// hand the process to the live console.
    async fn finish_launch(
        this: &WeakEntity<Self>,
        rel: &str,
        cfg: InstanceConfig,
        profile: LaunchProfile,
        account: launch::LaunchAccount,
        cx: &mut AsyncApp,
    ) -> Result<LaunchEnd, String> {
        // Launch-time self-heal: a quick check when everything is already
        // on disk; missing libraries and assets download here.
        Self::set_launch_step(this, rel, LaunchStep::Files, cx);
        let files = this
            .update(cx, |this, _| {
                this.launches.get_mut(rel).map(|ui| ui.files.clone())
            })
            .ok()
            .flatten()
            .unwrap_or_default();
        let cfg_for_files = cfg.clone();
        let files_warning = cx
            .background_executor()
            .spawn(async move { launch::ensure_launch_dependencies(&cfg_for_files, &files) })
            .await;

        Self::set_launch_step(this, rel, LaunchStep::Starting, cx);
        let rel_for_spawn = rel.to_string();
        let cfg_for_spawn = cfg.clone();
        let profile_for_spawn = profile.clone();
        let spawn_result = cx
            .background_executor()
            .spawn(async move {
                let dir = crate::launcher::config::java_instances_dir()?.join(&rel_for_spawn);
                let settings = crate::launcher::data::load_settings().unwrap_or_default();
                let plan = launch::build_launch_plan(
                    &dir,
                    &cfg_for_spawn,
                    &profile_for_spawn,
                    &account,
                    &settings.java,
                )?;
                let wrapper = launch::launch_wrapper(&settings.java);
                let mut child = launch::spawn_game(&plan, wrapper.as_deref())?;
                let pid = child.id();
                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                anyhow::Ok((plan, child, pid, stdout, stderr, wrapper))
            })
            .await;

        let (plan, child, pid, stdout, stderr, wrapper) = match spawn_result {
            Ok(spawned) => spawned,
            Err(e) => {
                tracing::error!("Game launch failed — {} ({} {}): {e:#}", profile.name, cfg.loader, cfg.game_version);
                return Err(format!("{e:#}"));
            }
        };
        // The launch, for the log: what started, and — in detail — exactly
        // how, minus the session token.
        tracing::info!(
            "Game launched — {} ({} {}, {}) — pid {}",
            profile.name,
            cfg.loader,
            cfg.game_version,
            rel,
            pid
        );
        tracing::debug!("Java: {}", plan.java_exe.display());
        tracing::debug!("Command line: {}", launch::redacted_command_line(&plan, wrapper.as_deref()));
        if let Some(warning) = &files_warning {
            tracing::warn!("{} — {warning}", profile.name);
        }

        // The console's shared line buffer + the reader threads that fill
        // it (the game's stdout and stderr, merged, capped, noise-filtered).
        let lines = Arc::new(Mutex::new(ConsoleLines::default()));
        push_capped(
            &lines,
            format!(
                "[FolaMC] Launching {} — {} {}",
                profile.name, cfg.loader, cfg.game_version
            ),
        );
        push_capped(
            &lines,
            format!("[FolaMC] Java: {}", plan.java_exe.to_string_lossy()),
        );
        // The compact launch summary — the old full command line was a
        // classpath wall that also printed the session token.
        push_capped(&lines, format!("[FolaMC] {}", launch::plan_summary(&plan)));
        if let Some(warning) = &files_warning {
            push_capped(&lines, format!("[FolaMC] {warning}"));
        }
        if let Some(stdout) = stdout {
            let sink = Arc::clone(&lines);
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if !console_noise(&line) {
                        push_capped(&sink, line);
                    }
                }
            });
        }
        if let Some(stderr) = stderr {
            let sink = Arc::clone(&lines);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !console_noise(&line) {
                        push_capped(&sink, line);
                    }
                }
            });
        }

        let live_name = profile.name.clone();
        let live_gateway = plan.legacy_gateway.clone();
        let _ = this.update(cx, |this, cx| {
            this.live_games.of_mut(Engine::Java).insert(
                rel.to_string(),
                LiveGame {
                    rel: rel.to_string(),
                    name: live_name.clone(),
                    pid,
                    child: Arc::new(Mutex::new(Some(child))),
                    lines: Arc::clone(&lines),
                    gateway: live_gateway,
                    rust: None,
                },
            );
            // The spec: switch to the Console tab — the game's output
            // shows there, live.
            this.show_console_of(Engine::Java, rel, cx);
            this.set_notice(
                format!(
                    "{} is starting — its output streams on the Console tab.",
                    live_name
                ),
                false,
                cx,
            );
            if let Some(warning) = files_warning {
                this.set_notice(format!("{live_name}: {warning}"), true, cx);
            }
            cx.notify();
        });
        Ok(LaunchEnd::Started)
    }

    /// Kill a running game (the console's Stop button).
    pub(super) fn stop_live_game(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(live) = self.live_games.get(rel).cloned() else {
            return;
        };
        if let Some(game) = &live.rust {
            game.set_stopped();
        }
        if let Ok(mut guard) = live.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
            }
        }
        // A killed game never reaches the exit poll — release its sound
        // gateway here too.
        if let Some(gateway) = &live.gateway {
            gateway.stop();
        }
        self.set_notice(format!("Stopping {}…", live.name), false, cx);
        cx.notify();
    }

    /// Poll the running games each frame (try_wait is non-blocking):
    /// exited processes get their exit line + dropped handle. Returns
    /// Look at the running games of both engines: a game that exited drops
    /// its handle (its console says so, and the instance can play again),
    /// and a Rust game's sign-in warning is passed on. Returns whether
    /// anything changed — the caller draws a frame then. The slow clock
    /// calls this between frames (see `JavaClientView::slow_tick`), so a
    /// game running behind another tab costs no frames.
    pub(super) fn poll_live_games(&mut self, cx: &mut Context<Self>) -> bool {
        let mut notices = Vec::new();
        let mut changed = false;
        for engine in [Engine::Java, Engine::Rust] {
            for live in self.live_games.of(engine).values() {
                if !live.is_running() {
                    continue;
                }
                if let Some(warning) = live.rust.as_ref().and_then(|game| game.take_warning()) {
                    notices.push(format!("{}: {warning}", live.name));
                }
                let message = live.poll_exit();
                changed |= !live.is_running();
                if let Some(message) = message {
                    notices.push(format!("{}: {message}", live.name));
                }
            }
        }
        changed |= !notices.is_empty();
        for notice in notices {
            self.set_notice(notice, true, cx);
        }
        changed
    }

    /// The revision of the console on screen — the open instance's, while
    /// its Console tab shows a game session. `None` when another tab is
    /// open or no game ran there.
    pub(super) fn console_revision(&self) -> Option<u64> {
        let det = self.open_instance.as_ref()?;
        det.console.as_ref()?;
        let live = self.live_games.get(&det.rel)?;
        let lines = live.lines.lock().ok()?;
        Some(lines.revision())
    }

    /// The "Launching Minecraft" popup.
    pub(super) fn render_launching_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let now_ms = self.now_ms();
        // Closed, the popup still shows what it showed while it fades.
        let Some(ui) = self.launches.shown().or_else(|| self.launches.leaving()) else {
            return div().into_any_element();
        };
        let step = ui.step;
        let files = ui.files.snapshot();
        let error = ui.error.clone();
        #[cfg(feature = "offline-login")]
        let offline_prompt = ui.offline_prompt && !ui.running;
        let profile = ui.profile.clone().unwrap_or_else(empty_profile);
        let name = profile.name.clone();
        let jar_name = profile
            .client_jar_file
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&profile.client_jar_file)
            .to_string();

        // The step rows: done steps wear a check, the running one the M3E
        // circular indicator (spinning — the launch has no byte fractions),
        // the rest an empty ring. Every row enters on the bouncy spring,
        // staggered 90ms apart, and the active row carries the M3E wavy
        // linear bar — video 4: the launching popup animates exactly like
        // the prepare menu does.
        let steps = [
            LaunchStep::Profile,
            LaunchStep::Connection,
            LaunchStep::Account,
            LaunchStep::Files,
            LaunchStep::Starting,
        ];
        let bouncy_token = folamc_ui_kit::xml::motion::EXPRESSIVE_BOUNCY_SPATIAL;
        let mut body = div().flex().flex_col().gap(rem(12.0));
        for (step_idx, current) in steps.iter().enumerate() {
            let done = current.ordinal() < step.ordinal();
            let active = current.ordinal() == step.ordinal();
            let (leading, line_color) = if done {
                (
                    role_icon("check_circle", 20.0, ColorRole::PRIMARY).into_any_element(),
                    ColorRole::ON_SURFACE,
                )
            } else if active {
                (
                    super::preparing::m3_circular_download(22.0, now_ms, 0.0).into_any_element(),
                    ColorRole::ON_SURFACE,
                )
            } else {
                (
                    role_icon(
                        "radio_button_unchecked",
                        20.0,
                        ColorRole::ON_SURFACE_VARIANT,
                    )
                    .into_any_element(),
                    ColorRole::ON_SURFACE_VARIANT,
                )
            };

            let mut step_col = div().flex().flex_col().gap(rem(2.0)).child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(10.0))
                    .child(
                        div()
                            .size(sx(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(leading),
                    )
                    .child(
                        m3_type(div(), TypeRole::TitleSmall)
                            .text_color(color(line_color))
                            .child(current.label()),
                    ),
            );
            if active {
                // The files step counts its downloads; the others have
                // nothing to count.
                let (fraction, detail) = match current {
                    LaunchStep::Files if files.objects_total > 0 => (
                        files.objects_done as f32 / files.objects_total as f32,
                        super::preparing::files_caption(files.objects_done, files.objects_total),
                    ),
                    _ => (0.0, current.detail().to_string()),
                };
                // The M3E wavy linear indicator under the active row —
                // indeterminate travelling wave (video 4: "it doesn't
                // have bars").
                step_col = step_col
                    .child(
                        div()
                            .pl(rem(32.0))
                            .pr(rem(4.0))
                            .child(super::preparing::m3_linear_indicator(
                                fraction, now_ms,
                            )),
                    )
                    .child(
                        div().pl(rem(30.0)).child(
                            m3_type(div(), TypeRole::BodySmall)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(detail),
                        ),
                    );
            }

            // Bouncy staggered entrance, 90ms apart (the prepare menu's
            // cadence): appear + slide-up with overshoot, never a static
            // pop.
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
            body = body.child(
                div()
                    .id(SharedString::from(format!("java-launch-step-row-{step_idx}")))
                    .with_animation("java-launch-step-enter", row_anim, move |el, delta| {
                        // Unclamped t: rows spring past their rest offset.
                        let t = if gate > 0.0 {
                            (delta - gate) / (1.0 - gate)
                        } else {
                            delta
                        };
                        el.mt(px(8.0 * (1.0 - t))).opacity(t.clamp(0.0, 1.0))
                    })
                    .child(step_col),
            );
        }

        // The jar line under the steps: which client file launches.
        body = body.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(rem(8.0))
                .child(role_icon(
                    "deployed_code",
                    16.0,
                    ColorRole::ON_SURFACE_VARIANT,
                ))
                .child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .truncate()
                        .child(jar_name),
                ),
        );

        // The offline branch's inline form: create an offline profile
        // for this launch and play.
        #[cfg(feature = "offline-login")]
        if offline_prompt {
            let input = self.ensure_offline_launch_input(window, cx);
            let field = TextField::new("java-launch-offline-name", &input)
                .label("Player name")
                .w_full()
                .variant(TextFieldVariant::Outlined)
                .shape(TextFieldShape::Rounded);
            body = body.child(
                div()
                    .mt(rem(6.0))
                    .p(rem(12.0))
                    .rounded(sx(18.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .flex()
                    .flex_col()
                    .gap(rem(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(8.0))
                            .child(role_icon("cloud_off", 18.0, ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                m3_type(div(), TypeRole::TitleSmall)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("You are offline"),
                            ),
                    )
                    .child(
                        m3_type(div(), TypeRole::BodySmall)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                "Play on an offline profile: pick the name you want in the game.",
                            ),
                    )
                    .child(field)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(rem(8.0))
                            .child(
                                material_button("java-launch-offline-cancel", ButtonVariant::Text)
                                    .child("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_launching_dialog(cx);
                                    })),
                            )
                            .child(
                                material_button("java-launch-offline-go", ButtonVariant::Filled)
                                    .icon(button_icon("play_arrow"))
                                    .child("Play offline")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_offline_launch(cx);
                                    })),
                            ),
                    ),
            );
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

        let dialog = MaterialDialog::new("java-launching-dialog")
            .size(DialogSize::Medium)
            .width(480.0)
            .headline("Launching Minecraft")
            .close_button("Close")
            .content(dialog_content(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(10.0))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(name),
                    )
                    .child(body),
            ))
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_launching_dialog(cx));
            });
        // The popup fades in on the spring and fades out again: no button's
        // rect is recorded for it to grow out of. While it travels, a press
        // on the scrim changes nothing.
        self.travel_layer(
            LAUNCHING_DIALOG,
            self.now_ms(),
            window,
            480.0,
            dialog.into_any_element(),
            |this, cx| this.close_launching_dialog(cx),
            cx,
        )
    }

    #[cfg(feature = "offline-login")]
    fn ensure_offline_launch_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let shown = self.launches.shown();
        // A popup on its way out keeps the field it showed.
        let kept = shown.and_then(|ui| ui.offline_input.clone()).or_else(|| {
            self.launches
                .leaving()
                .and_then(|ui| ui.offline_input.clone())
        });
        if let Some(input) = kept {
            return input;
        }
        let suggested = crate::launcher::data::active_username().unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |state, cx| {
            state.set_value(suggested, window, cx);
        });
        if let Some(rel) = self.launches.shown.clone() {
            if let Some(ui) = self.launches.get_mut(&rel) {
                ui.offline_input = Some(input.clone());
            }
        }
        input
    }

    // ─── The visual profile editor ───────────────────────────────────────

    /// Open the visual `<instancename>.json` editor for an instance.
    pub(super) fn open_profile_editor(
        &mut self,
        rel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine == Engine::Rust {
            self.open_rust_editor(rel, window, cx);
            // The Rust editor is the same dialog: it rides the same spring
            // out of the same chevron.
            self.profile_editor.origin = self.details_chevron_rect();
            self.profile_editor.motion.show(self.now_ms());
            cx.notify();
            return;
        }
        let Some(base) = crate::launcher::config::java_instances_dir().ok() else {
            return;
        };
        let dir = base.join(rel);
        let Some(det) = self.open_instance.clone() else {
            return;
        };
        // The dialog grows out of the chevron whose menu opened it. Opened
        // another way (no chevron has painted yet) there is nothing to grow
        // out of, and the dialog takes the plain entrance.
        let origin = self.details_chevron_rect();
        let profile = match launch::load_or_init_profile(&dir, &det.cfg) {
            Ok(profile) => profile,
            Err(e) => {
                self.set_notice(
                    format!("Could not read the launch profile: {e:#}"),
                    true,
                    cx,
                );
                return;
            }
        };
        let icon = profile.icon.clone();
        let loader = profile.loader_label(&det.cfg);
        let loader_version = profile.loader_version(&det.cfg);
        // Fresh inputs pre-filled from the profile (the editor is visual —
        // the fields ARE the json's keys).
        let mut make_input = |value: String| -> Entity<InputState> {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
            input
        };
        self.profile_editor = ProfileEditor {
            open: true,
            rel: rel.to_string(),
            profile: profile.clone(),
            name_input: Some(make_input(profile.name.clone())),
            jar_input: Some(make_input(profile.client_jar_file.clone())),
            index_input: Some(make_input(profile.index.clone())),
            lwjgl_input: Some(make_input(profile.lwjgl.clone())),
            log_input: Some(make_input(profile.log.clone())),
            loader,
            loader_input: Some(make_input(loader_version)),
            loader_menu_open: false,
            icon,
            pending: None,
            error: None,
            saving: false,
            rust_version: None,
            motion: PopupMotion::default(),
            origin,
            rest_bounds: Arc::default(),
        };
        // The window leaves the chevron on the bouncy spring: it grows a
        // touch past the dialog's rect, then settles back onto it.
        self.profile_editor.motion.show(self.now_ms());
        cx.notify();
    }

    /// The Play split button's chevron, as its action menu's site last
    /// painted it: what the Edit instance dialog grows out of.
    fn details_chevron_rect(&self) -> Option<Bounds<Pixels>> {
        self.suck_menus
            .get("java-details-action-menu")
            .and_then(|menu| menu.trigger.lock().ok().and_then(|rect| *rect))
    }

    /// Close the editor — its Cancel, the close icon, a press on the scrim,
    /// Escape: the window shrinks back into the chevron it came out of. The
    /// editor stays mounted until the spring is home (`PopupMotion::tick`).
    pub(super) fn close_profile_editor(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.profile_editor.open = false;
        self.profile_editor.motion.hide(now);
        cx.notify();
    }

    /// Browse for one of the editor's path fields. The picked path is
    /// applied to the input on the next render (the async picker carries
    /// no Window; `set_value` needs one).
    pub(super) fn profile_editor_pick_path(&mut self, field: &'static str, cx: &mut Context<Self>) {
        let (files, directories, prompt) = match field {
            "jar" => (true, false, "Select the client jar"),
            "index" => (true, false, "Select the asset index"),
            "lwjgl" => (false, true, "Select the libraries (LWJGL) folder"),
            _ => (false, true, "Select the log folder"),
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.first() {
                    let value = path.to_string_lossy().to_string();
                    let _ = this.update(cx, |this, cx| {
                        if this.profile_editor.open {
                            this.profile_editor.pending = Some((field, value));
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Apply a pending picked path to its input (render-time — the
    /// Window is available here).
    fn apply_profile_editor_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, value)) = self.profile_editor.pending.clone() else {
            return;
        };
        self.profile_editor.pending = None;
        let target = match field {
            "jar" => &self.profile_editor.jar_input,
            "index" => &self.profile_editor.index_input,
            "lwjgl" => &self.profile_editor.lwjgl_input,
            "loader_version" => &self.profile_editor.loader_input,
            _ => &self.profile_editor.log_input,
        };
        if let Some(input) = target.clone() {
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
    }

    /// Pick a custom icon file (png / svg / ico) for the ICON field.
    pub(super) fn profile_editor_pick_icon(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select an icon file (.png, .svg, .ico)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(path) = paths.first() {
                    let value = path.to_string_lossy().to_string();
                    let _ = this.update(cx, |this, cx| {
                        if this.profile_editor.open {
                            this.profile_editor.icon = value;
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Save the editor: write `<instancename>.json` and mirror the name +
    /// icon back into `instance.json` (so the tile + header follow).
    pub(super) fn submit_profile_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(version) = self.profile_editor.rust_version.clone() {
            self.submit_rust_editor(version, cx);
            return;
        }
        let read = |input: &Option<Entity<InputState>>| -> String {
            input
                .as_ref()
                .map(|i| i.read(cx).value().trim().to_string())
                .unwrap_or_default()
        };
        let rel = self.profile_editor.rel.clone();
        let icon = self.profile_editor.icon.trim().to_string();
        let loader = self.profile_editor.loader.trim().to_string();
        let mut profile = self.profile_editor.profile.clone();
        profile.name = read(&self.profile_editor.name_input);
        profile.client_jar_file = read(&self.profile_editor.jar_input);
        profile.index = read(&self.profile_editor.index_input);
        profile.lwjgl = read(&self.profile_editor.lwjgl_input);
        profile.log = read(&self.profile_editor.log_input);
        profile.icon = icon;
        // The MODLOADER row: the picked loader + its version (Vanilla
        // clears both — it has no version).
        if loader.is_empty() || loader == "Vanilla" {
            profile.modloader = None;
            profile.modloader_version = None;
        } else {
            profile.modloader = Some(loader.clone());
            profile.modloader_version = Some(read(&self.profile_editor.loader_input));
        }

        if profile.name.is_empty() {
            self.profile_editor.error = Some("The instance needs a name.".into());
            cx.notify();
            return;
        }
        if profile.client_jar_file.is_empty() {
            self.profile_editor.error =
                Some("CLIENT_JAR_FILE is required — the game needs its client jar.".into());
            cx.notify();
            return;
        }
        self.profile_editor.saving = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let base = crate::launcher::config::java_instances_dir()?;
                    let dir = base.join(&rel);
                    launch::save_profile(&dir, &profile)?;
                    // Mirror NAME + ICON + MODLOADER into instance.json so
                    // the tile, the header and the Home card follow the
                    // edit (and the prepare flows know the loader).
                    instances::update_instance_by_rel(&rel, |cfg| {
                        cfg.name = profile.name.clone();
                        if let Some(loader) = profile.modloader.as_deref() {
                            cfg.loader = loader.to_string();
                        } else {
                            cfg.loader = "Vanilla".to_string();
                        }
                        cfg.loader_version = profile
                            .modloader_version
                            .clone()
                            .unwrap_or_else(|| "Stable".to_string());
                        match launch::resolve_icon(&profile.icon) {
                            launch::IconRef::Preset { symbol, bg } => {
                                cfg.icon_symbol = Some(symbol.to_string());
                                cfg.icon_bg = Some(format!("#{bg:06X}"));
                                cfg.icon_image = None;
                            }
                            launch::IconRef::File(path) => {
                                cfg.icon_image = Some(path.to_string_lossy().to_string());
                            }
                        }
                    })?;
                    anyhow::Ok(())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.profile_editor.saving = false;
                match result {
                    Ok(()) => {
                        this.profile_editor.leave();
                        this.refresh_instances();
                        this.rescan_open_details();
                        this.set_notice(
                            "Instance updated — the launch profile is saved.",
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        this.profile_editor.error = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The visual editor's surface, its rect recorded: one row per key of
    /// `<instancename>.json` — ICON, NAME, CLIENT_JAR_FILE, INDEX, LWJGL,
    /// LOG. Every path field has its own Browse…; the icon offers the four
    /// launcher presets and a custom file. Drawn at whatever travel scale
    /// is in force when it is built.
    fn profile_editor_surface(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.apply_profile_editor_pending(window, cx);

        let view = cx.entity().downgrade();
        // The menus that grow out of the editor's triggers are drawn while
        // `editor` holds its share of the view, so they take the menus' share
        // directly (`suck_menu::dropdown`).
        let suck_now = self.now_ms();
        let editor = &self.profile_editor;
        let file_stem = editor
            .rel
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("instance")
            .to_string();

        // The icon preview + presets + custom-file action.
        let icon_value = editor.icon.clone();
        let rust_version = editor.rust_version.clone();
        let preview: AnyElement = match launch::resolve_icon(&icon_value) {
            _ if rust_version.is_some() && icon_value.is_empty() => self.render_kept_icon(),
            launch::IconRef::Preset {
                symbol: symbol_name,
                bg,
            } => div()
                .size(rem(44.0))
                .rounded(sx(16.0))
                .bg(hex_rgba(bg, 1.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    MaterialIcon::from(symbol(symbol_name))
                        .size(sx(22.0))
                        .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
                )
                .into_any_element(),
            launch::IconRef::File(path) => {
                let path = PathBuf::from(path);
                if path.is_file() {
                    img(path)
                        .size(rem(44.0))
                        .rounded(sx(16.0))
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                } else {
                    div()
                        .size(rem(44.0))
                        .rounded(sx(16.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(role_icon(
                            "broken_image",
                            20.0,
                            ColorRole::ON_SURFACE_VARIANT,
                        ))
                        .into_any_element()
                }
            }
        };

        let mut presets = div().flex().flex_row().gap(rem(8.0));
        for preset in LAUNCHER_ICON_PRESETS.iter() {
            let selected = icon_value == preset.id;
            let id = preset.id;
            let symbol_name = preset.symbol;
            let bg = preset.bg;
            presets = presets.child(
                div()
                    .id(SharedString::from(format!("java-profile-icon-{id}")))
                    .size(rem(40.0))
                    .rounded(sx(14.0))
                    .bg(hex_rgba(bg, 1.0))
                    .when(selected, |el| {
                        el.border_2().border_color(color(ColorRole::PRIMARY))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        MaterialIcon::from(symbol(symbol_name))
                            .size(sx(20.0))
                            .color(Hsla::from(hex_rgba(0xFFFFFF, 1.0))),
                    )
                    .on_mouse_down(MouseButton::Left, {
                        let view = view.clone();
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.profile_editor.icon = id.to_string();
                                cx.notify();
                            });
                        }
                    }),
            );
        }

        let name_input = editor.name_input.clone().unwrap();
        let jar_input = editor.jar_input.clone().unwrap();
        let index_input = editor.index_input.clone().unwrap();
        let lwjgl_input = editor.lwjgl_input.clone().unwrap();
        let log_input = editor.log_input.clone().unwrap();
        let loader_input = editor.loader_input.clone().unwrap();
        let loader_label_now = editor.loader.clone();

        // The MODLOADER row: how modloaders work here — the loader jar +
        // companion libraries sit under the LWJGL root, and the loader's
        // own main class (Fabric/Quilt KnotClient) boots the game. The
        // loader itself is a menu; its version a field, with the
        // catalog's live loader versions one click away.
        let loaders = ["Vanilla", "Fabric", "Quilt", "NeoForge", "Forge"];
        let game_version = self
            .open_instance
            .as_ref()
            .map(|d| d.cfg.game_version.clone())
            .unwrap_or_default();
        let loader_versions: Vec<String> = {
            let catalog = &self.catalog;
            let game_version = &game_version;
            let list = match loader_label_now.as_str() {
                "Fabric" => catalog.loader_versions.fabric.clone(),
                "Quilt" => catalog.loader_versions.quilt.clone(),
                "NeoForge" => catalog.loader_versions.neoforge.clone(),
                // Forge builds are keyed by game version — this
                // instance's version first, then any other version's
                // builds as a fallback.
                "Forge" => catalog
                    .loader_versions
                    .forge
                    .get(game_version)
                    .cloned()
                    .or_else(|| catalog.loader_versions.forge.values().next().cloned())
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            list.into_iter().take(8).collect()
        };
        let has_loader_versions = !loader_versions.is_empty() && loader_label_now != "Vanilla";

        let mut loader_menu =
            MaterialMenu::new("java-profile-loader-menu").items(loaders.iter().map(|label| {
                let picked = label.to_string();
                menu_item(
                    SharedString::from(format!("java-profile-loader-{label}")),
                    "extension",
                    *label == loader_label_now,
                    &view,
                    move |this, _, cx| {
                        this.profile_editor.loader = picked.clone();
                        // Vanilla clears the version field with the pick.
                        if picked == "Vanilla" {
                            this.profile_editor.loader_menu_open = false;
                        }
                        cx.notify();
                    },
                )
            }));
        if has_loader_versions {
            let version_view = view.clone();
            loader_menu = loader_menu
                .item(
                    MaterialMenuItem::new("Pick a version")
                        .disabled(true)
                        .divider(true),
                )
                .items(loader_versions.iter().map(|version| {
                    let version = version.clone();
                    menu_item(
                        SharedString::from(format!("java-profile-loader-ver-{version}")),
                        "history",
                        false,
                        &version_view,
                        move |this, _, cx| {
                            this.profile_editor.loader_menu_open = false;
                            this.profile_editor.pending = Some(("loader_version", version.clone()));
                            cx.notify();
                        },
                    )
                }));
        }
        let loader_row = div()
            .flex()
            .flex_col()
            .gap(rem(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(6.0))
                    .child(role_icon("extension", 16.0, ColorRole::ON_SURFACE_VARIANT))
                    .child(
                        m3_type(div(), TypeRole::LabelLarge)
                            .text_color(color(ColorRole::ON_SURFACE))
                            .child("MODLOADER"),
                    )
                    .child(
                        m3_type(div(), TypeRole::LabelMedium)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child("— the loader jar + libraries live under LWJGL"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(rem(8.0))
                    .child(
                        suck_menu::dropdown(
                            &mut self.suck_menus,
                            suck_now,
                            "java-profile-loader",
                            suck_menu::SuckOrigin::tonal(),
                            menu_trigger(
                                "java-profile-loader-trigger",
                                loader_label_now.clone(),
                                "expand_more",
                            ),
                            loader_menu,
                            cx,
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(rem(4.0))
                            .when(loader_label_now != "Vanilla", |row| {
                                row.child(
                                    m3_type(div(), TypeRole::LabelMedium)
                                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                        .child("MODLOADER_VERSION"),
                                )
                            })
                            .when(loader_label_now != "Vanilla", |row| {
                                row.child(
                                    TextField::new("java-profile-loader-version", &loader_input)
                                        .label("e.g. 0.16.9")
                                        .w_full()
                                        .variant(TextFieldVariant::Outlined)
                                        .shape(TextFieldShape::Rounded),
                                )
                            }),
                    ),
            );

        // A labelled path field: label + input + Browse action.
        let path_field = |id: &'static str,
                          label: &'static str,
                          icon_name: &'static str,
                          input: Entity<InputState>,
                          field: &'static str,
                          view: WeakEntity<JavaClientView>|
         -> AnyElement {
            let field_view = view;
            div()
                .flex()
                .flex_col()
                .gap(rem(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(6.0))
                        .child(role_icon(icon_name, 16.0, ColorRole::ON_SURFACE_VARIANT))
                        .child(
                            m3_type(div(), TypeRole::LabelLarge)
                                .text_color(color(ColorRole::ON_SURFACE))
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(rem(8.0))
                        // The field takes what is left of the row and may
                        // shrink below its text: a long path scrolls inside
                        // the field instead of widening the row past the
                        // dialog (whose overflow-hidden used to clip the
                        // Browse button away). The button keeps its width.
                        .child(div().flex_1().min_w_0().child(
                            TextField::new(SharedString::from(id), &input)
                                .label("")
                                .w_full()
                                .variant(TextFieldVariant::Outlined)
                                .shape(TextFieldShape::Rounded),
                        ))
                        .child(
                            material_button(
                                SharedString::from(format!("{id}-browse")),
                                ButtonVariant::Tonal,
                            )
                            .icon(button_icon("folder_open"))
                            .child("Browse")
                            .flex_shrink_0()
                            .on_click(move |_, _, cx| {
                                let _ = field_view.update(cx, |this, cx| {
                                    this.profile_editor_pick_path(field, cx);
                                });
                            }),
                        ),
                )
                .into_any_element()
        };

        let body = div()
            .flex()
            .flex_col()
            .gap(rem(16.0))
            // ICON
            .child(
                div()
                    .flex()
                    .flex_col()
                    // One gap between a section's label row and its field.
                    .gap(rem(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(6.0))
                            .child(role_icon("interests", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("ICON"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(12.0))
                            .child(preview)
                            .child(
                                div().flex().flex_col().gap(rem(8.0)).child(presets).child(
                                    material_button(
                                        "java-profile-icon-custom",
                                        ButtonVariant::Tonal,
                                    )
                                    .icon(button_icon("image"))
                                    .child("Use a custom icon file")
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.profile_editor_pick_icon(cx);
                                        },
                                    )),
                                ),
                            ),
                    ),
            )
            // NAME
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rem(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(rem(6.0))
                            .child(role_icon("badge", 16.0, ColorRole::ON_SURFACE_VARIANT))
                            .child(
                                m3_type(div(), TypeRole::LabelLarge)
                                    .text_color(color(ColorRole::ON_SURFACE))
                                    .child("NAME"),
                            ),
                    )
                    // The row's own label names the field; the field carries
                    // none, so nothing floats on its border.
                    .child(
                        TextField::new("java-profile-name", &name_input)
                            .label("")
                            .w_full()
                            .variant(TextFieldVariant::Outlined)
                            .shape(TextFieldShape::Rounded),
                    ),
            );
        let is_rust = rust_version.is_some();
        let body = match rust_version {
            Some(version) => {
                let choices = self.dialogs.rust.choices_all("");
                body.child(Self::render_rust_version_row(
                    choices,
                    &mut self.suck_menus,
                    suck_now,
                    &version,
                    cx,
                ))
            }
            None => body
                .child(path_field(
                    "java-profile-jar",
                    "CLIENT_JAR_FILE",
                    "deployed_code",
                    jar_input,
                    "jar",
                    view.clone(),
                ))
                .child(path_field(
                    "java-profile-index",
                    "INDEX",
                    "list_alt",
                    index_input,
                    "index",
                    view.clone(),
                ))
                .child(loader_row)
                .child(path_field(
                    "java-profile-lwjgl",
                    "LWJGL",
                    "widgets",
                    lwjgl_input,
                    "lwjgl",
                    view.clone(),
                ))
                .child(path_field(
                    "java-profile-log",
                    "LOG",
                    "terminal",
                    log_input,
                    "log",
                    view.clone(),
                )),
        };
        let body = body
            .children(if let Some(error) = editor.error.clone() {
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
            .when(!is_rust, |body| {
                body.child(
                    m3_type(div(), TypeRole::BodySmall)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!(
                            "Saved to the instance's own {file_stem}.json — every launch reads it back."
                        )),
                )
            });

        // The editor's body is taller than most dialogs (icon row + name
        // + four path fields + loader + footer): on a normal window the
        // dialog's surface used to overflow past the window's bottom and
        // the surface's overflow-hidden CLIPPED the LOG field and footer
        // mid-row — the "menu doesn't fit the screen" bug. The body now
        // rides in the smooth-scroll pane (the same glide every other
        // list uses), capped to the window height less the dialog's own
        // chrome (headline + actions + margins), so every field stays
        // reachable by scrolling instead of being cut off.
        // Large (720 wide): the four path rows — a field and its Browse
        // button — have room beside each other; Medium's 560 clipped the
        // button. The dialog is drawn at rest by the plain layer, and while
        // it travels through the window that grows out of the chevron.
        let scroll_cap = (f32::from(window.bounds().size.height) - 300.0).max(320.0);
        let dialog = MaterialDialog::new("java-profile-editor")
            .size(DialogSize::Large)
            .headline("Edit instance")
            .close_button("Close")
            .content(dialog_content(
                smooth_scroll_list("java-profile-editor-scroll")
                    .max_h(px(scroll_cap))
                    .child(body),
            ))
            .action(
                material_button("java-profile-cancel", ButtonVariant::Text)
                    .child("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_profile_editor(cx);
                    })),
            )
            .action(
                material_button("java-profile-save", ButtonVariant::Filled)
                    .icon(button_icon("save"))
                    .child(if self.profile_editor.saving {
                        "Saving…"
                    } else {
                        "Save"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_profile_editor(cx);
                    })),
            )
            .on_dismiss(move |_window, cx| {
                let _ = view.update(cx, |this, cx| this.close_profile_editor(cx));
            });
        // The dialog's rect is recorded whenever it is laid out: its size
        // from the first frame of a travel, its whole rect at rest.
        let rest_bounds = Arc::clone(&self.profile_editor.rest_bounds);
        tracked_surface(dialog, "java-profile-editor-surface", rest_bounds)
    }

    /// The profile editor's layer: the plain dialog at rest, the window
    /// that carries it while it travels.
    pub(super) fn render_profile_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // At rest the dialog is the plain layer's. Otherwise it is seen
        // through the window between the chevron's rect and its own, placed
        // by the spring's raw value (it grows a touch past the dialog as it
        // lands, and a touch past the chevron on the way back). With no
        // origin there is nothing to grow out of, and it takes the plain
        // entrance.
        // The scrim is the travel's: it deepens as the editor grows out of
        // its control and lifts as it shrinks back in. With no control to
        // return to, the editor fades with the spring instead of waiting
        // behind a dimmed page for it to settle.
        let u = self.profile_editor.motion.at(self.now_ms());
        let resting =
            !self.profile_editor.motion.closing && self.profile_editor.motion.is_settled();
        // Carried, the dialog is drawn at the scale that fits the window:
        // built under the same scale, its design pixels and all.
        let s = match (resting, self.profile_editor.origin) {
            (false, Some(origin)) => {
                let recorded = self
                    .profile_editor
                    .rest_bounds
                    .lock()
                    .ok()
                    .and_then(|rest| *rest);
                let to = dialog_rest_rect(window, 720.0, recorded);
                Some(travel_fit_scale(origin, to, u))
            }
            _ => None,
        };
        let dialog = travel_scaled(s, || self.profile_editor_surface(window, cx));
        let (surface, enter, at) = match (resting, self.profile_editor.origin) {
            (true, _) => (dialog, true, 1.0),
            (false, None) => (fading(dialog, u), true, u),
            (false, Some(origin)) => {
                let recorded = self
                    .profile_editor
                    .rest_bounds
                    .lock()
                    .ok()
                    .and_then(|rest| *rest);
                let to = dialog_rest_rect(window, 720.0, recorded);
                (install_travel(origin, to, u, window, dialog), false, u)
            }
        };
        self.dialog_layer_travel(
            "java-profile-editor",
            surface,
            Self::close_profile_editor,
            enter,
            1.0,
            at,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {

    /// The console counts every line it ever had: once the ring is full its
    /// length stays put, and the count is what tells the client that the
    /// console on screen has something new to show.
    #[test]
    fn the_console_counts_its_lines_past_the_cap() {
        let lines = std::sync::Arc::new(std::sync::Mutex::new(ConsoleLines::default()));
        assert!(lines.lock().unwrap().snapshot(200).is_empty(), "a fresh console shows nothing");
        for i in 0..(CONSOLE_LINE_CAP + 5) {
            push_capped(&lines, format!("line {i}"));
        }
        let lines = lines.lock().unwrap();
        assert_eq!(lines.revision(), (CONSOLE_LINE_CAP + 5) as u64);
        let shown = lines.snapshot(3);
        assert_eq!(shown.len(), 3);
        assert!(shown[2].starts_with("line "), "{}", shown[2]);
    }
    // See skin3d.rs: importing the kit's test macro wholesale would shadow
    // the built-in #[test], so the helpers under test are imported directly.
    use super::{console_noise, push_capped, ConsoleLines, LaunchEnd, Launches, CONSOLE_LINE_CAP};

    #[test]
    fn a_running_launch_is_never_started_twice() {
        let mut launches = Launches::default();
        assert!(launches.begin("pack"));
        launches.close();

        assert!(!launches.begin("pack"), "closing the popup keeps the launch");
        assert!(launches.is_open(), "Play shows the running launch again");
        assert!(launches.begin("other"), "another instance may start");
        assert!(!launches.begin("pack"));
    }

    #[test]
    fn every_end_allows_a_new_launch() {
        let mut launches = Launches::default();
        launches.begin("pack");
        assert_eq!(launches.end("pack", Ok(LaunchEnd::Started)), None);
        assert!(!launches.is_open());

        assert!(launches.begin("pack"));
        assert_eq!(launches.end("pack", Err("broken".into())), None);
        assert_eq!(launches.shown().unwrap().error.as_deref(), Some("broken"));
        assert!(launches.begin("pack"));
        assert!(launches.shown().unwrap().error.is_none());
    }

    #[cfg(feature = "offline-login")]
    #[test]
    fn the_offline_prompt_continues_the_launch_once() {
        let mut launches = Launches::default();
        launches.begin("pack");
        assert!(!launches.resume("pack"), "the launch still runs");
        assert_eq!(launches.end("pack", Ok(LaunchEnd::OfflinePrompt)), None);

        assert!(launches.resume("pack"));
        assert!(!launches.resume("pack"));

        launches.close();
        assert!(launches.end("pack", Ok(LaunchEnd::OfflinePrompt)).is_some());
    }

    #[test]
    fn a_hidden_launch_reports_its_error() {
        let mut launches = Launches::default();
        launches.begin("pack");
        launches.close();

        let error = launches.end("pack", Err("broken".into()));

        assert_eq!(error.as_deref(), Some("broken"));
        assert!(launches.begin("pack"));
    }

    #[test]
    fn jinput_device_spam_is_noise() {
        // The 17-line wall jinput prints on most Linux boxes, plus the
        // java.util.logging headers it arrives wrapped in.
        assert!(console_noise(
            "INFO: Failed to open device (/dev/input/event13): Failed to open device /dev/input/event13 (13)"
        ));
        assert!(console_noise(
            "Dec 24, 2026 5:38:28 AM net.java.games.input.ControllerEnvironment log"
        ));
        assert!(console_noise("   "));
        assert!(console_noise(""));
    }

    #[test]
    fn real_game_output_streams_through() {
        assert!(!console_noise("[FolaMC] Launching Vanilla 1.0 — Vanilla 1.0"));
        assert!(!console_noise("INFO: Loading: net.java.games.input.LinuxEnvironmentPlugin"));
        assert!(!console_noise("INFO: Linux plugin claims to have found 0 controllers"));
        assert!(!console_noise("Starting up SoundSystem..."));
        assert!(!console_noise("27 achievements"));
        // An error that matters (the dead-sounds stack of a pre-1.6 game
        // without its resources folder) must stay visible.
        assert!(!console_noise(
            "java.io.FileNotFoundException: http://s3.amazonaws.com/MinecraftResources/"
        ));
    }
}
