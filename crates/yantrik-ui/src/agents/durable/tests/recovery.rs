use super::*;

fn visible(h: &Host, lens: bool) -> (AgentId, String) {
    attach(h);
    let agent = h.ensure_main("durable-test").unwrap();
    let meta = AgentMeta::new(agent.clone(), "Test Mind");
    let (_, key) = send_visible(h, &meta, Turn::typed("adapter handover"), None, None, "visible request", lens).unwrap();
    (agent, key.unwrap())
}

#[test]
fn lens_rejoins_the_same_session_twice_and_gets_the_only_answer() {
    use crate::agents::store::Store;
    use crate::wire::lens_queue;
    let desk = Desk::new();
    let sessions = tempfile::tempdir().unwrap();
    let (agent, key) = visible(&desk.open(), true);
    let mut store = Store::new();
    store.open_saved(&agent, "visible request", &key, true);
    for restart in 1..=2 {
        store.save(sessions.path()).unwrap();
        store = Store::load(sessions.path(), Box::new(model::now));
        let h = desk.open();
        assert_eq!(saved_notice(&h).unwrap().1, "1 saved message is waiting for Test Mind");
        assert!(saved_notice(&h).is_none());
        assert_eq!(h.waiting_turns()[&agent], "Saved. Waiting for Test Mind to reconnect.");
        let r = take_restored(&h).pop().unwrap();
        assert!(r.lens);
        assert_eq!(r.prompt, "visible request");
        assert_eq!(r.key, key);
        assert!(take_restored(&h).is_empty());
        lens_queue::restore(r.agent.clone(), r.id);
        assert_eq!(lens_queue::answering(&h), agent);
        store.open_saved(&agent, &r.prompt, &r.key, r.lens);
        let a = store.agent(&agent).unwrap();
        assert_eq!(a.turns.len(), 1);
        assert!(!a.open_turn().unwrap().lost);
        assert!(a.open_turn().unwrap().n > store.fence(&agent));
        assert!(a.open_turn().unwrap().items.is_empty());
        assert!(!a.status.contains("interrupted"));
        let db = h.run_store().unwrap();
        assert!(db.attempts(1).unwrap().is_empty());
        assert!(h.take_rejoined_claims().is_empty());
        if restart == 2 {
            let s = attach(&h);
            assert_eq!(poll(&h, &s)["text"], "adapter handover");
            assert_eq!(h.take_rejoined_claims(), vec![agent.clone()]);
            call(&h, protocol::CHUNK, json!({"session":s, "turn_id":1, "delta":"READY"})).unwrap();
            call(&h, protocol::COMPLETE, json!({"session":s, "turn_id":1})).unwrap();
            assert!(matches!(r.answer.try_recv(), Ok(yantrik_harness::Chunk::Text(t)) if t == "READY"));
            assert!(h.take_resumed().is_empty());
            assert_eq!(db.attempts(1).unwrap().len(), 1);
            store.text(&agent, "READY");
            store.close_turn(&agent, true);
            let a = store.agent(&agent).unwrap();
            assert_eq!(a.turns.len(), 1);
            assert_eq!(a.turns[0].ok, Some(true));
        }
    }
    assert!(take_restored(&desk.open()).is_empty());
}

#[test]
fn an_agents_request_on_main_is_not_a_lens_message_even_if_it_finishes_before_the_tick() {
    let desk = Desk::new();
    visible(&desk.open(), false);
    let h = desk.open();
    let s = attach(&h);
    assert_eq!(poll(&h, &s)["turn_id"], 1);
    call(&h, protocol::CHUNK, json!({"session":s, "turn_id":1, "delta":"quick"})).unwrap();
    call(&h, protocol::COMPLETE, json!({"session":s, "turn_id":1})).unwrap();
    sweep(&h);
    assert!(saved_notice(&h).is_none());
    let r = take_restored(&h).pop().unwrap();
    assert!(!r.lens);
    assert!(matches!(r.answer.try_recv(), Ok(yantrik_harness::Chunk::Text(t)) if t == "quick"));
    assert!(h.take_resumed().is_empty());
}

#[test]
fn an_erased_display_prompt_never_reappears_in_the_lens() {
    let desk = Desk::new();
    let (agent, _) = visible(&desk.open(), true);
    let h = desk.open();
    let mut plan = erase::Queued::prepare(Some(&h), &agent).unwrap();
    plan.search(&Search::new(&[Needle::of("visible request")]));
    assert_eq!(plan.apply(Some(&h)).unwrap(), 1);
    assert!(take_restored(&h).is_empty());
    assert!(saved_notice(&h).is_none());
    assert!(take_restored(&desk.open()).is_empty());
}

#[test]
fn a_poll_alone_reopens_storage_and_delivers_the_previous_queue() {
    let desk = Desk::new();
    let _ = submit(&desk.open());
    let db = desk.0.path().join("runs.db");
    let saved = db.with_extension("saved");
    fs::rename(&db, &saved).unwrap();
    fs::create_dir(&db).unwrap();
    let h = desk.open();
    let s = attach(&h);
    assert!(h.run_store().is_none());
    fs::remove_dir(&db).unwrap();
    fs::rename(saved, db).unwrap();
    assert_eq!(poll(&h, &s)["text"], "private payload");
    assert_eq!(h.run_store().unwrap().attempts(1).unwrap().len(), 1);
}

#[test]
fn rollback_preserves_newer_runs_and_queued_inputs_and_allows_a_new_send() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new();
    let h = desk.open();
    let _ = submit(&h);
    let input = desk.path(&h, 1);
    drop(h);
    let dir = desk.0.path();
    rusqlite::Connection::open(dir.join("runs.db")).unwrap()
        .execute("UPDATE meta SET value = 999 WHERE key = 'schema_version'", []).unwrap();
    let h = desk.open();
    let why = recovery_notice(&h).unwrap();
    assert!(why.contains("rolled back") && why.contains("Erase cannot reach"));
    assert!(recovery_notice(&h).is_none());
    let backup = fs::read_dir(dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("runs-newer-")).unwrap().path();
    assert_eq!(backup.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert!(backup.join("inputs").join(input.file_name().unwrap()).exists());
    let version: i64 = rusqlite::Connection::open(backup.join("runs.db")).unwrap()
        .query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 999);
    assert!(h.waiting_turns().is_empty());
    let (s, _, _rx) = submit(&h);
    assert_eq!(poll(&h, &s)["turn_id"], 1);
}

#[test]
fn only_the_exact_submission_can_reopen_an_interrupted_turn() {
    use crate::agents::store::Store;
    let sessions = tempfile::tempdir().unwrap();
    let agent = AgentId::new("test", AgentId::MAIN);
    let mut store = Store::new();
    store.open_saved(&agent, "same", "original", false);
    store.save(sessions.path()).unwrap();
    let mut store = Store::load(sessions.path(), Box::new(model::now));
    store.open_saved(&agent, "same", "another", false);
    let a = store.agent(&agent).unwrap();
    assert_eq!(a.turns.len(), 2);
    assert!(a.turns[0].lost);
    assert!(a.turns[1].open());
}

#[test]
fn a_failed_sweep_does_not_try_again_on_the_next_tick() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new();
    let h = desk.open();
    let (s, _, _rx) = submit(&h);
    let path = desk.path(&h, 1);
    assert_eq!(poll(&h, &s)["turn_id"], 1);
    let dir = path.parent().unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    sweep(&h);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    sweep(&h);
    assert!(path.exists());
    assert!(h.run_store().unwrap().queued_inputs().unwrap().is_empty());
}

#[test]
fn restored_lens_stop_cancels_the_observed_turn_before_reattach() {
    let desk = Desk::new();
    let (agent, _) = visible(&desk.open(), true);
    let h = desk.open();
    let r = take_restored(&h).pop().unwrap();
    crate::wire::lens_queue::restore(r.agent, r.id);
    let target = crate::wire::lens_queue::answering(&h);
    assert_eq!(target, agent);
    assert!(h.stop_turn(&target, r.id));
    assert!(matches!(r.answer.try_recv(), Ok(yantrik_harness::Chunk::Failed(_))));
    assert!(h.run_store().unwrap().attempts(r.id).unwrap().is_empty());
    assert!(take_restored(&desk.open()).is_empty());
}

#[test]
fn failed_poll_reopens_back_off_but_a_send_can_retry_immediately() {
    let desk = Desk::new();
    let path = desk.0.path().join("runs.db");
    fs::create_dir(&path).unwrap();
    let h = desk.open();
    let s = attach(&h);
    let try_poll = || call(&h, protocol::POLL, json!({"session":s}));
    assert!(try_poll().is_err());
    fs::remove_dir(path).unwrap();
    assert!(try_poll().is_err());
    assert!(h.run_store().is_none());
    let main = h.ensure_main("durable-test").unwrap();
    let _answer = h.send_to(&main, Turn::typed("new")).unwrap();
    assert_eq!(try_poll().unwrap()["text"], "new");
}
