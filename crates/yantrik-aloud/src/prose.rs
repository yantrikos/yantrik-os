//! What a reply says for a person, as it arrives: its sentences, with no thinking, code, table, rule or step line.
//!
//! The reply comes in pieces of any size. A line is judged from its first characters (a fence, a pipe, a step
//! mark, an indent), so that the first sentence of a line can be spoken before the line ends.

use crate::sentence::Sentencer;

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
}

impl Default for Prose {
    fn default() -> Self {
        Prose { think: Think::default(), line: String::new(), kind: Kind::Undecided, fence: false, cut: Sentencer::default() }
    }
}

impl Prose {
    /// More of the reply. Returns the sentences that are now complete.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        let text = self.think.feed(chunk);
        self.take(&text)
    }

    /// The reply ended: the last sentence, if one is held.
    pub fn finish(&mut self) -> Vec<String> {
        let rest = self.think.finish();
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
        if first == '|' || first == STEP_MARK {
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

/// Takes `<think>...</think>` (and `<thinking>`) out of a stream, even when a tag arrives in two pieces.
#[derive(Debug, Default)]
struct Think {
    inside: bool,
    held: String,
}

const OPEN: &[&str] = &["<think>", "<thinking>"];
const CLOSE: &[&str] = &["</think>", "</thinking>"];

impl Think {
    fn feed(&mut self, chunk: &str) -> String {
        self.held.push_str(chunk);
        let mut out = String::new();
        loop {
            let tags = if self.inside { CLOSE } else { OPEN };
            let hit = tags.iter().filter_map(|t| self.held.find(t).map(|at| (at, t.len()))).min();
            if let Some((at, len)) = hit {
                if !self.inside {
                    out.push_str(&self.held[..at]);
                }
                self.held.drain(..at + len);
                self.inside = !self.inside;
                continue;
            }
            // No whole tag: keep back a tail that could be the start of one.
            let keep = self.held.rfind('<').filter(|at| tags.iter().any(|t| t.starts_with(&self.held[*at..]))).unwrap_or(self.held.len());
            if !self.inside {
                out.push_str(&self.held[..keep]);
            }
            self.held.drain(..keep);
            return out;
        }
    }

    fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.held);
        if self.inside { String::new() } else { rest }
    }
}
