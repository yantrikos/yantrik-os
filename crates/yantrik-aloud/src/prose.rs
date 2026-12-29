//! What a reply says for a person, as it arrives: its sentences, with no thinking, code, table, rule or step line.
//!
//! The reply comes in pieces of any size. A line is judged from its first characters (a fence, a pipe, a step
//! mark, an indent), so that the first sentence of a line can be spoken before the line ends.

use crate::sentence::Sentencer;
use crate::speakable::is_emoji;

/// The mark a harness writes before a tool call (`trail.rs`), with and without its variation selector.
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
    line: String,
    kind: Kind,
    fence: bool,
    cut: Sentencer,
    /// The step lines (`⚙ tool ...`) of the reply, not yet handed over.
    tools: Vec<String>,
}

impl Default for Prose {
    fn default() -> Self {
        Prose { think: Think::default(), line: String::new(), kind: Kind::Undecided, fence: false, cut: Sentencer::default(), tools: Vec::new() }
    }
}

impl Prose {
    /// The step lines the reply has written since this was last asked (`⚙️ os_act calendar.list {...}`): what a mind of this
    /// desktop says it did. They are never speech, and which tool they name decides whether the answer may be said.
    pub fn take_tools(&mut self) -> Vec<String> {
        std::mem::take(&mut self.tools)
    }

    /// More of the reply. Returns the sentences that are now complete.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        let text = self.think.feed(chunk);
        self.calls();
        self.take(&text)
    }

    /// The tool calls written in the text (`<tool_call>`), as the steps they stand for.
    fn calls(&mut self) {
        for body in std::mem::take(&mut self.think.calls) {
            self.tools.push(format!("{STEP_MARK} {}", call_read(&body)));
        }
    }

    /// The reply ended: the last sentence, if one is held.
    pub fn finish(&mut self) -> Vec<String> {
        let rest = self.think.finish();
        self.calls();
        let mut out = self.take(&rest);
        self.end_line(&mut out);
        out
    }

    fn take(&mut self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for ch in text.chars() {
            if ch == '\n' {
                self.end_line(&mut out);
                continue;
            }
            self.line.push(ch);
            match self.kind {
                Kind::Skip => {}
                Kind::Say => out.extend(self.cut.push(ch.encode_utf8(&mut [0; 4]))),
                Kind::Undecided => {
                    if let Some(kind) = self.decide(false) {
                        self.kind = kind;
                        if kind == Kind::Say {
                            let body = strip_marker(&self.line).to_string();
                            out.extend(self.cut.push(&body));
                        }
                    }
                }
            }
        }
        out
    }

    fn end_line(&mut self, out: &mut Vec<String>) {
        if self.line.trim_start().starts_with(STEP_MARK) {
            self.tools.push(self.line.trim().to_string());
        }
        if self.kind == Kind::Undecided {
            if let Some(Kind::Say) = self.decide(true) {
                let body = strip_marker(&self.line).to_string();
                out.extend(self.cut.push(&body));
            }
        }
        out.extend(self.cut.flush());
        self.line.clear();
        self.kind = Kind::Undecided;
    }

    /// What the line is, once enough of it is here (`ended`: it is all here).
    fn decide(&mut self, ended: bool) -> Option<Kind> {
        let t = self.line.trim_start();
        let first = t.chars().next();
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
        let first = first?;
        // A table, a step, a call or a list of values (`{`, `[`), a tag (`<`), a status line (`⏳`, `⚠️`): not for a person.
        if matches!(first, '|' | '{' | '[' | '<') || first == STEP_MARK || is_emoji(first) {
            return Some(Kind::Skip);
        }
        let count = t.chars().count();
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
        let indent = self.line.len() - t.len();
        if (indent >= 4 || self.line.starts_with('\t')) && marker_len(t) == 0 {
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
/// (`<tool_call>` to its end, and to the end of the reply when it is never ended).
#[derive(Debug, Default)]
struct Think {
    /// The tag that ends what we are inside, or none.
    inside: Option<&'static str>,
    held: String,
    /// The body of the tool call being read, and the bodies of those that ended.
    call: String,
    calls: Vec<String>,
}

/// What a tool call (`{"name": "os_act", "arguments": {"app": "email", "action": "search"}}`) reads, as a step names it:
/// `os_act email.search`, `get_weather`; nothing readable is the empty name, which is not safe.
fn call_read(body: &str) -> String {
    let quoted = |key: &str| -> Option<String> {
        let at = body.find(&format!("\"{key}\""))? + key.len() + 2;
        let rest = body[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
        Some(rest[..rest.find('"')?].to_string())
    };
    match quoted("name") {
        Some(name) if name == "os_act" => format!("os_act {}.{}", quoted("app").unwrap_or_default(), quoted("action").unwrap_or_default()),
        Some(name) => name,
        None => String::new(),
    }
}

const CALL_END: &str = "</tool_call>";
const PAIRS: &[(&str, &str)] = &[("<think>", "</think>"), ("<thinking>", "</thinking>"), ("<tool_call>", CALL_END)];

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
                } else if self.inside == Some(CALL_END) {
                    self.call.push_str(&self.held[..at]);
                    self.calls.push(std::mem::take(&mut self.call));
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
            } else if self.inside == Some(CALL_END) {
                self.call.push_str(&self.held[..keep]);
            }
            self.held.drain(..keep);
            return out;
        }
    }

    fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.held);
        if self.inside == Some(CALL_END) {
            // Never ended: what it said so far still names the tool.
            self.call.push_str(&rest);
            self.calls.push(std::mem::take(&mut self.call));
        }
        if self.inside.is_some() { String::new() } else { rest }
    }
}
