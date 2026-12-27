//! Terminal output helpers shared by the CLI handlers.
//!
//! Results go to stdout; status/progress lines go to stderr so commands stay
//! pipe-friendly. In `--json` mode only the single JSON document is written
//! to stdout.

use anyhow::Result;
use serde_json::Value;

/// A tiny printer shared by every CLI handler. Whether the command is in
/// `--json` mode is carried by the handler's own `json_output` flag; this
/// type only centralizes where lines go so stdout stays pipe-friendly.
#[derive(Clone, Copy)]
pub struct Printer;

impl Printer {
    pub fn new(_json: bool) -> Self {
        Self
    }

    /// A progress/status line. Always stderr so stdout stays parseable.
    pub fn status(&self, message: impl AsRef<str>) {
        eprintln!("{}", message.as_ref());
    }

    /// A plain result line on stdout (human mode).
    pub fn line(&self, message: impl AsRef<str>) {
        println!("{}", message.as_ref());
    }

    /// Print `value` as pretty JSON on stdout.
    pub fn json_value(&self, value: &Value) -> Result<()> {
        println!("{}", serde_json::to_string_pretty(value)?);
        Ok(())
    }
}
