//! The person's open turns, told to the gateway's "now" (#1407 step 2).
//!
//! The shell opens a turn for a harness when the person sends to it, and closes it where
//! `answered_turns` already learns the turn's end (`Agents::close_turn`). The gateway reads class 0
//! only from an open turn; the companion holds its own work while one is open
//! (`yantrik_ml::asked`), and Mind View says so ([`paused_words`]).
//!
//! A turn is open while something comes from it. The shell takes a turn for over when its harness is no
//! longer connected (the host's own record of it, `Host::list`: any session call and the heartbeat a
//! harness sends every 20 s keep it listed; 90 s without one, or its process gone, drops it) or when
//! nothing has come from the turn for [`MAX_OPEN`]: a word, a thought, a tool's start or end, an output,
//! each of which the agent store stamps (`Agent::touched`). A heartbeat says a program is there, not that
//! it works, so it does not count. The turn is not forgotten when it goes quiet: the next event opens it
//! again (the tick sees the newer stamp). The companion runs in this process and has no connection or
//! events to watch, so its turn is counted from its start.
//!
//! The idle lock is a separate rule, in one place: [`LOCK_HOLD`].

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use yantrik_gateway::now::{shared, Turn};

/// How long a turn may go without anything coming from it (counted from its last event, or its start)
/// and still be taken for working.
pub const MAX_OPEN: Duration = Duration::from_secs(15 * 60);

/// The longest an open turn holds off the idle lock, counted from the turn's beginning (the person's
/// last word), whatever the turn does. Whether a working mind may keep an unattended screen open for
/// longer is the owner's decision (#2020): this is the one line that says so.
pub const LOCK_HOLD: Duration = Duration::from_secs(15 * 60);

/// Whether a turn begun at `since` still holds off the idle lock at `now`.
fn lock_holds(since: Instant, now: Instant) -> bool {
    now.saturating_duration_since(since) < LOCK_HOLD
}

/// An open turn of an agent: the gateway's handle (none while the turn is quiet), when the person sent,
/// the last time something came from it, and the harness that owes the answer.
struct Open {
    turn: Option<Turn>,
    since: Instant,
    last_event: Instant,
    harness: String,
}

impl Open {
    fn new(harness: &str, at: Instant) -> Open {
        Open { turn: Some(shared().open_turn(harness)), since: at, last_event: at, harness: harness.to_string() }
    }

    /// When the turn stops counting as working if nothing more comes from it.
    fn quiet_at(&self) -> Instant {
        self.last_event.max(self.since) + MAX_OPEN
    }

    /// Something came from the turn within [`MAX_OPEN`].
    fn working(&self, now: Instant) -> bool {
        now < self.quiet_at()
    }

    /// Its harness (other than the companion) is not among the `connected` ones.
    fn lost(&self, connected: &[String]) -> bool {
        self.harness != crate::wire::harness::BUILTIN_ID && !connected.contains(&self.harness)
    }

    /// Whether the turn holds off the idle lock at `now`.
    fn holds_lock(&self, now: Instant) -> bool {
        self.working(now) && lock_holds(self.since, now)
    }

    /// When the turn stopped holding off the idle lock, once it has: the idle count restarts there.
    fn lock_freed_at(&self) -> Instant {
        self.quiet_at().min(self.since + LOCK_HOLD)
    }
}

static OPEN: Mutex<Option<HashMap<String, Open>>> = Mutex::new(None);

/// The agents whose open turn (in [`OPEN`]) is one the person typed: the Lens's own words, not a program
/// on the control socket driving the same callback (#1774). Read only together with [`OPEN`].
static PERSON_STARTED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

/// When the person's last turn ended (or was given up): the idle lock counts from here.
static LAST_END: Mutex<Option<Instant>> = Mutex::new(None);

/// The turns the companion's worker is answering for the person (`turn_source::PersonsTurn`), by id.
static PERSONS: Mutex<Option<HashMap<u64, Instant>>> = Mutex::new(None);
static NEXT_PERSONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The person sent to `agent`: its harness has a turn open.
pub fn begin(agent: &str, harness: &str) {
    begin_at(agent, harness, Instant::now());
}

fn begin_at(agent: &str, harness: &str, at: Instant) {
    crate::turn_source::attached_turn_begins(agent);
    // A new turn is not the person's until the shell marks it so ([`mark_person_started`]).
    if let Some(set) = PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(agent);
    }
    let expired: Vec<Turn> = {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let map = open.get_or_insert_with(HashMap::new);
        // Only what is quiet here: whether a harness is still connected, and whether a quiet turn has
        // spoken again, is the tick's to ask ([`expire_stale`]).
        let mut gone: Vec<Turn> = map.values_mut().filter(|o| !o.working(at)).filter_map(|o| o.turn.take()).collect();
        // A second send before the first ended replaces it: still one turn open for the agent.
        gone.extend(map.insert(agent.to_string(), Open::new(harness, at)).and_then(|o| o.turn));
        gone
    };
    // Dropped outside the lock: closing wakes held work.
    drop(expired);
}

/// The turn just begun for `agent` was started by the person's own words: the shell says so where it
/// dispatches the Lens's turn (`agents::feed::lens_turn`, told `typed()`), never the caller.
pub fn mark_person_started(agent: &str) {
    PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(agent.to_string());
}

/// Whether `agent` has, right now, a turn open that the person started: begun, not ended, working. Another agent's, an earlier turn's (ended), or a program's `send_message` is not.
pub fn persons_turn_open_for(agent: &str) -> bool {
    persons_turn_open_for_at(agent, Instant::now())
}

fn persons_turn_open_for_at(agent: &str, now: Instant) -> bool {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(agent)).is_some_and(|o| o.working(now));
    open && PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(agent))
}

/// The turn of `agent` ended (answered, stopped, or the agent was removed).
pub fn end(agent: &str) {
    if let Some(set) = PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(agent);
    }
    let ended = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(agent));
    if ended.is_some() {
        *LAST_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    drop(ended);
}

/// The companion's worker begins answering a turn the person started: it holds off the idle lock too.
pub fn persons_begin() -> u64 {
    persons_begin_at(Instant::now())
}

fn persons_begin_at(at: Instant) -> u64 {
    let id = NEXT_PERSONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    PERSONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, at);
    id
}

/// That turn ended.
pub fn persons_end(id: u64) {
    let ended = PERSONS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&id));
    if ended.is_some() {
        *LAST_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}

/// Turns that never reported their end stop even when no new turn begins: the system tick calls this.
/// An agent's turn is closed, which wakes the work held for it, once its harness is no longer connected
/// (the host's list, which holds no one past `PRESENCE_TIMEOUT_SECS` without a sign) and forgotten; once
/// nothing has come from it for [`MAX_OPEN`] it is closed too, and opened again by the next event (the
/// agent store's `touched`). A person's turn of the companion is only forgotten at [`MAX_OPEN`] (its
/// worker owns the gateway's handle).
pub fn expire_stale() {
    let now = Instant::now();
    let connected: Vec<String> = crate::wire::harness::host().map(|h| h.list().into_iter().filter(|e| !e.builtin).map(|e| e.id).collect()).unwrap_or_default();
    expire_stale_at(now, &connected, &last_events(now));
}

/// When something last came from each agent that has a turn open, as the agent store stamped it
/// (unix seconds, brought onto `now`'s clock).
fn last_events(now: Instant) -> HashMap<String, Instant> {
    let agents: Vec<String> = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    let unix = crate::agents::model::now();
    // The store is read with no lock of ours held.
    crate::agents::store().read(|store| {
        agents
            .into_iter()
            .filter_map(|k| {
                let touched = store.agent(&crate::agents::AgentId(k.clone()))?.touched;
                let ago = Duration::from_secs(unix.saturating_sub(touched));
                Some((k, now.checked_sub(ago)?))
            })
            .collect()
    })
}

/// [`expire_stale`] at `now`, with the harnesses the host lists and when each agent last had an event.
fn expire_stale_at(now: Instant, connected: &[String], events: &HashMap<String, Instant>) {
    let mut gave_out: Option<Instant> = None;
    let mut note = |at: Instant| gave_out = Some(gave_out.map_or(at, |t| t.max(at)));
    let mut closed: Vec<Turn> = Vec::new();
    if let Some(map) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let lost: Vec<String> = map.iter().filter(|(_, o)| o.lost(connected)).map(|(k, _)| k.clone()).collect();
        for k in lost {
            if let Some(o) = map.remove(&k) {
                // The lock may have been let go before the loss was noticed: the count restarts there.
                note(o.lock_freed_at().min(now));
                closed.extend(o.turn);
            }
        }
        for (k, o) in map.iter_mut() {
            if let Some(&at) = events.get(k) {
                o.last_event = o.last_event.max(at.min(now));
            }
            match (o.working(now), o.turn.is_some()) {
                (true, false) => o.turn = Some(shared().open_turn(&o.harness)),
                (false, true) => closed.extend(o.turn.take()),
                _ => {}
            }
        }
    }
    if let Some(map) = PERSONS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.retain(|_, b| {
            let stale = now.saturating_duration_since(*b) >= MAX_OPEN;
            if stale {
                note((*b + MAX_OPEN).min(*b + LOCK_HOLD));
            }
            !stale
        });
    }
    if let Some(t) = gave_out {
        let mut last = LAST_END.lock().unwrap_or_else(|e| e.into_inner());
        *last = Some(last.map_or(t, |l| l.max(t)));
    }
    // Dropped outside the locks: closing wakes held work.
    drop(closed);
}

/// What the idle lock may count (#1430): a person who asked and waits is idle, not away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// A turn is open and working, and inside [`LOCK_HOLD`]: the idle lock does not fire.
    Open,
    /// No turn holds it; the idle count starts again at this instant (`None`: no turn since start).
    Since(Option<Instant>),
}

/// Whether an open turn holds off the idle lock at `now`, else where its count restarts.
pub fn hold_at(now: Instant) -> Hold {
    let mut since_end = *LAST_END.lock().unwrap_or_else(|e| e.into_inner());
    let open: Vec<(bool, Instant)> = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.values().map(|o| (o.holds_lock(now), o.lock_freed_at())).collect()).unwrap_or_default();
    let persons: Vec<(bool, Instant)> = PERSONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|m| m.values().map(|b| (now.saturating_duration_since(*b) < MAX_OPEN && lock_holds(*b, now), (*b + MAX_OPEN).min(*b + LOCK_HOLD))).collect())
        .unwrap_or_default();
    for (holds, freed_at) in open.into_iter().chain(persons) {
        if holds {
            return Hold::Open;
        }
        // Never held past its limit: the count restarts where the hold gave out.
        since_end = Some(since_end.map_or(freed_at, |t| t.max(freed_at)));
    }
    Hold::Since(since_end)
}

/// [`counted_idle`] at this moment.
pub fn idle_for_lock(idle_secs: u64) -> Option<u64> {
    let now = Instant::now();
    counted_idle(idle_secs, hold_at(now), now)
}

/// The idle seconds the auto-lock may count: `None` while a turn holds it, else the compositor's
/// `idle_secs` bounded by the time since the turn's end. A manual lock does not ask this.
pub fn counted_idle(idle_secs: u64, hold: Hold, now: Instant) -> Option<u64> {
    match hold {
        Hold::Open => None,
        Hold::Since(None) => Some(idle_secs),
        Hold::Since(Some(t)) => Some(idle_secs.min(now.saturating_duration_since(t).as_secs())),
    }
}

/// The names of the work held for an open turn (names only), sorted and without repeats.
pub fn paused_names() -> Vec<String> {
    let mut held = yantrik_ml::asked::paused();
    held.sort();
    held.dedup();
    held
}

/// What Mind View says of work held for an open turn: `None` when nothing is held.
pub fn paused_words() -> Option<String> {
    words_of(&paused_names())
}

/// The one line for `names`, `None` for none. The desk draws the same words.
pub fn words_of(names: &[String]) -> Option<String> {
    (!names.is_empty()).then(|| format!("Paused while you're being answered: {}", names.join(", ")))
}

/// `describe shell`'s `now`: the harnesses with a turn open and the work paused, counts and names
/// only, never content.
pub fn for_describe() -> serde_json::Value {
    let open: Vec<serde_json::Value> = shared().turns().iter().map(|(h, n)| serde_json::json!({ "harness": h, "turns": n })).collect();
    serde_json::json!({ "open_turns": open, "paused": paused_names() })
}

/// One lock for every test, in any module, that opens, ends or reads the process-global turn state
/// (`OPEN`, `LAST_END`, `PERSONS`): cargo runs tests on parallel threads and `hold_at` sees all of it (#1453).
#[cfg(test)]
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(persons_turn_open_for_at("turn-now-l:1", hour), "and the mind may still act for the person");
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
        assert!(!persons_turn_open_for_at("turn-now-q:1", quiet));
        let h = hold_at(quiet);
        assert_eq!(h, Hold::Since(Some(t0 + LOCK_HOLD)), "the lock was let go at its own limit");
        // The command ends at minute 31 and says so.
        let spoke = t0 + min(31);
        expire_stale_at(spoke, &here(&["turn-now-hq"]), &event("turn-now-q:1", spoke));
        assert!(shared().is_open_for("turn-now-hq"), "the event opens the turn again");
        assert!(persons_turn_open_for_at("turn-now-q:1", spoke));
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
        assert!(!persons_turn_open_for_at("turn-now-k:1", gone));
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
}
