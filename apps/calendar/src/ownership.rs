//! Who created an event, and what that lets the creator do to it without asking anybody.
//!
//! The own-creation rule of issue #201, and nothing else. An unattended harness that puts
//! events on the calendar to test against could not take them off again: `delete_event` is
//! graded `sensitive` and its own description says the event is not recoverable, so every
//! delete raised an approval card nobody was there to answer. The door the issue chose is
//! that a requester may delete, at `standard`, the events it created ITSELF — so the store
//! records who created each event, and this module is the whole of what that record is worth.
//!
//! Pure on purpose. Both sides of the comparison are strings the machine established: the
//! creator is what the calendar service kept at creation, taken from the kernel's account of
//! the caller (its peer credentials walked to the program a person would recognise) or from
//! the agent an agent token belongs to; the caller is the same question asked of the request
//! now. Neither side is ever something the request claims — a caller cannot say who it is,
//! only be recognised — and the tests for the rule are a table over strings, with no socket,
//! no `/proc` and no desktop in them.

/// How an agent's identity is spelled in the record: `agent <mind>:<conversation>`, from the
/// reach the shell publishes for its token. The prefix keeps the two kinds of identity apart —
/// a program's name is kept out of that spelling where it is made (`peer_identity::Program::name`,
/// #1636), so no program can render as an agent — and one spelling is written down here so the side that records and the side that
/// compares cannot drift.
pub fn agent_identity(agent: &str) -> String {
    yantrik_ipc_transport::identity::Identity::agent(agent).render()
}

/// May this caller take this event off the calendar without a person being asked?
///
/// Programs are told apart by name, so two programs with one name are one owner: this rule is a
/// courtesy and an attribution guard, not a boundary.
///
/// One rule: the event is on record as created by exactly the identity this caller was
/// verified to be. Everything else — somebody else's event, an event created before the
/// record existed, a caller nothing could identify, an event with no creator on file — is
/// `false`, and stays with `delete_event`, which is graded `sensitive` and asks.
///
/// The comparison is exact and both sides must be there. Two blanks are not the same
/// somebody: an event stored with an empty record and a caller the machine could not name
/// must not fall into each other's arms, which is what an `==` on the raw strings would do.
pub fn may_delete_unasked(creator: Option<&str>, caller: Option<&str>) -> bool {
    may_change_unasked(creator, caller)
}

/// May this caller change this event without a person being asked?
///
/// The same rule as the delete, because it is the same question (#332): `update_event` could
/// rewrite any event on the calendar — the person's own, a Google-synced one — as easily as
/// one the caller made, so editing anybody else's is `sensitive` and shows the person a card,
/// while `update_own_event` stays `standard` for the events this very caller created. One
/// comparison, written once, and both verbs key off it: a maker that may take its event off
/// unasked may also move it.
pub fn may_change_unasked(creator: Option<&str>, caller: Option<&str>) -> bool {
    match (creator, caller) {
        (Some(creator), Some(caller)) => !creator.trim().is_empty() && creator == caller,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ipc_transport::identity::is_agent_identity;
    use yantrik_ipc_transport::peer_identity::{choose, ProcessFacts};

    /// What the machine files a calling process under, for a process whose own name is `name`.
    fn filed_as(name: &str) -> String {
        let one = ProcessFacts { pid: 4242, exe: format!("/home/p/{name}"), short_cmdline: name.to_string(), started: 1 };
        choose(vec![one]).name()
    }

    /// #1636: a program whose file name imitates an agent identity is not that agent — not for the
    /// ownership rule, not as a mind — while the real agent is and does.
    #[test]
    fn a_program_named_like_an_agent_is_not_that_agent() {
        let made_by_agent = agent_identity("mind:7");
        for imitation in ["agent mind:7", "Agent mind:7", "agent\u{a0}mind:7"] {
            let caller = filed_as(imitation);
            assert_ne!(caller, made_by_agent, "{imitation:?}");
            assert!(!is_agent_identity(&caller), "{imitation:?} is shown as a program: {caller:?}");
            assert!(!may_delete_unasked(Some(&made_by_agent), Some(&caller)), "{imitation:?}: no unasked delete");
            assert!(!may_change_unasked(Some(&made_by_agent), Some(&caller)), "{imitation:?}: no unasked change");
        }
        assert!(is_agent_identity(&made_by_agent));
        assert!(may_delete_unasked(Some(&made_by_agent), Some(&agent_identity("mind:7"))));
        // An ordinary program is filed exactly as before and owns what it made.
        assert_eq!(filed_as("forge.py"), "forge.py");
        assert!(may_delete_unasked(Some("forge.py"), Some(&filed_as("forge.py"))));
    }

    /// A stored creator that only looks like an agent is read as a program, never as a mind.
    #[test]
    fn a_stored_creator_that_only_looks_like_an_agent_is_not_one() {
        for stored in ["agent mind", "agent mind:7 x", "AGENT mind:7"] {
            assert!(!is_agent_identity(stored), "{stored:?}");
        }
    }
}
