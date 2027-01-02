//! The two marks of a conversation, `read` and `outside`, and where an agent's own are kept (#2049, web 3a).
//!
//! A conversation the shell follows (the person's chat with a mind, a gateway's turn) keeps them in `taint_scope` and
//! `conversation_allow`. An agent of its own (a sub-agent, a role) is a conversation the Lens's + does not begin again, and the
//! shell kept nothing for it: its bridge held its marks for as long as it ran. A hand-over has to copy the sender's marks to it
//! before its first word, and bring its marks back with its answer, so the shell keeps them here, by the agent's id, in memory,
//! and only ever adds. Pure: nothing here knows a harness, a card or the disk.

use std::collections::{BTreeMap, VecDeque};

use yantrik_aloud::marks::kind_of;
use yantrik_aloud::Kind;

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
    /// A list that is full says nothing of what came after the last name kept.
    fn full(&self) -> bool {
        self.read.len() >= KEPT || self.outside.len() >= KEPT
    }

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

/// An agent's marks, and whether one of them was of what is never said (`yantrik_aloud::marks`).
#[derive(Default)]
struct Kept {
    marks: Marks,
    unsaid: bool,
}

/// The marks of the agents of their own, by the agent's id (`<mind>:<conversation>`).
#[derive(Default)]
pub struct Held {
    by_agent: BTreeMap<String, Kept>,
    order: VecDeque<String>,
}

impl Held {
    pub fn of(&self, agent: &str) -> Marks {
        self.by_agent.get(agent).map(|k| k.marks.clone()).unwrap_or_default()
    }

    /// Add what another conversation holds. What kind of read each was is told by its name alone.
    pub fn add(&mut self, agent: &str, more: &Marks) {
        let kept = self.kept(agent);
        kept.marks.add_all(more);
        kept.unsaid |= more.read.iter().chain(&more.outside).any(|name| kind_of(name) != Kind::Said);
    }

    /// The agent read `read`, of `kind` (decided where it was read), and `outside`, which is of the same read.
    pub fn note(&mut self, agent: &str, read: Option<&str>, outside: Option<&str>, kind: Kind) {
        let kept = self.kept(agent);
        read.into_iter().for_each(|name| kept.marks.add_read(name));
        outside.into_iter().for_each(|name| kept.marks.add_outside(name));
        kept.unsaid |= kind != Kind::Said;
    }

    /// Whether all that `agent` has read may be said elsewhere than on this screen. Not of an agent
    /// nothing is kept of (never begun, or let go to make room), and not where a list is full.
    pub fn may_leave(&self, agent: &str) -> bool {
        self.by_agent.get(agent).is_some_and(|k| !k.unsaid && !k.marks.full())
    }

    /// `agent`'s record, which begins here if there was none.
    fn kept(&mut self, agent: &str) -> &mut Kept {
        if !self.by_agent.contains_key(agent) {
            self.order.push_back(agent.to_string());
            while self.order.len() > AGENTS_KEPT {
                if let Some(old) = self.order.pop_front() {
                    self.by_agent.remove(&old);
                }
            }
        }
        self.by_agent.entry(agent.to_string()).or_default()
    }

    /// From here on what `agent` reads is kept: with no record, [`Held::may_leave`] says no.
    pub fn begin(&mut self, agent: &str) {
        self.kept(agent);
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
        held.add("pi:c-1", &marks(&[], &["web_fetch"]));
        held.add("pi:c-2", &marks(&["os_describe"], &[]));
        assert_eq!(held.of("pi:c-1"), marks(&[], &["web_fetch"]));
        assert_eq!(held.of("pi:c-2"), marks(&["os_describe"], &[]));
        assert!(held.of("pi:c-3").is_empty(), "an agent nobody marked holds nothing");
    }

    #[test]
    fn the_oldest_agent_is_let_go_first() {
        let mut held = Held::default();
        for i in 0..(AGENTS_KEPT + 3) {
            held.add(&format!("pi:c-{i}"), &marks(&["calendar.list"], &[]));
        }
        assert!(held.of("pi:c-0").is_empty() && !held.of(&format!("pi:c-{}", AGENTS_KEPT + 2)).is_empty());
        assert!(!held.may_leave("pi:c-0") && held.may_leave(&format!("pi:c-{}", AGENTS_KEPT + 2)), "what nothing is known of stays here");
    }

    #[test]
    fn what_was_read_leaves_only_when_all_of_it_is_known_and_said() {
        let mut held = Held::default();
        assert!(!held.may_leave("mind:c-1"), "nobody began a record");
        held.begin("mind:c-1");
        assert!(held.may_leave("mind:c-1"), "nothing was read");
        held.note("mind:c-1", Some("calendar.events_between"), Some("calendar.events_between"), Kind::Said);
        held.note("mind:c-1", Some("os_describe"), Some("os_describe"), Kind::Said);
        assert!(held.may_leave("mind:c-1"), "a look at the weather");
        for more in [marks(&["email.search"], &[]), marks(&["a_tool_of_tomorrow"], &[]), marks(&[], &["browser.read"]), marks(&["os_describe"], &[])] {
            let mut other = Held::default();
            other.begin("mind:c-2");
            other.add("mind:c-2", &more);
            other.note("mind:c-2", Some("calendar.list"), None, Kind::Said);
            assert!(!other.may_leave("mind:c-2"), "{more:?}, for good");
        }
        held.note("mind:c-1", Some("os_describe"), None, Kind::WholeChat);
        assert!(!held.may_leave("mind:c-1"), "the same name, and another app");
        let mut full = Held::default();
        full.begin("mind:c-3");
        (0..KEPT).for_each(|i| full.note("mind:c-3", Some(&format!("notes.read_{i}")), None, Kind::Said));
        assert!(!full.may_leave("mind:c-3"), "what came after the last name kept is not known");
    }
}
