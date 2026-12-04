use super::*;
use crate::approvals::{self, Asked, Outcome, Verified};
use crate::control_ask_window::{begin, make_room, new_id, Turn};

/// A real card in the shell's store, as `ask_window_card` raises one.
fn raise() -> String {
    let asked = Asked {
        app: "shell",
        action: "ask_about_window",
        grade: "sensitive",
        purpose: "Send what I read in Notes to Groq?",
        published: "Send what I read in Notes to Groq?",
        target: "/usr/bin/notes",
        explained: "Notes isn't a Yantrik app.",
    };
    let verified = Verified { line: "Y Anywhere".into(), exe: String::new(), ..Default::default() };
    approvals::request("Y Anywhere", verified, asked, serde_json::json!({ "n": new_id() })).unwrap().id
}

#[test]
fn cancel_marks_the_turn_and_withdraws_its_card() {
    let id = new_id();
    assert!(begin(&id));
    assert!(alive(&id));
    let card = raise();
    assert!(card_up(&id, &card), "a wanted turn is told so");
    assert_eq!(approvals::outcome(&card), None, "waiting");
    assert!(cancel(&id));
    assert!(!alive(&id));
    let (outcome, _) = approvals::outcome(&card).unwrap();
    assert_eq!(outcome, Outcome::Withdrawn);
    assert_eq!(crate::ask_window_card::answer_of(approvals::outcome(&card)), Some(crate::ask_window_card::Answer::Unanswered));
    // The card cannot be pressed any more.
    assert!(approvals::grant(&card).is_err(), "a withdrawn card is not grantable");
    // The turn reads as finished and says nothing.
    let r = crate::control_ask_window::read_turn(&id).unwrap();
    assert_eq!((r["done"].as_bool(), r["text"].as_str()), (Some(true), Some("")));
}

#[test]
fn a_cancel_before_the_card_is_raised_withdraws_it_when_it_is() {
    let id = new_id();
    begin(&id);
    cancel(&id);
    let card = raise();
    assert!(!card_up(&id, &card), "the caller is told the turn is gone");
    assert!(!alive(&id));
    // `ask_live` then withdraws it at once.
    approvals::stored::withdraw(&card);
    assert_eq!(approvals::outcome(&card).unwrap().0, Outcome::Withdrawn);
}

#[test]
fn a_missing_turn_is_not_alive_and_cancels_nothing() {
    assert!(!alive("no-such-turn"));
    assert!(!card_up("no-such-turn", "c"));
    assert!(!cancel("no-such-turn"));
}

#[test]
fn begin_never_evicts_a_turn_that_is_not_done() {
    // N1: the oldest record is in flight, so there is no room and the old one stays.
    let mut turns = std::collections::HashMap::new();
    for i in 0..KEEP {
        turns.insert(format!("t{i}"), Turn::new());
    }
    assert!(!make_room(&mut turns), "refused while every record is in flight");
    assert_eq!(turns.len(), KEEP, "none was evicted");
    // A finished record makes room, and it is the finished one that goes.
    turns.get_mut("t3").unwrap().done = true;
    assert!(make_room(&mut turns));
    assert!(!turns.contains_key("t3") && turns.len() == KEEP - 1);
}

const KEEP: usize = crate::control_ask_window::KEEP_TURNS;

#[test]
fn the_cancel_action_judges_the_caller_first_and_is_registered() {
    let src = include_str!("control_ask_window_cancel.rs");
    let act = &src[src.find("pub(crate) fn actions(").unwrap()..];
    assert!(act.find("caller_ok()?").unwrap() < act.find("cancel(args").unwrap(), "the caller is judged before anything is cancelled");
    let ask = include_str!("control_ask_window.rs");
    assert!(ask.contains("control_ask_window_cancel::actions("));
    // The shell's own call to withdraw is not an action.
    assert!(!act.contains("approvals::withdraw_for_agent"));
}

#[test]
fn a_card_that_times_out_is_withdrawn() {
    // N6: after `within`, the card is gone and cannot be pressed.
    let card = raise();
    let answer = crate::ask_window_card::wait_for(&card, std::time::Duration::from_millis(120));
    assert_eq!(answer, crate::ask_window_card::Answer::Unanswered);
    assert_eq!(approvals::outcome(&card).unwrap().0, Outcome::Withdrawn);
    assert!(approvals::grant(&card).is_err(), "pressing a timed-out card does nothing");
    // A card answered in time is the person's answer, and stays so.
    let pressed = raise();
    approvals::grant(&pressed).unwrap();
    assert_eq!(crate::ask_window_card::wait_for(&pressed, std::time::Duration::from_millis(120)), crate::ask_window_card::Answer::Once);
    assert!(!approvals::stored::withdraw(&pressed), "an answered card is not withdrawn");
    assert_eq!(approvals::outcome(&pressed).unwrap().0, Outcome::Allowed);
}
