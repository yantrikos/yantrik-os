//! Lease decisions use independent connections to the same on-disk store.
use super::*;
use crate::redact::Needle;

fn clock(elapsed_ms: i64) -> LeaseClock {
    LeaseClock {
        boot: [1; 16],
        elapsed_ms,
    }
}

fn holder(name: &str) -> LeaseBinding {
    LeaseBinding::new(&format!("session-secret-{name}"), &format!("proof-secret-{name}")).unwrap()
}

fn accepted(db: &RunStore, key: &str) -> u64 {
    let mut sub = root(key);
    let TaskLink::Root(task) = &mut sub.task else {
        unreachable!()
    };
    task.deadline = None;
    new_ids(acc(db, "adapter", "conversation", &sub).unwrap()).1
}

fn start(db: &RunStore, key: &str) -> Lease {
    let run = accepted(db, key);
    db.claim_leased(run, &holder("a"), key, clock(100), false).unwrap()
}

#[test]
fn step_four_store_upgrades_atomically_without_giving_legacy_work_a_lease() {
    let path = scratch("leases-upgrade");
    // Step 4 wrote the core schema plus the original records DDL, version 1.
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch(SCHEMA).unwrap();
    raw.execute_batch(super::super::RECORDS_DDL).unwrap();
    raw.execute_batch("INSERT INTO meta VALUES('schema_version',1),('run_id_high',0)")
        .unwrap();
    let old = RunStore {
        db: std::sync::Mutex::new(raw),
    };
    let queued = accepted(&old, "queued");
    let started = accepted(&old, "started");
    old.claim_first(started, "legacy", "1").unwrap();
    let snapshot = old.attempts(started).unwrap();
    drop(old);
    FAIL_NTH.with(|n| n.set(Some(3)));
    assert!(RunStore::open(&path).is_err());
    FAIL_NTH.with(|n| n.set(None));
    let raw = Connection::open(&path).unwrap();
    let version = || {
        raw.query_row("SELECT value FROM meta WHERE key='schema_version'", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(version(), 1);
    assert!(raw.prepare("SELECT 1 FROM leases").is_err());
    for _ in 0..2 {
        let s = RunStore::open(&path).unwrap();
        assert_eq!(version(), 2);
        assert_eq!(s.attempts(started).unwrap(), snapshot);
        assert!(s.lease(started).unwrap().is_none());
        assert_eq!(s.queued_inputs().unwrap().len(), 1);
        assert_eq!(s.queued_inputs().unwrap()[0].0, queued);
        assert_eq!(s.next_run_id().unwrap(), started + 1);
    }
    drop(raw);
    cleanup(&path);
}

#[test]
fn frozen_session_cannot_write_and_verified_transfer_rotates_proof_without_spending_a_retry() {
    let path = scratch("leases-transfer");
    let db = RunStore::open(&path).unwrap();
    let id = start(&db, "warm").id;
    let run = id.run_id;
    let a = holder("a");
    let b = holder("b");
    assert_eq!(db.renew_lease(id, &a, clock(10_000)).unwrap(), 70_000);
    assert!(db.check_lease(id, &b, clock(10_001)).is_err());
    db.freeze_leases(clock(11_000)).unwrap();
    drop(db);
    let db = RunStore::open(&path).unwrap();
    assert_eq!(db.orphan_unfinished().unwrap(), 0);
    db.freeze_leases(clock(20_000)).unwrap();
    assert_eq!(db.lease(run).unwrap().unwrap().resume_until, Some(41_000));
    assert!(db.renew_lease(id, &a, clock(20_001)).is_err());
    assert!(db.finish_leased(id, &a, clock(20_001), RunState::Done).is_err());
    assert!(db.resume_lease(id, &b, &a, "2", clock(20_001)).is_err());
    assert!(db.resume_lease(id, &a, &a, "2", clock(20_001)).is_err());
    assert!(db.resume_lease(id, &a, &b, "2", clock(41_000)).is_err());
    let next = db.resume_lease(id, &a, &b, "2", clock(21_000)).unwrap();
    assert_eq!((next.attempt_no, next.id.generation), (1, 2));
    assert_eq!(db.turn(run).unwrap().unwrap().retries_left, 1);
    assert_eq!(db.attempts(run).unwrap().len(), 1);
    assert!(db.fence_lease(id, clock(21_001), true).is_err());
    assert!(db.check_lease(id, &a, clock(21_001)).is_err());
    assert!(db.check_lease(next.id, &a, clock(21_001)).is_err());
    db.finish_leased(next.id, &b, clock(21_001), RunState::Done).unwrap();
    assert!(db.queued_inputs().unwrap().is_empty());
    assert!(!db.withdraw_leased(run).unwrap());
    drop(db);
    let file = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    assert!(!file.contains("session-secret-") && !file.contains("proof-secret-"));
    cleanup(&path);
}

#[test]
fn two_writers_racing_resume_and_confirmed_death_have_one_winner() {
    let path = scratch("leases-race");
    let db = RunStore::open(&path).unwrap();
    let id = start(&db, "race").id;
    db.freeze_leases(clock(110)).unwrap();
    let peer = RunStore::open(&path).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let ready = barrier.clone();
    let resumer = std::thread::spawn(move || {
        ready.wait();
        peer.resume_lease(id, &holder("a"), &holder("b"), "2", clock(120))
            .is_ok()
    });
    barrier.wait();
    let revoked = db.fence_lease(id, clock(120), true).is_ok();
    if revoked {
        db.retry_leased(id, &holder("c"), "3", clock(121)).unwrap();
    }
    assert_ne!(revoked, resumer.join().unwrap());
    let winner = db.lease(id.run_id).unwrap().unwrap();
    assert_eq!(winner.id.generation, 2);
    assert_eq!(winner.attempt_no, if revoked { 2 } else { 1 });
    assert_eq!(
        db.attempts(id.run_id)
            .unwrap()
            .iter()
            .filter(|a| a.ended_at.is_none())
            .count(),
        1
    );
    assert_eq!(
        db.turn(id.run_id).unwrap().unwrap().retries_left,
        if revoked { 0 } else { 1 }
    );
    drop(db);
    cleanup(&path);
}

#[test]
fn failed_retry_rolls_back_and_a_lost_commit_reply_cannot_spend_twice() {
    let path = scratch("leases-retry");
    let db = RunStore::open(&path).unwrap();
    let id = start(&db, "cold").id;
    let run = id.run_id;
    assert!(db.fence_lease(id, clock(60_099), false).is_err());
    assert!(db.renew_lease(id, &holder("a"), clock(60_100)).is_err());
    db.fence_lease(id, clock(60_100), false).unwrap();
    assert_eq!(db.queued_inputs().unwrap().len(), 1);
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("CREATE TRIGGER lose BEFORE INSERT ON leases BEGIN SELECT RAISE(IGNORE); END;")
        .unwrap();
    let events = db.events(run, 0, 100).unwrap().events;
    assert!(db.retry_leased(id, &holder("b"), "2", clock(60_101)).is_err());
    assert_eq!(db.events(run, 0, 100).unwrap().events, events);
    assert_eq!(db.attempts(run).unwrap().len(), 1);
    assert_eq!(db.turn(run).unwrap().unwrap().retries_left, 1);
    raw.execute_batch("DROP TRIGGER lose").unwrap();
    drop(raw);
    // Discard the reply. Only the stored winner is authoritative after reopen.
    db.retry_leased(id, &holder("b"), "2", clock(60_102)).unwrap();
    drop(db);
    let db = RunStore::open(&path).unwrap();
    let next = db.lease(run).unwrap().unwrap();
    assert!(db.retry_leased(id, &holder("c"), "3", clock(60_103)).is_err());
    assert_eq!(db.attempts(run).unwrap().len(), 2);
    assert_eq!(db.turn(run).unwrap().unwrap().retries_left, 0);
    db.fence_lease(next.id, clock(60_104), true).unwrap();
    assert!(db.retry_leased(next.id, &holder("c"), "3", clock(60_105)).is_err());
    assert!(db.withdraw_leased(run).unwrap());
    assert!(db.queued_inputs().unwrap().is_empty());
    drop(db);
    cleanup(&path);
}

#[test]
fn old_boot_deadline_and_possible_effect_never_grant_replay() {
    let db = RunStore::in_memory().unwrap();
    let id = start(&db, "blocked").id;
    db.block_replay(id, &holder("a"), clock(120)).unwrap();
    let next = db
        .resume_lease(id, &holder("a"), &holder("b"), "new", clock(150))
        .unwrap();
    assert!(next.replay_blocked);
    let reboot = LeaseClock {
        boot: [2; 16],
        elapsed_ms: 1,
    };
    assert!(db.check_lease(next.id, &holder("b"), reboot).is_err());
    db.fence_lease(next.id, reboot, false).unwrap();
    assert!(db.retry_leased(next.id, &holder("c"), "3", reboot).is_err());
    let run = new_ids(acc(&db, "adapter", "conversation", &root("past")).unwrap()).1;
    assert!(db.claim_leased(run, &holder("a"), "4", clock(120), false).is_err());
    assert_eq!(db.run(run).unwrap().unwrap().state, RunState::Accepted);
    assert!(db.attempts(run).unwrap().is_empty());
}

#[test]
fn ignored_claim_event_and_terminal_write_cannot_publish_a_partial_decision() {
    let path = scratch("leases-skip");
    let db = RunStore::open(&path).unwrap();
    let run = accepted(&db, "ignored");
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("CREATE TRIGGER skip BEFORE INSERT ON events BEGIN SELECT RAISE(IGNORE); END;")
        .unwrap();
    assert!(db.claim_leased(run, &holder("a"), "1", clock(0), true).is_err());
    assert_eq!(db.run(run).unwrap().unwrap().state, RunState::Accepted);
    assert!(db.attempts(run).unwrap().is_empty());
    assert!(db.lease(run).unwrap().is_none());
    raw.execute_batch("DROP TRIGGER skip").unwrap();
    let first = db.claim_leased(run, &holder("a"), "1", clock(0), true).unwrap();
    raw.execute_batch("CREATE TRIGGER skip BEFORE UPDATE OF state ON runs BEGIN SELECT RAISE(IGNORE); END;")
        .unwrap();
    assert!(db.withdraw_leased(run).is_err());
    assert_eq!(db.lease(run).unwrap(), Some(first.clone()));
    db.check_lease(first.id, &holder("a"), clock(20)).unwrap();
    raw.execute_batch("DROP TRIGGER skip").unwrap();
    db.fence_lease(first.id, clock(21), true).unwrap();
    assert!(db.retry_leased(first.id, &holder("c"), "3", clock(22)).is_err());
    drop((raw, db));
    cleanup(&path);
}

#[test]
fn a_lease_cannot_be_bypassed_by_legacy_calls_or_restarted_after_stop() {
    let db = RunStore::in_memory().unwrap();
    let id = start(&db, "guard").id;
    let run = id.run_id;
    let task = db.turn(run).unwrap().unwrap().task_id;
    assert!(matches!(
        acc(&db, "helper", "other", &child("child", task, run)),
        Err(AcceptError::ParentNotLive(_))
    ));
    assert!(db.children(run).unwrap().is_empty());
    assert!(db.set_owner(run, "stale").is_err());
    assert!(db.append(run, "text", &json!({"delta":"stale"})).is_err());
    assert!(db.ask(run, "q", &json!({})).is_err());
    assert!(db.answer(run, "q", &json!("yes"), true).is_err());
    assert!(db.transition(run, RunState::Done).is_err());
    assert!(db.withdraw_leased(run).unwrap());
    assert!(db
        .resume_lease(id, &holder("a"), &holder("b"), "2", clock(110))
        .is_err());
    assert!(db.retry_leased(id, &holder("b"), "2", clock(110)).is_err());
    assert_eq!(db.run(run).unwrap().unwrap().state, RunState::Cancelled);
}

#[test]
fn only_authenticated_late_chunks_enter_the_private_log_and_erase_reaches_split_text() {
    let db = RunStore::in_memory().unwrap();
    let id = start(&db, "late").id;
    let run = id.run_id;
    let a = holder("a");
    assert!(db.record_fenced_output(id, &a, "early").is_err());
    db.fence_lease(id, clock(110), true).unwrap();
    assert!(db.record_fenced_output(id, &holder("b"), "unverified").is_err());
    let before = db.events(run, 0, 100).unwrap().events;
    db.record_fenced_output(id, &a, "early Pri").unwrap();
    db.record_fenced_output(id, &a, "ya late").unwrap();
    assert_eq!(db.events(run, 0, 100).unwrap().events, before);
    let words = || {
        db.with(|c| {
            Ok(c.query_row(
                "SELECT group_concat(json_extract(payload,'$.delta'),'') FROM
         (SELECT payload FROM events WHERE kind='fenced_output' ORDER BY seq)",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap()
    };
    assert_eq!(words(), "early Priya late");
    let owner = db.run(run).unwrap().unwrap().owner;
    db.start(99, "adapter", "conversation", &owner).unwrap();
    db.ask(
        99,
        "forget",
        &json!({"prompt":"Forget \"Priya\"?", "options":["Keep","Erase"]}),
    )
    .unwrap();
    db.answer(99, "forget", &json!("Erase"), true).unwrap();
    let e = Erasure {
        run_id: 99,
        request_id: "forget",
        harness: "adapter",
        owner: &owner,
        needles: &[Needle::of("Priya")],
    };
    db.redact(&e, now_ms()).unwrap();
    db.record_fenced_output(id, &a, "Priya").unwrap();
    assert_eq!(db.fenced_output_count(run).unwrap(), 3);
    assert!(!words().contains("Priya"));
}
