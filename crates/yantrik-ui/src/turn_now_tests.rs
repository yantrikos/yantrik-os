use super::*;
use crate::agents::Store;

fn here(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

/// The agent store's stamp for `agent`: something came from its turn at `at`.
fn event(agent: &str, at: Instant) -> HashMap<String, Instant> {
    HashMap::from([(agent.to_string(), at)])
}

fn min(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

#[test]
fn a_turn_that_never_ends_is_closed_by_the_next_begin_once_it_is_quiet() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-a:1", "turn-now-h1", t0);
    assert!(shared().is_open_for("turn-now-h1"));
    begin_at("turn-now-b:1", "turn-now-h2", t0 + MAX_OPEN);
    assert!(!shared().is_open_for("turn-now-h1"), "the quiet turn was closed");
    assert!(shared().is_open_for("turn-now-h2"));
    end("turn-now-b:1");
    end("turn-now-a:1");
    assert!(!shared().is_open_for("turn-now-h2"));
}

#[test]
fn an_open_turn_holds_the_idle_lock_and_the_count_restarts_at_its_end() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-i:1", "turn-now-hi", t0);
    let held = hold_at(t0 + Duration::from_secs(400));
    assert_eq!(held, Hold::Open);
    assert_eq!(counted_idle(400, held, t0), None, "300 s idle, and no lock while the turn is open");
    end("turn-now-i:1");
    let now = Instant::now();
    let after = hold_at(now);
    assert!(matches!(after, Hold::Since(Some(_))));
    // The person was idle 400 s, but the count began at the turn's end.
    assert_eq!(counted_idle(400, after, now), Some(0));
    assert_eq!(counted_idle(400, after, now + Duration::from_secs(300)), Some(300));
}

#[test]
fn a_turn_of_an_hour_with_an_event_every_minute_stays_open_but_holds_the_lock_no_longer_than_before() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-l:1", "turn-now-hl", t0);
    mark_person_started("turn-now-l:1");
    for m in 1..=60 {
        let now = t0 + min(m);
        expire_stale_at(now, &here(&["turn-now-hl"]), &event("turn-now-l:1", now));
    }
    let hour = t0 + min(60);
    assert!(shared().is_open_for("turn-now-hl"), "past MAX_OPEN, the harness still answers");
    assert!(persons_turn_open_for_at("turn-now-l:1", hour, None), "and the mind may still act for the person");
    assert_eq!(hold_at(t0 + LOCK_HOLD - Duration::from_secs(1)), Hold::Open, "the screen stays open for the first 15 minutes");
    let h = hold_at(hour);
    assert_eq!(h, Hold::Since(Some(t0 + LOCK_HOLD)), "and then the idle count restarts where the hold ended, not after an hour");
    assert_eq!(counted_idle(10_000, h, hour), Some(2700));
    end("turn-now-l:1");
    assert!(!shared().is_open_for("turn-now-hl"));
}

#[test]
fn a_connected_harness_with_no_event_for_sixteen_minutes_is_over_and_the_next_event_opens_it_again() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-q:1", "turn-now-hq", t0);
    mark_person_started("turn-now-q:1");
    // A word at minute 2, then silence with a beating heart: listed every tick, no event.
    expire_stale_at(t0 + min(2), &here(&["turn-now-hq"]), &event("turn-now-q:1", t0 + min(2)));
    expire_stale_at(t0 + min(16), &here(&["turn-now-hq"]), &event("turn-now-q:1", t0 + min(2)));
    assert!(shared().is_open_for("turn-now-hq"), "14 minutes of silence is still working");
    let quiet = t0 + min(18);
    expire_stale_at(quiet, &here(&["turn-now-hq"]), &event("turn-now-q:1", t0 + min(2)));
    assert!(!shared().is_open_for("turn-now-hq"), "past 15 minutes since the last event: over, and the held work woken");
    assert!(!persons_turn_open_for_at("turn-now-q:1", quiet, None));
    let h = hold_at(quiet);
    assert_eq!(h, Hold::Since(Some(t0 + LOCK_HOLD)), "the lock was let go at its own limit");
    // The command ends at minute 31 and says so.
    let spoke = t0 + min(31);
    expire_stale_at(spoke, &here(&["turn-now-hq"]), &event("turn-now-q:1", spoke));
    assert!(shared().is_open_for("turn-now-hq"), "the event opens the turn again");
    assert!(persons_turn_open_for_at("turn-now-q:1", spoke, None));
    assert!(matches!(hold_at(spoke), Hold::Since(Some(_))), "but not the lock, which was let go");
    end("turn-now-q:1");
    assert!(!shared().is_open_for("turn-now-hq"));
}

#[test]
fn a_harness_that_dies_in_the_middle_leaves_nothing_held() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-k:1", "turn-now-hk", t0);
    mark_person_started("turn-now-k:1");
    let busy = t0 + min(5);
    expire_stale_at(busy, &here(&["turn-now-hk"]), &event("turn-now-k:1", busy));
    assert_eq!(hold_at(busy), Hold::Open);
    // Killed a minute after its last word: the host drops it; the next tick sees that, and the turn is
    // over at once, though its last event is far inside MAX_OPEN.
    let gone = t0 + min(6);
    expire_stale_at(gone, &here(&[]), &event("turn-now-k:1", busy));
    assert!(!shared().is_open_for("turn-now-hk"), "the turn is closed, and the held work woken");
    assert!(!persons_turn_open_for_at("turn-now-k:1", gone, None));
    let h = hold_at(gone);
    assert!(matches!(h, Hold::Since(Some(_))), "{h:?}");
    assert!(counted_idle(10_000, h, gone + Duration::from_secs(5)).unwrap() <= 5, "the idle count starts where it was noticed");
    end("turn-now-k:1");
}

#[test]
fn a_harness_that_dies_after_the_lock_was_let_go_restarts_the_count_where_it_was_let_go() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-z:1", "turn-now-hz", t0);
    for m in 1..=40 {
        expire_stale_at(t0 + min(m), &here(&["turn-now-hz"]), &event("turn-now-z:1", t0 + min(m)));
    }
    let gone = t0 + min(41);
    expire_stale_at(gone, &here(&[]), &event("turn-now-z:1", t0 + min(40)));
    assert!(!shared().is_open_for("turn-now-hz"));
    assert_eq!(hold_at(gone), Hold::Since(Some(t0 + LOCK_HOLD)), "not the minute the loss was noticed");
}

#[test]
fn a_harness_gone_silent_is_dropped_by_its_presence_and_the_turn_with_it() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-s:1", "turn-now-hs", t0);
    // Still listed (its last sign inside the 90 s of `PRESENCE_TIMEOUT_SECS`): held.
    expire_stale_at(t0 + Duration::from_secs(89), &here(&["turn-now-hs"]), &HashMap::new());
    assert!(shared().is_open_for("turn-now-hs"));
    // Silent past it, the host no longer lists it: the next tick closes the turn.
    expire_stale_at(t0 + Duration::from_secs(95), &here(&["turn-now-other"]), &HashMap::new());
    assert!(!shared().is_open_for("turn-now-hs"));
}

#[test]
fn the_idle_lock_and_the_working_limit_are_each_one_named_value() {
    assert_eq!(MAX_OPEN, min(15));
    assert_eq!(LOCK_HOLD, min(15), "the lock is held no longer than it was before turns could last");
}

#[test]
fn the_companion_has_no_events_to_watch_and_is_counted_from_its_start() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-c:1", crate::wire::harness::BUILTIN_ID, t0);
    // Not listed among the connected harnesses, and not lost for that.
    expire_stale_at(t0 + min(10), &here(&[]), &HashMap::new());
    assert_eq!(hold_at(t0 + min(10)), Hold::Open);
    expire_stale_at(t0 + min(16), &here(&[]), &HashMap::new());
    assert!(!shared().is_open_for(crate::wire::harness::BUILTIN_ID));
    end("turn-now-c:1");
}

#[test]
fn the_companions_person_turn_holds_the_idle_lock_until_it_ends() {
    let _serial = serial();
    let t0 = Instant::now();
    let id = persons_begin_at(t0);
    assert_eq!(hold_at(t0 + Duration::from_secs(400)), Hold::Open);
    persons_end(id);
    assert!(matches!(hold_at(Instant::now()), Hold::Since(Some(_))), "the count restarts at the turn's end");
}

#[test]
fn the_tick_ends_a_hold_at_max_open_with_no_new_turn() {
    let _serial = serial();
    let t0 = Instant::now();
    let id = persons_begin_at(t0);
    begin_at("turn-now-x:1", "turn-now-hx", t0);
    let late = t0 + MAX_OPEN + Duration::from_secs(5);
    expire_stale_at(late, &here(&["turn-now-hx"]), &event("turn-now-x:1", t0 + min(10)));
    assert!(shared().is_open_for("turn-now-hx"), "the connected agent spoke 5 minutes ago: still working");
    assert!(PERSONS.lock().unwrap().as_ref().is_none_or(|m| !m.contains_key(&id)), "the companion's is forgotten");
    let h = hold_at(late);
    assert!(matches!(h, Hold::Since(Some(_))), "{h:?}: the lock's own limit has passed");
    expire_stale_at(late, &here(&[]), &HashMap::new());
    assert!(!shared().is_open_for("turn-now-hx"), "closed once its harness is gone");
    assert!(counted_idle(10_000, hold_at(late), late).unwrap() <= 5 + 1);
}

#[test]
fn a_turn_that_ends_after_the_hold_gave_out_restarts_no_count() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-e:1", "turn-now-he", t0);
    for m in 1..=19 {
        expire_stale_at(t0 + min(m), &here(&["turn-now-he"]), &event("turn-now-e:1", t0 + min(m)));
    }
    // It ends at 19:50 (the idle lock is set to 5 minutes): the hold gave out at 15:00, as before.
    end_at("turn-now-e:1", t0 + min(19) + Duration::from_secs(50));
    let h = hold_at(t0 + min(20));
    assert_eq!(h, Hold::Since(Some(t0 + LOCK_HOLD)));
    assert!(counted_idle(10_000, h, t0 + min(20)).unwrap() >= 5 * 60, "locked at 20:00, as it was when the turn was forgotten at 15:00");
}

#[test]
fn a_turn_that_ends_inside_the_hold_restarts_the_count_at_its_end() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-f:1", "turn-now-hf", t0);
    end_at("turn-now-f:1", t0 + min(7));
    assert_eq!(hold_at(t0 + min(8)), Hold::Since(Some(t0 + min(7))));
}

/// Main's rule, before turns could last: the turn is forgotten at 15 minutes at the latest, and the
/// lock comes `timeout` after that, or after its end if earlier.
fn lock_minute_before(timeout: u64, end: u64) -> u64 {
    end.min(15) + timeout
}

#[test]
fn the_lock_never_comes_later_than_it_did_before_turns_could_last() {
    let _serial = serial();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for run in 0..300 {
        *LAST_END.lock().unwrap() = None;
        let (timeout, end) = (1 + next(20), 1 + next(240));
        let (agent, harness) = (format!("turn-now-r:{run}"), "turn-now-hr");
        let t0 = Instant::now();
        begin_at(&agent, harness, t0);
        let mut locked = None;
        let mut last = t0;
        for m in 0..=end + 40 {
            let now = t0 + min(m);
            if m <= end {
                if next(3) != 0 {
                    last = now;
                }
                expire_stale_at(now, &here(&[harness]), &event(&agent, last));
            }
            if m == end {
                end_at(&agent, now);
            }
            // The person was last there when the turn began, and has not been since.
            if locked.is_none() && counted_idle(m * 60, hold_at(now), now).is_some_and(|c| c >= timeout * 60) {
                locked = Some(m);
            }
        }
        assert_eq!(locked, Some(lock_minute_before(timeout, end)), "run {run}: lock {timeout} min, ended at {end}");
    }
}

#[test]
fn what_the_mind_said_a_moment_ago_opens_it_before_the_tick_has_seen_it() {
    let _serial = serial();
    let t0 = Instant::now();
    begin_at("turn-now-p:1", "turn-now-hp", t0);
    mark_person_started("turn-now-p:1");
    let late = t0 + min(20);
    assert!(!persons_turn_open_for_at("turn-now-p:1", late, None), "quiet for 20 minutes");
    assert!(persons_turn_open_for_at("turn-now-p:1", late, Some(late - Duration::from_secs(3))), "a word 3 seconds ago, no tick since");
    assert!(!persons_turn_open_for_at("turn-now-p:1", late, Some(t0 + min(2))), "a word long ago");
    end("turn-now-p:1");
}

#[test]
fn the_stamp_is_the_stores_own_and_a_wall_clock_set_back_does_not_move_it() {
    use crate::agents::model::{AgentId, Event, Provenance};
    let _serial = serial();
    let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1_790_000_000));
    let reading = clock.clone();
    let mut store = Store::with_clock(Box::new(move || reading.load(std::sync::atomic::Ordering::SeqCst)));
    let id = AgentId("turn-now-w:1".to_string());
    let t0 = Instant::now();
    begin_at(&id.0, "turn-now-hw", t0);
    store.open_turn(&id, "go");
    store.event(&id, &Event::Status { text: "working".into() }, Provenance::Reported);
    let heard = heard_in(&store, std::slice::from_ref(&id.0));
    assert!(heard.contains_key(&id.0));
    // Six hours back, and the shell changes the row: a silent turn is still over at minute 16.
    clock.fetch_sub(6 * 3600, std::sync::atomic::Ordering::SeqCst);
    store.note(&id, "a line from the shell");
    let heard = heard_in(&store, std::slice::from_ref(&id.0));
    let quiet = *heard.get(&id.0).unwrap() + min(16);
    expire_stale_at(quiet, &here(&["turn-now-hw"]), &heard);
    assert!(!shared().is_open_for("turn-now-hw"));
    end(&id.0);
    assert!(heard_in(&Store::new(), std::slice::from_ref(&id.0)).is_empty(), "an agent the store does not know has no stamp");
}

#[test]
fn describe_names_open_harnesses_and_paused_work_and_nothing_else() {
    let _serial = serial();
    begin("turn-now-d:1", "turn-now-hd");
    let d = for_describe();
    assert!(d["open_turns"].as_array().unwrap().iter().any(|t| t["harness"] == "turn-now-hd" && t["turns"] == 1), "{d}");
    assert!(d["paused"].is_array());
    end("turn-now-d:1");
    let d = for_describe();
    assert!(!d["open_turns"].as_array().unwrap().iter().any(|t| t["harness"] == "turn-now-hd"), "{d}");
}

#[test]
fn the_line_is_one_sentence_of_names_and_goes_when_nothing_is_held() {
    assert_eq!(words_of(&[]), None);
    assert_eq!(words_of(&["learning".into(), "narrative".into()]).as_deref(), Some("Paused while you're being answered: learning, narrative"));
}
