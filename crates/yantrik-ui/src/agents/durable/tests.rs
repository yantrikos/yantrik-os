use super::*;
mod keys;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::MetadataExt;
use tempfile::TempDir;
use yantrik_harness::protocol;
use yantrik_harness::redact::{Needle, Search};
use yantrik_harness::run_store::RunState;

fn send(
    host: &Host, meta: &AgentMeta, input: Turn, parent: Option<&Parent>, role_digest: Option<&str>,
) -> Result<Answer, String> {
    super::submit(host, meta, input, parent, role_digest, None).map(|(answer, _)| answer)
}

struct Desk(TempDir);

impl Desk {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn open(&self) -> Host {
        install(Host::new(vec![]), self.0.path().join("inputs"))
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
    let answer = h.send_to(&agent, Turn::typed("private payload")).unwrap();
    (session, agent, answer)
}

#[test]
fn a_proven_adapter_rejoins_the_saved_input_and_can_end_the_same_run() {
    for name in ["pi", "hermes"] {
        let desk = Desk::new();
        let h = desk.open();
        let mut attach = json!({"id":name, "name":name, "turn_leases":1, "conversations":true});
        let session = call(&h, protocol::ATTACH, attach.clone()).unwrap()["session"].clone();
        // Use an issued conversation. Restoring it updates the shared shell
        // registry, where the person's Lens must never become an agent row.
        let agent = h.start_agent_for(name, false).unwrap();
        let meta = AgentMeta::new(agent.clone(), "Test");
        let (_rx, key) = send_visible(&h, &meta, Turn::typed("private payload"), None, None, "visible", false).unwrap();
        let mut offer = poll(&h, session.as_str().unwrap())["offer"].clone();
        offer["proof"] = "a".repeat(64).into();
        let job = call(&h, protocol::POLL, json!({"session":session, "claim":offer})).unwrap();
        assert_eq!(job["text"], "private payload");
        attach["resume"] = json!([{
            "conversation":agent.conversation(), "turn_id":1, "agent_token":job["agent_token"],
            "lease":{"session":session, "generation":1, "proof":offer["proof"]}
        }]);
        let path = desk.path(&h, 1);
        let file = fs::read_to_string(&path).unwrap();
        assert!(!file.contains(offer["proof"].as_str().unwrap()));
        assert!(!file.contains(job["agent_token"].as_str().unwrap()));
        drop(h);
        let h = desk.open();
        let restored = take_restored(&h).pop().unwrap();
        assert_eq!(Some(restored.key), key);
        let result = call(&h, protocol::ATTACH, attach).unwrap();
        let grant = &result["resumed"][0];
        assert_eq!(grant["generation"], 2);
        call(&h, protocol::CHUNK, json!({"session":result["session"], "turn_id":1, "lease":grant, "delta":"only"})).unwrap();
        assert!(matches!(restored.answer.try_recv(), Ok(yantrik_harness::Chunk::Text(t)) if t == "only"));
        assert!(take_restored(&h).is_empty() && h.take_resumed().is_empty());
        call(&h, protocol::COMPLETE, json!({"session":result["session"], "turn_id":1, "lease":grant})).unwrap();
        let db = h.run_store().unwrap();
        assert_eq!(db.run(1).unwrap().unwrap().state, RunState::Done);
        assert_eq!(db.attempts(1).unwrap().len(), 1);
        sweep(&h);
        assert!(!path.exists());
    }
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
        let input = Turn::typed("child input").with_origin(Origin::desk()).with_context("trusted frame").with_options(options);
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
    let error = h.send_staged(&child, Some(&proof), yantrik_talk::Origin::Pressed.into(), |target, inputs| {
        let staged = owner(inputs).unwrap().stage_for(target, Turn::typed("child"), &meta, Some(&proof), None, None)?;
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
    let bad = desk.0.path().join("inputs");
    fs::write(&bad, b"x").unwrap();
    let h = desk.open();
    let s = attach(&h);
    let agent = h.start_agent("durable-test").unwrap();
    assert!(h.send_to(&agent, Turn::typed("secret")).unwrap_err().contains("0700"));
    assert!(call(&h, protocol::POLL, json!({"session":s})).is_err());
    assert!(h.live_turn(&agent).is_none());
    fs::remove_file(&bad).unwrap();
    let _rx = h.clone().send_to(&agent, Turn::typed("retry")).unwrap();
    assert_eq!(poll(&h, &s)["text"], "retry");
    assert!(poll(&h, &s)["turn_id"].is_null());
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
fn erase_retires_a_live_input_after_reopen_without_stopping_the_holder() {
    use yantrik_harness::run_store::{LeaseBinding, LeaseClock};
    let desk = Desk::new();
    let h = desk.open();
    let (_, agent, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    let clock = LeaseClock::current().unwrap();
    let holder = LeaseBinding::new("adapter-session", "first-proof").unwrap();
    let lease = h.run_store().unwrap().claim_leased(1, &holder, "1", clock, false).unwrap();
    sweep(&h);
    assert!(path.exists());
    drop(h);
    let h = desk.open();
    let db = h.run_store().unwrap();
    assert!(path.exists());
    assert_eq!(db.queued_inputs().unwrap().len(), 1);
    let reply = call(&h, protocol::ATTACH, json!({
        "id":"durable-test", "name":"Test", "conversations":true,
        "resume":[{"conversation":agent.conversation(), "agent_token":"", "turn_id":1, "prompt":"private payload"}]
    })).unwrap();
    assert_eq!(reply["refused"][0]["conversation"], agent.conversation());
    assert!(reply["resumed"].as_array().is_none_or(Vec::is_empty));
    assert!(h.take_resumed().is_empty());
    assert_eq!(db.next_run_id().unwrap(), 2);
    let mut plan = erase::Queued::prepare(Some(&h), &agent).unwrap();
    plan.search(&Search::new(&[Needle::of("private payload")]));
    assert_eq!(plan.apply(Some(&h)).unwrap(), 1);
    assert!(!path.exists());
    assert_eq!(db.run(1).unwrap().unwrap().state, RunState::Running);
    assert!(db.queued_inputs().unwrap().is_empty());
    // Reopening freezes the original writer. Only its proven successor can write.
    assert!(db.check_lease(lease.id, &holder, clock).is_err());
    let live = LeaseBinding::new("live-session", "live-proof").unwrap();
    let lease = db.resume_lease(lease.id, &holder, &live, "1", clock).unwrap();
    db.check_lease(lease.id, &live, clock).unwrap();
    drop(h);
    let reopened = desk.open();
    let db = reopened.run_store().unwrap();
    assert!(db.queued_inputs().unwrap().is_empty());
    db.freeze_leases(clock).unwrap();
    let next = LeaseBinding::new("new-session", "new-proof").unwrap();
    let resumed = db.resume_lease(lease.id, &live, &next, "1", clock).unwrap();
    assert!(resumed.replay_blocked);
    assert!(db.queued_inputs().unwrap().is_empty());
    db.finish_leased(resumed.id, &next, clock, RunState::Done).unwrap();
}

#[test]
fn erase_withdraws_a_fenced_turn_but_keeps_a_replacement_that_already_won() {
    use yantrik_harness::run_store::{LeaseBinding, LeaseClock};
    for replaced in [false, true] {
        let desk = Desk::new();
        let h = desk.open();
        let (_, agent, _rx) = submit(&h);
        let path = desk.path(&h, 1);
        let db = h.run_store().unwrap();
        let clock = LeaseClock { boot: [1; 16], elapsed_ms: 100 };
        let holder = LeaseBinding::new("adapter-session", "first-proof").unwrap();
        let next = LeaseBinding::new("new-session", "new-proof").unwrap();
        let lease = db.claim_leased(1, &holder, "1", clock, false).unwrap();
        let mut plan = erase::Queued::prepare(Some(&h), &agent).unwrap();
        plan.search(&Search::new(&[Needle::of("private payload")]));
        db.fence_lease(lease.id, clock, true).unwrap();
        let replacement = replaced.then(|| db.retry_leased(lease.id, &next, "2", clock).unwrap());
        assert_eq!(plan.apply(Some(&h)).unwrap(), 1);
        assert!(!path.exists());
        assert!(db.queued_inputs().unwrap().is_empty());
        if let Some(active) = replacement {
            db.finish_leased(active.id, &next, clock, RunState::Done).unwrap();
        } else {
            assert_eq!(db.run(1).unwrap().unwrap().state, RunState::Cancelled);
            assert!(db.retry_leased(lease.id, &next, "2", clock).is_err());
        }
    }
}

#[test]
fn erase_revokes_matching_input_and_keeps_unrelated_work() {
    let desk = Desk::new();
    let h = desk.open();
    let (s, agent, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    let _later = h.send_to(&agent, Turn::typed("something else")).unwrap();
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
    let submit = |meta: &AgentMeta, version: &str| send(&h, meta, Turn::typed("review"), None, Some(version));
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
    let _answer = h.send_to(&a, Turn::typed("read").with_options(options)).unwrap();
    fs::write(&path, b"other").unwrap();
    assert!(poll(&h, &s)["turn_id"].is_null());
    assert!(h.run_store().unwrap().attempts(1).unwrap().is_empty());
}

#[test]
fn live_mode_changes_do_not_reject_queued_or_subsequent_messages() {
    use crate::mind_mode::{self, Bypass, Mode};
    // The real mode setter persists a process-wide preference. Exercise it
    // in an isolated process and settings directory, away from other tests.
    if std::env::var_os("YANTRIK_MODE_PROBE").is_none() {
        let home = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env("YANTRIK_MODE_PROBE", "1")
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .output().unwrap();
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"), "{output:?}");
        return;
    }
    for next in [Mode::Auto, Mode::Plan] {
        mind_mode::person_set_mode(Mode::Ask, Bypass::Minutes15);
        let desk = Desk::new();
        let h = desk.open();
        let (s, a, _answer) = submit(&h);
        assert_eq!(poll(&h, &s)["turn_id"], 1);
        call(&h, protocol::COMPLETE, json!({"session":s,"turn_id":1})).unwrap();
        let main = h.ensure_main("durable-test").unwrap();
        let _main = h.send_to(&main, Turn::typed("queued")).unwrap();
        mind_mode::person_set_mode(next, Bypass::Minutes15);
        assert_eq!(mind_mode::current(), next);
        let meta = AgentMeta::new(a, "Test");
        let _answer = send(&h, &meta, Turn::typed("again"), None, None).unwrap();
        assert_eq!(poll(&h, &s)["text"], "queued");
        assert_eq!(poll(&h, &s)["text"], "again");
        let db = h.run_store().unwrap();
        assert_eq!(db.task(1).unwrap().unwrap().spec.mode, Mode::Ask.as_str());
        assert_eq!(db.turn(3).unwrap().unwrap().task_id, 1);
    }
}

#[test]
fn broken_database_is_preserved_together_with_its_inputs() {
    let desk = Desk::new();
    let dir = desk.0.path();
    let db = dir.join("runs.db");
    fs::write(&db, [0x42; 2048]).unwrap();
    let inputs = dir.join("inputs");
    fs::create_dir(&inputs).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&inputs, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(inputs.join("kept"), b"saved").unwrap();
    let h = desk.open();
    let backup = fs::read_dir(dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("runs-damaged-")).unwrap().path();
    assert_eq!(fs::read(backup.join("runs.db")).unwrap(), vec![0x42; 2048]);
    assert_eq!(fs::read(backup.join("inputs/kept")).unwrap(), b"saved");
    assert_eq!(backup.metadata().unwrap().mode() & 0o777, 0o700);
    let why = recovery_notice(&h).unwrap();
    assert!(why.contains("set aside") && why.contains("Erase cannot reach"));
    assert!(recovery_notice(&h).is_none());
    let (s, _, _rx) = submit(&h);
    assert_eq!(poll(&h, &s)["turn_id"], 1);
}

#[test]
fn retry_after_database_becomes_available_recovers_existing_queue_first() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, a, _rx) = submit(&h);
    drop(h);
    let path = desk.0.path().join("runs.db");
    let saved = path.with_extension("old");
    fs::rename(&path, &saved).unwrap();
    fs::create_dir(&path).unwrap();
    let h = desk.open();
    let s = attach(&h);
    let main = h.ensure_main("durable-test").unwrap();
    assert!(h.send_to(&main, Turn::typed("no")).unwrap_err().contains("send again"));
    assert!(h.run_store().is_none());
    fs::remove_dir(&path).unwrap();
    fs::rename(&saved, &path).unwrap();
    let _answer = h.send_to(&main, Turn::typed("new")).unwrap();
    assert_eq!(h.live_turn(&a), Some(1));
    assert_eq!(poll(&h, &s)["text"], "private payload");
    assert_eq!(poll(&h, &s)["text"], "new");
}

#[test]
fn a_failed_migration_does_not_replace_the_database() {
    let desk = Desk::new();
    let path = desk.0.path().join("runs.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE runs (unrecognized TEXT)").unwrap();
    let h = desk.open();
    attach(&h);
    let a = h.ensure_main("durable-test").unwrap();
    assert!(h.send_to(&a, Turn::typed("no")).unwrap_err().contains("upgrade"));
    assert!(db.prepare("SELECT unrecognized FROM runs").is_ok());
    assert!(recovery_notice(&h).is_none());
}

#[test]
fn an_unbound_turn_is_visible_and_stoppable_before_any_delivery() {
    let desk = Desk::new();
    let h = desk.open();
    let (_, a, _rx) = submit(&h);
    drop(h);
    let h = desk.open();
    assert!(h.waiting_turns()[&a].contains("reconnect"));
    let uid = Some(unsafe { libc::geteuid() });
    let args = json!({"id":"durable-test","name":"Test","conversations":true});
    let s = h.handle_from(protocol::ATTACH, &args, None, uid).unwrap()["session"].clone();
    let reply = h.handle_from(protocol::POLL, &json!({"session":s}), None, uid).unwrap();
    assert!(reply["turn_id"].is_null());
    assert!(h.waiting_turns()[&a].contains("different adapter"));
    h.pause(Some("private".into()));
    assert!(h.waiting_turns()[&a].contains("private mode"));
    assert!(h.stop_turn(&a, 1));
    assert!(h.waiting_turns().is_empty());
    assert!(desk.open().waiting_turns().is_empty());
}

#[test]
fn erase_withdraws_corrupt_objects_and_keeps_readable_non_matches() {
    let desk = Desk::new();
    let h = desk.open();
    let (s, a, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    fs::write(&path, b"broken").unwrap();
    let _other = h.send_to(&a, Turn::typed("keep")).unwrap();
    let mut plan = erase::Queued::prepare(Some(&h), &a).unwrap();
    plan.search(&Search::new(&[Needle::of("unrelated")]));
    assert_eq!(plan.apply(Some(&h)).unwrap(), 1);
    assert!(!path.exists());
    assert_eq!(poll(&h, &s)["turn_id"], 2);
}

#[test]
fn desk_message_explains_an_active_phone_hold() {
    let desk = Desk::new();
    let h = desk.open();
    attach(&h);
    let a = h.start_agent("durable-test").unwrap();
    let hold = reaches::hold_remote(&h, &a).unwrap();
    assert!(h.send_to(&a, Turn::typed("desk")).unwrap_err().contains("phone"));
    drop(hold);
    assert!(h.send_to(&a, Turn::typed("desk")).is_ok());
}

#[test]
fn claim_and_stop_retire_objects_even_after_an_idle_sweep() {
    let desk = Desk::new();
    let h = desk.open();
    let (s, a, _rx) = submit(&h);
    let _rx2 = h.send_to(&a, Turn::typed("later")).unwrap();
    let first = desk.path(&h, 1);
    let second = desk.path(&h, 2);
    sweep(&h);
    assert!(!h.take_retired_inputs());
    assert!(first.exists() && second.exists());
    assert_eq!(poll(&h, &s)["turn_id"], 1);
    sweep(&h);
    assert!(!first.exists() && second.exists());
    assert!(!h.take_retired_inputs());
    assert!(h.stop_turn(&a, 2));
    sweep(&h);
    assert!(!second.exists());
}

#[test]
fn temporary_read_failure_does_not_erase_or_report_a_search_limit() {
    let desk = Desk::new();
    let root = desk.0.path().join("root");
    let h = install(Host::new(vec![]), root.join("inputs"));
    let (s, a, _rx) = submit(&h);
    let saved = desk.0.path().join("original");
    fs::rename(&root, &saved).unwrap();
    std::os::unix::fs::symlink(&root, &root).unwrap();
    let result = erase::Queued::prepare(Some(&h), &a);
    fs::remove_file(&root).unwrap();
    fs::rename(&saved, &root).unwrap();
    assert!(result.err().is_some_and(|why| why.contains("try Erase again")));
    assert_eq!(poll(&h, &s)["turn_id"], 1);
}

mod recovery;
mod labels;
