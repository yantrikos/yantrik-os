//! What a reply says for a person, as it arrives: its sentences, with no thinking, code, table, rule or step line.
//!
//! The reply comes in pieces of any size. A line is judged from its first characters (a fence, a pipe, a step
//! mark, an indent), so that the first sentence of a line can be spoken before the line ends. A call inside a line
//! (`web_search(query="x")`) is left out where it stands. Besides the sentences it keeps the **kept text**: every character of
//! the lines handed to the cutter, each line end as `\n`, list marks taken off, nothing glued and nothing rewritten. The judge
//! of `codes` reads that, and not the sentences.

use crate::digits::ascii_digits;
use crate::sentence::Sentencer;
use crate::speakable::is_emoji;

/// The mark a harness writes before a tool call (`trail.rs`): such a line is never speech, and never judged.
const STEP_MARK: char = '\u{2699}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Undecided,
    Say,
    Skip,
}

#[derive(Debug)]
pub struct Prose {
    think: Think,
    /// The line so far, from its first character that is not white space, until it is decided what it is.
    line: String,
    /// The white space before it: how many bytes, and whether it began with a tab.
    lead: usize,
    lead_tab: bool,
    kind: Kind,
    fence: bool,
    cut: Sentencer,
    /// A call printed over several lines (`{ ... }`, `[ ... ]`) that has not closed yet: every character it holds is skipped.
    block: Option<Block>,
    /// The line that was just decided to be skipped is a call that may go on over the next lines.
    opens_block: bool,
    /// A word of a line that may turn out to be the name of a call (`web_search(query=`), held until it is known. A call is a name with
    /// `_`, `.` or `:` in it and a bracket whose first thing is a quote, `{`, `[` or `name=`.
    pending: String,
    /// Everything that was handed to the cutter, and the lines that were skipped (see `end_line`).
    kept: String,
    /// The same without the lines that were skipped, and its last letter or digit.
    spoken: String,
    last: Option<char>,
    /// Every character of the line so far, and whether it may be kept if the line is skipped: not when a call that went over more than
    /// one line is in it.
    raw: String,
    raw_ok: bool,
    /// A call that begins as `name('` or `name("`: held until its quote has closed and what follows is right for a call (`,`, `)`). A quote
    /// that does not close on its line, or is followed by a word, is no call: the held text is words after all.
    probe: Option<String>,
    /// The quote has closed; the next sign decides.
    probe_closed: bool,
    /// A call was left out of this answer.
    called: bool,
}

/// A name that a call can have: `web_search`, `shell.run`, `mcp__x:y`, `WebSearch`. A plain word, or one that only ends in a colon, is none.
fn is_a_calls_name(name: &str) -> bool {
    let inner = name.trim_end_matches(':');
    inner.contains(['_', '.', ':']) || inner.as_bytes().windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-')
}

impl Default for Prose {
    fn default() -> Self {
        Prose { think: Think::default(), line: String::new(), lead: 0, lead_tab: false, kind: Kind::Undecided, fence: false, cut: Sentencer::default(), block: None, opens_block: false, pending: String::new(), kept: String::new(), spoken: String::new(), last: None, raw: String::new(), raw_ok: true, probe: None, probe_closed: false, called: false }
    }
}

/// Brackets and braces of a call, with the strings inside them: it closes when the first one does (a call of a name, when its bracket does).
#[derive(Debug, Default)]
struct Block {
    depth: usize,
    quote: Option<char>,
    escaped: bool,
    /// A call `name(...)`: round brackets count, and a string may be in single quotes.
    parens: bool,
}

impl Block {
    /// One more character of it. True when it has closed.
    fn feed(&mut self, c: char) -> bool {
        if let Some(quote) = self.quote {
            match (self.escaped, c) {
                (true, _) => self.escaped = false,
                (false, '\\') => self.escaped = true,
                (false, c) if c == quote => self.quote = None,
                _ => {}
            }
            return false;
        }
        match c {
            '"' => self.quote = Some('"'),
            '\'' if self.parens => self.quote = Some('\''),
            '{' | '[' => self.depth += 1,
            '(' if self.parens => self.depth += 1,
            '}' | ']' => {
                self.depth = self.depth.saturating_sub(1);
                return self.depth == 0;
            }
            ')' if self.parens => {
                self.depth = self.depth.saturating_sub(1);
                return self.depth == 0;
            }
            _ => {}
        }
        false
    }
}

impl Prose {
    /// More of the reply. Returns the sentences that are now complete.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        let text = self.think.feed(chunk);
        self.take(&text)
    }

    /// The reply ended: the last sentence, if one is held. A call that never closed ends the speech of the answer.
    pub fn finish(&mut self) -> Vec<String> {
        let rest = self.think.finish();
        let mut out = self.take(&rest);
        self.abort_probe(&mut out);
        self.end_line(&mut out);
        out
    }

    fn take(&mut self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for ch in text.chars() {
            if ch != '\n' {
                self.raw.push(ch);
            }
            if self.block.is_some() && ch == '\n' && self.probe.is_some() {
                self.abort_probe(&mut out);
            }
            if let Some(block) = self.block.as_mut() {
                if ch == '\n' {
                    self.raw_ok = false;
                }
                let quoted = block.quote.is_some();
                let closed = block.feed(ch);
                let quote_closed = quoted && block.quote.is_none();
                if let Some(held) = self.probe.as_mut() {
                    held.push(ch);
                    if self.probe_closed && !ch.is_whitespace() {
                        // `web_search("a" AND "b")` is a call too.
                        if !(matches!(ch, ',' | ')' | ']' | '}' | ':' | '+' | '%') || ch.is_ascii_uppercase()) {
                            self.abort_probe(&mut out);
                            continue;
                        }
                        self.probe = None;
                        self.called = true;
                    }
                    self.probe_closed |= quote_closed;
                }
                if closed {
                    self.block = None;
                }
                continue;
            }
            if ch == '\n' {
                self.end_line(&mut out);
                continue;
            }
            match self.kind {
                Kind::Skip => {
                    // A call whose brace comes after its name (`web_search(` and then `{`) opens its block there.
                    if self.opens_block && matches!(ch, '{' | '[') {
                        self.opens_block = false;
                        let mut block = Block::default();
                        block.feed(ch);
                        self.block = Some(block);
                        self.raw_ok = false;
                    }
                }
                Kind::Say => self.feed(ch, &mut out),
                Kind::Undecided => {
                    if self.line.is_empty() && ch.is_whitespace() {
                        self.lead_tab |= self.lead == 0 && ch == '\t';
                        self.lead += ch.len_utf8();
                        continue;
                    }
                    self.line.push(ch);
                    if let Some(kind) = self.decide(false) {
                        self.kind = kind;
                        if kind == Kind::Say {
                            let body = strip_marker(&self.line).to_string();
                            body.chars().for_each(|c| self.feed(c, &mut out));
                        } else if std::mem::take(&mut self.opens_block) {
                            // A call or a list of values (`{ ... }`, `web_search({ ... })`, `Action Input: { ... }`): skipped to the end of
                            // it, wherever that is. It begins at the first brace or bracket of the line.
                            let mut block = Block::default();
                            match self.line.find(['{', '[']) {
                                Some(from) if !self.line[from..].chars().any(|c| block.feed(c)) => self.block = Some(block),
                                Some(_) => {}
                                // The brace comes later in the line (`web_search(` and then `{`).
                                None => self.opens_block = true,
                            }
                        }
                        self.line.clear();
                    }
                }
            }
        }
        out
    }

    fn end_line(&mut self, out: &mut Vec<String>) {
        let mut said = self.kind == Kind::Say;
        if self.kind == Kind::Undecided {
            match self.decide(true) {
                Some(Kind::Say) => {
                    let body = strip_marker(&self.line).to_string();
                    body.chars().for_each(|c| self.feed(c, out));
                    said = true;
                }
                Some(kind) => self.kind = kind,
                None => {}
            }
        }
        self.keep_skipped_line();
        // What was held back as a call's name is words after all. A line end always ends the sentence.
        self.let_go(out);
        out.extend(self.cut.flush());
        if said {
            self.kept.push('\n');
            self.spoken.push('\n');
        }
        self.line.clear();
        self.raw.clear();
        self.raw_ok = true;
        self.lead = 0;
        self.lead_tab = false;
        self.opens_block = false;
        self.kind = Kind::Undecided;
    }

    /// A line that is not spoken still has words: a secret word in a tag, a link, a table's head, an indented line, code or a receipt
    /// counts for the judge. Not thinking, a call or a step line. Each digit is written as `x`: its words count, its numbers are not
    /// spoken and must not silence the rest (a table of prices).
    fn keep_skipped_line(&mut self) {
        let line = self.raw.trim();
        let a_call = line.starts_with(STEP_MARK) || line.to_lowercase().starts_with(LABEL) || ["{", "[{", "[\"", "[["].iter().any(|s| line.starts_with(s));
        if self.kind != Kind::Skip || !self.raw_ok || a_call {
            return;
        }
        self.kept.extend(ascii_digits(line).chars().map(|c| if c.is_ascii_digit() { 'x' } else { c }));
        self.kept.push('\n');
    }

    /// The text held for a call whose quote never closed is words.
    fn abort_probe(&mut self, out: &mut Vec<String>) {
        if let Some(held) = self.probe.take() {
            self.block = None;
            self.probe_closed = false;
            held.chars().for_each(|c| self.emit(c, out));
        }
    }

    /// Whether a call was left out of this answer.
    pub fn dropped_a_call(&self) -> bool {
        self.called
    }

    /// The kept text so far: every character handed to the cutter.
    pub fn kept(&self) -> &str {
        &self.kept
    }

    /// The kept text without the lines that were skipped.
    pub fn spoken(&self) -> &str {
        &self.spoken
    }

    /// Whether the last letter or digit of what is spoken is a digit: a number may go on.
    pub fn in_a_number(&self) -> bool {
        self.last.is_some_and(|c| !c.is_alphabetic())
    }

    fn emit(&mut self, c: char, out: &mut Vec<String>) {
        self.kept.push(c);
        self.spoken.push(c);
        if c.is_alphanumeric() {
            self.last = Some(c);
        }
        out.extend(self.cut.push(c.encode_utf8(&mut [0; 4])));
    }

    /// What was held back is handed to the cutter as it is.
    fn let_go(&mut self, out: &mut Vec<String>) {
        std::mem::take(&mut self.pending).chars().for_each(|c| self.emit(c, out));
    }

    /// One more character of a line that is for a person. A call inside it is dropped with all it holds, over as many lines as it takes.
    fn feed(&mut self, ch: char, out: &mut Vec<String>) {
        let open = self.pending.find('(');
        let arg = open.map_or("", |at| &self.pending[at + 1..]);
        let ident = arg.trim();
        let spaced_out = !ident.is_empty() && arg.ends_with(char::is_whitespace);
        let call = match open {
            None => false,
            Some(_) if ident.is_empty() => matches!(ch, '"' | '\'' | '{' | '['),
            // `U.S.(West: big)` is words: a name with a dot and a capital takes no colon.
            Some(at) => (ch == '=' || ch == ':' && !(self.pending[..at].contains('.') && self.pending[..at].contains(|c: char| c.is_ascii_uppercase()))) && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        };
        if call {
            let mut block = Block { depth: 1, parens: true, ..Block::default() };
            block.feed(ch);
            // A quote may be no call: it is held until it closes.
            self.probe = matches!(ch, '"' | '\'').then(|| format!("{}{ch}", self.pending));
            self.block = Some(block);
            self.probe_closed = false;
            self.called |= self.probe.is_none();
            self.pending.clear();
        } else if self.pending.len() < 64
            && match open {
                None => is_name_char(ch) || (ch == '(' && is_a_calls_name(&self.pending)),
                Some(_) => (ch.is_whitespace() && ch != '\n') || (!spaced_out && (ch.is_ascii_alphabetic() || ch == '_' || (!ident.is_empty() && ch.is_ascii_alphanumeric()))),
            }
        {
            self.pending.push(ch);
        } else {
            self.let_go(out);
            if is_name_char(ch) { self.pending.push(ch) } else { self.emit(ch, out) }
        }
    }

    /// What the line is, once enough of it is here (`ended`: it is all here).
    fn decide(&mut self, ended: bool) -> Option<Kind> {
        let t = self.line.as_str();
        if self.fence {
            // Inside a fence every line is code; the line that is only a fence closes it.
            if t.chars().count() < 3 && !ended {
                return None;
            }
            if t.starts_with("```") || t.starts_with("~~~") {
                self.fence = false;
            }
            return Some(Kind::Skip);
        }
        let first = t.chars().next()?;
        // A table, a step, a call or a list of values (`{`, `[`), a tag (`<`), a status line (`⏳`, `⚠️`): not for a person.
        if matches!(first, '|' | '{' | '[' | '<') || first == STEP_MARK || is_emoji(first) {
            self.opens_block = matches!(first, '{' | '[');
            return Some(Kind::Skip);
        }
        let lower = t.to_lowercase();
        if lower.starts_with(LABEL) {
            self.opens_block = true;
            return Some(Kind::Skip);
        }
        if !ended && LABEL.starts_with(lower.as_str()) {
            return None;
        }
        let count = t.chars().take(7).count();
        if count < 4 && !ended {
            return None;
        }
        if !ended && count < 7 && "receipt".starts_with(&t.to_lowercase()) {
            return None;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            self.fence = true;
            return Some(Kind::Skip);
        }
        if (self.lead >= 4 || self.lead_tab) && marker_len(t) == 0 {
            return Some(Kind::Skip);
        }
        if t.len() >= 3 && t.chars().all(|c| matches!(c, '-' | '*' | '_' | '=' | ' ')) {
            // A rule (`---`), once the line ends so or is long: `- **` is how a list's point with a bold head begins.
            return (ended || t.len() > 8).then_some(Kind::Skip);
        }
        if is_receipt(t) {
            return Some(Kind::Skip);
        }
        Some(Kind::Say)
    }
}

/// The label of a call printed as a line (`Action Input: {`).
const LABEL: &str = "action input";

/// A receipt line of a tool or a shop: `Receipt: ...`, `✓ Done`.
fn is_receipt(t: &str) -> bool {
    let lower = t.to_lowercase();
    lower.starts_with("receipt") || t.starts_with('✓') || t.starts_with('✔')
}

/// Length in bytes of a heading, quote or list marker at the start of `t`, with the space after it.
fn marker_len(t: &str) -> usize {
    let b = t.as_bytes();
    let hashes = b.iter().take_while(|c| **c == b'#').count();
    if hashes > 0 && hashes <= 6 && b.get(hashes) == Some(&b' ') {
        return hashes + 1;
    }
    if matches!(b.first(), Some(b'>' | b'-' | b'*' | b'+')) && b.get(1) == Some(&b' ') {
        return 2;
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 && matches!(b.get(digits), Some(b'.' | b')')) && b.get(digits + 1) == Some(&b' ') {
        return digits + 2;
    }
    0
}

fn strip_marker(line: &str) -> &str {
    let t = line.trim_start();
    &t[marker_len(t)..]
}

/// Takes what is not for a person out of a stream, even when a tag arrives in two pieces: thinking, and a tool call
/// (`<tool_call>` and `<function=...>` to their ends, and to the end of the reply when they are never ended). What a call says
/// is never judged: the marks of the chat are the only judge.
#[derive(Debug, Default)]
struct Think {
    /// The tag that ends what we are inside, or none.
    inside: Option<&'static str>,
    held: String,
}

const PAIRS: &[(&str, &str)] = &[
    ("<think>", "</think>"),
    ("<thinking>", "</thinking>"),
    ("<tool_call>", "</tool_call>"),
    ("<function=", "</function>"),
    ("<function_calls>", "</function_calls>"),
    ("<invoke", "</invoke>"),
];

impl Think {
    fn feed(&mut self, chunk: &str) -> String {
        self.held.push_str(chunk);
        let mut out = String::new();
        loop {
            let hit = match self.inside {
                Some(close) => self.held.find(close).map(|at| (at, close.len(), None)),
                None => PAIRS.iter().filter_map(|(open, close)| self.held.find(open).map(|at| (at, open.len(), Some(*close)))).min_by_key(|h| h.0),
            };
            if let Some((at, len, now_inside)) = hit {
                if self.inside.is_none() {
                    out.push_str(&self.held[..at]);
                }
                self.held.drain(..at + len);
                self.inside = now_inside;
                continue;
            }
            // No whole tag: keep back a tail that could be the start of one.
            let could_start = |tail: &str| match self.inside {
                Some(close) => close.starts_with(tail),
                None => PAIRS.iter().any(|(open, _)| open.starts_with(tail)),
            };
            let keep = self.held.rfind('<').filter(|at| could_start(&self.held[*at..])).unwrap_or(self.held.len());
            if self.inside.is_none() {
                out.push_str(&self.held[..keep]);
            }
            self.held.drain(..keep);
            return out;
        }
    }

    fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.held);
        if self.inside.is_some() { String::new() } else { rest }
    }
}
