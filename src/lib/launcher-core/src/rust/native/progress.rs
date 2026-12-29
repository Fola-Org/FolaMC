//! The helper's download lines as numbers.
//!
//! On a terminal the helper says how far a download is on every line:
//! `Getting the mod tools for the Dec 28 update: 12 of 198 MB`, or
//! `Downloading Rust 1.90.0 (once): 37%`. These are read here, so the
//! launcher's own bar can move with them.

/// A download's progress, as one of the helper's lines says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Download {
    /// What is downloaded, without the numbers.
    pub label: String,
    /// How far: megabytes, or percent.
    pub done: u64,
    /// How much in all, in the same unit.
    pub total: u64,
}

/// The numbers in `line`, when it is one of the helper's progress lines.
pub(super) fn parse(line: &str) -> Option<Download> {
    // The builder's errors can carry numbers too; they are not progress.
    if line.starts_with("error: ") || line.starts_with("warning: ") {
        return None;
    }
    let (label, numbers) = line.rsplit_once(": ")?;
    let label = label.trim();
    if label.is_empty() {
        return None;
    }
    let numbers = numbers.trim();
    let (done, total) = if let Some(counts) = numbers.strip_suffix(" MB") {
        let (done, total) = counts.split_once(" of ")?;
        (done.trim().parse().ok()?, total.trim().parse().ok()?)
    } else if let Some(percent) = numbers.strip_suffix('%') {
        (percent.trim().parse().ok()?, 100)
    } else {
        return None;
    };
    if total == 0 {
        return None;
    }
    Some(Download { label: label.to_owned(), done, total })
}

#[cfg(test)]
mod tests {
    use super::{parse, Download};

    #[test]
    fn the_mod_tools_line_is_megabytes() {
        assert_eq!(
            parse("Getting the mod tools for the Dec 28 update: 12 of 198 MB"),
            Some(Download { label: "Getting the mod tools for the Dec 28 update".into(), done: 12, total: 198 })
        );
        assert_eq!(parse("Getting the mod tools for sdk: 0 of 1 MB").map(|d| d.done), Some(0));
    }

    #[test]
    fn the_rust_download_is_percent() {
        assert_eq!(
            parse("Downloading Rust 1.90.0 (once): 37%"),
            Some(Download { label: "Downloading Rust 1.90.0 (once)".into(), done: 37, total: 100 })
        );
    }

    #[test]
    fn other_lines_are_not_progress() {
        for line in [
            "   Compiling horizon v1.0.0",
            "Getting the mod tools: twelve of 198 MB",
            "Getting the mod tools for sdk: 0 of 0 MB",
            "error: something: 1 of 2 MB",
        ] {
            assert!(parse(line).is_none(), "{line}");
        }
    }
}
