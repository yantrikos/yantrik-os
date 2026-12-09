//! What `a11y.describe` leaves out, and when it says it stopped short (#1511, step 1).
//!
//! The tree is read by a Mind (`foreign_ui`) and, soon, by Y Anywhere. Neither may be handed a
//! password, nor the count of its characters, nor a partial tree that looks whole. The decisions
//! are kept here, apart from the bus calls, so they can be tested without a bus.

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

#[cfg(test)]
#[path = "describing_tests.rs"]
mod tests;
