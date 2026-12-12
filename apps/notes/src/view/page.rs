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
    /// Byte ranges of `text` that were inline code (a wikilink inside one is text).
    pub code: Vec<std::ops::Range<usize>>,
    /// The block's words as text and links, when at least one `[[wikilink]]` names a note; else
    /// empty, and `text` is drawn as it is.
    pub runs: Vec<Run>,
}

/// A piece of a block's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    Text(String),
    /// Words drawn as a link that opens the note `id` (its file name).
    Link { text: String, id: String },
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
            Event::Code(t) => {
                let block = open.get_or_insert_with(|| Block { line: line_of(range.start), ..Block::default() });
                let from = block.text.len();
                block.text.push_str(&t);
                block.code.push(from..block.text.len());
            }
            Event::Text(t) => {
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

/// How many wikilinks one page draws as links; the rest stay as written.
pub const LINKS: usize = 256;

/// Gives the paragraphs, list items and tasks that hold a `[[wikilink]]` naming a note their
/// `runs`. `resolve` says which note a name is (its file name) or that it names none; a name that
/// names none stays as written, brackets and all. Nothing is run: the text is text. The work is
/// bounded: at most [`LINKS`] links on the page, and only the first `READ_CHARS` characters of a
/// block are read for them.
pub fn linked(mut blocks: Vec<Block>, resolve: &dyn Fn(&str) -> Option<String>) -> Vec<Block> {
    let mut budget = LINKS;
    for b in &mut blocks {
        if budget == 0 {
            break;
        }
        if matches!(b.kind, PARAGRAPH | BULLET | NUMBERED | TASK) {
            let runs = runs_of(&b.text, &b.code, resolve, &mut budget);
            if runs.iter().any(|r| matches!(r, Run::Link { .. })) {
                b.runs = runs;
            }
        }
    }
    blocks
}

/// The runs of `text`: `[[Title]]` and `[[Title|words]]` that name a note become links (drawn as
/// the title, or the words, each taking one from `budget`); everything else, an unknown name and
/// an unclosed `[[` included, is text as written. A `[[` touching a `code` range is text.
///
/// Linear in the text: the next `]]` is looked for once and kept until it is passed, and a name
/// longer than the longest title is refused by its length in bytes before any character is
/// counted.
pub fn runs_of(text: &str, code: &[std::ops::Range<usize>], resolve: &dyn Fn(&str) -> Option<String>, budget: &mut usize) -> Vec<Run> {
    let reach = text.char_indices().nth(crate::names::READ_CHARS).map_or(text.len(), |(i, _)| i);
    let head = &text[..reach];
    let mut runs: Vec<Run> = vec![];
    let mut plain = String::new();
    let mut at = 0;
    let mut close_at: Option<usize> = None;
    while *budget > 0 {
        let Some(found) = head[at..].find("[[") else { break };
        let open = at + found;
        // The next `]]` after this open: the one kept, if it is still ahead; else look again.
        let close = match close_at.filter(|c| *c >= open + 2) {
            Some(c) => c,
            None => match head[open + 2..].find("]]") {
                Some(c) => {
                    close_at = Some(open + 2 + c);
                    open + 2 + c
                }
                // No `]]` is left in the block: nothing more can be a link.
                None => break,
            },
        };
        let inner = &head[open + 2..close];
        // A title is at most TITLE_CHARS characters, so at most 4 bytes each.
        let id = (inner.len() <= 4 * crate::names::TITLE_CHARS)
            .then(|| {
                let (name, words) = match inner.split_once('|') {
                    Some((n, w)) => (n.trim(), w.trim()),
                    None => (inner.trim(), inner.trim()),
                };
                let fits = !name.is_empty()
                    && !words.is_empty()
                    && name.chars().take(crate::names::TITLE_CHARS + 1).count() <= crate::names::TITLE_CHARS
                    && !inner.contains(['\n', '\r'])
                    && !code.iter().any(|r| r.start < close + 2 && open < r.end);
                fits.then(|| resolve(name)).flatten().map(|id| (id, words.to_string()))
            })
            .flatten();
        match id {
            Some((id, words)) => {
                plain.push_str(&text[at..open]);
                if !plain.is_empty() {
                    runs.push(Run::Text(std::mem::take(&mut plain)));
                }
                runs.push(Run::Link { text: words, id });
                *budget -= 1;
                at = close + 2;
            }
            None => {
                // Left as written; the scan goes on after the brackets that opened it.
                plain.push_str(&text[at..open + 2]);
                at = open + 2;
            }
        }
    }
    plain.push_str(&text[at..]);
    if !plain.is_empty() {
        runs.push(Run::Text(plain));
    }
    runs
}

/// `line` with each `[[Title]]` as `Title` and each `[[Title|words]]` as `words` (the page's rule,
/// for a place that does not know which names are notes). An empty name, an unclosed `[[` and
/// the rest of the line are left as written. Only the first 2,000 characters are read.
pub fn names_shown(line: &str) -> String {
    let reach = line.char_indices().nth(2000).map_or(line.len(), |(i, _)| i);
    let head = &line[..reach];
    let mut out = String::new();
    let mut at = 0;
    while let Some(found) = head[at..].find("[[") {
        let open = at + found;
        let Some(close) = head[open + 2..].find("]]").map(|c| open + 2 + c) else { break };
        let inner = &head[open + 2..close];
        let (name, words) = match inner.split_once('|') {
            Some((n, w)) => (n.trim(), w.trim()),
            None => (inner.trim(), inner.trim()),
        };
        if name.is_empty() || words.is_empty() {
            out.push_str(&head[at..open + 2]);
            at = open + 2;
        } else {
            out.push_str(&head[at..open]);
            out.push_str(words);
            at = close + 2;
        }
    }
    out.push_str(&head[at..]);
    out
}

/// The line a list row shows of a note: its first lines that are not blank or headings, joined
/// by one space each (a line break is a space, never nothing), wikilinks as their names, runs of
/// spaces as one, at most `chars` characters.
pub fn preview(text: &str, chars: usize) -> String {
    let mut out = String::new();
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        for word in names_shown(line).split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
        if out.chars().count() >= chars {
            break;
        }
    }
    if out.is_empty() {
        return "A fresh page".to_string();
    }
    out.chars().take(chars).collect::<String>().trim_end().to_string()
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

    fn known(name: &str) -> Option<String> {
        match name.to_lowercase().as_str() {
            "shopping plan" => Some("shopping.md".into()),
            "pump quote" => Some("pump.md".into()),
            _ => None,
        }
    }
    fn t(s: &str) -> Run {
        Run::Text(s.into())
    }
    fn l(s: &str, id: &str) -> Run {
        Run::Link { text: s.into(), id: id.into() }
    }
    fn runs(text: &str) -> Vec<Run> {
        runs_of(text, &[], &known, &mut LINKS.clone())
    }

    #[test]
    fn a_long_run_of_unmatched_opens_is_scanned_once() {
        // One `]]` at the end and a great many opens: every open used to rescan to the end.
        let text = format!("{}]]", "[[x ".repeat(200_000));
        let started = std::time::Instant::now();
        let r = runs_of(&text, &[], &|_| None, &mut LINKS.clone());
        let took = started.elapsed();
        assert_eq!(r.len(), 1);
        assert!(took < std::time::Duration::from_millis(500), "{took:?}");
        // No `]]` at all: gives up at the first open.
        let none = "[[x ".repeat(200_000);
        let started = std::time::Instant::now();
        assert_eq!(runs_of(&none, &[], &known, &mut LINKS.clone()), [Run::Text(none.clone())]);
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
    }

    #[test]
    fn a_name_longer_than_a_title_or_holding_a_close_is_not_a_link() {
        let any = |_: &str| Some("x.md".to_string());
        let long = format!("[[{}]]", "a".repeat(crate::names::TITLE_CHARS + 1));
        assert_eq!(runs_of(&long, &[], &any, &mut LINKS.clone()), [t(&long)]);
        let edge = format!("[[{}]]", "a".repeat(crate::names::TITLE_CHARS));
        assert_eq!(runs_of(&edge, &[], &any, &mut LINKS.clone()).len(), 1);
        let huge = format!("[[{}]]", "é".repeat(5000));
        assert_eq!(runs_of(&huge, &[], &any, &mut LINKS.clone()), [t(&huge)]);
        // A name ends at the first `]]`; what follows is text.
        assert_eq!(runs_of("[[Pump quote]] x]] y", &[], &any, &mut LINKS.clone()), [l("Pump quote", "x.md"), t(" x]] y")]);
    }

    #[test]
    fn a_page_draws_at_most_so_many_links() {
        let any = |_: &str| Some("x.md".to_string());
        let text = "[[a]] ".repeat(LINKS + 10);
        let r = runs_of(&text, &[], &any, &mut LINKS.clone());
        assert_eq!(r.iter().filter(|r| matches!(r, Run::Link { .. })).count(), LINKS);
        assert!(matches!(r.last(), Some(Run::Text(rest)) if rest.trim_start().starts_with("[[a]]")));
        let blocks = vec![Block { kind: PARAGRAPH, text: text.clone(), ..Block::default() }; 3];
        let done = linked(blocks, &any);
        assert!(!done[0].runs.is_empty() && done[1].runs.is_empty() && done[2].runs.is_empty());
    }

    #[test]
    fn a_list_preview_shows_names_and_keeps_word_breaks() {
        assert_eq!(names_shown("[[Shopping plan]]  see [[Shopping plan|the list]] [[ ]] [[x"), "Shopping plan  see the list [[ ]] [[x");
        let note = "# Pump questions\n\n[[Shopping plan]]  see Shopping plan\nask about the warranty\n";
        assert_eq!(preview(note, 90), "Shopping plan see Shopping plan ask about the warranty");
        assert_eq!(preview("one\r\ntwo\nthree", 90), "one two three");
        assert_eq!(preview("# Only a heading\n\n", 90), "A fresh page");
        assert_eq!(preview(&"word ".repeat(100), 90).chars().count(), 89);
        assert!(preview(&"[[x ".repeat(100_000), 90).chars().count() <= 90);
    }

    #[test]
    fn no_wikilink_one_text_run() {
        assert_eq!(runs("plain words"), [t("plain words")]);
        assert_eq!(runs(""), Vec::<Run>::new());
    }

    #[test]
    fn one_wikilink_is_its_name_as_a_link() {
        assert_eq!(runs("See [[Shopping plan]] today"), [t("See "), l("Shopping plan", "shopping.md"), t(" today")]);
        assert_eq!(runs("[[shopping PLAN]]"), [l("shopping PLAN", "shopping.md")]);
        assert_eq!(runs("[[Shopping plan|the list]]!"), [l("the list", "shopping.md"), t("!")]);
    }

    #[test]
    fn two_wikilinks() {
        assert_eq!(
            runs("[[Shopping plan]] and [[Pump quote]]"),
            [l("Shopping plan", "shopping.md"), t(" and "), l("Pump quote", "pump.md")]
        );
    }

    #[test]
    fn an_unknown_name_stays_with_its_brackets() {
        assert_eq!(runs("a [[Nobody]] b"), [t("a [[Nobody]] b")]);
        assert_eq!(runs("[[Nobody]] [[Pump quote]]"), [t("[[Nobody]] "), l("Pump quote", "pump.md")]);
    }

    #[test]
    fn an_unclosed_open_is_text() {
        assert_eq!(runs("a [[Pump quote"), [t("a [[Pump quote")]);
        assert_eq!(runs("[[Pump quote]] then [[Shopping"), [l("Pump quote", "pump.md"), t(" then [[Shopping")]);
        assert_eq!(runs("[[]] [[ ]] [[|x]]"), [t("[[]] [[ ]] [[|x]]")]);
    }

    #[test]
    fn no_markup_is_run_in_a_name() {
        assert_eq!(runs("[[Pump quote]](http://x) **b**"), [l("Pump quote", "pump.md"), t("(http://x) **b**")]);
    }

    #[test]
    fn brackets_in_code_are_text() {
        let b = blocks("Use `[[Shopping plan]]` or [[Pump quote]]\n\n```\n[[Shopping plan]]\n```\n", "");
        assert_eq!(b[0].code, [4..21]);
        let b = linked(b, &known);
        assert_eq!(b[0].runs, [t("Use [[Shopping plan]] or "), l("Pump quote", "pump.md")]);
        assert_eq!(b[1].kind, CODE);
        assert!(b[1].runs.is_empty());
        let only_code = linked(blocks("`[[Shopping plan]]`\n", ""), &known);
        assert!(only_code[0].runs.is_empty());
    }

    #[test]
    fn runs_come_to_paragraphs_list_items_and_ticks_only() {
        let b = linked(blocks("# [[Pump quote]]\n\npara [[Pump quote]]\n\n- item [[Pump quote]]\n- [ ] tick [[Pump quote]]\n1. n [[Pump quote]]\n\n> q [[Pump quote]]\n", ""), &known);
        let has: Vec<(i32, bool)> = b.iter().map(|b| (b.kind, !b.runs.is_empty())).collect();
        assert_eq!(has, [(HEADING, false), (PARAGRAPH, true), (BULLET, true), (TASK, true), (NUMBERED, true), (QUOTE, false)]);
    }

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
