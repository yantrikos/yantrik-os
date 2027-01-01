//! The wait a person's call is in is shown by `now` while it lasts, and not after (#2066).
//! Nothing sleeps: the clock is moved by hand and the account is the stand-in of `pace_tests`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use yantrik_ml::provider::pool::tiers::Refill;

use crate::fall_tests::Manual;
use crate::hold::Holds;
use crate::log::Call;
use crate::pace_tests::{ask, rig, Rig};
use crate::waiting::{Shown, Why};

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn holds() -> (Holds, Arc<Manual>) {
    let clock = Arc::new(Manual::default());
    (Holds::with_clock(clock.clone()), clock)
}

fn call(harness: &str, class: &str) -> Call {
    Call { at: 1, rid: 0, harness: harness.into(), account: "a".into(), model: "m".into(), effort: None, status: 200, outcome: String::new(), prompt_tokens: 0, completion_tokens: 0, ms: 1, lane_for: None, dropped: Vec::new(), waited_ms: 0, asked: None, shrunk: None, counted: None, limit: None, moved_from: None, moved_why: None, moved_via: None, resent_why: None, class: Some(class.into()), paced: None, cached_tokens: 0, dropped_thinking: 0, cost_cents: 0 }
}

// ---- the record ----

#[test]
fn a_wait_of_an_open_turn_is_shown_until_its_guard_drops() {
    let (h, clock) = holds();
    let guard = h.show_wait(&call("pi", "interactive"), "Groq", s(12), Why::Minute(8_000));
    assert!(guard.is_some());
    clock.advance(s(2));
    assert_eq!(h.waiting("pi"), Some(Shown { left: s(10), provider: "Groq".into(), why: Why::Minute(8_000) }));
    assert_eq!(h.waiting("hermes"), None, "another harness's turn is not waiting");
    drop(guard);
    assert_eq!(h.waiting("pi"), None);
}

#[test]
fn a_wait_under_three_seconds_is_not_shown_and_three_is() {
    let (h, _) = holds();
    for (ms, shown) in [(0, false), (2_999, false), (3_000, true), (40_000, true)] {
        let guard = h.show_wait(&call("pi", "interactive"), "Groq", Duration::from_millis(ms), Why::Named);
        assert_eq!((guard.is_some(), h.waiting("pi").is_some()), (shown, shown), "{ms} ms");
    }
}

#[test]
fn only_a_call_of_an_open_turn_is_shown() {
    let (h, _) = holds();
    for class in ["own", "asked", ""] {
        let guard = h.show_wait(&call("pi", class), "Groq", s(20), Why::Named);
        assert_eq!((guard.is_some(), h.waiting("pi")), (false, None), "class {class:?}");
    }
    let mut unclassed = call("pi", "interactive");
    unclassed.class = None;
    assert!(h.show_wait(&unclassed, "Groq", s(20), Why::Named).is_none());
}

#[test]
fn of_two_waits_of_one_harness_the_later_end_is_shown_and_ending_one_clears_neither_other() {
    let (h, _) = holds();
    let long = h.show_wait(&call("pi", "interactive"), "Groq", s(30), Why::Minute(8_000));
    let short = h.show_wait(&call("pi", "interactive"), "Groq", s(10), Why::Named);
    assert_eq!(h.waiting("pi").map(|w| (w.left, w.why)), Some((s(30), Why::Minute(8_000))));
    drop(short);
    assert_eq!(h.waiting("pi").map(|w| w.left), Some(s(30)), "the short one ending leaves the long one");
    let short = h.show_wait(&call("pi", "interactive"), "Groq", s(10), Why::Named);
    drop(long);
    assert_eq!(h.waiting("pi").map(|w| (w.left, w.why)), Some((s(10), Why::Named)), "the long one ending leaves the short one");
    drop(short);
    assert_eq!(h.waiting("pi"), None);
}

#[test]
fn a_wait_that_panics_is_taken_away_too() {
    let (h, _) = holds();
    let h = Arc::new(h);
    let inner = h.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _guard = inner.show_wait(&call("pi", "interactive"), "Groq", s(20), Why::Named);
        assert!(inner.waiting("pi").is_some());
        panic!("the wait broke");
    }));
    assert!(result.is_err());
    assert_eq!(h.waiting("pi"), None);
}

#[test]
fn a_wait_that_has_run_out_is_not_shown_even_if_its_guard_lives() {
    let (h, clock) = holds();
    let _guard = h.show_wait(&call("pi", "interactive"), "Groq", s(5), Why::Named);
    clock.advance(s(5));
    assert_eq!(h.waiting("pi"), None);
}

#[test]
fn the_provider_is_shown_as_every_shown_name_is_one_line_forty_characters_and_nothing_invisible() {
    let (h, _) = holds();
    let table = [
        ("Groq", "Groq"),
        ("Gro\nq\r\n  free", "Gro q free"),
        ("Gr\u{200b}o\u{202e}q\u{2060}", "Groq"),
        ("  \t ", ""),
        (&"x".repeat(60), &"x".repeat(40)),
        ("\u{7}Groq\u{0}", "Groq"),
    ];
    for (given, shown) in table {
        let _guard = h.show_wait(&call("pi", "interactive"), given, s(20), Why::Named);
        assert_eq!(h.waiting("pi").map(|w| w.provider), Some(shown.to_string()), "{given:?}");
    }
}

// ---- the gateway, against the stand-in account ----

/// Records what `waiting("pi")` says each time the gateway waits.
fn watching(r: &Rig) -> Arc<Mutex<Vec<Option<Shown>>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (holds, log) = (r.g.holds.clone(), seen.clone());
    *r.up.watch.lock().unwrap() = Some(Box::new(move || log.lock().unwrap().push(holds.waiting("pi"))));
    seen
}

/// The case of the issue: two calls, then the third that must wait for the account's minute.
fn third_call(r: &Rig) -> Call {
    let mut last = None;
    for tokens in [2_953, 3_063, 3_749] {
        last = Some(ask(r, tokens).1);
        r.clock.advance(Duration::from_millis(500));
    }
    last.unwrap()
}

#[test]
fn the_minute_a_person_waits_for_is_shown_while_it_is_waited_and_gone_after() {
    let r = rig(true, Refill::Steady);
    let _turn = r.g.holds.now.open_turn("pi");
    let seen = watching(&r);
    let row = third_call(&r);
    assert_eq!(row.status, 200);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "one wait, the third call's");
    let shown = seen[0].clone().expect("the wait is shown while it is waited");
    assert_eq!((shown.why, shown.provider.as_str()), (Why::Minute(8_000), "cloud provider"));
    assert!(shown.left > s(10) && shown.left < s(15), "{:?}", shown.left);
    assert_eq!(r.g.holds.waiting("pi"), None, "and gone once it is over");
}

#[test]
fn a_wait_a_429_named_is_shown_as_named() {
    let r = rig(true, Refill::Steady);
    let _turn = r.g.holds.now.open_turn("pi");
    let seen = watching(&r);
    *r.up.refuse_once.lock().unwrap() = Some(7);
    let (status, _) = ask(&r, 500);
    assert_eq!(status, 200);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let shown = seen[0].clone().expect("shown");
    assert_eq!((shown.why, shown.left > s(6) && shown.left <= s(8)), (Why::Named, true), "{shown:?}");
    assert_eq!(r.g.holds.waiting("pi"), None);
}

#[test]
fn a_short_named_wait_flashes_nothing() {
    let r = rig(true, Refill::Steady);
    let _turn = r.g.holds.now.open_turn("pi");
    let seen = watching(&r);
    *r.up.refuse_once.lock().unwrap() = Some(2);
    ask(&r, 500);
    assert_eq!(*seen.lock().unwrap(), vec![None], "it waited, and nothing was shown");
}

#[test]
fn a_call_with_no_turn_open_waits_without_showing() {
    let r = rig(true, Refill::Steady);
    let seen = watching(&r);
    third_call(&r);
    assert_eq!(*seen.lock().unwrap(), vec![None]);
}
