use super::*;
use chrono::NaiveDate;

fn was(title: &str) -> Was {
    let start = NaiveDate::from_ymd_opt(2030, 12, 30).unwrap().and_hms_opt(12, 0, 0).unwrap();
    Was { title: title.into(), start, end: start + chrono::Duration::hours(1), all_day: false, repeats: false }
}

#[test]
fn until_the_calendar_has_answered_the_old_card_stands() {
    expect("c-wait", "e1");
    assert!(kept("c-wait").is_none());
    assert!(to_compare("c-wait").is_none(), "nothing was shown, so nothing is compared");
}

#[test]
fn an_answer_that_was_there_at_the_first_draw_is_the_question_from_then_on() {
    expect("c-there", "e1");
    settle("c-there", Some(was("Lunch")));
    assert_eq!(kept("c-there").map(|w| w.title), Some("Lunch".into()));
    assert_eq!(kept("c-there").map(|w| w.title), Some("Lunch".into()), "drawn again: the same");
    assert_eq!(to_compare("c-there"), Some("e1".into()));
}

#[test]
fn an_answer_that_comes_after_the_card_was_drawn_does_not_make_it_jump() {
    expect("c-late", "e1");
    assert!(kept("c-late").is_none(), "drawn before the answer");
    settle("c-late", Some(was("Lunch")));
    assert!(kept("c-late").is_none(), "the old card stays: the person may be about to press");
    assert!(to_compare("c-late").is_none());
}

#[test]
fn a_calendar_that_did_not_know_the_event_leaves_the_old_card() {
    expect("c-none", "e1");
    settle("c-none", None);
    assert!(kept("c-none").is_none());
}

#[test]
fn at_the_press_an_event_that_is_the_same_lets_it_go_on() {
    expect("c-same", "e1");
    settle("c-same", Some(was("Lunch")));
    assert!(kept("c-same").is_some());
    assert!(same_at_press("c-same", Some(was("Lunch"))));
    assert!(!changed("c-same"));
}

#[test]
fn at_the_press_an_event_that_changed_does_nothing_and_the_card_says_so() {
    for (card, now) in [("c-title", Some(was("Brunch"))), ("c-gone", None), ("c-time", {
        let mut later = was("Lunch");
        later.start += chrono::Duration::hours(1);
        Some(later)
    }), ("c-repeats", {
        let mut repeating = was("Lunch");
        repeating.repeats = true;
        Some(repeating)
    })] {
        expect(card, "e1");
        settle(card, Some(was("Lunch")));
        assert!(kept(card).is_some(), "{card}");
        assert!(!same_at_press(card, now), "{card}: the press does nothing");
        assert!(changed(card), "{card}");
        assert!(kept(card).is_none(), "{card}: the card it had, with its note");
        assert!(to_compare(card).is_none(), "{card}: the next press is the old card's");
    }
}

#[test]
fn a_card_nobody_expected_is_not_in_the_way() {
    assert!(kept("c-unknown").is_none() && to_compare("c-unknown").is_none() && !changed("c-unknown"));
    assert!(same_at_press("c-unknown", None));
}
