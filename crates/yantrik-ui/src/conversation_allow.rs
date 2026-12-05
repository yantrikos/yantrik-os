//! One answer per conversation, in plain Bypass (#1521).
//!
//! A conversation that has read private state is asked about every command it then runs
//! (`taint_ask`). In plain Bypass ("Don't ask for a while") that was one card per command: 24 in
//! one Hermes session, because the bridge's taint never cleared (#1519, 4 Dec 2026). The owner's
//! decision: the taint is per conversation, and in plain Bypass one answer covers the rest of that
//! conversation's tainted *commands*. This module is where that answer is kept.
//!
//! # Which conversation
//!
//! The shell names it from what it can establish about the caller, never from what the caller says:
//!
//! - **The Lens chat with a mind** (`<harness>:main`, a believed token; Pi's chat, `send_message`'s
//!   target): `<harness>:main@<taint scope id>`. The id changes only when the person presses + in the
//!   Lens (`taint_scope::begin_by_person`), so a new chat starts clean and `new_chat` on the control
//!   surface, which does not begin a scope, does not.
//! - **A conversation of its own** (`<harness>:<c-id>`: `new_agent`, a second Pi conversation): the
//!   agent id itself, which lives as long as that conversation.
//! - **A gateway's own token** (`hermes:gateway`): one bridge serves every turn of the mind. While a
//!   turn from the Lens chat is open (the host has one in flight, and the agents store's open turn
//!   on `<harness>:main` is the person's chat), the call is the Lens conversation: the same key as
//!   `main`, `<harness>:main@<taint scope id>`, which only the person's + changes, so what the chat
//!   read stays read from one turn to the next. A turn that does not come from the Lens (a
//!   scheduled desk turn, a phone) is its own conversation, `<harness>:gateway@turn-<attach>-<n>`,
//!   where `n` counts turns STARTED (turns sent less those still waiting), never the queued count,
//!   so a message queued behind a turn does not end it. That turn is where its taint scope ends
//!   ([`turn_scope`]). Between turns (a scheduled job, a background task) the shell cannot place the
//!   call: no key, no answer to keep, and the bridge keeps whatever it has read (fail closed).
//!   Known limit, accepted for now (#1521): while a Lens turn is open, other work on the same
//!   gateway shares its key, its answer and its reset, in plain Bypass only, all audited.
//! - **A bridge with no token**: unplaced. No key, so the card offers no conversation answer there.
//!
//! # The answer
//!
//! "Allow for the rest of this conversation" is the card's existing "Allow for this session" press,
//! on a card raised in plain Bypass for a tainted command ([`note_card`]). Pressing it records the
//! card's conversation here ([`answered`]); only a person's press reaches that function, the same
//! callback that mints a session rule. It ends when the conversation does (its key changes), or when
//! the mode leaves plain Bypass ([`keep_if_bypass`], called wherever a mode change is audited) or the
//! shell restarts. It is never written to disk.
//!
//! What it never covers is in `taint_ask::resolve_in`: hand-offs, new web addresses, what cannot be
//! undone and what an action always asks about.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::mind_mode::Mode;
use crate::taint_scope::{self, Begun, Scope};

/// How many answers, pending cards and turn scopes are kept. A conversation older than this has
/// long ended; dropping its answer only means the person is asked once more.
const KEPT: usize = 64;

#[derive(Default)]
struct State {
    /// Conversations the person answered "the rest of this conversation" for.
    allowed: VecDeque<String>,
    /// Card id → the conversation it was raised for, until the person answers it.
    pending: VecDeque<(String, String)>,
    /// A gateway's turn → what it has read. In memory: a turn does not outlive the shell.
    turns: VecDeque<(String, Scope)>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default())).lock().unwrap_or_else(|e| e.into_inner())
}

// ── Naming the conversation ─────────────────────────────────────────────────

/// The key of a believed agent's conversation. `lens_scope` and `turn` are read only when needed.
pub fn key_for(
    harness: &str,
    conversation: &str,
    lens_scope: impl FnOnce() -> String,
    turn: impl FnOnce() -> Option<String>,
) -> Option<String> {
    match conversation {
        "main" => Some(format!("{harness}:main@{}", lens_scope())),
        "gateway" => turn(),
        other => Some(format!("{harness}:{other}")),
    }
}

/// The gateway harness's turn in flight, as the host counts it: its `main` agent has one open.
/// `None` between turns, and when the host is not running.
fn active_turn(harness: &str) -> Option<String> {
    let main = format!("{harness}:main");
    let agent = crate::wire::harness::host()?.agents().into_iter().find(|a| a.id.0 == main)?;
    let id = crate::agents::AgentId::new(harness, crate::agents::AgentId::MAIN);
    let lens = crate::agents::store()
        .read(|s| s.agent(&id).and_then(|a| a.open_turn()).is_some_and(|t| t.origin == crate::agents::model::TurnOrigin::Chat))
        .then(|| taint_scope::current(harness).id);
    turn_key(harness, &agent.state, agent.started, agent.turns, agent.queued, lens)
}

/// The turn's key, from the host's row. Only a turn that is open counts: one still waiting for its
/// harness's next poll is not yet being answered. A turn from the Lens chat (`lens_scope`, the
/// chat's taint scope id) is the chat's conversation, the key of `main`. Any other turn is its own,
/// numbered by turns STARTED: those sent less those still waiting behind it (`queued`), so a
/// message queued during a turn does not change that turn's key.
pub fn turn_key(
    harness: &str,
    state: &yantrik_harness::AgentState,
    started: std::time::SystemTime,
    turns: u32,
    queued: usize,
    lens_scope: Option<String>,
) -> Option<String> {
    use yantrik_harness::AgentState::{RunningTool, Thinking};
    matches!(state, Thinking | RunningTool { .. }).then(|| {
        if let Some(scope) = lens_scope {
            return format!("{harness}:main@{scope}");
        }
        let at = started.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let begun = turns.saturating_sub(u32::try_from(queued).unwrap_or(u32::MAX));
        format!("{harness}:gateway@turn-{at}-{begun}")
    })
}

/// The harness of a key that names the Lens conversation (`<harness>:main@<scope>`).
fn lens_harness(key: &str) -> Option<&str> {
    key.split_once(":main@").map(|(harness, _)| harness)
}

/// The calling agent's conversation key, from its believed token. `None` for a caller the shell
/// cannot place: no token, a token it does not believe, or a gateway between turns.
pub fn caller_key() -> Option<String> {
    let Some(Ok(agent)) = crate::control_agent_terminal::calling_agent() else { return None };
    let harness = agent.harness().to_string();
    key_for(&harness, agent.conversation(), || taint_scope::current(&harness).id, || active_turn(&harness))
}

// ── The answers ─────────────────────────────────────────────────────────────

/// Has this conversation been answered, in this mode?
pub fn allowed_in(mode: Mode, key: &str) -> bool {
    mode == Mode::Bypass && state().allowed.iter().any(|k| k == key)
}

/// Does the caller's conversation hold the answer now, in plain Bypass? The one input
/// `taint_ask::resolve_in` takes from this module.
pub fn allowed_now() -> bool {
    let mode = crate::mind_mode::current();
    mode == Mode::Bypass && caller_key().is_some_and(|key| allowed_in(mode, &key))
}

/// Whether the caller's conversation holds the answer, for `taint_scope` to tell the bridge, which
/// decides the same rule from it (`decide`'s `conversation_allowed`).
pub fn caller_allowed() -> bool {
    allowed_now()
}

/// A card has been raised. If it is a tainted command's in plain Bypass, remember whose, so the
/// person's "Allow for this session" press on it can be the conversation's answer.
#[allow(clippy::too_many_arguments)]
pub fn note_card(id: &str, flag: Option<&serde_json::Value>, app: &str, action: &str, purposes: &str, cannot_be_undone: bool) {
    let mode = crate::mind_mode::current();
    let tainted = crate::taint_ask::flagged(flag) || crate::control_taint_scope::caller_has_read_private();
    if let Some(key) = card_key(mode, tainted, app, action, purposes, cannot_be_undone).and_then(|()| caller_key()) {
        note_pending(id, key);
    }
}

/// Is this a card the conversation's answer could come from?
fn card_key(mode: Mode, tainted: bool, app: &str, action: &str, purposes: &str, cannot_be_undone: bool) -> Option<()> {
    let command = crate::taint_ask::is_command(app, action, purposes);
    (mode == Mode::Bypass && tainted && command && !cannot_be_undone && !yantrik_ipc_transport::gate::always_asks(purposes)).then_some(())
}

/// The words of the button a tainted command's card offers in plain Bypass, and the sentence under
/// it. The card's row (`session_allow_row.slint`) draws them when [`offered`] says so; a test keeps
/// the two in step. Every other card keeps "Allow <action> for this session".
pub const BUTTON: &str = "Allow commands for the rest of this conversation";
pub const COVERS: &str = "Commands it runs in this conversation won't ask again until Bypass ends. Commands can reach the internet.";

/// Does card `id` offer the conversation's answer (it was raised for one, in plain Bypass, and has
/// not been answered)? What decides the card's wording.
pub fn offered(id: &str) -> bool {
    crate::mind_mode::current() == Mode::Bypass && state().pending.iter().any(|(i, _)| i == id)
}

/// End every answer and every card waiting to become one: Private mode went on.
pub fn clear() {
    let mut s = state();
    s.allowed.clear();
    s.pending.clear();
}

fn note_pending(id: &str, key: String) {
    let mut s = state();
    if s.pending.iter().any(|(i, _)| i == id) {
        return; // a repeat of the same card: the first conversation stays its owner
    }
    s.pending.push_back((id.to_string(), key));
    while s.pending.len() > KEPT {
        s.pending.pop_front();
    }
}

/// The person pressed "Allow for this session" on card `id`. **UI only**: called from that
/// callback and nowhere else; a test reads the source to keep it so.
pub fn answered(id: &str) {
    answered_in(crate::mind_mode::current(), id);
}

fn answered_in(mode: Mode, id: &str) {
    let mut s = state();
    let Some(at) = s.pending.iter().position(|(i, _)| i == id) else { return };
    let (_, key) = s.pending.remove(at).expect("position was just found");
    if mode != Mode::Bypass {
        return;
    }
    if !s.allowed.contains(&key) {
        s.allowed.push_back(key.clone());
        while s.allowed.len() > KEPT {
            s.allowed.pop_front();
        }
    }
    tracing::info!(conversation = %key, "a person allowed the rest of this conversation's tainted commands");
}

/// Called wherever the mode is settled (`mind_mode::audit_cleared`, after every set, lowering and
/// lapse): the answers end when the mode is not plain Bypass. Returns `mode` so it reads inline.
pub fn keep_if_bypass(mode: Mode) -> Mode {
    if mode != Mode::Bypass {
        clear();
    }
    mode
}

// ── A gateway's turn is a taint scope of its own ────────────────────────────

/// What the conversation named by `key` has read. A key seen for the first time is a scope that has
/// read nothing, begun at the turn boundary (`begun: person` for the bridge, which clears what it
/// held for the turn before): the harness's turn is where a gateway's conversation ends.
pub fn turn_scope(key: &str) -> Scope {
    turn_with(key, None)
}

/// The turn `key` has read `what`. Only ever adds, as `taint_scope::mark` does.
pub fn turn_mark(key: &str, what: &str) -> Scope {
    turn_with(key, Some(what))
}

fn turn_with(key: &str, what: Option<&str>) -> Scope {
    let mut s = state();
    let at = match s.turns.iter().position(|(k, _)| k == key) {
        Some(at) => at,
        None => {
            let scope = Scope { id: taint_scope::fresh_id(), begun: Begun::Person, read: Vec::new() };
            s.turns.push_back((key.to_string(), scope));
            while s.turns.len() > KEPT {
                s.turns.pop_front();
            }
            s.turns.len() - 1
        }
    };
    if let Some(what) = what.map(|w| w.trim().chars().take(80).collect::<String>()).filter(|w| !w.is_empty()) {
        let scope = &mut s.turns[at].1;
        if !scope.read.contains(&what) && scope.read.len() < 64 {
            scope.read.push(what);
        }
    }
    s.turns[at].1.clone()
}

/// The shell's own record, for a gateway caller in a turn: has this turn read private state?
pub fn caller_turn_has_read_private() -> bool {
    let Some(key) = caller_key() else { return false };
    match lens_harness(&key) {
        Some(harness) => !taint_scope::current(harness).read.is_empty(),
        None => key.contains(":gateway@turn-") && !turn_scope(&key).read.is_empty(),
    }
}

// ── What `taint_scope` and `taint_mark` answer for a caller that is not the Lens ─────────────

/// The answer for a caller the Lens's + does not start again: a gateway's turn follows its own
/// scope; a gateway between turns is unclear (the bridge keeps what it has: nothing is cleared);
/// anything else keeps its own taint as before. Each says whether its conversation holds the answer.
pub fn own_answer(why: &str, mark: Option<&str>) -> serde_json::Value {
    let allowed = caller_allowed();
    let Some(Ok(agent)) = crate::control_agent_terminal::calling_agent() else {
        return serde_json::json!({ "follows": false, "said": why, "conversation_allowed": false });
    };
    if agent.conversation() != crate::agents::AgentId::GATEWAY {
        return serde_json::json!({ "follows": false, "said": why, "conversation_allowed": allowed });
    }
    match caller_key() {
        // A turn from the Lens chat is the chat's conversation: it follows the Lens's scope, which
        // only the person's + changes, so the reads of one turn are still read in the next.
        Some(key) if lens_harness(&key).is_some() => {
            let harness = agent.harness();
            let scope = match mark {
                Some(read) => taint_scope::mark(harness, read),
                None => taint_scope::current(harness),
            };
            serde_json::json!({
                "follows": true, "harness": harness, "scope": scope.id, "begun": scope.begun.as_str(),
                "read": scope.read, "conversation_allowed": allowed,
            })
        }
        Some(key) => {
            let scope = match mark {
                Some(read) => turn_mark(&key, read),
                None => turn_scope(&key),
            };
            serde_json::json!({
                "follows": true, "harness": agent.harness(), "scope": scope.id, "begun": scope.begun.as_str(),
                "read": scope.read, "conversation_allowed": allowed,
            })
        }
        None => serde_json::json!({ "follows": "unclear", "said": BETWEEN_TURNS, "conversation_allowed": false }),
    }
}

const BETWEEN_TURNS: &str = "No turn of this mind is open, so the desktop cannot say which conversation this call belongs to: a scheduled job, a background task or another chat. Whatever this bridge has read it keeps.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};
    use yantrik_harness::AgentState;

    fn clear() {
        *state() = State::default();
    }

    /// The tests share one process-wide store; each uses keys of its own and holds this for its length.
    fn serial() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn the_lens_chat_is_keyed_by_its_taint_scope_so_a_new_chat_is_another_conversation() {
        let first = key_for("pi", "main", || "aa".into(), || None);
        let after_plus = key_for("pi", "main", || "bb".into(), || None);
        assert_eq!(first.as_deref(), Some("pi:main@aa"));
        assert_ne!(first, after_plus, "the person's + changes the scope id, so the answer is gone");
        assert_eq!(key_for("pi", "main", || "aa".into(), || None), first, "the same chat is the same key");
    }

    #[test]
    fn another_agents_conversation_is_its_own_and_two_do_not_share() {
        let a = key_for("pi", "c-7f3a91", || unreachable!(), || unreachable!());
        let b = key_for("pi", "c-22b4", || unreachable!(), || unreachable!());
        assert_eq!(a.as_deref(), Some("pi:c-7f3a91"));
        assert_ne!(a, b);
        assert_ne!(a, key_for("hermes", "c-7f3a91", || unreachable!(), || unreachable!()), "nor does another harness's");
    }

    #[test]
    fn a_gateway_is_placed_by_its_open_turn_and_by_nothing_else() {
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let thinking = turn_key("hermes", &AgentState::Thinking, started, 3, 0, None);
        let running = turn_key("hermes", &AgentState::RunningTool { call: "c".into(), name: "n".into() }, started, 3, 0, None);
        assert_eq!(thinking.as_deref(), Some("hermes:gateway@turn-1000-3"));
        assert_eq!(thinking, running, "a tool call does not end the turn");
        assert_eq!(key_for("hermes", "gateway", || unreachable!(), || thinking.clone()), thinking);
        assert_ne!(thinking, turn_key("hermes", &AgentState::Thinking, started, 4, 0, None), "the next turn is another conversation");
        for idle in [AgentState::Idle, AgentState::Queued] {
            assert_eq!(turn_key("hermes", &idle, started, 3, 0, None), None, "{idle:?}: no turn is open");
        }
        assert_eq!(key_for("hermes", "gateway", || unreachable!(), || None), None, "between turns the shell cannot place it");
    }

    /// Finding 1 (#1522): a Lens chat of a gateway mind is ONE conversation across its turns, the
    /// Lens's own scope, which only the person's + changes. Hand-offs and new addresses are asked
    /// from the taint, so the taint must still be there in turn N+1 (the decision-table rows in
    /// `taint_ask` and the vectors say those ask once it is).
    #[test]
    fn a_lens_chat_of_a_gateway_keeps_one_conversation_across_its_turns() {
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let lens = || Some("scope-aa".to_string());
        let turn_n = turn_key("hermes", &AgentState::Thinking, started, 3, 0, lens());
        let turn_n1 = turn_key("hermes", &AgentState::Thinking, started, 4, 0, lens());
        assert_eq!(turn_n.as_deref(), Some("hermes:main@scope-aa"), "the chat's own key, as `main` has it");
        assert_eq!(turn_n, turn_n1, "the next turn of the same chat is the same conversation");
        assert_eq!(turn_n, key_for("hermes", "main", || "scope-aa".into(), || None), "the same key the shell gives the mind's `main`");
        let after_plus = turn_key("hermes", &AgentState::Thinking, started, 5, 0, Some("scope-bb".into()));
        assert_ne!(turn_n, after_plus, "the person's + is the one thing that starts it again");
        assert_eq!(lens_harness(turn_n.as_deref().unwrap()), Some("hermes"));
        assert_eq!(lens_harness("hermes:gateway@turn-1-1"), None, "a turn that is not the Lens's has its own scope");
        // What the chat read is held by the Lens's scope, so turn N+1 sees it; a hand-off is then
        // a tainted one, which `taint_ask` keeps asked in every mode, answer or none.
        taint_scope::mark("gwtest-lens", "os_describe");
        assert!(!taint_scope::current("gwtest-lens").read.is_empty(), "turn N+1 reads what turn N read");
        for hand_off in [("shell", "new_agent"), ("shell", "send_to_agent"), ("shell", "send_message"), ("browser", "go")] {
            assert!(card_key(Mode::Bypass, true, hand_off.0, hand_off.1, "", false).is_none(), "{hand_off:?} still asks after the answer");
        }
    }

    /// Finding 2: the key counts turns started, so a message queued during a turn is not a new one.
    #[test]
    fn a_message_queued_during_a_turn_does_not_change_that_turns_key() {
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let in_flight = turn_key("hermes", &AgentState::Thinking, started, 3, 0, None);
        let queued_behind = turn_key("hermes", &AgentState::Thinking, started, 4, 1, None);
        assert_eq!(in_flight.as_deref(), Some("hermes:gateway@turn-1000-3"));
        assert_eq!(in_flight, queued_behind, "one queued behind it: the turn in flight is the same turn");
        let two_queued = turn_key("hermes", &AgentState::RunningTool { call: "c".into(), name: "n".into() }, started, 5, 2, None);
        assert_eq!(in_flight, two_queued);
        let next = turn_key("hermes", &AgentState::Thinking, started, 4, 0, None);
        assert_ne!(in_flight, next, "when the queued one starts, it is another conversation");
    }

    #[test]
    fn the_answer_is_for_that_conversation_in_plain_bypass_and_ends_when_the_mode_leaves() {
        let _g = serial();
        clear();
        note_pending("req-1", "hermes:gateway@turn-1-1".into());
        assert!(!allowed_in(Mode::Bypass, "hermes:gateway@turn-1-1"), "a card raised is not an answer");
        answered_in(Mode::Bypass, "req-1");
        assert!(allowed_in(Mode::Bypass, "hermes:gateway@turn-1-1"));
        assert!(!allowed_in(Mode::Bypass, "hermes:gateway@turn-1-2"), "the next turn does not share it");
        assert!(!allowed_in(Mode::Bypass, "pi:main@aa"), "nor does another conversation on the same bridge");
        for other in [Mode::Plan, Mode::Ask, Mode::Auto, Mode::BypassAll] {
            assert!(!allowed_in(other, "hermes:gateway@turn-1-1"), "{other:?} reads no answer");
        }
        assert_eq!(keep_if_bypass(Mode::Bypass), Mode::Bypass, "plain Bypass keeps it");
        assert!(allowed_in(Mode::Bypass, "hermes:gateway@turn-1-1"));
        assert_eq!(keep_if_bypass(Mode::Auto), Mode::Auto);
        assert!(!allowed_in(Mode::Bypass, "hermes:gateway@turn-1-1"), "leaving Bypass ends it, and coming back does not restore it");
        clear();
    }

    #[test]
    fn only_a_pending_card_can_become_an_answer_and_only_once() {
        let _g = serial();
        clear();
        answered_in(Mode::Bypass, "never-raised");
        assert!(state().allowed.is_empty(), "a press on a card nobody raised for a conversation answers nothing");
        note_pending("req-2", "pi:c-1".into());
        answered_in(Mode::Ask, "req-2");
        assert!(state().allowed.is_empty(), "a card answered after the mode left Bypass answers nothing");
        assert!(state().pending.is_empty(), "and is spent");
        note_pending("req-3", "pi:c-1".into());
        answered_in(Mode::Bypass, "req-3");
        answered_in(Mode::Bypass, "req-3");
        assert_eq!(state().allowed.len(), 1);
        clear();
    }

    #[test]
    fn only_a_tainted_command_card_in_plain_bypass_offers_the_answer() {
        let run = ("terminal", "run", "");
        assert!(card_key(Mode::Bypass, true, run.0, run.1, run.2, false).is_some());
        assert!(card_key(Mode::Bypass, false, run.0, run.1, run.2, false).is_none(), "not tainted");
        assert!(card_key(Mode::Ask, true, run.0, run.1, run.2, false).is_none(), "ask: unchanged");
        assert!(card_key(Mode::Auto, true, run.0, run.1, run.2, false).is_none(), "auto: unchanged");
        assert!(card_key(Mode::BypassAll, true, run.0, run.1, run.2, false).is_none(), "full bypass asks nothing");
        assert!(card_key(Mode::Bypass, true, run.0, run.1, run.2, true).is_none(), "cannot be undone");
        assert!(card_key(Mode::Bypass, true, "shell", "new_agent", "", false).is_none(), "a hand-off");
        assert!(card_key(Mode::Bypass, true, "shell", "send_to_agent", "", false).is_none(), "a hand-off");
        assert!(card_key(Mode::Bypass, true, "browser", "go", "", false).is_none(), "a new web address");
        assert!(card_key(Mode::Bypass, true, run.0, run.1, yantrik_ipc_transport::gate::ALWAYS_ASKS, false).is_none(), "always asked");
    }

    #[test]
    fn a_turn_starts_clean_and_keeps_what_it_read() {
        let _g = serial();
        clear();
        let first = turn_scope("hermes:gateway@turn-9-1");
        assert_eq!((first.begun, first.read.is_empty()), (Begun::Person, true));
        turn_mark("hermes:gateway@turn-9-1", "os_describe");
        turn_mark("hermes:gateway@turn-9-1", "os_describe");
        let again = turn_scope("hermes:gateway@turn-9-1");
        assert_eq!((again.id.clone(), again.read.clone()), (first.id.clone(), vec!["os_describe".to_string()]), "marking is not a new scope");
        let next = turn_scope("hermes:gateway@turn-9-2");
        assert_ne!(next.id, first.id);
        assert!(next.read.is_empty(), "the next turn has read nothing: Hermes's reads in one task do not tax the next");
        assert_eq!(turn_scope("hermes:gateway@turn-9-1").read, vec!["os_describe"], "and the turn before keeps its own");
        clear();
    }

    /// Finding 4: the conversation wording is on the card raised for it, and on no other.
    #[test]
    fn the_conversation_wording_is_on_that_card_and_no_other() {
        let _g = serial();
        clear();
        note_pending("req-w1", "pi:c-1".into());
        let mode = crate::mind_mode::current();
        assert_eq!(offered("req-w1"), mode == Mode::Bypass, "the card raised for the conversation, in plain Bypass");
        assert!(!offered("req-other"), "any other card keeps `Allow <action> for this session`");
        answered_in(Mode::Bypass, "req-w1");
        assert!(!offered("req-w1"), "and once answered it offers nothing more");
        clear();
        let row = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../yantrik-ui-slint/ui/components/session_allow_row.slint")).unwrap();
        assert!(row.contains(BUTTON) && row.contains(COVERS), "the row draws the words this module names");
        assert!(row.contains("root.conversation ?"), "and only when the card says so");
        assert!(row.contains(" for this session\""), "the old wording stays for every other card");
        assert!(BUTTON.starts_with("Allow commands for the rest of this conversation"));
        assert_eq!(COVERS, "Commands it runs in this conversation won't ask again until Bypass ends. Commands can reach the internet.");
    }

    /// Finding 5: Private mode ends every answer and every card waiting to become one.
    #[test]
    fn private_mode_ends_the_answers_and_the_cards_waiting_to_be_one() {
        let _g = serial();
        clear();
        note_pending("req-p", "pi:c-2".into());
        answered_in(Mode::Bypass, "req-p");
        note_pending("req-p2", "pi:c-3".into());
        assert!(allowed_in(Mode::Bypass, "pi:c-2"));
        clear();
        assert!(!allowed_in(Mode::Bypass, "pi:c-2"), "the answer is gone");
        answered_in(Mode::Bypass, "req-p2");
        assert!(!allowed_in(Mode::Bypass, "pi:c-3"), "a card raised before Private mode answers nothing after it");
        let on = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/private_mode.rs")).unwrap();
        assert!(on.contains("crate::conversation_allow::clear()"), "Private mode turning on calls it");
    }

    /// Finding 6: a lapse folded inside `person_set_mode` ends the answers even though the person
    /// then chose Bypass again.
    #[test]
    fn a_lapse_folded_inside_a_mode_choice_ends_the_answers() {
        let _g = serial();
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mind_mode.rs")).unwrap();
        let body = src.split("pub(crate) fn person_set_mode(").nth(1).unwrap().split("self.lapsed = None;").next().unwrap();
        assert!(body.contains("if self.lapse(now) { crate::conversation_allow::clear(); }"), "the fold clears");
        clear();
        let mut modes = crate::mind_mode::Modes::default();
        let t0 = std::time::Instant::now();
        modes.person_set_mode(Mode::Bypass, crate::mind_mode::Bypass::Minutes15, t0, 1);
        note_pending("req-l", "pi:c-4".into());
        answered_in(Mode::Bypass, "req-l");
        assert!(allowed_in(Mode::Bypass, "pi:c-4"));
        modes.person_set_mode(Mode::Bypass, crate::mind_mode::Bypass::Hour, t0 + Duration::from_secs(60), 61);
        assert!(allowed_in(Mode::Bypass, "pi:c-4"), "choosing Bypass again inside the window keeps it");
        modes.person_set_mode(Mode::Bypass, crate::mind_mode::Bypass::Hour, t0 + Duration::from_secs(4 * 3600), 4 * 3600);
        assert!(!allowed_in(Mode::Bypass, "pi:c-4"), "the expired bypass's answer does not carry into the new one");
        clear();
    }

    /// Finding 7: a repeat of a card never moves the conversation it was raised for.
    #[test]
    fn a_repeat_of_a_card_does_not_move_the_pending_conversation() {
        let _g = serial();
        clear();
        note_pending("req-r", "hermes:main@aa".into());
        note_pending("req-r", "hermes:main@bb".into());
        answered_in(Mode::Bypass, "req-r");
        assert!(allowed_in(Mode::Bypass, "hermes:main@aa"), "the conversation the card was raised in");
        assert!(!allowed_in(Mode::Bypass, "hermes:main@bb"));
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_approvals.rs")).unwrap();
        let at = src.find("conversation_allow::note_card(").unwrap();
        assert!(src[..at].rsplit("if asked.fresh {").next().is_some_and(|between| !between.contains('}')), "note_card only for a fresh card");
        clear();
    }

    #[test]
    fn only_the_cards_press_reaches_answered() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut callers = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("conversation_allow.rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                if code.contains("conversation_allow::answered(") {
                    callers.push(path.file_name().unwrap().to_string_lossy().to_string());
                }
            }
        }
        assert_eq!(callers, vec!["control_approvals.rs"], "the card's press, and nothing on the control surface");
    }
}
