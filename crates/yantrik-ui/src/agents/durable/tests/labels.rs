//! The durable cancellation is authoritative even if the session file predates Stop.
use super::*;
use crate::agents::durable::recovery as recovery_message;
use crate::agents::{self, State, Store};
use crate::wire::lens_queue::{self, Composer};

fn connect(host: &Host, id: &str) -> String {
    let params = json!({"id": id, "name": format!("Mind {id}"), "conversations": true});
    call(host, protocol::ATTACH, params).unwrap()["session"].as_str().unwrap().into()
}

fn recovered(desk: &Desk, id: &str, lens: bool) -> (Host, recovery_message::Restored) {
    let h = desk.open();
    connect(&h, id);
    let agent = h.ensure_main(id).unwrap();
    let meta = AgentMeta::new(agent.clone(), "Test Mind");
    let (_rx, key) = send_visible(&h, &meta, Turn::typed("request"), None, None, "request", lens).unwrap();
    drop(h);
    let h = desk.open();
    sweep(&h);
    let r = take_restored(&h).pop().unwrap();
    assert_eq!(Some(&r.key), key.as_ref());
    agents::store().upsert_agent(meta);
    agents::store().open_submission(&agent, &r.prompt, Some(&r.key), lens);
    if lens {
        lens_queue::restore(agent, r.id);
    }
    (h, r)
}

fn state(agent: &AgentId) -> State {
    agents::store().read(|s| s.agent(agent).unwrap().state)
}

#[test]
fn a_queued_stop_before_or_after_reattach_needs_no_harness_ack() {
    for (id, attached) in [("stop-away", false), ("stop-back", true)] {
        let desk = Desk::new();
        let (h, r) = recovered(&desk, id, attached);
        if attached {
            connect(&h, id);
            assert!(h.stop_turn(&r.agent, r.id));
        } else {
            assert!(h.stop_agent(&r.agent));
        }
        let answer = agents::feed::follow(r.agent.clone(), r.answer, true).unwrap();
        let timeout = std::time::Duration::from_secs(5);
        assert!(matches!(answer.recv_timeout(timeout), Ok(yantrik_harness::Chunk::Failed(_))));
        assert!(matches!(answer.recv_timeout(timeout), Err(std::sync::mpsc::RecvTimeoutError::Disconnected)));
        assert_eq!(state(&r.agent), State::Stopping);
        sweep(&h);
        assert_eq!(state(&r.agent), State::Stopped);
        if !attached {
            connect(&h, id);
        }
        sweep(&h);
        assert_eq!(state(&r.agent), State::Stopped);
        agents::store().read(|s| {
            let turn = &s.agent(&r.agent).unwrap().turns[0];
            assert!(!turn.items.iter().any(|item| matches!(item, model::Item::Note(n) if n.contains("failed"))));
        });
        let dir = tempfile::tempdir().unwrap();
        let mut saved = Store::new();
        saved.open_saved(&r.agent, &r.prompt, &r.key, r.lens);
        saved.close_turn_stopped(&r.agent);
        saved.save(dir.path()).unwrap();
        let mut saved = Store::load(dir.path(), Box::new(model::now));
        assert_eq!(saved.unsettled_submissions(true), vec![(r.agent.clone(), 1, r.key.clone())]);
        saved.settle_saved_stop(&r.agent, 1, &r.key);
        saved.save(dir.path()).unwrap();
        let reloaded = Store::load(dir.path(), Box::new(model::now));
        assert_eq!(reloaded.agent(&r.agent).unwrap().state, State::Stopped);
        assert!(h.run_store().unwrap().attempts(r.id).unwrap().is_empty());
    }
}

#[test]
fn a_restart_between_stop_and_session_save_corrects_only_that_submission() {
    let desk = Desk::new();
    let (h, r) = recovered(&desk, "stop-stale", false);
    let dir = tempfile::tempdir().unwrap();
    let mut saved = Store::new();
    saved.open_saved(&r.agent, &r.prompt, &r.key, false);
    saved.save(dir.path()).unwrap();
    assert!(h.stop_agent(&r.agent));
    drop(h);
    let reloaded = Store::load(dir.path(), Box::new(model::now));
    assert!(reloaded.agent(&r.agent).unwrap().turns[0].lost);
    let h = desk.open();
    connect(&h, r.agent.harness());
    let db = h.run_store().unwrap();
    assert!(db.cancelled_before_delivery(&scope(&r.agent), &r.key).unwrap());
    assert!(!db.cancelled_before_delivery(&scope(&r.agent), "another").unwrap());
    agents::store().set_state(&r.agent, State::HarnessGone);
    sweep(&h);
    assert_eq!(state(&r.agent), State::Stopped);
    let mut saved = reloaded;
    let submissions = saved.unsettled_submissions(true);
    assert_eq!(submissions, vec![(r.agent.clone(), 1, r.key.clone())]);
    for (agent, n, key) in submissions {
        if db.cancelled_before_delivery(&scope(&agent), &key).unwrap() {
            saved.settle_saved_stop(&agent, n, &key);
        }
    }
    let a = saved.agent(&r.agent).unwrap();
    assert_eq!(a.state, State::Stopped);
    assert!(!a.turns[0].lost);
    assert!(a.status.is_empty());
    saved.open_saved(&r.agent, &r.prompt, "another", false);
    saved.settle_saved_stop(&r.agent, 1, &r.key);
    assert_eq!(saved.agent(&r.agent).unwrap().state, State::Thinking);
}

#[test]
fn a_stop_after_delivery_still_needs_the_harness() {
    let desk = Desk::new();
    let (h, r) = recovered(&desk, "stop-delivered", false);
    let s = connect(&h, r.agent.harness());
    assert_eq!(poll(&h, &s)["turn_id"], r.id);
    assert!(h.stop_turn(&r.agent, r.id));
    agents::store().close_turn_stopped(&r.agent);
    let db = h.run_store().unwrap();
    assert_eq!(db.run(r.id).unwrap().unwrap().state, RunState::Cancelled);
    assert_eq!(db.attempts(r.id).unwrap().len(), 1);
    assert!(!db.cancelled_before_delivery(&scope(&r.agent), &r.key).unwrap());
    sweep(&h);
    assert_eq!(state(&r.agent), State::Stopping);
}

#[test]
fn a_delivered_turn_keeps_a_real_disconnect() {
    let desk = Desk::new();
    let (h, r) = recovered(&desk, "stop-gone", false);
    let s = connect(&h, r.agent.harness());
    assert_eq!(poll(&h, &s)["turn_id"], r.id);
    call(&h, protocol::DETACH, json!({"session":s})).unwrap();
    agents::store().set_state(&r.agent, State::HarnessGone);
    sweep(&h);
    assert_eq!(state(&r.agent), State::HarnessGone);
    assert!(!h.run_store().unwrap().cancelled_before_delivery(&scope(&r.agent), &r.key).unwrap());
}

#[test]
fn the_recovered_header_follows_the_turn_without_switching_the_answerer() {
    let desk = Desk::new();
    let (h, r) = recovered(&desk, "header-saved", true);
    connect(&h, "header-first");
    connect(&h, "header-second");
    for active in ["header-first", "header-second"] {
        h.set_active(active).unwrap();
        let composer = Composer::for_host(&h);
        assert_eq!(composer.recovered_header(), ("header-saved", "Test Mind"));
        assert_eq!(composer.turn_id, Some(r.id));
        assert_eq!(h.active_id(), active);
    }
    let s = connect(&h, r.agent.harness());
    assert_eq!(poll(&h, &s)["turn_id"], r.id);
    assert_eq!(Composer::for_host(&h).recovered_header(), ("header-saved", "Test Mind"));
    call(&h, protocol::COMPLETE, json!({"session":s, "turn_id":r.id})).unwrap();
    agents::store().close_turn(&r.agent, true);
    let composer = Composer::for_host(&h);
    assert_eq!(composer.recovered_header(), ("", ""));
    assert_eq!(composer.agent.unwrap().harness(), "header-second");
    assert_eq!(composer.mind, "Mind header-second");
    assert_eq!(h.active_id(), "header-second");
}
