//! Horizon's Launch API: what a build says it supports (`--launch-api`).

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::process;
use crate::rust::release::{is_folder_name, Cancelled};

/// The Launch API line FolaMC speaks: a newer build of it only adds.
const LINE: &str = "0.1.";
/// Generous: a virus scanner may read a new program first.
pub(crate) const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);

/// The reply of `horizon-client` or `horizon-prepare`.
#[derive(Debug)]
pub(crate) struct LaunchApi {
    reply: Value,
    options: BTreeSet<String>,
}

impl LaunchApi {
    /// Ask `program`, one of the engine's own.
    pub(crate) fn ask(program: &Path, cancel: &AtomicBool) -> Result<Self> {
        let mut command = Command::new(program);
        command.arg("--launch-api");
        let answer = process::capture(command, ANSWER_TIMEOUT, cancel).map_err(|e| {
            match e.is::<Cancelled>() {
                true => e,
                false => e.context("Horizon does not start on this computer"),
            }
        })?;
        if answer.code != Some(0) {
            bail!(
                "Horizon could not say what it supports: {}",
                answer.err.last().map_or("no answer", String::as_str)
            );
        }
        Self::parse(&answer.out.join("\n"))
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let reply: Value =
            serde_json::from_str(text).context("Horizon sent an answer FolaMC cannot read")?;
        let version = reply
            .get("launch_api")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if !version.starts_with(LINE) {
            bail!(
                "This Horizon version needs a newer FolaMC (its launch API is {version}). \
                 Update FolaMC or pick an older Horizon version."
            );
        }
        let options = reply
            .get("options")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|option| option.get("name")?.as_str())
            .map(String::from)
            .collect();
        Ok(Self { reply, options })
    }

    pub(crate) fn accepts(&self, option: &str) -> bool {
        self.options.contains(option)
    }

    /// Fail unless the build takes every one of `options`.
    pub(crate) fn require(&self, options: &[&str]) -> Result<()> {
        match options.iter().find(|option| !self.accepts(option)) {
            None => Ok(()),
            Some(option) => bail!(
                "This Horizon version cannot be used with FolaMC: it does not take {option}."
            ),
        }
    }

    fn number(&self, key: &str) -> Result<u32> {
        self.reply
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| anyhow!("Horizon did not say its {key}"))
    }
}

/// What a build's preparer works with.
#[derive(Debug)]
pub(crate) struct PreparerApi {
    pub api: LaunchApi,
    pub minecraft: String,
    pub java_major: u32,
    /// The resources' layout and contents: what `--check` compares, next to
    /// the Minecraft version.
    pub schema: u32,
    pub output_version: u32,
}

impl PreparerApi {
    pub(crate) fn from_reply(api: LaunchApi) -> Result<Self> {
        let minecraft = api
            .reply
            .get("minecraft")
            .and_then(Value::as_str)
            .filter(|version| is_folder_name(version))
            .ok_or_else(|| anyhow!("Horizon did not say its Minecraft version"))?
            .to_string();
        Ok(Self {
            minecraft,
            java_major: api.number("java_major")?,
            schema: api.number("schema")?,
            output_version: api.number("output_version")?,
            api,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"{"launch_api": "0.1.1", "horizon": "nightly", "minecraft": "26.4.1",
        "java_major": 25, "schema": 7, "output_version": 31, "new_field": [],
        "options": [{"name": "--prepare", "value": null}, {"name": "--output", "value": "PATH"}]}"#;

    #[test]
    fn a_reply_gives_the_pins_and_the_options() {
        let api = PreparerApi::from_reply(LaunchApi::parse(REPLY).unwrap()).unwrap();

        assert_eq!(api.minecraft, "26.4.1");
        assert_eq!(api.java_major, 25);
        assert_eq!((api.schema, api.output_version), (7, 31));
        assert!(api.api.require(&["--prepare", "--output"]).is_ok());
        let error = api.api.require(&["--prepare", "--check"]).unwrap_err();
        assert!(error.to_string().contains("--check"), "{error}");
    }

    #[test]
    fn another_launch_api_line_is_refused() {
        for version in ["0.2.0", "1.0.0", "0.10.1"] {
            let error = LaunchApi::parse(&REPLY.replace("0.1.1", version)).unwrap_err();
            assert!(error.to_string().contains("newer FolaMC"), "{error}");
        }
        assert!(LaunchApi::parse("{}").is_err());
        assert!(LaunchApi::parse("usage: horizon").is_err());
    }

    #[test]
    fn a_minecraft_version_that_is_no_folder_name_is_refused() {
        let reply = LaunchApi::parse(&REPLY.replace("26.4.1", "../26")).unwrap();

        assert!(PreparerApi::from_reply(reply).is_err());
    }
}
