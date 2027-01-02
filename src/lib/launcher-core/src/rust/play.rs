//! What has to be in place before a Rust instance starts: the owner's
//! account, the engine, its game files and the native mods.
//! Every call here blocks: use a background executor.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::java::launch::{active_launch_account, LaunchAccount};
use crate::rust::content::{self, InstalledContent};
use crate::rust::index::{cached_index_blocking, load_index_blocking, Provider};
use crate::rust::instances;
use crate::rust::launch::require_account;
use crate::rust::native::{
    build_blocking, build_name, find_build, read_native_mods, BuildRequest, NativeBuild,
    NativeConsent, NativeDirs, NativeError, NativeMod, NativeProgress,
};
use crate::rust::prepare::{prepare_engine, prepared_resources, PrepareStep};
use crate::rust::release::{find_engine_release, install_engine, installed_engine, Engine};

/// What setting an instance up is doing, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetupStep {
    /// Checking that the account owns the game.
    Account,
    /// Downloading the Horizon build.
    Engine,
    /// See [`PrepareStep`] for these three.
    GameFiles,
    Java,
    Resources,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupProgress {
    pub step: SetupStep,
    /// How far `step` is, 0 to 1.
    pub fraction: f32,
    /// What happens right now; empty when `step` says it all.
    pub message: String,
}

/// Receives the updates, on whichever thread works.
pub type SetupProgressFn<'a> = &'a (dyn Fn(SetupProgress) + Send + Sync + 'a);

/// An engine and the game files prepared for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub engine: Engine,
    pub resources: PathBuf,
}

/// The signed-in account, when it may play Horizon. Does not go online.
pub fn signed_in_account() -> Result<LaunchAccount> {
    let account = active_launch_account(false).unwrap_or_else(|| LaunchAccount {
        username: String::new(),
        uuid: String::new(),
        access_token: String::new(),
        user_type: "legacy",
        offline: false,
    });
    require_account(&account)?;
    Ok(account)
}

/// The Horizon build the instance at `rel` plays.
pub fn engine_version(rel: &str) -> Result<String> {
    Ok(content::instance_config(&instances::dir_of(rel)?)?.loader_version)
}

/// Make the instance at `rel` playable: download its engine and prepare the
/// game files, each only when missing. Notes the engine's Minecraft version in
/// the instance.
pub fn set_up(
    rel: &str,
    account: &LaunchAccount,
    progress: SetupProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<Ready> {
    progress(starting(SetupStep::Account));
    require_account(account)?;
    let version = engine_version(rel)?;
    progress(starting(SetupStep::Engine));
    let engine = ensure_engine(&version, progress, cancel)?;
    let minecraft = engine.minecraft_version()?;
    note(rel, &minecraft, None)?;
    progress(starting(SetupStep::GameFiles));
    let resources = match prepared_resources(&engine, cancel)? {
        Some(resources) => resources,
        None => {
            note(rel, &minecraft, Some(false))?;
            prepare_engine(
                &engine,
                account,
                &|update| {
                    progress(SetupProgress {
                        step: match update.step {
                            PrepareStep::GameFiles => SetupStep::GameFiles,
                            PrepareStep::Java => SetupStep::Java,
                            PrepareStep::Resources => SetupStep::Resources,
                        },
                        fraction: update.fraction,
                        message: update.message,
                    })
                },
                cancel,
            )?
        }
    };
    note(rel, &minecraft, Some(true))?;
    Ok(Ready { engine, resources })
}

fn starting(step: SetupStep) -> SetupProgress {
    SetupProgress { step, fraction: 0.0, message: String::new() }
}

fn note(rel: &str, minecraft: &str, prepared: Option<bool>) -> Result<()> {
    let cfg = content::instance_config(&instances::dir_of(rel)?)?;
    let prepared = prepared.unwrap_or(cfg.prepared);
    if cfg.game_version == minecraft && cfg.prepared == prepared {
        return Ok(());
    }
    instances::update(rel, |cfg| {
        cfg.game_version = minecraft.to_string();
        cfg.prepared = prepared;
    })
}

fn ensure_engine(
    version: &str,
    progress: SetupProgressFn<'_>,
    cancel: &AtomicBool,
) -> Result<Engine> {
    if let Some(engine) = installed_engine(version)? {
        return Ok(engine);
    }
    // A build an instance names can be older than the days the list covers:
    // its release is paged for deeper — to a bound — before the answer is
    // that it is gone, and the mod SDK pinned beside it comes along, so
    // its native mods can still be built.
    let release = find_engine_release(version, cancel)?.with_context(|| {
        format!(
            "Horizon {version} can no longer be downloaded: Horizon keeps only its more \
             recent builds. Choose another version with Customise instance."
        )
    })?;
    let report = |done: u64, total: u64| {
        progress(SetupProgress {
            step: SetupStep::Engine,
            fraction: (done as f32 / total.max(1) as f32).clamp(0.0, 1.0),
            message: format!("{} / {} MB", done >> 20, total >> 20),
        })
    };
    install_engine(&release, &report, cancel)
}

/// Turn off what the Horizon index took down since it was installed, and
/// return it. Without a connection the saved index decides; without a saved
/// one there is nothing to go by.
pub fn turn_off_taken_down(rel: &str, online: bool) -> Result<Vec<InstalledContent>> {
    let fresh = online
        .then(|| load_index_blocking(Provider::Horizon, false))
        .and_then(|loaded| {
            loaded.map_err(|e| tracing::warn!("Horizon index before the start: {e:#}")).ok()
        });
    match fresh.or_else(|| cached_index_blocking(Provider::Horizon)) {
        Some(loaded) => content::turn_off_revoked_blocking(&loaded.index, rel),
        None => Ok(Vec::new()),
    }
}

/// The native mods that are turned on in the instance at `rel`.
pub fn enabled_native_mods(rel: &str) -> Result<Vec<NativeMod>> {
    let game = content::game_dir(rel)?;
    let files: Vec<PathBuf> = content::list_installed_blocking(rel)?
        .into_iter()
        .filter(|item| item.native && item.enabled == Some(true))
        .map(|item| game.join(item.file))
        .collect();
    read_native_mods(&files)
}

/// Did the player already allow exactly these mod files for this engine? A
/// finished build says so: it is only ever made with their permission, and its
/// name covers the engine and the contents of every mod.
pub fn allowed_before(dirs: &NativeDirs, engine_version: &str, mods: &[NativeMod]) -> bool {
    !mods.is_empty() && find_build(dirs, &build_name(engine_version, mods)).is_some()
}

/// The game with `mods` built in, from an earlier build or a new one. The
/// worlds of the instance are checked either way.
pub fn build_native(
    ready: &Ready,
    rel: &str,
    mods: &[NativeMod],
    consent: &NativeConsent,
    back_up_worlds: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(NativeProgress),
) -> std::result::Result<NativeBuild, NativeError> {
    let instance_dir: &Path = &content::game_dir(rel)?;
    let request = BuildRequest {
        engine_version: &ready.engine.version,
        engine_dir: &ready.engine.dir,
        resources_dir: &ready.resources,
        instance_dir,
        mods,
        consent: Some(consent),
        back_up_worlds,
    };
    build_blocking(&request, &NativeDirs::of_launcher()?, cancel, progress)
}
