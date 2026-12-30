//! Press evidence is not a speech-confidence flag or a reusable approval.
//! Only a live request can confer a press. Lost evidence tightens the rule.
use std::collections::HashMap;
use yantrik_ipc_contracts::action_kind::ActionKind;
use yantrik_talk::{Effect, Origin};

pub(crate) fn needs_card(origin: Origin, kind: Option<ActionKind>) -> bool {
    origin.requires_press(match kind {
        Some(ActionKind::Read) => Effect::Read,
        Some(ActionKind::Make | ActionKind::Change) => Effect::Change,
        Some(ActionKind::Delete) => Effect::Delete,
        Some(ActionKind::Send) => Effect::Send,
        None => Effect::Unknown,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Agent(String),
    Run(String),
}

// A helper can keep working after its parent has moved on. Once a stricter
// request has reached it, never infer a press from the parent's current turn.
#[derive(Default)]
struct Delegations(HashMap<Key, Origin>);

impl Delegations {
    fn get(&self, key: &Key) -> Origin {
        self.0.get(key).copied().unwrap_or_default()
    }

    fn deliver(&mut self, key: Key, mark: Origin) {
        // On saturation withhold new press evidence. Never evict a stricter
        // entry and then promote it on the next delivery.
        if self.0.len() >= 4096 && !self.0.contains_key(&key) {
            return;
        }
        self.0
            .entry(key)
            .and_modify(|old| *old = old.inherit(mark))
            .or_insert(mark);
    }
}

use crate::agents::AgentId;
use crate::seat::Seat;
use std::sync::{Mutex, OnceLock};

fn with_marks<T>(f: impl FnOnce(&mut Delegations) -> T) -> T {
    static MARKS: OnceLock<Mutex<Delegations>> = OnceLock::new();
    let mut marks = MARKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    f(&mut marks)
}

fn destination(seat: &Seat) -> Option<Key> {
    match seat {
        Seat::Agent(agent) => Some(Key::Agent(agent.clone())),
        Seat::Run(run) => Some(Key::Run(run.clone())),
        _ => None,
    }
}

fn mark_of(seat: &Seat) -> Origin {
    match seat {
        Seat::Lens(harness) => {
            let agent = AgentId::new(harness, AgentId::MAIN);
            crate::turn_now::origin_for(&agent.0).unwrap_or_default()
        }
        _ => destination(seat)
            .map(|key| with_marks(|m| m.get(&key)))
            .unwrap_or_default(),
    }
}

/// Snapshot at hand-off, not when the helper eventually asks. Never copy a
/// helper's authority back to the person's next turn or to another Mind.
pub(crate) fn carry(from: &Seat, to: &Seat) {
    if let Some(key) = destination(to) {
        let origin = mark_of(from);
        with_marks(|m| m.deliver(key, origin));
    }
}

/// A gateway may speak for several helpers through the same verified token.
/// Each possible sender can tighten the rule, none can relax it.
pub(crate) fn for_agent(agent: &AgentId) -> Origin {
    if agent.conversation() != AgentId::GATEWAY {
        return mark_of(&Seat::of_agent(agent));
    }
    // The socket's caller may be the app looking up a digest. Use the
    // shell's host rows for this agent, never that app's thread-local caller.
    let main = AgentId::new(agent.harness(), AgentId::MAIN);
    let mut origin = crate::turn_now::origin_for(&main.0);
    for helper in crate::seat::open_helpers(agent.harness()) {
        let mark = mark_of(&Seat::receiver(&helper));
        origin = Some(origin.map_or(mark, |parent| parent.inherit(mark)));
    }
    origin.unwrap_or_default()
}

pub(crate) fn heard(agent: &AgentId) -> bool {
    for_agent(agent) == Origin::Heard
}

pub(crate) fn require_once(
    decision: crate::mind_mode::Decision,
    heard: bool,
) -> crate::mind_mode::Decision {
    use crate::mind_mode::Decision;
    match decision {
        Decision::Run { .. } if heard => Decision::Ask,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_turn_and_its_helper_ask_once_even_when_bypass_would_run() {
        use crate::{mind_mode::Decision, turn_now, turn_source};
        let _guard = turn_now::serial();
        let id = AgentId::new("test-talk-origin", AgentId::MAIN);
        let helper = AgentId::new(id.harness(), "c-late");
        let ask = |agent: &AgentId, kind| {
            let required = needs_card(for_agent(agent), Some(kind));
            matches!(
                require_once(Decision::Run { unasked: true }, required),
                Decision::Ask
            )
        };
        let begin = || turn_now::begin(&id.0, id.harness());
        turn_source::spoken(begin);
        for kind in [ActionKind::Change, ActionKind::Delete, ActionKind::Send] {
            assert!(ask(&id, kind));
        }
        assert!(!ask(&id, ActionKind::Read));
        crate::seat::carry(&Seat::of_agent(&id), &Seat::receiver(&helper));
        turn_now::end(&id.0);
        turn_source::from_the_composer(begin);
        for kind in [ActionKind::Change, ActionKind::Delete, ActionKind::Send] {
            assert!(!ask(&id, kind));
            assert!(ask(&helper, kind));
        }
        turn_source::spoken(|| turn_now::join_request(&id.0));
        turn_source::from_the_composer(|| turn_now::join_request(&id.0));
        assert!(ask(&id, ActionKind::Send));
        turn_now::end(&id.0);
        assert!(ask(&id, ActionKind::Send));
        assert!(matches!(
            require_once(Decision::Refuse { why: "plan".into() }, true),
            Decision::Refuse { .. }
        ));
    }

    #[test]
    fn bypass_is_not_a_press_and_reads_are_unchanged() {
        use ActionKind::*;
        for kind in [Some(Send), Some(Delete), Some(Change), Some(Make), None] {
            assert!(needs_card(Origin::Heard, kind));
            assert!(!needs_card(Origin::Pressed, kind));
        }
        assert!(!needs_card(Origin::Heard, Some(Read)));
        assert!(needs_card(Origin::default(), Some(Change)));
    }

    #[test]
    fn a_delayed_helper_cannot_borrow_a_later_press() {
        let mut marks = Delegations::default();
        let agent = Key::Agent("first".into());
        let run = Key::Run("first".into());
        marks.deliver(agent.clone(), Origin::Heard);
        marks.deliver(run.clone(), Origin::Pressed);
        assert_eq!(marks.get(&run), Origin::Pressed);
        marks.deliver(run.clone(), marks.get(&agent));
        marks.deliver(agent.clone(), Origin::Pressed);
        assert_eq!(marks.get(&agent), Origin::Heard);
        assert_eq!(marks.get(&run), Origin::Heard);
        assert_eq!(marks.get(&Key::Agent("missing".into())), Origin::Heard);
    }
}
