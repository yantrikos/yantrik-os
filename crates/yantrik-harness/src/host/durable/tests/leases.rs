//! Hold the reply or kill the shell at the same boundaries as the desktop walk.
use super::*;
use crate::run_store::LeaseClock;
use std::sync::atomic::AtomicI64;

mod cold;
mod keys;

struct Desk {
    disk: Disk,
    owner: Arc<Owner>,
    now: Arc<AtomicI64>,
    live: Arc<AtomicBool>,
}
impl Desk {
    fn new() -> Self {
        Self {
            disk: Disk::new(),
            owner: Arc::default(),
            now: Arc::new(AtomicI64::new(100)),
            live: Arc::new(AtomicBool::new(true)),
        }
    }
    fn open(&self) -> Host {
        let (now, live) = (self.now.clone(), self.live.clone());
        let mut h = Host::new(vec![]).with_liveness(move |_| live.load(Ordering::SeqCst));
        h.boot_clock = Arc::new(move || LeaseClock {
            boot: [1; 16],
            elapsed_ms: now.load(Ordering::SeqCst),
        });
        h.with_required_runs(
            Some(Arc::new(RunStore::open(&self.disk.0).unwrap())),
            self.owner.clone(),
        )
    }
    fn tick(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }
}
fn rpc(h: &Host, method: &str, params: Value) -> Result<Value, String> {
    h.handle_from(method, &params, Some(99), Some(42))
}
fn join(h: &Host, name: &str, resume: Value) -> Value {
    rpc(
        h,
        protocol::ATTACH,
        json!({"id":name,"name":name,"turn_leases":1,"conversations":true,"resume":resume}),
    )
    .unwrap()
}
fn ask(h: &Host, s: &Value) -> Value {
    rpc(h, protocol::POLL, json!({"session":s})).unwrap()
}
fn claim(h: &Host, s: &Value, offer: &Value) -> Value {
    let mut claim = offer.clone();
    claim["proof"] = "a".repeat(64).into();
    rpc(h, protocol::POLL, json!({"session":s,"claim":claim})).unwrap()
}
fn begin(h: &Host, name: &str) -> (AgentId, Answer, Value, Value) {
    let s = join(h, name, json!([]))["session"].clone();
    let agent = h.ensure_main(name).unwrap();
    let rx = h.send_to(&agent, Turn::typed("held")).unwrap();
    let offer = ask(h, &s)["offer"].clone();
    let job = claim(h, &s, &offer);
    assert_eq!(job["text"], "held");
    let lease = json!({"generation":1,"proof":"a".repeat(64),"agent_token":job["agent_token"],"session":s});
    let msg = json!({"turn_id":1,"session":s,"lease":lease});
    let resume = json!([{"conversation":"main","turn_id":1,"agent_token":job["agent_token"],"lease":lease}]);
    assert!(h.run_store().unwrap().lease(1).unwrap().unwrap().replay_blocked);
    (agent, rx, msg, resume)
}

#[test]
fn held_poll_thaws_after_stop_without_spending_an_attempt() {
    let desk = Desk::new();
    let h = desk.open();
    let s = join(&h, "pi", json!([]))["session"].clone();
    let agent = h.ensure_main("pi").unwrap();
    let waiter = h.clone();
    let request = json!({"session":s,"wait":true});
    let held = std::thread::spawn(move || rpc(&waiter, protocol::POLL, request).unwrap());
    let end = Instant::now() + Duration::from_secs(3);
    while h.held_polls() == 0 {
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    let _rx = h.send_to(&agent, Turn::typed("not yet")).unwrap();
    let reply = held.join().unwrap();
    assert!(reply["offer"].is_object() && reply.get("turn_id").is_none() && reply.get("text").is_none());
    assert!(h.stop_turn(&agent, 1));
    assert!(claim(&h, &s, &reply["offer"])["turn_id"].is_null());
    assert!(h.run_store().unwrap().attempts(1).unwrap().is_empty());
    assert_eq!(state(&h, 1), RunState::Cancelled);
}

#[test]
fn a_stale_offer_cannot_spend_the_current_head_or_deliver_twice() {
    let desk = Desk::new();
    let h = desk.open();
    let s = join(&h, "pi", json!([]))["session"].clone();
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::typed("only once")).unwrap();
    let offer = ask(&h, &s)["offer"].clone();
    desk.tick(10_000);
    let mut req = json!({"session":s,"claim":offer});
    req["claim"]["proof"] = "a".repeat(64).into();
    assert!(rpc(&h, protocol::POLL, req).is_err());
    assert_eq!(state(&h, 1), RunState::Accepted);
    let offer = ask(&h, &s)["offer"].clone();
    assert_eq!(claim(&h, &s, &offer)["turn_id"], 1);
    let receipt = rpc(
        &h,
        protocol::POLL,
        json!({"session":s,"claim_status":{"turn_id":1,"proof":"a".repeat(64)}}),
    )
    .unwrap();
    assert_eq!(receipt, json!({"claimed":1,"generation":1}));
    assert!(claim(&h, &s, &offer)["text"].is_null());
    assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
}

#[test]
fn pi_stopped_between_restarts_cannot_publish_on_thaw() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, mut msg, resume) = begin(&h, "pi");
    drop(h);
    let h = desk.open();
    assert_eq!(h.live_turn(&agent), Some(1));
    assert!(h.stop_turn(&agent, 1));
    drop(h);
    let h = desk.open();
    assert_eq!(state(&h, 1), RunState::Cancelled);
    let r = join(&h, "pi", resume);
    assert_eq!(r["resumed"], json!([]));
    assert_eq!(r["refused"].as_array().unwrap().len(), 1);
    msg["delta"] = "late".into();
    assert_eq!(rpc(&h, protocol::CHUNK, msg.clone()).unwrap()["dropped"], true);
    assert!(rpc(&h, protocol::COMPLETE, msg).is_err());
    let db = h.run_store().unwrap();
    assert_eq!(db.fenced_output_count(1).unwrap(), 1);
    assert_eq!(db.next_run_id().unwrap(), 2);
    assert!(h.take_resumed().is_empty());
}

#[test]
fn hermes_proves_its_flight_after_two_restarts_and_keeps_the_same_question() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, rx, mut msg, resume) = begin(&h, "hermes");
    msg["delta"] = "first".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    assert!(matches!(rx.recv().unwrap(), Chunk::Text(_)));
    msg["event"] = json!({"kind":"request","request_id":"q","prompt":"Proceed?","options":["Yes","No"]});
    rpc(&h, protocol::EVENT, msg.clone()).unwrap();
    drop(h);
    drop(desk.open());
    desk.tick(15_000);
    let h = desk.open();
    let r = join(&h, "hermes", resume);
    assert_eq!(r["resumed"][0]["turn_id"], 1, "{r}");
    let mut restored = h.take_resumed();
    assert_eq!(restored.len(), 1);
    let rx = restored.pop().unwrap().answer;
    assert!(matches!(rx.try_recv(), Ok(Chunk::Event(_))));
    let db = h.run_store().unwrap();
    assert_eq!(db.attempts(1).unwrap().len(), 1);
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 1);
    assert_eq!(db.next_run_id().unwrap(), 2);
    msg["session"] = r["session"].clone();
    assert!(rpc(&h, protocol::CHUNK, msg.clone()).is_err());
    msg["lease"]["generation"] = 2.into();
    msg["lease"]["proof"] = r["resumed"][0]["proof"].clone();
    h.answer(1, "q", &json!("Yes"), true).unwrap();
    assert_eq!(ask(&h, &r["session"])["answers"][0]["answer"], "Yes");
    msg["delta"] = "last".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert!(matches!(rx.recv().unwrap(),Chunk::Text(t) if t=="last"));
    assert_eq!(state(&h, 1), RunState::Done);
}

#[test]
fn a_poll_never_renews_and_fencing_withdraws_the_card_and_token() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, mut msg, _) = begin(&h, "pi");
    msg["event"] = json!({"kind":"request","request_id":"q","prompt":"Proceed?","options":["Yes","No"]});
    rpc(&h, protocol::EVENT, msg.clone()).unwrap();
    desk.tick(20_000);
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    desk.tick(59_999);
    ask(&h, &msg["session"]);
    assert_eq!(state(&h, 1), RunState::WaitingOnPerson);
    desk.tick(1);
    ask(&h, &msg["session"]);
    assert!(h.run_store().unwrap().pending_requests(1).unwrap().is_empty());
    assert_eq!(state(&h, 1), RunState::Orphaned);
    assert_eq!(*desk.owner.fenced.lock().unwrap(), vec![agent]);
    assert!(h
        .agent_for_token(msg["lease"]["agent_token"].as_str().unwrap())
        .is_none());
    assert!(rpc(&h, protocol::EVENT, msg).is_err());
}

#[test]
fn confirmed_death_revokes_the_tool_credential_without_a_heartbeat_wait() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, msg, _) = begin(&h, "pi");
    let token = msg["lease"]["agent_token"].as_str().unwrap();
    assert!(h.parent_flight(&agent, token).is_some());
    desk.live.store(false, Ordering::SeqCst);
    assert!(h.agent_for_token(token).is_none());
    assert_eq!(state(&h, 1), RunState::Orphaned);
    assert_eq!(*desk.owner.fenced.lock().unwrap(), vec![agent]);
}

#[test]
fn stop_and_complete_have_one_winner() {
    for _ in 0..8 {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, _rx, msg, _) = begin(&h, "pi");
        let cancel = h.clone();
        let stop = std::thread::spawn(move || cancel.stop_turn(&agent, 1));
        let done = rpc(&h, protocol::COMPLETE, msg).is_ok();
        assert_ne!(done, stop.join().unwrap());
        assert_eq!(
            state(&desk.open(), 1),
            if done { RunState::Done } else { RunState::Cancelled }
        );
    }
}

#[test]
fn a_stale_generation_cannot_finish_or_send_a_notice() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, mut msg, resume) = begin(&h, "hermes");
    let fresh = join(&h, "hermes", resume);
    assert_eq!(fresh["resumed"][0]["generation"], 2);
    msg["session"] = fresh["session"].clone();
    assert!(rpc(&h, protocol::COMPLETE, msg.clone()).is_err());
    msg["event"] = json!({"kind":"notice","text":"too late"});
    assert!(rpc(&h, protocol::EVENT, msg).is_err());
    assert_eq!(state(&h, 1), RunState::Running);
}

#[test]
fn only_a_live_holder_can_admit_a_child_and_stop_spans_both() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, msg, _) = begin(&h, "pi");
    let token = msg["lease"]["agent_token"].as_str().unwrap();
    let parent = h.parent_flight(&agent, token).unwrap();
    let db = h.run_store().unwrap();
    let child = h.start_agent("pi").unwrap();
    let mut sub = request("child", &child);
    sub.task = TaskLink::Existing(db.turn(1).unwrap().unwrap().task_id);
    sub.parent = Some(ParentLink { run_id: 1 });
    assert!(db
        .accept("pi", child.conversation(), &sub, desk.owner.as_ref())
        .is_err());
    let _answer = h.send_staged(&child, Some(&parent), yantrik_talk::Origin::Pressed.into(), |_, _| Ok(sub)).unwrap();
    assert!(h.stop_turn(&agent, 1));
    assert_eq!(state(&h, 1), RunState::Cancelled);
    assert_eq!(state(&h, 2), RunState::Cancelled);
    assert!(db.attempts(2).unwrap().is_empty());
    assert!(h.agent_for_token(token).is_none());
}

#[test]
fn a_bare_attach_never_confers_a_leased_turn_or_tool_authority() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, msg, _) = begin(&h, "pi");
    let token = msg["lease"]["agent_token"].as_str().unwrap();
    assert!(h.agent_for_token(token).is_some());
    let fresh = join(&h, "pi", json!([{"conversation":"main","agent_token":token}]));
    assert!(h.agent_for_token(token).is_none());
    assert!(fresh["resumed"].as_array().is_none_or(Vec::is_empty));
    assert_eq!(state(&h, 1), RunState::Orphaned);
    assert_eq!(h.run_store().unwrap().next_run_id().unwrap(), 2);
}

#[test]
fn a_duplicate_resume_cannot_take_or_end_the_winners_flight() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _rx, _msg, resume) = begin(&h, "hermes");
    let mut wrong = resume[0].clone();
    wrong["conversation"] = "wrong".into();
    let attempt = |list: Value| {
        rpc(
            &h,
            protocol::ATTACH,
            json!({"id":"hermes","name":"Hermes","turn_leases":1,"conversations":true,"resume":list}),
        )
    };
    assert!(attempt(json!([wrong, resume[0]])).is_err());
    let next = attempt(resume.clone()).unwrap();
    assert!(attempt(resume).is_err());
    rpc(
        &h,
        protocol::COMPLETE,
        json!({"session":next["session"],"turn_id":1,"lease":next["resumed"][0]}),
    )
    .unwrap();
    assert_eq!(state(&h, 1), RunState::Done);
}

#[test]
fn a_rejected_stop_does_not_cancel_the_listener_or_lose_a_question() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, rx, mut msg, _) = begin(&h, "pi");
    msg["event"] = json!({"kind":"request","request_id":"q","prompt":"Proceed?","options":["Yes","No"]});
    rpc(&h, protocol::EVENT, msg.clone()).unwrap();
    let _question = rx.recv().unwrap();
    let fault = rusqlite::Connection::open(&desk.disk.0).unwrap();
    fault.execute_batch("CREATE TRIGGER fail_stop BEFORE UPDATE OF state ON runs WHEN NEW.state='cancelled' BEGIN SELECT RAISE(ABORT,'failed'); END;").unwrap();
    assert!(!h.stop_turn(&agent, 1));
    assert_eq!(state(&h, 1), RunState::WaitingOnPerson);
    assert!(desk.owner.fenced.lock().unwrap().is_empty());
    assert!(rx.try_recv().is_err());
    assert_eq!(h.run_store().unwrap().pending_requests(1).unwrap().len(), 1);
    fault.execute_batch("DROP TRIGGER fail_stop").unwrap();
    assert!(h.stop_turn(&agent, 1));
    assert!(matches!(rx.recv().unwrap(), Chunk::Failed(_)));
}

#[test]
fn a_provider_retry_keeps_the_raw_log_and_replaces_only_the_answer() {
    let desk = Desk::new();
    let h = desk.open();
    let (_agent, _first, mut msg, resume) = begin(&h, "pi");
    msg["delta"] = "first 2422".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    drop(h);
    let h = desk.open();
    let next = join(&h, "pi", resume);
    let rx = h.take_resumed().pop().unwrap().answer;
    msg["session"] = next["session"].clone();
    msg["lease"] = next["resumed"][0].clone();
    msg["delta"] = "27".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    msg["event"] = json!({"kind":"reply_restarted"});
    rpc(&h, protocol::EVENT, msg.clone()).unwrap();
    msg["delta"] = "one answer".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert_eq!(crate::collect(rx).unwrap(), "one answer");
    let db = h.run_store().unwrap();
    assert_eq!(db.reply_text(1).unwrap(), "one answer");
    let log = db.events(1, 0, 100).unwrap();
    let parts: Vec<_> = log
        .events
        .iter()
        .filter_map(|e| match e.kind.as_str() {
            "text" => e.payload["delta"].as_str(),
            "reply_restarted" => Some("restart"),
            _ => None,
        })
        .collect();
    assert_eq!(parts, ["first 2422", "27", "restart", "one answer"]);
    assert_eq!(db.attempts(1).unwrap().len(), 1);
}

#[test]
fn a_reply_cannot_restart_across_a_reported_tool() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, mut msg, _) = begin(&h, "pi");
    msg["event"] = json!({"kind":"tool_start","name":"sample.mark","call":"1"});
    rpc(&h, protocol::EVENT, msg.clone()).unwrap();
    msg["event"] = json!({"kind":"reply_restarted"});
    assert!(rpc(&h, protocol::EVENT, msg).is_err());
}

fn guard(h: &Host, msg: &Value, kind: &str) {
    let mut m = msg.clone();
    m["event"] = json!({"kind":kind});
    assert_eq!(rpc(h, protocol::EVENT, m).unwrap()["recorded"], kind);
}

#[test]
fn one_press_is_one_claim_on_the_original_listener() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, rx, mut msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    msg["delta"] = "draft".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    desk.live.store(false, Ordering::SeqCst);
    let offer = h.retry_offers().pop().expect("guarded Pi");
    assert_eq!(offer.agent, agent);
    desk.live.store(true, Ordering::SeqCst);
    let session = join(&h, "pi", json!([]))["session"].clone();
    assert!(ask(&h, &session)["offer"].is_null());
    assert!(h.press_retry("1:2", RetryControl::Card).is_err());
    h.press_retry(&offer.key(), RetryControl::Lens).unwrap();
    assert!(h.press_retry(&offer.key(), RetryControl::Agents).is_err());
    let o = ask(&h, &session)["offer"].clone();
    let db = h.run_store().unwrap();
    assert_eq!(db.attempts(1).unwrap().len(), 1);
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 1);
    let job = claim(&h, &session, &o);
    assert_eq!(job["generation"], 2);
    assert_eq!(job["text"], "held");
    assert!(db.lease(1).unwrap().unwrap().replay_blocked);
    assert_eq!(db.turn(1).unwrap().unwrap().retries_left, 0);
    assert_eq!(db.attempts(1).unwrap().len(), 2);
    assert!(rpc(&h, protocol::COMPLETE, msg).is_err());
    let mut next =
        json!({"turn_id":1,"session":session,"lease":{"generation":2,"proof":"a".repeat(64)},"delta":"done"});
    rpc(&h, protocol::CHUNK, next.clone()).unwrap();
    next["delta"] = Value::Null;
    rpc(&h, protocol::COMPLETE, next).unwrap();
    assert_eq!(crate::collect(rx).unwrap(), "done");
    assert_eq!(db.reply_text(1).unwrap(), "done");
    let events = db.events(1, 0, 100).unwrap().events;
    for kind in ["retry_pressed", "reply_restarted"] {
        assert_eq!(events.iter().filter(|e| e.kind == kind).count(), 1);
    }
}

#[test]
fn a_tool_missing_evidence_and_hermes_have_no_retry() {
    for (name, ready, tool) in [("pi", false, false), ("pi", true, true), ("hermes", false, false)] {
        let desk = Desk::new();
        let h = desk.open();
        let (_, rx, msg, _) = begin(&h, name);
        if ready {
            guard(&h, &msg, "guard_ready");
        }
        if tool {
            guard(&h, &msg, "tool_guard");
        }
        desk.live.store(false, Ordering::SeqCst);
        assert!(h.retry_offers().is_empty());
        assert!(crate::collect(rx).unwrap_err().contains("Check what finished"));
        assert_eq!(state(&h, 1), RunState::Orphaned);
    }
}

#[test]
fn stop_erase_pause_and_restart_take_the_offer_away() {
    for i in 0..4 {
        let desk = Desk::new();
        let h = desk.open();
        let (agent, rx, msg, _) = begin(&h, "pi");
        guard(&h, &msg, "guard_ready");
        desk.live.store(false, Ordering::SeqCst);
        let key = h.retry_offers().pop().unwrap().key();
        let h = match i {
            0 => {
                assert!(h.stop_turn(&agent, 1));
                h
            }
            1 => {
                h.erase_saved_input(1).unwrap();
                h
            }
            2 => {
                h.pause(Some("private".into()));
                h.pause(None);
                h
            }
            _ => {
                drop(h);
                desk.open()
            }
        };
        drop(rx);
        assert!(h.press_retry(&key, RetryControl::Card).is_err());
        assert!(h.run_store().unwrap().queued_inputs().unwrap().is_empty());
    }
}

#[test]
fn desktop_standing_and_tool_guard_both_block_replay() {
    for by_token in [true, false] {
        let desk = Desk::new();
        let h = desk.open();
        let (_, rx, mut msg, _) = begin(&h, "pi");
        guard(&h, &msg, "guard_ready");
        if by_token {
            assert!(h
                .agent_for_token(msg["lease"]["agent_token"].as_str().unwrap())
                .is_some());
        } else {
            guard(&h, &msg, "tool_guard");
        }
        msg["event"] = json!({"kind":"reply_restarted"});
        assert!(rpc(&h, protocol::EVENT, msg).is_err());
        desk.live.store(false, Ordering::SeqCst);
        assert!(h.retry_offers().is_empty());
        assert!(crate::collect(rx).unwrap_err().contains("after it started an action"));
    }
}

#[test]
fn five_minutes_from_fencing_even_after_a_press() {
    for pressed in [true, false] {
        let desk = Desk::new();
        let h = desk.open();
        let (_, rx, msg, _) = begin(&h, "pi");
        guard(&h, &msg, "guard_ready");
        desk.live.store(false, Ordering::SeqCst);
        let key = h.retry_offers().pop().unwrap().key();
        desk.tick(299_999);
        assert_eq!(h.retry_offers().len(), 1);
        if pressed {
            h.press_retry(&key, RetryControl::Card).unwrap();
        }
        desk.tick(1);
        assert!(h.retry_offers().is_empty());
        assert!(h.press_retry(&key, RetryControl::Lens).is_err());
        assert!(crate::collect(rx).unwrap_err().contains("time"));
        assert!(h.run_store().unwrap().queued_inputs().unwrap().is_empty());
    }
}

#[test]
fn second_death_cannot_offer_a_third_attempt() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, rx, msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    desk.live.store(false, Ordering::SeqCst);
    let key = h.retry_offers().pop().unwrap().key();
    h.press_retry(&key, RetryControl::Card).unwrap();
    desk.live.store(true, Ordering::SeqCst);
    let session = join(&h, "pi", json!([]))["session"].clone();
    let job = claim(&h, &session, &ask(&h, &session)["offer"]);
    assert_eq!(job["generation"], 2);
    desk.live.store(false, Ordering::SeqCst);
    assert!(h.retry_offers().is_empty());
    assert_eq!(crate::collect(rx).unwrap_err(), "Pi stopped again. Start a new task to try again.");
    assert!(h.run_store().unwrap().queued_inputs().unwrap().is_empty());
}

#[test]
fn lease_timeout_requires_reconnect_and_a_fresh_claim() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, mut msg, resume) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    desk.tick(60_000);
    let key = h.retry_offers().pop().unwrap().key();
    msg["event"] = json!({"kind":"tool_guard"});
    assert!(rpc(&h, protocol::EVENT, msg.clone()).is_err());
    assert!(ask(&h, &msg["session"])["offer"].is_null());
    h.press_retry(&key, RetryControl::Lens).unwrap();
    assert!(rpc(&h, protocol::POLL, json!({"session":msg["session"]})).is_err());
    let session = join(&h, "pi", resume)["session"].clone();
    let job = claim(&h, &session, &ask(&h, &session)["offer"]);
    assert_eq!(job["generation"], 2);
    assert_ne!(job["agent_token"], msg["lease"]["agent_token"]);
}

#[test]
fn a_stop_after_the_offer_but_before_claim_still_wins() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, msg, _) = begin(&h, "pi");
    guard(&h, &msg, "guard_ready");
    desk.live.store(false, Ordering::SeqCst);
    let key = h.retry_offers().pop().unwrap().key();
    h.press_retry(&key, RetryControl::Card).unwrap();
    desk.live.store(true, Ordering::SeqCst);
    let session = join(&h, "pi", json!([]))["session"].clone();
    let mut offer = ask(&h, &session)["offer"].clone();
    offer["proof"] = "b".repeat(64).into();
    assert!(h.stop_turn(&agent, 1));
    let reply = rpc(&h, protocol::POLL, json!({"session":session,"claim":offer}));
    assert!(!reply.is_ok_and(|r| r.get("text").is_some()));
    assert_eq!(state(&h, 1), RunState::Cancelled);
    assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
}

mod provider;
mod quiet;

#[test]
fn a_cut_hermes_leg_survives_restart_and_a_later_whole_chunk() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, mut msg, resume) = begin(&h, "hermes");
    let (_, receipt) = h.model_call("hermes", Some("held"), Arc::new(|| {})).unwrap().unwrap();
    // SIGKILL before delivery. No cleanup callback runs.
    drop(receipt);
    drop(h);
    let h = desk.open();
    let r = join(&h, "hermes", resume);
    let rx = h.take_resumed().pop().unwrap().answer;
    let db = h.run_store().unwrap();
    assert!(db.model_interrupted(1, &[]).unwrap());
    let (_, delivered) = h.model_call("hermes", None, Arc::new(|| {})).unwrap().unwrap();
    delivered();
    assert!(db.model_interrupted(1, &[]).unwrap());
    msg["session"] = r["session"].clone();
    msg["lease"]["generation"] = 2.into();
    msg["lease"]["proof"] = r["resumed"][0]["proof"].clone();
    msg["delta"] = "318\n31\n319".into();
    rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert!(matches!(rx.recv().unwrap(), Chunk::Text(_)));
    assert!(matches!(rx.recv().unwrap(), Chunk::Failed(s) if s == crate::host::model_calls::INTERRUPTED));
    assert_eq!(state(&h, 1), RunState::Failed);
    let events = db.events(1, 0, 100).unwrap().events;
    let starts: Vec<_> = events.iter().filter(|e| e.kind == "model_started").collect();
    assert_eq!(starts.len(), 2);
    assert!(starts.iter().all(|e| e.payload == json!({"attempt":1})));
}

#[test]
fn a_delivered_hermes_leg_needs_no_warning() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, msg, _) = begin(&h, "hermes");
    let (_, delivered) = h.model_call("hermes", Some("held"), Arc::new(|| {})).unwrap().unwrap();
    delivered();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert_eq!(state(&h, 1), RunState::Done);
    assert!(!h.run_store().unwrap().model_interrupted(1, &[]).unwrap());
}

/// Hermes opens a call of its own as it hands over a finished answer: every plain reply on a real
/// machine ended "Reply interrupted" while an open call counted as a cut one.
#[test]
fn a_call_hermes_opens_after_the_answer_is_no_interruption() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, msg, _) = begin(&h, "hermes");
    let (_, answered) = h.model_call("hermes", Some("held"), Arc::new(|| {})).unwrap().unwrap();
    answered();
    let (_, _title) = h.model_call("hermes", None, Arc::new(|| {})).unwrap().unwrap();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert_eq!(state(&h, 1), RunState::Done);
}

/// The gateway drops a call it could not finish. A later one that ends well does not mend the answer.
#[test]
fn a_call_that_ended_without_its_answer_is_an_interruption() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, msg, _) = begin(&h, "hermes");
    let (_, cut) = h.model_call("hermes", Some("held"), Arc::new(|| {})).unwrap().unwrap();
    drop(cut);
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert_eq!(state(&h, 1), RunState::Failed);
}

/// Left hanging while a second call completed the answer: that is how a seam is made.
#[test]
fn a_call_left_hanging_under_a_later_finished_one_is_an_interruption() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, _rx, msg, _) = begin(&h, "hermes");
    let (_, _hanging) = h.model_call("hermes", Some("held"), Arc::new(|| {})).unwrap().unwrap();
    let (_, again) = h.model_call("hermes", None, Arc::new(|| {})).unwrap().unwrap();
    again();
    rpc(&h, protocol::COMPLETE, msg).unwrap();
    assert_eq!(state(&h, 1), RunState::Failed);
}

#[test]
fn stop_cuts_the_live_leg_and_does_not_recall_a_finished_one() {
    let desk = Desk::new();
    let h = desk.open();
    let (agent, _rx, _, _) = begin(&h, "pi");
    let (_, done) = h.model_call("pi", None, Arc::new(|| panic!("already finished"))).unwrap().unwrap();
    done();
    let (tx, rx) = std::sync::mpsc::channel();
    let _live = h.model_call("pi", None, Arc::new(move || tx.send(()).unwrap())).unwrap().unwrap();
    assert!(h.stop_turn(&agent, 1));
    rx.try_recv().expect("Stop returned before cancelling the model call");
}

#[test]
fn parallel_turns_share_a_harness_but_not_the_stop_handle() {
    let desk = Desk::new();
    let h = desk.open();
    let (one, _rx, msg, _) = begin(&h, "pi");
    let two = h.start_agent("pi").unwrap();
    let _answer = h.send_to(&two, Turn::typed("second")).unwrap();
    let session = &msg["session"];
    let offer = ask(&h, session)["offer"].clone();
    assert_eq!(claim(&h, session, &offer)["text"], "second");
    for text in [None, Some("unrelated")] {
        assert!(h.model_call("pi", text, Arc::new(|| {})).unwrap().is_none());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (a, _first) = h.model_call("pi", Some("notes\nheld"), Arc::new(move || tx.send(()).unwrap())).unwrap().unwrap();
    let (b, other) = h.model_call("pi", Some("second"), Arc::new(|| panic!("wrong turn"))).unwrap().unwrap();
    assert_eq!(a, one);
    assert_eq!(b, two);
    assert!(h.stop_turn(&one, 1));
    rx.try_recv().unwrap();
    other();
}

#[test]
fn identical_briefs_can_finish_together_or_stop_one_without_cutting_a_sibling() {
    for count in [2, 3] {
        for stop_one in [false, true] {
            let desk = Desk::new();
            let h = desk.open();
            let (first, rx, msg, _) = begin(&h, "pi");
            let session = msg["session"].clone();
            let mut jobs = vec![(rx, msg)];
            for _ in 1..count {
                let agent = h.start_agent("pi").unwrap();
                let rx = h.send_to(&agent, Turn::typed("held")).unwrap();
                let job = claim(&h, &session, &ask(&h, &session)["offer"]);
                assert_eq!(job["text"], "held");
                let lease = json!({"generation":1,"proof":"a".repeat(64),"agent_token":job["agent_token"],"session":session});
                jobs.push((rx, json!({"session":session,"turn_id":job["turn_id"],"lease":lease})));
            }
            let cancel = Arc::new(|| panic!("an ambiguous leg was cut"));
            for _ in 0..count {
                assert!(h.model_call("pi", Some("held"), cancel.clone()).unwrap().is_none());
            }
            if stop_one {
                assert!(h.stop_turn(&first, 1));
            }
            for (rx, mut msg) in jobs {
                let run = msg["turn_id"].as_u64().unwrap();
                if stop_one && run == 1 {
                    assert_eq!(rx.recv().unwrap(), Chunk::Failed(crate::host::STOPPED.into()));
                    assert_eq!(state(&h, run), RunState::Cancelled);
                    continue;
                }
                msg["delta"] = "answer".into();
                rpc(&h, protocol::CHUNK, msg.clone()).unwrap();
                rpc(&h, protocol::COMPLETE, msg).unwrap();
                assert_eq!(rx.recv().unwrap(), Chunk::Text("answer".into()));
                assert_eq!(state(&h, run), RunState::Done);
            }
        }
    }
}
