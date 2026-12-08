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

/// The words an app's refusal of a take-back carries when the object is already gone, so the shell can mark
/// the receipt (#1557); the app and the shell both read this one constant.
pub const NO_LONGER_THERE: &str = "is no longer there";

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
    /// The caller's facts, for the shell to sort (`mind_view::classify`): the app does not decide who
    /// the person is, because the companion calls from the shell's own process with no token.
    pub who: Who,
    /// SHA-256 of the act's arguments ([`sha_of_args`]); a report joins a receipt only on this.
    pub args_sha: &'a str,
    /// The grant (the card's id) the act spent, when it was an asked act: a report joins that card's receipt.
    pub grant: &'a str,
    /// Who made the object, as the app recorded it ("agent mind:7"); empty when it did not say.
    pub made_by: &'a str,
}

/// The caller as the app's socket saw it. A pid is a claim of the installed app, not of the caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub pid: Option<u32>,
    pub uid: Option<u32>,
    /// Whether the call carried an agent token (never the token).
    pub token: bool,
    /// Whether the kernel says the caller is the mind account (decided at accept, never re-read).
    pub mind_account: bool,
    /// The caller's `/proc/<pid>/cgroup` text and process start time (clock ticks since boot), read by the app
    /// during the call, while the connection was open: the shell sorts from these, never from a `/proc` read
    /// made later, when a short-lived caller has exited or its pid has been reused. `None` when unreadable.
    pub cgroup: Option<String>,
    pub started: Option<u64>,
}

/// Field 22 of a `/proc/<pid>/stat` text: when the process started. The name (field 2) may hold spaces and
/// parentheses, so the fields are counted from the last `)`.
pub fn start_time_of(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// The facts about process `pid` the shell sorts a caller by, read now.
pub fn capture(pid: u32) -> (Option<String>, Option<u64>) {
    let read = |file: &str| std::fs::read_to_string(format!("/proc/{pid}/{file}")).ok();
    (read("cgroup"), read("stat").and_then(|s| start_time_of(&s)))
}

/// The hash of an act's arguments: the same text `unasked_audit::sha_of` hashes in the shell (the
/// args object as JSON), so the app's report and the shell's receipt can be matched.
pub fn sha_of_args(args: Option<&Value>) -> String {
    use sha2::{Digest, Sha256};
    let text = args.cloned().unwrap_or(Value::Null).to_string();
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Who made the object, as the app's answer says (`made_by`).
pub fn made_by_in(reply: &Value) -> String {
    let answer = reply.get("result").filter(|r| r.get("object").is_some()).unwrap_or(reply);
    answer["made_by"].as_str().unwrap_or_default().to_string()
}

/// The object and the key an app's answer carries, when it names both: the answer is the action's
/// own reply or the reply with the action's answer under `result`.
pub fn made_in(reply: &Value) -> Option<(Value, String)> {
    let answer = reply.get("result").filter(|r| r.get("object").is_some()).unwrap_or(reply);
    let object = answer.get("object").filter(|o| o.is_object())?.clone();
    let key = answer["take_back"]["args"]["key"].as_str().filter(|k| !k.is_empty())?.to_string();
    Some((object, key))
}

/// Whether this call is one to tell the shell about. Any call that arrived on the socket: the app cannot
/// tell the person's `yos` from the companion (both are plain same-account callers), so the shell sorts
/// them and writes nothing for the person. No peer at all is a click.
pub fn is_worth_telling(peer_known: bool, carries_agent_token: bool) -> bool {
    peer_known || carries_agent_token
}

/// The `app.act` params of the call: no `app`, no agent token.
pub fn request_params(m: &Made<'_>) -> Value {
    serde_json::json!({ "action": ACTION, "args": {
        "action": m.action, "object_json": m.object.to_string(), "key": m.key, "caller": m.caller,
        "pid": m.who.pid, "uid": m.who.uid, "token": m.who.token, "mind_account": m.who.mind_account, "cgroup": m.who.cgroup, "started": m.who.started, "args_sha": m.args_sha, "grant": m.grant, "made_by": m.made_by,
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
        assert!(is_worth_telling(true, false) && is_worth_telling(false, true));
        assert!(!is_worth_telling(false, false), "a click: no socket call at all");
        let object = json!({ "kind": "event", "id": "ev-1", "label": "x" });
        let who = Who { pid: Some(42), uid: Some(1000), token: true, mind_account: false, cgroup: Some("0::/x\n".into()), started: Some(77) };
        let sent = request_params(&Made { action: "add_event", object: &object, key: "ab12", caller: "an agent", who, args_sha: "ff", grant: "g1", made_by: "agent mind:7" });
        assert_eq!(sent["action"], "record_made");
        let args = sent["args"].as_object().unwrap();
        assert!(!args.contains_key("app") && !args.contains_key("agent_token"), "{args:?}");
        assert_eq!((args["cgroup"].as_str(), args["started"].as_u64()), (Some("0::/x\n"), Some(77)));
        assert_eq!((args["key"].as_str(), args["pid"].as_u64(), args["token"].as_bool(), args["made_by"].as_str()), (Some("ab12"), Some(42), Some(true), Some("agent mind:7")));
    }

    #[test]
    fn the_start_time_is_field_22_even_when_the_name_has_spaces_and_brackets() {
        let stat = "123 (a (weird) name) S 1 123 123 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 100 18446744073709551615";
        assert_eq!(start_time_of(stat), Some(987654));
        assert_eq!(start_time_of("garbage"), None);
        let (cgroup, started) = capture(std::process::id());
        assert!(cgroup.is_some() && started.is_some(), "this process can be read");
    }

    #[test]
    fn the_arguments_hash_is_the_shells_and_the_creator_is_read_from_the_answer() {
        let args = json!({ "title": "x", "date": "2026-09-24" });
        assert_eq!(sha_of_args(Some(&args)).len(), 64);
        assert_eq!(sha_of_args(Some(&args)), sha_of_args(Some(&json!({ "date": "2026-09-24", "title": "x" }))), "key order is not content");
        assert_ne!(sha_of_args(Some(&args)), sha_of_args(Some(&json!({ "title": "y", "date": "2026-09-24" }))));
        assert_eq!(made_by_in(&json!({ "result": { "object": {}, "made_by": "agent mind:7" } })), "agent mind:7");
        assert_eq!(made_by_in(&answer()), "");
    }
}
