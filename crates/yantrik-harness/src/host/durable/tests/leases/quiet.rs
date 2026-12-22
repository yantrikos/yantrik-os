//! A call with no answer byte for its threshold, and a harness asking again for a cut answer (#1888).
use super::*;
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

#[test]
fn a_cut_answer_is_not_offered_again_when_the_run_already_acted() {
    for acted in [false, true] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, mut msg, _) = begin(&h, "pi");
        if acted {
            msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
            rpc(&h, protocol::EVENT, msg).unwrap();
        }
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
        let worker = h.clone();
        let until = Instant::now() + Duration::from_secs(2);
        let wait = std::thread::spawn(move || {
            worker.wait_for_cut_retry(&cancel, "The answer was cut off.", Instant::now()..until, &|| true)
        });
        if !acted {
            let end = Instant::now() + Duration::from_secs(3);
            let key = loop {
                if let Some(k) = lines(&h, &agent).1 {
                    assert_eq!(lines(&h, &agent).0.unwrap(), "The answer was cut off.");
                    break k;
                }
                assert!(Instant::now() < end);
                std::thread::sleep(Duration::from_millis(5));
            };
            h.press_retry(&key, RetryControl::Lens).unwrap();
            assert_eq!(wait.join().unwrap(), Some(true));
        } else {
            assert_eq!(wait.join().unwrap(), Some(false), "the old button is not offered after a tool ran");
            assert_eq!(lines(&h, &agent).1, None);
        }
    }
}

#[test]
fn a_pressed_send_replaces_the_half_answer_for_pi_and_hermes_and_never_after_an_action() {
    for (name, acted) in [("pi", false), ("hermes", false), ("pi", true)] {
        let desk = Desk::new();
        let h = desk.open();
        let (_agent, rx, mut msg, _) = begin(&h, name);
        if acted {
            msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
            rpc(&h, protocol::EVENT, msg).unwrap();
        }
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call(name, Some("held"), cancel.clone()).unwrap().unwrap();
        assert_eq!(h.restart_for_press(&cancel), !acted, "{name}");
        let kinds: Vec<_> = h.run_store().unwrap().events(1, 0, 100).unwrap().events.into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds.iter().filter(|k| *k == "reply_restarted").count(), usize::from(!acted));
        drop(rx);
    }
}

#[test]
fn a_replaced_half_answer_is_no_interruption_but_a_cut_of_the_replacement_still_is() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, _, _) = begin(&h, "hermes");
    let db = h.run_store().unwrap();
    // The first call was cut: started, never delivered, and no longer running.
    let first: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _gone) = h.model_call("hermes", Some("held"), first.clone()).unwrap().unwrap();
    drop(first);
    assert!(db.model_interrupted(1, &[]).unwrap());
    let second: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, delivered) = h.model_call("hermes", Some("held"), second.clone()).unwrap().unwrap();
    assert!(h.restart_for_press(&second));
    delivered();
    assert!(!db.model_interrupted(1, &[]).unwrap(), "replaced, so no seam");
}

#[test]
fn a_quiet_call_of_a_run_that_already_acted_gets_no_try_again_and_a_press_does_nothing() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, mut msg, _) = begin(&h, "pi");
    msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
    rpc(&h, protocol::EVENT, msg).unwrap();
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    assert_eq!(h.run_of(&cancel), Some(1));
    let (pressed, press) = press_counter();
    let _guard = h.quiet_line(&cancel, Instant::now(), Some(press)).unwrap();
    let (line, key) = lines(&h, &agent);
    assert!(line.unwrap().starts_with("No reply for"), "the line still says so");
    assert_eq!(key, None, "no Try again after an action");
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
}
