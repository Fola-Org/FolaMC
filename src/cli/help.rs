//! Help text for the unified FolaMC CLI.

use super::{Action, EngineMode};

pub fn usage_line(mode: EngineMode, action: Action) -> String {
    let m = mode.as_str();
    let both = match action {
        Action::ShowInstances => format!(
            "folamc executables {m} show-instances\n  folamc --{m} --show-instances"
        ),
        Action::Prepare => format!(
            "folamc executables {m} prepare [--instance <slug|name>]\n  folamc --{m} --prepare [--instance <slug|name>]"
        ),
        Action::Install => match mode {
            EngineMode::Java => format!(
                "folamc executables java install <version|latest> [--loader <vanilla|fabric|forge|neoforge|quilt>] [--loader-version <v>] [--name <name>] [--group <group>] [--no-prepare]\n  folamc --java --install <version|latest> [--loader <loader>] [--loader-version <v>] [--name <name>] [--group <group>] [--no-prepare]"
            ),
            EngineMode::Rust => format!(
                "folamc executables rust install <latest|nightly|nightly-YYYY-MM-DD> [--name <name>] [--no-instance]\n  folamc --rust --install <latest|nightly|nightly-YYYY-MM-DD> [--name <name>] [--no-instance]"
            ),
        },
        Action::Update => match mode {
            EngineMode::Java => format!(
                "folamc executables java update [--beta] [--download] [--install]\n  folamc --java --update [--beta] [--download] [--install]"
            ),
            EngineMode::Rust => format!(
                "folamc executables rust update\n  folamc --rust --update"
            ),
        },
        Action::Play => match mode {
            EngineMode::Java => format!(
                "folamc executables java play [--instance <slug|name>] [--offline] [--offline-name <name>] [--width <n>] [--height <n>]\n  folamc --java --play [--instance <slug|name>] [--offline] [--offline-name <name>] [--width <n>] [--height <n>]"
            ),
            EngineMode::Rust => format!(
                "folamc executables rust play [--instance <slug|name>] [--fullscreen] [--width <n>] [--height <n>] [--quick-play-singleplayer <world>] [--quick-play-multiplayer <host[:port]>] [--player-dir <dir>] [--developer-single-player]\n  folamc --rust --play [--instance <slug|name>] [--fullscreen] [--width <n>] [--height <n>] [--quick-play-singleplayer <world>] [--quick-play-multiplayer <host[:port]>] [--player-dir <dir>] [--developer-single-player]"
            ),
        },
        Action::Server => format!(
            "folamc executables {m} server [list|create <name>|start <name>|delete <name>]\n  folamc --{m} --server [list|create <name>|start <name>|delete <name>]"
        ),
        Action::Account => "folamc --<java|rust> --account [list|sign-in|sign-out|switch <name>|offline <name>]".to_string(),
        Action::Settings => "folamc --<java|rust> --settings [key=value ...]".to_string(),
        Action::Skin => "folamc --<java|rust> --skin [show|--upload <skin.png> [--slim] [--save]|--cape <id|none|list>]".to_string(),
        Action::Logs => "folamc --<java|rust> --logs [--instance <slug|name>] [--server <name>] [--lines <n>] [--crash]".to_string(),
        Action::ShareLog => "folamc --<java|rust> --share-log [--instance <slug|name>] [--server <name>] [--lines <n>]".to_string(),
    };
    let json = if matches!(
        action,
        Action::ShowInstances
            | Action::Prepare
            | Action::Play
            | Action::Settings
            | Action::Account
            | Action::Skin
            | Action::Logs
            | Action::ShareLog
            | Action::Server
            | Action::Update
            | Action::Install
    ) {
        " [--json]"
    } else {
        ""
    };
    format!("Usage: {both}{json}")
}

pub fn top() -> String {
    format!(
        r#"FolaMC {version} ({verid}) - unified launcher CLI

FolaMC ships two engines behind one command surface:
  java   the standard Java Minecraft engine (instances, preparation, launch)
  rust   the Rust/Horizon engine (Horizon builds, resources, launch)

Two equivalent syntax styles
  Positional:  folamc executables <java|rust> <command> [args...]
  Flags:       folamc --<java|rust> --<command> [args...]

Examples
  folamc executables java show-instances
  folamc executables rust show-instances
  folamc --java --show-instances
  folamc --rust --show-instances
  folamc --java --prepare
  folamc --java --play
  folamc --java --skin --upload path/to/skin.png
  folamc --rust --update
  folamc --java --settings language=en accent-color=blue

Commands (both engines share these names)
  show-instances   List instances for the selected engine
  install          Create an instance / install an engine build
  prepare          Download and prepare an instance's runtime files
  play             Launch an instance
  server           Manage and start dedicated server hosts
  update           Check for (and optionally download) launcher / Horizon updates
  account          List, sign in, sign out, switch or create offline accounts
  settings         Show settings, or apply key=value changes
  skin             Show/upload the account skin, or set/clear the cape
  logs             Print an instance's or server's latest log
  share-log        Upload the latest log to mclo.gs (with private data scrubbed)

Java engine commands
  java show-instances              List launcher/java/instances entries
  java install <version|latest>    Create an instance (optionally with a mod loader) and prepare it
  java prepare [--instance <name>] Prepare vanilla or modded runtime files
  java play [--instance <name>]    Launch a prepared instance (online or offline)
  java update [--download]         Check FolaMC's release/beta update channel
  java server ...                  Dedicated Java server hosts (paper, fabric, forge, ...)

Rust engine commands (Horizon)
  rust show-instances              List launcher/rust/instances entries
  rust install <latest|nightly|nightly-YYYY-MM-DD>
                                   Download a Horizon release for this platform, verify
                                   SHA256SUMS, unpack it and create an instance
  rust prepare [--instance <name>] [--server-jar <path>] [--java-home <dir>]
                                   [--minecraft-dir <dir>] [--force]
                                   Prepare Horizon resources with horizon-prepare
  rust play [--instance <name>] [--fullscreen] [--width <n>] [--height <n>]
            [--quick-play-singleplayer <world>]
            [--quick-play-multiplayer <host[:port]>] [--player-dir <dir>]
            [--developer-single-player]
                                   Launch Horizon with the active Microsoft session
  rust update                      Check horizon-rust/horizon's nightly release; install
                                   a new dated build folder and keep the old one
  rust server ...                  Dedicated Rust server hosts (horizon, sunrise, pumpkin, steel)

Shared commands (either mode; the mode selects which instances/logs are used)
  account list
  account sign-in                  Microsoft device-code sign-in
  account sign-out                 Clear the active session (saved accounts stay)
  account switch <name>            Make a saved account active
  account offline <name>           Create/activate an offline profile (offline-login builds)
  settings                         Print every setting as key=value
  settings [key=value ...]         Apply one or more settings (aliases like language and
                                   accent-color are persisted without losing unknown keys)
  skin                             Show the active account's current skin
  skin --upload <file.png> [--slim] [--save]
                                   Upload a 64x64 or 64x32 skin to the account
  skin --cape <id|none|list>       Set/clear/list the account's Mojang capes
  logs [--lines <n>] [--crash]     Print the latest game/server log (default 200 lines)
  share-log                        Upload the latest log to mclo.gs and print URL + delete token

Global options
  --json        Machine-readable JSON output where the command supports it
  -h, --help    Show this help (also: folamc --java --help, folamc --rust --help)
  -V, --version Print the launcher version

Environment
  FOLAMC_HOME                       Override the launcher data folder (DAYZ_MC_HOME is the old name)
  FOLAMC_HORIZON_BUILD              Folder holding horizon-client and horizon-prepare
  HORIZON_CLIENT / HORIZON_PREPARE  Explicit Horizon binary paths
  FOLAMC_PASTE_URL                  Override the mclo.gs upload endpoint (tests)

Data layout (under the FolaMC data folder)
  launcher/java/instances/<slug>/           Java instances (instance.json, minecraft/)
  launcher/rust/instances/<slug>/           Horizon instances (game-dir and home)
  launcher/rust/horizon/<build>/            Unpacked Horizon builds (old builds kept)
  launcher/rust/resources/                  Prepared Horizon resources
  launcher/assets/                          Shared Minecraft assets, libraries, versions
  launcher/server/                          Dedicated server hosts and shared engine store

Run with no arguments to open the graphical launcher."#,
        version = crate::version::version(),
        verid = crate::version::verid()
    )
}

pub fn mode(mode: EngineMode) -> String {
    let m = mode.as_str();
    let engine_section = match mode {
        EngineMode::Java => {
            r#"Java engine
  show-instances     List instances under launcher/java/instances
  install <version|latest> [--loader <vanilla|fabric|forge|neoforge|quilt>]
                     [--loader-version <v>] [--name <name>] [--group <group>]
                     [--no-prepare]
                     Create a Java instance and prepare it (default). "latest"
                     resolves the newest stable Minecraft release.
  prepare [--instance <slug|name>]
                     Prepare all instances, or one instance (vanilla + loader).
  play [--instance <slug|name>] [--offline-name <name>]
                     Launch the newest (or named) prepared instance. Online
                     launches refresh the active Microsoft session; offline
                     launches use the active non-Microsoft account, or an
                     offline profile when built with offline-login.
  update [--beta] [--download] [--install]
                     Check FolaMC's update channel. --download saves the
                     installer; --install runs it.
  server ...         Manage dedicated Java server hosts (default software: paper).
                     server [list]
                     server create <name> [--software <slug>] [--mc-version <v>]
                           [--loader-version <v>] [--motd <text>] [--seed <text>]
                           [--gamemode survival|creative|adventure]
                           [--difficulty peaceful|easy|hard|hardcore]
                           [--join friends|everyone] [--offline-accounts]
                           [--accept-eula]
                     server start <name>
                     server delete <name>
"#
        }
        EngineMode::Rust => {
            r#"Rust engine (Horizon)
  show-instances     List instances under launcher/rust/instances, plus the
                     active Horizon build and whether resources are prepared.
  install <latest|nightly|nightly-YYYY-MM-DD> [--name <name>] [--no-instance]
                     Download this platform's Horizon archive, verify its
                     SHA-256 against SHA256SUMS, unpack it into its own folder
                     under launcher/rust/horizon/, activate it, and create a
                     Horizon instance. "latest" follows the rolling nightly.
  prepare [--instance <slug|name>] [--server-jar <jar>] [--java-home <dir>]
          [--minecraft-dir <dir>] [--force]
                     Run horizon-prepare --check; when resources are missing or
                     stale, ensure the pinned Minecraft files and server jar,
                     then run horizon-prepare --prepare --complete.
  play [--instance <slug|name>] [--fullscreen] [--width <n>] [--height <n>]
       [--quick-play-singleplayer <world>] [--quick-play-multiplayer <host[:port]>]
       [--player-dir <dir>] [--developer-single-player]
                     Launch Horizon through horizon-client with the active
                     Microsoft session passed on standard input. Requires
                     prepared resources (run `folamc --rust --prepare`).
  update             Check horizon-rust/horizon's newest nightly release. When a
                     newer release exists, unpack it into a new build folder,
                     keep the old build, and mark instances for re-preparation.
  server ...         Manage dedicated Rust server hosts (default software: horizon).
                     server [list]
                     server create <name> [--software horizon|sunrise|pumpkin|steel]
                           [--mc-version <v>] [--loader-version <v>]
                           [--motd <text>] [--seed <text>]
                           [--gamemode survival|creative|adventure]
                           [--difficulty peaceful|easy|hard]
                           [--join friends|everyone] [--offline-accounts]
                           [--accept-eula]
                     server start <name>
                     server delete <name>
"#
        }
    };
    format!(
        r#"FolaMC CLI - {mode} mode

Usage
  folamc executables {m} <command> [args...]
  folamc --{m} --<command> [args...]

{engine_section}
Shared commands (work in {mode} mode; the mode selects instances/logs)
  account [list|sign-in|sign-out|switch <name>|offline <name>]
  settings [key=value ...]
  skin [show|--upload <skin.png> [--slim] [--save]|--cape <id|none|list>]
  logs [--instance <slug|name>] [--server <name>] [--lines <n>] [--crash]
  share-log [--instance <slug|name>] [--server <name>] [--lines <n>]

Global options
  --json        Machine-readable JSON output where supported
  -h, --help    Show this help
  -V, --version Print the launcher version

Java data files live under launcher/java/instances; Horizon builds, resources
and instances live under launcher/rust. Run `folamc --help` for both syntaxes
and examples."#,
        mode = mode_label(mode),
        m = m
    )
}

fn mode_label(mode: EngineMode) -> &'static str {
    match mode {
        EngineMode::Java => "Java engine",
        EngineMode::Rust => "Rust engine (Horizon)",
    }
}
