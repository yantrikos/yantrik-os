//! Simple block-level markdown parser for chat messages.
//!
//! Converts LLM markdown output into a flat list of styled blocks
//! that Slint can render with per-block formatting.
//!
//! Handles: code fences (with their language), headings (six levels), bullet and numbered lists
//! (nested, with wrapped continuation lines), GFM tables, block quotes, rules, the tool trail (`⚙️ …`, see
//! `trail`). Each block carries its text twice: plain, with the inline markers stripped (what a
//! view that draws one `Text` per block shows — the Lens's bubble), and as the markdown it was
//! written in, which [`styled`] turns into Slint's `StyledText` for a view that draws bold,
//! italic, inline code and links (the Agents pane).

use super::lines::{self as line_of, ListItem};

/// A parsed content block with its type and text.
pub struct ParsedBlock<C = ()> {
    /// "text", "code", "heading", "bullet", "quote", "rule", "table" or "tool".
    pub block_type: &'static str,
    /// The block as plain text, inline markers stripped.
    pub text: String,
    /// The same block with its inline markdown kept — `**bold**`, `*italic*`, `` `code` ``, links.
    /// A code block's and a tool block's is its text: nothing in either is markup.
    pub markdown: String,
    /// A `tool` block's call, whatever the host makes of one. `None` for every other kind of block.
    pub call: Option<C>,
    /// A heading's level, 1 to 6. 0 for every other block.
    pub level: u8,
    /// A code block's language, as its fence named it. Empty when it named none.
    pub lang: String,
    /// A `bullet` block's items, one by one, so a view can hang each under its marker.
    pub items: Vec<ListItem>,
    /// A `table` block's rows of inline markdown, the header row first, every row as wide as the widest.
    pub rows: Vec<Vec<String>>,
}

impl<C> Default for ParsedBlock<C> {
    fn default() -> Self {
        Self {
            block_type: "",
            text: String::new(),
            markdown: String::new(),
            call: None,
            level: 0,
            lang: String::new(),
            items: Vec::new(),
            rows: Vec::new(),
        }
    }
}

impl<C> ParsedBlock<C> {
    pub fn of(block_type: &'static str, text: String, markdown: String) -> Self {
        ParsedBlock {
            block_type,
            text,
            markdown,
            ..Default::default()
        }
    }
}

/// The block being gathered, line by line: its plain text and its markdown side by side.
#[derive(Default)]
struct Gathering {
    text: String,
    markdown: String,
    items: Vec<ListItem>,
    lang: String,
}

impl Gathering {
    fn push(&mut self, separator: char, text: &str, markdown: &str) {
        if !self.text.is_empty() {
            self.text.push(separator);
        }
        self.text.push_str(text);
        if !self.markdown.is_empty() {
            self.markdown.push(separator);
        }
        self.markdown.push_str(markdown);
    }

    /// A list item's wrapped line, indented under its marker: more of the same item.
    fn continue_last(&mut self, text: &str, markdown: &str) {
        self.text.push(' ');
        self.text.push_str(text);
        self.markdown.push(' ');
        self.markdown.push_str(markdown);
        if let Some(item) = self.items.last_mut() {
            item.markdown.push(' ');
            item.markdown.push_str(markdown);
        }
    }
}

/// Parse markdown content into renderable blocks.
pub fn parse_blocks(content: &str) -> Vec<ParsedBlock> {
    parse_blocks_with(content, |_, _| None)
}

/// [`parse_blocks`] for a host whose replies carry tool calls (`⚙️ …`): `tool` reads one.
pub fn parse_blocks_with<C>(
    content: &str,
    tool: impl Fn(&str, Option<&str>) -> Option<(C, bool, String)>,
) -> Vec<ParsedBlock<C>> {
    let mut blocks = Vec::new();
    let mut current_type = "text";
    let mut current = Gathering::default();
    let mut in_code_block = false;

    let mut lines = content.lines().peekable();
    while let Some(line) = lines.next() {
        // Code fence toggle
        if line.trim_start().starts_with("```") {
            if in_code_block {
                // End code block
                flush(&mut blocks, &mut current, "code");
                in_code_block = false;
            } else {
                // Flush current text, start code block
                flush(&mut blocks, &mut current, current_type);
                current_type = "text";
                in_code_block = true;
                current.lang = line.trim_start()[3..]
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
            }
            continue;
        }

        if in_code_block {
            current.push('\n', line, line);
            continue;
        }

        // A tool call, as the trail writes it: its own block, never folded into the paragraph
        // around it. The panel used to show `⚙️ mcp_yantrik_os_os_act...` as a line of prose and
        // the arguments, when a harness sent them, as raw JSON (#125).
        if let Some((call, took_next, summary)) = tool(line, lines.peek().copied()) {
            if took_next {
                lines.next();
            }
            flush(&mut blocks, &mut current, current_type);
            current_type = "text";
            blocks.push(ParsedBlock {
                call: Some(call),
                ..ParsedBlock::of("tool", summary.clone(), summary)
            });
            continue;
        }

        let trimmed = line.trim();

        // Empty line → paragraph break
        if trimmed.is_empty() {
            flush(&mut blocks, &mut current, current_type);
            current_type = "text";
            continue;
        }

        // A rule: a line of its own, a thin line when drawn.
        if line_of::is_rule(trimmed) {
            flush(&mut blocks, &mut current, current_type);
            current_type = "text";
            blocks.push(ParsedBlock::of(
                "rule",
                "\u{2500}\u{2500}\u{2500}".into(),
                String::new(),
            ));
            continue;
        }

        // Heading (# to ######)
        if let Some((level, heading_text)) = line_of::heading(trimmed) {
            flush(&mut blocks, &mut current, current_type);
            current_type = "text";
            blocks.push(ParsedBlock {
                level,
                ..ParsedBlock::of("heading", strip_inline(&heading_text), heading_text)
            });
            continue;
        }

        // A GFM table: a header row, a `|---|` row under it, then the body rows.
        if line_of::opens_table(trimmed, lines.peek().copied()) {
            flush(&mut blocks, &mut current, current_type);
            current_type = "text";
            lines.next();
            blocks.push(table(trimmed, &mut lines));
            continue;
        }

        // Block quote: the lines after `>` run together as one paragraph.
        if let Some(inner) = line_of::quote(line) {
            if current_type != "quote" {
                flush(&mut blocks, &mut current, current_type);
            }
            current_type = "quote";
            if !inner.is_empty() {
                current.push(' ', &strip_inline(inner), inner);
            }
            continue;
        }

        // List item (- a, * a, • a, 1. a): one entry in the block's items, nested by indent.
        if let Some(item) = line_of::list_item(line) {
            if current_type != "bullet" {
                flush(&mut blocks, &mut current, current_type);
            }
            current_type = "bullet";
            let marker = item
                .number
                .map_or("\u{2022}".to_string(), |n| format!("{n}."));
            current.push(
                '\n',
                &format!("{marker} {}", strip_inline(&item.markdown)),
                &format!("{marker} {}", item.markdown),
            );
            current.items.push(item);
            continue;
        }

        // A wrapped line of the item above, indented under its text.
        if current_type == "bullet" && line_of::indent_of(line) >= 2 {
            current.continue_last(&strip_inline(trimmed), trimmed);
            continue;
        }

        // Normal text paragraph
        if current_type != "text" {
            flush(&mut blocks, &mut current, current_type);
        }
        current_type = "text";
        current.push(' ', &strip_inline(trimmed), trimmed);
    }

    // Flush remaining content
    flush(
        &mut blocks,
        &mut current,
        if in_code_block { "code" } else { current_type },
    );

    // If no blocks were parsed, return content as single text block
    if blocks.is_empty() && !content.trim().is_empty() {
        blocks.push(ParsedBlock::of(
            "text",
            strip_inline(content.trim()),
            content.trim().to_string(),
        ));
    }

    blocks
}

/// A table whose header line and separator are read: its body rows follow while they have a `|`.
fn table<'a, C>(
    header: &str,
    lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> ParsedBlock<C> {
    let mut rows = vec![line_of::cells(header)];
    while let Some(next) = lines.next_if(|l| !l.trim().is_empty() && l.contains('|')) {
        rows.push(line_of::cells(next));
    }
    // As wide as the widest row: a longer row widens the table (the header gets empty cells)
    // rather than losing a cell.
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    let join = |cell: fn(&str) -> String| {
        rows.iter()
            .map(|r| r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    ParsedBlock {
        rows: rows.clone(),
        ..ParsedBlock::of("table", join(strip_inline), join(str::to_string))
    }
}

fn flush<C>(blocks: &mut Vec<ParsedBlock<C>>, current: &mut Gathering, block_type: &'static str) {
    let Gathering {
        text,
        markdown,
        items,
        lang,
    } = std::mem::take(current);
    if text.is_empty() {
        return;
    }
    // A code block is its lines exactly; nothing else has trailing space worth keeping.
    let keep = |s: String| {
        if block_type == "code" {
            s
        } else {
            s.trim_end().to_string()
        }
    };
    blocks.push(ParsedBlock {
        items,
        lang,
        ..ParsedBlock::of(block_type, keep(text), keep(markdown))
    });
}

/// A block's inline markdown as Slint's `StyledText`: bold, italic, inline code, strikethrough and
/// links drawn inside one wrapped text element, which a plain `Text` cannot do.
///
/// A paragraph's and a list's markdown is read; any other block is its plain text, since a
/// heading is drawn in a heading's own weight and nothing in a code block is markup. What
/// `StyledText` does not take — a raw HTML tag, a block quote, a rule — falls back to the block's
/// plain text with the markers stripped, the Lens's reading, so no block is lost to a parse error.
///
/// An unclosed marker, which is what a paragraph looks like mid-stream (`it is **very`), stays
/// the characters it is — CommonMark leaves an unmatched `**` as text — and the chunk that closes
/// it turns the run bold. Nothing is held back, and the block is as tall as its text.
pub fn styled<C>(block: &ParsedBlock<C>) -> slint::StyledText {
    match block.block_type {
        "text" | "bullet" | "quote" => {
            slint::StyledText::from_markdown(&super::links::show_link_targets(&block.markdown))
                .unwrap_or_else(|_| slint::StyledText::from_plain_text(&block.text))
        }
        _ => slint::StyledText::from_plain_text(&block.text),
    }
}

/// Strip inline markdown markers: **bold**, *italic*, `code`.
pub fn strip_inline(text: &str) -> String {
    let mut result = text.to_string();

    // Bold: **text**
    while let Some(start) = result.find("**") {
        if let Some(end) = result[start + 2..].find("**") {
            let inner = result[start + 2..start + 2 + end].to_string();
            result = format!(
                "{}{}{}",
                &result[..start],
                inner,
                &result[start + 2 + end + 2..]
            );
        } else {
            break;
        }
    }

    // Italic: *text* (single asterisks remaining after bold removal)
    while let Some(start) = result.find('*') {
        if let Some(end) = result[start + 1..].find('*') {
            if end > 0 {
                let inner = result[start + 1..start + 1 + end].to_string();
                result = format!(
                    "{}{}{}",
                    &result[..start],
                    inner,
                    &result[start + 1 + end + 1..]
                );
            } else {
                break;
            }
        } else {
            break;
        }
    }

    // Inline code: `text`
    while let Some(start) = result.find('`') {
        if let Some(end) = result[start + 1..].find('`') {
            let inner = result[start + 1..start + 1 + end].to_string();
            result = format!(
                "{}{}{}",
                &result[..start],
                inner,
                &result[start + 1 + end + 1..]
            );
        } else {
            break;
        }
    }

    result
}

#[cfg(test)]
mod deed_tests {
    use super::parse_blocks;

    /// A reply's words can never make a `deed` block (#1670): only the OS's own record makes one, in
    /// `wire/lens_deeds.rs`. Whatever a Mind writes, the parser answers with the block types it knows.
    #[test]
    fn no_input_makes_a_deed_block() {
        let known = ["text", "item", "heading", "code", "quote", "rule", "table", "tool"];
        let inputs = [
            "deed",
            "block_type: deed",
            "```deed\nid: abc\nstate: done\n```",
            "```\n{\"block_type\":\"deed\",\"deed\":{\"id\":\"x\"}}\n```",
            "> deed\n> Take back",
            "# deed\n\n| deed | Take back |\n|---|---|\n| a | b |",
            "- deed\n- [Open](yantrik://open-deed/abc)\n1. deed",
            "<deed id=\"x\"/>\n<YReceiptRow can-open=true/>",
            "Take back · Open · taken back at 09:24\n---\ndeed",
            "",
        ];
        for input in inputs {
            for block in parse_blocks(input) {
                assert_ne!(block.block_type, "deed", "`{input}` made a deed block");
                assert!(known.contains(&block.block_type) || block.block_type.is_empty() || !block.block_type.contains("deed"), "unknown block type {} from `{input}`", block.block_type);
            }
        }
    }

    /// The parser's own source names no `deed` block: its types are a fixed set it writes itself.
    #[test]
    fn the_parser_never_names_a_deed_block() {
        for (name, src) in [("parse.rs", include_str!("parse.rs")), ("lines.rs", include_str!("lines.rs"))] {
            let code = src.split("#[cfg(test)]").next().unwrap();
            assert!(!code.contains("\"deed\""), "{name} names a deed block");
        }
    }
}
