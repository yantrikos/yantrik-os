//! The suggester (#1661): the typed text, the folder and the cursor's word in; the grey
//! continuation and up to six rows out. A pure function of what it is given, so it is tested with
//! no shell and no window, and it runs only when the typed text changes.
//!
//! - `history.rs` ranks what was run before: here first, then recently and often, and what failed
//!   last time below what worked.
//! - `files.rs` completes a path from the shell's folder (hidden entries only for a dot), off the
//!   calling thread, with a deadline, and never on a network or FUSE file system.
//! - `spec.rs` is the format that describes a tool's subcommands and flags, and how a spec is
//!   added with no code.

mod files;
mod history;
pub mod spec;

use std::path::Path;

pub use spec::Specs;

use crate::history::Entry;

/// The most rows offered.
pub const ROWS: usize = 6;

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    History,
    File,
    Subcommand,
    Flag,
}

/// One row of the small list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What the row shows: a command, a word or a name.
    pub label: String,
    /// The whole line after the row is taken.
    pub line: String,
    pub kind: Kind,
    /// One line on what it is or does; empty when there is nothing to say.
    pub note: String,
}

/// The grey continuation and the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestion {
    /// What follows the cursor, grey: the rest of the best match. Empty when there is none.
    pub ghost: String,
    pub rows: Vec<Row>,
}

impl Suggestion {
    pub fn is_empty(&self) -> bool {
        self.ghost.is_empty() && self.rows.is_empty()
    }
}

/// What the suggester reads besides the typed text.
pub struct Context<'a> {
    /// Oldest first.
    pub history: &'a [Entry],
    /// The shell's folder, from OSC 7.
    pub dir: &'a Path,
    pub home: Option<&'a Path>,
    pub specs: &'a Specs,
    /// How long a folder listing may take before its rows are dropped.
    pub path_deadline: std::time::Duration,
}

/// The cursor is at the end of `typed`. An empty line, or one that is only blanks, has nothing
/// to offer: a list over a bare prompt is noise.
pub fn suggest(typed: &str, cx: &Context) -> Suggestion {
    if typed.trim().is_empty() || typed.contains('\n') {
        return Suggestion::default();
    }
    let (before, word) = split_word(typed);
    let words: Vec<&str> = before.split_whitespace().collect();
    let mut rows: Vec<Row> = Vec::new();
    // What the tool says first, then what the disk says, then what was run before.
    rows.extend(cx.specs.rows(&words, word, before));
    if files::wants_a_path(&words, word, cx.specs) {
        rows.extend(files::rows(before, word, cx.dir, cx.home, words.first().copied() == Some("cd"), cx.path_deadline));
    }
    let ranked = history::rank(typed, cx.history, cx.dir);
    let ghost = ghost_of(typed, &ranked, &rows);
    for entry in ranked {
        rows.push(Row { label: entry.command.clone(), line: entry.command, kind: Kind::History, note: String::new() });
    }
    let mut seen = std::collections::HashSet::new();
    rows.retain(|r| r.line != typed && seen.insert(r.line.clone()));
    rows.truncate(ROWS);
    Suggestion { ghost, rows }
}

/// The text up to the cursor's word, and the word: the last run with no unescaped blank.
pub fn split_word(typed: &str) -> (&str, &str) {
    let bytes = typed.as_bytes();
    let mut at = typed.len();
    while at > 0 {
        let c = bytes[at - 1];
        let escaped = at >= 2 && bytes[at - 2] == b'\\';
        if (c == b' ' || c == b'\t') && !escaped {
            break;
        }
        at -= 1;
    }
    typed.split_at(at)
}

/// The rest of the best history match; failing that, what every spec or path row agrees on
/// (`git ch` is two subcommands and offers no grey, `cargo bu` is one and does).
fn ghost_of(typed: &str, ranked: &[history::Ranked], rows: &[Row]) -> String {
    if let Some(best) = ranked.first() {
        return best.command[typed.len()..].to_string();
    }
    let mut lines = rows.iter().filter(|r| r.kind != Kind::History).map(|r| r.line.as_str());
    let Some(first) = lines.next().filter(|l| l.starts_with(typed)) else { return String::new() };
    let common = lines.fold(first.len(), |n, l| first.bytes().zip(l.bytes()).take(n).take_while(|(a, b)| a == b).count());
    let mut end = common.max(typed.len());
    while !first.is_char_boundary(end) {
        end -= 1;
    }
    first[typed.len()..end].to_string()
}

#[cfg(test)]
fn files_f_type_of_for_tests(p: &Path) -> Option<i64> {
    files::f_type(p)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
