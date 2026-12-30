//! Hold Y: every window of ours dims except what Y wrote, changed or prepared today
//! (design/living/plan.md, S7). The shell's side: who is open, what is Y's in each, and the call.
//!
//! **A lease, not a switch.** Holding the dock's Y starts a worker that sends every open app of
//! ours an `app.reveal` order and sends it again every [`RENEW`] while Y is held. Each order
//! carries `seq` (stamped here, always rising, so an order that arrives late is dropped by the app)
//! and `lasts_ms` ([`LEASE`]): an `on` ends by itself in the app when it is not renewed, so a
//! release that never arrives, or a shell that dies while Y is held, leaves a window dimmed for
//! about three seconds, not for ever. An `off` has no deadline and is safe to repeat; it is retried
//! once for an app that did not answer. At start the shell sends `off` to every app of ours.
//! An app whose window appears during a hold is told on the next renewal (the window list is read
//! again each time); one that was already open gets its window dimmed by the app itself.
//!
//! What a call can and cannot promise: each call has a [`LIMIT`] of 200 ms here, and the app may
//! still draw an order the shell gave up on (it answers on its own UI thread). The log says which
//! apps did not answer in time, never that they were "left as they were".
//!
//! The windows stay in view: a press on the dock raises the shell over every app, so when a press turns
//! into a hold the shell activates the windows that were up before it ([`bring_back`]); a click is left
//! alone.
//!
//! Only the shell may call: the app refuses any caller that is not the installed shell, and any
//! call that carries a helper's token (`frameworks/yantrik-app/src/control/reveal.rs`). The shell's
//! own `reveal` action is the person's alone (`person_only`).
//!
//! Not in S7: the shell's own screens (the desk and the rest) are not dimmed here. They belong to
//! S18, which gives them something that reads the global.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use yantrik_ipc_contracts::framework_apps::{by_program, FRAMEWORK_APPS};

use crate::receipts::{self, Receipt, State};
use crate::App;

/// How long one app has to answer.
pub const LIMIT: Duration = Duration::from_millis(200);
/// How long an `on` lasts in an app without a renewal.
pub const LEASE: Duration = Duration::from_millis(3_000);
/// How often the shell renews it while Y is held.
pub const RENEW: Duration = Duration::from_millis(1_000);
/// The longest a hold is renewed. A release that never comes (the dock torn down by the lock screen
/// while Y is pressed, a test that never sends `off`) then ends the dim by itself: the shell stops
/// renewing and the apps' lease runs out.
pub const MAX_HOLD: Duration = Duration::from_secs(30);

/// The method, as the framework spells it.
const METHOD: &str = "app.reveal";

/// The shell's stamps and which order is the latest. One lock, so that an `on` cannot be stamped
/// after the `off` that ended its hold.
#[derive(Debug, Default)]
pub struct Clock {
    /// Bumped by every press and release: a worker renews only while its own generation is current.
    turn: u64,
    seq: u64,
    /// When the current turn began (ms), for [`MAX_HOLD`].
    begun_ms: u64,
}

impl Clock {
    /// A new order is starting: the generation that owns it and its stamp.
    pub fn begin(&mut self, now_ms: u64) -> (u64, u64) {
        self.turn += 1;
        self.begun_ms = now_ms;
        (self.turn, self.stamp(now_ms))
    }

    /// The next stamp for generation `turn`, or `None` when something newer began (the hold ended) or
    /// the hold has lasted [`MAX_HOLD`]: then the apps' leases end the dim by themselves, so a release
    /// that never came (the dock torn down mid-hold) cannot keep the windows dimmed.
    pub fn renew(&mut self, turn: u64, now_ms: u64) -> Option<u64> {
        let within = now_ms.saturating_sub(self.begun_ms) < MAX_HOLD.as_millis() as u64;
        (self.is_current(turn) && within).then(|| self.stamp(now_ms))
    }

    /// Whether `turn` is still the latest press or release.
    pub fn is_current(&self, turn: u64) -> bool {
        self.turn == turn
    }

    /// Rising, and never below the wall clock, so a restarted shell stamps above its last life.
    fn stamp(&mut self, now_ms: u64) -> u64 {
        self.seq = (self.seq + 1).max(now_ms);
        self.seq
    }
}

/// Random at the shell's start and sent with every order: when it changes, the apps start their stamps
/// again, so a shell restarted after the clock stepped back is not ignored.
fn life() -> u64 {
    static LIFE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LIFE.get_or_init(|| {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        nanos.rotate_left(17) ^ (u64::from(std::process::id()) << 32) ^ 0x9e37_79b9_7f4a_7c15
    })
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock { turn: 0, seq: 0, begun_ms: 0 });

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn begin() -> (u64, u64) {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner()).begin(now_ms())
}

fn renew(turn: u64) -> Option<u64> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner()).renew(turn, now_ms())
}

/// What `describe shell` says: whether the reveal is on, how many of Y's things the apps were told
/// about, and how many apps answered the last order.
#[derive(Debug, Default, Clone, PartialEq)]
struct Shown {
    on: bool,
    count: usize,
    apps_told: usize,
    /// Apps that answered an `on` in this hold: the `off` goes to them too, open window or not.
    told: BTreeSet<String>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// Write what `describe shell` says, but only for the turn that is still the latest: a round that was
/// in flight when the release came must not write `on` over the release's `off`.
fn shown_for(turn: u64, update: impl FnOnce(&mut Shown)) {
    let clock = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    write_if_current(&clock, &mut kept, turn, update);
}

/// [`shown_for`] over the state it is given, so the guard is tested without the globals.
fn write_if_current(clock: &Clock, kept: &mut Option<Shown>, turn: u64, update: impl FnOnce(&mut Shown)) -> bool {
    if !clock.is_current(turn) {
        return false;
    }
    update(kept.get_or_insert_with(Shown::default));
    true
}

/// The `reveal` entry of `describe shell`: `{on, count, apps_told}`.
pub fn describe() -> Value {
    let kept = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    json!({ "on": kept.on, "count": kept.count, "apps_told": kept.apps_told })
}

/// The object ids that are Y's today, by app: a receipt that made something and was not taken back.
/// Oldest first, each id once. Pure, so it is tested without a machine.
pub fn ids_by_app(today: &[Receipt]) -> BTreeMap<String, Vec<String>> {
    collect(today.iter().map(|r| (r.app.as_str(), r.state, r.object.as_ref().map(|o| o.id.as_str()))))
}

/// [`ids_by_app`] over (app, state, object id) rows.
fn collect<'a>(rows: impl Iterator<Item = (&'a str, State, Option<&'a str>)>) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (app, state, object) in rows {
        let Some(id) = object.filter(|_| matches!(state, State::Done | State::Sent)) else { continue };
        let ids = out.entry(app.to_string()).or_default();
        if !ids.iter().any(|have| have == id) {
            ids.push(id.to_string());
        }
    }
    out
}

/// The apps of ours that have a window open: ids as they publish, once each, in the order the
/// compositor announced them.
pub fn open_apps(windows: &[crate::toplevel_watch::TopWindow]) -> Vec<&'static str> {
    let mut apps: Vec<&'static str> = Vec::new();
    for w in windows {
        if let Some(app) = by_program(&w.app_id) {
            if !apps.contains(&app.id) {
                apps.push(app.id);
            }
        }
    }
    apps
}

/// The params of one `app.reveal` call. An `off` carries no lease: it has no deadline.
pub fn order(on: bool, since: u64, ids: &[String], seq: u64) -> Value {
    let mut params = json!({ "on": on, "since": since, "ids": ids, "seq": seq, "life": life() });
    if on {
        params["lasts_ms"] = json!(LEASE.as_millis() as u64);
    }
    params
}

/// One app's answer: how many of its windows it reached, or why it was not reached.
#[derive(Debug, Clone, PartialEq)]
pub struct Reached {
    pub app: String,
    pub windows: Result<u64, String>,
}

/// The call to one app, on this thread: its socket found, `app.reveal` sent, `limit` over all of it.
fn call_one(app: &str, params: Value, limit: Duration) -> Result<u64, String> {
    let by = Instant::now() + limit;
    let dir = yantrik_ipc_transport::server::socket_dir();
    let address = crate::control_approvals::surface_address_by(&dir, app, by).ok_or("it did not answer")?;
    let left = by.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    let reply = yantrik_ipc_transport::SyncRpcClient::new(&address).with_timeout(left).call(METHOD, params).map_err(|e| e.message)?;
    reached_windows(&reply)
}

/// What an app's answer says: how many windows it drew, or that it did not draw (an order it judged old).
pub fn reached_windows(reply: &Value) -> Result<u64, String> {
    if reply["dropped"].as_bool() == Some(true) {
        return Err("dropped: the app had a newer order".into());
    }
    Ok(reply["windows"].as_u64().unwrap_or(0))
}

/// Every app in `apps` called at once, each on its own thread, and the answers gathered until
/// `limit` is over: an app that did not answer in time is `Err("too slow")` and does not hold the
/// rest. `ids` is each app's own list; `since`, `on` and `seq` are the same for all.
pub fn call_all(apps: &[&str], on: bool, since: u64, seq: u64, ids: &BTreeMap<String, Vec<String>>, limit: Duration) -> Vec<Reached> {
    let ids = ids.clone();
    call_all_with(apps, limit, move |app| call_one(app, order(on, since, ids.get(app).map_or(&[][..], |v| v.as_slice()), seq), limit))
}

/// [`call_all`] with the call itself given, so the threads and the limit are tested without sockets.
pub fn call_all_with(apps: &[&str], limit: Duration, call: impl Fn(&str) -> Result<u64, String> + Send + Sync + Clone + 'static) -> Vec<Reached> {
    let (tx, rx) = mpsc::channel::<Reached>();
    for app in apps {
        let (tx, call, app) = (tx.clone(), call.clone(), app.to_string());
        std::thread::spawn(move || {
            let windows = call(&app);
            let _ = tx.send(Reached { app, windows });
        });
    }
    drop(tx);
    let by = Instant::now() + limit + Duration::from_millis(20);
    let mut got: Vec<Reached> = Vec::new();
    while got.len() < apps.len() {
        match rx.recv_timeout(by.saturating_duration_since(Instant::now())) {
            Ok(r) => got.push(r),
            Err(_) => break,
        }
    }
    let missing: Vec<Reached> = apps.iter().filter(|a| !got.iter().any(|r| r.app == **a)).map(|app| Reached { app: app.to_string(), windows: Err("too slow".into()) }).collect();
    got.extend(missing);
    got
}

/// The apps of ours open now: read in the worker, never on the UI thread.
fn open_now() -> Vec<&'static str> {
    open_apps(&crate::toplevel_watch::windows().unwrap_or_default())
}

/// Today's receipts from local midnight, and the apps open now: read in the worker, never on the UI thread.
fn today() -> (u64, BTreeMap<String, Vec<String>>, Vec<&'static str>) {
    let since = crate::control_receipts::day_start();
    (since, ids_by_app(&receipts::since(since)), open_now())
}

/// One round of an `on`: every open app told, what the shell says about it updated, and the log.
fn round_on(turn: u64, seq: u64, started: Instant, first: bool) {
    let (since, ids, apps) = today();
    let reached = call_all(&apps, true, since, seq, &ids, LIMIT);
    let answered: Vec<&Reached> = reached.iter().filter(|r| r.windows.is_ok()).collect();
    let count: usize = answered.iter().map(|r| ids.get(&r.app).map_or(0, Vec::len)).sum();
    shown_for(turn, |s| {
        s.on = true;
        s.count = count;
        s.apps_told = answered.len();
        s.told.extend(answered.iter().map(|r| r.app.clone()));
    });
    if first {
        tracing::info!(apps = apps.len(), answered = answered.len(), took_ms = started.elapsed().as_millis() as u64, "reveal: the last window told");
    }
    for r in reached.iter().filter(|r| r.windows.is_err()) {
        tracing::warn!(app = %r.app, kind = yantrik_ipc_transport::service_kind(&format!("{:?}", r.windows)), "reveal: an app did not answer in time; its window follows the next renewal or its lease");
    }
}

/// The hold: told now, and again every [`RENEW`] until the hold's generation is no longer current.
fn hold(turn: u64, mut seq: u64) {
    let started = Instant::now();
    let mut first = true;
    loop {
        round_on(turn, seq, started, first);
        first = false;
        std::thread::sleep(RENEW);
        match renew(turn) {
            Some(next) => seq = next,
            None => break,
        }
    }
    // Ended by a release, `release` writes the state; ended by [`MAX_HOLD`], nothing else will, and the
    // apps' leases are about to run out: say so.
    shown_for(turn, |s| *s = Shown::default());
}

/// Calls again, once, the apps that did not answer `first`: what `release` does for an `off`.
pub fn retry_failed(first: Vec<Reached>, again: impl FnOnce(&[&str]) -> Vec<Reached>) -> Vec<Reached> {
    let failed: Vec<String> = first.iter().filter(|r| r.windows.is_err()).map(|r| r.app.clone()).collect();
    if failed.is_empty() {
        return first;
    }
    let names: Vec<&str> = failed.iter().map(String::as_str).collect();
    let second = again(&names);
    let mut out: Vec<Reached> = first.into_iter().filter(|r| !failed.contains(&r.app)).collect();
    out.extend(second);
    out
}

/// The release: `off` to every app told in this hold and every app open now, once more for any that did
/// not answer. It has no deadline in the app, so a repeat is harmless.
fn release(turn: u64, seq: u64, started: Instant) {
    let since = crate::control_receipts::day_start();
    let open = open_now();
    let told: Vec<String> = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.told.iter().cloned().collect()).unwrap_or_default();
    let mut apps: Vec<&str> = open.clone();
    apps.extend(told.iter().map(String::as_str).filter(|t| !open.iter().any(|o| o == t)));
    let none = BTreeMap::new();
    let first = call_all(&apps, false, since, seq, &none, LIMIT);
    let reached = retry_failed(first, |again| call_all(again, false, since, seq, &none, LIMIT));
    let answered = reached.iter().filter(|r| r.windows.is_ok()).count();
    shown_for(turn, |s| *s = Shown { on: false, count: 0, apps_told: answered, told: BTreeSet::new() });
    for r in reached.iter().filter(|r| r.windows.is_err()) {
        tracing::warn!(app = %r.app, kind = yantrik_ipc_transport::service_kind(&format!("{:?}", r.windows)), "reveal: an app did not take the off; its lease ends the dim");
    }
    tracing::info!(apps = apps.len(), answered_count = answered, took_ms = started.elapsed().as_millis() as u64, "reveal: off");
}

/// Turn the reveal on (Y held) or off (let go). Returns at once: the calls go out on worker threads,
/// and `describe shell` says how many apps answered.
pub fn act(on: bool) -> Value {
    let started = Instant::now();
    let (turn, seq) = begin();
    if on {
        std::thread::spawn(move || hold(turn, seq));
    } else {
        std::thread::spawn(move || release(turn, seq, started));
    }
    json!({ "on": on, "seq": seq })
}

/// Every app of ours, open or not: who `start_clean` tells.
pub fn every_app() -> Vec<&'static str> {
    FRAMEWORK_APPS.iter().map(|a| a.id).collect()
}

/// At start: every app of ours is told `off`, so a reveal left by an earlier shell does not outlive it.
fn start_clean() {
    let (_, seq) = begin();
    let reached = call_all(&every_app(), false, 0, seq, &BTreeMap::new(), LIMIT);
    tracing::info!(answered = reached.iter().filter(|r| r.windows.is_ok()).count(), "reveal: every open app of ours told off at start");
}

/// How a press on the dock's Y ended up: a click opens Changes in front of the apps; a hold dims the windows, which must stay where the person can see them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Click,
    Hold,
}

/// The windows to activate, in order, so a hold keeps the app windows in view. A press on the dock
/// makes the compositor raise the shell's own toplevel over every app, and dimming windows nobody can
/// see defeats the gesture. When a press turns into a hold and the shell is in front, the windows that
/// were up before it are activated again, oldest first, so the one that was in front is on top and
/// active, as before the press (`toplevel_stack`, the same record a card's hand-back uses). A click
/// brings nothing back: the shell in front is what it is for. Nothing when no app window was open, or
/// when the shell is not in front (nothing was raised over them).
pub fn bring_back(press: Press, shell_in_front: bool, stack: &[u64]) -> Vec<u64> {
    match press {
        Press::Hold if shell_in_front => stack.to_vec(),
        _ => Vec::new(),
    }
}

/// A press on the Y became a hold: put the app windows back in front of the shell. Off the UI thread.
fn keep_windows_visible() {
    let shell_in_front = crate::toplevel_watch::front().is_some_and(|(_, title)| title == crate::windows::SHELL_WINDOW_TITLE);
    for id in bring_back(Press::Hold, shell_in_front, &crate::toplevel_watch::restack_ids()) {
        crate::toplevel_watch::activate(id);
    }
}

/// The dock's Y held (`true`) and let go (`false`).
pub fn wire(ui: &App) {
    ui.on_y_held(|on| {
        if on {
            std::thread::spawn(keep_windows_visible);
        }
        act(on);
    });
    std::thread::spawn(start_clean);
}

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod tests;
