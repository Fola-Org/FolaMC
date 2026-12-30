//! Help text for the unified FolaMC CLI.
//!
//! Every synopsis, usage line and option list is generated from the option
//! table in [`super::flags`]; only the prose is written here.

use super::flags::Spec;
use super::{spec, Action, EngineMode};

/// Columns a help line is wrapped at.
const WIDTH: usize = 100;
/// Where an option's help text starts in an option list.
const HELP_COLUMN: usize = 32;

/// The engine commands, in help order.
const ENGINE_COMMANDS: [Action; 6] = [
    Action::ShowInstances,
    Action::Install,
    Action::Prepare,
    Action::Play,
    Action::Update,
    Action::Server,
];

/// The commands both engines share, in help order.
const SHARED_COMMANDS: [Action; 5] = [
    Action::Account,
    Action::Settings,
    Action::Skin,
    Action::Logs,
    Action::ShareLog,
];

/// Word-wrap `text` (a full line) to `WIDTH` columns; every line after the
/// first starts with `indent`.
fn wrap(text: &str, indent: &str) -> String {
    if text.len() <= WIDTH {
        return text.to_string();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + word.len() > WIDTH {
            lines.push(std::mem::take(&mut line));
        }
        if line.is_empty() && !lines.is_empty() {
            line.push_str(indent);
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.join("\n")
}

/// ` <version|latest> [-l/--loader <…>] [--loader-version <v>]`: a command's
/// positional hint and options, from the table; empty when it takes neither.
fn tail(spec: &Spec) -> String {
    let mut tail = String::new();
    if !spec.args.is_empty() {
        tail.push(' ');
        tail.push_str(spec.args);
    }
    if !spec.flags.is_empty() {
        tail.push(' ');
        tail.push_str(&spec.usage());
    }
    tail
}

pub fn usage_line(mode: EngineMode, action: Action) -> String {
    let m = mode.as_str();
    let command = action.canonical();
    let tail = tail(spec(mode, action));
    format!(
        "Usage: folamc executables {m} {command}{tail}\n       folamc --{m} --{command}{tail} [--json]"
    )
}

/// `  java install <version|latest> [-l/--loader <…>]`, wrapped under the
/// command's name.
fn synopsis(label: &str, spec: &Spec) -> String {
    let indent = format!("{}  ", " ".repeat(label.len() + 2));
    wrap(&format!("  {label}{}", tail(spec)), &indent)
}

/// A command's option list: one entry per option with its help line.
fn options(spec: &Spec) -> String {
    if spec.flags.is_empty() {
        return String::new();
    }
    let help_indent = " ".repeat(HELP_COLUMN);
    let spelling_width = HELP_COLUMN - 8;
    let mut out = String::from("      Options:\n");
    for flag in spec.flags {
        let spelling = flag.spelling();
        if spelling.len() <= spelling_width {
            out.push_str(&wrap(
                &format!("        {spelling:<width$}{}", flag.help, width = spelling_width),
                &help_indent,
            ));
        } else {
            out.push_str(&format!("        {spelling}\n"));
            out.push_str(&wrap(&format!("{help_indent}{}", flag.help), &help_indent));
        }
        out.push('\n');
    }
    out
}

/// One command in the per-mode help: its synopsis, what it does and every
/// option with its help line.
fn detailed(label: &str, spec: &Spec, prose: &[&str]) -> String {
    let mut out = synopsis(label, spec);
    out.push('\n');
    for line in prose {
        out.push_str(&wrap(&format!("      {line}"), "      "));
        out.push('\n');
    }
    out.push_str(&options(spec));
    out
}

/// One command in `folamc --help`: its synopsis and one line about it.
fn brief(label: &str, spec: &Spec, summary: &str) -> String {
    let indent = format!("{}  ", " ".repeat(label.len() + 2));
    let mut out = synopsis(label, spec);
    out.push('\n');
    out.push_str(&wrap(&format!("{indent}{summary}"), &indent));
    out.push('\n');
    out
}

/// One line about a command, for `folamc --help`.
fn summary(mode: EngineMode, action: Action) -> &'static str {
    match (mode, action) {
        (EngineMode::Java, Action::ShowInstances) => "List launcher/java/instances entries",
        (EngineMode::Java, Action::Install) => "Create an instance (optionally with a mod loader) and prepare it",
        (EngineMode::Java, Action::Prepare) => "Prepare vanilla or modded runtime files",
        (EngineMode::Java, Action::Play) => "Launch a prepared instance (online or offline)",
        (EngineMode::Java, Action::Update) => "Check FolaMC's release/beta update channel",
        (EngineMode::Java, Action::Server) => "Dedicated Java server hosts (paper, fabric, forge, ...)",
        (EngineMode::Rust, Action::ShowInstances) => "List launcher/rust/instances entries",
        (EngineMode::Rust, Action::Install) => "Download a Horizon release for this platform, verify SHA256SUMS, unpack it and create an instance",
        (EngineMode::Rust, Action::Prepare) => "Prepare Horizon resources with horizon-prepare",
        (EngineMode::Rust, Action::Play) => "Launch Horizon with the active Microsoft session",
        (EngineMode::Rust, Action::Update) => "Check horizon-rust/horizon's nightly release; install a new dated build folder and keep the old one",
        (EngineMode::Rust, Action::Server) => "Dedicated Rust server hosts (horizon, sunrise, pumpkin, steel)",
        (_, Action::Account) => "List, sign in, sign out, switch or create offline accounts",
        (_, Action::Settings) => "Show settings, or apply key=value changes",
        (_, Action::Skin) => "Show/upload the account skin, or set/clear the cape",
        (_, Action::Logs) => "Print an instance's or server's latest log",
        (_, Action::ShareLog) => "Upload the latest log to mclo.gs (with private data scrubbed)",
    }
}

/// What a command does, for `folamc --<mode> --help`.
fn description(mode: EngineMode, action: Action) -> &'static [&'static str] {
    match (mode, action) {
        (EngineMode::Java, Action::ShowInstances) => &["List instances under launcher/java/instances"],
        (EngineMode::Java, Action::Install) => &[
            "Create a Java instance and prepare it (default). \"latest\" resolves the newest stable Minecraft release.",
        ],
        (EngineMode::Java, Action::Prepare) => &["Prepare all instances, or one instance (vanilla + loader)."],
        (EngineMode::Java, Action::Play) => &[
            "Launch the newest (or named) prepared instance. Online launches refresh the active Microsoft session; offline launches use the active non-Microsoft account, or an offline profile when built with offline-login.",
        ],
        (EngineMode::Java, Action::Update) => {
            &["Check FolaMC's update channel. --download saves the installer; --install runs it."]
        }
        (EngineMode::Java, Action::Server) => &[
            "Manage dedicated Java server hosts (default software: paper):",
            "server list             List every host",
            "server create <name>    Create a host; every option below belongs to this form, and it needs --accept-eula",
            "server start <name>     Start the host",
            "server delete <name>    Delete the host (the shared engine store is kept)",
        ],
        (EngineMode::Rust, Action::ShowInstances) => &[
            "List instances under launcher/rust/instances, plus the active Horizon build and whether resources are prepared.",
        ],
        (EngineMode::Rust, Action::Install) => &[
            "Download this platform's Horizon archive, verify its SHA-256 against SHA256SUMS, unpack it into its own folder under launcher/rust/horizon/, activate it, and create a Horizon instance. \"latest\" follows the rolling nightly.",
        ],
        (EngineMode::Rust, Action::Prepare) => &[
            "Run horizon-prepare --check; when resources are missing or stale, ensure the pinned Minecraft files and server jar, then run horizon-prepare --prepare --complete.",
        ],
        (EngineMode::Rust, Action::Play) => &[
            "Launch Horizon through horizon-client with the active Microsoft session passed on standard input. Requires prepared resources (run `folamc --rust --prepare`).",
        ],
        (EngineMode::Rust, Action::Update) => &[
            "Check horizon-rust/horizon's newest nightly release. When a newer release exists, unpack it into a new build folder, keep the old build, and mark instances for re-preparation.",
        ],
        (EngineMode::Rust, Action::Server) => &[
            "Manage dedicated Rust server hosts (default software: pumpkin):",
            "server list             List every host",
            "server create <name>    Create a host; every option below belongs to this form, and it needs --accept-eula",
            "server start <name>     Start the host",
            "server delete <name>    Delete the host (the shared engine store is kept)",
        ],
        (_, Action::Account) => &[
            "List saved accounts, sign in with Microsoft, sign out, switch the active account, or create or activate an offline profile (offline-login builds).",
        ],
        (_, Action::Settings) => &[
            "Print every setting as key=value, or apply key=value changes. Aliases like language and accent-color are persisted without losing unknown keys.",
        ],
        (_, Action::Skin) => &[
            "Show the active account's current skin, upload a 64x64 or 64x32 skin to the account (optionally saved to the skin library), or set, clear or list the account's Mojang capes.",
        ],
        (_, Action::Logs) => &["Print the latest game or server log (the last 200 lines), or the newest crash report."],
        (_, Action::ShareLog) => &["Upload the latest log to mclo.gs and print the URL and its delete token."],
    }
}

/// The engine's commands for `folamc --help`: each synopsis and one line.
fn brief_commands(mode: EngineMode, engine: &str) -> String {
    let mut out = String::new();
    for action in ENGINE_COMMANDS {
        out.push_str(&brief(
            &format!("{engine} {}", action.canonical()),
            spec(mode, action),
            summary(mode, action),
        ));
    }
    out
}

/// The commands both engines share, for `folamc --help`.
fn brief_shared_commands() -> String {
    let mut out = String::new();
    for action in SHARED_COMMANDS {
        out.push_str(&brief(
            action.canonical(),
            spec(EngineMode::Java, action),
            summary(EngineMode::Java, action),
        ));
    }
    out
}

/// The engine's commands for `folamc --<mode> --help`, each with every option.
fn detailed_commands(mode: EngineMode) -> String {
    let mut out = String::new();
    for action in ENGINE_COMMANDS {
        out.push_str(&detailed(
            action.canonical(),
            spec(mode, action),
            description(mode, action),
        ));
    }
    out
}

/// The shared commands for `folamc --<mode> --help`, each with every option.
fn detailed_shared_commands(mode: EngineMode) -> String {
    let mut out = String::new();
    for action in SHARED_COMMANDS {
        out.push_str(&detailed(
            action.canonical(),
            spec(mode, action),
            description(mode, action),
        ));
    }
    out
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

Options
  Every option has a long form and most a short one; both are shown together
  as -x/--long. A value follows after a space or an equals sign (-l fabric,
  -l=fabric, --loader fabric, --loader=fabric are the same option), and `--`
  ends the options. `folamc --java --help` and `folamc --rust --help` describe
  every option of every command.

Examples
  folamc executables java show-instances
  folamc executables rust show-instances
  folamc --java --show-instances
  folamc --rust --show-instances
  folamc --java --prepare
  folamc --java --play
  folamc executables java install 1.21 -l fabric -n "Fabric 1.21"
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
{java_commands}
Rust engine commands (Horizon)
{rust_commands}
Shared commands (either mode; the mode selects which instances/logs are used)
{shared_commands}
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
        verid = crate::version::verid(),
        java_commands = brief_commands(EngineMode::Java, "java"),
        rust_commands = brief_commands(EngineMode::Rust, "rust"),
        shared_commands = brief_shared_commands(),
    )
}

pub fn mode(mode: EngineMode) -> String {
    let m = mode.as_str();
    format!(
        r#"FolaMC CLI - {label} mode

Usage
  folamc executables {m} <command> [args...]
  folamc --{m} --<command> [args...]

Options are written -x/--long; a value follows after a space or an equals
sign, and `--` ends the options.

{engine_section}
Shared commands (work in {m} mode; the mode selects instances/logs)
{shared_section}
Global options
  --json        Machine-readable JSON output where supported
  -h, --help    Show this help
  -V, --version Print the launcher version

Java data files live under launcher/java/instances; Horizon builds, resources
and instances live under launcher/rust. Run `folamc --help` for both syntaxes
and examples."#,
        label = mode_label(mode),
        m = m,
        engine_section = format!("{}\n{}", mode_label(mode), detailed_commands(mode)),
        shared_section = detailed_shared_commands(mode),
    )
}

fn mode_label(mode: EngineMode) -> &'static str {
    match mode {
        EngineMode::Java => "Java engine",
        EngineMode::Rust => "Rust engine (Horizon)",
    }
}
