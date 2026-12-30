//! A small Markdown view — for release notes and patch notes.
//!
//! The launcher has no web view, so "show it as Markdown" means parsing
//! the document into blocks and inline spans (pure, tested) and painting
//! them with the Material type roles.
//!
//! Blocks: ATX headings (`#` … `######`), paragraphs, bullet lists
//! (`-`, `*`, `+`), numbered lists (`1.`), fenced code blocks (` ``` `),
//! block quotes (`>`), horizontal rules (`---`, `***`, `___`). A blank
//! line ends a paragraph; list items and quoted lines continue while
//! their marker repeats.
//!
//! Inline: `**bold**`, `*italic*` / `_italic_`, `` `code` ``,
//! `[text](url)` and `![alt](url)` — an image shows its alt text, no
//! image is fetched. Anything the parser does not recognise is shown as
//! written, never dropped.

use crate::scale::sx;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit_material::prelude::*;

use super::widgets::m3_type;

// ─── The document ──────────────────────────────────────────────────────────

/// One styled run of text inside a block.
#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String),
    Bold(String),
    Italic(String),
    /// Inline code — shown on its own surface (no monospace face is
    /// bundled, so the box is what marks it).
    Code(String),
    /// A link: its text is painted in the primary colour.
    Link {
        text: String,
        url: String,
    },
}

/// One block of the document.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// An ATX heading, level 1–6.
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    /// A bullet item (`-`, `*`, `+`).
    Bullet(Vec<Span>),
    /// A numbered item with its number.
    Numbered(u32, Vec<Span>),
    /// A block quote line.
    Quote(Vec<Span>),
    /// A fenced code block: its lines, verbatim.
    Code(Vec<String>),
    /// A horizontal rule.
    Rule,
}

/// Parse a Markdown document into blocks. Never fails: every input yields
/// the blocks it spells, and text it does not recognise stays as text.
pub fn parse_markdown(src: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut lines = src.lines().peekable();

    fn flush_paragraph(blocks: &mut Vec<Block>, paragraph: &mut Vec<String>) {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(parse_inline(&paragraph.join(" "))));
            paragraph.clear();
        }
    }

    fn is_rule(line: &str) -> bool {
        let t = line.trim();
        let mut chars = t.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (first == '-' || first == '*' || first == '_') && t.len() >= 3 && chars.all(|c| c == first)
    }

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();

        // A fenced code block runs to its closing fence.
        if trimmed.starts_with("```") {
            flush_paragraph(&mut blocks, &mut paragraph);
            let mut code = Vec::new();
            for inner in lines.by_ref() {
                if inner.trim_start().starts_with("```") {
                    break;
                }
                code.push(inner.to_string());
            }
            blocks.push(Block::Code(code));
            continue;
        }

        if trimmed.is_empty() {
            flush_paragraph(&mut blocks, &mut paragraph);
            continue;
        }

        if is_rule(trimmed) {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Rule);
            continue;
        }

        // ATX heading: 1–6 `#` then a space (or the end of the line).
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) {
            let rest = &trimmed[hashes..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                flush_paragraph(&mut blocks, &mut paragraph);
                blocks.push(Block::Heading(
                    hashes as u8,
                    parse_inline(rest.trim().trim_end_matches('#').trim()),
                ));
                continue;
            }
        }

        // Block quote.
        if let Some(rest) = trimmed.strip_prefix('>') {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Quote(parse_inline(rest.trim())));
            continue;
        }

        // Bullet item.
        let first = trimmed.chars().next().unwrap_or(' ');
        if (first == '-' || first == '*' || first == '+')
            && trimmed[1..].trim_start().len() < trimmed[1..].len()
        {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Bullet(parse_inline(trimmed[1..].trim_start())));
            continue;
        }

        // Numbered item: digits, a dot or a bracket, a space.
        let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            let after = &trimmed[digits..];
            let number: u32 = trimmed[..digits].parse().unwrap_or(0);
            if (after.starts_with('.') || after.starts_with(')')) && after[1..].starts_with(' ') {
                flush_paragraph(&mut blocks, &mut paragraph);
                blocks.push(Block::Numbered(
                    number,
                    parse_inline(after[1..].trim_start()),
                ));
                continue;
            }
        }

        // Anything else continues the paragraph.
        paragraph.push(trimmed.to_string());
    }
    flush_paragraph(&mut blocks, &mut paragraph);
    blocks
}

/// Parse one line's inline markup into spans. Runs left to right; a
/// marker with no closing partner is plain text.
pub fn parse_inline(text: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut plain = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    macro_rules! flush_plain {
        () => {
            if !plain.is_empty() {
                spans.push(Span::Text(std::mem::take(&mut plain)));
            }
        };
    }

    while i < bytes.len() {
        let rest = &text[i..];
        // `code` — the content is verbatim (no nested markup).
        if bytes[i] == b'`' {
            if let Some(close) = rest[1..].find('`') {
                flush_plain!();
                spans.push(Span::Code(rest[1..1 + close].to_string()));
                i += 1 + close + 1;
                continue;
            }
        }
        // ![alt](url) — an image shows its alt text.
        if rest.starts_with("![") {
            if let Some((label, url, len)) = bracket_link(&rest[1..]) {
                flush_plain!();
                spans.push(Span::Text(format!("[{label}]")));
                i += 1 + len;
                let _ = url;
                continue;
            }
        }
        // [text](url)
        if bytes[i] == b'[' {
            if let Some((label, url, len)) = bracket_link(rest) {
                flush_plain!();
                spans.push(Span::Link { text: label, url });
                i += len;
                continue;
            }
        }
        // **bold**
        if rest.starts_with("**") {
            if let Some(close) = rest[2..].find("**").filter(|c| *c > 0) {
                flush_plain!();
                spans.push(Span::Bold(rest[2..2 + close].to_string()));
                i += 2 + close + 2;
                continue;
            }
        }
        // *italic* or _italic_ (a marker inside a word is left alone).
        let marker = bytes[i];
        if marker == b'*' || marker == b'_' {
            let inside_word = i > 0 && !bytes[i - 1].is_ascii_whitespace();
            let opener_ok = rest[1..].starts_with(|c: char| !c.is_whitespace());
            if !inside_word && opener_ok {
                let closer = [marker as char].iter().collect::<String>();
                if let Some(close) = rest[1..].find(closer.as_str()).filter(|c| *c > 0) {
                    // The char before the closer must not be a space.
                    let inner = &rest[1..1 + close];
                    if !inner.ends_with(char::is_whitespace) {
                        flush_plain!();
                        spans.push(Span::Italic(inner.to_string()));
                        i += 1 + close + 1;
                        continue;
                    }
                }
            }
        }
        // Plain text up to the next interesting byte.
        let ch = text[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush_plain!();
    spans
}

/// `[label](url)` at the start of `s`: `(label, url, total length)`.
fn bracket_link(s: &str) -> Option<(String, String, usize)> {
    let close_bracket = s.find(']')?;
    let label = s[1..close_bracket].to_string();
    let after = &s[close_bracket + 1..];
    let after = after.strip_prefix('(')?;
    let close_paren = after.find(')')?;
    let url = after[..close_paren].to_string();
    Some((label, url, 1 + close_bracket + 1 + close_paren + 1))
}

// ─── The view ──────────────────────────────────────────────────────────────

/// Paint a Markdown document as a column of Material-typed blocks.
pub fn render_markdown(md: &str) -> AnyElement {
    let mut column = div().flex().flex_col().gap(sx(10.0)).w_full();
    for block in parse_markdown(md) {
        column = column.child(render_block(block));
    }
    column.into_any_element()
}

fn render_block(block: Block) -> AnyElement {
    match block {
        Block::Heading(level, spans) => {
            let role = match level {
                1 => TypeRole::HeadlineMedium,
                2 => TypeRole::HeadlineSmall,
                3 => TypeRole::TitleMedium,
                _ => TypeRole::TitleSmall,
            };
            m3_type(div(), role)
                .text_color(color(ColorRole::ON_SURFACE))
                .mt(sx(4.0))
                .child(render_spans(spans, role, ColorRole::ON_SURFACE))
                .into_any_element()
        }
        Block::Paragraph(spans) => body(spans, ColorRole::ON_SURFACE),
        Block::Bullet(spans) => div()
            .flex()
            .flex_row()
            .items_start()
            .gap(sx(8.0))
            .pl(sx(6.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::PRIMARY))
                    .child("•"),
            )
            .child(div().flex_1().min_w_0().child(render_spans(
                spans,
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE,
            )))
            .into_any_element(),
        Block::Numbered(n, spans) => div()
            .flex()
            .flex_row()
            .items_start()
            .gap(sx(8.0))
            .pl(sx(6.0))
            .child(
                m3_type(div(), TypeRole::BodyMedium)
                    .text_color(color(ColorRole::PRIMARY))
                    .child(format!("{n}.")),
            )
            .child(div().flex_1().min_w_0().child(render_spans(
                spans,
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE,
            )))
            .into_any_element(),
        Block::Quote(spans) => div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(sx(10.0))
            .child(
                div()
                    .w(sx(3.0))
                    .rounded_full()
                    .bg(color(ColorRole::PRIMARY).opacity(0.6)),
            )
            .child(div().flex_1().min_w_0().child(render_spans(
                spans,
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
            )))
            .into_any_element(),
        Block::Code(lines) => div()
            .w_full()
            .rounded(sx(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .px(sx(12.0))
            .py(sx(10.0))
            .flex()
            .flex_col()
            .gap(sx(2.0))
            .children(lines.into_iter().map(|line| {
                m3_type(div(), TypeRole::LabelMedium)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .when(line.is_empty(), |el| el.h(sx(16.0)))
                    .child(line)
            }))
            .into_any_element(),
        Block::Rule => div()
            .w_full()
            .h(sx(1.0))
            .bg(color(ColorRole::ON_SURFACE_VARIANT).opacity(0.25))
            .into_any_element(),
    }
}

fn body(spans: Vec<Span>, tone: ColorRole) -> AnyElement {
    div()
        .w_full()
        .child(render_spans(spans, TypeRole::BodyMedium, tone))
        .into_any_element()
}

/// A paragraph line as a wrapping row of spans — each span wraps as a
/// unit, like a word.
fn render_spans(spans: Vec<Span>, role: TypeRole, tone: ColorRole) -> Div {
    let mut row = div().flex().flex_wrap().items_center().gap(sx(2.0));
    for span in spans {
        row = row.child(match span {
            Span::Text(text) => m3_type(div(), role).text_color(color(tone)).child(text),
            Span::Bold(text) => m3_type(div(), role)
                .text_color(color(tone))
                .font_weight(FontWeight::BOLD)
                .child(text),
            Span::Italic(text) => m3_type(div(), role)
                .text_color(color(tone))
                .italic()
                .child(text),
            Span::Code(text) => div()
                .px(sx(5.0))
                .py(sx(1.0))
                .rounded(sx(4.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .child(
                    m3_type(div(), TypeRole::LabelMedium)
                        .text_color(color(ColorRole::ON_SURFACE))
                        .child(text),
                ),
            Span::Link { text, url } => {
                let _ = url;
                m3_type(div(), role)
                    .text_color(color(ColorRole::PRIMARY))
                    .child(text)
            }
        });
    }
    row
}

#[cfg(test)]
mod tests {
    // No `use super::*` — see xml/render.rs for why (the kit's test macro
    // would shadow the built-in #[test] when imported wholesale).
    use super::{parse_inline, parse_markdown, Block, Span};

    fn text(s: &str) -> Vec<Span> {
        vec![Span::Text(s.to_string())]
    }

    #[test]
    fn headings_levels_and_trailing_hashes() {
        let blocks = parse_markdown("# One\n## Two ##\n####### seven");
        assert_eq!(blocks[0], Block::Heading(1, text("One")));
        assert_eq!(blocks[1], Block::Heading(2, text("Two")));
        // Seven hashes is not a heading: it stays a paragraph.
        assert_eq!(blocks[2], Block::Paragraph(text("####### seven")));
    }

    #[test]
    fn paragraphs_join_their_lines() {
        let blocks = parse_markdown("first line\nsecond line\n\nnew paragraph");
        assert_eq!(
            blocks,
            vec![
                Block::Paragraph(text("first line second line")),
                Block::Paragraph(text("new paragraph")),
            ]
        );
    }

    #[test]
    fn lists_bullets_and_numbers() {
        let blocks = parse_markdown("- one\n* two\n+ three\n\n1. first\n2) second\n10. tenth");
        assert_eq!(blocks[0], Block::Bullet(text("one")));
        assert_eq!(blocks[1], Block::Bullet(text("two")));
        assert_eq!(blocks[2], Block::Bullet(text("three")));
        assert_eq!(blocks[3], Block::Numbered(1, text("first")));
        assert_eq!(blocks[4], Block::Numbered(2, text("second")));
        assert_eq!(blocks[5], Block::Numbered(10, text("tenth")));
    }

    #[test]
    fn a_dash_inside_a_sentence_is_not_a_bullet() {
        // "- item" is a bullet; "a - b" and "-3" are text.
        let blocks = parse_markdown("a - b\n-3 degrees\n-item");
        assert_eq!(blocks[0], Block::Paragraph(text("a - b -3 degrees -item")));
    }

    #[test]
    fn fenced_code_keeps_its_lines_verbatim() {
        let blocks = parse_markdown("before\n```rust\nlet x = **1**;\n\n```\nafter");
        assert_eq!(blocks[0], Block::Paragraph(text("before")));
        assert_eq!(
            blocks[1],
            Block::Code(vec!["let x = **1**;".to_string(), String::new()])
        );
        assert_eq!(blocks[2], Block::Paragraph(text("after")));
    }

    #[test]
    fn quotes_and_rules() {
        let blocks = parse_markdown("> quoted\n---\n***\n___\nnot a rule - x");
        assert_eq!(blocks[0], Block::Quote(text("quoted")));
        assert_eq!(blocks[1], Block::Rule);
        assert_eq!(blocks[2], Block::Rule);
        assert_eq!(blocks[3], Block::Rule);
        assert_eq!(blocks[4], Block::Paragraph(text("not a rule - x")));
    }

    #[test]
    fn inline_markup() {
        assert_eq!(
            parse_inline("a **b** *c* _d_ `e` [f](https://x) ![g](https://i.png) h"),
            vec![
                Span::Text("a ".into()),
                Span::Bold("b".into()),
                Span::Text(" ".into()),
                Span::Italic("c".into()),
                Span::Text(" ".into()),
                Span::Italic("d".into()),
                Span::Text(" ".into()),
                Span::Code("e".into()),
                Span::Text(" ".into()),
                Span::Link {
                    text: "f".into(),
                    url: "https://x".into()
                },
                Span::Text(" ".into()),
                Span::Text("[g]".into()),
                Span::Text(" h".into()),
            ]
        );
    }

    #[test]
    fn unmatched_markers_stay_text() {
        assert_eq!(parse_inline("2 * 3 = 6"), text("2 * 3 = 6"));
        assert_eq!(parse_inline("**open"), text("**open"));
        assert_eq!(parse_inline("[no link"), text("[no link"));
        assert_eq!(parse_inline("snake_case_name"), text("snake_case_name"));
        assert_eq!(parse_inline("* spaced *"), text("* spaced *"));
    }

    #[test]
    fn code_spans_take_their_content_verbatim() {
        assert_eq!(
            parse_inline("see `**not bold**` here"),
            vec![
                Span::Text("see ".into()),
                Span::Code("**not bold**".into()),
                Span::Text(" here".into())
            ]
        );
    }

    #[test]
    fn empty_input_yields_no_blocks() {
        assert!(parse_markdown("").is_empty());
        assert!(parse_markdown("\n\n  \n").is_empty());
    }
}
