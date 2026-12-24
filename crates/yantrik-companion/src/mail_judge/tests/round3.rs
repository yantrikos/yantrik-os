//! The loop's remaining rows, the courier and the marker of cards owed.

use super::wanted_tests::DAY;
use super::*;
use crate::mail_judge::{Courier, Owed};

#[test]
fn a_friend_is_read_first_when_five_hundred_wait() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut all: Vec<Signal> = (0..500)
        .map(|i| {
            let mut s = sig(&format!("s{i:03}"), &format!("gs{i:03}"), Sender::Stranger);
            s.at = noon() as i64 - 3000 + i as i64;
            s
        })
        .collect();
    let mut f = sig("friend", "gf", Sender::Known);
    f.at = noon() as i64 - 90_000;
    all.push(f);
    put(&c, all);
    let w = round(&mem, &c, &p, noon());
    assert_eq!(entry(&c, "gf").state, State::WaitingPerson, "the friend was judged in the first pass");
    assert!(w.cards.iter().any(|k| k.interrupt));
    assert_eq!(p.reads(), PER_PASS, "ten in a pass");
}

#[test]
fn a_pass_ends_after_its_time_whatever_is_left() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..10).map(|i| sig(&format!("m{i}"), &format!("g{i}"), Sender::Known)).collect());
    turn(&mem, &c, noon());
    p.late_after.store(3, Ordering::SeqCst);
    pass(&mem, &p);
    assert_eq!(p.reads(), 3, "the pass ended after its time");
    p.late_after.store(usize::MAX, Ordering::SeqCst);
    pass(&mem, &p);
    assert_eq!(p.reads(), 3 + 7, "what was left is read at the next");
}

#[test]
fn a_model_that_fails_leaves_the_mail_waiting_for_a_day_and_then_it_could_not_be_judged() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers((0..40).map(|_| Ans::Failed).collect());
    let came = noon() - 600.0;
    for k in 0..6 {
        round(&mem, &c, &p, noon() + k as f64 * 3600.0);
    }
    assert_eq!(entry(&c, "g1").state, State::WaitingModel, "six hours of a model that is down is not the end of the mail");
    assert!(p.questions() >= 6, "tried again each pass: {}", p.questions());
    let w = round(&mem, &c, &p, came + 25.0 * 3600.0);
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some("No AI you allow for your mail read it."));
    assert_eq!(summary(&w).0, "1 more mail I could not judge", "{w:?}");
}

#[test]
fn a_model_back_before_the_day_is_over_judges_the_mail() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers(vec![Ans::Failed, Ans::Failed, Ans::Failed]);
    for k in 0..3 {
        round(&mem, &c, &p, noon() + k as f64 * 600.0);
    }
    let w = round(&mem, &c, &p, noon() + 4.0 * 3600.0);
    assert_eq!(w.cards.len(), 1, "{w:?}");
}

#[test]
fn a_model_that_keeps_failing_counts_for_every_mail_of_the_pass_and_starves_nobody() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..15).map(|i| at_time(sig(&format!("m{i:02}"), &format!("g{i:02}"), Sender::Known), noon() - 1000.0 + i as f64)).collect());
    p.answers((0..200).map(|_| Ans::Failed).collect());
    turn(&mem, &c, noon());
    pass(&mem, &p);
    assert_eq!(p.questions(), PER_PASS, "every mail of the pass was tried, not the first alone");
    // The ones that were tried go behind the ones not yet tried.
    p.answers(Vec::new());
    let before = p.questions();
    pass(&mem, &p);
    assert_eq!(p.questions() - before, 10);
    let w = turn(&mem, &c, noon());
    assert_eq!(w.cards.len(), 8, "the fresh five were judged in the second pass, with five of the others: {w:?}");
    assert!((10..15).all(|i| entry(&c, &format!("g{i:02}")).state == State::WaitingPerson), "the newest five, fresh at the second pass, were not starved");
}

fn at_time(mut s: Signal, when: f64) -> Signal {
    s.at = when as i64;
    s
}

#[test]
fn a_mail_that_panics_the_judge_is_counted_marked_unjudged_and_the_pass_goes_on() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("boom", "g2", Sender::Known), sig("c", "g3", Sender::Known)]);
    *p.panic_on.lock().unwrap() = Some("boom".into());
    let w = round(&mem, &c, &p, noon());
    assert_eq!(mem.panics(), 1, "counted");
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
    assert_eq!(entry(&c, "g3").state, State::WaitingPerson, "the pass went on");
    assert_eq!(store::reason_of(&c, entry(&c, "g2").id).as_deref(), Some("No AI you allow for your mail read it."), "marked as could not be judged");
    assert_eq!(w.cards.len(), 2);
}

#[test]
fn the_panic_hook_keeps_the_message_of_a_guarded_read_out_of_stderr() {
    use std::panic;
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let before = panic::take_hook();
    panic::set_hook(Box::new(super::super::guard::hook(Box::new(move |info| {
        let msg = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        sink.lock().unwrap().push(msg);
    }))));
    let caught = super::super::guard::guarded(|| -> u8 { panic!("slice of {MARK} at byte 5") });
    let loose = panic::catch_unwind(|| panic!("outside {MARK2}"));
    panic::set_hook(before);
    assert!(caught.is_none());
    assert!(loose.is_err());
    let seen = seen.lock().unwrap().join("\n");
    assert!(!seen.contains(MARK), "the guarded message reached the hook underneath: {seen}");
    assert!(seen.contains(MARK2), "a panic outside the guard is reported as it was: {seen}");
}

const MARK2: &str = "OUTSIDE-THE-GUARD";

#[test]
fn clear_takes_what_the_judge_said_with_it_and_off_then_on_starts_from_nothing() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    assert_eq!(round(&mem, &c, &p, noon()).cards.len(), 1);
    let rows = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(rows("mail_told"), 1);
    clear(&c);
    assert_eq!(rows("mail_told"), 0);
    assert!(want(&c, noon(), RUN + 1).cards.is_empty());
    // None of the tables the first rounds had is left: nothing but the one.
    let old: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('mail_news', 'mail_more')", [], |r| r.get(0)).unwrap();
    assert_eq!(old, 0, "there is no second ledger");
}

// ---- the courier ------------------------------------------------------------------------------------------

fn want_one(c: &Connection, mem: &Memory, p: &Fake) -> Wanted {
    put(c, vec![sig("a", "g1", Sender::Known)]);
    round(mem, c, p, noon())
}

fn held(w: &Wanted) -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({ "held": w.ids(), "complete": true }))
}

#[test]
fn the_set_is_sent_once_after_every_start_and_whenever_it_differs_from_what_the_service_confirmed() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let w = want_one(&c, &mem, &p);
    let mut courier = Courier::new();
    assert!(courier.due(&w), "once after every start");
    assert!(courier.answered(&w, &held(&w)));
    assert!(!courier.due(&w), "the service holds it");
    assert!(!courier.due(&round(&mem, &c, &p, noon() + 1.0)), "the same set again is not sent");
    // News, a lost call, a dead service, an answer that holds something else, an incomplete one: due again.
    put(&c, vec![{ let mut s = sig("b", "g1", Sender::Known); s.at = noon() as i64 - 100; s }]);
    let news = round(&mem, &c, &p, noon() + 2.0);
    assert!(courier.due(&news));
    for bad in [Err("down".to_string()), Ok(serde_json::json!({ "held": [], "complete": true })), Ok(serde_json::json!({ "held": news.ids(), "complete": false })), Ok(serde_json::json!({})), Ok(serde_json::json!({ "held": [1], "complete": true }))] {
        assert!(!courier.answered(&news, &bad), "{bad:?}");
        assert!(courier.due(&news), "{bad:?}");
    }
    assert!(courier.answered(&news, &held(&news)));
    assert!(!courier.due(&news));
    courier.forget();
    assert!(courier.due(&news), "a restart");
    // The empty set is a set like the others.
    assert!(courier.due(&Wanted::default()));
    assert!(courier.answered(&Wanted::default(), &Ok(serde_json::json!({ "held": [], "complete": true }))));
    assert!(!courier.due(&Wanted::default()));
}

#[test]
fn the_call_carries_the_whole_set_and_nothing_that_counts_up() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let w = want_one(&c, &mem, &p);
    let v = super::super::sync::params(&w, (1, 1));
    assert_eq!(v["kind"], "set");
    assert_eq!(v["cards"].as_array().unwrap().len(), 1);
    assert_eq!(v["cards"][0]["rev"], w.cards[0].rev);
    assert!(v["more"].is_null());
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["cards", "kind", "more", "order"], "no card, withdraw or supersedes; one order number that only grows: {v}");
    assert_eq!(super::super::sync::params(&Wanted::default(), (1, 1))["cards"], serde_json::json!([]));
}

#[test]
fn off_is_the_empty_set_owed_until_confirmed_also_across_a_restart() {
    let dir = std::env::temp_dir().join(format!("mail-owed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("mail_sense_state.json");
    let owed = Owed::beside(&state);
    owed.settle();
    assert!(!owed.is_owed(), "nothing owed before a card was ever asked for");
    assert!(owed.mark());
    assert!(Owed::beside(&state).is_owed(), "a restart finds it");
    assert!(owed.mark(), "marking twice is fine");
    owed.settle();
    assert!(!Owed::beside(&state).is_owed());
    let _ = std::fs::remove_dir_all(&dir);
    // A marker that cannot be written means no card is asked for.
    assert!(!Owed::new(&dir.join("no-such-dir").join("owed")).mark());
    let _ = DAY;
}
