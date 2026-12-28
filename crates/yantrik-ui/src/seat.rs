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
    /// A run of a recipe, by its id: what its agents have read and taken in, one after the other, so that the next step has it. The
    /// person may have started the run (no agent sent it), and the first agent's answer goes into the next step (#2049).
    Run(String),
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
            Seat::Run(id) => held().of(&run_key(id)),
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
            Seat::Run(id) => {
                held().with(&run_key(id), |m| m.add_all(more));
            }
            Seat::Nowhere => {}
        }
    }
}

/// A run's record is kept beside the agents', under a name no agent has (an agent's id is `<mind>:<conversation>`).
fn run_key(run: &str) -> String {
    format!("run {run}")
}

/// Who an agent of a recipe's run takes the marks from before its first word: the run, which holds what the agents before it gave
/// back, and first what the one that asked for the run had (a run the person started has no such one).
pub fn into_run(run: &str, asked_by: Option<&AgentId>) -> Seat {
    let run = Seat::Run(run.to_string());
    if let Some(asked) = asked_by {
        carry(&Seat::of_agent(asked), &run);
    }
    run
}

/// The sender's marks, copied to the receiver. Called before the receiver's first word.
pub fn carry(from: &Seat, to: &Seat) {
    if from != to {
        to.add(&from.marks());
    }
}

/// The agents of `harness` of their own (`<harness>:c-…`) among `rows` (an agent, whether a turn of it is open) that are at work.
fn working_among(harness: &str, rows: impl IntoIterator<Item = (AgentId, bool)>) -> Vec<AgentId> {
    rows.into_iter()
        .filter(|(id, open)| *open && id.harness() == harness && id.conversation() != AgentId::MAIN && id.conversation() != AgentId::GATEWAY)
        .map(|(id, _)| id)
        .collect()
}

/// The agents of `harness` of their own with a turn open now. A gateway's one bridge calls as `<harness>:gateway` for every one of
/// them, so a call cannot be told apart from theirs by its token: these are the turns it may be answering (#2049).
pub fn open_helpers(harness: &str) -> Vec<AgentId> {
    crate::agents::store().read(|s| working_among(harness, s.agents().iter().map(|a| (a.meta.id.clone(), a.open_turn().is_some()))))
}

/// A gateway's call in a turn of its own (`turn`): it may be answering any of `helpers`, and the shell cannot say which, so the turn
/// holds the marks of all of them together, before its answer says what it holds. A call in the person's chat has the Lens's scope,
/// which is not a helper's, and takes nothing.
pub fn take_from_helpers(turn: &Seat, helpers: &[AgentId]) {
    if matches!(turn, Seat::Turn(_)) {
        helpers.iter().for_each(|h| carry(&Seat::receiver(h), turn));
    }
}

/// What a gateway's call in a turn of its own has marked comes back to every helper it may be answering for.
pub fn give_to_helpers(turn: &Seat, helpers: &[AgentId]) {
    if matches!(turn, Seat::Turn(_)) {
        helpers.iter().for_each(|h| carry(turn, &Seat::receiver(h)));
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

    /// A run the person started has no sender: every agent of it takes the marks of the run before its first word and gives its own
    /// back, so the second agent has what the first read.
    #[test]
    fn the_agents_of_one_run_hand_each_other_their_marks_and_another_run_hears_none() {
        let run = into_run("seat-test-run-1", None);
        let (first, second) = (Seat::receiver(&agent("seat-test:c-run-a")), Seat::receiver(&agent("seat-test:c-run-b")));
        carry(&run, &first);
        assert!(first.marks().is_empty(), "the first agent starts with nothing: nobody read anything");
        note_own(&agent("seat-test:c-run-a"), Some("email.search"), Some("email.search"));
        carry(&first, &run);
        carry(&run, &second);
        let got = second.marks();
        assert!(got.read.contains(&"email.search".to_string()) && got.outside.contains(&"email.search".to_string()), "{got:?}");
        let other = Seat::receiver(&agent("seat-test:c-run-c"));
        carry(&into_run("seat-test-run-2", None), &other);
        assert!(other.marks().is_empty(), "a run has a record of its own");
    }

    /// Hermes as a helper: its one bridge calls as `hermes:gateway`, so the marks under `hermes:c-…` reach it through the turn it
    /// answers, and what it marks comes back to the helper. A helper with no turn open is not asked; another harness's never is.
    #[test]
    fn a_gateway_bridge_hears_a_helpers_marks_in_its_turn_and_hands_its_own_back() {
        let rows = vec![
            (agent("hermes:c-open"), true),
            (agent("hermes:c-closed"), false),
            (agent("pi:c-other"), true),
            (agent("hermes:main"), true),
            (agent("hermes:gateway"), true),
        ];
        let helpers = working_among("hermes", rows);
        assert_eq!(helpers, vec![agent("hermes:c-open")], "only a helper of this harness with a turn open");
        let (open, closed) = (Seat::receiver(&agent("hermes:c-open")), Seat::receiver(&agent("hermes:c-closed")));
        open.add(&Marks { read: vec!["email.search".into()], outside: vec!["email.search".into()] });
        let turn = Seat::Turn("seat-test:gateway@turn-1-1".into());
        take_from_helpers(&turn, &helpers);
        let got = turn.marks();
        assert!(got.read.contains(&"email.search".to_string()) && got.outside.contains(&"email.search".to_string()), "told to it: {got:?}");
        turn.add(&Marks { read: vec!["os_describe".into()], outside: vec!["web_fetch".into()] });
        give_to_helpers(&turn, &helpers);
        let back = open.marks();
        assert!(back.read.contains(&"os_describe".to_string()) && back.outside.contains(&"web_fetch".to_string()), "its own come back: {back:?}");
        assert!(closed.marks().is_empty(), "a helper that is not at work is told nothing");
    }

    /// A call in the person's chat has the Lens's scope: a helper's marks do not leak into it.
    #[test]
    fn a_gateway_call_in_the_persons_chat_takes_nothing_from_helpers() {
        let helper = Seat::receiver(&agent("seat-test:c-lens-helper"));
        helper.add(&Marks { read: vec!["email.search".into()], outside: vec![] });
        let lens = Seat::Lens("seat-test-lens-gateway".into());
        take_from_helpers(&lens, &[agent("seat-test:c-lens-helper")]);
        assert!(!lens.marks().read.contains(&"email.search".to_string()));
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
        assert!(agents.contains("seat::into_run(&run.id, parent)") && agents.contains("seat::carry(&Seat::receiver(agent), &Seat::Run(recipe_id.to_string()))"), "a recipe's run");
        assert!(agents.contains("seat::carry(&Seat::receiver(target), &back_to)"), "read_agent: the answer brings the marks back");
        assert!(agents.contains("seat::carry(&Seat::receiver(&handed.agent), &back_to)"), "a hand_off that waited brings them back");
        // The copy is where the hand-over's text is built (`wire/chat.rs`), at that moment, and not where the mind is chosen: a mind
        // still at work reads on between the two. The whole of each file, as a `#[cfg(test)]` stands before the code in `harness.rs`.
        let scope = include_str!("control_taint_scope.rs").split("#[cfg(test)]").next().unwrap();
        assert!(scope.contains("seat::take_from_helpers(") && scope.contains("seat::give_to_helpers("), "a gateway call in a turn of its own: the helpers' marks");
        let harness = include_str!("wire/harness.rs");
        assert_eq!(harness.matches("seat::between_minds(").count(), 0, "the choice of a mind copies nothing");
        let chat = include_str!("wire/chat.rs");
        assert!(chat.contains("crate::seat::between_minds(&handover.from_harness, &active)"), "the hand-over copies the marks where its text is built");
    }
}
