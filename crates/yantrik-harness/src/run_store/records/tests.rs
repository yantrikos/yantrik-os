//! The records tests (#1836): disk-backed, no host.

use std::sync::{Arc, Barrier};

use rusqlite::{params, Connection};
use serde_json::json;

mod leases;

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

/// A small judge, standing in for the real rule: a surface covers itself and everything under
/// it (`notes` covers `notes.read`), and a grade may not rise.
struct Judge;

fn grade(g: &str) -> Option<u8> {
    ["read", "write", "send"].iter().position(|x| *x == g).map(|p| p as u8)
}

impl Authority for Judge {
    fn reach_within(&self, parent: &StoredReach, child: &StoredReach) -> bool {
        let (Some(p), Some(c)) = (grade(&parent.ceiling), grade(&child.ceiling)) else { return false };
        c <= p
            && child.surfaces.iter().all(|cs| {
                parent.surfaces.iter().any(|ps| cs == ps || cs.strip_prefix(ps.as_str()).is_some_and(|rest| rest.starts_with('.')))
            })
    }
}

fn acc(store: &RunStore, harness: &str, conversation: &str, sub: &Submission) -> Result<Admission, AcceptError> {
    store.accept(harness, conversation, sub, &Judge)
}

fn reach(surfaces: &[&str], ceiling: &str) -> StoredReach {
    StoredReach { surfaces: strs(surfaces), ceiling: ceiling.into() }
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
        reach: reach(&["mail.read", "notes", "web"], "write"),
        labels: strs(&["work", "mail"]),
        retries_left: 1,
    }
}

fn child(key: &str, task: u64, parent: u64) -> Submission {
    Submission {
        task: TaskLink::Existing(task),
        parent: Some(ParentLink { run_id: parent }),
        reach: reach(&["mail.read", "notes.read"], "read"),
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
    let (t, r) = new_ids(acc(store, "agent", "conv", &root(key)).unwrap());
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
        let (t2, kid) = new_ids(acc(&store, "agent2", "conv2", &child("k2", task, parent)).unwrap());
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
        assert_eq!(turn.reach, reach(&["mail.read", "notes.read"], "read"));
        assert_eq!(turn.labels, strs(&["mail", "work"]));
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
        let result = acc(&store, "agent", "conv", &child("kid", task, parent));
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
        let _ = acc(&store, "agent", "conv", &root("k9"));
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
    let first = acc(&store, "agent", "conv", &root("k1")).unwrap();
    let (task, run) = new_ids(first);
    assert_eq!(acc(&store, "agent", "conv", &root("k1")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    assert_eq!(store.accepted(10, 0).unwrap().len(), 1);
    let accepted_events = store.events(run, 0, PAGE_MAX).unwrap().events.iter().filter(|e| e.kind == "accepted").count();
    assert_eq!(accepted_events, 1);
    let mut changed = root("k1");
    changed.input_ref = "owner/other/v1".into();
    assert_eq!(acc(&store, "agent", "conv", &changed), Err(AcceptError::Conflict));
    let mut wider = root("k1");
    wider.reach.surfaces.push("shell".into());
    assert_eq!(acc(&store, "agent", "conv", &wider), Err(AcceptError::Conflict));
    assert_eq!(acc(&store, "other", "conv", &root("k1")), Err(AcceptError::Conflict));
    // A different scope may reuse the key.
    let mut elsewhere = root("k1");
    elsewhere.scope = "other-scope".into();
    assert!(matches!(acc(&store, "agent", "conv", &elsewhere), Ok(Admission::New { .. })));

    store.claim_first(run, "sess", "w").unwrap();
    store.transition(run, RunState::Done).unwrap();
    assert_eq!(acc(&store, "agent", "conv", &root("k1")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    assert_eq!(store.attempts(run).unwrap()[0].end_reason.as_deref(), Some("done"), "closing the run closed its attempt");
    cleanup(&path);
}

#[test]
fn two_threads_claiming_one_run_make_one_attempt() {
    let path = scratch("race");
    let store = Arc::new(RunStore::open(&path).unwrap());
    let (task, run) = new_ids(acc(&store, "agent", "conv", &root("k1")).unwrap());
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
    let (_, cancelled) = new_ids(acc(&store, "agent", "conv", &root("a")).unwrap());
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
    let (_, other) = new_ids(acc(&store, "agent", "conv", &root("d")).unwrap());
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
        let (_, a) = new_ids(acc(&store, "agent", "conv", &root("a")).unwrap());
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
    let (_, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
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
fn authority_is_judged_and_labels_are_carried_and_each_refusal_writes_nothing() {
    let path = scratch("children");
    let store = RunStore::open(&path).unwrap();
    let mut mail_spec = spec();
    mail_spec.labels = strs(&["untrusted:mail"]);
    let mut mail_root = root("p");
    mail_root.task = TaskLink::Root(mail_spec);
    mail_root.labels = strs(&["untrusted:mail"]);
    let (task, parent) = new_ids(acc(&store, "agent", "conv", &mail_root).unwrap());
    store.claim_first(parent, "sess-1", "wp").unwrap();
    let (other_task, other) = running_root(&store, "o", "wo");
    let (_, unstarted) = new_ids(acc(&store, "agent", "conv", &root("u")).unwrap());
    let legacy = store.next_run_id().unwrap();
    store.start(legacy, "agent", "legacy", "conn").unwrap();
    let (_, finished) = running_root(&store, "f", "wf");
    store.transition(finished, RunState::Done).unwrap();
    let baseline = counts(&path);
    let next = store.next_run_id().unwrap();

    let mail_child = |key: &str| {
        let mut c = child(key, task, parent);
        c.labels = strs(&["untrusted:mail"]);
        c.reach = reach(&["mail.read"], "read");
        c
    };
    let mut no_labels = mail_child("k-nolabel");
    no_labels.labels = vec![];
    let mut judged_out = mail_child("k-judged");
    judged_out.reach = reach(&["shell"], "read");
    let mut raised = mail_child("k-raised");
    raised.reach = reach(&["mail.read"], "send");
    let mut unknown_grade = mail_child("k-grade");
    unknown_grade.reach = reach(&["mail.read"], "root");
    let mut long_ref = mail_child("k-long");
    long_ref.input_ref = "x".repeat(REF_MAX + 1);
    let mut root_with_parent = mail_child("k-rootparent");
    root_with_parent.task = TaskLink::Root(spec());
    let mut continuation = root("k-cont");
    continuation.task = TaskLink::Existing(task);
    continuation.labels = vec![];
    let mut wrong_task = mail_child("k-crossed");
    wrong_task.task = TaskLink::Existing(other_task);
    let mut bad_task = mail_child("k-badtask");
    bad_task.task = TaskLink::Existing(4_000);
    let mut stray = root("k-stray");
    stray.task = TaskLink::Existing(4_000);
    let mut root_drops = root("k-rootdrop");
    root_drops.labels = vec![];

    let cases: Vec<(Submission, AcceptError)> = vec![
        (mail_child_of("k-fin", task, finished), AcceptError::ParentFinished { run_id: finished, state: RunState::Done }),
        (mail_child_of("k-nop", task, 4_000), AcceptError::NoSuchParent(4_000)),
        (mail_child_of("k-other", task, other), AcceptError::CrossedTask { parent_task: other_task, named: task }),
        (wrong_task, AcceptError::CrossedTask { parent_task: task, named: other_task }),
        (bad_task, AcceptError::CrossedTask { parent_task: task, named: 4_000 }),
        (mail_child_of("k-unst", task, unstarted), AcceptError::ParentNotLive(unstarted)),
        (mail_child_of("k-leg", task, legacy), AcceptError::ParentNotLive(legacy)),
        (no_labels, AcceptError::MissingLabels),
        (judged_out, AcceptError::ReachNotWithin),
        (raised, AcceptError::ReachNotWithin),
        (unknown_grade, AcceptError::ReachNotWithin),
        (long_ref, AcceptError::Invalid("input_ref is over the limit")),
        (root_with_parent, AcceptError::Invalid("a child belongs to its parent's task")),
        (continuation, AcceptError::MissingLabels),
        (stray, AcceptError::NoSuchTask(4_000)),
        (root_drops, AcceptError::MissingLabels),
    ];
    for (sub, want) in cases {
        assert_eq!(acc(&store, "agent", "conv", &sub), Err(want), "key {}", sub.key);
        assert_eq!(counts(&path), baseline, "key {}", sub.key);
        assert_eq!(store.next_run_id().unwrap(), next, "key {}", sub.key);
    }
    // Accepted: it carries the label with a narrower reach (`notes` covers `notes.read`) ...
    let mut ok = mail_child("k-ok");
    ok.reach = reach(&["mail.read", "notes.read"], "read");
    let (_, narrow) = new_ids(acc(&store, "agent", "conv", &ok).unwrap());
    assert_eq!(store.turn(narrow).unwrap().unwrap().labels, strs(&["untrusted:mail"]));
    // ... or adds a label; a continuation that carries the label too.
    let mut adds = mail_child("k-adds");
    adds.labels = strs(&["untrusted:mail", "private"]);
    assert!(matches!(acc(&store, "agent", "conv", &adds), Ok(Admission::New { .. })));
    let mut keeps = root("k-keeps");
    keeps.task = TaskLink::Existing(task);
    keeps.labels = strs(&["untrusted:mail"]);
    assert!(matches!(acc(&store, "agent", "conv", &keeps), Ok(Admission::New { .. })));
    cleanup(&path);
}

fn mail_child_of(key: &str, task: u64, parent: u64) -> Submission {
    let mut c = child(key, task, parent);
    c.labels = strs(&["untrusted:mail"]);
    c.reach = reach(&["mail.read"], "read");
    c
}

#[test]
fn a_turn_whose_task_gained_a_label_while_it_waited_is_refused_at_the_claim() {
    let path = scratch("gained");
    let store = RunStore::open(&path).unwrap();
    let (task, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
    assert_eq!(store.claim_first(run, "", "w"), Err(ClaimError::NoSession), "an empty session claims nothing");
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE tasks SET labels = ?2 WHERE task_id = ?1", params![task, "[\"mail\",\"untrusted:mail\",\"work\"]"])
        .unwrap();
    let before = (store.run(run).unwrap(), store.events(run, 0, PAGE_MAX).unwrap());
    assert_eq!(store.claim_first(run, "sess", "w"), Err(ClaimError::NotClaimable));
    assert_eq!((store.run(run).unwrap(), store.events(run, 0, PAGE_MAX).unwrap()), before);
    assert!(store.attempts(run).unwrap().is_empty());
    assert_eq!(store.task(task).unwrap().unwrap().state, "queued");
    cleanup(&path);
}

#[test]
fn an_accepted_run_takes_no_writes_and_cannot_finish_without_starting() {
    let store = RunStore::in_memory().unwrap();
    let (_, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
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
    let (_, other) = new_ids(acc(&store, "agent", "conv", &root("k2")).unwrap());
    store.transition(run, RunState::Cancelled).unwrap();
    store.transition(other, RunState::Failed).unwrap();
    // The old rules still hold for a running run.
    let (_, live) = new_ids(acc(&store, "agent", "conv", &root("k3")).unwrap());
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
            new_ids(acc(&store, "agent", "conv", &root(&format!("k{i}"))).unwrap()).1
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
    assert_eq!(new_ids(acc(&store, "agent", "conv", &root("after")).unwrap()).1, 501);
    assert_eq!(store.next_run_id().unwrap(), 502);
    // And across a reopen the mark holds even if the highest run is gone from view.
    drop(store);
    assert_eq!(RunStore::open(&path).unwrap().next_run_id().unwrap(), 502);
    cleanup(&path);
}

#[test]
fn a_replay_is_compared_with_the_original_request_not_with_what_the_task_is_now() {
    let path = scratch("replay");
    let store = RunStore::open(&path).unwrap();
    let (task, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
    // The same key and fields, but as a continuation of the task just returned: a different request.
    let mut as_existing = root("k");
    as_existing.task = TaskLink::Existing(task);
    assert_eq!(acc(&store, "agent", "conv", &as_existing), Err(AcceptError::Conflict));
    // The task gains a label while the turn waits; the original request is still the same request.
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE tasks SET labels = ?2 WHERE task_id = ?1", params![task, "[\"mail\",\"untrusted:mail\",\"work\"]"])
        .unwrap();
    assert_eq!(acc(&store, "agent", "conv", &root("k")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    // ... and the claim still refuses it, because the turn lacks the label.
    assert_eq!(store.claim_first(run, "sess", "w"), Err(ClaimError::NotClaimable));
    // Retries left may change on their own without making the replay a conflict.
    Connection::open(&path).unwrap().execute("UPDATE turns SET retries_left = 0 WHERE run_id = ?1", params![run]).unwrap();
    assert_eq!(acc(&store, "agent", "conv", &root("k")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    cleanup(&path);
}

#[test]
fn a_claim_on_a_closed_task_changes_nothing() {
    for state in ["cancelled", "done", "failed"] {
        let path = scratch("closed");
        let store = RunStore::open(&path).unwrap();
        let (task, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
        Connection::open(&path).unwrap().execute("UPDATE tasks SET state = ?2 WHERE task_id = ?1", params![task, state]).unwrap();
        let before = (store.run(run).unwrap(), store.events(run, 0, PAGE_MAX).unwrap());
        assert_eq!(store.claim_first(run, "sess", "w"), Err(ClaimError::NotClaimable), "{state}");
        assert_eq!((store.run(run).unwrap(), store.events(run, 0, PAGE_MAX).unwrap()), before);
        assert!(store.attempts(run).unwrap().is_empty());
        assert_eq!(store.run(run).unwrap().unwrap().owner, UNCLAIMED_OWNER);
        cleanup(&path);
    }
}

#[test]
fn unreadable_labels_or_reach_refuse_with_an_error_and_change_nothing() {
    let path = scratch("garbled");
    let store = RunStore::open(&path).unwrap();
    let (task, parent) = running_root(&store, "p", "wp");
    let (_, waiting) = new_ids(acc(&store, "agent", "conv", &root("w")).unwrap());
    let raw = Connection::open(&path).unwrap();
    let baseline = counts(&path);

    // Garbled task labels: the claim and a continuation both refuse.
    raw.execute("UPDATE tasks SET labels = 'not json' WHERE task_id = ?1", params![task]).unwrap();
    let before = (store.run(waiting).unwrap(), store.events(waiting, 0, PAGE_MAX).unwrap());
    // The waiting turn belongs to its own task; garble that one too.
    let waiting_task = store.turn(waiting).unwrap().unwrap().task_id;
    raw.execute("UPDATE tasks SET labels = 'not json' WHERE task_id = ?1", params![waiting_task]).unwrap();
    assert!(matches!(store.claim_first(waiting, "sess-2", "w2"), Err(ClaimError::UnreadableRecord)));
    assert_eq!((store.run(waiting).unwrap(), store.events(waiting, 0, PAGE_MAX).unwrap()), before);
    assert!(store.attempts(waiting).unwrap().is_empty());
    assert!(matches!(acc(&store, "agent", "conv", &child("c1", task, parent)), Err(AcceptError::Storage(_))));
    let mut continuation = root("c2");
    continuation.task = TaskLink::Existing(task);
    assert!(matches!(acc(&store, "agent", "conv", &continuation), Err(AcceptError::Storage(_))));
    assert_eq!(counts(&path), baseline);
    raw.execute("UPDATE tasks SET labels = '[\"mail\",\"work\"]' WHERE task_id IN (?1, ?2)", params![task, waiting_task]).unwrap();

    // Garbled parent turn labels, and garbled parent reach.
    raw.execute("UPDATE turns SET labels = '{' WHERE run_id = ?1", params![parent]).unwrap();
    assert!(matches!(acc(&store, "agent", "conv", &child("c3", task, parent)), Err(AcceptError::Storage(_))));
    raw.execute("UPDATE turns SET labels = '[\"mail\",\"work\"]', reach = 'garbage' WHERE run_id = ?1", params![parent]).unwrap();
    assert!(matches!(acc(&store, "agent", "conv", &child("c4", task, parent)), Err(AcceptError::Storage(_))));
    assert_eq!(counts(&path), baseline);

    // Garbled turn labels on the waiting run: its claim refuses too.
    raw.execute("UPDATE turns SET labels = '' WHERE run_id = ?1", params![waiting]).unwrap();
    assert!(matches!(store.claim_first(waiting, "sess-2", "w2"), Err(ClaimError::UnreadableRecord)));
    assert_eq!(store.run(waiting).unwrap().unwrap().state, RunState::Accepted);
    cleanup(&path);
}

#[test]
fn a_queued_turn_with_unreadable_reach_cannot_be_claimed() {
    let path = scratch("garbled-reach");
    let store = RunStore::open(&path).unwrap();
    let (_, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
    Connection::open(&path).unwrap().execute("UPDATE turns SET reach = 'garbage' WHERE run_id = ?1", params![run]).unwrap();
    let before = store.events(run, 0, PAGE_MAX).unwrap();
    assert!(matches!(store.claim_first(run, "s1", "w"), Err(ClaimError::UnreadableRecord)));
    assert_eq!(store.events(run, 0, PAGE_MAX).unwrap(), before);
    let info = store.run(run).unwrap().unwrap();
    assert_eq!((info.state, info.owner.as_str()), (RunState::Accepted, UNCLAIMED_OWNER));
    assert!(store.attempts(run).unwrap().is_empty());
    cleanup(&path);
}

#[test]
fn a_replay_ignores_json_key_order_and_an_unreadable_stored_request_is_a_storage_error() {
    let path = scratch("keyorder");
    let store = RunStore::open(&path).unwrap();
    let (task, run) = new_ids(acc(&store, "agent", "conv", &root("k")).unwrap());
    let raw = Connection::open(&path).unwrap();
    let request: String = raw.query_row("SELECT request FROM turns WHERE run_id = ?1", params![run], |r| r.get(0)).unwrap();
    let value: serde_json::Value = serde_json::from_str(&request).unwrap();
    // The same object with its top-level keys in reverse order and extra spacing.
    let reversed = {
        let obj = value.as_object().unwrap();
        let parts: Vec<String> = obj.iter().rev().map(|(k, v)| format!("{} : {}", serde_json::to_string(k).unwrap(), v)).collect();
        format!("{{ {} }}", parts.join(" , "))
    };
    assert_ne!(reversed, request);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&reversed).unwrap(), value);
    raw.execute("UPDATE turns SET request = ?2 WHERE run_id = ?1", params![run, reversed]).unwrap();
    assert_eq!(acc(&store, "agent", "conv", &root("k")).unwrap(), Admission::Existing { task_id: task, run_id: run });
    let mut changed = root("k");
    changed.input_ref = "owner/other/v1".into();
    assert_eq!(acc(&store, "agent", "conv", &changed), Err(AcceptError::Conflict));
    raw.execute("UPDATE turns SET request = '{not json' WHERE run_id = ?1", params![run]).unwrap();
    let baseline = counts(&path);
    assert!(matches!(acc(&store, "agent", "conv", &root("k")), Err(AcceptError::Storage(_))));
    assert_eq!(counts(&path), baseline);
    cleanup(&path);
}
