//! Hold Y: every window of ours dims except what Y wrote, changed or prepared today
//! (design/living/plan.md, S7). The shell's side: who is open, what is Y's in each, and the call.
//!
//! For each open window of ours (`toplevel_watch`, `FRAMEWORK_APPS`) it calls `app.reveal` on that
//! app's socket, each on its own thread with a [`LIMIT`] of 200 ms, and passes that app's object
//! ids from today's receipts. An app that does not answer in time is left as it was and named in
//! the log; the others are not held up. The shell's own screens set the same `Reveal` global
//! in-process, in the same press.
//!
//! Only this process may call it: the app refuses any caller that is not the installed shell, and
//! any call that carries a helper's token (`frameworks/yantrik-app/src/control/reveal.rs`).
//! The trigger is a hold of the dock's Y for `InkTokens.hold` (holding shows, release restores) and
//! the `reveal` action of the shell's surface, for tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use slint::ComponentHandle;
use yantrik_ipc_contracts::framework_apps::by_program;

use crate::receipts::{self, Receipt, State};
use crate::App;

/// How long one app has to answer.
pub const LIMIT: Duration = Duration::from_millis(200);

/// The method, as the framework spells it.
const METHOD: &str = "app.reveal";

/// What the shell's own screens are called in the receipts.
const SHELL: &str = "shell";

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

/// One app's answer: how many of its windows it reached, or why it was not reached.
#[derive(Debug, Clone, PartialEq)]
pub struct Reached {
    pub app: String,
    pub windows: Result<u64, String>,
}

/// The call to one app, on this thread: its socket found, `app.reveal` sent, `limit` over all of it.
fn call_one(app: &str, on: bool, since: u64, ids: &[String], limit: Duration) -> Result<u64, String> {
    let by = Instant::now() + limit;
    let dir = yantrik_ipc_transport::server::socket_dir();
    let address = crate::control_approvals::surface_address_by(&dir, app, by).ok_or("it did not answer")?;
    let left = by.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    let reply = yantrik_ipc_transport::SyncRpcClient::new(&address)
        .with_timeout(left)
        .call(METHOD, json!({ "on": on, "since": since, "ids": ids }))
        .map_err(|e| e.message)?;
    Ok(reply["windows"].as_u64().unwrap_or(0))
}

/// Every app in `apps` called at once, each on its own thread, and the answers gathered until
/// `limit` is over: a slow app is `Err("too slow")` and does not hold the rest.
pub fn call_all(apps: &[&str], on: bool, since: u64, ids: &BTreeMap<String, Vec<String>>, limit: Duration) -> Vec<Reached> {
    let ids = ids.clone();
    call_all_with(apps, limit, move |app| call_one(app, on, since, ids.get(app).map_or(&[][..], |v| v.as_slice()), limit))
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
    let slow: Vec<String> = apps.iter().filter(|a| !got.iter().any(|r| r.app == **a)).map(|a| a.to_string()).collect();
    got.extend(slow.into_iter().map(|app| Reached { app, windows: Err("too slow".into()) }));
    got
}

/// What the person's day holds, read once for one press: the receipts from local midnight.
fn today_ids() -> (u64, BTreeMap<String, Vec<String>>) {
    let since = crate::control_receipts::day_start();
    (since, ids_by_app(&receipts::since(since)))
}

thread_local! {
    /// The shell's own window, for the in-process global. UI thread only.
    static UI: RefCell<Option<slint::Weak<App>>> = const { RefCell::new(None) };
}

/// Set the shell's own `Reveal` global, here, now.
fn in_process(on: bool, ids: &[String]) {
    UI.with(|cell| {
        let Some(ui) = cell.borrow().as_ref().and_then(|w| w.upgrade()) else { return };
        let reveal = ui.global::<crate::Reveal>();
        reveal.set_on(on);
        reveal.set_count(ids.len() as i32);
        let ids: Vec<slint::SharedString> = ids.iter().map(|id| id.as_str().into()).collect();
        reveal.set_ids(slint::ModelRc::new(slint::VecModel::from(ids)));
    });
}

/// Turn the reveal on or off: the shell's screens now (on the UI thread), then every open app
/// window of ours on threads. Returns the work for the apps, to run off the UI thread, so a slow
/// app never holds the UI. The log line carries the time the last window was told, for the VM check.
pub fn set(on: bool) -> impl FnOnce() -> Value + Send + 'static {
    let started = Instant::now();
    let (since, ids) = if on { today_ids() } else { (0, BTreeMap::new()) };
    in_process(on, ids.get(SHELL).map_or(&[][..], |v| v.as_slice()));
    let apps = open_apps(&crate::toplevel_watch::windows().unwrap_or_default());
    move || {
        let reached = call_all(&apps, on, since, &ids, LIMIT);
        let windows: u64 = reached.iter().filter_map(|r| r.windows.as_ref().ok()).sum();
        let took_ms = started.elapsed().as_millis() as u64;
        tracing::info!(on, apps = apps.len(), windows, took_ms, "reveal: the last window told");
        for r in reached.iter().filter(|r| r.windows.is_err()) {
            tracing::warn!(app = %r.app, why = ?r.windows, "reveal: an app was left as it was");
        }
        json!({
            "on": on,
            "took_ms": took_ms,
            "apps": reached.iter().map(|r| match &r.windows {
                Ok(n) => json!({ "app": r.app, "windows": n, "count": ids.get(&r.app).map_or(0, Vec::len) }),
                Err(why) => json!({ "app": r.app, "left_as_it_was": why }),
            }).collect::<Vec<_>>(),
        })
    }
}

/// The dock's Y held (`true`) and let go (`false`): the press, with the apps called off the UI thread.
pub fn wire(ui: &App) {
    UI.with(|cell| *cell.borrow_mut() = Some(ui.as_weak()));
    ui.on_y_held(move |on| {
        let work = set(on);
        std::thread::spawn(move || {
            let _ = work();
        });
    });
}

/// The shell's `reveal {on}` action, for tests: only the person's own, never a helper's.
pub fn act(on: bool, agent_calling: bool) -> Result<Value, String> {
    if agent_calling {
        return Err("Only the person can dim their windows. Nothing was changed.".into());
    }
    let work = set(on);
    yantrik_app_runtime::control::answer_later(move || Ok(work())).map(|()| json!({ "answering": "off the UI thread" })).or_else(|work| work())
}

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod tests;
