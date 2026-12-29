use std::time::{Duration, Instant};

use super::*;

struct Thing;

impl Kind for Thing {
    const THING: &'static str = "thing";
    fn state() -> &'static State {
        static THING: State = State::new();
        &THING
    }
}

/// A no is of the turn it was given in: the same turn is left alone, a later turn of the person asks afresh, and a call that has
/// no turn of the person is held as before.
#[test]
fn a_no_holds_for_its_own_turn_and_a_call_with_no_turn_but_not_for_a_later_turn() {
    let (agent, now) = ("hermes:test-2049-turns", Instant::now());
    left_alone::<Thing>(agent, now, Quiet::Declined, Some(4));
    let soon = now + Duration::from_secs(20);
    assert!(quiet_left::<Thing>(agent, soon, Some(4)).is_some(), "the same turn is quiet");
    assert!(quiet_left::<Thing>(agent, soon, None).is_some(), "a call with no turn of the person is quiet");
    assert!(quiet_left::<Thing>(agent, soon, Some(5)).is_none(), "a new turn of the person starts afresh");
    assert!(quiet_left::<Thing>(agent, soon, Some(3)).is_none(), "and so does any other turn");
}

#[test]
fn a_card_nobody_answered_is_of_its_turn_too_and_a_no_without_a_turn_does_not_follow_into_one() {
    let (agent, now) = ("hermes:test-2049-unanswered", Instant::now());
    left_alone::<Thing>(agent, now, Quiet::Unanswered, Some(2));
    assert!(quiet_left::<Thing>(agent, now, Some(2)).is_some());
    assert!(quiet_left::<Thing>(agent, now, Some(3)).is_none());
    let other = "hermes:test-2049-no-turn";
    left_alone::<Thing>(other, now, Quiet::Declined, None);
    assert!(quiet_left::<Thing>(other, now, None).is_some());
    assert!(quiet_left::<Thing>(other, now, Some(1)).is_none(), "a person's turn is not held by a no that was given with none");
}
