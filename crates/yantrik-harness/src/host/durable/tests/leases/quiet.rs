//! A call with no answer byte for its threshold, and a harness asking again for a cut answer (#1888).
use super::*;
use crate::Chunk;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

fn lines(h: &Host, agent: &AgentId) -> (Option<String>, Option<String>) {
    let (lines, keys) = h.waiting_snapshot();
    (lines.get(agent).cloned(), keys.get(agent).cloned())
}

fn press_counter() -> (Arc<AtomicUsize>, Arc<dyn Fn() + Send + Sync>) {
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    (n, Arc::new(move || { c.fetch_add(1, Ordering::SeqCst); }))
}

#[test]
fn a_quiet_call_counts_on_the_turns_line_and_one_press_asks_the_gateway_once() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    assert_eq!(lines(&h, &agent), (None, None), "nothing at rest");
    let (pressed, press) = press_counter();
    let guard = h.quiet_line(&cancel, Instant::now() - Duration::from_secs(45), Some(press)).unwrap();
    let (line, key) = lines(&h, &agent);
    let line = line.unwrap();
    assert!(line.starts_with("No reply for 4") && line.ends_with(" seconds."), "{line}");
    let key = key.unwrap();
    assert!(h.press_retry(&key, RetryControl::Card).is_err(), "a pointer only");
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
    h.press_retry(&key, RetryControl::Agents).unwrap();
    assert!(h.press_retry(&key, RetryControl::Lens).is_err(), "one press");
    assert_eq!(pressed.load(Ordering::SeqCst), 1);
    drop(guard);
    assert_eq!(lines(&h, &agent), (None, None), "bytes came again, or the call ended");
}

#[test]
fn a_quiet_call_that_cannot_be_asked_again_says_so_and_offers_only_stop() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "hermes");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("hermes", Some("held"), cancel.clone()).unwrap().unwrap();
    let _guard = h.quiet_line(&cancel, Instant::now(), None).unwrap();
    let (line, key) = lines(&h, &agent);
    assert!(line.unwrap().starts_with("No reply for"));
    assert_eq!(key, None, "no Try again: Hermes does not ask again once text was shown");
}

#[test]
fn stop_and_an_expired_lease_take_the_button_away_and_the_press_with_it() {
    for stop in [true, false] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, _, _) = begin(&h, "pi");
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
        let (pressed, press) = press_counter();
        let _guard = h.quiet_line(&cancel, Instant::now(), Some(press)).unwrap();
        let key = lines(&h, &agent).1.unwrap();
        if stop {
            assert!(h.stop_turn(&agent, 1));
            assert_eq!(lines(&h, &agent).1, None);
        } else {
            desk.tick(60_001);
        }
        assert!(h.press_retry(&key, RetryControl::Agents).is_err());
        assert_eq!(pressed.load(Ordering::SeqCst), 0, "nothing after Stop, nothing on a lost lease");
    }
}

#[test]
fn a_press_in_private_mode_does_nothing() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    let (pressed, press) = press_counter();
    let _guard = h.quiet_line(&cancel, Instant::now(), Some(press)).unwrap();
    let key = lines(&h, &agent).1.unwrap();
    h.pause(Some("Private mode is on.".into()));
    assert!(h.press_retry(&key, RetryControl::Lens).is_err());
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
}



fn text_of(rx: Answer) -> String {
    crate::collect(rx).unwrap()
}

#[test]
fn an_answer_cut_after_text_ends_there_and_the_person_may_ask_for_a_new_attempt_for_pi_and_hermes() {
    for (name, pressed) in [("pi", false), ("pi", true), ("hermes", false), ("hermes", true)] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, rx, mut msg, _) = begin(&h, name);
        if name == "pi" {
            guard(&h, &msg, "guard_ready");
        }
        msg["delta"] = "1 2 3 4".into();
        rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
        let stopped = Arc::new(AtomicUsize::new(0));
        let seen = stopped.clone();
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { seen.fetch_add(1, Ordering::SeqCst); });
        let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        assert_eq!(h.run_of(&cancel), Some((1, 1)));
        h.answer_cut(&cancel, pressed);
        assert_eq!(stopped.load(Ordering::SeqCst), 0, "{name}: the call being answered is not stopped by the cut");
        // The half answer stays on its stream, which stays open, with one line on the turn.
        assert!(matches!(rx.try_recv(), Ok(Chunk::Text(t)) if t == "1 2 3 4"));
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
        assert_eq!(lines(&h, &agent).0.as_deref().map(|l| l.starts_with("The answer was cut off") || l == "Reconnecting…"), Some(true), "{name}");
        let offer = h.retry_offers().pop();
        if pressed {
            assert!(offer.is_none(), "the press was the person's, and is already spent");
        } else {
            let offer = offer.expect("offered");
            assert_eq!(lines(&h, &agent), (Some("The answer was cut off.".into()), Some(offer.key())));
            h.press_retry(&offer.key(), RetryControl::Lens).unwrap();
            assert!(h.press_retry(&offer.key(), RetryControl::Agents).is_err(), "one press");
        }
        // The harness is given the turn again from the person's message, once, as attempt 2.
        let session = join(&h, name, json!([]))["session"].clone();
        let o = ask(&h, &session)["offer"].clone();
        let job = claim(&h, &session, &o);
        assert_eq!((job["generation"].clone(), job["text"].clone()), (json!(2), json!("held")), "{name}");
        let db = h.run_store().unwrap();
        assert_eq!(db.attempts(1).unwrap().len(), 2);
        let mut next = json!({"turn_id":1,"session":session,"lease":{"generation":2,"proof":"a".repeat(64)},"delta":"1 2 3 4 5"});
        rpc(&h, protocol::CHUNK, next.clone()).unwrap();
        next["delta"] = Value::Null;
        rpc(&h, protocol::COMPLETE, next).unwrap();
        // The new answer replaces the half one by the mark that exists for it.
        assert_eq!(db.reply_text(1).unwrap(), "1 2 3 4 5", "{name}");
        assert!(!db.model_interrupted(1, &[]).unwrap(), "a replaced half answer is no seam");
        assert_eq!(text_of(rx), "1 2 3 4 5");
    }
}

#[test]
fn an_answer_cut_after_an_action_has_no_button_and_says_so() {
    for name in ["pi", "hermes"] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, rx, mut msg, _) = begin(&h, name);
        msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
        rpc(&h, protocol::EVENT, msg).unwrap();
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        h.answer_cut(&cancel, true);
        assert!(h.retry_offers().is_empty(), "{name}");
        assert_eq!(lines(&h, &agent), (None, None));
        let why = crate::collect(rx).unwrap_err();
        // Hermes's own interrupted-reply warning is the one a cut Hermes call already carries.
        let said = if name == "pi" { "cut off" } else { "interrupted" };
        assert!(why.contains(said) && why.contains("Check"), "{name}: {why}");
    }
}

#[test]
fn stop_and_private_make_a_cut_hand_nothing_to_the_person() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    assert!(h.stop_turn(&agent, 1));
    h.answer_cut(&cancel, false);
    assert!(h.retry_offers().is_empty());
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    h.pause(Some("Private mode is on.".into()));
    h.answer_cut(&cancel, true);
    assert!(h.retry_offers().is_empty());
}
