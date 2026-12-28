//! Which turn of a gateway a call answers, read from the host's rows (#2049, web 3a).
//!
//! A gateway (Hermes) has one bridge, which calls as `<harness>:gateway` whichever of its conversations it is answering. The
//! host's rows say what is at work: the harness's `main` (the person's chat, or a turn that came from somewhere else) and the
//! helpers it started (`<harness>:c-…`). A call is placed by the row of `main` when a turn of it is open; **when none is, by the
//! rows of the open helpers**, so that a helper at work while `main` is idle has a seat, its marks told to it and its own given
//! back (the real case: main idle, a helper at work). Pure: nothing here knows a card, a scope or the disk.

use std::time::SystemTime;

use yantrik_harness::{AgentEntry, AgentId, AgentState};

/// A turn is open when its harness has taken it and not ended it: one still waiting for the harness's next poll is not yet answered.
fn open(state: &AgentState) -> bool {
    matches!(state, AgentState::Thinking | AgentState::RunningTool { .. })
}

/// The turn's key, from the host's row. Only a turn that is open counts. A turn from the Lens chat (`lens_scope`, the chat's taint
/// scope id) is the chat's conversation, the key of `main`. Any other turn is its own, numbered by turns STARTED: those sent less
/// those still waiting behind it (`queued`), so a message queued during a turn does not change that turn's key.
pub fn turn_key(
    harness: &str,
    state: &AgentState,
    started: SystemTime,
    turns: u32,
    queued: usize,
    lens_scope: Option<String>,
) -> Option<String> {
    open(state).then(|| {
        if let Some(scope) = lens_scope {
            return format!("{harness}:main@{scope}");
        }
        format!("{harness}:gateway@turn-{}", begun(started, turns, queued))
    })
}

/// When a turn started and which one it is: `<seconds>-<turns started>`.
fn begun(started: SystemTime, turns: u32, queued: usize) -> String {
    let at = started.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{at}-{}", turns.saturating_sub(u32::try_from(queued).unwrap_or(u32::MAX)))
}

/// The agents of `harness` of their own (`<harness>:c-…`) among the host's `rows` with a turn open now, by id.
pub fn helpers_in(harness: &str, rows: &[AgentEntry]) -> Vec<AgentId> {
    let mut found: Vec<AgentId> = rows
        .iter()
        .filter(|a| a.id.harness() == harness && a.id.conversation() != AgentId::MAIN && a.id.conversation() != AgentId::GATEWAY)
        .filter(|a| open(&a.state))
        .map(|a| a.id.clone())
        .collect();
    found.sort();
    found
}

/// The turn a gateway's call answers when `main` has none open: the one of the helper that began first (by its id when two began
/// together). The shell cannot say which helper a call answers, so this names the turn the helpers are in, and the marks of every
/// one of them are taken into it together (`seat::take_from_helpers`).
fn helpers_turn(harness: &str, rows: &[AgentEntry]) -> Option<String> {
    let helpers = helpers_in(harness, rows);
    let first = rows.iter().filter(|a| helpers.contains(&a.id)).min_by(|a, b| (a.started, &a.id).cmp(&(b.started, &b.id)))?;
    Some(format!("{harness}:gateway@turn-{}-{}", begun(first.started, first.turns, first.queued), first.id.conversation()))
}

/// The gateway harness's turn in flight, as the host counts it. A turn is the Lens chat's when the HOST says it came from the Lens:
/// the in-flight assignment's origin, known the moment the harness takes the turn; never the agents store's open turn, which a
/// queued follow-up gets only with its first chunk (#1522, A). With no turn of `main` open, the open helpers' rows place it.
pub fn key_in(harness: &str, rows: &[AgentEntry], lens_scope: impl FnOnce() -> String) -> Option<String> {
    main_key_in(harness, rows, lens_scope).or_else(|| helpers_turn(harness, rows))
}

/// The turn of `main` alone, open now: what an Allow may be bound to. The helpers' shared key ([`key_in`]) is for marks only: two
/// helpers at work share it, so an Allow pressed for one would let the other's commands run unasked (#2049, round 4).
pub fn main_key_in(harness: &str, rows: &[AgentEntry], lens_scope: impl FnOnce() -> String) -> Option<String> {
    let main = format!("{harness}:main");
    rows.iter().find(|a| a.id.0 == main).and_then(|a| {
        let lens = a.origin.as_ref().is_some_and(|o| o.channel == "lens").then(lens_scope);
        turn_key(harness, &a.state, a.started, a.turns, a.queued, lens)
    })
}

#[cfg(test)]
#[path = "gateway_turn_tests.rs"]
pub(crate) mod tests;
