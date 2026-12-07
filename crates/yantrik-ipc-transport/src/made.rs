//! An app tells the shell what a helper made through it (#1545, receipts).
//!
//! After an `app.act` by a caller that was not the person settles, and the app's answer names an
//! `object` and a `take_back` with a key, the app's framework tells the shell with `record_made` and
//! the shell writes (or completes) the receipt. The call carries the action, the object, the key and
//! the caller as the app saw it, and **not which app is speaking**: the shell reads that off the
//! program on the socket (`owner::is_the_installed_helper`), so no argument can name another app.
//! It is fire-and-forget from the app's side: a shell that does not answer in [`ROUNDTRIP`] is a
//! receipt not written, never an act not run (the act is done before this is called).

use serde_json::Value;
use std::time::Duration;

/// The shell action the app calls.
pub const ACTION: &str = "record_made";

/// How long the app waits for the shell. The call is made off the app's UI thread.
pub const ROUNDTRIP: Duration = Duration::from_millis(500);

/// What the app says of one thing made.
pub struct Made<'a> {
    pub action: &'a str,
    /// The answer's `object`: `{kind, id, label}`.
    pub object: &'a Value,
    /// The key the app made for the take-back.
    pub key: &'a str,
    /// The caller as the app saw it: a sentence, never an agent token.
    pub caller: &'a str,
}

/// The object and the key an app's answer carries, when it names both: the answer is the action's
/// own reply or the reply with the action's answer under `result`.
pub fn made_in(reply: &Value) -> Option<(Value, String)> {
    let answer = reply.get("result").filter(|r| r.get("object").is_some()).unwrap_or(reply);
    let object = answer.get("object").filter(|o| o.is_object())?.clone();
    let key = answer["take_back"]["args"]["key"].as_str().filter(|k| !k.is_empty())?.to_string();
    Some((object, key))
}

/// Whether this call is one to tell the shell about: a caller that was not the person. An agent's token,
/// or the mind account; a plain same-account caller is the person's own `yos` or window.
pub fn is_by_a_helper(carries_agent_token: bool, mind_account: bool) -> bool {
    carries_agent_token || mind_account
}

/// The `app.act` params of the call: no `app`, no agent token.
pub fn request_params(m: &Made<'_>) -> Value {
    serde_json::json!({ "action": ACTION, "args": {
        "action": m.action, "object_json": m.object.to_string(), "key": m.key, "caller": m.caller,
    } })
}

/// Tell the shell, over its socket. `Err` is a sentence; nothing else depends on it.
#[cfg(unix)]
pub fn tell_the_shell(m: &Made<'_>) -> Result<(), String> {
    let reply = crate::SyncRpcClient::for_service("app-shell")
        .with_timeout(ROUNDTRIP)
        .apart_from_breaker()
        .expecting_peer(crate::owner::must_be_the_shell)
        .call("app.act", request_params(m))
        .map_err(|e| format!("the shell did not answer ({})", e.message))?;
    match reply.get("result").and_then(|r| r.get("recorded")).and_then(Value::as_bool) {
        Some(true) => Ok(()),
        _ => Err(reply.get("error").map(|e| e.to_string()).unwrap_or_else(|| "the shell did not say it wrote the receipt".into())),
    }
}

#[cfg(not(unix))]
pub fn tell_the_shell(_m: &Made<'_>) -> Result<(), String> {
    Err("there is no shell socket to ask on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer() -> Value {
        json!({ "added": "x", "object": { "kind": "event", "id": "ev-1", "label": "x" }, "take_back": { "action": "take_back_event", "args": { "id": "ev-1", "key": "ab12" } } })
    }

    #[test]
    fn the_object_and_the_key_are_read_from_the_answer_or_its_result() {
        for reply in [answer(), json!({ "result": answer() })] {
            let (object, key) = made_in(&reply).unwrap();
            assert_eq!((object["id"].as_str(), key.as_str()), (Some("ev-1"), "ab12"));
        }
    }

    #[test]
    fn an_answer_without_an_object_or_a_key_says_nothing() {
        let mut keyless = answer();
        keyless["take_back"]["args"] = json!({ "id": "ev-1" });
        let mut plain = answer();
        plain.as_object_mut().unwrap().remove("object");
        for reply in [keyless, plain, json!({}), json!("text"), json!({ "object": "ev-1", "take_back": { "args": { "key": "k" } } })] {
            assert!(made_in(&reply).is_none(), "{reply}");
        }
    }

    #[test]
    fn only_a_helper_is_told_of_and_the_call_names_no_app_and_carries_no_token() {
        assert!(is_by_a_helper(true, false) && is_by_a_helper(false, true));
        assert!(!is_by_a_helper(false, false), "the person's own call");
        let (object, params) = (json!({ "kind": "event", "id": "ev-1", "label": "x" }), ());
        let _ = params;
        let sent = request_params(&Made { action: "add_event", object: &object, key: "ab12", caller: "an agent" });
        assert_eq!(sent["action"], "record_made");
        let args = sent["args"].as_object().unwrap();
        assert!(!args.contains_key("app") && !args.contains_key("agent_token"), "{args:?}");
        assert_eq!(args["key"], "ab12");
    }
}
