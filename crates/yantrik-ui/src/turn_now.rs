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
//! each of which the agent store stamps in `Agent::heard`, and only where it came from the mind (not
//! `touched`, which the shell's own changes to the row move too, and which is a wall clock). A heartbeat says a program is there, not that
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
    /// Which turn of the shell this is: a number that is new for every [`begin`], so that what is kept for one turn is not
    /// read in the next (`web_turn`).
    number: u64,
    origin: yantrik_talk::Origin,
    turn: Option<Turn>,
    since: Instant,
    last_event: Instant,
    harness: String,
}

impl Open {
    fn new(harness: &str, at: Instant) -> Open {
        Open { origin: crate::turn_source::request_origin(), number: NEXT_TURN.fetch_add(1, std::sync::atomic::Ordering::SeqCst), turn: Some(shared().open_turn(harness)), since: at, last_event: at, harness: harness.to_string() }
    }

    /// When the turn stops counting as working if nothing more comes from it.
    fn quiet_at(&self) -> Instant {
        self.last_event.max(self.since) + MAX_OPEN
    }

    /// Something came from the turn within [`MAX_OPEN`].
    fn working(&self, now: Instant) -> bool {
        now < self.quiet_at()
    }

    /// [`Open::working`], with the agent's own newer stamp (the tick has not carried it here yet).
    fn working_by(&self, now: Instant, heard: Option<Instant>) -> bool {
        now < self.last_event.max(self.since).max(heard.map_or(self.since, |h| h.min(now))) + MAX_OPEN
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
static NEXT_TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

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

/// The harness that owes the answer of `agent`'s open turn, while one is open: what the gateway
/// knows its calls by.
pub fn harness_of(agent: &str) -> Option<String> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(agent).map(|o| o.harness.clone())
}

/// Whether `agent` has, right now, a turn open that the person started: begun, not ended, working. Another agent's, an earlier turn's (ended), or a program's `send_message` is not.
pub fn persons_turn_open_for(agent: &str) -> bool {
    // Read from the store itself, not from the tick: a mind that spoke a moment ago and was quiet before it
    // is not refused for the seconds until the tick carries its word here. No lock of ours is held.
    let heard = crate::agents::store().read(|s| s.agent(&crate::agents::AgentId(agent.to_string())).and_then(|a| a.heard));
    persons_turn_open_for_at(agent, Instant::now(), heard)
}

fn persons_turn_open_for_at(agent: &str, now: Instant, heard: Option<Instant>) -> bool {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(agent)).is_some_and(|o| o.working_by(now, heard));
    open && PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(agent))
}

/// The number of the turn [`persons_turn_open_for`] says is open, or `None` when none is: what the shell keeps of a turn's web
/// searches is kept under it, and a later turn has another number.
pub fn persons_turn_number_for(agent: &str) -> Option<u64> {
    if !persons_turn_open_for(agent) {
        return None;
    }
    turn_snapshot(agent).map(|(number, _)| number)
}

/// The open turn and its start, also used as a boundary for the Lens transcript.
/// This alone does not check that the person started the turn or that it is still active.
pub(crate) fn turn_snapshot(agent: &str) -> Option<(u64, Instant)> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(agent)).map(|o| (o.number, o.since))
}

/// Two requests sharing a busy agent cannot be told apart at its app door.
/// Only a new, separate turn may start with fresh evidence of a press.
pub(crate) fn join_request(agent: &str) {
    let incoming = crate::turn_source::request_origin();
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(turn) = open.as_mut().and_then(|m| m.get_mut(agent)) {
        turn.origin = turn.origin.inherit(incoming);
    }
}

/// Read the mark from this request, not a preference on the Mind.
pub(crate) fn origin_for(agent: &str) -> Option<yantrik_talk::Origin> {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let turn = open.as_ref()?.get(agent)?;
    (turn.turn.is_some() && turn.working(Instant::now())).then_some(turn.origin)
}

/// The turn of `agent` ended (answered, stopped, or the agent was removed).
pub fn end(agent: &str) {
    end_at(agent, Instant::now());
}

fn end_at(agent: &str, now: Instant) {
    // What the shell kept of this turn's web searches goes with it.
    crate::control_web::forget(agent);
    if let Some(set) = PERSON_STARTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(agent);
    }
    let ended = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(agent));
    if let Some(o) = &ended {
        // Not later than the lock was let go: an end noticed after the hold gave out restarts no count.
        count_from(o.lock_freed_at().min(now));
    }
    drop(ended);
}

/// The idle count restarts no earlier than `at`.
fn count_from(at: Instant) {
    let mut last = LAST_END.lock().unwrap_or_else(|e| e.into_inner());
    *last = Some(last.map_or(at, |l| l.max(at)));
}

/// When the companion's person turn begun at `begun` stopped holding off the idle lock.
fn persons_freed_at(begun: Instant) -> Instant {
    (begun + MAX_OPEN).min(begun + LOCK_HOLD)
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
    persons_end_at(id, Instant::now());
}

fn persons_end_at(id: u64, now: Instant) {
    let ended = PERSONS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&id));
    if let Some(begun) = ended {
        count_from(persons_freed_at(begun).min(now));
    }
}

/// Turns that never reported their end stop even when no new turn begins: the system tick calls this.
/// An agent's turn is closed, which wakes the work held for it, once its harness is no longer connected
/// (the host's list, which holds no one past `PRESENCE_TIMEOUT_SECS` without a sign) and forgotten; once
/// nothing has come from it for [`MAX_OPEN`] it is closed too, and opened again by the next event (the
/// agent store's `heard`). A person's turn of the companion is only forgotten at [`MAX_OPEN`] (its
/// worker owns the gateway's handle).
pub fn expire_stale() {
    let now = Instant::now();
    let connected: Vec<String> = crate::wire::harness::host().map(|h| h.list().into_iter().filter(|e| !e.builtin).map(|e| e.id).collect()).unwrap_or_default();
    expire_stale_at(now, &connected, &last_events());
}

/// When something last came from each agent that has a turn open (`Agent::heard`).
fn last_events() -> HashMap<String, Instant> {
    let agents: Vec<String> = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    // The store is read with no lock of ours held.
    crate::agents::store().read(|store| heard_in(store, &agents))
}

fn heard_in(store: &crate::agents::Store, agents: &[String]) -> HashMap<String, Instant> {
    agents.iter().filter_map(|k| Some((k.clone(), store.agent(&crate::agents::AgentId(k.clone()))?.heard?))).collect()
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
                note(persons_freed_at(*b));
            }
            !stale
        });
    }
    if let Some(t) = gave_out {
        count_from(t);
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
        .map(|m| m.values().map(|b| (now.saturating_duration_since(*b) < MAX_OPEN && lock_holds(*b, now), persons_freed_at(*b))).collect())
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
/// It also clears `LAST_END`.
#[cfg(test)]
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Each test starts with no turn's end behind it: `LAST_END` only moves forward, and a test's clock is its own.
    *LAST_END.lock().unwrap_or_else(|e| e.into_inner()) = None;
    guard
}

#[cfg(test)]
#[path = "turn_now_tests.rs"]
mod tests;
