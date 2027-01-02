//! The screen lock at the window and service doors (#2227). Ask on the RPC worker,
//! never while holding the app's UI thread. No state survives a call.

use crate::{refusal, Action, PeerCred, Registry, ServiceError};
use serde_json::{json, Value};
use yantrik_ipc_transport::{gate::AGENT_TOKEN, mind_door, reach};

type Reply = Result<Value, ServiceError>;

impl<D: ?Sized, H: ?Sized> Registry<D, H> {
    /// The shell's own screen rule, tested with a name outside its locked allow-list.
    /// A missing rule is not evidence of an unlocked desktop.
    pub fn screen_locked(&self) -> bool {
        self.state_rule.as_ref().is_none_or(|rule| rule("app.describe").is_err())
    }

    /// Use only public declarations. Even constructing the view can read personal data.
    pub fn locked_description(&self) -> Value {
        serde_json::json!({
            "app": self.app_id(),
            "locked": true,
            "actions": self.specs().iter().map(Action::schema).collect::<Vec<_>>(),
        })
    }
}

#[cfg(unix)]
fn shell(method: &str, params: Value) -> Option<Value> {
    yantrik_ipc_transport::SyncRpcClient::to_the_shell()
        .with_timeout(std::time::Duration::from_millis(500))
        .call(method, params).ok()
}

#[cfg(not(unix))]
fn shell(_: &str, _: Value) -> Option<Value> {
    None
}

/// A phone's ordinary reach can be wider. Only the shell's explicit locked
/// answer for a live turn names the individual apps open to it (#2224).
fn opened(app: &str, reply: &Value) -> bool {
    let result = &reply["result"];
    result["locked"] == true
        && result["known"] == true
        && reach::origin_in_reply(reply) == reach::Origin::Phone
        && reach::agent_in_reply(reply).is_some_and(|agent| {
            reach::reach_in_reply(reply).ok().flatten().is_some_and(|r| {
                r.agent == agent && r.surfaces.iter().any(|name| name == app)
            })
        })
}

/// The shell guards its own surface and must never call back into itself.
/// The other methods (including a shell-only press) retain their own rules.
pub fn answer(
    app: &str,
    method: &str,
    params: &Value,
    peer: Option<PeerCred>,
    describe_locked: impl FnOnce() -> Reply,
    run: impl FnOnce() -> Reply,
) -> Reply {
    if app == "shell" || !matches!(method, "app.describe" | "app.explain" | "app.act") {
        return run();
    }
    let token = params.get(AGENT_TOKEN).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let mind = peer.is_some_and(|p| p.the_mind || mind_door::is_mind(p.uid));
    guarded(method, || may_read(app, method, token, mind, shell), describe_locked, run)
}

fn may_read(
    app: &str,
    method: &str,
    token: Option<&str>,
    mind: bool,
    ask: impl Fn(&str, Value) -> Option<Value>,
) -> bool {
    match ask("app.describe", json!({"lock_only": true})).and_then(|v| v["locked"].as_bool()) {
        Some(false) => true,
        // The dock, agenda and services work during startup without a shell.
        // Local acts still go through standing, Private mode and live reach.
        // A read carrying a token has no such second check.
        None => !mind && (token.is_none() || method == "app.act"),
        Some(true) => token.is_some_and(|t| {
            let args = json!({"token_sha256": reach::token_digest(t)});
            ask("app.act", json!({"action": "reach_of", "args": args}))
                .is_some_and(|reply| opened(app, &reply))
        }),
    }
}

fn guarded(
    method: &str,
    may_read: impl Fn() -> bool,
    describe_locked: impl FnOnce() -> Reply,
    run: impl FnOnce() -> Reply,
) -> Reply {
    let started = may_read();
    if started {
        let reply = run();
        // Includes deferred work, revision errors and refusals in the app's own words.
        if may_read() {
            return reply;
        }
    }
    match method {
        "app.describe" => describe_locked(),
        "app.act" if started => Err(refusal("LOCKED: the answer was withheld. The action may have run.".into())),
        _ => Err(refusal("LOCKED: the desktop is waiting for the person to sign in".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalRegistry, Param, Surface};
    use std::cell::Cell;

    #[test]
    fn the_shell_checks_its_live_rule_without_reading_a_view() {
        let mut reg = LocalRegistry::new("shell");
        assert!(reg.screen_locked());
        reg.set_state_rule(Box::new(|_| Ok(())));
        assert!(!reg.screen_locked());
        reg.set_state_rule(Box::new(|action| {
            assert_eq!(action, "app.describe");
            Err("locked".into())
        }));
        assert!(reg.screen_locked());
    }

    #[test]
    fn the_locked_shape_never_needs_a_view_or_a_hidden_action() {
        let spec = Action::new("read", "Read a day").arg(Param::text("day"));
        let app = Surface::new("calendar")
            .describe(|| panic!("the calendar was read"))
            .action(spec.clone(), |_| unreachable!())
            .action(Action::new("hidden", "shell only").shell_only(), |_| unreachable!());
        let locked = || Ok(app.registry().locked_description());
        let answer = guarded("app.describe", || false, locked, || Ok(app.describe_json())).unwrap();
        assert_eq!(answer, json!({"app":"calendar", "locked":true, "actions":[spec.schema()]}));
        for method in ["app.explain", "app.act"] {
            assert!(guarded(method, || false, || unreachable!(), || unreachable!()).is_err());
        }
    }

    #[test]
    fn an_unavailable_or_malformed_shell_keeps_the_mind_closed_and_local_programs_working() {
        for reply in [None, Some(json!({"state":{}})), Some(json!({"locked":"false"}))] {
            let ask = |_: &str, _: Value| reply.clone();
            for method in ["app.describe", "app.act", "app.explain"] {
                assert!(!may_read("email", method, None, true, ask));
                assert!(may_read("email", method, None, false, ask));
            }
            assert!(!may_read("notes", "app.describe", Some("turn"), false, ask));
        }
    }

    #[test]
    fn a_phone_needs_the_same_live_agent_and_this_exact_app_under_the_lock() {
        let mut reply = json!({"result": {
            "locked": true, "known": true, "origin": reach::Origin::Phone.as_str(), "agent": "mind:1",
            "reach": {"agent":"mind:1", "role":"remote", "name":"phone", "ceiling":"standard",
                      "surfaces":["weather", "notes.read", "*"]}
        }});
        let allowed = |app, reply: &Value| may_read(app, "app.describe", Some("turn"), true, |method, params| {
            if method == "app.describe" {
                assert_eq!(params, json!({"lock_only":true}));
                return Some(json!({"locked":true}));
            }
            assert_eq!(method, "app.act");
            assert_eq!(params, json!({"action":"reach_of","args":{"token_sha256":reach::token_digest("turn")}}));
            Some(reply.clone())
        });
        assert!(allowed("weather", &reply));
        for app in ["calendar", "notes", "email"] {
            assert!(!allowed(app, &reply));
        }
        for key in ["locked", "known", "origin", "agent", "reach"] {
            let mut missing = reply.clone();
            missing["result"].as_object_mut().unwrap().remove(key);
            assert!(!allowed("weather", &missing), "{key}");
        }
        reply["result"]["agent"] = json!("mind:2");
        assert!(!allowed("weather", &reply));
    }

    #[test]
    fn the_final_check_covers_a_late_answer_or_refusal_and_unlock_needs_no_restart() {
        for method in ["app.describe", "app.explain", "app.act"] {
            for success in [true, false] {
                let open = Cell::new(true);
                let hidden = || Ok(json!({"locked":true}));
                let reply = guarded(method, || open.get(), hidden, || {
                    open.set(false);
                    if success { Ok(json!({"result":"personal"})) } else { Err(refusal("personal".into())) }
                });
                if method == "app.describe" {
                    assert_eq!(reply.unwrap(), json!({"locked":true}));
                } else {
                    assert!(reply.unwrap_err().message.starts_with("LOCKED:"));
                }
                open.set(true);
                assert_eq!(guarded(method, || open.get(), hidden, || Ok(json!(42))).unwrap(), 42);
            }
        }
    }
}
