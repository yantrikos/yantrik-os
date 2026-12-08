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
//! so a window opened while Y is held comes up dimmed too.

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

/// Most ids one call may carry; a longer list is cut, never refused (the shell's day is short).
pub const MAX_IDS: usize = 512;

/// One order from the shell.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Order {
    pub on: bool,
    pub since: u64,
    pub ids: Vec<String>,
}

type Apply = Rc<dyn Fn(&Order) -> usize>;

thread_local! {
    /// Installed by the runner on the UI thread: draws an order on every open window and says how
    /// many it reached.
    static APPLY: RefCell<Option<Apply>> = const { RefCell::new(None) };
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
    let since = params.get("since").and_then(Value::as_u64).unwrap_or(0);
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
    Ok(Order { on, since, ids })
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
/// none when the process has no window (a service), which is an answer, not a failure.
pub(super) fn draw(app: &str, order: &Order) -> Value {
    let windows = APPLY.with(|cell| cell.borrow().clone()).map(|apply| apply(order)).unwrap_or(0);
    tracing::info!(app, on = order.on, count = order.ids.len(), windows, "app.reveal");
    json!({ "app": app, "on": order.on, "count": order.ids.len(), "windows": windows })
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
    fn an_order_without_on_is_not_one() {
        assert!(parse(&json!({})).is_err());
        assert!(parse(&json!({"on": "yes"})).is_err());
        let order = parse(&json!({"on": true, "since": 7, "ids": ["a", " ", "b", 3]})).unwrap();
        assert_eq!(order, Order { on: true, since: 7, ids: vec!["a".into(), "b".into()] });
        assert!(!parse(&json!({"on": false})).unwrap().on);
    }

    #[test]
    fn a_long_list_is_cut() {
        let ids: Vec<String> = (0..MAX_IDS + 10).map(|n| n.to_string()).collect();
        assert_eq!(parse(&json!({"on": true, "ids": ids})).unwrap().ids.len(), MAX_IDS);
    }

    #[test]
    fn a_process_with_no_window_answers_with_none() {
        let reply = draw("weather", &Order { on: true, since: 0, ids: vec!["x".into()] });
        assert_eq!(reply["windows"], 0);
        assert_eq!(reply["count"], 1);
    }

    #[test]
    fn the_installed_drawer_is_told_the_order() {
        install(|order| order.ids.len() + 1);
        let reply = draw("notes", &Order { on: true, since: 0, ids: vec!["a".into(), "b".into()] });
        assert_eq!(reply["windows"], 3);
        APPLY.with(|cell| *cell.borrow_mut() = None);
    }
}
