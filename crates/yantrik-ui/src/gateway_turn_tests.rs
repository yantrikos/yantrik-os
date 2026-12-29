//! Hermes as a helper, from the host's rows (#2049, web 3a, round 3): a gateway's one bridge calls as `hermes:gateway`, and what
//! is at work is read from the rows the host keeps, never from a turn made by hand.
use super::*;
use std::time::Duration;
use yantrik_harness::protocol::Origin;

const H: &str = "hermes";

/// A row as the host keeps it: an agent, what it is doing, the turns sent to it, when it began, and where the turn came from.
pub(crate) fn row(id: &str, state: AgentState, turns: u32, began: u64, origin: Option<Origin>) -> AgentEntry {
    AgentEntry {
        id: AgentId(id.into()),
        harness: id.split(':').next().unwrap_or_default().into(),
        harness_name: "Hermes".into(),
        conversations: true,
        state,
        started: SystemTime::UNIX_EPOCH + Duration::from_secs(began),
        turns,
        queued: 0,
        last: None,
        origin,
    }
}

pub(crate) fn idle(id: &str) -> AgentEntry {
    row(id, AgentState::Idle, 3, 100, None)
}

pub(crate) fn working(id: &str, began: u64) -> AgentEntry {
    row(id, AgentState::Thinking, 1, began, Some(Origin::desk()))
}

fn scope() -> String {
    "scope-1".into()
}

/// Main idle, one helper at work: the call has a turn, and the helper is who it may be answering.
#[test]
fn main_idle_with_one_helper_at_work_has_a_turn_and_one_helper() {
    let rows = [idle("hermes:main"), working("hermes:c-a", 500), idle("hermes:c-b")];
    let key = key_in(H, &rows, scope).expect("a helper is at work: the call is placed");
    assert!(key.starts_with("hermes:gateway@turn-"), "{key}");
    assert!(!key.contains(":main@"), "a helper's turn is not the person's chat: {key}");
    assert_eq!(helpers_in(H, &rows), vec![AgentId("hermes:c-a".into())], "only the one at work");
}

/// Main idle, two helpers at work: all of them are asked for their marks, and the turn does not change when one of them ends.
#[test]
fn main_idle_with_two_helpers_takes_both() {
    let rows = [idle("hermes:main"), working("hermes:c-b", 700), working("hermes:c-a", 500), idle("hermes:c-c")];
    let key = key_in(H, &rows, scope).expect("placed");
    assert_eq!(helpers_in(H, &rows), vec![AgentId("hermes:c-a".into()), AgentId("hermes:c-b".into())], "both, by id");
    let again = [idle("hermes:main"), working("hermes:c-a", 500), working("hermes:c-b", 700), idle("hermes:c-c")];
    assert_eq!(key_in(H, &again, scope), Some(key.clone()), "the order of the rows does not move the turn");
    let one_ended = [idle("hermes:main"), working("hermes:c-a", 500), idle("hermes:c-b")];
    assert_eq!(key_in(H, &one_ended, scope), Some(key.clone()), "the one that began first still names it");
}

/// Main answering the person's chat with a helper at work: the call is the chat's (as it was), and the helper is named too, so that
/// the marks of the two are taken together.
#[test]
fn main_in_the_chat_with_one_helper_is_the_chat_and_names_the_helper() {
    let rows = [working("hermes:main", 400), working("hermes:c-a", 500)];
    assert_eq!(key_in(H, &rows, scope).as_deref(), Some("hermes:main@scope-1"), "the chat's key, as before");
    assert_eq!(helpers_in(H, &rows), vec![AgentId("hermes:c-a".into())]);
}

/// A turn of main that did not come from the Lens is a turn of its own, and a helper does not take its place.
#[test]
fn a_turn_of_main_from_a_phone_is_its_own_turn_and_not_the_helpers() {
    let phone = Origin { channel: "telegram".into(), remote: true, ..Origin::desk() };
    let rows = [row("hermes:main", AgentState::Thinking, 4, 1_000, Some(phone)), working("hermes:c-a", 500)];
    assert_eq!(key_in(H, &rows, scope).as_deref(), Some("hermes:gateway@turn-1000-4"));
}

/// Nothing at work, or only what is another harness's, or only a turn still waiting for its poll: nowhere.
#[test]
fn nothing_open_is_nowhere() {
    assert_eq!(key_in(H, &[idle("hermes:main"), idle("hermes:c-a")], scope), None);
    assert_eq!(key_in(H, &[idle("hermes:main"), working("pi:c-a", 500)], scope), None, "another harness's helper");
    assert_eq!(key_in(H, &[row("hermes:c-a", AgentState::Queued, 2, 500, None)], scope), None, "not yet taken");
    assert!(helpers_in(H, &[working("hermes:gateway", 1), working("hermes:main", 1)]).is_empty(), "main and the bridge are not helpers");
}

/// Round 4: the helpers' shared key is for marks. An Allow is bound to the turn of `main` alone, so two helpers at work (one key)
/// never share one: with only helpers open there is no key for an Allow, however many there are.
#[test]
fn an_allow_has_no_key_in_a_turn_that_is_only_the_helpers() {
    let two = [idle("hermes:main"), working("hermes:c-a", 500), working("hermes:c-b", 600)];
    assert!(key_in(H, &two, scope).is_some(), "the marks still have their shared key");
    assert_eq!(main_key_in(H, &two, scope), None, "an Allow has none");
    let one = [idle("hermes:main"), working("hermes:c-a", 500)];
    assert_eq!(main_key_in(H, &one, scope), None, "one helper alone: nothing to remember an Allow for either");
}

/// With `main` in the person's chat, the Allow's key is the chat's and the marks' key the same, helpers or none.
#[test]
fn an_allow_in_the_chat_keeps_the_chats_key_with_helpers_at_work() {
    let rows = [working("hermes:main", 400), working("hermes:c-a", 500), working("hermes:c-b", 600)];
    assert_eq!(main_key_in(H, &rows, scope).as_deref(), Some("hermes:main@scope-1"));
    assert_eq!(main_key_in(H, &rows, scope), key_in(H, &rows, scope));
}
