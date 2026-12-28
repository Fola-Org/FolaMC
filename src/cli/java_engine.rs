//! Java engine CLI handlers.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use super::output::Printer;
use super::shared;
use super::{Action, Command, EngineMode};
use crate::launcher::config;
use crate::launcher::data;
use crate::launcher::java::assets::{self, ProgressHandle};
use crate::launcher::java::catalog::{self, FetchJob, FetchOutcome, MinecraftVersion};
use crate::launcher::java::instances::{self, InstanceConfig};
use crate::launcher::java::launch;
use crate::launcher::java::loaders::{self, LoaderKind, LoaderProgress};
use crate::launcher::update::{self, UpdateChannel};

pub fn handle(command: &Command) -> Result<()> {
    match command.action {
        Action::ShowInstances => show_instances(command.json),
        Action::Install => install(&command.args, command.json),
        Action::Prepare => prepare(&command.args, command.json),
        Action::Play => play(&command.args, command.json),
        Action::Update => update_cmd(&command.args, command.json),
        Action::Server => shared::handle_server(command.mode, &command.args, command.json),
        Action::Account => shared::handle_account(&command.args, command.json),
        Action::Settings => shared::handle_settings(&command.args, command.json),
        Action::Skin => shared::handle_skin(&command.args, command.json),
        Action::Logs => shared::handle_logs(command.mode, &command.args, command.json, false),
        Action::ShareLog => shared::handle_logs(command.mode, &command.args, command.json, true),
    }
}

// ---------------------------------------------------------------------------
// Instances discovery
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct JavaInstance {
    /// Folder path relative to `launcher/java/instances/`, `/` separated.
    pub rel: String,
    pub dir: PathBuf,
    pub cfg: InstanceConfig,
}

fn scan_dir(base: &Path, dir: &Path, depth: usize, out: &mut Vec<JavaInstance>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest = path.join("instance.json");
        if manifest.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&manifest) {
                if let Ok(cfg) = serde_json::from_str::<InstanceConfig>(&raw) {
                    let rel = path
                        .strip_prefix(base)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push(JavaInstance {
                        rel,
                        dir: path,
                        cfg,
                    });
                }
            }
            // Never descend into an instance folder (it contains minecraft/).
            continue;
        }
        if depth < 4 {
            scan_dir(base, &path, depth + 1, out);
        }
    }
}

pub(crate) fn scan_instances() -> Vec<JavaInstance> {
    let Ok(base) = config::java_instances_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    scan_dir(&base, &base, 0, &mut out);
    out.sort_by(|a, b| {
        b.cfg
            .created_at
            .cmp(&a.cfg.created_at)
            .then(a.rel.cmp(&b.rel))
    });
    out
}

pub(crate) fn find_instance(selector: Option<&str>) -> Result<JavaInstance> {
    let all = scan_instances();
    if all.is_empty() {
        bail!("no Java instances found; create one with 'folamc --java --install latest'");
    }
    let Some(selector) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(all.into_iter().next().expect("non-empty"));
    };
    let needle = selector.to_ascii_lowercase();
    all.into_iter()
        .find(|instance| {
            instance.rel.eq_ignore_ascii_case(selector)
                || instance.rel.to_ascii_lowercase() == needle
                || instance.cfg.name.eq_ignore_ascii_case(selector)
                || instance
                    .dir
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.eq_ignore_ascii_case(selector))
                    .unwrap_or(false)
        })
        .ok_or_else(|| {
            anyhow!(
                "no Java instance matches '{}' (try 'folamc --java --show-instances')",
                selector
            )
        })
}

fn parse_loader(label: &str) -> Option<LoaderKind> {
    let trimmed = label.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("vanilla")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("modpack")
    {
        return Some(LoaderKind::Vanilla);
    }
    let normalized = trimmed.to_ascii_lowercase().replace(['-', '_'], "");
    match normalized.as_str() {
        "vanilla" => Some(LoaderKind::Vanilla),
        "fabric" => Some(LoaderKind::Fabric),
        "quilt" => Some(LoaderKind::Quilt),
        "forge" => Some(LoaderKind::Forge),
        "neoforge" => Some(LoaderKind::NeoForge),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// show-instances
// ---------------------------------------------------------------------------

fn show_instances(json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let instances = scan_instances();
    let base = config::java_instances_dir()?;
    let value = json!({
        "engine": "java",
        "instances_dir": base.display().to_string(),
        "instances": instances.iter().map(|instance| json!({
            "slug": instance.rel,
            "name": instance.cfg.name,
            "engine": instance.cfg.engine,
            "loader": instance.cfg.loader,
            "game_version": instance.cfg.game_version,
            "loader_version": instance.cfg.loader_version,
            "prepared": instance.cfg.prepared,
            "processors_pending": instance.cfg.processors_pending,
            "path": instance.dir.display().to_string(),
        })).collect::<Vec<_>>(),
    });
    if json_output {
        printer.json_value(&value)?;
        return Ok(());
    }
    if instances.is_empty() {
        printer.line("No Java instances.");
        return Ok(());
    }
    printer.line("NAME\tSLUG\tLOADER\tMINECRAFT\tLOADER VERSION\tPREPARED");
    for instance in &instances {
        let loader_version = if instance.cfg.loader_version.trim().is_empty() {
            "-"
        } else {
            instance.cfg.loader_version.trim()
        };
        printer.line(format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            instance.cfg.name,
            instance.rel,
            instance.cfg.loader,
            instance.cfg.game_version,
            loader_version,
            if instance.cfg.prepared { "yes" } else { "no" }
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// install
// ---------------------------------------------------------------------------

fn resolve_latest_release() -> Result<String> {
    fn pick(versions: &[MinecraftVersion]) -> Option<String> {
        versions
            .iter()
            .find(|version| version.kind.eq_ignore_ascii_case("release"))
            .or_else(|| versions.first())
            .map(|version| version.id.clone())
            .filter(|id| !id.trim().is_empty())
    }
    let mut fetch_error: Option<String> = None;
    match catalog::run_job(FetchJob::Minecraft) {
        Ok(FetchOutcome::Minecraft(versions)) => {
            if let Some(version) = pick(&versions) {
                return Ok(version);
            }
        }
        Ok(_) => {}
        Err(error) => fetch_error = Some(error),
    }
    let cache = catalog::load_cached();
    if let Some(version) = pick(&cache.versions) {
        return Ok(version);
    }
    match fetch_error {
        Some(error) => bail!("could not resolve the latest Minecraft version: {error}"),
        None => bail!("could not resolve the latest Minecraft version from the catalog or cache"),
    }
}

fn resolve_loader_version(loader: LoaderKind, game_version: &str) -> Result<String> {
    if loader == LoaderKind::Vanilla {
        return Ok(String::new());
    }
    let from_outcome = |outcome: FetchOutcome| -> Option<String> {
        match outcome {
            FetchOutcome::LoaderVersions(versions) => versions
                .for_loader(loader.label(), game_version)
                .into_iter()
                .next(),
            _ => None,
        }
    };
    if let Ok(outcome) = catalog::run_job(FetchJob::LoaderVersions) {
        if let Some(version) = from_outcome(outcome) {
            return Ok(version);
        }
    }
    let cache = catalog::load_cached();
    if let Some(version) = cache
        .loader_versions
        .for_loader(loader.label(), game_version)
        .into_iter()
        .next()
    {
        return Ok(version);
    }
    bail!(
        "no {} loader build was found for Minecraft {game_version}; pass --loader-version to choose one explicitly",
        loader.label()
    )
}

fn install(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(
        args,
        &["--loader", "--loader-version", "--name", "--group"],
        &["--no-prepare"],
    )?;
    let Some(version_arg) = parsed.positionals.first().cloned() else {
        bail!(
            "missing Minecraft version\n{}",
            super::help::usage_line(EngineMode::Java, Action::Install)
        );
    };
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    let version = if version_arg.eq_ignore_ascii_case("latest") {
        resolve_latest_release()?
    } else {
        version_arg.trim().to_string()
    };
    if version.is_empty() {
        bail!("the Minecraft version cannot be empty");
    }
    let loader = match parsed.value(&["--loader"]) {
        Some(raw) => parse_loader(raw).ok_or_else(|| {
            anyhow!("unknown loader '{raw}' (expected vanilla, fabric, forge, neoforge or quilt)")
        })?,
        None => LoaderKind::Vanilla,
    };
    let loader_version = match parsed.value(&["--loader-version"]) {
        Some(value) => value.trim().to_string(),
        None => resolve_loader_version(loader, &version)?,
    };
    let name = parsed
        .value(&["--name"])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match loader {
            LoaderKind::Vanilla => format!("Minecraft {version}"),
            other => format!("{} {version}", other.label()),
        });
    let seed = name.bytes().fold(17u32, |acc, byte| {
        acc.wrapping_mul(31).wrapping_add(byte as u32)
    });
    let cfg = InstanceConfig::new_java(&name, loader.label(), &version, &loader_version, seed);

    if loader_version.is_empty() {
        printer.status(format!(
            "Creating Java instance '{name}' (Vanilla {version})..."
        ));
    } else {
        printer.status(format!(
            "Creating Java instance '{name}' ({} {loader_version} for Minecraft {version})...",
            loader.label()
        ));
    }
    let rel = instances::create_java_instance_in_group(&cfg, parsed.value(&["--group"]))
        .context("creating the Java instance")?;
    let dir = config::java_instances_dir()?.join(&rel);
    let instance = JavaInstance {
        rel: rel.clone(),
        dir: dir.clone(),
        cfg: cfg.clone(),
    };

    let summary = if parsed.has(&["--no-prepare"]) {
        None
    } else {
        Some(prepare_instance(&instance, &printer).with_context(|| {
            format!(
                "instance '{name}' was created at {rel} but preparation failed; retry with 'folamc --java --prepare --instance {rel}'"
            )
        })?)
    };
    let prepared = summary.is_some();
    let processors_pending = summary
        .as_ref()
        .map(|summary| summary.processors_pending)
        .unwrap_or(false);
    let value = json!({
        "engine": "java",
        "slug": rel,
        "path": dir.display().to_string(),
        "name": name,
        "loader": loader.label(),
        "game_version": version,
        "loader_version": loader_version,
        "prepared": prepared,
        "prepared_now": prepared,
        "processors_pending": processors_pending,
        "jar_path": summary.as_ref().map(|summary| summary.jar_path.display().to_string()),
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        printer.line(format!("Created Java instance '{name}' ({rel})"));
        printer.line(format!("  Path: {}", dir.display()));
        let loader_detail = if loader_version.is_empty() {
            loader.label().to_string()
        } else {
            format!("{} {loader_version}", loader.label())
        };
        printer.line(format!("  Loader: {loader_detail}"));
        printer.line(format!("  Minecraft: {version}"));
        match &summary {
            Some(summary) => {
                printer.line(format!(
                    "  Status: prepared (jar: {})",
                    summary.jar_path.display()
                ));
                if summary.processors_pending {
                    printer.line(
                        "  Note: Forge/NeoForge installer processors will run on first launch.",
                    );
                }
            }
            None => {
                printer.line("  Status: not prepared");
                printer.line(format!(
                    "  Prepare with: folamc --java --prepare --instance {rel}"
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// prepare
// ---------------------------------------------------------------------------

struct PrepareSummary {
    rel: String,
    name: String,
    loader: String,
    game_version: String,
    loader_version: String,
    jar_path: PathBuf,
    index_id: String,
    index_path: PathBuf,
    objects_downloaded: usize,
    libraries: usize,
    processors_pending: bool,
}

impl PrepareSummary {
    fn to_json(&self) -> Value {
        json!({
            "slug": self.rel,
            "name": self.name,
            "loader": self.loader,
            "game_version": self.game_version,
            "loader_version": self.loader_version,
            "prepared": true,
            "jar_path": self.jar_path.display().to_string(),
            "index_id": self.index_id,
            "index_path": self.index_path.display().to_string(),
            "objects_downloaded": self.objects_downloaded,
            "libraries": self.libraries,
            "processors_pending": self.processors_pending,
        })
    }
}

fn prepare_instance(instance: &JavaInstance, printer: &Printer) -> Result<PrepareSummary> {
    let version = instance.cfg.game_version.trim().to_string();
    if version.is_empty() {
        bail!("instance '{}' has no Minecraft version", instance.cfg.name);
    }
    let loader = parse_loader(&instance.cfg.loader).ok_or_else(|| {
        anyhow!(
            "instance '{}' has an unsupported loader '{}' (expected Vanilla, Fabric, Forge, NeoForge or Quilt)",
            instance.cfg.name,
            instance.cfg.loader
        )
    })?;
    if loader == LoaderKind::Vanilla {
        printer.status(format!(
            "Preparing '{}' ({}) - Vanilla {version}",
            instance.cfg.name, instance.rel
        ));
        let progress = ProgressHandle::new();
        let report = assets::prepare_vanilla_blocking(&version, true, &progress)
            .with_context(|| format!("preparing Vanilla {version} for '{}'", instance.cfg.name))?;
        instances::update_instance_by_rel(&instance.rel, |cfg| {
            cfg.prepared = true;
            cfg.processors_pending = false;
        })
        .with_context(|| format!("updating instance metadata for '{}'", instance.rel))?;
        return Ok(PrepareSummary {
            rel: instance.rel.clone(),
            name: instance.cfg.name.clone(),
            loader: loader.label().to_string(),
            game_version: version,
            loader_version: String::new(),
            jar_path: report.jar_path,
            index_id: report.index_id,
            index_path: report.index_path,
            objects_downloaded: report.objects_downloaded,
            libraries: report.libraries,
            processors_pending: false,
        });
    }

    let loader_version = instance.cfg.loader_version.trim().to_string();
    if loader_version.is_empty() || loader_version.eq_ignore_ascii_case("stable") {
        bail!(
            "instance '{}' uses {} but has no loader version; create a new instance with --loader-version",
            instance.cfg.name,
            loader.label()
        );
    }
    printer.status(format!(
        "Preparing '{}' ({}) - {} {loader_version} for Minecraft {version}",
        instance.cfg.name,
        instance.rel,
        loader.label()
    ));
    let vanilla_progress = ProgressHandle::new();
    let report = assets::prepare_vanilla_blocking(&version, false, &vanilla_progress)
        .with_context(|| {
            format!(
                "preparing Vanilla {version} files for '{}'",
                instance.cfg.name
            )
        })?;
    let loader_progress = LoaderProgress::new();
    loaders::install_loader_blocking(loader, &loader_version, &version, &loader_progress)
        .with_context(|| {
            format!(
                "installing {} {loader_version} for '{}'",
                loader.label(),
                instance.cfg.name
            )
        })?;
    let pending = loader.defers_processors();
    instances::update_instance_by_rel(&instance.rel, |cfg| {
        cfg.prepared = true;
        cfg.processors_pending = pending;
    })
    .with_context(|| format!("updating instance metadata for '{}'", instance.rel))?;
    Ok(PrepareSummary {
        rel: instance.rel.clone(),
        name: instance.cfg.name.clone(),
        loader: loader.label().to_string(),
        game_version: version,
        loader_version,
        jar_path: report.jar_path,
        index_id: report.index_id,
        index_path: report.index_path,
        objects_downloaded: 0,
        libraries: report.libraries,
        processors_pending: pending,
    })
}

fn prepare(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(args, &["--instance"], &[])?;
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    if parsed.value(&["--instance"]).is_some() && !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let selector = parsed
        .value(&["--instance"])
        .map(str::to_string)
        .or_else(|| parsed.positionals.first().cloned());
    let targets: Vec<JavaInstance> = match selector.as_deref() {
        Some(selector) => vec![find_instance(Some(selector))?],
        None => {
            let all = scan_instances();
            if all.is_empty() {
                bail!("no Java instances found; create one with 'folamc --java --install latest'");
            }
            all
        }
    };
    let mut summaries = Vec::new();
    for instance in &targets {
        summaries.push(prepare_instance(instance, &printer)?);
    }
    let value = json!({
        "engine": "java",
        "instances": summaries.iter().map(PrepareSummary::to_json).collect::<Vec<_>>(),
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        for summary in &summaries {
            let loader_detail = if summary.loader_version.is_empty() {
                summary.loader.clone()
            } else {
                format!("{} {}", summary.loader, summary.loader_version)
            };
            printer.line(format!(
                "Prepared '{}' ({}) - {loader_detail}, Minecraft {}",
                summary.name, summary.rel, summary.game_version
            ));
            printer.line(format!("  Client jar: {}", summary.jar_path.display()));
            printer.line(format!(
                "  Libraries: {}  Asset objects downloaded: {}",
                summary.libraries, summary.objects_downloaded
            ));
            if summary.processors_pending {
                printer
                    .line("  Note: Forge/NeoForge installer processors will run on first launch.");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// play
// ---------------------------------------------------------------------------

fn offline_account_named_for_launch(name: &str) -> Result<launch::LaunchAccount> {
    #[cfg(feature = "offline-login")]
    {
        launch::offline_account_named(name)
    }
    #[cfg(not(feature = "offline-login"))]
    {
        let _ = name;
        bail!(
            "offline profiles are not available in this build (rebuild with the 'offline-login' feature)"
        )
    }
}

fn is_noisy_game_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty()
        || trimmed.contains("Failed to open device")
        || trimmed.contains("net.java.games.input.ControllerEnvironment")
}

fn stream_game_output<R: Read>(reader: R, to_stderr: bool, json_output: bool) {
    let buffered = BufReader::new(reader);
    for line in buffered.lines().filter_map(|line| line.ok()) {
        if is_noisy_game_line(&line) {
            continue;
        }
        if to_stderr || json_output {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
}

fn play(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(
        args,
        &["--instance", "--offline-name", "--width", "--height"],
        &["--offline"],
    )?;
    if parsed.positionals.len() > 1 {
        bail!("unexpected argument '{}'", parsed.positionals[1]);
    }
    if parsed.value(&["--instance"]).is_some() && !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let selector = parsed
        .value(&["--instance"])
        .map(str::to_string)
        .or_else(|| parsed.positionals.first().cloned());
    let instance = find_instance(selector.as_deref())?;
    if !instance.cfg.prepared {
        bail!(
            "Java instance '{}' ({}) is not prepared; run 'folamc --java --prepare --instance {}' first",
            instance.cfg.name,
            instance.rel,
            instance.rel
        );
    }

    let mut java_settings = data::load_settings().unwrap_or_default().java;
    if let Some(raw) = parsed.value(&["--width"]) {
        let width: u32 = raw
            .trim()
            .parse()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| anyhow!("invalid --width value '{raw}': expected a positive number"))?;
        java_settings.window_width = width;
    }
    if let Some(raw) = parsed.value(&["--height"]) {
        let height: u32 = raw
            .trim()
            .parse()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| anyhow!("invalid --height value '{raw}': expected a positive number"))?;
        java_settings.window_height = height;
    }

    let offline_flag = parsed.has(&["--offline"]);
    let offline_name = parsed.value(&["--offline-name"]).map(str::to_string);
    let account = if let Some(name) = offline_name {
        offline_account_named_for_launch(&name)?
    } else if offline_flag || !launch::internet_online() {
        match crate::launcher::data::active_account_kind() {
            Some("microsoft") => {
                // Mirrors the GUI: a Microsoft account does not silently
                // turn into an offline profile.
                #[cfg(feature = "offline-login")]
                bail!(
                    "you are launching offline while the active account is a Microsoft account; pass --offline-name <player> to create/use an offline profile"
                );
                #[cfg(not(feature = "offline-login"))]
                bail!(
                    "you are launching offline while the active account is a Microsoft account, and offline profiles are not enabled in this build; connect to the internet, or use an offline-login build with --offline-name <player>"
                );
            }
            Some(_) => launch::active_launch_account(true).ok_or_else(|| {
                anyhow!(
                    "no active account is available for an offline launch; sign in with 'folamc --account sign-in' or pass --offline-name <name>"
                )
            })?,
            None => bail!(
                "no active account is available for an offline launch; sign in with 'folamc --account sign-in' or pass --offline-name <name>"
            ),
        }
    } else {
        launch::refresh_active_account_blocking()
            .context("preparing the active account for launch")?
    };

    let profile = launch::load_or_init_profile(&instance.dir, &instance.cfg)
        .with_context(|| format!("loading the launch profile for '{}'", instance.cfg.name))?;
    let progress = ProgressHandle::new();
    if let Some(problem) = launch::ensure_launch_dependencies(&instance.cfg, &progress) {
        printer.status(format!("warning: {problem}"));
    }
    let plan = launch::build_launch_plan(
        &instance.dir,
        &instance.cfg,
        &profile,
        &account,
        &java_settings,
    )
    .with_context(|| format!("building the launch plan for '{}'", instance.cfg.name))?;
    let wrapper = launch::launch_wrapper(&java_settings);
    printer.status(format!(
        "Launching '{}' as {} ({}) - {}",
        instance.cfg.name,
        account.username,
        if account.offline { "offline" } else { "online" },
        launch::plan_summary(&plan)
    ));
    let mut child = launch::spawn_game(&plan, wrapper.as_deref())
        .with_context(|| format!("starting {}", plan.java_exe.display()))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_thread = stdout
        .map(|stdout| std::thread::spawn(move || stream_game_output(stdout, false, json_output)));
    let stderr_thread = stderr
        .map(|stderr| std::thread::spawn(move || stream_game_output(stderr, true, json_output)));
    let status = child.wait().context("waiting for the game process")?;
    if let Some(thread) = stdout_thread {
        let _ = thread.join();
    }
    if let Some(thread) = stderr_thread {
        let _ = thread.join();
    }
    let code = status.code();
    let value = json!({
        "engine": "java",
        "instance": instance.rel,
        "name": instance.cfg.name,
        "username": account.username,
        "offline": account.offline,
        "exit_code": code,
        "success": status.success(),
    });
    if status.success() {
        if json_output {
            printer.json_value(&value)?;
        } else {
            printer.line("Game exited with code 0.");
        }
        Ok(())
    } else {
        if json_output {
            printer.json_value(&value)?;
        }
        bail!("the game exited with {status}")
    }
}

// ---------------------------------------------------------------------------
// update
// ---------------------------------------------------------------------------

fn update_cmd(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = shared::parse_args(args, &[], &["--beta", "--download", "--install"])?;
    if !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let raw_settings = shared::read_raw_settings()?;
    let mut settings = data::load_settings()?;
    let use_beta = parsed.has(&["--beta"]) || settings.updater.beta_channel;
    let channel = if use_beta {
        UpdateChannel::Beta
    } else {
        UpdateChannel::Release
    };
    printer.status(format!(
        "Checking the FolaMC {} update channel...",
        channel.label()
    ));
    let index = update::fetch_index_blocking(channel)
        .with_context(|| format!("checking the FolaMC {} update channel", channel.label()))?;
    let current_version = crate::version::version().to_string();
    let current_verid = crate::version::verid();
    let latest = index.latest().cloned();

    settings.updater.last_check = Some(chrono::Local::now().to_rfc3339());
    if let Some(release) = &latest {
        settings.updater.known_latest = Some(release.version.clone());
        settings.updater.known_latest_verid = Some(release.verid);
        settings.updater.known_release_date = release.date_added.clone();
    }
    let merged = shared::settings_with_unknowns(&settings, raw_settings.as_ref())?;
    shared::write_settings_json(&merged).context("saving the update check to settings.json")?;

    let Some(release) = latest else {
        let value = json!({
            "engine": "java",
            "channel": channel.key(),
            "channel_label": channel.label(),
            "current_version": current_version,
            "current_verid": current_verid,
            "latest_version": null,
            "latest_verid": null,
            "outdated": false,
            "downloaded": null,
            "installed": null,
        });
        if json_output {
            printer.json_value(&value)?;
        } else {
            printer.line(format!(
                "No releases are published on the {} channel yet (current: {current_version}, verid {current_verid}).",
                channel.label()
            ));
        }
        return Ok(());
    };

    let outdated = index.is_outdated(current_verid);
    let artifact = update::artifact_for(&release);
    let mut downloaded: Option<PathBuf> = None;
    let mut installed_message: Option<String> = None;
    if outdated && (parsed.has(&["--download"]) || parsed.has(&["--install"])) {
        let Some(url) = artifact.as_deref() else {
            bail!(
                "release {} has no installer artifact for this platform",
                release.version
            );
        };
        printer.status(format!("Downloading FolaMC {}...", release.version));
        let progress = |_: u64, _: u64| {};
        let path = update::download_update_blocking(url, &progress)
            .context("downloading the FolaMC update")?;
        downloaded = Some(path);
        if parsed.has(&["--install"]) {
            let path = downloaded.as_ref().expect("downloaded path");
            printer.status("Running the update installer...");
            installed_message = Some(
                update::run_update_installer(path)
                    .context("running the downloaded update installer")?,
            );
        }
    }
    let value = json!({
        "engine": "java",
        "channel": channel.key(),
        "channel_label": channel.label(),
        "current_version": current_version,
        "current_verid": current_verid,
        "latest_version": release.version,
        "latest_verid": release.verid,
        "release_date": release.date_added,
        "outdated": outdated,
        "artifact": artifact,
        "downloaded": downloaded.as_ref().map(|path| path.display().to_string()),
        "installed": installed_message,
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        printer.line(format!(
            "Current version: {current_version} (verid {current_verid})"
        ));
        printer.line(format!(
            "Latest {} release: {} (verid {})",
            channel.label(),
            release.version,
            release.verid
        ));
        if !outdated {
            printer.line("FolaMC is up to date.");
        } else {
            printer.line("An update is available.");
            match &artifact {
                Some(url) => printer.line(format!("Installer: {url}")),
                None => printer.line("No installer artifact is available for this platform."),
            }
            if let Some(path) = &downloaded {
                printer.line(format!("Downloaded to: {}", path.display()));
            }
            if let Some(message) = &installed_message {
                printer.line(message);
            }
            if !parsed.has(&["--download"]) && !parsed.has(&["--install"]) {
                printer.line("Run with --download to save the installer or --install to run it.");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// logs (used by shared::handle_logs)
// ---------------------------------------------------------------------------

fn instance_log_candidate(instance: &JavaInstance, crash: bool) -> Option<PathBuf> {
    if crash {
        shared::newest_crash_report(&instance.dir.join("minecraft").join("crash-reports"))
    } else {
        let latest = instance
            .dir
            .join("minecraft")
            .join("logs")
            .join("latest.log");
        if latest.is_file() {
            Some(latest)
        } else {
            None
        }
    }
}

pub(crate) fn resolve_log(selector: Option<&str>, crash: bool) -> Result<PathBuf> {
    if let Some(selector) = selector {
        let instance = find_instance(Some(selector))?;
        return instance_log_candidate(&instance, crash).ok_or_else(|| {
            if crash {
                anyhow!(
                    "no crash reports found for Java instance '{}' ({})",
                    instance.cfg.name,
                    instance.rel
                )
            } else {
                anyhow!(
                    "no log found for Java instance '{}' ({}) - expected {}",
                    instance.cfg.name,
                    instance.rel,
                    instance
                        .dir
                        .join("minecraft")
                        .join("logs")
                        .join("latest.log")
                        .display()
                )
            }
        });
    }
    let base = config::java_instances_dir()?;
    let instances = scan_instances();
    if instances.is_empty() {
        bail!("no Java instances found under {}", base.display());
    }
    for instance in &instances {
        if let Some(path) = instance_log_candidate(instance, crash) {
            return Ok(path);
        }
    }
    if crash {
        bail!(
            "no crash reports found for Java instances under {}",
            base.display()
        );
    }
    bail!(
        "no Java game logs found under {} (run a game first)",
        base.display()
    )
}
