//! Unified `folamc` command-line interface.
//!
//! Both accepted syntaxes normalize to the same [`Command`]:
//!
//! ```text
//! folamc executables <java|rust> <command> [args...]
//! folamc --<java|rust> --<command> [args...]
//! ```
//!
//! With no arguments the graphical launcher starts as before; CLI parsing
//! runs before tracing or GPUI start, so terminal output stays clean.
//!
//! Every command's options are declared once, in [`flags`]; the parser and
//! the help text both read that table.

mod flags;
mod help;
mod java_engine;
mod output;
mod rust_engine;
mod shared;

use std::fmt;

/// Which engine a command targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineMode {
    Java,
    Rust,
}

impl EngineMode {
    pub fn as_str(self) -> &'static str {
        match self {
            EngineMode::Java => "java",
            EngineMode::Rust => "rust",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        let token = token.trim().trim_start_matches('-').to_ascii_lowercase();
        match token.as_str() {
            "java" => Some(EngineMode::Java),
            "rust" => Some(EngineMode::Rust),
            _ => None,
        }
    }
}

impl fmt::Display for EngineMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Every command the unified CLI understands. The same set is exposed in
/// both modes; handlers decide which parts are engine-specific.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ShowInstances,
    Prepare,
    Install,
    Update,
    Play,
    Server,
    Account,
    Settings,
    Skin,
    Logs,
    ShareLog,
}

impl Action {
    pub fn from_token(token: &str) -> Option<Self> {
        let token = token
            .trim()
            .trim_start_matches('-')
            .to_ascii_lowercase()
            .replace('_', "-");
        match token.as_str() {
            "show-instances" | "instances" | "list-instances" => Some(Action::ShowInstances),
            "prepare" => Some(Action::Prepare),
            "install" => Some(Action::Install),
            "update" => Some(Action::Update),
            "play" | "launch" => Some(Action::Play),
            "server" | "servers" => Some(Action::Server),
            "account" | "accounts" => Some(Action::Account),
            "settings" | "setting" => Some(Action::Settings),
            "skin" | "skins" => Some(Action::Skin),
            "logs" | "log" => Some(Action::Logs),
            "share-log" | "share" => Some(Action::ShareLog),
            _ => None,
        }
    }

    /// The command's name as it is typed.
    pub fn canonical(self) -> &'static str {
        match self {
            Action::ShowInstances => "show-instances",
            Action::Prepare => "prepare",
            Action::Install => "install",
            Action::Update => "update",
            Action::Play => "play",
            Action::Server => "server",
            Action::Account => "account",
            Action::Settings => "settings",
            Action::Skin => "skin",
            Action::Logs => "logs",
            Action::ShareLog => "share-log",
        }
    }
}

/// One normalized CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub mode: EngineMode,
    pub action: Action,
    /// Arguments after the command (flags and values preserved in order).
    pub args: Vec<String>,
    /// Global `--json` switch (stripped from `args`).
    pub json: bool,
}

/// The result of parsing the raw argument list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Command(Command),
    Help(Option<EngineMode>),
    Version,
}

/// A usage/parse failure: the CLI prints the message, the relevant usage
/// line, and exits with code 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    pub message: String,
    pub usage: String,
    pub mode: Option<EngineMode>,
}

impl CliError {
    fn new(message: impl Into<String>, usage: impl Into<String>, mode: Option<EngineMode>) -> Self {
        Self {
            message: message.into(),
            usage: usage.into(),
            mode,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

const SYNTAX_USAGE: &str = "Usage: folamc executables <java|rust> <command> [args...]\n       folamc --<java|rust> --<command> [args...]";

/// Parse raw CLI arguments (without the program name).
pub fn parse_args(raw: &[String]) -> Result<Parsed, CliError> {
    if raw.is_empty() {
        return Ok(Parsed::Help(None));
    }

    // `--json` is a global switch. Strip it before routing so it works in
    // either syntax and before or after the command.
    let mut json = false;
    let mut args: Vec<String> = Vec::with_capacity(raw.len());
    for arg in raw {
        if arg == "--json" {
            json = true;
        } else {
            args.push(arg.clone());
        }
    }

    if args.is_empty() {
        // Only `--json` was given; there is no mode/command to route.
        return Err(CliError::new(
            "missing mode: expected 'java' or 'rust'",
            SYNTAX_USAGE,
            None,
        ));
    }

    // Help can appear anywhere: `--help`, `-h`, or a leading `help`.
    if args.iter().any(|a| a == "--help" || a == "-h")
        || args.first().map(String::as_str) == Some("help")
    {
        return Ok(Parsed::Help(help_mode_from_tokens(&args)));
    }

    if matches!(
        args.first().map(String::as_str),
        Some("--version" | "-V" | "version")
    ) {
        return Ok(Parsed::Version);
    }

    let first = args[0].as_str();

    if first == "executables" {
        let Some(mode_token) = args.get(1) else {
            return Err(CliError::new(
                "missing mode: expected 'java' or 'rust'",
                SYNTAX_USAGE,
                None,
            ));
        };
        let Some(mode) = EngineMode::from_token(mode_token) else {
            return Err(CliError::new(
                format!(
                    "invalid mode '{}' (expected 'java' or 'rust')",
                    mode_token.trim_start_matches('-')
                ),
                SYNTAX_USAGE,
                None,
            ));
        };
        let Some(command_token) = args.get(2) else {
            return Err(CliError::new(
                format!("missing command for {} mode", mode.as_str()),
                SYNTAX_USAGE,
                Some(mode),
            ));
        };
        let Some(action) = Action::from_token(command_token) else {
            return Err(CliError::new(
                format!(
                    "unknown command '{}' for {} mode",
                    command_token.trim_start_matches('-'),
                    mode.as_str()
                ),
                SYNTAX_USAGE,
                Some(mode),
            ));
        };
        let rest = args[3..].to_vec();
        return command(mode, action, rest, json);
    }

    if first.starts_with('-') {
        let Some(mode) = EngineMode::from_token(first) else {
            return Err(CliError::new(
                format!(
                    "invalid mode '{}' (expected 'java' or 'rust')",
                    first.trim_start_matches('-')
                ),
                SYNTAX_USAGE,
                None,
            ));
        };
        let Some(command_token) = args.get(1) else {
            return Err(CliError::new(
                format!("missing command for {} mode", mode.as_str()),
                SYNTAX_USAGE,
                Some(mode),
            ));
        };
        let Some(action) = Action::from_token(command_token) else {
            return Err(CliError::new(
                format!(
                    "unknown command '{}' for {} mode",
                    command_token.trim_start_matches('-'),
                    mode.as_str()
                ),
                SYNTAX_USAGE,
                Some(mode),
            ));
        };
        let rest = args[2..].to_vec();
        return command(mode, action, rest, json);
    }

    // A bare word: treat it as an attempted mode so the error names the
    // valid modes (`python` -> invalid mode 'python').
    Err(CliError::new(
        format!("invalid mode '{}' (expected 'java' or 'rust')", first),
        SYNTAX_USAGE,
        None,
    ))
}

fn help_mode_from_tokens(tokens: &[String]) -> Option<EngineMode> {
    let mut iter = tokens.iter();
    // Skip a leading `help`.
    if tokens.first().map(String::as_str) == Some("help") {
        iter.next();
    }
    for token in iter {
        if matches!(token.as_str(), "--help" | "-h") {
            continue;
        }
        if let Some(mode) = EngineMode::from_token(token) {
            return Some(mode);
        }
        // In style B the command is skipped; the mode flag was already seen.
        if token.starts_with('-') {
            continue;
        }
    }
    None
}

/// The option table of one command: the one place the parser and the help
/// text both read a command's options from.
pub(super) fn spec(mode: EngineMode, action: Action) -> &'static flags::Spec {
    let per_engine = |java: &'static flags::Spec, rust: &'static flags::Spec| match mode {
        EngineMode::Java => java,
        EngineMode::Rust => rust,
    };
    match action {
        Action::ShowInstances => &flags::SHOW_INSTANCES,
        Action::Install => per_engine(&flags::JAVA_INSTALL, &flags::RUST_INSTALL),
        Action::Prepare => per_engine(&flags::JAVA_PREPARE, &flags::RUST_PREPARE),
        Action::Play => per_engine(&flags::JAVA_PLAY, &flags::RUST_PLAY),
        Action::Update => per_engine(&flags::JAVA_UPDATE, &flags::RUST_UPDATE),
        Action::Server => &flags::SERVER,
        Action::Account => &flags::ACCOUNT,
        Action::Settings => &flags::SETTINGS,
        Action::Skin => &flags::SKIN,
        Action::Logs | Action::ShareLog => &flags::LOGS,
    }
}

fn command(
    mode: EngineMode,
    action: Action,
    args: Vec<String>,
    json: bool,
) -> Result<Parsed, CliError> {
    // Check the options here, against the same table the handler parses
    // with, so a bad option reports the usage line (exit code 2) before the
    // data layout is touched. The arguments reach the handler as typed.
    let usage = help::usage_line(mode, action);
    let positionals = spec(mode, action)
        .parse(&args)
        .map_err(|message| CliError::new(message, usage.clone(), Some(mode)))?
        .positionals;

    // `install` requires its version/build argument. Validate at parse time
    // so `folamc --java --install` reports the missing value with usage.
    if action == Action::Install {
        if positionals.is_empty() {
            let expected = match mode {
                EngineMode::Java => {
                    "missing required value for 'install' (expected a Minecraft version or 'latest')"
                }
                EngineMode::Rust => {
                    "missing required value for 'install' (expected 'latest' or a Horizon tag such as 'nightly')"
                }
            };
            return Err(CliError::new(expected, usage, Some(mode)));
        }
        if positionals.len() > 1 {
            return Err(CliError::new(
                format!(
                    "unexpected extra argument '{}' for 'install'",
                    positionals[1]
                ),
                usage,
                Some(mode),
            ));
        }
    }
    Ok(Parsed::Command(Command {
        mode,
        action,
        args,
        json,
    }))
}

/// Entry point called from `main()` before tracing/GUI startup. Returns
/// `None` when there are no CLI arguments (start the GUI), otherwise the
/// process exit code.
pub fn run_from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return None;
    }
    Some(run_with_args(&args))
}

/// Run one CLI invocation and return its process exit code.
pub fn run_with_args(args: &[String]) -> i32 {
    match parse_args(args) {
        Ok(Parsed::Help(mode)) => {
            print!("{}", mode.map(help::mode).unwrap_or_else(help::top));
            0
        }
        Ok(Parsed::Version) => {
            println!(
                "folamc {} ({})",
                crate::version::version(),
                crate::version::verid()
            );
            0
        }
        Ok(Parsed::Command(command)) => {
            // Make sure the data/launcher layout exists before handlers run.
            let setup = crate::launcher::data::ensure_initialized()
                .and_then(|_| crate::launcher::config::ensure_layout());
            let result = setup.and_then(|_| match command.mode {
                EngineMode::Java => java_engine::handle(&command),
                EngineMode::Rust => rust_engine::handle(&command),
            });
            match result {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("error: {error:#}");
                    1
                }
            }
        }
        Err(error) => {
            eprintln!("error: {}", error.message);
            eprintln!("{}", error.usage);
            if let Some(mode) = error.mode {
                eprintln!("Run 'folamc --{} --help' for all commands.", mode.as_str());
            } else {
                eprintln!("Run 'folamc --help' for usage.");
            }
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Parsed {
        parse_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).expect("parse")
    }

    fn cmd(mode: EngineMode, action: Action, args: &[&str]) -> Parsed {
        Parsed::Command(Command {
            mode,
            action,
            args: args.iter().map(|s| s.to_string()).collect(),
            json: false,
        })
    }

    fn err(args: &[&str]) -> CliError {
        parse_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).expect_err("error")
    }

    #[test]
    fn both_syntax_styles_normalize_to_the_same_command() {
        assert_eq!(
            parse(&["executables", "java", "show-instances"]),
            cmd(EngineMode::Java, Action::ShowInstances, &[])
        );
        assert_eq!(
            parse(&["--java", "--show-instances"]),
            cmd(EngineMode::Java, Action::ShowInstances, &[])
        );
        assert_eq!(
            parse(&["executables", "rust", "show-instances"]),
            cmd(EngineMode::Rust, Action::ShowInstances, &[])
        );
        assert_eq!(
            parse(&["--rust", "--show-instances"]),
            cmd(EngineMode::Rust, Action::ShowInstances, &[])
        );
        assert_eq!(
            parse(&["executables", "rust", "update"]),
            cmd(EngineMode::Rust, Action::Update, &[])
        );
        assert_eq!(
            parse(&["--rust", "--update"]),
            cmd(EngineMode::Rust, Action::Update, &[])
        );
        assert_eq!(
            parse(&["executables", "java", "prepare"]),
            cmd(EngineMode::Java, Action::Prepare, &[])
        );
        assert_eq!(
            parse(&["--java", "--prepare"]),
            cmd(EngineMode::Java, Action::Prepare, &[])
        );
        assert_eq!(
            parse(&["--java", "--play"]),
            cmd(EngineMode::Java, Action::Play, &[])
        );
    }

    #[test]
    fn command_arguments_and_subactions_are_preserved() {
        assert_eq!(
            parse(&["--java", "--skin", "--upload", "path/to/skin.png"]),
            cmd(
                EngineMode::Java,
                Action::Skin,
                &["--upload", "path/to/skin.png"]
            )
        );
        assert_eq!(
            parse(&["executables", "java", "skin", "upload", "path/to/skin.png"]),
            cmd(
                EngineMode::Java,
                Action::Skin,
                &["upload", "path/to/skin.png"]
            )
        );
        assert_eq!(
            parse(&["--java", "--settings", "language=en", "accent-color=blue"]),
            cmd(
                EngineMode::Java,
                Action::Settings,
                &["language=en", "accent-color=blue"]
            )
        );
        assert_eq!(
            parse(&[
                "executables",
                "java",
                "settings",
                "language=en",
                "accent-color=blue"
            ]),
            cmd(
                EngineMode::Java,
                Action::Settings,
                &["language=en", "accent-color=blue"]
            )
        );
        assert_eq!(
            parse(&["--java", "--install", "latest", "--loader", "fabric"]),
            cmd(
                EngineMode::Java,
                Action::Install,
                &["latest", "--loader", "fabric"]
            )
        );
        assert_eq!(
            parse(&["executables", "rust", "install", "nightly"]),
            cmd(EngineMode::Rust, Action::Install, &["nightly"])
        );
    }

    #[test]
    fn json_switch_is_global_and_stripped() {
        let parsed = parse(&["--java", "--show-instances", "--json"]);
        match parsed {
            Parsed::Command(command) => {
                assert!(command.json);
                assert!(command.args.is_empty());
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn help_forms_are_recognized() {
        assert_eq!(parse(&["--help"]), Parsed::Help(None));
        assert_eq!(parse(&["-h"]), Parsed::Help(None));
        assert_eq!(parse(&["help"]), Parsed::Help(None));
        assert_eq!(
            parse(&["help", "java"]),
            Parsed::Help(Some(EngineMode::Java))
        );
        assert_eq!(
            parse(&["help", "rust"]),
            Parsed::Help(Some(EngineMode::Rust))
        );
        assert_eq!(
            parse(&["--java", "--help"]),
            Parsed::Help(Some(EngineMode::Java))
        );
        assert_eq!(
            parse(&["executables", "rust", "--help"]),
            Parsed::Help(Some(EngineMode::Rust))
        );
        assert_eq!(parse(&["executables", "--help"]), Parsed::Help(None));
        assert_eq!(parse(&["--version"]), Parsed::Version);
    }

    #[test]
    fn invalid_modes_are_rejected() {
        for args in [
            vec!["executables", "python", "show-instances"],
            vec!["--python", "--show-instances"],
            vec!["python", "show-instances"],
            vec!["executables", "javascript", "play"],
        ] {
            let e = err(&args);
            assert!(e.message.contains("invalid mode"), "{}", e.message);
            assert!(
                e.message.contains("java") && e.message.contains("rust"),
                "{}",
                e.message
            );
            assert!(e.usage.contains("executables <java|rust>"));
        }
    }

    #[test]
    fn missing_mode_and_command_are_rejected() {
        let e = err(&["executables"]);
        assert!(e.message.contains("missing mode"));
        let e = err(&["--java"]);
        assert!(e.message.contains("missing command"));
        let e = err(&["--rust", "--bogus"]);
        assert!(e.message.contains("unknown command 'bogus'"));
        let e = err(&["executables", "java", "frobnicate"]);
        assert!(e.message.contains("unknown command 'frobnicate'"));
    }

    #[test]
    fn install_requires_a_value() {
        for args in [
            vec!["--java", "--install"],
            vec!["executables", "java", "install"],
            vec!["--java", "--install", "--loader", "fabric"],
            vec!["--rust", "--install"],
            vec!["executables", "rust", "install", "--name", "Test"],
        ] {
            let e = err(&args);
            assert!(
                e.message.contains("missing required value for 'install'"),
                "{}",
                e.message
            );
            assert!(e.usage.contains("install"), "{}", e.usage);
        }
    }

    #[test]
    fn options_reach_the_handler_as_typed() {
        // Short, long and renamed spellings are all accepted and preserved;
        // the handler's table maps them to the long name.
        assert_eq!(
            parse(&["--java", "--install", "latest", "-l", "fabric", "--no-prepare"]),
            cmd(
                EngineMode::Java,
                Action::Install,
                &["latest", "-l", "fabric", "--no-prepare"]
            )
        );
        assert_eq!(
            parse(&["executables", "rust", "play", "-w=1280", "--fullscreen"]),
            cmd(
                EngineMode::Rust,
                Action::Play,
                &["-w=1280", "--fullscreen"]
            )
        );
    }

    #[test]
    fn an_unknown_option_is_rejected_with_the_usage_line() {
        let e = err(&["--java", "--play", "--bogus"]);
        assert!(
            e.message.starts_with(
                "unknown option '--bogus' (this command takes: -i/--instance <slug|name>, -o/--offline, "
            ),
            "{}",
            e.message
        );
        assert!(e.usage.contains("folamc --java --play"), "{}", e.usage);
        assert_eq!(e.mode, Some(EngineMode::Java));

        let e = err(&["--rust", "--update", "--beta"]);
        assert!(e.message.contains("this command takes no options"), "{}", e.message);

        let e = err(&["--java", "--account", "--offline"]);
        assert!(
            e.message.contains("option '--offline-profile' requires a value"),
            "{}",
            e.message
        );

        // A bad option exits with code 2 and prints the usage line.
        let args = ["--java", "--play", "--bogus"].map(String::from);
        assert_eq!(run_with_args(&args), 2);
    }
}
