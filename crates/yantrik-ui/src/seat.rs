//! Where a conversation keeps its two marks, and how a hand-over copies them (#2049, web 3a).
//!
//! A hand-over carries **both** marks, `read` and `outside`, copied by the shell from the sender to the receiver before the
//! receiver's first word: `new_agent`, `send_to_agent`, `hand_off`, and another mind chosen in the same chat. They come back with
//! the answer (`read_agent`, a `hand_off` that waited). Today's cards on a hand-over stay; this only adds. The numbers of a
//! search, the pages kept, the free pages and an Allow are another record (`web_turn`, `approvals`) and never travel: nothing here
//! can name them.

use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::agents::AgentId;
use crate::marks_held::{Held, Marks};
use crate::{conversation_allow, taint_scope};

/// A conversation, by where the shell keeps what it has read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seat {
    /// The person's chat with this harness: its Lens scope.
    Lens(String),
    /// A gateway's turn, by its key.
    Turn(String),
    /// An agent of its own (a sub-agent, a role), by its id.
    Agent(String),
    /// A caller the shell cannot place: nothing is kept for it, and nothing is copied from it.
    Nowhere,
}

fn held() -> MutexGuard<'static, Held> {
    static HELD: OnceLock<Mutex<Held>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(Held::default())).lock().unwrap_or_else(|e| e.into_inner())
}

impl Seat {
    /// The conversation of `me`, an agent the shell believes. `<harness>:main` is the Lens's chat whoever asks; a gateway has a
    /// conversation only for the call being dispatched now (its open turn), so for anyone else it is nowhere.
    pub fn of_agent(me: &AgentId) -> Seat {
        match me.conversation() {
            AgentId::MAIN => Seat::Lens(me.harness().to_string()),
            AgentId::GATEWAY => match crate::control_agent_terminal::calling_agent() {
                Some(Ok(calling)) if &calling == me => match conversation_allow::outside_of_caller() {
                    conversation_allow::Outside::Lens(harness) => Seat::Lens(harness),
                    conversation_allow::Outside::Turn(key) => Seat::Turn(key),
                    conversation_allow::Outside::Nowhere => Seat::Nowhere,
                },
                _ => Seat::Nowhere,
            },
            _ => Seat::Agent(me.0.clone()),
        }
    }

    /// The conversation of the one a hand-over is for: an agent of its own, whatever its id says.
    pub fn receiver(agent: &AgentId) -> Seat {
        Seat::Agent(agent.0.clone())
    }

    /// What this conversation holds now.
    pub fn marks(&self) -> Marks {
        match self {
            Seat::Lens(harness) => {
                conversation_allow::fold_turns(harness);
                let scope = taint_scope::current(harness);
                Marks { read: scope.read, outside: scope.outside }
            }
            Seat::Turn(key) => {
                let scope = conversation_allow::turn_scope(key);
                Marks { read: scope.read, outside: scope.outside }
            }
            Seat::Agent(id) => held().of(id),
            Seat::Nowhere => Marks::default(),
        }
    }

    /// Add `more` to what this conversation holds. Only ever adds.
    pub fn add(&self, more: &Marks) {
        match self {
            Seat::Lens(harness) => {
                conversation_allow::fold_turns(harness);
                more.read.iter().for_each(|r| drop(taint_scope::mark(harness, r)));
                more.outside.iter().for_each(|o| drop(taint_scope::mark_outside(harness, o)));
            }
            Seat::Turn(key) => {
                more.read.iter().for_each(|r| drop(conversation_allow::turn_mark(key, r)));
                more.outside.iter().for_each(|o| drop(conversation_allow::turn_mark_outside(key, o)));
            }
            Seat::Agent(id) => {
                held().with(id, |m| m.add_all(more));
            }
            Seat::Nowhere => {}
        }
    }
}

/// The sender's marks, copied to the receiver. Called before the receiver's first word.
pub fn carry(from: &Seat, to: &Seat) {
    if from != to {
        to.add(&from.marks());
    }
}

/// The person chose another mind to answer in the same chat: it takes over the conversation with what the one before it had
/// read and taken in, before its first word.
pub fn between_minds(from: &str, to: &str) {
    if from != to && !from.is_empty() {
        carry(&Seat::Lens(from.to_string()), &Seat::Lens(to.to_string()));
    }
}

/// An agent of its own marked something (its bridge told the shell): the shell keeps it, for what is carried from it and back.
pub fn note_own(agent: &AgentId, read: Option<&str>, outside: Option<&str>) {
    if read.is_none() && outside.is_none() {
        return;
    }
    held().with(&agent.0, |m| {
        read.into_iter().for_each(|r| m.add_read(r));
        outside.into_iter().for_each(|o| m.add_outside(o));
    });
}

/// What the shell tells the bridge of an agent of its own: the marks a hand-over gave it, and what it has marked itself.
pub fn inherited(agent: &AgentId) -> serde_json::Value {
    let marks = Seat::receiver(agent).marks();
    serde_json::json!({ "read": marks.read, "outside": marks.outside })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str) -> AgentId {
        AgentId(id.to_string())
    }

    /// A hand-over copies both marks to an agent of its own before its first word, and what it marks itself comes back.
    #[test]
    fn a_hand_over_carries_both_marks_to_the_receiver_and_back() {
        let sender = Seat::Agent("seat-test:c-sender".into());
        sender.add(&Marks { read: vec!["os_describe".into()], outside: vec!["os_describe".into(), "browser.read".into()] });
        let receiver = Seat::receiver(&agent("seat-test:c-receiver"));
        assert!(receiver.marks().is_empty(), "it starts with nothing of its own");
        carry(&sender, &receiver);
        assert_eq!(receiver.marks(), sender.marks(), "both lists, before its first word");
        note_own(&agent("seat-test:c-receiver"), Some("email.search"), Some("email.search"));
        carry(&receiver, &sender);
        let back = sender.marks();
        assert!(back.read.contains(&"email.search".to_string()) && back.outside.contains(&"email.search".to_string()), "{back:?}");
        assert!(sender.marks().read.contains(&"os_describe".to_string()), "nothing is taken away");
    }

    #[test]
    fn what_the_bridge_is_told_is_both_lists() {
        note_own(&agent("seat-test:c-told"), Some("os_describe"), None);
        note_own(&agent("seat-test:c-told"), None, Some("web_fetch"));
        assert_eq!(inherited(&agent("seat-test:c-told")), serde_json::json!({ "read": ["os_describe"], "outside": ["web_fetch"] }));
        assert_eq!(inherited(&agent("seat-test:c-none")), serde_json::json!({ "read": [], "outside": [] }));
    }

    /// Nowhere is nothing: a caller the shell cannot place gives nothing and keeps nothing.
    #[test]
    fn a_caller_nobody_can_place_carries_nothing() {
        let receiver = Seat::receiver(&agent("seat-test:c-nowhere"));
        carry(&Seat::Nowhere, &receiver);
        assert!(receiver.marks().is_empty());
        Seat::Nowhere.add(&Marks { read: vec!["x".into()], outside: vec![] });
        assert!(Seat::Nowhere.marks().is_empty());
    }

    /// The person chose another mind in the same chat: it holds what the one before it held, both lists.
    #[test]
    fn another_mind_in_the_same_chat_takes_over_both_marks() {
        let (from, to) = ("seat-test-from", "seat-test-to");
        Seat::Lens(from.into()).add(&Marks { read: vec!["os_describe".into()], outside: vec!["web_fetch".into()] });
        between_minds(from, to);
        let got = Seat::Lens(to.into()).marks();
        assert!(got.read.contains(&"os_describe".to_string()) && got.outside.contains(&"web_fetch".to_string()), "{got:?}");
    }
}

/// Every door a hand-over goes through copies the marks: a scan, as the wiring is where this is lost.
#[cfg(test)]
mod wiring_tests {
    #[test]
    fn every_hand_over_and_the_mind_choice_go_through_the_seat() {
        let code = |src: &'static str| src.split("#[cfg(test)]").next().unwrap();
        let agents = code(include_str!("control_agents.rs"));
        assert!(agents.contains("launch::start_with(host, &mind, task, parent, how)") && agents.contains("before_first_turn: Some(&carry)"), "new_agent");
        assert!(agents.contains("seat::carry(&seat_of(caller), &Seat::receiver(target))"), "send_to_agent");
        assert!(agents.contains("seat::carry(&from, &Seat::receiver(agent));\n        reaches::hold("), "hand_off, for a recipe's agent too");
        assert!(agents.contains("seat::carry(&Seat::receiver(target), &back_to)"), "read_agent: the answer brings the marks back");
        assert!(agents.contains("seat::carry(&Seat::receiver(&handed.agent), &back_to)"), "a hand_off that waited brings them back");
        // The whole file: it has a `#[cfg(test)]` before these two functions, so a cut there would not see them.
        let harness = include_str!("wire/harness.rs");
        assert_eq!(harness.matches("crate::seat::between_minds(").count(), 2, "the person's choice and the preferred mind coming back");
    }
}
