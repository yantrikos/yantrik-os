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
//! - **A gateway's own token** (`hermes:gateway`): one bridge serves every turn of the mind. While
//!   the host's turn in flight came from the Lens (`AgentEntry::origin`, the in-flight assignment's
//!   channel `lens`, known the moment the harness takes the turn, never the agents store's open turn,
//!   which a queued follow-up gets only with its first chunk), the call is the Lens conversation: the
//!   same key as `main`, `<harness>:main@<taint scope id>`, which only the person's + changes, so
//!   what the chat read stays read from one turn to the next. A turn that does not come from the Lens
//!   (a scheduled desk turn, a phone) is its own conversation, `<harness>:gateway@turn-<attach>-<n>`,
//!   where `n` counts turns STARTED (turns sent less those still waiting), never the queued count, so
//!   a message queued behind a turn does not end it. That turn is where its taint scope ends
//!   ([`turn_scope`]). The shell tells the bridge which it is (`kind`: `lens` or `turn`), so that
//!   moving between them inside one chat is not taken for the person's + (which is the only thing
//!   that clears the Lens scope for good). Between turns (a scheduled job, a background task) the
//!   shell cannot place the call: no key, no answer to keep, and the bridge keeps whatever it has
//!   read (fail closed).
//!   Known limit, accepted by the owner (#1521, 5 Dec 2026): while in plain Bypass, other work on
//!   the same Hermes gateway shares the Lens conversation's answer, given in any earlier turn, until
//!   + or Bypass ends. All of it is audited.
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

/// The gateway harness's turn in flight, as the host counts it. `None` between turns, and when
/// the host is not running.
fn active_turn(harness: &str) -> Option<String> {
    let rows = crate::wire::harness::host()?.agents();
    active_turn_in(harness, &rows, || taint_scope::current(harness).id)
}

/// [`active_turn`] for an Allow: the turn of `main` only. A turn that is only the helpers' rows has no key to answer for.
fn allow_turn(harness: &str) -> Option<String> {
    let rows = crate::wire::harness::host()?.agents();
    allow_turn_in(harness, &rows, || taint_scope::current(harness).id)
}

/// [`allow_turn`] from the host's rows: `None` when only helpers are at work, however many (#2049, round 4).
pub fn allow_turn_in(harness: &str, rows: &[yantrik_harness::AgentEntry], lens_scope: impl FnOnce() -> String) -> Option<String> {
    crate::gateway_turn::main_key_in(harness, rows, lens_scope)
}

/// [`active_turn`] from the host's rows (`gateway_turn`): the row of `main` when a turn of it is open, and when none is, the rows
/// of the helpers at work (#2049).
pub fn active_turn_in(harness: &str, rows: &[yantrik_harness::AgentEntry], lens_scope: impl FnOnce() -> String) -> Option<String> {
    crate::gateway_turn::key_in(harness, rows, lens_scope)
}

#[cfg(test)]
use crate::gateway_turn::turn_key;

/// The harness of a key that names the Lens conversation (`<harness>:main@<scope>`).
fn lens_harness(key: &str) -> Option<&str> {
    key.split_once(":main@").map(|(harness, _)| harness)
}

/// The calling agent's conversation key for an Allow, from its believed token. `None` for a caller the shell cannot place: no
/// token, a token it does not believe, a gateway between turns, or a gateway whose turn is only its helpers'.
pub fn caller_key() -> Option<String> {
    let Some(Ok(agent)) = crate::control_agent_terminal::calling_agent() else { return None };
    let harness = agent.harness().to_string();
    key_for(&harness, agent.conversation(), || taint_scope::current(&harness).id, || allow_turn(&harness))
}

/// The calling agent's conversation key for marks: [`caller_key`], and for a gateway with only helpers at work, their shared key.
pub fn marks_key() -> Option<String> {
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
///
/// Returns whether the card offered the conversation's answer. If so the press is that answer and
/// nothing more: the caller makes no session rule for it (#1522, B), which would cover every mind
/// and outlast Bypass, neither of which the card says. That holds if the mode left Bypass between
/// paint and press: then the press answers nothing, and grants the one action.
pub fn answered(id: &str) -> bool {
    answered_in(crate::mind_mode::current(), id)
}

fn answered_in(mode: Mode, id: &str) -> bool {
    let mut s = state();
    let Some(at) = s.pending.iter().position(|(i, _)| i == id) else { return false };
    let (_, key) = s.pending.remove(at).expect("position was just found");
    if mode != Mode::Bypass {
        return true;
    }
    if !s.allowed.contains(&key) {
        s.allowed.push_back(key.clone());
        while s.allowed.len() > KEPT {
            s.allowed.pop_front();
        }
    }
    tracing::info!(conversation_id = %key, "a person allowed the rest of this conversation's tainted commands");
    true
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
            let scope = Scope { id: taint_scope::fresh_id(), begun: Begun::Person, read: Vec::new(), outside: Vec::new(), unmarked: false, voice: Vec::new(), voiced: true };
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

/// The turn `key` has taken in text from outside (`Scope::outside`). Only ever adds.
pub fn turn_mark_outside(key: &str, what: &str) -> Scope {
    turn_with(key, None);
    let mut s = state();
    let at = s.turns.iter().position(|(k, _)| k == key);
    let what: String = what.trim().chars().take(80).collect();
    if let Some(at) = at.filter(|_| !what.is_empty()) {
        let scope = &mut s.turns[at].1;
        if !scope.outside.contains(&what) && scope.outside.len() < 64 {
            scope.outside.push(what);
        }
    }
    let scope = at.map(|at| s.turns[at].1.clone());
    drop(s);
    scope.unwrap_or_else(|| turn_scope(key))
}

/// A non-Lens turn of `harness`'s `main` is over once the Lens conversation is being answered: the
/// mind still holds what it read, so those reads join the Lens scope (as `mine`, #1522 E).
pub fn fold_turns(harness: &str) {
    let prefix = format!("{harness}:gateway@turn-");
    let (reads, outside): (Vec<String>, Vec<String>) = {
        let mut s = state();
        let turns = s.turns.iter_mut().filter(|(k, _)| k.starts_with(&prefix));
        turns.fold((Vec::new(), Vec::new()), |(mut reads, mut outside), (_, sc)| {
            reads.append(&mut sc.read);
            outside.append(&mut sc.outside);
            (reads, outside)
        })
    };
    for r in reads {
        taint_scope::mark(harness, &r);
    }
    for o in outside {
        taint_scope::mark_outside(harness, &o);
    }
}

/// Where the caller's conversation keeps what it took in from outside (`Scope::outside`), found while the caller is known (on the
/// dispatch's thread: a handler that answers later has no caller any more). A caller the shell cannot place has no conversation, so
/// nothing is recorded for it (its bridge's own flag is all there is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outside {
    /// The person's chat with this harness: its Lens scope.
    Lens(String),
    /// A gateway turn's own scope, by its key.
    Turn(String),
    Nowhere,
}

pub fn outside_of_caller() -> Outside {
    marks_key().map_or(Outside::Nowhere, |key| outside_of(&key))
}

/// Where the conversation named by `key` keeps what it took in from outside: the Lens scope for the chat's key, its own for a turn's.
pub fn outside_of(key: &str) -> Outside {
    match lens_harness(key) {
        Some(harness) => Outside::Lens(harness.to_string()),
        None => Outside::Turn(key.to_string()),
    }
}

impl Outside {
    /// The conversation has taken in text from outside, `what` by name: written before the answer that carries it goes out.
    pub fn mark(&self, what: &str) {
        match self {
            Outside::Lens(harness) => {
                fold_turns(harness);
                taint_scope::mark_outside(harness, what);
            }
            Outside::Turn(key) => {
                turn_mark_outside(key, what);
            }
            Outside::Nowhere => {}
        }
    }
}

/// Has the caller's conversation taken in text from outside, by the shell's own record?
pub fn caller_has_outside_text() -> bool {
    let Some(key) = marks_key() else { return false };
    match lens_harness(&key) {
        Some(harness) => {
            fold_turns(harness);
            !taint_scope::current(harness).outside.is_empty()
        }
        None => !turn_scope(&key).outside.is_empty(),
    }
}

/// The shell's own record, for a gateway caller in a turn: has this turn read private state?
pub fn caller_turn_has_read_private() -> bool {
    marks_key().is_some_and(|key| key_has_read(&key))
}

/// Has the conversation named by `key` read private state, by its own record?
pub fn key_has_read(key: &str) -> bool {
    match lens_harness(key) {
        Some(harness) => {
            fold_turns(harness);
            !taint_scope::current(harness).read.is_empty()
        }
        None => key.contains(":gateway@turn-") && !turn_scope(key).read.is_empty(),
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
    match marks_key() {
        Some(key) => followed(agent.harness(), &key, mark, allowed),
        None => serde_json::json!({ "follows": "unclear", "said": BETWEEN_TURNS, "conversation_allowed": false }),
    }
}

/// A gateway call placed in `key`. A turn of the Lens chat follows the Lens's scope, which only the
/// person's + changes, so one turn's reads are still read in the next (`kind: lens`); any other
/// turn follows its own (`kind: turn`). `kind` lets the bridge tell moving between the two inside
/// one chat from the person's +, which is the only thing that clears the Lens scope for good.
pub fn followed(harness: &str, key: &str, mark: Option<&str>, allowed: bool) -> serde_json::Value {
    if lens_harness(key).is_some() {
        fold_turns(harness);
    }
    let (scope, kind) = match (lens_harness(key).is_some(), mark) {
        (true, Some(read)) => (taint_scope::mark(harness, read), "lens"),
        (true, None) => (taint_scope::current(harness), "lens"),
        (false, Some(read)) => (turn_mark(key, read), "turn"),
        (false, None) => (turn_scope(key), "turn"),
    };
    serde_json::json!({
        "follows": true, "harness": harness, "scope": scope.id, "begun": scope.begun.as_str(),
        "read": scope.read, "outside": scope.outside, "conversation_allowed": allowed, "kind": kind,
    })
}

const BETWEEN_TURNS: &str = "No turn of this mind is open, so the desktop cannot say which conversation this call belongs to: a scheduled job, a background task or another chat. Whatever this bridge has read it keeps.";

/// The one guard over the process-wide store, for every test in the crate that reads it or can write
/// it (a test that sets the shell's mode ends the answers through `keep_if_bypass`, #1616). Two
/// modules each holding a lock of their own did not exclude each other.
#[cfg(test)]
pub(crate) fn test_serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};
    use yantrik_harness::AgentState;

    fn clear() {
        *state() = State::default();
    }

    /// The tests share one process-wide store; each uses keys of its own and holds this for its length.
    /// The one guard for every test that reads or writes it, in any module: [`test_serial`].
    fn serial() -> MutexGuard<'static, ()> {
        test_serial()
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
        assert!(row.contains(BUTTON) && !row.contains(COVERS), "the row draws the button; the card draws the sentence under its buttons");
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
        assert!(body.split_whitespace().collect::<String>().contains("ifself.lapse(now){crate::conversation_allow::clear();}"), "the fold clears");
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
        for call in ["conversation_allow::note_card(", "channels::card_raised("] {
            let at = src.find(call).unwrap();
            let (_, between) = src[..at].rsplit_once("if asked.fresh && !heard {").expect("only a fresh card with no hands-free hold");
            assert!(!between.contains('}'), "{call} must stay inside the guard");
        }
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

#[cfg(test)]
#[path = "conversation_allow_gateway_tests.rs"]
mod gateway_tests;
