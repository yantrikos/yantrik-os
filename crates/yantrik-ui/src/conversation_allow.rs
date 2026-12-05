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
//! - **A gateway's own token** (`hermes:gateway`): one bridge serves every turn of the mind, so the
//!   conversation is the TURN the harness is answering: `<harness>:gateway@turn-<attach>-<n>`, read
//!   from the host's own count of the harness's `main` agent while a turn is in flight. The turn is
//!   where the taint scope ends too ([`turn_scope`]): the next turn starts clean. Between turns
//!   (a scheduled job, a background task) the shell cannot place the call: no key, no answer to
//!   keep, and the bridge keeps whatever it has read (fail closed).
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
    turn_key(harness, &agent.state, agent.started, agent.turns)
}

/// The turn's key, from the host's row. Only a turn that is open counts: one still waiting for its
/// harness's next poll is not yet being answered.
pub fn turn_key(harness: &str, state: &yantrik_harness::AgentState, started: std::time::SystemTime, turns: u32) -> Option<String> {
    use yantrik_harness::AgentState::{RunningTool, Thinking};
    matches!(state, Thinking | RunningTool { .. }).then(|| {
        let at = started.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        format!("{harness}:gateway@turn-{at}-{turns}")
    })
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

fn note_pending(id: &str, key: String) {
    let mut s = state();
    s.pending.retain(|(i, _)| i != id);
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
        let mut s = state();
        s.allowed.clear();
        s.pending.clear();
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
    caller_key().filter(|k| k.contains(":gateway@turn-")).is_some_and(|k| !turn_scope(&k).read.is_empty())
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
        let thinking = turn_key("hermes", &AgentState::Thinking, started, 3);
        let running = turn_key("hermes", &AgentState::RunningTool { call: "c".into(), name: "n".into() }, started, 3);
        assert_eq!(thinking.as_deref(), Some("hermes:gateway@turn-1000-3"));
        assert_eq!(thinking, running, "a tool call does not end the turn");
        assert_eq!(key_for("hermes", "gateway", || unreachable!(), || thinking.clone()), thinking);
        assert_ne!(thinking, turn_key("hermes", &AgentState::Thinking, started, 4), "the next turn is another conversation");
        for idle in [AgentState::Idle, AgentState::Queued] {
            assert_eq!(turn_key("hermes", &idle, started, 3), None, "{idle:?}: no turn is open");
        }
        assert_eq!(key_for("hermes", "gateway", || unreachable!(), || None), None, "between turns the shell cannot place it");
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
