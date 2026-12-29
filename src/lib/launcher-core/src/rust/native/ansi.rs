//! A terminal's output as plain lines.
//!
//! The builder runs on a terminal (see `pty`), so its output carries what a
//! terminal carries: colour and cursor sequences, and lines redrawn with a
//! carriage return instead of a new line (cargo's download bar, the
//! helper's percent lines). This turns the byte stream into lines with the
//! escape sequences removed, and says of each line whether it was written
//! over the one before it.
//!
//! The stream is fed in chunks of any size; a sequence split across two
//! chunks is handled.

/// One line of the builder's output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CleanLine {
    pub text: String,
    /// The line was written over the one before it (a lone carriage
    /// return): the same message, further along.
    pub replaces_last: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Text,
    /// After ESC.
    Escape,
    /// A control sequence: ESC `[` … until its final byte.
    Csi,
    /// An operating-system command: ESC `]` … until BEL or ESC `\`.
    Osc,
    /// Inside `Osc`, after an ESC that may end it.
    OscEscape,
}

#[derive(Default)]
pub(super) struct LineCleaner {
    line: Vec<u8>,
    state: State,
    /// A carriage return just came: the next byte says whether it was a
    /// `\r\n` line break or the start of a redrawn line.
    after_cr: bool,
    /// The current line is written over the one before it.
    replaces: bool,
}

impl LineCleaner {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Feed `bytes`; every whole line in them goes to `out`.
    pub(super) fn push(&mut self, bytes: &[u8], out: &mut dyn FnMut(CleanLine)) {
        for &byte in bytes {
            match self.state {
                State::Text => match byte {
                    0x1b => self.state = State::Escape,
                    b'\r' => {
                        self.end_line(out);
                        self.after_cr = true;
                    }
                    b'\n' => {
                        // `\r\n` is one break: the line before it ended
                        // at the `\r`.
                        if !self.after_cr {
                            self.end_line(out);
                        }
                        self.after_cr = false;
                    }
                    _ => {
                        if self.after_cr {
                            // A lone `\r`: the builder writes over its
                            // last line.
                            self.after_cr = false;
                            self.replaces = true;
                        }
                        self.line.push(byte);
                    }
                },
                State::Escape => match byte {
                    b'[' => self.state = State::Csi,
                    b']' => self.state = State::Osc,
                    0x1b => {}
                    // nF sequences (ESC ( B …) end on their final byte.
                    0x20..=0x2f => {}
                    _ => self.state = State::Text,
                },
                State::Csi => {
                    if (0x40..=0x7e).contains(&byte) {
                        self.state = State::Text;
                    }
                }
                State::Osc => match byte {
                    0x07 => self.state = State::Text,
                    0x1b => self.state = State::OscEscape,
                    _ => {}
                },
                State::OscEscape => {
                    self.state = if byte == b'\\' { State::Text } else { State::Osc };
                }
            }
        }
    }

    /// The stream ended: whatever was not followed by a line break is a
    /// line too.
    pub(super) fn finish(&mut self, out: &mut dyn FnMut(CleanLine)) {
        if !self.line.is_empty() || self.after_cr {
            self.end_line(out);
        }
    }

    /// The current line is whole.
    fn end_line(&mut self, out: &mut dyn FnMut(CleanLine)) {
        let text = String::from_utf8_lossy(&self.line).trim_end().to_owned();
        self.line.clear();
        if text.is_empty() {
            self.replaces = false;
            return;
        }
        out(CleanLine { text, replaces_last: self.replaces });
        self.replaces = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{CleanLine, LineCleaner};

    fn clean(chunks: &[&str]) -> Vec<CleanLine> {
        let mut cleaner = LineCleaner::new();
        let mut lines = Vec::new();
        for chunk in chunks {
            cleaner.push(chunk.as_bytes(), &mut |line| lines.push(line));
        }
        cleaner.finish(&mut |line| lines.push(line));
        lines
    }

    fn texts(chunks: &[&str]) -> Vec<String> {
        clean(chunks).into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn plain_lines_keep_their_text() {
        assert_eq!(texts(&["one\n", "two\r\nthree\n"]), ["one", "two", "three"]);
        assert_eq!(texts(&["no break at the end"]), ["no break at the end"]);
        assert!(texts(&["\n\n", "\r\n"]).is_empty(), "blank lines are nothing");
    }

    #[test]
    fn escape_sequences_are_removed_even_across_chunks() {
        let coloured = "\x1b[32mok\x1b[0m: built \x1b[1;34mhorizon\x1b[m\n";
        assert_eq!(texts(&[coloured]), ["ok: built horizon"]);
        // The sequence's final byte lands in the next chunk.
        assert_eq!(texts(&["a \x1b[3", "2mb\n"]), ["a b"]);
        // A two-byte sequence and an nF one.
        assert_eq!(texts(&["\x1b(Bx\x1bcy\n"]), ["xy"]);
    }

    #[test]
    fn operating_system_commands_are_removed() {
        assert_eq!(texts(&["\x1b]0;title\x07line\n"]), ["line"]);
        assert_eq!(texts(&["\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\n"]), ["link"]);
    }

    #[test]
    fn a_lone_carriage_return_redraws_the_last_line() {
        let lines = clean(&["Downloading: 0%\rDownloading: 50%\r\nDownloading: 100%\r\n"]);
        assert_eq!(
            lines,
            [
                CleanLine { text: "Downloading: 0%".into(), replaces_last: false },
                CleanLine { text: "Downloading: 50%".into(), replaces_last: true },
                CleanLine { text: "Downloading: 100%".into(), replaces_last: false },
            ]
        );
    }

    #[test]
    fn a_redraw_across_chunks_is_still_a_redraw() {
        let lines = clean(&["12 of 198 MB\r", "13 of 198 MB\r\n"]);
        assert_eq!(lines.len(), 2);
        assert!(!lines[0].replaces_last);
        assert!(lines[1].replaces_last);
        assert_eq!(lines[1].text, "13 of 198 MB");
    }

    #[test]
    fn a_cursor_sequence_before_redrawn_text_is_dropped() {
        // A terminal may move the cursor instead of a carriage return.
        assert_eq!(texts(&["a\r\x1b[1Gb\n"]), ["a", "b"]);
    }
}
