//! The person's open turns, told to the gateway's "now" (#1407 step 2).
//!
//! The shell opens a turn for a harness when the person sends to it, and closes it where
//! `answered_turns` already learns the turn's end (`Agents::close_turn`). The gateway reads class 0
//! only from an open turn; the companion holds its own work while one is open
//! (`yantrik_ml::asked`), and Mind View says so ([`paused_words`]).
//!
//! A turn that never reports its end is not held for ever. The companion runs in this process and has
//! no connection to watch, so its turn is closed after [`MAX_OPEN`]. A harness over the protocol is
//! watched through the host's own record of it (`Host::list`: any session call, and the heartbeat a
//! working harness sends every 20 s, keeps it listed; 90 s without one, or its process gone, drops it):
//! its turn stays open as long as it is listed and is closed at the next tick once it is not, or at
//! [`MAX_CONNECTED`] for one that stays listed and never ends the turn.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use yantrik_gateway::now::{shared, Turn};

/// The longest a turn of the companion (no connection to watch) is held open without its end being reported.
pub const MAX_OPEN: Duration = Duration::from_secs(15 * 60);

/// The longest a turn of a connected harness is held, however alive it looks: a backstop for one that
/// keeps polling and beating while its work is long over. A turn of 500 steps is far inside it.
pub const MAX_CONNECTED: Duration = Duration::from_secs(8 * 60 * 60);

/// How long `harness`'s turn may be held at the most.
fn limit(harness: &str) -> Duration {
    if harness == crate::wire::harness::BUILTIN_ID {
        MAX_OPEN
    } else {
        MAX_CONNECTED
    }
}

/// An open turn of an agent: the gateway's handle, when the person sent, and the harness that owes the answer.
struct Open {
    turn: Turn,
    since: Instant,
    harness: String,
}

impl Open {
    /// Past its limit, or its harness (other than the companion) is not among the `connected` ones.
    fn over(&self, now: Instant, connected: &[String]) -> bool {
        now.saturating_duration_since(self.since) >= limit(&self.harness)
            || (self.harness != crate::wire::harness::BUILTIN_ID && !connected.contains(&self.harness))
    }

    /// When this turn stopped holding, if it has by `now`: its limit, or `now` when the connection was lost.
    fn gave_out(&self, now: Instant, connected: &[String]) -> Option<Instant> {
        let limit_at = self.since + limit(&self.harness);
        self.over(now, connected).then(|| limit_at.min(now))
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
        // Only the limits here: whether a harness is still connected is the tick's to ask ([`expire_stale`]).
        let stale: Vec<String> = map.iter().filter(|(_, o)| at.saturating_duration_since(o.since) >= limit(&o.harness)).map(|(k, _)| k.clone()).collect();
        let mut gone: Vec<Turn> = stale.iter().filter_map(|k| map.remove(k).map(|o| o.turn)).collect();
        // A second send before the first ended replaces it: still one turn open for the agent.
        let open = Open { turn: shared().open_turn(harness), since: at, harness: harness.to_string() };
        gone.extend(map.insert(agent.to_string(), open).map(|o| o.turn));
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

/// Whether `agent` has, right now, a turn open that the person started: begun, not ended, not past
/// its limit. Another agent's, an earlier turn's (ended), or a program's `send_message` is not.
pub fn persons_turn_open_for(agent: &str) -> bool {
    persons_turn_open_for_at(agent, Instant::now())
}

fn persons_turn_open_for_at(agent: &str, now: Instant) -> bool {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(agent)).is_some_and(|o| now.saturating_duration_since(o.since) < limit(&o.harness));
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
/// (the host's list, which holds no one past `PRESENCE_TIMEOUT_SECS` without a sign) or at its limit;
/// a person's turn of the companion is only forgotten at [`MAX_OPEN`] (its worker owns the gateway's handle).
pub fn expire_stale() {
    let connected: Vec<String> = crate::wire::harness::host().map(|h| h.list().into_iter().filter(|e| !e.builtin).map(|e| e.id).collect()).unwrap_or_default();
    expire_stale_at(Instant::now(), &connected);
}

fn expire_stale_at(now: Instant, connected: &[String]) {
    let mut gave_out: Option<Instant> = None;
    let mut note = |at: Instant| gave_out = Some(gave_out.map_or(at, |t| t.max(at)));
    let mut closed: Vec<Turn> = Vec::new();
    if let Some(map) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let stale: Vec<String> = map.iter().filter(|(_, o)| o.over(now, connected)).map(|(k, _)| k.clone()).collect();
        for k in stale {
            if let Some(o) = map.remove(&k) {
                note(o.gave_out(now, connected).unwrap_or(now));
                closed.push(o.turn);
            }
        }
    }
    if let Some(map) = PERSONS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.retain(|_, b| {
            let stale = now.saturating_duration_since(*b) >= MAX_OPEN;
            if stale {
                note(*b + MAX_OPEN);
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
    /// A turn is open (and younger than its limit): the idle lock does not fire.
    Open,
    /// No turn holds it; the idle count starts again at this instant (`None`: no turn since start).
    Since(Option<Instant>),
}

/// Whether an open turn holds off the idle lock at `now`, else where its count restarts.
pub fn hold_at(now: Instant) -> Hold {
    let mut since_end = *LAST_END.lock().unwrap_or_else(|e| e.into_inner());
    let open: Vec<(Instant, Duration)> = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.values().map(|o| (o.since, limit(&o.harness))).collect()).unwrap_or_default();
    let persons: Vec<(Instant, Duration)> = PERSONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.values().map(|b| (*b, MAX_OPEN)).collect()).unwrap_or_default();
    for (began, held_for) in open.into_iter().chain(persons) {
        if now.saturating_duration_since(began) < held_for {
            return Hold::Open;
        }
        // Never held past its limit: the count restarts where the hold gave out.
        let gave_out = began + held_for;
        since_end = Some(since_end.map_or(gave_out, |t| t.max(gave_out)));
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

    #[test]
    fn a_turn_that_never_ends_is_closed_by_the_next_begin_after_the_limit() {
        let _serial = serial();
        let t0 = Instant::now();
        begin_at("turn-now-a:1", "turn-now-h1", t0);
        assert!(shared().is_open_for("turn-now-h1"));
        begin_at("turn-now-b:1", "turn-now-h2", t0 + MAX_CONNECTED);
        assert!(!shared().is_open_for("turn-now-h1"), "the stale turn was closed");
        assert!(shared().is_open_for("turn-now-h2"));
        end("turn-now-b:1");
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
    fn a_turn_of_an_hour_whose_harness_stays_connected_is_still_open() {
        let _serial = serial();
        let t0 = Instant::now();
        begin_at("turn-now-l:1", "turn-now-hl", t0);
        mark_person_started("turn-now-l:1");
        // The tick every few seconds, the harness listed each time (it polls and beats): an hour on.
        for minute in (1..=60).step_by(7).chain([60]) {
            expire_stale_at(t0 + Duration::from_secs(minute * 60), &here(&["turn-now-hl"]));
        }
        let hour = t0 + Duration::from_secs(3600);
        assert!(shared().is_open_for("turn-now-hl"), "past MAX_OPEN, the harness still answers");
        assert_eq!(hold_at(hour), Hold::Open, "so the screen does not lock");
        assert!(persons_turn_open_for_at("turn-now-l:1", hour), "and the mind may still act for the person");
        end("turn-now-l:1");
        assert!(!shared().is_open_for("turn-now-hl"));
    }

    #[test]
    fn a_harness_that_dies_in_the_middle_leaves_nothing_held() {
        let _serial = serial();
        let t0 = Instant::now();
        begin_at("turn-now-k:1", "turn-now-hk", t0);
        mark_person_started("turn-now-k:1");
        expire_stale_at(t0 + Duration::from_secs(600), &here(&["turn-now-hk"]));
        assert_eq!(hold_at(t0 + Duration::from_secs(600)), Hold::Open);
        // Killed: the host drops it from its list after its presence ran out; the next tick sees that.
        let gone = t0 + Duration::from_secs(1200);
        expire_stale_at(gone, &here(&[]));
        assert!(!shared().is_open_for("turn-now-hk"), "the turn is closed, and the held work woken");
        assert!(!persons_turn_open_for_at("turn-now-k:1", gone));
        let h = hold_at(gone);
        assert!(matches!(h, Hold::Since(Some(_))), "{h:?}");
        assert!(counted_idle(10_000, h, gone + Duration::from_secs(5)).unwrap() <= 5, "the idle count starts where it was noticed");
        end("turn-now-k:1");
    }

    #[test]
    fn a_harness_gone_silent_is_dropped_by_its_presence_and_the_turn_with_it() {
        let _serial = serial();
        let t0 = Instant::now();
        begin_at("turn-now-s:1", "turn-now-hs", t0);
        // Still listed (its last sign inside the 90 s of `PRESENCE_TIMEOUT_SECS`): held.
        expire_stale_at(t0 + Duration::from_secs(89), &here(&["turn-now-hs"]));
        assert!(shared().is_open_for("turn-now-hs"));
        // Silent past it, the host no longer lists it: the next tick closes the turn.
        expire_stale_at(t0 + Duration::from_secs(95), &here(&["turn-now-other"]));
        assert!(!shared().is_open_for("turn-now-hs"));
    }

    #[test]
    fn a_connected_harness_is_held_no_longer_than_the_backstop() {
        let _serial = serial();
        let t0 = Instant::now();
        begin_at("turn-now-m:1", "turn-now-hm", t0);
        let before = t0 + MAX_CONNECTED - Duration::from_secs(1);
        expire_stale_at(before, &here(&["turn-now-hm"]));
        assert_eq!(hold_at(before), Hold::Open);
        let late = t0 + MAX_CONNECTED + Duration::from_secs(10);
        let h = hold_at(late);
        assert!(matches!(h, Hold::Since(Some(_))), "{h:?}");
        assert!(counted_idle(100_000, h, late).unwrap() <= 10, "counts from where the hold gave out");
        expire_stale_at(late, &here(&["turn-now-hm"]));
        assert!(!shared().is_open_for("turn-now-hm"), "even a harness that is still listed");
    }

    #[test]
    fn the_companion_has_no_connection_to_watch_and_keeps_the_short_limit() {
        assert_eq!(limit(crate::wire::harness::BUILTIN_ID), MAX_OPEN);
        assert_eq!(limit("pi"), MAX_CONNECTED);
        assert!(MAX_OPEN < MAX_CONNECTED);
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
        expire_stale_at(late, &here(&["turn-now-hx"]));
        assert!(shared().is_open_for("turn-now-hx"), "the connected agent's turn is not the companion's");
        assert!(PERSONS.lock().unwrap().as_ref().is_none_or(|m| !m.contains_key(&id)), "the companion's is forgotten");
        let h = hold_at(late);
        assert_eq!(h, Hold::Open, "the agent's turn still holds");
        expire_stale_at(late, &here(&[]));
        assert!(!shared().is_open_for("turn-now-hx"), "closed once its harness is gone");
        let h = hold_at(late);
        assert!(matches!(h, Hold::Since(Some(_))), "{h:?}");
        assert!(counted_idle(10_000, h, late).unwrap() <= 5);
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
