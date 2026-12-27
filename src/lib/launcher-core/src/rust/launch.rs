//! Starting a Rust instance with Horizon.
//!
//! The account's session goes to the game's standard input and nowhere else:
//! not to its command line, a file or the log.

use anyhow::{bail, Context, Result};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;

use crate::config;
use crate::java::javamanager::safe_join;
use crate::java::launch::LaunchAccount;
use crate::rust::prepare::api::LaunchApi;
use crate::rust::prepare::process::hide_console;

const CRASH_REPORT_LINE: &str = "Horizon: crash report saved to ";
const NO_PING: &str = "HORIZON_NO_HEARTBEAT";
const NOT_SIGNED_IN_LINE: &str = "Horizon: not signed in: ";

/// Horizon is only for owners of Minecraft: Java Edition, so only for a
/// Microsoft account: FolaMC signs one in only when it owns the game.
pub fn require_owner(account: &LaunchAccount) -> Result<()> {
    let is_owner = account.user_type == "msa"
        && [&account.username, &account.uuid, &account.access_token]
            .iter()
            .all(|value| !value.is_empty());
    if !is_owner {
        bail!(
            "Horizon needs a Microsoft account that owns Minecraft: Java Edition. \
             Offline and Ely.By accounts cannot play it. Add one in Settings ▸ Accounts first."
        );
    }
    Ok(())
}

/// What the game opens at start.
#[derive(Clone, Debug, PartialEq)]
pub enum QuickPlay {
    /// A world, by its folder name in `saves/`.
    World(String),
    /// A server, as `host` or `host:port`.
    Server(String),
}

/// The window and the start of one launch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HorizonOptions {
    /// Width and height; `None` leaves them to the game.
    pub window_size: Option<(u32, u32)>,
    pub fullscreen: bool,
    pub quick_play: Option<QuickPlay>,
    /// Allow Horizon's anonymous "I'm playing" ping.
    pub count_me: bool,
}

/// A checked command that starts the game. Holds no account data.
#[derive(Clone, Debug, PartialEq)]
pub struct HorizonLaunchPlan {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The instance's game folder, where the game runs and keeps everything.
    pub game_dir: PathBuf,
    pub count_me: bool,
}

/// The game folder of the Rust instance at `rel` (`<name>` or `<group>/<name>`):
/// its saves, options, mods and logs.
pub fn game_dir(rel: &str) -> Result<PathBuf> {
    let root = config::rust_instances_dir()?;
    let dir = safe_join(&root, rel).context("invalid instance folder")?;
    if dir == root || rel.contains(':') {
        bail!("invalid instance folder");
    }
    Ok(dir.join("minecraft"))
}

/// Plan the start of the instance at `rel`. `client` is `Engine::client` or
/// the client of a native build. `resources` is the folder
/// `prepare::prepared_resources` or `prepare::prepare_engine` returned for the
/// engine, or for the one the native build was made from. Asks the client what
/// it accepts, so call it from a background executor.
pub fn plan_launch(
    client: &Path,
    resources: &Path,
    rel: &str,
    options: &HorizonOptions,
    cancel: &AtomicBool,
) -> Result<HorizonLaunchPlan> {
    let game_dir = game_dir(rel)?;
    let api = LaunchApi::ask(client, cancel)?;
    Ok(HorizonLaunchPlan {
        program: client.to_path_buf(),
        args: launch_args(&api, resources, &game_dir, options)?,
        game_dir,
        count_me: options.count_me,
    })
}

fn launch_args(
    api: &LaunchApi,
    resources: &Path,
    game_dir: &Path,
    options: &HorizonOptions,
) -> Result<Vec<OsString>> {
    api.require(&["--resources", "--game-dir", "--home", "--session-stdin"])?;
    let mut args: Vec<OsString> = Vec::new();
    for (option, path) in [
        ("--resources", resources),
        ("--game-dir", game_dir),
        ("--home", game_dir),
    ] {
        args.extend([option.into(), path.into()]);
    }
    if let Some((width, height)) = options.window_size {
        for (option, size) in [("--width", width), ("--height", height)] {
            if api.accepts(option) {
                args.extend([option.into(), size.to_string().into()]);
            }
        }
    }
    if options.fullscreen && api.accepts("--fullscreen") {
        args.push("--fullscreen".into());
    }
    if let Some(quick_play) = &options.quick_play {
        let (option, target) = match quick_play {
            QuickPlay::World(world) => ("--quickPlaySingleplayer", world),
            QuickPlay::Server(server) => ("--quickPlayMultiplayer", server),
        };
        api.require(&[option])?;
        args.extend([option.into(), target.into()]);
    }
    args.push("--session-stdin".into());
    Ok(args)
}

fn session_json(account: &LaunchAccount) -> Vec<u8> {
    serde_json::json!({
        "name": account.username,
        "uuid": account.uuid,
        "access_token": account.access_token,
        "user_type": "msa",
    })
    .to_string()
    .into_bytes()
}

/// Start the game for `account`. Its stdout and stderr are pipes the caller
/// has to read; keep the last stderr lines for [`HorizonExit::new`].
pub fn spawn_horizon(plan: &HorizonLaunchPlan, account: &LaunchAccount) -> Result<Child> {
    require_owner(account)?;
    std::fs::create_dir_all(&plan.game_dir)
        .with_context(|| format!("creating {}", plan.game_dir.display()))?;
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(&plan.game_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if plan.count_me {
        command.env_remove(NO_PING);
    } else {
        command.env(NO_PING, "1");
    }
    hide_console(&mut command);
    let mut child = command.spawn().context("Could not start Horizon")?;
    if let Some(mut stdin) = child.stdin.take() {
        let session = session_json(account);
        // On a thread: a game that never reads must not block the launcher.
        // One that ended already tells why through its exit code.
        std::thread::spawn(move || {
            if let Err(e) = stdin.write_all(&session) {
                tracing::warn!("Horizon did not take the session: {}", e.kind());
            }
        });
    }
    Ok(child)
}

/// How a game ended.
#[derive(Clone, Debug, PartialEq)]
pub enum HorizonExit {
    /// The player quit.
    Quit,
    /// The game stopped on an error.
    Crashed { report: Option<PathBuf> },
    /// The game did not take FolaMC's command line.
    Refused { reason: String },
    /// The game was ended from outside, or with a code Horizon does not name.
    Stopped { code: Option<i32> },
}

impl HorizonExit {
    /// Read the exit code (`None`: ended by a signal) and the last lines the
    /// game wrote to stderr.
    pub fn new(code: Option<i32>, stderr: &[String]) -> Self {
        match code {
            Some(0) => Self::Quit,
            Some(1 | 101) => Self::Crashed {
                report: stderr
                    .iter()
                    .rev()
                    .find_map(|line| line.trim().strip_prefix(CRASH_REPORT_LINE))
                    .map(PathBuf::from),
            },
            Some(2) => Self::Refused {
                reason: stderr
                    .iter()
                    .find_map(|line| line.trim().strip_prefix("Horizon: "))
                    .or_else(|| stderr.last().map(|line| line.trim()))
                    .unwrap_or_default()
                    .to_string(),
            },
            code => Self::Stopped { code },
        }
    }

    /// What to tell the player; `None` when there is nothing to tell.
    pub fn message(&self) -> Option<String> {
        Some(match self {
            Self::Quit => return None,
            Self::Crashed { report: Some(path) } => format!(
                "Horizon stopped because of an error. The crash report is {}",
                path.display()
            ),
            Self::Crashed { report: None } => {
                "Horizon stopped because of an error and saved no crash report.".into()
            }
            Self::Refused { reason } => {
                format!("Horizon refused to start, a bug in FolaMC: {reason}")
            }
            Self::Stopped { code: Some(code) } => {
                format!("Horizon stopped unexpectedly (code {code}).")
            }
            Self::Stopped { code: None } => "Horizon was stopped.".into(),
        })
    }
}

/// The warning in a stderr line that says the game could not use the account:
/// it runs on, but online servers will refuse the player.
pub fn sign_in_warning(line: &str) -> Option<String> {
    let reason = line.trim().strip_prefix(NOT_SIGNED_IN_LINE)?;
    Some(format!(
        "Horizon could not sign in, so online servers will refuse you: {reason}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(user_type: &'static str, token: &str) -> LaunchAccount {
        LaunchAccount {
            username: "Alex".into(),
            uuid: "069a79f444e94726a5befca90e38aaf5".into(),
            access_token: token.into(),
            user_type,
            offline: false,
        }
    }

    fn api(options: &[&str]) -> LaunchApi {
        let options: Vec<_> = options
            .iter()
            .map(|name| serde_json::json!({"name": name, "value": null}))
            .collect();
        let reply = serde_json::json!({"launch_api": "0.1.1", "options": options});
        LaunchApi::parse(&reply.to_string()).unwrap()
    }

    const NEEDED: [&str; 4] = ["--resources", "--game-dir", "--home", "--session-stdin"];

    fn args(options: &[&str], wanted: &HorizonOptions) -> Result<Vec<OsString>> {
        launch_args(&api(options), Path::new("res"), Path::new("game"), wanted)
    }

    #[test]
    fn only_a_microsoft_account_may_play() {
        assert!(require_owner(&account("msa", "token")).is_ok());
        for other in [account("legacy", "token"), account("msa", "")] {
            let error = require_owner(&other).unwrap_err().to_string();
            assert!(error.contains("Microsoft account"), "{error}");
        }
    }

    #[test]
    fn the_command_line_is_the_guides() {
        let mut options = NEEDED.to_vec();
        options.extend(["--width", "--height", "--fullscreen", "--quickPlayMultiplayer"]);
        let wanted = HorizonOptions {
            window_size: Some((1280, 720)),
            fullscreen: true,
            quick_play: Some(QuickPlay::Server("example.org:25565".into())),
            count_me: false,
        };

        assert_eq!(
            args(&options, &wanted).unwrap(),
            [
                "--resources", "res", "--game-dir", "game", "--home", "game", "--width", "1280",
                "--height", "720", "--fullscreen", "--quickPlayMultiplayer", "example.org:25565",
                "--session-stdin",
            ]
        );
    }

    #[test]
    fn options_a_build_does_not_list_are_not_passed() {
        let wanted = HorizonOptions {
            window_size: Some((1280, 720)),
            fullscreen: true,
            ..Default::default()
        };

        assert_eq!(
            args(&NEEDED, &wanted).unwrap(),
            ["--resources", "res", "--game-dir", "game", "--home", "game", "--session-stdin"]
        );
        assert!(args(&NEEDED[..3], &wanted).is_err());
        let world = HorizonOptions {
            quick_play: Some(QuickPlay::World("New World".into())),
            ..Default::default()
        };
        assert!(args(&NEEDED, &world).is_err());
    }

    #[test]
    fn exits_become_messages() {
        let lines = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        let crash = lines(&["panicked", "Horizon: crash report saved to C:/a b/crash.txt"]);

        assert_eq!(HorizonExit::new(Some(0), &crash).message(), None);
        for code in [1, 101] {
            let exit = HorizonExit::new(Some(code), &crash);
            assert_eq!(exit, HorizonExit::Crashed { report: Some("C:/a b/crash.txt".into()) });
            assert!(exit.message().unwrap().ends_with("C:/a b/crash.txt"));
        }
        assert_eq!(
            HorizonExit::new(Some(1), &[]),
            HorizonExit::Crashed { report: None }
        );
        let refused = HorizonExit::new(Some(2), &lines(&["Horizon: --width: not a number", "usage"]));
        assert_eq!(refused, HorizonExit::Refused { reason: "--width: not a number".into() });
        assert!(refused.message().unwrap().contains("--width"));
        assert!(HorizonExit::new(None, &[]).message().unwrap().contains("stopped"));
        assert!(HorizonExit::new(Some(75), &[]).message().unwrap().contains("75"));
    }

    #[test]
    fn a_failed_sign_in_is_noticed() {
        let warning = sign_in_warning("Horizon: not signed in: no name").unwrap();

        assert!(warning.ends_with("no name"), "{warning}");
        assert_eq!(sign_in_warning("Horizon: loading"), None);
    }
}
