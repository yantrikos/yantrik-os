//! What `a11y.describe` leaves out, and when it says it stopped short (#1511, step 1).
//!
//! The tree is read by a Mind (`foreign_ui`) and, soon, by Y Anywhere. Neither may be handed a
//! password, nor the count of its characters, nor a partial tree that looks whole. The decisions
//! are kept here, apart from the bus calls, so they can be tested without a bus.

use std::collections::HashMap;

use crate::handles::Reference;
use crate::typing::is_secret;

/// Whether the text of an element of this role must never be asked for. It is the watcher's own
/// rule (`typing::is_secret`): a password field, or a field whose role could not be learned.
pub fn text_withheld(role: &str) -> bool {
    is_secret(role)
}

/// What the walk of one window found.
#[derive(Debug, Default)]
pub struct Tally {
    /// Secret fields whose text was not asked for.
    pub secrets_left_out: usize,
    /// Some text was longer than the ceiling and was shortened.
    pub text_cut: bool,
    /// The walk stopped at a ceiling before it had seen the whole tree.
    pub stopped: bool,
}

impl Tally {
    /// Whether the elements are less than the whole window.
    pub fn cut(&self) -> bool {
        self.text_cut || self.stopped
    }
}

/// Whether the walk must stop before visiting another node.
pub fn must_stop(visits: usize, kept: usize, max_visits: usize, max_elements: usize) -> bool {
    visits > max_visits || kept >= max_elements
}

/// The windows an application's root names that are its own: a window is a child of its
/// application's root **on the same connection** (what `Atspi::window` also requires). A reference
/// onto another connection is another program's object, and listing it would stamp it with this
/// program's pid (review of #1513, H3). Returns the kept references and how many were dropped.
pub fn own_windows(app_conn: &str, children: Vec<Reference>) -> (Vec<Reference>, usize) {
    let total = children.len();
    let kept: Vec<Reference> = children.into_iter().filter(|c| c.0 == app_conn).collect();
    let dropped = total - kept.len();
    (kept, dropped)
}

/// The other connections a node's children name, each once: the ones whose process must be
/// looked up before the walk may follow them.
pub fn other_connections(root_conn: &str, children: &[Reference]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in children {
        if c.0 != root_conn && !out.contains(&c.0) {
            out.push(c.0.clone());
        }
    }
    out
}

/// The children the walk may descend into: those on the root's own connection, and those on
/// another connection whose process (`pids`, the bus's own word) is the root's. A pid the bus
/// would not give (0) is nobody's. Another connection is followed only by its unique name
/// (`:1.42`): a well-known name resolves to whoever owns it at that moment, and the walk's later
/// calls would go to whoever owns it then (review of #1513, N7). The count is of those left out, and counts toward `cut`
/// (review of #1513, H3).
pub fn walkable(
    root_conn: &str,
    root_pid: u32,
    children: Vec<Reference>,
    pids: &HashMap<String, u32>,
) -> (Vec<Reference>, usize) {
    let total = children.len();
    let kept: Vec<Reference> = children
        .into_iter()
        .filter(|c| {
            c.0 == root_conn
                || (c.0.starts_with(':') && root_pid != 0 && pids.get(&c.0).copied() == Some(root_pid))
        })
        .collect();
    let skipped = total - kept.len();
    (kept, skipped)
}

#[cfg(test)]
#[path = "describing_tests.rs"]
mod tests;
