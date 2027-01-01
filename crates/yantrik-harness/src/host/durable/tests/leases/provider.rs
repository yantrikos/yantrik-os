use super::*;
use std::time::{Duration, Instant};

fn wait_key(h: &Host, agent: &AgentId) -> String {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        let (lines, keys) = h.waiting_snapshot();
        if let Some(key) = keys.get(agent) {
            assert_eq!(lines[agent], "Hold");
            assert_eq!(keys.len(), 1);
            return key.clone();
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn one_live_call_one_press_and_an_independent_sibling() {
    let desk = Desk::new();
    let h = desk.open();
    let (one, _rx, msg, _) = begin(&h, "pi");
    let two = h.start_agent("pi").unwrap();
    let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
    let session = &msg["session"];
    assert_eq!(claim(&h, session, &ask(&h, session)["offer"])["text"], "second");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let other: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    assert_eq!(
        h.wait_for_model_retry(&other, "Hold", false, Instant::now()..until, &|| true),
        None
    );
    let worker = h.clone();
    let wait = std::thread::spawn(move || {
        worker.wait_for_model_retry(&cancel, "Hold", false, Instant::now()..until, &|| true)
    });
    let key = wait_key(&h, &one);
    // Another call of the same turn (a helper, a side question) goes on while one is held. It gets no
    // question of its own, so its client is handed the provider's answer.
    let side: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, side_done) = h.model_call("pi", Some("held"), side.clone()).unwrap().unwrap();
    assert_eq!(h.wait_for_model_retry(&side, "Side", false, Instant::now()..until, &|| true), None);
    let (sibling, finish) = h.model_call("pi", Some("second"), other).unwrap().unwrap();
    assert_eq!(sibling, two);
    finish();
    side_done();
    assert!(h.press_retry(&key, RetryControl::Card).is_err());
    h.press_retry(&key, RetryControl::Lens).unwrap();
    assert!(h.press_retry(&key, RetryControl::Agents).is_err());
    assert_eq!(wait.join().unwrap(), Some(true));
    done();
    assert!(h.waiting_snapshot().1.is_empty());
    let db = h.run_store().unwrap();
    assert_eq!(db.attempts(1).unwrap().len(), 1);
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 1);
}

#[test]
fn pressing_before_retry_after_cannot_outlive_the_lease() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (_, _done) = h.model_call("pi", Some("held"), cancel.clone()).unwrap().unwrap();
    let worker = h.clone();
    let ready = Instant::now() + Duration::from_secs(1);
    let until = ready + Duration::from_secs(5);
    let wait =
        std::thread::spawn(move || worker.wait_for_model_retry(&cancel, "Hold", false, ready..until, &|| true));
    let key = wait_key(&h, &agent);
    h.press_retry(&key, RetryControl::Lens).unwrap();
    assert!(h.waiting_snapshot().1.is_empty());
    desk.tick(60_001);
    assert_eq!(wait.join().unwrap(), Some(false));
    assert!(Instant::now() >= ready);
}

#[test]
fn expired_or_stopped_lease_cannot_release_a_held_send() {
    for stop in [false, true] {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, _, _) = begin(&h, "hermes");
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let (_, _done) = h.model_call("hermes", Some("held"), cancel.clone()).unwrap().unwrap();
        let worker = h.clone();
        let until = Instant::now() + Duration::from_secs(5);
        let wait = std::thread::spawn(move || {
            worker.wait_for_model_retry(&cancel, "Hold", true, Instant::now()..until, &|| true)
        });
        let key = wait_key(&h, &agent);
        if stop {
            assert!(h.stop_turn(&agent, 1));
        } else {
            desk.tick(60_001);
        }
        assert!(h.press_retry(&key, RetryControl::Agents).is_err());
        assert_eq!(wait.join().unwrap(), Some(false));
    }
}
