use super::*;
mod leases;
use crate::run_store::{ParentLink, StoredReach, TaskLink, TaskSpec};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct Owner {
    // The fake input owner survives host restarts. Its strings never go to runs.db.
    saved: Mutex<HashMap<String, Turn>>,
    defer: AtomicBool,
    listeners: Mutex<Option<Vec<Answer>>>,
    fenced: Mutex<Vec<AgentId>>,
    during_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Authority for Owner {
    fn reach_within(&self, parent: &StoredReach, child: &StoredReach) -> bool {
        parent == child
    }
}

impl Inputs for Owner {
    fn rejoin(&self, _: u64, agent: &AgentId) -> Option<(String, Sender<Chunk>)> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.listeners.lock().unwrap().as_mut()?.push(rx);
        Some((agent.harness().to_owned(), tx))
    }

    fn fenced(&self, id: &AgentId) { self.fenced.lock().unwrap().push(id.clone()); }

    fn stage(&self, target: &Target, input: Turn) -> Result<Submission, AcceptError> {
        let submission = request(&random_hex(12).unwrap(), &target.agent);
        self.saved.lock().unwrap().insert(submission.input_ref.clone(), input);
        Ok(submission)
    }

    fn resolve(&self, target: &Target, turn: &run_store::Turn, task: &Task) -> Resolution {
        let hook = self.during_read.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        if self.defer.load(Ordering::SeqCst) || !matches!(target.agent.harness(), "pi" | "hermes") {
            return Resolution::Deferred;
        }
        assert_eq!(turn.task_id, task.task_id);
        assert_eq!(turn.labels, vec!["untrusted:mail"]);
        assert_eq!(turn.reach.ceiling, "safe");
        match self.saved.lock().unwrap().get(&turn.input_ref).cloned() {
            Some(turn) => Resolution::Ready(Box::new(turn)),
            None => Resolution::Withdrawn,
        }
    }
}

fn request(key: &str, agent: &AgentId) -> Submission {
    let labels = vec!["untrusted:mail".to_owned()];
    Submission {
        scope: "test".into(),
        key: key.into(),
        task: TaskLink::Root(TaskSpec {
            goal_ref: "owner-goal".into(),
            root_agent: agent.to_string(),
            started_by_kind: "person".into(),
            started_by_ref: "desk".into(),
            labels: labels.clone(),
            mode: "foreground".into(),
            deadline: None,
            budget: Some(10),
            model_pick: None,
        }),
        parent: None,
        input_ref: format!("owner-{key}"),
        role: "reader".into(),
        role_version: "1".into(),
        reach: StoredReach { surfaces: vec!["notes".into()], ceiling: "safe".into() },
        labels,
        retries_left: 1,
    }
}

struct Disk(std::path::PathBuf);

impl Disk {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("durable-{}", random_hex(12).unwrap()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir.join("runs.db"))
    }

    fn open(&self, owner: &Arc<Owner>) -> Host {
        let store = Arc::new(RunStore::open(&self.0).unwrap());
        Host::new(vec![]).with_required_runs(Some(store), owner.clone())
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.0).unwrap().execute_batch(sql).unwrap();
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

fn attach(h: &Host) -> String {
    let a = h.handle(protocol::ATTACH, &json!({"id":"pi", "name":"Pi", "conversations":true})).unwrap();
    a["session"].as_str().unwrap().into()
}

fn poll(h: &Host, session: &str) -> Result<Value, String> {
    h.handle(protocol::POLL, &json!({"session":session}))
}

fn complete(h: &Host, session: &str, id: u64) {
    h.handle(protocol::COMPLETE, &json!({"session":session,"turn_id":id})).unwrap();
}

fn state(h: &Host, id: u64) -> RunState {
    h.run_store().unwrap().run(id).unwrap().unwrap().state
}

#[test]
fn crash_after_commit_before_enqueue_recovers_one_child_after_verified_rebind() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let (child, id) = {
        let h = disk.open(&owner);
        let session = attach(&h);
        let parent = h.ensure_main("pi").unwrap();
        let _rx = h.send_to(&parent, Turn::new("parent")).unwrap();
        let parent_id = poll(&h, &session).unwrap()["turn_id"].as_u64().unwrap();
        let store = h.run_store().unwrap();
        let task = store.turn(parent_id).unwrap().unwrap().task_id;
        let child = h.start_agent("pi").unwrap();
        let mut sub = request("child", &child);
        sub.task = TaskLink::Existing(task);
        sub.parent = Some(ParentLink { run_id: parent_id });
        owner.saved.lock().unwrap().insert(sub.input_ref.clone(), Turn::new("private input").with_context("context"));
        // End the process at the commit boundary. No host queue entry or wake.
        let accepted = store.accept("pi", child.conversation(), &sub, owner.as_ref()).unwrap();
        let run_store::Admission::New { run_id, .. } = accepted else { panic!() };
        (child, run_id)
    };
    drop(disk.open(&owner));
    let h = disk.open(&owner);
    let store = h.run_store().unwrap();
    let session = attach(&h);
    owner.defer.store(true, Ordering::SeqCst);
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    assert_eq!(h.live_turn(&child), Some(id));
    assert!(store.attempts(id).unwrap().is_empty());
    assert!(h.take_resumed().is_empty());
    owner.defer.store(false, Ordering::SeqCst);
    let job = poll(&h, &session).unwrap();
    assert_eq!(job["turn_id"], id);
    assert_eq!(job["conversation"], child.conversation());
    assert_eq!(job["text"], "private input");
    assert_eq!(job["context"], "context");
    let resumed = h.take_resumed();
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].agent, child);
    complete(&h, &session, id);
    assert_eq!(state(&h, id), RunState::Done);
    assert_eq!(store.attempts(id).unwrap()[0].end_reason.as_deref(), Some("done"));
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
}

#[test]
fn failed_write_has_no_claimable_work_or_count() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    disk.sql("CREATE TRIGGER fail BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'write failed'); END");
    assert_eq!(h.send_to(&agent, Turn::new("private")).unwrap_err(), NOT_SAVED);
    assert!(h.run_store().unwrap().accepted(1, 0).unwrap().is_empty());
    assert_eq!(h.agents()[0].turns, 0);
    assert_eq!(h.live_turn(&agent), None);
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
}

#[test]
fn missing_or_unreadable_required_store_never_falls_back() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let bad = Arc::new(RunStore::open(&disk.0).unwrap());
    disk.sql("DROP TABLE runs");
    for store in [None, Some(bad)] {
        let h = Host::new(vec![]).with_required_runs(store, owner.clone());
        let session = attach(&h);
        let agent = h.ensure_main("pi").unwrap();
        assert_eq!(h.send_to(&agent, Turn::new("input")).unwrap_err(), NOT_SAVED);
        assert_eq!(poll(&h, &session).unwrap_err(), NOT_SAVED);
        assert!(owner.saved.lock().unwrap().is_empty());
    }
}

#[test]
fn failed_claim_leaves_the_queue_and_notes_for_a_later_poll() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("hi")).unwrap();
    let id = h.live_turn(&agent).unwrap();
    assert!(h.note_for(&agent, "later".into()));
    disk.sql("CREATE TRIGGER fail BEFORE INSERT ON attempts BEGIN SELECT RAISE(ABORT,'no space'); END");
    assert!(poll(&h, &session).is_err());
    assert_eq!(state(&h, id), RunState::Accepted);
    assert!(h.flights_up_to(&agent, id).is_empty());
    disk.sql("DROP TRIGGER fail");
    let job = poll(&h, &session).unwrap();
    assert_eq!(job["turn_id"], id);
    assert!(job["context"].as_str().unwrap().contains("later"));
    assert_eq!(h.run_store().unwrap().attempts(id).unwrap().len(), 1);
}

#[test]
fn replay_and_two_pollers_produce_only_one_assignment() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let sub = request("once", &agent);
    owner.saved.lock().unwrap().insert(sub.input_ref.clone(), Turn::new("once"));
    let submit = || h.accept_turn(&agent, |_, _| Ok(sub.clone())).unwrap();
    let Admission::New { run_id, answer: _answer, .. } = submit() else { panic!() };
    assert!(matches!(submit(), Admission::Existing {run_id: r, ..} if r == run_id));
    let ids = std::thread::scope(|scope| {
        let first = scope.spawn(|| poll(&h, &session).unwrap());
        let second = poll(&h, &session).unwrap();
        [first.join().unwrap(), second].into_iter().filter_map(|p| p["turn_id"].as_u64()).collect::<Vec<_>>()
    });
    assert_eq!(ids, vec![run_id]);
    complete(&h, &session, run_id);
    assert!(matches!(submit(), Admission::Existing { .. }));
    assert_eq!(h.agents()[0].turns, 1);
    assert_eq!(h.run_store().unwrap().attempts(run_id).unwrap().len(), 1);
}

#[test]
fn queued_stop_is_atomic_and_cannot_be_revived_by_restart() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let first = h.send_to(&agent, Turn::new("one")).unwrap();
    let a = h.live_turn(&agent).unwrap();
    let second = h.send_to(&agent, Turn::new("two")).unwrap();
    let b = h.live_turn(&agent).unwrap();
    let _third = h.send_to(&agent, Turn::new("three")).unwrap();
    let c = h.live_turn(&agent).unwrap();
    disk.sql(&format!(
        "CREATE TRIGGER fail BEFORE UPDATE ON runs WHEN OLD.run_id={b} BEGIN SELECT RAISE(ABORT,'fail'); END"
    ));
    assert!(!h.stop_turn(&agent, b));
    assert_eq!(state(&h, a), RunState::Accepted);
    assert!(first.try_recv().is_err());
    disk.sql("DROP TRIGGER fail");
    assert!(h.stop_turn(&agent, b));
    for rx in [first, second] {
        assert_eq!(rx.try_recv().unwrap(), Chunk::Failed(STOPPED.into()));
    }
    drop(h);
    let h = disk.open(&owner);
    assert_eq!(state(&h, a), RunState::Cancelled);
    assert_eq!(state(&h, b), RunState::Cancelled);
    assert_eq!(h.live_turn(&agent), Some(c));
    assert!(h.stop_agent(&agent));
    assert_eq!(state(&h, c), RunState::Cancelled);
    let session = attach(&h);
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
}

#[test]
fn stop_while_resolving_wins_before_the_claim() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("one")).unwrap();
    let run = h.live_turn(&agent).unwrap();
    let other = h.clone();
    *owner.during_read.lock().unwrap() = Some(Box::new(move || assert!(other.cancel_run(run))));
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    assert_eq!(state(&h, run), RunState::Cancelled);
}

#[test]
fn expired_and_erased_inputs_are_never_delivered() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let mut expired = request("expired", &agent);
    if let TaskLink::Root(task) = &mut expired.task {
        task.deadline = Some(1);
    }
    let _a = h.accept_turn(&agent, |_, _| Ok(expired)).unwrap();
    let _b = h.accept_turn(&agent, |_, _| Ok(request("gone", &agent))).unwrap();
    for _ in 0..2 {
        assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    }
    assert_eq!(state(&h, 1), RunState::Failed);
    assert_eq!(state(&h, 2), RunState::Failed);
}

#[test]
fn recovered_fifo_crosses_pages_and_new_work_joins_the_tail() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    for i in 0..65 {
        let _rx = h.send_to(&agent, Turn::new(i.to_string())).unwrap();
    }
    drop(h);
    let h = disk.open(&owner);
    let session = attach(&h);
    let _rx = h.send_to(&agent, Turn::new("65")).unwrap();
    for i in 0..66 {
        let job = poll(&h, &session).unwrap();
        assert_eq!(job["text"], i.to_string());
        let id = job["turn_id"].as_u64().unwrap();
        assert_eq!(id, i + 1);
        assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
        complete(&h, &session, id);
    }
    assert_eq!(h.take_resumed().len(), 65);
}

#[test]
fn replacing_the_session_during_staging_exposes_no_work() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let result = h.accept_turn(&agent, |_, _| {
        attach(&h);
        Ok(request("stale", &agent))
    });
    assert!(result.is_err());
    assert!(h.run_store().unwrap().accepted(1, 0).unwrap().is_empty());
}

#[test]
fn attach_cannot_resume_a_turn_that_never_started() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("one")).unwrap();
    let id = h.live_turn(&agent).unwrap();
    for expected in [RunState::Accepted, RunState::Cancelled] {
        if expected == RunState::Cancelled {
            assert!(h.cancel_run(id));
        }
        let attach = json!({"id":"pi","name":"Pi","conversations":true,
            "resume":[{"conversation":"main", "agent_token":"", "turn_id":id}]});
        let reply = h.handle(protocol::ATTACH, &attach).unwrap();
        assert_eq!(reply["refused"].as_array().unwrap().len(), 1);
        assert!(h.take_resumed().is_empty());
        assert_eq!(state(&h, id), expected);
        assert!(h.run_store().unwrap().attempts(id).unwrap().is_empty());
    }
}

#[test]
fn a_busy_conversation_allows_a_stop_command_and_other_agents_to_pass() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    let session = attach(&h);
    let a = h.ensure_main("pi").unwrap();
    let b = h.start_agent("pi").unwrap();
    let _first = h.send_to(&a, Turn::new("first")).unwrap();
    assert_eq!(poll(&h, &session).unwrap()["text"], "first");
    let _later = h.send_to(&a, Turn::new("later")).unwrap();
    let _other = h.send_to(&b, Turn::new("other")).unwrap();
    let _stop = h.send_to(&a, Turn::new("/stop")).unwrap();
    assert_eq!(poll(&h, &session).unwrap()["text"], "other");
    assert_eq!(poll(&h, &session).unwrap()["text"], "/stop");
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
}

#[test]
fn no_claim_on_pause_or_session_replacement_during_resolution() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("one")).unwrap();
    let run = h.live_turn(&agent).unwrap();
    h.pause(Some("paused".into()));
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    h.pause(None);
    let other = h.clone();
    *owner.during_read.lock().unwrap() = Some(Box::new(move || {
        attach(&other);
    }));
    assert!(poll(&h, &session).is_err());
    assert_eq!(state(&h, run), RunState::Accepted);
    assert!(h.run_store().unwrap().attempts(run).unwrap().is_empty());
}

fn check_bad_head(sql: &'static str, restart: bool, during_claim: bool) {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let mut h = disk.open(&owner);
    let mut session = attach(&h);
    let a = h.ensure_main("pi").unwrap();
    let b = h.start_agent("pi").unwrap();
    let listener = h.send_to(&a, Turn::new("first")).unwrap();
    let _other = h.send_to(&b, Turn::new("second")).unwrap();
    if during_claim {
        let path = disk.0.clone();
        *owner.during_read.lock().unwrap() = Some(Box::new(move || {
            Connection::open(path).unwrap().execute_batch(sql).unwrap();
        }));
    } else {
        disk.sql(sql);
    }
    if restart {
        drop(h);
        h = disk.open(&owner);
        session = attach(&h);
    }
    let job = poll(&h, &session).unwrap();
    assert_eq!(job["turn_id"], 2);
    assert_eq!(job["conversation"], b.conversation());
    assert_eq!(state(&h, 1), RunState::Failed);
    assert_eq!(h.live_turn(&a), None);
    let store = h.run_store().unwrap();
    assert!(store.attempts(1).unwrap().is_empty());
    let events = store.events(1, 0, 10).unwrap().events;
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, "state");
    assert_eq!(events[1].payload["to"], "failed");
    let why = events[1].payload["reason"].as_str().unwrap();
    assert!(!why.is_empty() && !why.contains("garbage"));
    if !restart {
        assert_eq!(listener.try_recv().unwrap(), Chunk::Failed(why.into()));
        assert!(listener.try_recv().is_err());
    }
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
}

const BAD_REACH: &str = "UPDATE turns SET reach = 'garbage' WHERE run_id = 1";

#[test]
fn unreadable_turn_does_not_block_another_conversation() {
    check_bad_head(BAD_REACH, false, false);
}

#[test]
fn unreadable_task_does_not_block_another_conversation() {
    check_bad_head("UPDATE tasks SET labels = 'garbage' WHERE task_id = 1", false, false);
}

#[test]
fn recovery_skips_an_unreadable_turn_in_the_first_poll() {
    check_bad_head(BAD_REACH, true, false);
}

#[test]
fn a_new_task_label_prevents_only_the_first_claim() {
    check_bad_head(r#"UPDATE tasks SET labels = '["restricted"]' WHERE task_id = 1"#, false, true);
}

#[test]
fn a_closed_task_does_not_block_another_conversation() {
    check_bad_head("UPDATE tasks SET state = 'done' WHERE task_id = 1", false, false);
}

#[test]
fn corruption_between_resolution_and_claim_is_local_to_the_turn() {
    check_bad_head(BAD_REACH, false, true);
}

#[test]
fn a_failed_claim_reuses_the_same_proposed_role_binding() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    attach(&h);
    let agent = h.start_agent("pi").unwrap();
    let _answer = h.send_to(&agent, Turn::new("saved")).unwrap();
    drop(h);
    let h = disk.open(&owner);
    let session = attach(&h);
    let peer = Peer { pid: None, uid: None };
    let first = h.prepare_delivery(&json!({"session":session}), peer).unwrap().unwrap();
    assert!(first.target.restoring);
    disk.sql("CREATE TRIGGER fail BEFORE INSERT ON attempts BEGIN SELECT RAISE(ABORT,'no space'); END");
    assert!(poll(&h, &session).is_err());
    disk.sql("DROP TRIGGER fail");
    let job = poll(&h, &session).unwrap();
    assert!(job["agent_token"] == first.target.token);
    assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
}

#[test]
fn a_confirmed_fresh_send_keeps_the_original_listener() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    run_store::FAIL_AFTER_ACCEPT.set(true);
    let _answer = h.send_to(&agent, Turn::new("saved")).unwrap();
    assert_eq!(poll(&h, &session).unwrap()["turn_id"], 1);
    assert!(h.take_resumed().is_empty());
    complete(&h, &session, 1);
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    assert_eq!(h.run_store().unwrap().delivered_before("pi", agent.conversation(), 2).unwrap(), 1);
}

#[test]
fn confirmed_save_after_lost_commit_reply_is_delivered_once() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let sub = request("lost", &agent);
    owner.saved.lock().unwrap().insert(sub.input_ref.clone(), Turn::new("saved"));
    let submit = || h.accept_turn(&agent, |_, _| Ok(sub.clone())).unwrap();
    run_store::FAIL_AFTER_ACCEPT.set(true);
    assert!(matches!(submit(), Admission::Existing { task_id: 1, run_id: 1 }));
    assert_eq!(h.live_turn(&agent), Some(1));
    assert!(matches!(submit(), Admission::Existing { task_id: 1, run_id: 1 }));
    assert_eq!(h.agents()[0].turns, 1);
    assert_eq!(poll(&h, &session).unwrap()["turn_id"], 1);
    assert_eq!(h.take_resumed().len(), 1);
    complete(&h, &session, 1);
    assert!(matches!(submit(), Admission::Existing { task_id: 1, run_id: 1 }));
    assert_eq!(h.live_turn(&agent), None);
    assert!(poll(&h, &session).unwrap()["turn_id"].is_null());
    assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
}

#[test]
fn replay_of_an_accepted_turn_missing_from_memory_repairs_the_queue() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let agent = h.ensure_main("pi").unwrap();
    let sub = request("replay", &agent);
    owner.saved.lock().unwrap().insert(sub.input_ref.clone(), Turn::new("saved"));
    h.run_store().unwrap().accept("pi", agent.conversation(), &sub, owner.as_ref()).unwrap();
    let admission = h.accept_turn(&agent, |_, _| Ok(sub)).unwrap();
    assert!(matches!(admission, Admission::Existing { task_id: 1, run_id: 1 }));
    assert_eq!(poll(&h, &session).unwrap()["turn_id"], 1);
    assert_eq!(h.take_resumed().len(), 1);
}

#[test]
fn a_failed_event_write_keeps_the_queue_and_listener_until_commit() {
    let disk = Disk::new();
    let h = disk.open(&Arc::new(Owner::default()));
    let session = attach(&h);
    let a = h.ensure_main("pi").unwrap();
    let listener = h.send_to(&a, Turn::new("bad")).unwrap();
    let _next = h.send_to(&a, Turn::new("good")).unwrap();
    disk.sql(BAD_REACH);
    disk.sql("CREATE TRIGGER fail BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'no space'); END");
    assert!(poll(&h, &session).is_err());
    assert_eq!(state(&h, 1), RunState::Accepted);
    assert_eq!(state(&h, 2), RunState::Accepted);
    assert!(listener.try_recv().is_err());
    disk.sql("DROP TRIGGER fail");
    assert_eq!(poll(&h, &session).unwrap()["turn_id"], 2);
    assert_eq!(listener.try_recv().unwrap(), Chunk::Failed(UNREADABLE.into()));
    assert_eq!(state(&h, 1), RunState::Failed);
}

#[test]
fn losing_to_a_concurrent_claim_never_fails_the_winner() {
    let disk = Disk::new();
    let owner = Arc::new(Owner::default());
    let h = disk.open(&owner);
    let session = attach(&h);
    let a = h.ensure_main("pi").unwrap();
    let b = h.start_agent("pi").unwrap();
    let _one = h.send_to(&a, Turn::new("one")).unwrap();
    let _two = h.send_to(&b, Turn::new("two")).unwrap();
    let other = RunStore::open(&disk.0).unwrap();
    *owner.during_read.lock().unwrap() = Some(Box::new(move || {
        other.claim_first(1, "other", "first").unwrap();
    }));
    assert_eq!(poll(&h, &session).unwrap()["turn_id"], 2);
    assert_eq!(state(&h, 1), RunState::Running);
    assert_eq!(h.run_store().unwrap().run(1).unwrap().unwrap().owner, "other");
    assert_eq!(h.live_turn(&a), None);
}

#[test]
fn a_turn_from_a_phone_ends_with_the_desktop_that_limited_it() {
    // (the labels of the saved turn, whether the desktop started again, whether the turn is taken back)
    let cases = [
        (r#"["untrusted:mail"]"#, true, true),
        (r#"["remote","untrusted:mail"]"#, true, false),
        ("not readable", true, false),
        (r#"["remote","untrusted:mail"]"#, false, true),
    ];
    for (labels, again, taken) in cases {
        let disk = Disk::new();
        let owner = Arc::new(Owner::default());
        let h = disk.open(&owner);
        let session = attach(&h);
        let main = h.ensure_main("pi").unwrap();
        let _rx = h.send_to(&main, Turn::new("a long task")).unwrap();
        let job = poll(&h, &session).unwrap();
        disk.sql(&format!("UPDATE turns SET labels = '{labels}' WHERE run_id = 1"));
        let h = if again { drop(h); disk.open(&owner) } else { h };
        let back = json!({"id":"pi", "name":"Pi", "conversations":true, "resume":[
            {"conversation":"main", "agent_token":job["agent_token"], "turn_id":1, "prompt":"a long task"}]});
        let reply = h.handle(protocol::ATTACH, &back).unwrap();
        assert_eq!(reply["resumed"].as_array().unwrap().len(), usize::from(taken), "{labels}, started again: {again}: {reply}");
        assert_eq!(reply["refused"].as_array().unwrap().len(), usize::from(!taken), "{reply}");
    }
}
