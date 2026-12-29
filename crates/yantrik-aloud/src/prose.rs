//! What a reply says for a person, as it arrives: its sentences, with no thinking, code, table, rule or step line.
//!
//! The reply comes in pieces of any size. A line is judged from its first characters (a fence, a pipe, a step
//! mark, an indent), so that the first sentence of a line can be spoken before the line ends.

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
}

impl Default for Prose {
    fn default() -> Self {
        Prose { think: Think::default(), line: String::new(), lead: 0, lead_tab: false, kind: Kind::Undecided, fence: false, cut: Sentencer::default(), block: None, opens_block: false }
    }
}

/// Brackets and braces of a call, with the strings inside them: it closes when the first one does.
#[derive(Debug, Default)]
struct Block {
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl Block {
    /// One more character of it. True when it has closed.
    fn feed(&mut self, c: char) -> bool {
        if self.in_string {
            match (self.escaped, c) {
                (true, _) => self.escaped = false,
                (false, '\\') => self.escaped = true,
                (false, '"') => self.in_string = false,
                _ => {}
            }
            return false;
        }
        match c {
            '"' => self.in_string = true,
            '{' | '[' => self.depth += 1,
            '}' | ']' => {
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
        self.end_line(&mut out, true);
        out
    }

    fn take(&mut self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for ch in text.chars() {
            if let Some(block) = self.block.as_mut() {
                if block.feed(ch) {
                    self.block = None;
                }
                continue;
            }
            if ch == '\n' {
                self.end_line(&mut out, false);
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
                    }
                }
                Kind::Say => out.extend(self.cut.push(ch.encode_utf8(&mut [0; 4]))),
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
                            out.extend(self.cut.push(&body));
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

    fn end_line(&mut self, out: &mut Vec<String>, last: bool) {
        if self.kind == Kind::Undecided {
            if let Some(Kind::Say) = self.decide(true) {
                let body = strip_marker(&self.line).to_string();
                out.extend(self.cut.push(&body));
            }
        }
        // A line that ends inside a run of digits is held back until the next text or the end is there.
        if last || !self.cut.ends_in_digits() {
            out.extend(self.cut.flush());
        }
        self.line.clear();
        self.lead = 0;
        self.lead_tab = false;
        self.opens_block = false;
        self.kind = Kind::Undecided;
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
        match call_line(t, ended) {
            CallLine::Maybe => return None,
            CallLine::Yes => {
                self.opens_block = true;
                return Some(Kind::Skip);
            }
            CallLine::No => {}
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
            return Some(Kind::Skip);
        }
        if is_receipt(t) {
            return Some(Kind::Skip);
        }
        Some(Kind::Say)
    }
}

/// Whether a line begins a call that a mind printed in its text.
enum CallLine {
    /// Not enough of the line is here to tell.
    Maybe,
    Yes,
    No,
}

/// `web_search({`, `shell.run([`, `web_search(query="...")`, `Action Input: {`: a name with a bracket and anything inside it, and the arguments may
/// follow on the next lines. An ordinary word, `f(x)` or `web_search is a tool` is not a call: the name has `_`, `.` or `:` in it.
fn call_line(t: &str, ended: bool) -> CallLine {
    const LABEL: &str = "action input";
    let lower = t.to_lowercase();
    if lower.starts_with(LABEL) {
        return CallLine::Yes;
    }
    if !ended && LABEL.starts_with(lower.as_str()) {
        return CallLine::Maybe;
    }
    let name = t.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))).unwrap_or(t.len());
    // A name that is all there is so far could still become a call; a long one is a word.
    if name == t.len() {
        return if ended || name > 40 { CallLine::No } else { CallLine::Maybe };
    }
    if t[name..].starts_with('(') && t[..name].contains(['_', '.', ':']) {
        CallLine::Yes
    } else {
        CallLine::No
    }
}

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
