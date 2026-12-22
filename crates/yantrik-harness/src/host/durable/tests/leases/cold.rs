//! Restart with a display owner, including a second crash on either side of a press.
use super::*;

fn interrupted() -> (Desk, AgentId, Value) {
    let desk = Desk::new();
    *desk.owner.listeners.lock().unwrap() = Some(Vec::new());
    let h = desk.open();
    let (agent, _rx, msg, resume) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    (desk, agent, resume)
}

fn listener(desk: &Desk) -> Answer {
    let mut batch = desk.owner.listeners.lock().unwrap();
    let batch = batch.as_mut().unwrap();
    assert_eq!(batch.len(), 1);
    batch.pop().unwrap()
}

#[test]
fn second_restart_preserves_survivor_cutoff_and_late_proof_cannot_beat_the_press() {
    let (desk, agent, resume) = interrupted();
    let h = desk.open();
    let _first = listener(&desk);
    desk.tick(29_999);
    assert!(h.retry_offers().is_empty());
    drop(h);
    let h = desk.open();
    let rx = listener(&desk);
    assert!(h.retry_offers().is_empty());
    desk.tick(1);
    let key = h.retry_offers().pop().unwrap().key();
    let r = join(&h, "pi", resume);
    assert_eq!(r["resumed"], json!([]));
    let s = &r["session"];
    assert!(ask(&h, s)["offer"].is_null());
    assert!(h.take_rejoined_claims().is_empty());
    h.press_retry(&key, RetryControl::Agents).unwrap();
    assert!(h.press_retry(&key, RetryControl::Lens).is_err());
    let job = claim(&h, s, &ask(&h, s)["offer"]);
    assert_eq!(job["generation"], 2);
    assert_eq!(job["text"], "held");
    assert_eq!(h.take_rejoined_claims(), [agent]);
    assert!(matches!(rx.try_recv(), Ok(Chunk::ReplyRestarted)));
    let db = h.run_store().unwrap();
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 0);
    assert_eq!(db.attempts(1).unwrap().len(), 2);
    drop(h);
    let h = desk.open();
    desk.tick(30_000);
    assert!(h.retry_offers().is_empty());
    assert!(state(&h, 1).is_final());
}

#[test]
fn verified_survivor_wins_before_the_cutoff() {
    let (desk, _, resume) = interrupted();
    let h = desk.open();
    desk.tick(29_999);
    let r = join(&h, "pi", resume);
    assert_eq!(r["resumed"][0]["turn_id"], 1);
    desk.tick(1);
    assert!(h.retry_offers().is_empty());
    let db = h.run_store().unwrap();
    assert_eq!(db.attempts(1).unwrap().len(), 1);
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 1);
}

#[test]
fn reopening_an_offer_changes_its_key_but_never_extends_its_lifetime() {
    let (desk, _, _) = interrupted();
    let h = desk.open();
    let _first = listener(&desk);
    desk.tick(30_000);
    let old = h.retry_offers().pop().unwrap().key();
    drop(h);
    desk.tick(299_000);
    let h = desk.open();
    let _second = listener(&desk);
    let new = h.retry_offers().pop().unwrap().key();
    assert_ne!(old, new);
    assert!(h.press_retry(&old, RetryControl::Card).is_err());
    desk.tick(999);
    assert_eq!(h.retry_offers().len(), 1);
    desk.tick(1);
    assert!(h.retry_offers().is_empty());
    assert!(h.press_retry(&new, RetryControl::Lens).is_err());
    assert!(state(&h, 1).is_final());
}

#[test]
fn stop_erase_or_private_mode_retires_the_restored_offer_even_across_restart() {
    for action in ["stop", "erase", "private"] {
        let (desk, agent, _) = interrupted();
        let h = desk.open();
        desk.tick(30_000);
        let key = h.retry_offers().pop().unwrap().key();
        match action {
            "stop" => assert!(h.stop_turn(&agent, 1)),
            "erase" => { h.erase_saved_input(1).unwrap(); }
            _ => {
                h.pause(Some("private".into()));
                h.pause(None);
            }
        }
        assert!(h.press_retry(&key, RetryControl::Agents).is_err());
        drop(h);
        let h = desk.open();
        assert!(h.retry_offers().is_empty());
        assert!(h.run_store().unwrap().queued_inputs().unwrap().is_empty());
    }
}

#[test]
fn press_without_claim_and_undated_fences_never_replay_on_startup() {
    for pressed in [true, false] {
        let (desk, _, _) = interrupted();
        let h = desk.open();
        desk.tick(30_000);
        let key = h.retry_offers().pop().unwrap().key();
        if pressed {
            h.press_retry(&key, RetryControl::Card).unwrap();
        }
        drop(h);
        if !pressed {
            desk.disk.sql("UPDATE events SET payload='{\"generation\":1}' WHERE kind='fenced'");
        }
        let h = desk.open();
        assert!(h.retry_offers().is_empty());
        let s = join(&h, "pi", json!([]))["session"].clone();
        assert!(ask(&h, &s)["offer"].is_null());
        assert!(state(&h, 1).is_final());
        assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
    }
}

#[test]
fn no_cold_retry_for_an_unarmed_guard_a_possible_action_or_hermes() {
    for case in ["unarmed", "tool_guard", "hermes"] {
        let desk = Desk::new();
        *desk.owner.listeners.lock().unwrap() = Some(Vec::new());
        let h = desk.open();
        let name = if case == "hermes" { "hermes" } else { "pi" };
        let (_, _rx, msg, _) = begin(&h, name);
        if case == "tool_guard" {
            guard(&h, &msg, "guard_ready");
            guard(&h, &msg, "tool_guard");
        }
        drop(h);
        let h = desk.open();
        let rx = listener(&desk);
        desk.tick(30_000);
        assert!(h.retry_offers().is_empty());
        assert!(state(&h, 1).is_final());
        assert!(matches!(rx.try_recv(), Ok(Chunk::Failed(_))));
    }
}
