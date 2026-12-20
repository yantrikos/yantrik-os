use super::*;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::MetadataExt;
use tempfile::TempDir;
use yantrik_harness::protocol;
use yantrik_harness::redact::{Needle, Search};
use yantrik_harness::run_store::RunState;

struct Desk(TempDir);

impl Desk {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn open(&self) -> Host {
        let db = RunStore::open(&self.0.path().join("runs.db")).unwrap();
        install(Host::new(vec![]), Some(Arc::new(db)), self.0.path().join("inputs"))
    }

    fn path(&self, host: &Host, id: u64) -> PathBuf {
        let turn = host.run_store().unwrap().turn(id).unwrap().unwrap();
        self.0.path().join("inputs").join(turn.input_ref)
    }
}

fn call(host: &Host, method: &str, args: Value) -> Result<Value, String> {
    host.handle_from(method, &args, Some(std::process::id()), Some(unsafe { libc::geteuid() }))
}

fn attach(h: &Host) -> String {
    let reply = call(h, protocol::ATTACH, json!({"id":"durable-test","name":"Test","conversations":true})).unwrap();
    reply["session"].as_str().unwrap().into()
}

fn poll(h: &Host, session: &str) -> Value {
    call(h, protocol::POLL, json!({"session":session})).unwrap()
}

fn submit(h: &Host) -> (String, AgentId, Answer) {
    let session = attach(h);
    let agent = h.start_agent("durable-test").unwrap();
    let answer = h.send_to(&agent, Turn::new("private payload")).unwrap();
    (session, agent, answer)
}

#[test]
fn child_survives_two_reopens_without_a_transcript_or_an_early_attempt() {
    let desk = Desk::new();
    let child = {
        let h = desk.open();
        let (s, agent, _rx) = submit(&h);
        let job = poll(&h, &s);
        assert_eq!(job["turn_id"], 1);
        let token = job["agent_token"].as_str().unwrap();
        let parent = h.parent_flight(&agent, token).unwrap();
        let child = h.start_agent("durable-test").unwrap();
        let mut meta = AgentMeta::new(child.clone(), "Test");
        meta.parent = Some(agent.clone());
        let options = TurnOptions { model: "local/test".into(), effort: "medium".into(), ..Default::default() };
        let input = Turn::new("child input").with_origin(Origin::desk()).with_context("trusted frame").with_options(options);
        let _rx = send(&h, &meta, input, Some(&parent), None).unwrap();
        let db = h.run_store().unwrap();
        assert_eq!(db.children(1).unwrap()[0].child_run_id, 2);
        assert_eq!(db.turn(2).unwrap().unwrap().task_id, db.turn(1).unwrap().unwrap().task_id);
        let path = desk.path(&h, 2);
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        assert!(!fs::read_to_string(&path).unwrap().contains(token));
        assert!(!format!("{:?}", db.events(2, 0, 10).unwrap()).contains("child input"));
        assert!(db.attempts(2).unwrap().is_empty());
        child
    };
    drop(desk.open());
    let h = desk.open();
    let db = h.run_store().unwrap();
    let s = attach(&h);
    let path = desk.path(&h, 2);
    assert_eq!(h.live_turn(&child), Some(2));
    assert!(db.attempts(2).unwrap().is_empty());
    let job = poll(&h, &s);
    assert_eq!(job["turn_id"], 2);
    assert_eq!(job["conversation"], child.conversation());
    assert_eq!(job["text"], "child input");
    assert_eq!(job["context"], "trusted frame");
    assert_eq!(job["options"]["model"], "local/test");
    assert_eq!(job["options"]["effort"], "medium");
    assert_eq!(job["origin"]["channel"], "lens");
    assert!(poll(&h, &s)["turn_id"].is_null());
    assert_eq!(db.attempts(2).unwrap().len(), 1);
    assert_eq!(h.take_resumed().len(), 1);
    sweep(&h);
    assert!(!path.exists());
}

#[test]
fn a_name_alone_or_a_different_account_cannot_claim_saved_work() {
    let desk = Desk::new();
    let h = desk.open();
    let (_s, a, _rx) = submit(&h);
    drop(h);
    let h = desk.open();
    let uid = unsafe { libc::geteuid() };
    let attach = json!({"id":"durable-test","name":"Test","conversations":true});
    for (pid, account) in [(None, uid), (Some(std::process::id()), uid + 1)] {
        let h = desk.open();
        let session = h.handle_from(protocol::ATTACH, &attach, pid, Some(account)).unwrap()["session"].clone();
        let answer = h.handle_from(protocol::POLL, &json!({"session":session}), pid, Some(account)).unwrap();
        assert!(answer["turn_id"].is_null());
    }
    assert_eq!(h.live_turn(&a), Some(1));
    assert!(h.run_store().unwrap().attempts(1).unwrap().is_empty());
}

#[test]
fn verified_parent_must_still_be_in_flight_at_commit() {
    let desk = Desk::new();
    let h = desk.open();
    let (s, a, _rx) = submit(&h);
    let token = h.with_agent_token(&a, str::to_owned).unwrap();
    assert!(h.parent_flight(&a, &token).is_none());
    poll(&h, &s);
    assert!(h.parent_flight(&a, "wrong").is_none());
    let proof = h.parent_flight(&a, &token).unwrap();
    let child = h.start_agent("durable-test").unwrap();
    let mut meta = AgentMeta::new(child.clone(), "Test");
    meta.parent = Some(a.clone());
    let error = h.send_staged(&child, Some(&proof), |target, inputs| {
        let staged = owner(inputs).unwrap().stage_for(target, Turn::new("child"), &meta, Some(&proof), None)?;
        call(&h, protocol::COMPLETE, json!({"session":s, "turn_id":1})).unwrap();
        Ok(staged)
    }).unwrap_err();
    assert!(error.contains("parent"));
    assert!(h.run_store().unwrap().children(1).unwrap().is_empty());
    sweep(&h);
    assert_eq!(fs::read_dir(desk.0.path().join("inputs")).unwrap().count(), 0);
}

#[test]
fn unavailable_storage_never_acknowledges_or_queues_a_turn() {
    let desk = Desk::new();
    let bad = desk.0.path().join("not-a-directory");
    fs::write(&bad, b"x").unwrap();
    for db in [None, Some(Arc::new(RunStore::in_memory().unwrap()))] {
        let h = install(Host::new(vec![]), db, bad.clone());
        let s = attach(&h);
        let agent = h.start_agent("durable-test").unwrap();
        assert_eq!(h.send_to(&agent, Turn::new("secret")).unwrap_err(), "Not started: could not be saved.");
        assert!(call(&h, protocol::POLL, json!({"session":s})).is_err());
        assert!(h.live_turn(&agent).is_none());
    }
}

#[test]
fn a_changed_or_missing_object_cannot_be_replayed() {
    for missing in [true, false] {
        let desk = Desk::new();
        let h = desk.open();
        let (s, _, _rx) = submit(&h);
        let path = desk.path(&h, 1);
        if missing {
            fs::remove_file(&path).unwrap();
        } else {
            let body = fs::read_to_string(&path).unwrap().replace("private payload", "changed");
            fs::write(&path, body).unwrap();
        }
        assert!(poll(&h, &s)["turn_id"].is_null());
        let db = h.run_store().unwrap();
        assert_eq!(db.run(1).unwrap().unwrap().state, RunState::Failed);
        assert!(db.attempts(1).unwrap().is_empty());
    }
}

#[test]
fn erase_revokes_matching_input_and_keeps_unrelated_work() {
    let desk = Desk::new();
    let h = desk.open();
    let (s, agent, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    let _later = h.send_to(&agent, Turn::new("something else")).unwrap();
    let search = Search::new(&[Needle::of("private payload")]);
    let mut plan = erase::Queued::prepare(Some(&h), &agent).unwrap();
    plan.search(&search);
    assert_eq!(plan.apply(Some(&h)).unwrap(), 1);
    assert!(!path.exists());
    assert_eq!(poll(&h, &s)["turn_id"], 2);
}

#[test]
fn queued_stop_and_unlinked_files_do_not_survive_restart() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, a, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    let orphan = path.with_file_name(format!("shell-v1-{}", "a".repeat(96)));
    fs::write(&orphan, b"crash while staging").unwrap();
    assert!(h.stop_turn(&a, 1));
    drop(h);
    let h = desk.open();
    assert!(!path.exists() && !orphan.exists());
    assert!(poll(&h, &attach(&h))["turn_id"].is_null());
}

#[test]
fn child_must_fit_the_parents_surfaces_and_grade() {
    let scope = |s: &str, c: &str| StoredReach { surfaces: vec![s.into()], ceiling: c.into() };
    let parent = scope("notes.read*", "standard");
    assert!(policy::within(&parent, &scope("notes.read_one", "safe")));
    assert!(!policy::within(&parent, &scope("notes", "safe")));
    assert!(!policy::within(&parent, &scope("notes.read*", "dangerous")));
    assert!(!policy::within(&parent, &scope("notes.*", "standard")));
    assert!(!policy::within(&parent, &scope("*", "safe")));
    assert!(!policy::within(&parent, &scope("notes.read", "unknown")));
}

#[test]
fn a_restarted_role_needs_the_original_catalog_reach_and_budget() {
    let desk = Desk::new();
    let h = desk.open();
    attach(&h);
    let a = h.start_agent("durable-test").unwrap();
    let catalog = Catalog::load();
    let role = catalog.find("reviewer").unwrap();
    reaches::hold(&h, &a, role).unwrap();
    let mut meta = AgentMeta::new(a.clone(), "Test");
    meta.role = Some(role.meta());
    let submit = |meta: &AgentMeta, version: &str| send(&h, meta, Turn::new("review"), None, Some(version));
    assert!(submit(&meta, "stale").is_err());
    meta.started = 1;
    assert!(submit(&meta, &role.digest()).is_err());
    meta.started = model::now();
    let _answer = submit(&meta, &role.digest()).unwrap();
    reaches::release(&a);
    drop(h);
    let h = desk.open();
    let job = poll(&h, &attach(&h));
    assert_eq!(job["turn_id"], 1);
    let token = job["agent_token"].as_str().unwrap();
    assert_eq!(reaches::lookup(token), Some(role.reach_for(&a.0)));
    let recovered = super::super::store().read(|s| s.agent(&a).unwrap().meta.clone());
    assert_eq!(recovered.started, meta.started);
    assert_eq!(recovered.role, meta.role);
    reaches::release(&a);
}

#[test]
fn a_changed_attachment_is_blocked_even_when_its_length_matches() {
    use sha2::{Digest, Sha256};
    let desk = Desk::new();
    let h = desk.open();
    let s = attach(&h);
    let a = h.start_agent("durable-test").unwrap();
    let path = desk.0.path().join("document");
    fs::write(&path, b"first").unwrap();
    let file = protocol::Attachment {
        path: path.to_string_lossy().into_owned(), size: 5,
        sha256: format!("{:x}", Sha256::digest(b"first")), ..Default::default()
    };
    let options = TurnOptions { attachments: vec![file], ..Default::default() };
    assert!(policy::files_available(Some(&options)));
    let _answer = h.send_to(&a, Turn::new("read").with_options(options)).unwrap();
    fs::write(&path, b"other").unwrap();
    assert!(poll(&h, &s)["turn_id"].is_null());
    assert!(h.run_store().unwrap().attempts(1).unwrap().is_empty());
}
