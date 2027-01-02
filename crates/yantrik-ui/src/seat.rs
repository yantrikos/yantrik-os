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
use crate::{conversation_allow, gateway_turn, taint_scope};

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
                Some(Ok(calling)) if &calling == me => Seat::of_outside(conversation_allow::outside_of_caller()),
                _ => Seat::Nowhere,
            },
            _ => Seat::Agent(me.0.clone()),
        }
    }

    /// The seat of a conversation the shell has named by where it keeps what it took in from outside.
    pub fn of_outside(outside: conversation_allow::Outside) -> Seat {
        match outside {
            conversation_allow::Outside::Lens(harness) => Seat::Lens(harness),
            conversation_allow::Outside::Turn(key) => Seat::Turn(key),
            conversation_allow::Outside::Nowhere => Seat::Nowhere,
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
            Seat::Agent(id) => held().add(id, more),
            Seat::Run(id) => held().add(&run_key(id), more),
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

/// The argument by which the bridge tells a hand-over the marks it could not tell the shell (`yos-mcp`, `with_lost_marks`): a JSON
/// text, `{"read": [names], "outside": [names]}`.
pub const LOST_ARG: &str = "marks_lost";

/// The marks a hand-over's call says the bridge could not tell the shell (#2049): names only, and none when it says none or says
/// something that does not read.
pub fn lost_in(args: &serde_json::Value) -> Marks {
    let given = args.get(LOST_ARG).and_then(|v| match v {
        serde_json::Value::String(text) => serde_json::from_str::<serde_json::Value>(text).ok(),
        other => Some(other.clone()),
    });
    let names = |list: &str| -> Vec<String> {
        given.as_ref().and_then(|g| g.get(list)).and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    let mut lost = Marks::default();
    names("read").iter().for_each(|n| lost.add_read(n));
    names("outside").iter().for_each(|n| lost.add_outside(n));
    lost
}

/// A hand-over's call says what its bridge could not tell the shell: the sender holds it from now, before the receiver's first word
/// (the copy that follows takes it), and nothing waits for an answer to a mark written again.
pub fn tell_lost(from: &Seat, args: &serde_json::Value) {
    from.add(&lost_in(args));
}

/// The sender's marks, copied to the receiver. Called before the receiver's first word.
pub fn carry(from: &Seat, to: &Seat) {
    if from != to {
        to.add(&from.marks());
    }
}

/// The agents of `harness` of their own with a turn open now, by the host's rows. A gateway's one bridge calls as
/// `<harness>:gateway` for every one of them, so a call cannot be told apart from theirs by its token: these are the turns it may
/// be answering (#2049). With no host yet there are none.
pub fn open_helpers(harness: &str) -> Vec<AgentId> {
    crate::wire::harness::host().map(|host| gateway_turn::helpers_in(harness, &host.agents())).unwrap_or_default()
}

/// A gateway's call (`turn`: the turn of a helper or of main that is not the person's, or the person's chat) may be answering any of
/// `helpers`, and the shell cannot say which, so the conversation holds the marks of all of them together, before its answer says
/// what it holds. That is so when the chat is open too: a helper at work beside the person's chat is told what the chat has read.
pub fn take_from_helpers(turn: &Seat, helpers: &[AgentId]) {
    if matches!(turn, Seat::Turn(_) | Seat::Lens(_)) {
        helpers.iter().for_each(|h| carry(&Seat::receiver(h), turn));
    }
}

/// What a gateway's call in a turn of its own has marked comes back to every helper it may be answering for.
pub fn give_to_helpers(turn: &Seat, helpers: &[AgentId]) {
    if matches!(turn, Seat::Turn(_) | Seat::Lens(_)) {
        helpers.iter().for_each(|h| carry(turn, &Seat::receiver(h)));
    }
}

/// The person chose another mind to answer in the same chat: it takes over the conversation with what the one before it had
/// read and taken in, before its first word. Where the mind it comes from does not say that it marks what it recalls (the old engine, the
/// companion, any mind of no marks) answered in it, the chat it lands in is unmarked too: on the screen, until New chat (the scope
/// holds it, `taint_scope::note_unmarked`, noted when that mind began to answer).
pub fn between_minds(from: &str, to: &str) {
    if from != to && !from.is_empty() {
        carry(&Seat::Lens(from.to_string()), &Seat::Lens(to.to_string()));
        if taint_scope::current(from).unmarked {
            taint_scope::note_unmarked(to);
        }
    }
}

/// An agent of its own marked something (its bridge told the shell): the shell keeps it, for what is carried from it and back.
/// `kind`: what that read was, decided where it was read.
pub fn note_own(agent: &AgentId, read: Option<&str>, outside: Option<&str>, kind: yantrik_aloud::Kind) {
    if read.is_some() || outside.is_some() {
        held().note(&agent.0, read, outside, kind);
    }
}

/// The chat of `agent` begins, with nothing read: from here on [`may_leave`] can say yes.
pub fn begin_own(agent: &AgentId) {
    held().begin(&agent.0);
}

/// Whether all that `agent` has read may go where others can read it: the person's phone (#2211).
pub fn may_leave(agent: &AgentId) -> bool {
    held().may_leave(&agent.0)
}

/// What the shell tells the bridge of an agent of its own: the marks a hand-over gave it, and what it has marked itself.
pub fn inherited(agent: &AgentId) -> serde_json::Value {
    let marks = Seat::receiver(agent).marks();
    serde_json::json!({ "read": marks.read, "outside": marks.outside })
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_aloud::Kind::{Said, WholeChat};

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
        note_own(&agent("seat-test:c-receiver"), Some("email.search"), Some("email.search"), WholeChat);
        carry(&receiver, &sender);
        let back = sender.marks();
        assert!(back.read.contains(&"email.search".to_string()) && back.outside.contains(&"email.search".to_string()), "{back:?}");
        assert!(sender.marks().read.contains(&"os_describe".to_string()), "nothing is taken away");
    }

    #[test]
    fn what_the_bridge_is_told_is_both_lists() {
        note_own(&agent("seat-test:c-told"), Some("os_describe"), None, WholeChat);
        note_own(&agent("seat-test:c-told"), None, Some("web_fetch"), Said);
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
        note_own(&agent("seat-test:c-run-a"), Some("email.search"), Some("email.search"), WholeChat);
        carry(&first, &run);
        carry(&run, &second);
        let got = second.marks();
        assert!(got.read.contains(&"email.search".to_string()) && got.outside.contains(&"email.search".to_string()), "{got:?}");
        let other = Seat::receiver(&agent("seat-test:c-run-c"));
        carry(&into_run("seat-test-run-2", None), &other);
        assert!(other.marks().is_empty(), "a run has a record of its own");
    }

    /// The seat a gateway's call has, and the helpers it may be answering, from the host's rows as they are: what `own` does with the
    /// rows of `wire::harness::host()` (#2049).
    fn gateway_call(harness: &str, rows: &[yantrik_harness::AgentEntry]) -> (Seat, Vec<AgentId>) {
        let key = conversation_allow::active_turn_in(harness, rows, || format!("{harness}-scope"));
        let seat = key.map_or(Seat::Nowhere, |key| Seat::of_outside(conversation_allow::outside_of(&key)));
        (seat, gateway_turn::helpers_in(harness, rows))
    }

    fn holds(seat: &Seat, name: &str) -> bool {
        let marks = seat.marks();
        marks.read.contains(&name.to_string()) && marks.outside.contains(&name.to_string())
    }

    fn marked(helper: &str, name: &str) -> Seat {
        let seat = Seat::receiver(&agent(helper));
        seat.add(&Marks { read: vec![name.into()], outside: vec![name.into()] });
        seat
    }

    /// Hermes as a helper, main idle (the real case): the row of main says nothing is open, and the call is still placed, by the
    /// row of the helper at work. Its marks are told to the call, and what the call marks comes back to it; a helper that is idle is
    /// told nothing, and another harness's never is.
    #[test]
    fn main_idle_with_one_helper_at_work_the_bridge_hears_its_marks_and_hands_its_own_back() {
        use gateway_turn::tests::{idle, working};
        let h = "seat-hm1";
        let rows = [idle(&format!("{h}:main")), working(&format!("{h}:c-open"), 500), idle(&format!("{h}:c-closed")), working("seat-other:c-open", 500)];
        let (turn, helpers) = gateway_call(h, &rows);
        assert!(matches!(turn, Seat::Turn(_)), "a seat, not nowhere: {turn:?}");
        let (open, closed) = (marked(&format!("{h}:c-open"), "email.search"), Seat::receiver(&agent(&format!("{h}:c-closed"))));
        take_from_helpers(&turn, &helpers);
        assert!(holds(&turn, "email.search"), "told to it: {:?}", turn.marks());
        turn.add(&Marks { read: vec!["os_describe".into()], outside: vec!["web_fetch".into()] });
        give_to_helpers(&turn, &helpers);
        let back = open.marks();
        assert!(back.read.contains(&"os_describe".to_string()) && back.outside.contains(&"web_fetch".to_string()), "its own come back: {back:?}");
        assert!(closed.marks().is_empty(), "a helper that is not at work is told nothing");
    }

    /// Main idle, two helpers at work: the call holds both their marks together, and its own go back to both.
    #[test]
    fn main_idle_with_two_helpers_at_work_the_call_holds_both_their_marks() {
        use gateway_turn::tests::{idle, working};
        let h = "seat-hm2";
        let rows = [idle(&format!("{h}:main")), working(&format!("{h}:c-a"), 500), working(&format!("{h}:c-b"), 600)];
        let (turn, helpers) = gateway_call(h, &rows);
        assert_eq!(helpers.len(), 2);
        let (a, b) = (marked(&format!("{h}:c-a"), "email.search"), marked(&format!("{h}:c-b"), "notes.read_notes"));
        take_from_helpers(&turn, &helpers);
        assert!(holds(&turn, "email.search") && holds(&turn, "notes.read_notes"), "{:?}", turn.marks());
        turn.add(&Marks { read: vec!["os_describe".into()], outside: vec![] });
        give_to_helpers(&turn, &helpers);
        assert!(a.marks().read.contains(&"os_describe".to_string()) && b.marks().read.contains(&"os_describe".to_string()));
    }

    /// Main answering the person's chat with a helper at work: the call is the chat's (its Lens scope), and it takes the helper's
    /// marks as well; what the chat holds goes to the helper.
    #[test]
    fn main_in_the_chat_with_a_helper_at_work_the_call_takes_the_helpers_marks_too() {
        use gateway_turn::tests::working;
        let h = "seat-hm3";
        let rows = [working(&format!("{h}:main"), 400), working(&format!("{h}:c-a"), 500)];
        let (chat, helpers) = gateway_call(h, &rows);
        assert_eq!(chat, Seat::Lens(h.into()), "the person's chat, as before");
        let helper = marked(&format!("{h}:c-a"), "email.search");
        chat.add(&Marks { read: vec!["os_describe".into()], outside: vec![] });
        take_from_helpers(&chat, &helpers);
        assert!(holds(&chat, "email.search"), "the chat takes the helper's marks: {:?}", chat.marks());
        give_to_helpers(&chat, &helpers);
        assert!(helper.marks().read.contains(&"os_describe".to_string()), "and the helper the chat's: {:?}", helper.marks());
    }

    /// A call nobody can place (nothing open) takes and gives nothing.
    #[test]
    fn a_call_with_no_turn_open_is_nowhere_and_takes_nothing() {
        use gateway_turn::tests::idle;
        let h = "seat-hm4";
        let rows = [idle(&format!("{h}:main")), idle(&format!("{h}:c-a"))];
        let (turn, helpers) = gateway_call(h, &rows);
        marked(&format!("{h}:c-a"), "email.search");
        take_from_helpers(&turn, &helpers);
        assert_eq!((turn.clone(), turn.marks()), (Seat::Nowhere, Marks::default()));
    }

    /// The shell answered the bridge's mark too late (or not at all): the sender's record has nothing. The hand-over's own call says
    /// it, and the receiver has the mark before its first word.
    #[test]
    fn a_mark_the_shell_heard_too_late_is_the_receivers_from_the_hand_over_itself() {
        let sender = Seat::Agent("seat-test:c-lost-sender".into());
        assert!(sender.marks().is_empty(), "the shell never heard it");
        let said = serde_json::json!({ "read": ["notes.read_notes", "calendar.add_event"], "outside": ["notes.read_notes"] });
        let args = serde_json::json!({ "mind": "pi", "task": "t", LOST_ARG: said.to_string() });
        tell_lost(&sender, &args);
        let receiver = Seat::receiver(&agent("seat-test:c-lost-receiver"));
        carry(&sender, &receiver);
        let got = receiver.marks();
        assert_eq!(got.read, ["notes.read_notes", "calendar.add_event"], "{got:?}");
        assert_eq!(got.outside, ["notes.read_notes"], "the calendar's own mark is read, not outside text: {got:?}");
    }

    /// The call may say nothing, or something that does not read: nothing is added, and nothing is taken from what is held.
    #[test]
    fn a_hand_over_that_says_nothing_lost_adds_nothing() {
        let sender = Seat::Agent("seat-test:c-lost-none".into());
        sender.add(&Marks { read: vec!["os_describe".into()], outside: vec![] });
        for args in [serde_json::json!({}), serde_json::json!({ LOST_ARG: "not json" }), serde_json::json!({ LOST_ARG: 7 }), serde_json::json!({ LOST_ARG: "{\"read\": 3}" })] {
            tell_lost(&sender, &args);
        }
        assert_eq!(sender.marks(), Marks { read: vec!["os_describe".into()], outside: vec![] });
        let object = serde_json::json!({ LOST_ARG: { "read": ["a"], "outside": ["a"] } });
        assert_eq!(lost_in(&object), Marks { read: vec!["a".into()], outside: vec!["a".into()] }, "an object reads as well as its text");
        let many: Vec<String> = (0..500).map(|n| format!("m{n}")).collect();
        assert!(lost_in(&serde_json::json!({ LOST_ARG: { "read": many } })).read.len() <= 64, "a list is bounded");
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
        assert_eq!(agents.matches("seat::tell_lost(").count(), 3, "new_agent, send_to_agent and hand_off take what the bridge could not tell, before the copy");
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
