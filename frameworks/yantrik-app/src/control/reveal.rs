//! `app.reveal {on, since, ids}`: hold Y, and this app's windows dim except what Y wrote, changed or
//! prepared today (design/living/plan.md, S7).
//!
//! Answered by the framework for every app beside `app.describe`; `control.rs` only calls in. It is
//! the shell's own press and nobody else's, as an action declared `shell_only` is: a helper that
//! could dim a person's window could hide their work from them. So a caller that is not the shell,
//! as the kernel's peer credentials say, and any call that carries an agent token, is refused in
//! one sentence that confirms nothing about the app.
//!
//! The shell sends the ids; the app does not look anything up. `since` is the start of the day the
//! shell's receipts were read from, kept for the app's log. The window layer holds the last order,
//! so a window this app opens while Y is held comes up dimmed too.
//!
//! An `on` is a lease. Each order carries `seq`, stamped by the shell, and the app draws only an
//! order newer than the last it drew, so a slow `on` that arrives after its `off` is dropped. An
//! `on` also carries `lasts_ms` and ends by itself when it runs out; the shell renews it while Y is
//! still held. A shell that dies, or a release that never arrives, leaves a window dimmed for at
//! most that long. An `off` has no deadline and is safe to repeat.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{json, Value};
use yantrik_ipc_contracts::email::ServiceError;
use yantrik_ipc_transport::gate::AGENT_TOKEN;
use yantrik_ipc_transport::owner;
use yantrik_surface::{refusal, Caller};

/// The method's name, spelled here and in `crates/yantrik-ui/src/reveal.rs`.
pub const METHOD: &str = "app.reveal";

/// What every refusal says: the same for a helper, a copy and a probe.
pub const REFUSED: &str = "there is nothing to press: that is not something this app takes";

/// How long an `on` lasts when the order does not say, and the bounds it is held to.
pub const DEFAULT_LEASE_MS: u64 = 3_000;
pub const MIN_LEASE_MS: u64 = 500;
pub const MAX_LEASE_MS: u64 = 10_000;

/// Most ids one call may carry; a longer list is cut, never refused (the shell's day is short).
pub const MAX_IDS: usize = 512;

/// One order from the shell.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Order {
    pub on: bool,
    pub since: u64,
    pub ids: Vec<String>,
    /// The shell's stamp: only an order newer than the last one drawn is drawn.
    pub seq: u64,
    /// One per life of the shell, random at its start: when it changes, the stamps start again, so a
    /// shell restarted after the clock stepped back is not ignored for as long as the clock went back.
    pub life: u64,
    /// How long an `on` lasts without a renewal, in milliseconds.
    pub lasts_ms: u64,
}

impl Order {
    /// The lease an `on` is held to.
    pub fn lease(&self) -> std::time::Duration {
        let ms = if self.lasts_ms == 0 { DEFAULT_LEASE_MS } else { self.lasts_ms };
        std::time::Duration::from_millis(ms.clamp(MIN_LEASE_MS, MAX_LEASE_MS))
    }
}

/// Whether an order stamped `seq` is newer than the last one drawn (`last`), or the first.
pub fn is_newer(last: Option<u64>, seq: u64) -> bool {
    last.is_none_or(|last| seq > last)
}

/// The last order drawn: the shell's life it came from and its stamp.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    life: Option<u64>,
    seq: Option<u64>,
}

impl Seen {
    /// Whether this order is drawn, and if so remembered. A new `life` starts the stamps again.
    pub fn admit(&mut self, life: u64, seq: u64) -> bool {
        if self.life != Some(life) {
            *self = Seen { life: Some(life), seq: None };
        }
        let newer = is_newer(self.seq, seq);
        if newer {
            self.seq = Some(seq);
        }
        newer
    }
}

type Apply = Rc<dyn Fn(&Order) -> usize>;

thread_local! {
    /// Installed by the runner on the UI thread: draws an order on every open window and says how
    /// many it reached.
    static APPLY: RefCell<Option<Apply>> = const { RefCell::new(None) };
    /// The last order drawn.
    static SEEN: std::cell::Cell<Seen> = const { std::cell::Cell::new(Seen { life: None, seq: None }) };
    /// Counts the orders drawn: a lease that fires after another order was drawn does nothing.
    static EPOCH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// A test's stand-in for the timer: the lease and what it would do, kept to be run by hand.
    #[cfg(test)]
    static PENDING: RefCell<Option<Vec<(std::time::Duration, Box<dyn FnOnce()>)>>> = const { RefCell::new(None) };
    /// The running lease of an `on`: when it fires the windows go back.
    static LEASE: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Install how this process draws an order. Called on the UI thread.
pub(crate) fn install(apply: impl Fn(&Order) -> usize + 'static) {
    APPLY.with(|cell| *cell.borrow_mut() = Some(Rc::new(apply)));
}

/// Whether `who` is the desktop's own shell, read from the kernel now; `false` when nothing could
/// be established.
pub fn is_the_shell(who: Option<Caller>) -> bool {
    owner::is_the_installed_program(who.map(Into::into), owner::SHELL_BINARY).is_ok()
}

/// The order a call carries. `on` is required: an order that does not say on or off is not one.
pub fn parse(params: &Value) -> Result<Order, ServiceError> {
    let Some(on) = params.get("on").and_then(Value::as_bool) else {
        return Err(refusal("app.reveal needs `on`: true or false".into()));
    };
    let life = params.get("life").and_then(Value::as_u64).unwrap_or(0);
    let Some(seq) = params.get("seq").and_then(Value::as_u64) else {
        return Err(refusal("app.reveal needs `seq`: the shell's stamp".into()));
    };
    let since = params.get("since").and_then(Value::as_u64).unwrap_or(0);
    let lasts_ms = params.get("lasts_ms").and_then(Value::as_u64).unwrap_or(0);
    let ids = params
        .get("ids")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .take(MAX_IDS)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(Order { on, since, ids, seq, life, lasts_ms })
}

/// Who may call: the shell's own process, with no agent token. Judged by `judge`, so a test can
/// stand in for the kernel.
pub fn admit(who: Option<Caller>, agent_token: bool, judge: fn(Option<Caller>) -> bool) -> Result<(), ServiceError> {
    if agent_token || !judge(who) {
        return Err(refusal(REFUSED.into()));
    }
    Ok(())
}

/// The whole arm: who may call, the order parsed, then `run` (on the UI thread) with the app's id.
pub(super) fn answer(
    who: Option<Caller>,
    params: &Value,
    app: &str,
    run: impl FnOnce(String, Order) -> Result<Value, ServiceError>,
) -> Result<Value, ServiceError> {
    admit(who, params.get(AGENT_TOKEN).is_some(), is_the_shell)?;
    run(app.to_string(), parse(params)?)
}

/// Draw the order on this process's windows, on the UI thread. `windows` is how many it reached;
/// none when the process has no window (a service), which is an answer, not a failure. An order
/// that is not newer than the last one drawn is not drawn (`dropped`). An `on` starts its lease,
/// and any order ends the one before it.
pub(super) fn draw(app: &str, order: &Order) -> Value {
    let mut seen = SEEN.with(|s| s.get());
    let newer = seen.admit(order.life, order.seq);
    SEEN.with(|s| s.set(seen));
    if !newer {
        tracing::info!(app, seq_id = order.seq, state = order.on, "app.reveal: an older order, not drawn");
        return json!({ "app": app, "on": order.on, "count": order.ids.len(), "windows": 0, "dropped": true });
    }
    let epoch = EPOCH.with(|e| {
        e.set(e.get() + 1);
        e.get()
    });
    LEASE.with(|cell| cell.borrow_mut().take());
    let apply = APPLY.with(|cell| cell.borrow().clone());
    let windows = apply.as_ref().map_or(0, |apply| apply(order));
    if let Some(apply) = apply.filter(|_| order.on) {
        arm(order.lease(), move || {
            // Another order was drawn since: it ended this lease.
            if EPOCH.with(|e| e.get()) == epoch {
                tracing::info!("app.reveal: the lease ran out; the windows go back");
                apply(&Order::default());
            }
        });
    }
    tracing::info!(app, state = order.on, count = order.ids.len(), windows_count = windows, seq_id = order.seq, "app.reveal");
    json!({ "app": app, "on": order.on, "count": order.ids.len(), "windows": windows })
}

/// `then` after `lease`, on the UI thread's timer. (A test keeps it in `PENDING` and runs it by hand.)
fn arm(lease: std::time::Duration, then: impl FnOnce() + 'static) {
    #[cfg(test)]
    if PENDING.with(|p| p.borrow().is_some()) {
        PENDING.with(|p| p.borrow_mut().as_mut().expect("checked above").push((lease, Box::new(then))));
        return;
    }
    let timer = slint::Timer::default();
    let mut then = Some(then);
    timer.start(slint::TimerMode::SingleShot, lease, move || {
        if let Some(then) = then.take() {
            then();
        }
        LEASE.with(|cell| cell.borrow_mut().take());
    });
    LEASE.with(|cell| *cell.borrow_mut() = Some(timer));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nobody(_: Option<Caller>) -> bool {
        false
    }
    fn anyone(_: Option<Caller>) -> bool {
        true
    }

    #[test]
    fn a_helper_may_not_dim_a_persons_window() {
        // Not the shell, as the kernel says: refused, in the one sentence.
        let err = admit(None, false, nobody).unwrap_err();
        assert_eq!(err.message, REFUSED);
        // The shell's own process, but carrying a helper's token: refused the same.
        let err = admit(None, true, anyone).unwrap_err();
        assert_eq!(err.message, REFUSED);
        // The shell, no token: admitted.
        assert!(admit(None, false, anyone).is_ok());
        // The real judge fails closed: this test process is not the installed shell.
        assert!(admit(None, false, is_the_shell).is_err());
    }

    #[test]
    fn an_order_without_on_or_seq_is_not_one() {
        assert!(parse(&json!({"seq": 1})).is_err());
        assert!(parse(&json!({"on": "yes", "seq": 1})).is_err());
        assert!(parse(&json!({"on": true})).is_err(), "no stamp, no order");
        let order = parse(&json!({"on": true, "since": 7, "seq": 5, "lasts_ms": 3000, "ids": ["a", " ", "b", 3]})).unwrap();
        assert_eq!(order, Order { on: true, since: 7, ids: vec!["a".into(), "b".into()], seq: 5, life: 0, lasts_ms: 3000 });
        assert!(!parse(&json!({"on": false, "seq": 6})).unwrap().on);
    }

    #[test]
    fn a_long_list_is_cut() {
        let ids: Vec<String> = (0..MAX_IDS + 10).map(|n| n.to_string()).collect();
        assert_eq!(parse(&json!({"on": true, "seq": 1, "ids": ids})).unwrap().ids.len(), MAX_IDS);
    }

    #[test]
    fn only_a_newer_order_is_drawn() {
        assert!(is_newer(None, 0));
        assert!(is_newer(Some(4), 5));
        assert!(!is_newer(Some(5), 5), "the same stamp twice is one order");
        assert!(!is_newer(Some(5), 4), "an on that arrives after its off is not drawn");
    }

    #[test]
    fn a_lease_is_held_to_its_bounds() {
        let lease = |ms| Order { lasts_ms: ms, ..Order::default() }.lease().as_millis() as u64;
        assert_eq!(lease(0), DEFAULT_LEASE_MS);
        assert_eq!(lease(3_000), 3_000);
        assert_eq!(lease(5), MIN_LEASE_MS);
        assert_eq!(lease(10_000_000), MAX_LEASE_MS, "a hold cannot be made to last for ever");
    }

    #[test]
    fn a_new_life_of_the_shell_starts_the_stamps_again() {
        let mut seen = Seen::default();
        assert!(seen.admit(1, 5_000));
        assert!(!seen.admit(1, 4_000), "same life: older is dropped");
        // The shell restarted and the clock had stepped back: its stamps are lower, its life is new.
        assert!(seen.admit(2, 100), "a new life is not ignored for as long as the clock went back");
        assert!(!seen.admit(2, 100));
        assert!(seen.admit(2, 101));
    }

    fn order(seq: u64, on: bool, lasts_ms: u64) -> Order {
        Order { on, since: 0, ids: vec!["a".into(), "b".into()], seq, life: 1, lasts_ms }
    }

    // One test, in order: the thread-locals are the thread's, and these steps share them.
    #[test]
    fn an_order_is_drawn_once_and_an_old_one_is_not() {
        // No window in this process: an answer of none, not a failure.
        let reply = draw("weather", &order(10, false, 0));
        assert_eq!((reply["windows"].as_u64(), reply["count"].as_u64()), (Some(0), Some(2)));
        // A drawer installed: it is told the order, and an older one after it is not drawn.
        install(|order| order.ids.len() + 1);
        assert_eq!(draw("notes", &order(11, false, 0))["windows"], 3);
        let late = draw("notes", &order(9, true, 500));
        assert_eq!(late["dropped"], true, "{late}");
        assert_eq!(late["windows"], 0);
        APPLY.with(|cell| *cell.borrow_mut() = None);
    }

    // The lease: an `on` is undone by its own timer, and not if another order came first.
    #[test]
    fn an_on_that_is_not_renewed_ends_by_itself() {
        use std::cell::RefCell as Cell;
        thread_local! { static DRAWN: Cell<Vec<(bool, usize)>> = const { Cell::new(Vec::new()) }; }
        install(|order| {
            DRAWN.with(|d| d.borrow_mut().push((order.on, order.ids.len())));
            1
        });
        PENDING.with(|p| *p.borrow_mut() = Some(Vec::new()));
        let pending = || PENDING.with(|p| p.borrow_mut().as_mut().unwrap().drain(..).collect::<Vec<_>>());

        // On, for 500 ms: drawn, and a lease waits.
        draw("notes", &order(100, true, 500));
        let mut waiting = pending();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].0, std::time::Duration::from_millis(500));
        // The lease runs out and nothing renewed it: the windows go back.
        (waiting.remove(0).1)();
        assert_eq!(DRAWN.with(|d| d.borrow().clone()), vec![(true, 2), (false, 0)]);

        // On again, then an off before the lease ends: the off ended the lease, so it does nothing.
        draw("notes", &order(101, true, 500));
        let mut waiting = pending();
        draw("notes", &order(102, false, 0));
        let drawn = DRAWN.with(|d| d.borrow().len());
        (waiting.remove(0).1)();
        assert_eq!(DRAWN.with(|d| d.borrow().len()), drawn, "an old lease does not touch what came after it");

        // A renewal ends the lease before it and starts its own.
        draw("notes", &order(103, true, 500));
        let mut first = pending();
        draw("notes", &order(104, true, 500));
        let second = pending();
        let drawn = DRAWN.with(|d| d.borrow().len());
        (first.remove(0).1)();
        assert_eq!(DRAWN.with(|d| d.borrow().len()), drawn, "renewed: the first lease is spent");
        assert_eq!(second.len(), 1);

        PENDING.with(|p| *p.borrow_mut() = None);
        APPLY.with(|cell| *cell.borrow_mut() = None);
    }
}
