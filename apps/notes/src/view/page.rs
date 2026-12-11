//! A note as a page: its Markdown as blocks the window draws one after another, each with the
//! line of the source it began on (for the tick, and for writing from where it was read).
//!
//! Pure: nothing here reads the model. Inline marks are dropped to their text (bold without its
//! asterisks, a link as its words), as they always were.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub const PARAGRAPH: i32 = 0;
pub const HEADING: i32 = 1;
pub const CODE: i32 = 2;
pub const QUOTE: i32 = 3;
pub const BULLET: i32 = 4;
pub const NUMBERED: i32 = 5;
pub const TASK: i32 = 6;
pub const RULE: i32 = 7;

/// One block of the page. `level` is a heading's 1 to 3 or a list item's depth 0 to 2.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Block {
    pub kind: i32,
    pub level: i32,
    pub text: String,
    pub done: bool,
    /// A numbered item's "1.".
    pub marker: String,
    /// The block's first line in the source, 0-based.
    pub line: i32,
}

/// A note this one names, or that names it: where a press goes, and what it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The note's file name.
    pub id: String,
    pub title: String,
}

/// Everything the window draws of a note read as a page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub blocks: Vec<Block>,
    /// The line under the title: notebook, tags, when it was edited.
    pub meta: String,
    /// Who wrote it, when a mind did; else empty.
    pub by_y: String,
    pub names: Vec<Link>,
    pub named_by: Vec<Link>,
}

/// The state of one list being read: its next number, if it is numbered.
struct List {
    next: Option<u64>,
}

/// The note's Markdown as blocks. A first heading that says the note's `title` is left out: the
/// page draws the title itself.
pub fn blocks(markdown: &str, title: &str) -> Vec<Block> {
    let starts = line_starts(markdown);
    let line_of = |offset: usize| starts.partition_point(|s| *s <= offset).saturating_sub(1) as i32;
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut out: Vec<Block> = vec![];
    let mut open: Option<Block> = None;
    let mut lists: Vec<List> = vec![];
    let mut quotes = 0;
    let mut first_heading = true;
    let flush = |out: &mut Vec<Block>, open: &mut Option<Block>, first_heading: &mut bool| {
        let Some(mut block) = open.take() else { return };
        if block.kind == CODE {
            block.text.truncate(block.text.trim_end_matches('\n').len());
        }
        if block.kind == HEADING && std::mem::take(first_heading) && same(&block.text, title) {
            return;
        }
        // An empty bullet has nothing to draw; an empty task still has its box.
        if block.text.trim().is_empty() && !matches!(block.kind, TASK | RULE) {
            return;
        }
        out.push(block);
    };
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut out, &mut open, &mut first_heading);
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    _ => 3,
                };
                open = Some(Block { kind: HEADING, level, line: line_of(range.start), ..Block::default() });
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut out, &mut open, &mut first_heading);
                open = Some(Block { kind: CODE, line: line_of(range.start), ..Block::default() });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut out, &mut open, &mut first_heading);
                quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut out, &mut open, &mut first_heading);
                quotes -= 1;
            }
            Event::Start(Tag::List(first)) => {
                flush(&mut out, &mut open, &mut first_heading);
                lists.push(List { next: first });
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut out, &mut open, &mut first_heading);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut out, &mut open, &mut first_heading);
                let depth = lists.len().saturating_sub(1).min(2) as i32;
                let (kind, marker) = match lists.last_mut().and_then(|l| l.next.as_mut()) {
                    Some(n) => {
                        let marker = format!("{n}.");
                        *n += 1;
                        (NUMBERED, marker)
                    }
                    None => (BULLET, String::new()),
                };
                open = Some(Block { kind, level: depth, marker, line: line_of(range.start), ..Block::default() });
            }
            Event::Start(Tag::Paragraph) => {
                // The first paragraph of a loose item is the item's own text.
                let in_item = open.as_ref().is_some_and(|b| b.text.is_empty() && matches!(b.kind, BULLET | NUMBERED | TASK));
                if !in_item {
                    flush(&mut out, &mut open, &mut first_heading);
                    let kind = if quotes > 0 { QUOTE } else { PARAGRAPH };
                    open = Some(Block { kind, line: line_of(range.start), ..Block::default() });
                }
            }
            Event::End(TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::Item) => {
                flush(&mut out, &mut open, &mut first_heading);
            }
            Event::TaskListMarker(done) => {
                if let Some(block) = open.as_mut().filter(|b| matches!(b.kind, BULLET | NUMBERED)) {
                    block.kind = TASK;
                    block.done = done;
                    block.marker.clear();
                }
            }
            Event::Text(t) | Event::Code(t) => {
                // Text with no block open (a tight item's own text comes in an item block).
                let block = open.get_or_insert_with(|| Block { line: line_of(range.start), ..Block::default() });
                block.text.push_str(&t);
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(block) = open.as_mut() {
                    block.text.push('\n');
                }
            }
            Event::Rule => {
                flush(&mut out, &mut open, &mut first_heading);
                out.push(Block { kind: RULE, line: line_of(range.start), ..Block::default() });
            }
            _ => {}
        }
    }
    flush(&mut out, &mut open, &mut first_heading);
    out
}

/// Whether a heading says the title: trimmed, without marks, ignoring case.
fn same(heading: &str, title: &str) -> bool {
    let plain = |s: &str| -> String {
        s.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '~')).collect::<String>().trim().to_lowercase()
    };
    !title.is_empty() && plain(heading) == plain(title)
}

/// What a tick on `line` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ticked {
    /// The text with that task's box flipped, and the state it now has.
    To { text: String, done: bool },
    /// The line holds no task now (the note changed since the page was drawn).
    NotATask,
}

/// `text` with the task on source `line` ticked, or unticked. Only a line that is a task in the
/// note as it is now: a line of code that looks like one is not.
pub fn ticked(text: &str, line: usize) -> Ticked {
    // Two tasks on one line (a line end the page and the box disagree on) is a line to refuse:
    // a press must never flip another box.
    let tasks = blocks(text, "").iter().filter(|b| b.kind == TASK && b.line as usize == line).count();
    if tasks != 1 {
        return Ticked::NotATask;
    }
    let start = offset_of_line(text, line);
    let end = text[start..].find(['\n', '\r']).map_or(text.len(), |i| start + i);
    let row = &text[start..end];
    // The box is the first `[ ]` or `[x]` on the line (after its quote marks and list marker).
    let Some(open) = row.find('[') else { return Ticked::NotATask };
    let mark = row[open..].chars().nth(1);
    let (done, flipped) = match (mark, row[open..].chars().nth(2)) {
        (Some(' '), Some(']')) => (true, "x"),
        (Some('x' | 'X'), Some(']')) => (false, " "),
        _ => return Ticked::NotATask,
    };
    let at = start + open + 1;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..at]);
    out.push_str(flipped);
    out.push_str(&text[at + 1..]);
    Ticked::To { text: out, done }
}

/// The byte offset in `text` where source `line` starts (the end, for a line past it).
pub fn offset_of_line(text: &str, line: usize) -> usize {
    line_starts(text).get(line).copied().unwrap_or(text.len())
}

/// Where each line of `text` starts: a line ends at `\n`, `\r\n` or a lone `\r`, as the parser
/// reads it.
fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut starts = vec![0];
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\n' || (*b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
            starts.push(i + 1);
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(b: &[Block]) -> Vec<(i32, i32, &str)> {
        b.iter().map(|b| (b.kind, b.level, b.text.as_str())).collect()
    }

    #[test]
    fn a_lone_cr_ends_a_line_and_a_tick_flips_only_its_own_box() {
        let text = "- [ ] a\r- [ ] b\r";
        let b = blocks(text, "x");
        assert_eq!(b.iter().map(|b| b.line).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(ticked(text, 1), Ticked::To { text: "- [ ] a\r- [x] b\r".into(), done: true });
        assert_eq!(offset_of_line("a\r\nb\rc\n", 2), 5);
    }

    #[test]
    fn an_empty_note_has_no_blocks() {
        assert!(blocks("", "Untitled").is_empty());
        assert!(blocks("\n\n  \n", "Untitled").is_empty());
    }

    #[test]
    fn headings_have_three_levels_and_lose_their_closing_hashes() {
        let b = blocks("## Two ##\n\n#### Four\n\ntext\n", "x");
        assert_eq!(kinds(&b), [(HEADING, 2, "Two"), (HEADING, 3, "Four"), (PARAGRAPH, 0, "text")]);
        assert_eq!(b.iter().map(|b| b.line).collect::<Vec<_>>(), [0, 2, 4]);
    }

    #[test]
    fn a_first_heading_that_says_the_title_is_not_drawn_but_keeps_the_lines() {
        let b = blocks("# Pump Review\n\nBody\n\n# Pump review\n", "pump review");
        assert_eq!(kinds(&b), [(PARAGRAPH, 0, "Body"), (HEADING, 1, "Pump review")]);
        assert_eq!(b[0].line, 2);
        let marked = blocks("# **Pump** review\n", "Pump review");
        assert!(marked.is_empty());
    }

    #[test]
    fn nested_lists_sit_at_their_depth_and_numbers_count() {
        let b = blocks("- a\n  - b\n    - c\n      - d\n- e\n\n1. one\n2. two\n   1. inner\n3. three\n", "");
        assert_eq!(
            kinds(&b),
            [
                (BULLET, 0, "a"),
                (BULLET, 1, "b"),
                (BULLET, 2, "c"),
                (BULLET, 2, "d"),
                (BULLET, 0, "e"),
                (NUMBERED, 0, "one"),
                (NUMBERED, 0, "two"),
                (NUMBERED, 1, "inner"),
                (NUMBERED, 0, "three"),
            ]
        );
        let markers: Vec<&str> = b.iter().filter(|b| b.kind == NUMBERED).map(|b| b.marker.as_str()).collect();
        assert_eq!(markers, ["1.", "2.", "1.", "3."]);
        assert_eq!(b[1].line, 1);
    }

    #[test]
    fn a_numbered_list_starts_where_it_says() {
        let b = blocks("3. c\n4. d\n", "");
        assert_eq!(b.iter().map(|b| b.marker.as_str()).collect::<Vec<_>>(), ["3.", "4."]);
    }

    #[test]
    fn tasks_carry_their_state_even_inside_a_numbered_list() {
        let b = blocks("- [ ] open\n- [x] done\n1. [X] numbered\n2. plain\n", "");
        assert_eq!(kinds(&b), [(TASK, 0, "open"), (TASK, 0, "done"), (TASK, 0, "numbered"), (NUMBERED, 0, "plain")]);
        assert_eq!(b.iter().map(|b| b.done).collect::<Vec<_>>(), [false, true, true, false]);
        assert_eq!(b[3].marker, "2.");
        assert_eq!(b.iter().map(|b| b.line).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }

    #[test]
    fn a_code_block_holding_a_task_is_code() {
        let b = blocks("```\n- [ ] not a task\n```\n", "");
        assert_eq!(kinds(&b), [(CODE, 0, "- [ ] not a task")]);
        assert_eq!(b[0].line, 0);
        assert_eq!(ticked("```\n- [ ] not a task\n```\n", 1), Ticked::NotATask);
    }

    #[test]
    fn quotes_rules_and_marks_are_plain() {
        let b = blocks("> a **bold** [link](http://x) quote\n\n---\n\nafter\n", "");
        assert_eq!(kinds(&b), [(QUOTE, 0, "a bold link quote"), (RULE, 0, ""), (PARAGRAPH, 0, "after")]);
        assert_eq!(b[1].line, 2);
    }

    #[test]
    fn crlf_line_ends_give_the_same_lines() {
        let b = blocks("# T\r\n\r\n- [ ] a\r\n- [x] b\r\n\r\ntext\r\n", "T");
        assert_eq!(kinds(&b), [(TASK, 0, "a"), (TASK, 0, "b"), (PARAGRAPH, 0, "text")]);
        assert_eq!(b.iter().map(|b| b.line).collect::<Vec<_>>(), [2, 3, 5]);
        match ticked("# T\r\n\r\n- [ ] a\r\n- [x] b\r\n", 2) {
            Ticked::To { text, done } => {
                assert!(done);
                assert_eq!(text, "# T\r\n\r\n- [x] a\r\n- [x] b\r\n");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_loose_item_and_its_second_paragraph() {
        let b = blocks("- one\n\n  more\n\n- two\n", "");
        assert_eq!(kinds(&b), [(BULLET, 0, "one"), (PARAGRAPH, 0, "more"), (BULLET, 0, "two")]);
    }

    #[test]
    fn ticking_flips_one_line_and_back() {
        let text = "- [ ] a\n- [ ] b\n";
        let Ticked::To { text: once, done } = ticked(text, 1) else { panic!() };
        assert!(done);
        assert_eq!(once, "- [ ] a\n- [x] b\n");
        let Ticked::To { text: twice, done } = ticked(&once, 1) else { panic!() };
        assert!(!done);
        assert_eq!(twice, text);
        assert_eq!(ticked(text, 5), Ticked::NotATask);
        assert_eq!(ticked("plain\n", 0), Ticked::NotATask);
        assert_eq!(ticked("> - [ ] quoted\n", 0), Ticked::To { text: "> - [x] quoted\n".into(), done: true });
    }

    #[test]
    fn a_line_offset_is_where_that_line_starts() {
        assert_eq!(offset_of_line("ab\ncd\nef", 0), 0);
        assert_eq!(offset_of_line("ab\ncd\nef", 2), 6);
        assert_eq!(offset_of_line("ab\ncd", 9), 5);
    }
}
