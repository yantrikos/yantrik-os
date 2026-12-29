//! The two marks of a conversation, `read` and `outside`, and where an agent's own are kept (#2049, web 3a).
//!
//! A conversation the shell follows (the person's chat with a mind, a gateway's turn) keeps them in `taint_scope` and
//! `conversation_allow`. An agent of its own (a sub-agent, a role) is a conversation the Lens's + does not begin again, and the
//! shell kept nothing for it: its bridge held its marks for as long as it ran. A hand-over has to copy the sender's marks to it
//! before its first word, and bring its marks back with its answer, so the shell keeps them here, by the agent's id, in memory,
//! and only ever adds. Pure: nothing here knows a harness, a card or the disk.

use std::collections::{BTreeMap, VecDeque};

/// A mark is a name, never a paragraph, and a conversation's marks are a handful at most.
const NAME_CHARS: usize = 80;
const KEPT: usize = 64;
/// Agents whose marks are kept; the oldest goes first, and an agent that is gone has nothing a later one can claim.
const AGENTS_KEPT: usize = 256;

/// What a conversation has read of the person's own state, and what it has taken in from outside, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub read: Vec<String>,
    pub outside: Vec<String>,
}

fn add_to(list: &mut Vec<String>, name: &str) {
    let name: String = name.trim().chars().take(NAME_CHARS).collect();
    if !name.is_empty() && !list.contains(&name) && list.len() < KEPT {
        list.push(name);
    }
}

impl Marks {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.read.is_empty() && self.outside.is_empty()
    }

    pub fn add_read(&mut self, name: &str) {
        add_to(&mut self.read, name);
    }

    pub fn add_outside(&mut self, name: &str) {
        add_to(&mut self.outside, name);
    }

    /// Everything `other` holds, added to what this holds. Never takes anything away.
    pub fn add_all(&mut self, other: &Marks) {
        other.read.iter().for_each(|n| self.add_read(n));
        other.outside.iter().for_each(|n| self.add_outside(n));
    }
}

/// The marks of the agents of their own, by the agent's id (`<mind>:<conversation>`).
#[derive(Default)]
pub struct Held {
    by_agent: BTreeMap<String, Marks>,
    order: VecDeque<String>,
}

impl Held {
    pub fn of(&self, agent: &str) -> Marks {
        self.by_agent.get(agent).cloned().unwrap_or_default()
    }

    /// Add to `agent`'s marks, whatever `change` adds; the agent is kept if it was not.
    pub fn with(&mut self, agent: &str, change: impl FnOnce(&mut Marks)) -> Marks {
        if !self.by_agent.contains_key(agent) {
            self.order.push_back(agent.to_string());
            while self.order.len() > AGENTS_KEPT {
                if let Some(old) = self.order.pop_front() {
                    self.by_agent.remove(&old);
                }
            }
        }
        let marks = self.by_agent.entry(agent.to_string()).or_default();
        change(marks);
        marks.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(read: &[&str], outside: &[&str]) -> Marks {
        Marks { read: read.iter().map(|s| s.to_string()).collect(), outside: outside.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn a_copy_adds_both_lists_and_takes_nothing_away() {
        let mut receiver = marks(&["email.search"], &[]);
        receiver.add_all(&marks(&["os_describe"], &["os_describe", "browser.read"]));
        assert_eq!(receiver, marks(&["email.search", "os_describe"], &["os_describe", "browser.read"]));
        receiver.add_all(&Marks::default());
        assert_eq!(receiver.read.len(), 2, "an empty sender takes nothing away");
        receiver.add_all(&marks(&["os_describe"], &[]));
        assert_eq!(receiver.read.len(), 2, "a name is held once");
    }

    #[test]
    fn a_name_is_short_and_a_list_is_bounded() {
        let mut m = Marks::default();
        m.add_read(&"x".repeat(500));
        assert_eq!(m.read[0].chars().count(), NAME_CHARS);
        for i in 0..200 {
            m.add_outside(&format!("page {i}"));
        }
        assert_eq!(m.outside.len(), KEPT);
        m.add_read("  ");
        assert_eq!(m.read.len(), 1, "a blank name adds nothing");
    }

    #[test]
    fn an_agents_marks_are_its_own() {
        let mut held = Held::default();
        held.with("pi:c-1", |m| m.add_outside("web_fetch"));
        held.with("pi:c-2", |m| m.add_read("os_describe"));
        assert_eq!(held.of("pi:c-1"), marks(&[], &["web_fetch"]));
        assert_eq!(held.of("pi:c-2"), marks(&["os_describe"], &[]));
        assert!(held.of("pi:c-3").is_empty(), "an agent nobody marked holds nothing");
    }

    #[test]
    fn the_oldest_agent_is_let_go_first() {
        let mut held = Held::default();
        for i in 0..(AGENTS_KEPT + 3) {
            held.with(&format!("pi:c-{i}"), |m| m.add_read("a"));
        }
        assert!(held.of("pi:c-0").is_empty() && !held.of(&format!("pi:c-{}", AGENTS_KEPT + 2)).is_empty());
    }
}
