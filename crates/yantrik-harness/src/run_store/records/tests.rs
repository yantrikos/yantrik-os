//! The records tests (#1836): disk-backed, no host.

use std::sync::{Arc, Barrier};

use rusqlite::{params, Connection};
use serde_json::json;

use super::{FAIL_NTH, FAULT_POINTS};
use crate::run_store::*;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-records-{}-{name}-{}", std::process::id(), crate::run_store::now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("runs.db")
}

fn cleanup(path: &std::path::Path) {
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn spec() -> TaskSpec {
    TaskSpec {
        goal_ref: "goal/1/v1".into(),
        started_by_kind: "person".into(),
        started_by_ref: "p1".into(),
        root_agent: "root".into(),
        labels: strs(&["work", "mail"]),
        mode: "foreground".into(),
        deadline: Some(9_999_999),
        budget: Some(100),
        model_pick: None,
    }
}

fn root(key: &str) -> Submission {
    Submission {
        scope: "scope".into(),
        key: key.into(),
        task: TaskLink::Root(spec()),
        parent: None,
        input_ref: format!("owner/obj-{key}/v1"),
        role: "worker".into(),
        role_version: "3".into(),
        reach: strs(&["mail.read", "notes.write", "web"]),
        labels: strs(&["work", "mail"]),
        retries_left: 1,
    }
}

fn child(key: &str, task: u64, parent: u64) -> Submission {
    Submission {
        task: TaskLink::Existing(task),
        parent: Some(ParentLink { run_id: parent }),
        reach: strs(&["mail.read"]),
        labels: strs(&["work"]),
        ..root(key)
    }
}

fn new_ids(a: Admission) -> (u64, u64) {
    match a {
        Admission::New { task_id, run_id } => (task_id, run_id),
        other => panic!("expected New, got {other:?}"),
    }
}

/// A claimed root: `(task_id, run_id)`.
fn running_root(store: &RunStore, key: &str, wire: &str) -> (u64, u64) {
    let (t, r) = new_ids(store.accept("agent", "conv", &root(key)).unwrap());
    store.claim_first(r, "sess-1", wire).unwrap();
    (t, r)
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

const TABLES: [&str; 5] = ["runs", "tasks", "turns", "edges", "events"];

fn counts(path: &std::path::Path) -> Vec<i64> {
    let db = Connection::open(path).unwrap();
    TABLES.iter().map(|t| count(&db, t)).collect()
}

#[test]
fn accepted_work_survives_reopening_with_everything_it_was_given_and_no_attempt() {
    let path = scratch("reopen");
    let (task, parent, kid) = {
        let store = RunStore::open(&path).unwrap();
        let (task, parent) = running_root(&store, "k1", "w1");
        let (t2, kid) = new_ids(store.accept("agent2", "conv2", &child("k2", task, parent)).unwrap());
        assert_eq!(t2, task);
        (task, parent, kid)
    };
    for _ in 0..2 {
        let store = RunStore::open(&path).unwrap();
        let accepted = store.accepted(10, 0).unwrap();
        assert_eq!(accepted.len(), 1);
        assert_eq!(accepted[0].run_id, kid);
        assert_eq!(accepted[0].state, RunState::Accepted);
        assert_eq!((accepted[0].harness.as_str(), accepted[0].conversation.as_str()), ("agent2", "conv2"));
        let turn = store.turn(kid).unwrap().unwrap();
        assert_eq!(turn.task_id, task);
        assert_eq!(turn.reach, strs(&["mail.read"]));
        assert_eq!(turn.labels, strs(&["work"]));
        assert_eq!(turn.input_ref, "owner/obj-k2/v1");
        assert_eq!(turn.retries_left, 1);
        assert_eq!(store.children(parent).unwrap().iter().map(|e| (e.child_run_id, e.task_id)).collect::<Vec<_>>(), vec![(kid, task)]);
        assert_eq!(store.task(task).unwrap().unwrap().state, "running");
        assert!(store.attempts(kid).unwrap().is_empty(), "no attempt until a poll wins");
        let events = store.events(kid, 0, PAGE_MAX).unwrap().events;
        assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), vec!["accepted"]);
        assert_eq!(store.run(kid).unwrap().unwrap().owner, UNCLAIMED_OWNER);
    }
    cleanup(&path);
}

#[test]
fn a_fault_before_any_write_or_the_commit_leaves_no_row_and_no_id_used() {
    let path = scratch("faults");
    let store = RunStore::open(&path).unwrap();
    let (task, parent) = running_root(&store, "k1", "w1");
    let baseline = counts(&path);
    let next = store.next_run_id().unwrap();
    let mut failures = 0;
    for n in 1..=20 {
        FAIL_NTH.with(|f| f.set(Some(n)));
        let result = store.accept("agent", "conv", &child("kid", task, parent));
        FAIL_NTH.with(|f| f.set(None));
        match result {
            Err(AcceptError::Storage(_)) => {
                failures += 1;
                assert_eq!(counts(&path), baseline, "fault {n} left rows behind");
                assert_eq!(store.next_run_id().unwrap(), next, "fault {n} used up an id");
                assert!(store.turn(next).unwrap().is_none());
            }
            Ok(adm) => {
                assert_eq!(adm, Admission::New { task_id: task, run_id: next }, "the id was not consumed by the failures");
                break;
            }
            Err(e) => panic!("unexpected {e:?}"),
        }
    }
    assert_eq!(failures, 6, "task, run, turn, edge, event and commit are each a point of failure");
    // A root too: its task row is rolled back with the rest.
    let before = counts(&path);
    for n in 1..=5 {
        FAIL_NTH.with(|f| f.set(Some(n)));
        let _ = store.accept("agent", "conv", &root("k9"));
        FAIL_NTH.with(|f| f.set(None));
        if n < 5 {
            assert_eq!(counts(&path), before);
        }
    }
    FAULT_POINTS.with(|p| p.set(0));
    cleanup(&path);
}

#[test]
fn the_same_submission_is_the_same_run_even_when_done_and_changed_content_conflicts() {
    let path = scratch("dupes");
    let store = RunStore::open(&path).unwrap();
    let first = store.accept("agent", "conv", &root("k1")).unwrap();
    let (task, run) = new_ids(first);
    assert_eq!(store.accept("agent", "conv", &root("k1")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    assert_eq!(store.accepted(10, 0).unwrap().len(), 1);
    let accepted_events = store.events(run, 0, PAGE_MAX).unwrap().events.iter().filter(|e| e.kind == "accepted").count();
    assert_eq!(accepted_events, 1);
    let mut changed = root("k1");
    changed.input_ref = "owner/other/v1".into();
    assert_eq!(store.accept("agent", "conv", &changed), Err(AcceptError::Conflict));
    let mut wider = root("k1");
    wider.reach.push("shell".into());
    assert_eq!(store.accept("agent", "conv", &wider), Err(AcceptError::Conflict));
    assert_eq!(store.accept("other", "conv", &root("k1")), Err(AcceptError::Conflict));
    // A different scope may reuse the key.
    let mut elsewhere = root("k1");
    elsewhere.scope = "other-scope".into();
    assert!(matches!(store.accept("agent", "conv", &elsewhere), Ok(Admission::New { .. })));

    store.claim_first(run, "sess", "w").unwrap();
    store.transition(run, RunState::Done).unwrap();
    assert_eq!(store.accept("agent", "conv", &root("k1")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    assert_eq!(store.attempts(run).unwrap()[0].end_reason.as_deref(), Some("done"), "closing the run closed its attempt");
    cleanup(&path);
}

#[test]
fn two_threads_claiming_one_run_make_one_attempt() {
    let path = scratch("race");
    let store = Arc::new(RunStore::open(&path).unwrap());
    let (task, run) = new_ids(store.accept("agent", "conv", &root("k1")).unwrap());
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|i| {
            let (store, barrier) = (store.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                store.claim_first(run, &format!("sess-{i}"), &format!("wire-{i}"))
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|r| **r == Err(ClaimError::NotClaimable)).count(), 1);
    let attempts = store.attempts(run).unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].attempt_no, 1);
    let starts = store.events(run, 0, PAGE_MAX).unwrap().events.iter().filter(|e| e.payload["to"] == "running").count();
    assert_eq!(starts, 1);
    assert_eq!(store.run(run).unwrap().unwrap().state, RunState::Running);
    assert_eq!(store.run(run).unwrap().unwrap().owner, attempts[0].session);
    assert_eq!(store.task(task).unwrap().unwrap().state, "running");
    assert_eq!(store.turn(run).unwrap().unwrap().retries_left, 1, "the first claim spends no retry");
    cleanup(&path);
}

#[test]
fn a_run_that_is_not_accepted_cannot_be_claimed_and_nothing_changes() {
    let path = scratch("notclaimable");
    let store = RunStore::open(&path).unwrap();
    let (_, cancelled) = new_ids(store.accept("agent", "conv", &root("a")).unwrap());
    store.transition(cancelled, RunState::Cancelled).unwrap();
    let (_, done) = running_root(&store, "b", "wb");
    store.transition(done, RunState::Done).unwrap();
    let legacy = store.next_run_id().unwrap();
    store.start(legacy, "agent", "legacy", "conn-1").unwrap();
    for id in [cancelled, done, legacy, 9_999] {
        let before = (store.run(id).unwrap(), store.events(id, 0, PAGE_MAX).ok(), store.attempts(id).unwrap());
        assert_eq!(store.claim_first(id, "sess-x", "wx"), Err(ClaimError::NotClaimable), "run {id}");
        let after = (store.run(id).unwrap(), store.events(id, 0, PAGE_MAX).ok(), store.attempts(id).unwrap());
        assert_eq!(before, after);
    }
    assert_eq!(store.attempts(legacy).unwrap(), vec![]);
    // A wire id already live in the same session refuses the claim and leaves the run accepted.
    let (_, live) = running_root(&store, "c", "same-wire");
    let (_, other) = new_ids(store.accept("agent", "conv", &root("d")).unwrap());
    assert_eq!(store.claim_first(other, "sess-1", "same-wire"), Err(ClaimError::NotClaimable));
    assert_eq!(store.run(other).unwrap().unwrap().state, RunState::Accepted);
    assert!(store.attempts(other).unwrap().is_empty());
    let _ = live;
    cleanup(&path);
}

#[test]
fn restart_cleanup_leaves_accepted_runs_alone_and_still_orphans_the_rest() {
    let path = scratch("orphan");
    let (a, r, w) = {
        let store = RunStore::open(&path).unwrap();
        let (_, a) = new_ids(store.accept("agent", "conv", &root("a")).unwrap());
        let (_, r) = running_root(&store, "b", "wb");
        let (_, w) = running_root(&store, "c", "wc");
        store.ask(w, "q", &json!("go?")).unwrap();
        (a, r, w)
    };
    let store = RunStore::open(&path).unwrap();
    assert_eq!(store.orphan_unfinished().unwrap(), 2);
    assert_eq!(store.run(a).unwrap().unwrap().state, RunState::Accepted);
    assert_eq!(store.run(r).unwrap().unwrap().state, RunState::Orphaned);
    assert_eq!(store.run(w).unwrap().unwrap().state, RunState::Orphaned);
    assert!(store.pending_requests(w).unwrap().is_empty(), "the question expired as before");
    assert_eq!(store.attempts(r).unwrap()[0].end_reason.as_deref(), Some("orphaned"));
    assert_eq!(store.orphan_unfinished().unwrap(), 0);
    cleanup(&path);
}

const OLD_DDL: &str = "
CREATE TABLE runs (run_id INTEGER PRIMARY KEY, harness TEXT NOT NULL, conversation TEXT NOT NULL, owner TEXT NOT NULL,
    state TEXT NOT NULL, started_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE events (run_id INTEGER NOT NULL REFERENCES runs(run_id), seq INTEGER NOT NULL, kind TEXT NOT NULL,
    payload TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (run_id, seq)) WITHOUT ROWID;
CREATE TABLE requests (run_id INTEGER NOT NULL REFERENCES runs(run_id), request_id TEXT NOT NULL, prompt TEXT NOT NULL,
    state TEXT NOT NULL, answer TEXT, asked_at INTEGER NOT NULL, answered_at INTEGER, PRIMARY KEY (run_id, request_id)) WITHOUT ROWID;
CREATE TABLE redactions (run_id INTEGER NOT NULL REFERENCES runs(run_id), request_id TEXT NOT NULL, places INTEGER NOT NULL,
    at INTEGER NOT NULL, PRIMARY KEY (run_id, request_id)) WITHOUT ROWID;
CREATE TABLE redact_too_much (run_id INTEGER NOT NULL REFERENCES runs(run_id), request_id TEXT NOT NULL, times INTEGER NOT NULL,
    PRIMARY KEY (run_id, request_id)) WITHOUT ROWID;
";

fn write_old_file(path: &std::path::Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(OLD_DDL).unwrap();
    for (id, state) in [(3, "done"), (7, "orphaned"), (12, "done")] {
        db.execute(
            "INSERT INTO runs VALUES (?1, 'agent', 'conv', 'conn', ?2, 1000, 1000)",
            params![id, state],
        )
        .unwrap();
        db.execute("INSERT INTO events VALUES (?1, 1, 'text', '{\"delta\":\"hi\"}', 1000)", params![id]).unwrap();
    }
    db.execute("INSERT INTO requests VALUES (7, 'a', '{\"prompt\":\"Erase \\\"x\\\"?\"}', 'answered', '\"Erase\"', 1, 2)", []).unwrap();
    db.execute("INSERT INTO requests VALUES (7, 'b', '\"pending\"', 'pending', NULL, 1, NULL)", []).unwrap();
    db.execute("INSERT INTO redactions VALUES (7, 'a', 2, 5)", []).unwrap();
}

#[test]
fn an_older_file_opens_keeps_everything_and_the_allocator_starts_above_its_highest_id() {
    let path = scratch("migrate");
    write_old_file(&path);
    let dump = |store: &RunStore| {
        (
            store.recent(50).unwrap(),
            store.events(7, 0, PAGE_MAX).unwrap().events,
            store.pending_requests(7).unwrap(),
            store.events(12, 0, PAGE_MAX).unwrap().events,
        )
    };
    let first = {
        let store = RunStore::open(&path).unwrap();
        assert_eq!(store.recent(50).unwrap().len(), 3);
        assert_eq!(store.pending_requests(7).unwrap(), vec![("b".to_string(), json!("pending"))]);
        let db = Connection::open(&path).unwrap();
        assert_eq!(count(&db, "redactions"), 1);
        let answered: String = db.query_row("SELECT answer FROM requests WHERE request_id = 'a'", [], |r| r.get(0)).unwrap();
        assert_eq!(answered, "\"Erase\"");
        assert_eq!(store.next_run_id().unwrap(), 13);
        dump(&store)
    };
    let store = RunStore::open(&path).unwrap();
    assert_eq!(dump(&store), first, "opening again changes nothing");
    let db = Connection::open(&path).unwrap();
    let (version, high): (i64, i64) = db
        .query_row(
            "SELECT (SELECT value FROM meta WHERE key = 'schema_version'), (SELECT value FROM meta WHERE key = 'run_id_high')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((version, high), (SCHEMA_VERSION, 12));
    let (_, run) = new_ids(store.accept("agent", "conv", &root("k")).unwrap());
    assert_eq!(run, 13);
    cleanup(&path);
}

#[test]
fn a_migration_that_fails_half_way_leaves_the_old_file_as_it_was_and_open_errors() {
    for n in [1, 2] {
        let path = scratch("migfail");
        write_old_file(&path);
        FAIL_NTH.with(|f| f.set(Some(n)));
        let opened = RunStore::open(&path);
        FAIL_NTH.with(|f| f.set(None));
        assert!(matches!(opened, Err(RunError::Storage(_))), "fault {n}: open must fail closed");
        // The old code path: the old DDL's tables, rows and nothing else.
        let db = Connection::open(&path).unwrap();
        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(tables, vec!["events", "redact_too_much", "redactions", "requests", "runs"]);
        assert_eq!(count(&db, "runs"), 3);
        assert_eq!(count(&db, "events"), 3);
        assert_eq!(count(&db, "requests"), 2);
        let has_by_option = db.prepare("SELECT 1 FROM pragma_table_info('requests') WHERE name = 'by_option'").unwrap().exists([]).unwrap();
        assert!(!has_by_option, "even the older column upgrades were rolled back");
        drop(db);
        // And a later open, with nothing failing, still works.
        assert_eq!(RunStore::open(&path).unwrap().next_run_id().unwrap(), 13);
        cleanup(&path);
    }
    // A file from a newer build is refused, not read.
    let path = scratch("newer");
    drop(RunStore::open(&path).unwrap());
    Connection::open(&path).unwrap().execute("UPDATE meta SET value = 99 WHERE key = 'schema_version'", []).unwrap();
    assert!(matches!(RunStore::open(&path), Err(RunError::Storage(_))));
    cleanup(&path);
}

#[test]
fn a_child_of_a_finished_stranger_or_wider_parent_is_refused_and_writes_nothing() {
    let path = scratch("children");
    let store = RunStore::open(&path).unwrap();
    let (task, parent) = running_root(&store, "p", "wp");
    let (other_task, other) = running_root(&store, "o", "wo");
    let (_, unstarted) = new_ids(store.accept("agent", "conv", &root("u")).unwrap());
    let legacy = store.next_run_id().unwrap();
    store.start(legacy, "agent", "legacy", "conn").unwrap();
    let (_, finished) = running_root(&store, "f", "wf");
    store.transition(finished, RunState::Done).unwrap();
    let baseline = counts(&path);
    let next = store.next_run_id().unwrap();

    let mut wider_reach = child("c1", task, parent);
    wider_reach.reach.push("shell".into());
    let mut wider_labels = child("c2", task, parent);
    wider_labels.labels.push("secret".into());
    let mut long_ref = child("c3", task, parent);
    long_ref.input_ref = "x".repeat(REF_MAX + 1);
    let mut root_with_parent = child("c4", task, parent);
    root_with_parent.task = TaskLink::Root(spec());

    let cases: Vec<(Submission, AcceptError)> = vec![
        (child("ka", task, finished), AcceptError::ParentFinished { run_id: finished, state: RunState::Done }),
        (child("kb", task, 4_000), AcceptError::NoSuchParent(4_000)),
        (child("kc", other_task, parent), AcceptError::CrossedTask { parent_task: task, named: other_task }),
        (child("kd", task, other), AcceptError::CrossedTask { parent_task: other_task, named: task }),
        (child("ke", task, unstarted), AcceptError::ParentNotLive(unstarted)),
        (child("kf", task, legacy), AcceptError::ParentNotLive(legacy)),
        (wider_reach, AcceptError::Wider { what: "reach" }),
        (wider_labels, AcceptError::Wider { what: "labels" }),
        (long_ref, AcceptError::Invalid("input_ref is over the limit")),
        (root_with_parent, AcceptError::Invalid("a child belongs to its parent's task")),
        (child("kg", 4_000, parent), AcceptError::CrossedTask { parent_task: task, named: 4_000 }),
    ];
    for (sub, want) in cases {
        assert_eq!(store.accept("agent", "conv", &sub), Err(want), "key {}", sub.key);
        assert_eq!(counts(&path), baseline);
        assert_eq!(store.next_run_id().unwrap(), next);
    }
    // A task that does not exist, or has ended, takes no new turn.
    let mut stray = root("s");
    stray.task = TaskLink::Existing(4_000);
    assert_eq!(store.accept("agent", "conv", &stray), Err(AcceptError::NoSuchTask(4_000)));
    assert_eq!(counts(&path), baseline);
    // The same ceiling is allowed.
    let mut same = child("ok", task, parent);
    same.reach = store.turn(parent).unwrap().unwrap().reach;
    same.labels = store.turn(parent).unwrap().unwrap().labels;
    assert!(matches!(store.accept("agent", "conv", &same), Ok(Admission::New { .. })));
    cleanup(&path);
}

#[test]
fn an_accepted_run_takes_no_writes_and_cannot_finish_without_starting() {
    let store = RunStore::in_memory().unwrap();
    let (_, run) = new_ids(store.accept("agent", "conv", &root("k")).unwrap());
    let before = store.events(run, 0, PAGE_MAX).unwrap();
    let refused = Err(RunError::NotStarted(run));
    assert_eq!(store.append(run, "text", &json!("x")), refused);
    assert_eq!(store.ask(run, "q", &json!("?")), refused);
    assert_eq!(store.answer(run, "q", &json!(1), true), refused);
    assert_eq!(store.set_owner(run, "conn-9"), refused);
    for to in [RunState::Done, RunState::Running, RunState::WaitingOnPerson, RunState::Orphaned, RunState::Accepted] {
        assert_eq!(
            store.transition(run, to),
            Err(RunError::IllegalTransition { run_id: run, from: RunState::Accepted, to }),
            "accepted -> {to:?}"
        );
    }
    assert_eq!(store.events(run, 0, PAGE_MAX).unwrap(), before);
    assert_eq!(store.run(run).unwrap().unwrap().owner, UNCLAIMED_OWNER);
    assert!(store.pending_requests(run).unwrap().is_empty());
    // It may be cancelled or failed.
    let (_, other) = new_ids(store.accept("agent", "conv", &root("k2")).unwrap());
    store.transition(run, RunState::Cancelled).unwrap();
    store.transition(other, RunState::Failed).unwrap();
    // The old rules still hold for a running run.
    let (_, live) = new_ids(store.accept("agent", "conv", &root("k3")).unwrap());
    store.claim_first(live, "s", "w").unwrap();
    assert!(store.append(live, "text", &json!("x")).is_ok());
    assert_eq!(
        store.transition(live, RunState::Accepted),
        Err(RunError::IllegalTransition { run_id: live, from: RunState::Running, to: RunState::Accepted })
    );
}

#[test]
fn the_legacy_start_and_the_allocator_never_use_an_id_twice() {
    let path = scratch("interleave");
    let store = RunStore::open(&path).unwrap();
    let mut used = std::collections::HashSet::new();
    for i in 0..100 {
        let id = if i % 2 == 0 {
            new_ids(store.accept("agent", "conv", &root(&format!("k{i}"))).unwrap()).1
        } else {
            let id = store.next_run_id().unwrap();
            store.start(id, "agent", "legacy", "conn").unwrap();
            id
        };
        assert!(used.insert(id), "id {id} was handed out twice");
    }
    assert_eq!(used.len(), 100);
    assert_eq!(count(&Connection::open(&path).unwrap(), "runs"), 100);
    // An id the legacy path chose for itself, ahead of the counter, is skipped by the allocator.
    store.start(500, "agent", "legacy", "conn").unwrap();
    assert_eq!(new_ids(store.accept("agent", "conv", &root("after")).unwrap()).1, 501);
    assert_eq!(store.next_run_id().unwrap(), 502);
    // And across a reopen the mark holds even if the highest run is gone from view.
    drop(store);
    assert_eq!(RunStore::open(&path).unwrap().next_run_id().unwrap(), 502);
    cleanup(&path);
}
