//! The option table every command is parsed and documented from.
//!
//! One [`Flag`] row per option: a short form (`-l`), a long sentence-style
//! name (`--skip-prepare`), optional hidden aliases (renamed older names),
//! whether it takes a value, and one help line. Each command's rows sit in
//! one [`Spec`]; [`Spec::parse`] and the help text in `help.rs` both read
//! that table, so usage cannot drift from the parser.
//!
//! Every option accepts `-x value`, `-x=value`, `--long value` and
//! `--long=value`; `--` ends the options. An option without a short letter
//! (`--loader-version`) is long-only. Whatever spelling was typed, the
//! parser records the long name, so a handler looks one name up.

/// Whether an option takes a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagKind {
    Value,
    Bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flag {
    /// The short form (`-l`); `None` for a long-only option.
    pub short: Option<char>,
    /// The long name without its dashes, kebab-case.
    pub long: &'static str,
    /// Older names that still parse but are not shown.
    pub aliases: &'static [&'static str],
    pub kind: FlagKind,
    /// What the value is called in usage (`slug|name`); empty for a switch.
    pub value: &'static str,
    /// One help line.
    pub help: &'static str,
}

/// An option that takes a value: `short` is `Some('l')` for `-l`, `None`
/// when the option is long-only.
const fn value(short: Option<char>, long: &'static str, value: &'static str, help: &'static str) -> Flag {
    Flag {
        short,
        long,
        aliases: &[],
        kind: FlagKind::Value,
        value,
        help,
    }
}

/// An option that is a switch.
const fn switch(short: Option<char>, long: &'static str, help: &'static str) -> Flag {
    Flag {
        short,
        long,
        aliases: &[],
        kind: FlagKind::Bool,
        value: "",
        help,
    }
}

impl Flag {
    /// `<value>` for an option that takes one.
    fn value_hint(&self) -> String {
        match self.kind {
            FlagKind::Value => format!(" <{}>", self.value),
            FlagKind::Bool => String::new(),
        }
    }

    /// `-l, --loader <vanilla|fabric>` for a help list; a long-only option
    /// is indented so the long names line up.
    pub fn spelling(&self) -> String {
        match self.short {
            Some(short) => format!("-{short}, --{}{}", self.long, self.value_hint()),
            None => format!("    --{}{}", self.long, self.value_hint()),
        }
    }

    /// `-l/--loader <vanilla|fabric>` as one token, for a usage line.
    fn compact(&self) -> String {
        match self.short {
            Some(short) => format!("-{short}/--{}{}", self.long, self.value_hint()),
            None => format!("--{}{}", self.long, self.value_hint()),
        }
    }

    /// `--loader`: the name a handler looks up.
    fn name(&self) -> String {
        format!("--{}", self.long)
    }
}

/// What one command takes: its positional arguments as a usage hint and its
/// options.
pub struct Spec {
    /// The positional arguments as a usage line shows them (`<version|latest>`,
    /// `[key=value ...]`); empty when the command takes none.
    pub args: &'static str,
    pub flags: &'static [Flag],
}

/// A parsed argument list: the positionals, plus every option under its long
/// name whatever spelling was used.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub positionals: Vec<String>,
    values: Vec<(&'static str, String)>,
    flags: Vec<&'static str>,
}

impl Args {
    /// The last value given for `--name` (the last occurrence wins).
    pub fn value(&self, name: &str) -> Option<&str> {
        let name = name.trim_start_matches('-');
        self.values
            .iter()
            .rev()
            .find(|(long, _)| *long == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the switch `--name` was given.
    pub fn has(&self, name: &str) -> bool {
        let name = name.trim_start_matches('-');
        self.flags.iter().any(|long| *long == name)
    }
}

impl Spec {
    /// Parse a command's arguments. `Err` is the message to print.
    pub fn parse(&self, args: &[String]) -> Result<Args, String> {
        let mut out = Args::default();
        let mut literal = false;
        let mut i = 0usize;
        while let Some(arg) = args.get(i) {
            if literal || !arg.starts_with('-') || arg == "-" {
                out.positionals.push(arg.clone());
                i += 1;
                continue;
            }
            if arg == "--" {
                literal = true;
                i += 1;
                continue;
            }
            let long_form = arg.starts_with("--");
            let body = &arg[if long_form { 2 } else { 1 }..];
            let (name, attached) = match body.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (body, None),
            };
            // One letter per short form: there is no bundling (`-oP`) and
            // no value glued to a short option (`-lfabric`).
            let found = if long_form {
                self.flags.iter().find(|flag| {
                    flag.long == name || flag.aliases.iter().any(|alias| *alias == name)
                })
            } else {
                let mut letters = name.chars();
                match (letters.next(), letters.next()) {
                    (Some(short), None) => self.find_short(short),
                    _ => None,
                }
            };
            let Some(flag) = found else {
                return Err(self.unknown(arg));
            };
            match flag.kind {
                FlagKind::Value => {
                    let value = match attached {
                        Some(value) => value.to_string(),
                        None => {
                            i += 1;
                            match args.get(i) {
                                Some(value) => value.clone(),
                                None => return Err(format!("option '{}' requires a value", flag.name())),
                            }
                        }
                    };
                    out.values.push((flag.long, value));
                }
                FlagKind::Bool => {
                    if attached.is_some() {
                        return Err(format!("option '{}' does not take a value", flag.name()));
                    }
                    out.flags.push(flag.long);
                }
            }
            i += 1;
        }
        Ok(out)
    }

    fn find_short(&self, short: char) -> Option<&'static Flag> {
        self.flags
            .iter()
            .find(|flag| flag.short == Some(short))
    }

    /// The message for an option this command does not have: it names every
    /// option the command does take.
    fn unknown(&self, arg: &str) -> String {
        let long_form = arg.starts_with("--");
        let body = &arg[if long_form { 2 } else { 1 }..];
        let name = body.split('=').next().unwrap_or("");
        let dashes = if long_form { "--" } else { "-" };
        let takes = if self.flags.is_empty() {
            " (this command takes no options)".to_string()
        } else {
            format!(
                " (this command takes: {})",
                self.flags
                    .iter()
                    .map(Flag::compact)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        // A value glued to a short option (`-lfabric`) also names the two
        // spellings that work.
        let glued = if long_form || name.chars().count() < 2 {
            None
        } else {
            name.chars()
                .next()
                .and_then(|short| self.find_short(short))
                .filter(|flag| flag.kind == FlagKind::Value)
        };
        let hint = match glued {
            Some(flag) => {
                let short = flag.short.map(|short| short.to_string()).unwrap_or_default();
                format!(
                    "; write -{short} <{value}> or -{short}=<{value}>",
                    value = flag.value
                )
            }
            None => String::new(),
        };
        format!("unknown option '{dashes}{name}'{takes}{hint}")
    }

    /// `[-l/--loader <vanilla|fabric>] [--loader-version <v>]`, or empty when
    /// the command takes no option.
    pub fn usage(&self) -> String {
        self.flags
            .iter()
            .map(|flag| format!("[{}]", flag.compact()))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

// ---------------------------------------------------------------------------
// The tables
// ---------------------------------------------------------------------------

/// `java install <version|latest>`
pub static JAVA_INSTALL: Spec = Spec {
    args: "<version|latest>",
    flags: &[
        value(Some('l'), "loader", "vanilla|fabric|forge|neoforge|quilt", "Mod loader to install (default: vanilla)"),
        value(None, "loader-version", "v", "Loader version to install (default: the newest build for the Minecraft version)"),
        value(Some('n'), "name", "name", "Instance name (default: 'Minecraft <version>' or '<Loader> <version>')"),
        value(Some('g'), "group", "group", "Create the instance inside this group"),
        Flag {
            aliases: &["no-prepare"],
            ..switch(Some('P'), "skip-prepare", "Create the instance without downloading its runtime files")
        },
    ],
};

/// `java prepare [<slug|name>]`
pub static JAVA_PREPARE: Spec = Spec {
    args: "[<slug|name>]",
    flags: &[value(
        Some('i'),
        "instance",
        "slug|name",
        "Prepare only this instance (default: every instance)",
    )],
};

/// `java play [<slug|name>]`
pub static JAVA_PLAY: Spec = Spec {
    args: "[<slug|name>]",
    flags: &[
        value(Some('i'), "instance", "slug|name", "Launch this instance (default: the newest instance)"),
        switch(Some('o'), "offline", "Launch offline, without refreshing the Microsoft session"),
        Flag {
            aliases: &["offline-name"],
            ..value(Some('p'), "offline-player", "name", "Launch offline as this offline profile (offline-login builds)")
        },
        value(Some('w'), "width", "n", "Game window width in pixels"),
        value(Some('H'), "height", "n", "Game window height in pixels"),
    ],
};

/// `java update`
pub static JAVA_UPDATE: Spec = Spec {
    args: "",
    flags: &[
        switch(Some('b'), "beta", "Check the beta channel instead of the release channel"),
        switch(Some('d'), "download", "Save the installer when an update is available"),
        switch(Some('i'), "install", "Download the update and run its installer"),
    ],
};

/// `rust install <latest|nightly|nightly-YYYY-MM-DD>`
pub static RUST_INSTALL: Spec = Spec {
    args: "<latest|nightly|nightly-YYYY-MM-DD>",
    flags: &[
        value(Some('n'), "name", "name", "Instance name (default: 'Horizon <Minecraft version>')"),
        Flag {
            aliases: &["no-instance"],
            ..switch(Some('I'), "skip-instance", "Install the Horizon build without creating an instance")
        },
    ],
};

/// `rust prepare [<slug|name>]`
pub static RUST_PREPARE: Spec = Spec {
    args: "[<slug|name>]",
    flags: &[
        value(Some('i'), "instance", "slug|name", "Prepare for this instance's Horizon build (default: the active build)"),
        value(Some('s'), "server-jar", "jar", "Use this Minecraft server jar instead of downloading the pinned one"),
        value(Some('j'), "java-home", "dir", "Java home handed to horizon-prepare"),
        value(Some('m'), "minecraft-dir", "dir", "Use an existing Minecraft folder instead of the launcher's shared files"),
        switch(Some('f'), "force", "Prepare even when the resources are already current"),
        value(Some('v'), "version-json", "file", "Path to the Minecraft version JSON"),
        value(Some('c'), "client-jar", "jar", "Path to the Minecraft client jar"),
        value(Some('l'), "libraries-dir", "dir", "Folder holding the Minecraft libraries"),
        value(Some('a'), "assets-dir", "dir", "Folder holding the Minecraft assets"),
        value(Some('r'), "root", "dir", "Root folder handed to horizon-prepare"),
    ],
};

/// `rust play [<slug|name>]`
pub static RUST_PLAY: Spec = Spec {
    args: "[<slug|name>]",
    flags: &[
        value(Some('i'), "instance", "slug|name", "Launch this instance (default: the newest instance)"),
        value(Some('w'), "width", "n", "Game window width in pixels (default: the saved setting, or 1280)"),
        value(Some('H'), "height", "n", "Game window height in pixels (default: the saved setting, or 720)"),
        switch(Some('f'), "fullscreen", "Start in fullscreen"),
        value(None, "quick-play-singleplayer", "world", "Open this single-player world directly (a folder name)"),
        value(None, "quick-play-multiplayer", "host[:port]", "Join this server directly"),
        value(None, "player-dir", "dir", "Folder holding the player data"),
        switch(Some('d'), "developer-single-player", "Start without a Microsoft session, in developer single-player mode"),
    ],
};

/// `show-instances`
pub static SHOW_INSTANCES: Spec = Spec { args: "", flags: &[] };

/// `rust update`
pub static RUST_UPDATE: Spec = Spec { args: "", flags: &[] };

/// `settings [key=value ...]`
pub static SETTINGS: Spec = Spec { args: "[key=value ...]", flags: &[] };

/// `server [list|create <name>|start <name>|delete <name>]` — every option
/// belongs to `server create`.
pub static SERVER: Spec = Spec {
    args: "[list|create <name>|start <name>|delete <name>]",
    flags: &[
        value(Some('s'), "software", "slug", "Server software (default: paper in java mode, pumpkin in rust mode)"),
        value(Some('v'), "mc-version", "v", "Minecraft version (default: the newest in the software's index)"),
        value(Some('l'), "loader-version", "v", "Mod loader version (modded or hybrid software only)"),
        value(Some('m'), "motd", "text", "The server's message of the day"),
        value(Some('S'), "seed", "text", "World seed"),
        value(Some('g'), "gamemode", "survival|creative|adventure", "Default game mode (default: survival)"),
        value(Some('d'), "difficulty", "peaceful|easy|hard|hardcore", "Difficulty (default: easy)"),
        value(Some('j'), "join", "friends|everyone", "Who may join (default: friends)"),
        value(Some('w'), "world", "new|folder", "Start a new world, or copy this existing world folder"),
        switch(Some('o'), "offline-accounts", "Let accounts that are not signed in to Mojang join (online-mode=false)"),
        switch(Some('e'), "accept-eula", "Accept the Minecraft EULA (required by `server create`)"),
    ],
};

/// `account [list|sign-in|sign-out|switch <name>|offline <name>]`
pub static ACCOUNT: Spec = Spec {
    args: "[list|sign-in|sign-out|switch <name>|offline <name>]",
    flags: &[
        switch(Some('l'), "list", "List the saved accounts and mark the active one"),
        switch(Some('s'), "sign-in", "Sign in with a Microsoft account (device code)"),
        switch(Some('S'), "sign-out", "Clear the active session (saved accounts stay)"),
        value(None, "switch", "name", "Make this saved account active"),
        Flag {
            aliases: &["offline"],
            ..value(Some('o'), "offline-profile", "name", "Create or activate this offline profile")
        },
    ],
};

/// `skin [show|upload <skin.png>|cape <id|none|list>]`
pub static SKIN: Spec = Spec {
    args: "[show|upload <skin.png>|cape <id|none|list>]",
    flags: &[
        value(Some('u'), "upload", "skin.png", "Upload this 64x64 or 64x32 PNG as the account's skin"),
        value(Some('c'), "cape", "id|none|list", "Set the account's cape to this id, clear it (none) or list the capes"),
        value(Some('n'), "name", "name", "Save the uploaded skin under this name (with --save)"),
        switch(None, "slim", "Upload the skin with the slim (Alex) model"),
        switch(None, "save", "Also add the uploaded skin to the saved skins"),
    ],
};

/// `logs` and `share-log`
pub static LOGS: Spec = Spec {
    args: "",
    flags: &[
        value(Some('i'), "instance", "slug|name", "Read this instance's log"),
        value(Some('s'), "server", "name", "Read this server host's log"),
        value(Some('n'), "lines", "n", "Print the last n lines (default: 200)"),
        switch(Some('c'), "crash", "Read the newest crash report instead of the log"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(spec: &Spec, args: &[&str]) -> Result<Args, String> {
        let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        spec.parse(&args)
    }

    #[test]
    fn every_spelling_of_a_value_option_is_the_same_option() {
        for args in [
            vec!["-l", "fabric"],
            vec!["-l=fabric"],
            vec!["--loader", "fabric"],
            vec!["--loader=fabric"],
        ] {
            let parsed = parse(&JAVA_INSTALL, &args).expect("parse");
            assert_eq!(parsed.value("--loader"), Some("fabric"), "{args:?}");
            assert!(parsed.positionals.is_empty(), "{args:?}");
        }
    }

    #[test]
    fn a_switch_is_the_same_option_short_or_long() {
        for args in [vec!["-P"], vec!["--skip-prepare"]] {
            let parsed = parse(&JAVA_INSTALL, &args).expect("parse");
            assert!(parsed.has("--skip-prepare"), "{args:?}");
            assert!(parsed.value("--skip-prepare").is_none(), "{args:?}");
        }
    }

    #[test]
    fn renamed_options_keep_their_old_names() {
        let parsed = parse(&JAVA_INSTALL, &["--no-prepare"]).expect("parse");
        assert!(parsed.has("--skip-prepare"));
        let parsed = parse(&JAVA_PLAY, &["--offline-name", "Steve"]).expect("parse");
        assert_eq!(parsed.value("--offline-player"), Some("Steve"));
        let parsed = parse(&RUST_INSTALL, &["--no-instance"]).expect("parse");
        assert!(parsed.has("--skip-instance"));
        let parsed = parse(&ACCOUNT, &["--offline", "Alex"]).expect("parse");
        assert_eq!(parsed.value("--offline-profile"), Some("Alex"));
    }

    #[test]
    fn offline_is_a_switch_in_play_and_a_named_profile_in_account() {
        let parsed = parse(&JAVA_PLAY, &["--offline"]).expect("parse");
        assert!(parsed.has("--offline"));
        assert!(parsed.value("--offline").is_none());
        let parsed = parse(&ACCOUNT, &["-o", "Alex"]).expect("parse");
        assert_eq!(parsed.value("--offline-profile"), Some("Alex"));
        assert!(parse(&ACCOUNT, &["--offline"]).is_err(), "the profile needs a name");
    }

    #[test]
    fn the_last_occurrence_wins_across_spellings() {
        let parsed = parse(&JAVA_INSTALL, &["--loader", "fabric", "-l=forge", "--loader=quilt"]).expect("parse");
        assert_eq!(parsed.value("--loader"), Some("quilt"));
    }

    #[test]
    fn double_dash_ends_the_options() {
        let parsed = parse(&SKIN, &["--", "-u", "--slim"]).expect("parse");
        assert_eq!(parsed.positionals, ["-u", "--slim"]);
        assert!(!parsed.has("--slim"));
        let parsed = parse(&LOGS, &["-"]).expect("parse");
        assert_eq!(parsed.positionals, ["-"]);
    }

    #[test]
    fn a_switch_rejects_a_value_and_a_value_option_requires_one() {
        let error = parse(&JAVA_UPDATE, &["--beta=yes"]).expect_err("switch with value");
        assert!(error.contains("'--beta' does not take a value"), "{error}");
        let error = parse(&JAVA_INSTALL, &["--no-prepare=1"]).expect_err("alias switch with value");
        assert!(error.contains("'--skip-prepare' does not take a value"), "{error}");
        let error = parse(&LOGS, &["-n"]).expect_err("missing value");
        assert!(error.contains("'--lines' requires a value"), "{error}");
        // An empty attached value is a value.
        let parsed = parse(&LOGS, &["--lines="]).expect("parse");
        assert_eq!(parsed.value("--lines"), Some(""));
    }

    #[test]
    fn an_unknown_option_names_the_ones_the_command_takes() {
        let error = parse(&JAVA_PLAY, &["--bogus"]).expect_err("unknown");
        assert!(error.starts_with("unknown option '--bogus' (this command takes: "), "{error}");
        for flag in JAVA_PLAY.flags {
            assert!(error.contains(&flag.compact()), "{error}");
        }
        let error = parse(&JAVA_PLAY, &["--bogus=3"]).expect_err("unknown");
        assert!(error.starts_with("unknown option '--bogus' ("), "{error}");
        let error = parse(&RUST_UPDATE, &["-z"]).expect_err("unknown");
        assert_eq!(error, "unknown option '-z' (this command takes no options)");
    }

    #[test]
    fn a_value_glued_to_a_short_option_names_the_working_spellings() {
        let error = parse(&JAVA_INSTALL, &["-lfabric"]).expect_err("glued value");
        assert!(
            error.ends_with("; write -l <vanilla|fabric|forge|neoforge|quilt> or -l=<vanilla|fabric|forge|neoforge|quilt>"),
            "{error}"
        );
        // No bundling either.
        assert!(parse(&JAVA_INSTALL, &["-lP"]).is_err());
    }

    #[test]
    fn positionals_and_options_interleave() {
        let parsed = parse(&RUST_INSTALL, &["nightly", "-n=Lab", "--name", "Lab 2"]).expect("parse");
        assert_eq!(parsed.positionals, ["nightly"]);
        assert_eq!(parsed.value("--name"), Some("Lab 2"));
        let parsed = parse(&SETTINGS, &["language=en", "accent-color=blue"]).expect("parse");
        assert_eq!(parsed.positionals, ["language=en", "accent-color=blue"]);
    }

    #[test]
    fn usage_is_written_from_the_table() {
        assert_eq!(
            JAVA_INSTALL.usage(),
            "[-l/--loader <vanilla|fabric|forge|neoforge|quilt>] [--loader-version <v>] [-n/--name <name>] [-g/--group <group>] [-P/--skip-prepare]"
        );
        assert_eq!(RUST_UPDATE.usage(), "");
    }

    #[test]
    fn the_documented_short_forms_are_the_tables() {
        let shorts = |spec: &Spec| spec.flags.iter().map(|flag| flag.short).collect::<Vec<_>>();
        assert_eq!(shorts(&JAVA_PREPARE), [Some('i')]);
        assert_eq!(shorts(&JAVA_INSTALL), [Some('l'), None, Some('n'), Some('g'), Some('P')]);
        assert_eq!(shorts(&JAVA_PLAY), [Some('i'), Some('o'), Some('p'), Some('w'), Some('H')]);
        assert_eq!(shorts(&JAVA_UPDATE), [Some('b'), Some('d'), Some('i')]);
        assert_eq!(shorts(&RUST_INSTALL), [Some('n'), Some('I')]);
        assert_eq!(shorts(&RUST_PREPARE), [Some('i'), Some('s'), Some('j'), Some('m'), Some('f'), Some('v'), Some('c'), Some('l'), Some('a'), Some('r')]);
        assert_eq!(shorts(&RUST_PLAY), [Some('i'), Some('w'), Some('H'), Some('f'), None, None, None, Some('d')]);
        assert_eq!(shorts(&SERVER), [Some('s'), Some('v'), Some('l'), Some('m'), Some('S'), Some('g'), Some('d'), Some('j'), Some('w'), Some('o'), Some('e')]);
        assert_eq!(shorts(&ACCOUNT), [Some('l'), Some('s'), Some('S'), None, Some('o')]);
        assert_eq!(shorts(&SKIN), [Some('u'), Some('c'), Some('n'), None, None]);
        assert_eq!(shorts(&LOGS), [Some('i'), Some('s'), Some('n'), Some('c')]);
        for spec in [&SHOW_INSTANCES, &RUST_UPDATE, &SETTINGS] {
            assert!(spec.flags.is_empty() && spec.usage().is_empty());
        }
    }

    #[test]
    fn every_table_is_well_formed() {
        let all = [
            &JAVA_INSTALL, &JAVA_PREPARE, &JAVA_PLAY, &JAVA_UPDATE, &RUST_INSTALL, &RUST_PREPARE,
            &RUST_PLAY, &SHOW_INSTANCES, &RUST_UPDATE, &SETTINGS, &SERVER, &ACCOUNT, &SKIN, &LOGS,
        ];
        for spec in all {
            let label = spec.args;
            let mut shorts = Vec::new();
            let mut longs = Vec::new();
            for flag in spec.flags {
                assert!(!flag.help.is_empty(), "{label}: --{} has no help", flag.long);
                assert!(!flag.long.is_empty(), "{label}: an option has no long name");
                assert!(flag.long == flag.long.to_ascii_lowercase() && !flag.long.contains(['_', ' ']), "{label}: --{} is not kebab-case", flag.long);
                assert!(!longs.contains(&flag.long), "{label}: --{} is declared twice", flag.long);
                longs.push(flag.long);
                for alias in flag.aliases {
                    assert!(!longs.contains(alias), "{label}: the alias --{alias} is also a long name");
                    assert_ne!(*alias, flag.long, "{label}: --{} aliases itself", flag.long);
                }
                match flag.kind {
                    FlagKind::Value => assert!(!flag.value.is_empty(), "{label}: --{} has no value hint", flag.long),
                    FlagKind::Bool => assert!(flag.value.is_empty(), "{label}: --{} is a switch with a value hint", flag.long),
                }
                if let Some(short) = flag.short {
                    // `-h` is help everywhere and `-V` the version.
                    assert!(!matches!(short, 'h' | 'V'), "{label}: -{short} is reserved");
                    assert!(!shorts.contains(&short), "{label}: -{short} is declared twice");
                    shorts.push(short);
                }
            }
        }
    }
}
