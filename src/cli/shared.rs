//! Commands shared by both engines: accounts, settings, skins, logs,
//! share-log and the dedicated server host manager.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::output::Printer;
use super::EngineMode;
use crate::launcher::data;
use crate::launcher::server::{
    self, Difficulty, GameMode, JoinPolicy, ServerHost, ServerSoftware, SoftwareCategory,
    WorldChoice,
};
use crate::launcher::update::UpdateChannel;

// ---------------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------------

/// Options parsed from a command's argument list. Supports both
/// `--flag value` and `--flag=value`; unknown options are errors.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub positionals: Vec<String>,
    #[allow(dead_code)]
    pub values: Vec<(String, String)>,
    #[allow(dead_code)]
    pub flags: Vec<String>,
}

impl Args {
    pub fn parse(
        args: &[String],
        value_flags: &[&str],
        bool_flags: &[&str],
    ) -> Result<Self, String> {
        let mut out = Args::default();
        let mut i = 0usize;
        let mut literal = false;
        while i < args.len() {
            let arg = &args[i];
            if literal {
                out.positionals.push(arg.clone());
                i += 1;
                continue;
            }
            if arg == "--" {
                literal = true;
                i += 1;
                continue;
            }
            if let Some(rest) = arg.strip_prefix("--") {
                let (name, attached) = match rest.split_once('=') {
                    Some((name, value)) => (name.to_string(), Some(value.to_string())),
                    None => (rest.to_string(), None),
                };
                let flag = format!("--{name}");
                let wants_value = value_flags.iter().any(|f| *f == flag);
                let is_bool = bool_flags.iter().any(|f| *f == flag);
                if wants_value {
                    let value = match attached {
                        Some(value) => value,
                        None => {
                            i += 1;
                            match args.get(i) {
                                Some(value) => value.clone(),
                                None => return Err(format!("option '{flag}' requires a value")),
                            }
                        }
                    };
                    out.values.push((flag, value));
                } else if is_bool {
                    if attached.is_some() {
                        return Err(format!("option '{flag}' does not take a value"));
                    }
                    out.flags.push(flag);
                } else {
                    return Err(format!("unknown option '{flag}'"));
                }
                i += 1;
                continue;
            }
            if arg.starts_with('-') && arg.len() > 1 {
                return Err(format!("unknown option '{arg}'"));
            }
            out.positionals.push(arg.clone());
            i += 1;
        }
        Ok(out)
    }

    pub fn value(&self, names: &[&str]) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(name, _)| names.iter().any(|n| name == n))
            .map(|(_, value)| value.as_str())
    }

    pub fn has(&self, names: &[&str]) -> bool {
        self.flags
            .iter()
            .any(|flag| names.iter().any(|n| flag == n))
    }
}

pub fn parse_args(args: &[String], value_flags: &[&str], bool_flags: &[&str]) -> Result<Args> {
    Args::parse(args, value_flags, bool_flags).map_err(|message| anyhow!(message))
}

/// Positional arguments with value/bool option parsing (used by the parser
/// to validate `install` arguments).
pub fn positionals(
    args: &[String],
    value_flags: &[&str],
    bool_flags: &[&str],
) -> Result<Vec<String>, String> {
    Args::parse(args, value_flags, bool_flags).map(|parsed| parsed.positionals)
}

fn normalize_token(token: &str) -> String {
    token
        .trim()
        .trim_start_matches('-')
        .to_ascii_lowercase()
        .replace('_', "-")
}

// ---------------------------------------------------------------------------
// Settings JSON helpers (preserve unknown keys)
// ---------------------------------------------------------------------------

/// Read the raw `settings.json` object before `load_settings()` can rewrite it.
pub fn read_raw_settings() -> Result<Option<Value>> {
    let path = data::settings_path()?;
    if !path.is_file() {
        return Ok(None);
    }
    let raw =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    Ok(serde_json::from_str::<Value>(&raw).ok())
}

/// Copy keys from `source` into `target` wherever `target` does not already
/// have them (recursing into objects). Typed fields always win.
pub fn merge_missing(target: &mut Value, source: &Value) {
    let (Value::Object(target_map), Value::Object(source_map)) = (target, source) else {
        return;
    };
    for (key, source_value) in source_map {
        match target_map.get_mut(key) {
            Some(existing) if existing.is_object() && source_value.is_object() => {
                merge_missing(existing, source_value);
            }
            Some(_) => {}
            None => {
                target_map.insert(key.clone(), source_value.clone());
            }
        }
    }
}

/// Serialize typed settings and re-attach unknown keys from the raw file.
pub fn settings_with_unknowns(
    settings: &data::LauncherSettings,
    raw: Option<&Value>,
) -> Result<Value> {
    let mut merged = serde_json::to_value(settings)?;
    if let Some(raw) = raw {
        merge_missing(&mut merged, raw);
    }
    Ok(merged)
}

/// Read raw settings, then load typed settings (ensuring defaults/migrations).
pub fn load_settings_with_raw() -> Result<(data::LauncherSettings, Option<Value>)> {
    let raw = read_raw_settings()?;
    let settings = data::load_settings()?;
    Ok((settings, raw))
}

/// Write `settings.json` atomically while keeping unknown keys intact.
pub fn write_settings_json(value: &Value) -> Result<()> {
    let path = data::settings_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let pretty = serde_json::to_string_pretty(value)?;
    std::fs::write(&tmp, format!("{pretty}\n"))
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

fn child_key<'a>(object: &'a Map<String, Value>, segment: &str) -> Option<&'a String> {
    if let Some((key, _)) = object.get_key_value(segment) {
        return Some(key);
    }
    let lower = segment.to_ascii_lowercase();
    if let Some((key, _)) = object
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(&lower))
    {
        return Some(key);
    }
    let snake = lower.replace('-', "_");
    if let Some((key, _)) = object.iter().find(|(key, _)| *key == &snake) {
        return Some(key);
    }
    let kebab = lower.replace('_', "-");
    object
        .iter()
        .find(|(key, _)| *key == &kebab)
        .map(|(key, _)| key)
}

fn resolve_setting_path(root: &Value, key: &str) -> Option<Vec<String>> {
    let trimmed = key.trim();
    let lower = trimmed.to_ascii_lowercase();
    let dashed = lower.replace('_', "-");
    let alias: Vec<&str> = match dashed.as_str() {
        "language" => vec!["language"],
        "accent-color" | "accent-color-name" => vec!["accent-color"],
        "memory" | "max-memory" | "max-memory-mb" | "java.max-memory" | "java.max-memory-mb" => {
            vec!["java", "max_memory_mb"]
        }
        "min-memory" | "min-memory-mb" | "java.min-memory" | "java.min-memory-mb" => {
            vec!["java", "min_memory_mb"]
        }
        _ => Vec::new(),
    };
    if !alias.is_empty() {
        let mut current = root;
        let mut path = Vec::new();
        let mut fully_found = true;
        for segment in &alias {
            if let Some(object) = current.as_object() {
                if let Some(found) = child_key(object, segment) {
                    path.push(found.clone());
                    current = &object[found];
                } else {
                    path.push((*segment).to_string());
                    fully_found = false;
                    break;
                }
            } else {
                fully_found = false;
                break;
            }
        }
        // Free-form aliases (`language`, `accent-color`) are always settable at
        // the top level, even though `LauncherSettings` has no typed field.
        if fully_found || matches!(alias.as_slice(), ["language"] | ["accent-color"]) {
            return Some(path);
        }
    }
    let segments: Vec<String> = if trimmed.contains('.') {
        trimmed.split('.').map(|s| s.trim().to_string()).collect()
    } else {
        vec![trimmed.to_string()]
    };
    if segments.iter().any(|s| s.is_empty()) {
        return None;
    }
    let mut current = root;
    let mut path = Vec::new();
    for segment in &segments {
        let object = current.as_object()?;
        let found = child_key(object, segment)?;
        path.push(found.clone());
        current = &object[found];
    }
    Some(path)
}

fn get_at<'a>(root: &'a Value, path: &[String]) -> Option<&'a Value> {
    let mut current = root;
    for segment in path {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

fn set_at(root: &mut Value, path: &[String], value: Value) {
    if path.is_empty() {
        *root = value;
        return;
    }
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let object = root.as_object_mut().expect("object");
    if path.len() == 1 {
        object.insert(path[0].clone(), value);
        return;
    }
    let child = object
        .entry(path[0].clone())
        .or_insert_with(|| Value::Object(Map::new()));
    set_at(child, &path[1..], value);
}

fn coerce_value(existing: Option<&Value>, raw: &str) -> Result<Value> {
    match existing {
        Some(Value::Bool(_)) => match raw.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "enabled" => Ok(Value::Bool(true)),
            "false" | "0" | "no" | "off" | "disabled" => Ok(Value::Bool(false)),
            _ => bail!("expected true or false, got '{raw}'"),
        },
        Some(Value::Number(_)) => {
            if let Ok(number) = raw.parse::<i64>() {
                Ok(json!(number))
            } else if let Ok(number) = raw.parse::<f64>() {
                if number.is_finite() {
                    Ok(json!(number))
                } else {
                    bail!("expected a number, got '{raw}'")
                }
            } else {
                bail!("expected a number, got '{raw}'")
            }
        }
        Some(Value::String(_)) => Ok(Value::String(raw.to_string())),
        Some(Value::Array(_)) | Some(Value::Object(_)) => {
            Ok(serde_json::from_str::<Value>(raw)
                .unwrap_or_else(|_| Value::String(raw.to_string())))
        }
        Some(Value::Null) => {
            Ok(serde_json::from_str::<Value>(raw)
                .unwrap_or_else(|_| Value::String(raw.to_string())))
        }
        None => Ok(Value::String(raw.to_string())),
    }
}

fn flatten_settings(value: &Value) -> Vec<(String, String)> {
    fn walk(prefix: &str, value: &Value, out: &mut Vec<(String, String)>) {
        match value {
            Value::Object(map) if !map.is_empty() => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                for key in keys {
                    let next = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    walk(&next, &map[key], out);
                }
            }
            other => {
                let text = match other {
                    Value::String(text) => text.clone(),
                    Value::Null => "null".to_string(),
                    Value::Bool(flag) => flag.to_string(),
                    Value::Number(number) => number.to_string(),
                    other => serde_json::to_string(other).unwrap_or_default(),
                };
                out.push((prefix.to_string(), text));
            }
        }
    }
    let mut out = Vec::new();
    walk("", value, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

// ---------------------------------------------------------------------------
// settings
// ---------------------------------------------------------------------------

pub fn handle_settings(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = parse_args(args, &[], &[])?;
    let (typed, raw) = load_settings_with_raw()?;
    let mut merged = settings_with_unknowns(&typed, raw.as_ref())?;

    if parsed.positionals.is_empty() {
        if json_output {
            printer.json_value(&merged)?;
        } else {
            for (key, value) in flatten_settings(&merged) {
                printer.line(format!("{key}={value}"));
            }
        }
        return Ok(());
    }

    let mut applied: Vec<(String, String)> = Vec::new();
    for assignment in &parsed.positionals {
        let Some((key, raw_value)) = assignment.split_once('=') else {
            bail!("invalid setting '{}': expected key=value", assignment);
        };
        let key = key.trim();
        if key.is_empty() {
            bail!("invalid setting '{}': the key cannot be empty", assignment);
        }
        let value_raw = raw_value.trim();
        let path = match resolve_setting_path(&merged, key) {
            Some(path) => path,
            None => {
                if key.contains('.') {
                    key.split('.')
                        .map(|segment| segment.trim().to_string())
                        .filter(|segment| !segment.is_empty())
                        .collect()
                } else {
                    vec![key.to_string()]
                }
            }
        };
        if path.is_empty() {
            bail!("invalid setting key '{key}'");
        }
        let existing = get_at(&merged, &path);
        let coerced = coerce_value(existing, value_raw)
            .with_context(|| format!("invalid value for '{key}'"))?;
        set_at(&mut merged, &path, coerced);
        applied.push((path.join("."), value_raw.to_string()));
    }

    write_settings_json(&merged)?;
    if json_output {
        printer.json_value(&merged)?;
    } else {
        for (key, value) in applied {
            printer.line(format!("{key}={value}"));
        }
        printer.status(format!(
            "Settings saved to {}",
            data::settings_path()?.display()
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// account
// ---------------------------------------------------------------------------

pub fn handle_account(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = parse_args(
        args,
        &["--switch", "--offline"],
        &["--list", "--sign-in", "--sign-out"],
    )?;

    #[derive(Debug, PartialEq, Eq)]
    enum AccountAction {
        List,
        SignIn,
        SignOut,
        Switch(String),
        Offline(String),
    }

    let flag_action = if parsed.has(&["--list"]) {
        Some(AccountAction::List)
    } else if parsed.has(&["--sign-in"]) {
        Some(AccountAction::SignIn)
    } else if parsed.has(&["--sign-out"]) {
        Some(AccountAction::SignOut)
    } else if let Some(name) = parsed.value(&["--switch"]) {
        Some(AccountAction::Switch(name.to_string()))
    } else if let Some(name) = parsed.value(&["--offline"]) {
        Some(AccountAction::Offline(name.to_string()))
    } else {
        None
    };

    let action = if let Some(action) = flag_action {
        if !parsed.positionals.is_empty() {
            bail!("unexpected argument '{}'", parsed.positionals[0]);
        }
        action
    } else if parsed.positionals.is_empty() {
        AccountAction::List
    } else {
        let first = &parsed.positionals[0];
        match normalize_token(first).as_str() {
            "list" | "ls" | "show" => {
                if parsed.positionals.len() > 1 {
                    bail!("unexpected argument '{}'", parsed.positionals[1]);
                }
                AccountAction::List
            }
            "sign-in" | "signin" | "login" => {
                if parsed.positionals.len() > 1 {
                    bail!("unexpected argument '{}'", parsed.positionals[1]);
                }
                AccountAction::SignIn
            }
            "sign-out" | "signout" | "logout" => {
                if parsed.positionals.len() > 1 {
                    bail!("unexpected argument '{}'", parsed.positionals[1]);
                }
                AccountAction::SignOut
            }
            "switch" | "use" => {
                if parsed.positionals.len() > 2 {
                    bail!("unexpected argument '{}'", parsed.positionals[2]);
                }
                let Some(name) = parsed.positionals.get(1) else {
                    bail!("missing account name (usage: account switch <name>)");
                };
                AccountAction::Switch(name.clone())
            }
            "offline" => {
                if parsed.positionals.len() > 2 {
                    bail!("unexpected argument '{}'", parsed.positionals[2]);
                }
                let Some(name) = parsed.positionals.get(1) else {
                    bail!("missing profile name (usage: account offline <name>)");
                };
                AccountAction::Offline(name.clone())
            }
            other => bail!(
                "unknown account action '{other}' (expected list, sign-in, sign-out, switch <name> or offline <name>)"
            ),
        }
    };

    match action {
        AccountAction::List => {
            let active_name = data::active_username();
            let active_kind = data::active_account_kind();
            let accounts = data::saved_accounts();
            let value = json!({
                "active": active_name.as_ref().map(|name| json!({
                    "username": name,
                    "kind": active_kind,
                })),
                "accounts": accounts.iter().map(|(name, kind)| json!({
                    "username": name,
                    "kind": kind,
                    "active": active_name.as_deref() == Some(name.as_str()),
                })).collect::<Vec<_>>(),
            });
            if json_output {
                printer.json_value(&value)?;
            } else {
                match &active_name {
                    Some(name) => printer.line(format!(
                        "Active account: {} ({})",
                        name,
                        active_kind.unwrap_or("unknown")
                    )),
                    None => printer.line("Active account: none"),
                }
                if accounts.is_empty() {
                    printer.line("Saved accounts: none");
                } else {
                    printer.line("Saved accounts:");
                    for (name, kind) in &accounts {
                        let mark = if active_name.as_deref() == Some(name.as_str()) {
                            " [active]"
                        } else {
                            ""
                        };
                        printer.line(format!("  {name} ({kind}){mark}"));
                    }
                }
            }
        }
        AccountAction::SignIn => {
            let device = {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .context("building the sign-in runtime")?;
                runtime
                    .block_on(crate::launcher::auth::request_device_code())
                    .context("requesting a Microsoft device code")?
            };
            printer.status(format!("To sign in, open: {}", device.verification_uri));
            printer.status(format!("Enter code: {}", device.user_code));
            printer.status(format!(
                "Waiting for Microsoft authorization (expires in {}s)...",
                device.expires_in
            ));
            let deadline = Instant::now() + Duration::from_secs(device.expires_in.max(1));
            let (username, uuid) = loop {
                if Instant::now() >= deadline {
                    bail!("the Microsoft device code expired; run sign-in again");
                }
                let step = crate::launcher::auth::device_flow_sign_in_blocking(&device.device_code)
                    .context("waiting for Microsoft sign-in")?;
                match step {
                    crate::launcher::auth::DeviceFlowStep::Pending => {
                        std::thread::sleep(Duration::from_secs(device.interval.max(1)));
                    }
                    crate::launcher::auth::DeviceFlowStep::SignedIn { username, uuid } => {
                        break (username, uuid);
                    }
                }
            };
            let value = json!({ "signed_in": true, "username": username, "uuid": uuid });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!("Signed in as {username} ({uuid})."));
            }
        }
        AccountAction::SignOut => {
            data::clear_active_session().context("clearing the active session")?;
            let value = json!({ "signed_out": true });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line("Signed out. Saved accounts were kept.");
            }
        }
        AccountAction::Switch(name) => {
            data::switch_active_account(&name)
                .with_context(|| format!("switching to saved account '{name}'"))?;
            let kind = data::active_account_kind();
            let value = json!({ "switched": true, "active": name, "kind": kind });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!(
                    "Active account: {} ({})",
                    name,
                    kind.unwrap_or("unknown")
                ));
            }
        }
        AccountAction::Offline(name) => {
            let name = name.trim().to_string();
            if name.is_empty() {
                bail!("the offline profile name cannot be empty");
            }
            offline_profile(&name)?;
            let value = json!({ "active": name, "kind": "offline" });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!("Active offline profile: {name}"));
            }
        }
    }
    Ok(())
}

fn offline_profile(name: &str) -> Result<()> {
    #[cfg(feature = "offline-login")]
    {
        let exists = data::saved_accounts()
            .iter()
            .any(|(saved, kind)| saved == name && *kind == "offline");
        if exists {
            data::switch_active_account(name)?;
        } else {
            crate::launcher::java::launch::offline_account_named(name)?;
        }
        Ok(())
    }
    #[cfg(not(feature = "offline-login"))]
    {
        let _ = name;
        bail!(
            "offline profiles are not available in this build (rebuild with the 'offline-login' feature)"
        )
    }
}

// ---------------------------------------------------------------------------
// skin
// ---------------------------------------------------------------------------

pub fn handle_skin(args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = parse_args(
        args,
        &["--upload", "--cape", "--name"],
        &["--slim", "--save"],
    )?;
    let upload_flag = parsed.value(&["--upload"]);
    let cape_flag = parsed.value(&["--cape"]);
    if upload_flag.is_some() && cape_flag.is_some() {
        bail!("choose either --upload or --cape, not both");
    }

    let positional_action = parsed
        .positionals
        .first()
        .map(|token| normalize_token(token));
    let action = if upload_flag.is_some() {
        if !parsed.positionals.is_empty() {
            bail!("unexpected argument '{}'", parsed.positionals[0]);
        }
        "upload"
    } else if cape_flag.is_some() {
        if !parsed.positionals.is_empty() {
            bail!("unexpected argument '{}'", parsed.positionals[0]);
        }
        "cape"
    } else if let Some(action) = positional_action.as_deref() {
        match action {
            "show" | "current" | "status" => "show",
            "upload" | "set" => "upload",
            "cape" | "capes" => "cape",
            other => bail!("unknown skin action '{other}' (expected show, upload <file.png> or cape <id|none|list>)"),
        }
    } else {
        "show"
    };

    match action {
        "show" => {
            if parsed.positionals.len() > 1 {
                bail!("unexpected argument '{}'", parsed.positionals[1]);
            }
            let (path, variant, player) = crate::launcher::skins::fetch_account_skin_blocking()
                .context("fetching the active account's skin")?;
            let value = json!({
                "player": player,
                "variant": variant.as_str(),
                "path": path.display().to_string(),
            });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!("Player: {player}"));
                printer.line(format!("Variant: {}", variant.as_str()));
                printer.line(format!("Skin: {}", path.display()));
            }
        }
        "upload" => {
            let path = match upload_flag {
                Some(path) => path.to_string(),
                None => {
                    let Some(path) = parsed.positionals.get(1) else {
                        bail!("missing skin file (usage: skin --upload <path.png> or skin upload <path.png>)");
                    };
                    if parsed.positionals.len() > 2 {
                        bail!("unexpected argument '{}'", parsed.positionals[2]);
                    }
                    path.clone()
                }
            };
            let path = PathBuf::from(&path);
            let bytes = std::fs::read(&path)
                .with_context(|| format!("reading skin file '{}'", path.display()))?;
            let slim = parsed.has(&["--slim"]);
            crate::launcher::skins::upload_skin_blocking(&bytes, slim)
                .with_context(|| format!("uploading skin '{}'", path.display()))?;
            let cached = crate::launcher::skins::cache_uploaded_skin(&bytes).ok();
            let saved = if parsed.has(&["--save"]) {
                let dir = crate::launcher::saved_skins::skins_dir()?;
                let name = parsed
                    .value(&["--name"])
                    .map(str::to_string)
                    .or_else(|| {
                        path.file_stem()
                            .and_then(|stem| stem.to_str())
                            .map(str::to_string)
                    })
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "Uploaded skin".to_string());
                Some(crate::launcher::saved_skins::add(
                    &dir, &name, &bytes, slim,
                )?)
            } else {
                None
            };
            let value = json!({
                "uploaded": true,
                "slim": slim,
                "source": path.display().to_string(),
                "cached": cached.as_ref().map(|p| p.display().to_string()),
                "saved": saved.as_ref().map(|skin| json!({
                    "id": skin.id,
                    "name": skin.name,
                    "slim": skin.slim,
                })),
            });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!(
                    "Uploaded skin '{}' ({})",
                    path.display(),
                    if slim { "slim" } else { "classic" }
                ));
                if let Some(saved) = saved {
                    printer.line(format!(
                        "Saved to the skin library as {} ({}).",
                        saved.name, saved.id
                    ));
                }
            }
        }
        "cape" => {
            let target = match cape_flag {
                Some(target) => target.to_string(),
                None => {
                    let Some(target) = parsed.positionals.get(1) else {
                        bail!("missing cape id (usage: skin --cape <id|none|list>)");
                    };
                    if parsed.positionals.len() > 2 {
                        bail!("unexpected argument '{}'", parsed.positionals[2]);
                    }
                    target.clone()
                }
            };
            let lower = target.trim().to_ascii_lowercase();
            if lower == "list" {
                let capes = crate::launcher::skins::fetch_profile_capes_blocking()
                    .context("listing the account's capes")?;
                let value = json!({
                    "capes": capes.iter().map(|cape| json!({
                        "id": cape.id,
                        "alias": cape.alias,
                        "active": cape.active,
                    })).collect::<Vec<_>>(),
                });
                if json_output {
                    printer.json_value(&value)?;
                } else if capes.is_empty() {
                    printer.line("The account has no capes.");
                } else {
                    for cape in capes {
                        let alias = cape.alias.unwrap_or_else(|| "Cape".to_string());
                        let mark = if cape.active { " [active]" } else { "" };
                        printer.line(format!("{}  {}{}", cape.id, alias, mark));
                    }
                }
            } else if matches!(lower.as_str(), "none" | "clear" | "off") {
                crate::launcher::skins::set_active_cape_blocking(None)
                    .context("clearing the active cape")?;
                let value = json!({ "cleared": true, "cape": null });
                if json_output {
                    printer.json_value(&value)?;
                } else {
                    printer.line("Cape cleared.");
                }
            } else {
                let id = target.trim();
                crate::launcher::skins::set_active_cape_blocking(Some(id))
                    .with_context(|| format!("setting cape '{id}'"))?;
                let value = json!({ "cape": id, "cleared": false });
                if json_output {
                    printer.json_value(&value)?;
                } else {
                    printer.line(format!("Active cape set to {id}."));
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// logs / share-log
// ---------------------------------------------------------------------------

fn newest_file_in(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .map(|(time, _)| modified > *time)
            .unwrap_or(true)
        {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

pub(crate) fn newest_crash_report(dir: &Path) -> Option<PathBuf> {
    newest_file_in(dir)
}

fn server_log_path(name: &str, crash: bool) -> Result<PathBuf> {
    let name = server::validate_host_name(name)?;
    let dir = server::host_dir(&name)?;
    if crash {
        newest_crash_report(&dir.join("crash-reports")).ok_or_else(|| {
            anyhow!(
                "no crash reports found for server '{name}' ({})",
                dir.join("crash-reports").display()
            )
        })
    } else {
        let path = dir.join("logs").join("latest.log");
        if path.is_file() {
            Ok(path)
        } else {
            bail!(
                "no log found for server '{name}' (expected {})",
                path.display()
            )
        }
    }
}

fn push_secret(secrets: &mut Vec<String>, value: &str, min_len: usize) {
    let trimmed = value.trim();
    if trimmed.len() >= min_len {
        secrets.push(trimmed.to_string());
        let slashed = trimmed.replace('\\', "/");
        let backslashed = trimmed.replace('/', "\\");
        if slashed != trimmed && slashed.len() >= min_len {
            secrets.push(slashed.clone());
        }
        if backslashed != trimmed && backslashed != slashed && backslashed.len() >= min_len {
            secrets.push(backslashed);
        }
    }
}

/// Remove private data (home/data paths, usernames, tokens, UUIDs) from a log
/// before uploading it to mclo.gs.
fn scrub_log(text: &str) -> String {
    let mut secrets: Vec<String> = Vec::new();
    if let Ok(dir) = data::data_dir() {
        push_secret(&mut secrets, &dir.to_string_lossy(), 3);
    }
    for key in ["USERPROFILE", "HOME"] {
        if let Ok(value) = std::env::var(key) {
            push_secret(&mut secrets, &value, 3);
        }
    }
    for key in ["USERNAME", "USER"] {
        if let Ok(value) = std::env::var(key) {
            if value.trim().len() >= 3 {
                push_secret(&mut secrets, &value, 3);
            }
        }
    }
    if let Some(name) = data::active_username() {
        push_secret(&mut secrets, &name, 3);
    }
    for (name, _) in data::saved_accounts() {
        push_secret(&mut secrets, &name, 3);
    }
    if let Ok(session) = crate::launcher::auth::load_session() {
        push_secret(&mut secrets, &session.username, 3);
        push_secret(&mut secrets, &session.uuid, 8);
        push_secret(&mut secrets, &session.mc_access_token, 8);
        push_secret(&mut secrets, &session.ms_refresh_token, 8);
    }
    secrets.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    secrets.dedup();
    let mut out = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(&secret, "[redacted]");
        }
    }
    out
}

fn tail_lines(text: &str, max: usize) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    if max == 0 {
        Vec::new()
    } else if lines.len() > max {
        lines[lines.len() - max..].to_vec()
    } else {
        lines
    }
}

pub fn handle_logs(
    mode: EngineMode,
    args: &[String],
    json_output: bool,
    share: bool,
) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = parse_args(args, &["--instance", "--server", "--lines"], &["--crash"])?;
    if !parsed.positionals.is_empty() {
        bail!("unexpected argument '{}'", parsed.positionals[0]);
    }
    let instance_selector = parsed.value(&["--instance"]);
    let server_selector = parsed.value(&["--server"]);
    if instance_selector.is_some() && server_selector.is_some() {
        bail!("choose either --instance or --server, not both");
    }
    let lines_value = parsed.value(&["--lines"]);
    let line_limit: Option<usize> = match lines_value {
        Some(raw) => Some(raw.trim().parse::<usize>().map_err(|_| {
            anyhow!("invalid --lines value '{raw}': expected a non-negative number")
        })?),
        None => None,
    };
    let crash = parsed.has(&["--crash"]);

    let path = if let Some(server_name) = server_selector {
        server_log_path(server_name, crash)?
    } else {
        match mode {
            EngineMode::Java => super::java_engine::resolve_log(instance_selector, crash)?,
            EngineMode::Rust => super::rust_engine::resolve_log(instance_selector, crash)?,
        }
    };
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let content = String::from_utf8_lossy(&bytes).into_owned();
    let total_lines = content.lines().count();

    if share {
        let selected_text = match line_limit {
            Some(limit) => {
                let selected = tail_lines(&content, limit);
                let mut text = selected.join("\n");
                if !text.is_empty() {
                    text.push('\n');
                }
                text
            }
            None => content.clone(),
        };
        let scrubbed = scrub_log(&selected_text);
        printer.status(format!(
            "Uploading {} ({} line(s)) to mclo.gs...",
            path.display(),
            selected_text.lines().count()
        ));
        let shared = crate::launcher::horizon::share_log_blocking(&scrubbed)
            .context("uploading the log to mclo.gs")?;
        let value = json!({
            "url": shared.url,
            "id": shared.id,
            "token": shared.token,
            "path": path.display().to_string(),
            "line_count": selected_text.lines().count(),
        });
        if json_output {
            printer.json_value(&value)?;
        } else {
            printer.line(format!("Log shared: {}", shared.url));
            printer.line(format!("Delete token: {}", shared.token));
        }
        return Ok(());
    }

    let limit = line_limit.unwrap_or(200);
    let selected = tail_lines(&content, limit);
    let value = json!({
        "path": path.display().to_string(),
        "total_lines": total_lines,
        "line_count": selected.len(),
        "lines": selected,
    });
    if json_output {
        printer.json_value(&value)?;
    } else {
        for line in selected {
            printer.line(line);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// server (dedicated hosts)
// ---------------------------------------------------------------------------

fn parse_software(input: &str) -> Option<ServerSoftware> {
    let raw = input.trim();
    let needle = raw.to_ascii_lowercase();
    if let Some(software) = ServerSoftware::ALL.iter().copied().find(|software| {
        software.slug().eq_ignore_ascii_case(&needle)
            || software.label().eq_ignore_ascii_case(raw)
            || software
                .label()
                .replace(' ', "-")
                .eq_ignore_ascii_case(&needle)
    }) {
        return Some(software);
    }
    match needle.as_str() {
        "minecraft" | "vanilla" => Some(ServerSoftware::Vanilla),
        "bedrock" => Some(ServerSoftware::Bedrock),
        "paper" | "papermc" => Some(ServerSoftware::Paper),
        "purpur" => Some(ServerSoftware::Purpur),
        "pufferfish" => Some(ServerSoftware::Pufferfish),
        "leaf" => Some(ServerSoftware::Leaf),
        "folia" => Some(ServerSoftware::Folia),
        "forge" => Some(ServerSoftware::Forge),
        "neoforge" => Some(ServerSoftware::NeoForge),
        "fabric" => Some(ServerSoftware::Fabric),
        "quilt" => Some(ServerSoftware::Quilt),
        "arclight" => Some(ServerSoftware::Arclight),
        "mohist" => Some(ServerSoftware::Mohist),
        "pumpkin" | "pumpkinmc" => Some(ServerSoftware::Pumpkin),
        "steel" | "steelmc" => Some(ServerSoftware::Steel),
        "horizon" | "horizon-server" => Some(ServerSoftware::Horizon),
        "sunrise" | "sunrise-server" => Some(ServerSoftware::Sunrise),
        _ => None,
    }
}

fn software_allowed(mode: EngineMode, software: ServerSoftware) -> bool {
    let rust_based = software.category() == SoftwareCategory::RustBased;
    match mode {
        EngineMode::Java => !rust_based,
        EngineMode::Rust => rust_based,
    }
}

fn allowed_software_list(mode: EngineMode) -> String {
    ServerSoftware::ALL
        .iter()
        .copied()
        .filter(|software| software_allowed(mode, *software))
        .map(|software| software.slug())
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_game_mode(value: &str) -> Result<GameMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "survival" | "0" => Ok(GameMode::Survival),
        "creative" | "1" => Ok(GameMode::Creative),
        "adventure" | "2" => Ok(GameMode::Adventure),
        other => bail!("unknown gamemode '{other}' (expected survival, creative or adventure)"),
    }
}

fn parse_difficulty(value: &str) -> Result<Difficulty> {
    match value.trim().to_ascii_lowercase().as_str() {
        "peaceful" => Ok(Difficulty::Peaceful),
        "easy" => Ok(Difficulty::Easy),
        "hard" => Ok(Difficulty::Hard),
        "hardcore" => Ok(Difficulty::Hardcore),
        other => bail!("unknown difficulty '{other}' (expected peaceful, easy, hard or hardcore)"),
    }
}

fn parse_join(value: &str) -> Result<JoinPolicy> {
    match value.trim().to_ascii_lowercase().as_str() {
        "friends" | "friends-only" | "whitelist" | "white-list" | "true" => Ok(JoinPolicy::Friends),
        "everyone" | "all" | "public" | "false" => Ok(JoinPolicy::Everyone),
        other => bail!("unknown join policy '{other}' (expected friends or everyone)"),
    }
}

fn host_json(host: &ServerHost) -> Value {
    let mut value = serde_json::to_value(host).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        if let Ok(dir) = server::host_dir(&host.name) {
            object.insert("path".to_string(), json!(dir.display().to_string()));
        }
    }
    value
}

fn server_usage(mode: EngineMode) -> String {
    format!(
        "Usage: folamc --{} --server [list|create <name>|start <name>|delete <name>]",
        mode.as_str()
    )
}

pub fn handle_server(mode: EngineMode, args: &[String], json_output: bool) -> Result<()> {
    let printer = Printer::new(json_output);
    let parsed = parse_args(
        args,
        &[
            "--software",
            "--mc-version",
            "--loader-version",
            "--motd",
            "--seed",
            "--gamemode",
            "--difficulty",
            "--join",
            "--world",
        ],
        &["--offline-accounts", "--accept-eula"],
    )?;
    let subcommand = parsed
        .positionals
        .first()
        .map(|token| normalize_token(token))
        .unwrap_or_else(|| "list".to_string());

    match subcommand.as_str() {
        "list" | "ls" => {
            if parsed.positionals.len() > 1 {
                bail!("unexpected argument '{}'", parsed.positionals[1]);
            }
            let hosts = server::host::list().context("listing server hosts")?;
            let value = json!({
                "engine": mode.as_str(),
                "hosts": hosts.iter().map(host_json).collect::<Vec<_>>(),
            });
            if json_output {
                printer.json_value(&value)?;
            } else if hosts.is_empty() {
                printer.line(format!(
                    "No server hosts. Create one with 'folamc --{} --server create <name> --accept-eula'.",
                    mode.as_str()
                ));
            } else {
                printer.line("NAME\tSOFTWARE\tMINECRAFT\tLOADER\tENGINE");
                for host in &hosts {
                    let loader = host.loader_version.as_deref().unwrap_or("-");
                    printer.line(format!(
                        "{}\t{}\t{}\t{}\t{} ({})",
                        host.name,
                        host.software.slug(),
                        host.mc_version,
                        loader,
                        host.engine_version,
                        host.engine_file
                    ));
                }
            }
        }
        "create" => {
            if parsed.positionals.len() < 2 {
                bail!("missing server name\n{}", server_usage(mode));
            }
            if parsed.positionals.len() > 2 {
                bail!("unexpected argument '{}'", parsed.positionals[2]);
            }
            let name = server::validate_host_name(&parsed.positionals[1])?;
            let software = match parsed.value(&["--software"]) {
                Some(raw) => {
                    let Some(software) = parse_software(raw) else {
                        bail!(
                            "unknown server software '{raw}' (available in {} mode: {})",
                            mode.as_str(),
                            allowed_software_list(mode)
                        );
                    };
                    if !software_allowed(mode, software) {
                        bail!(
                            "server software '{}' is not available in {} mode (available: {})",
                            software.slug(),
                            mode.as_str(),
                            allowed_software_list(mode)
                        );
                    }
                    software
                }
                None => match mode {
                    EngineMode::Java => ServerSoftware::Paper,
                    EngineMode::Rust => ServerSoftware::Pumpkin,
                },
            };
            if !parsed.has(&["--accept-eula"]) {
                bail!("you must accept the Minecraft EULA to create a server (pass --accept-eula)");
            }
            let status_channel = UpdateChannel::Release;
            printer.status(format!("Loading the {} server index...", software.label()));
            let index = server::catalog::load_index(software, status_channel)
                .with_context(|| format!("loading the {} server index", software.label()))?;
            let mc_versions = index.mc_versions();
            let mc_version = match parsed.value(&["--mc-version"]) {
                Some(version) => version.trim().to_string(),
                None => mc_versions.first().cloned().ok_or_else(|| {
                    anyhow!("the {} index lists no Minecraft versions", software.label())
                })?,
            };
            if mc_version.is_empty() {
                bail!("the Minecraft version cannot be empty");
            }
            let provided_loader = parsed.value(&["--loader-version"]).map(str::to_string);
            if provided_loader.is_some() && !software.takes_loader() {
                bail!(
                    "--loader-version only applies to modded/hybrid software ({} has no loader)",
                    software.slug()
                );
            }
            let loader_version = if software.takes_loader() {
                match provided_loader {
                    Some(version) => Some(version),
                    None => index
                        .loader_versions_for_picker(&mc_version)
                        .into_iter()
                        .next(),
                }
            } else {
                None
            };
            let build = index
                .find(&mc_version, loader_version.as_deref())
                .ok_or_else(|| {
                    let loaders = index.loader_versions_for_picker(&mc_version);
                    let mut detail = format!(
                        "no {} build found for Minecraft {}",
                        software.label(),
                        mc_version
                    );
                    if !mc_versions.is_empty() {
                        detail.push_str(&format!(
                            " (available Minecraft versions: {})",
                            mc_versions
                                .iter()
                                .take(12)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    if !loaders.is_empty() {
                        detail.push_str(&format!(
                            " (loader versions: {})",
                            loaders
                                .iter()
                                .take(12)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    anyhow!(detail)
                })?;
            let build = build.clone();
            if build.version.trim().is_empty() {
                bail!(
                    "the {} index returned a build without a version",
                    software.label()
                );
            }
            printer.status(format!(
                "Ensuring the shared {} {} engine is in the store...",
                software.label(),
                build.version
            ));
            let mut last_percent = 0u64;
            let mut progress = |done: u64, total: u64| {
                if total > 0 {
                    let percent = done.saturating_mul(100) / total;
                    if percent >= last_percent + 20 || (done >= total && last_percent < 100) {
                        last_percent = percent;
                        if !json_output {
                            eprintln!("  downloading... {percent}%");
                        }
                    }
                }
            };
            let stored =
                server::store::ensure(software, &build, None, &mut progress).with_context(|| {
                    format!("ensuring the {} {} engine", software.label(), build.version)
                })?;
            let engine_file = stored
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .or_else(|| (!build.filename.trim().is_empty()).then(|| build.filename.clone()))
                .unwrap_or_else(|| "server.jar".to_string());
            let game_mode = match parsed.value(&["--gamemode"]) {
                Some(value) => parse_game_mode(value)?,
                None => GameMode::default(),
            };
            let difficulty = match parsed.value(&["--difficulty"]) {
                Some(value) => parse_difficulty(value)?,
                None => Difficulty::default(),
            };
            if difficulty == Difficulty::Hardcore && !software.supports_hardcore(&mc_version) {
                bail!(
                    "hardcore difficulty is not supported by {} on Minecraft {}",
                    software.label(),
                    mc_version
                );
            }
            let join = match parsed.value(&["--join"]) {
                Some(value) => parse_join(value)?,
                None => JoinPolicy::default(),
            };
            let world = match parsed.value(&["--world"]) {
                Some(value) if value.trim().eq_ignore_ascii_case("new") => WorldChoice::New,
                Some(value) => {
                    let source = value.trim();
                    if !Path::new(source).is_dir() {
                        bail!("the world folder '{}' does not exist", source);
                    }
                    WorldChoice::Existing {
                        source: source.to_string(),
                    }
                }
                None => WorldChoice::New,
            };
            let motd = parsed
                .value(&["--motd"])
                .map(str::to_string)
                .unwrap_or_else(|| format!("A FolaMC {} server", software.label()));
            let draft = ServerHost {
                name: name.clone(),
                software,
                mc_version: mc_version.clone(),
                loader_version: loader_version.clone(),
                motd,
                world,
                seed: parsed.value(&["--seed"]).unwrap_or_default().to_string(),
                game_mode,
                difficulty,
                join,
                offline_accounts: parsed.has(&["--offline-accounts"]),
                eula_accepted: true,
                created_unix: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                engine_version: String::new(),
                engine_file: String::new(),
            };
            server::host::validate(&draft)?;
            printer.status(format!(
                "Ensuring the shared {} {} engine is in the store...",
                software.label(),
                build.version
            ));
            let mut last_percent = 0u64;
            let mut progress = |done: u64, total: u64| {
                if total > 0 {
                    let percent = done.saturating_mul(100) / total;
                    if percent >= last_percent + 20 || (done >= total && last_percent < 100) {
                        last_percent = percent;
                        if !json_output {
                            eprintln!("  downloading... {percent}%");
                        }
                    }
                }
            };
            let stored = server::store::ensure(software, &build, loader_version.as_deref(), &mut progress)
                .with_context(|| format!("ensuring the {} {} engine", software.label(), build.version))?;
            let engine_file = stored
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .or_else(|| (!build.filename.trim().is_empty()).then(|| build.filename.clone()))
                .unwrap_or_else(|| "server.jar".to_string());
            let host = ServerHost {
                engine_version: stored.version.clone(),
                engine_file: engine_file.clone(),
                ..draft
            };
            let dir =
                server::host::create(&host).with_context(|| format!("creating server '{name}'"))?;
            let value = json!({
                "engine": mode.as_str(),
                "host": host_json(&host),
                "path": dir.display().to_string(),
            });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!("Created server '{name}'"));
                printer.line(format!(
                    "  Software: {} ({})",
                    software.label(),
                    software.slug()
                ));
                let loader_suffix = loader_version
                    .as_deref()
                    .map(|version| format!(", loader {version}"))
                    .unwrap_or_default();
                printer.line(format!("  Minecraft: {mc_version}{loader_suffix}"));
                printer.line(format!("  Engine: {} ({engine_file})", stored.version));
                printer.line(format!("  Path: {}", dir.display()));
                printer.line(format!(
                    "  Start with: folamc --{} --server start {name}",
                    mode.as_str()
                ));
            }
        }
        "start" => {
            if parsed.positionals.len() < 2 {
                bail!("missing server name\n{}", server_usage(mode));
            }
            if parsed.positionals.len() > 2 {
                bail!("unexpected argument '{}'", parsed.positionals[2]);
            }
            let name = server::validate_host_name(&parsed.positionals[1])?;
            let host =
                server::host::load(&name).with_context(|| format!("loading server '{name}'"))?;
            let dir = server::host_dir(&name)?;
            let engine =
                server::store::engine_path(host.software, &host.engine_version, &host.engine_file)?;
            if !engine.is_file() {
                bail!(
                    "the {} {} engine is missing from the shared store ({}); recreate a server to download it",
                    host.software.label(),
                    host.engine_version,
                    engine.display()
                );
            }
            printer.status(format!(
                "Starting server '{}' ({} {}) - press Ctrl+C to stop...",
                host.name,
                host.software.label(),
                host.engine_version
            ));
            let mut command = if host.software.java_based() {
                let Some((java, _, _)) = crate::launcher::java::javamanager::detect_any_java()
                else {
                    bail!("no Java runtime was found; install Java or set JAVA_HOME before starting '{}'", host.name);
                };
                let mut command = Command::new(java);
                command
                    .arg("-Xms1G")
                    .arg("-Xmx2G")
                    .arg("-jar")
                    .arg(&engine)
                    .arg("nogui");
                command
            } else {
                Command::new(&engine)
            };
            if json_output {
                // Keep stdout as the single JSON document: the server's
                // console goes to stderr in JSON mode.
                command.stdout(Stdio::piped()).stderr(Stdio::piped());
            }
            let mut child = command
                .spawn()
                .with_context(|| format!("starting {name}"))?;
            let stream_threads: Vec<std::thread::JoinHandle<()>> = [
                child
                    .stdout
                    .take()
                    .map(|out| Box::new(out) as Box<dyn std::io::Read + Send>),
                child
                    .stderr
                    .take()
                    .map(|err| Box::new(err) as Box<dyn std::io::Read + Send>),
            ]
            .into_iter()
            .flatten()
            .map(|stream| {
                std::thread::spawn(move || {
                    let reader = BufReader::new(stream);
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        eprintln!("{line}");
                    }
                })
            })
            .collect();
            let status = child.wait().context("waiting for the server process")?;
            for thread in stream_threads {
                let _ = thread.join();
            }
            let code = status.code();
            let value = json!({
                "name": host.name,
                "engine": mode.as_str(),
                "exit_code": code,
                "success": status.success(),
            });
            if !status.success() {
                if json_output {
                    printer.json_value(&value)?;
                }
                bail!("server '{}' exited with {status}", host.name);
            }
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!("Server '{}' stopped (exit code 0).", host.name));
            }
        }
        "delete" | "remove" | "rm" => {
            if parsed.positionals.len() < 2 {
                bail!("missing server name\n{}", server_usage(mode));
            }
            if parsed.positionals.len() > 2 {
                bail!("unexpected argument '{}'", parsed.positionals[2]);
            }
            let name = server::validate_host_name(&parsed.positionals[1])?;
            let removed =
                server::host::delete(&name).with_context(|| format!("deleting server '{name}'"))?;
            if !removed {
                bail!("no server named '{name}'");
            }
            let value = json!({ "deleted": true, "name": name });
            if json_output {
                printer.json_value(&value)?;
            } else {
                printer.line(format!(
                    "Deleted server '{name}'. The shared engine store was kept."
                ));
            }
        }
        other => bail!(
            "unknown server subcommand '{other}'\n{}",
            server_usage(mode)
        ),
    }
    Ok(())
}
