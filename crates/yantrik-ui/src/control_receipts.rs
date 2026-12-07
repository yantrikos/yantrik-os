//! The shell's receipts on its control surface (#1545): `take_back`, and what `describe shell`
//! publishes (`receipts_today`, `left_today`).
//!
//! `take_back` is the person's press, so it needs no card, and it is only theirs: a call that comes
//! from an agent's token, or from a program the shell cannot call the person's own, is refused with
//! nothing pressed. It takes one argument, a receipt's id, and presses nothing but the take-back that
//! receipt derives (`receipts::take_back`). The press waits on the app, so it is answered off the UI
//! thread. This is the one place `wire::app_act::press_blocking` is called from (`press_scan`).
//!
//! `record_made` is how a receipt for a thing a helper made through an app is written (see `receipts`):
//! the app's framework calls it, and the shell answers only the installed program of an app with a
//! take-back, naming the app by that program.
//!
//! What a helper may read of this is less than what the person sees: for a reader that is an agent,
//! no helper identity, no object label, no names, and `left_today` as counts.

use serde_json::{json, Value};
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface, Param};

use crate::left_today::Sent;
use crate::receipts::{self, Receipt, State};

/// Local midnight today, as unix seconds, and the day's name as the egress ledger keys it.
fn today() -> (u64, String) {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    let start = Local.from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map_or(0, |t| t.timestamp().max(0) as u64);
    (start, now.format("%Y-%m-%d").to_string())
}

/// Whether a `take_back` call may press: only the person's own, never an agent's token and never a
/// requester the shell does not call the person.
fn may_press(agent_calling: bool, requester: &crate::mind_view::Requester) -> Result<(), String> {
    if agent_calling || *requester != crate::mind_view::Requester::Person {
        return Err("Only the person can take something back. Nothing was pressed.".into());
    }
    Ok(())
}

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface
        .action(
            Action::new(
                "record_made",
                "Called by an app's own framework after a helper's call made something (its answer names an object and a take-back with the app's key): \
                 the shell writes the receipt. Only the installed program of an app that has a take-back is answered; which app is never an argument. \
                 It allows nothing, runs nothing and changes no setting.",
            )
            .risk("standard")
            .arg(Param::text("action").describe("The action that made it"))
            .arg(Param::text("object_json").describe("The answer's `object`: {kind, id, label}, as JSON text"))
            .arg(Param::text("key").describe("The key the app made for the take-back"))
            .arg(Param::text("caller").optional().describe("The caller as the app saw it, as a sentence")),
            made,
        )
        .action(
        Action::new(
            "take_back",
            "Take back one thing Y did, by its receipt's id (`receipts_today` in describe shell lists them). It presses the take-back that receipt \
             recorded, in the app that made it, as the person's own press: no card. Only the person may press it: an agent is refused.",
        )
        .risk("standard")
        .arg(Param::text("id").describe("The receipt's id, exactly as `receipts_today` shows it")),
        |args| {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default().trim().to_string();
            if id.is_empty() {
                return Err("take_back needs the `id` of a receipt.".into());
            }
            // A helper may not press its own, or another's, take-back: the press is the person's.
            may_press(yantrik_app_runtime::control::agent_is_calling(), &crate::mind_view::requester_now())?;
            let work = move || receipts::take_back(&id, &|t| crate::wire::app_act::press_blocking(t)).map(|said| json!({ "taken_back": true, "said": said }));
            answer_later(work).map(|()| json!({ "answering": "off the UI thread" })).or_else(|work| work())
        },
    )
}

/// Why this call may not have the shell write a receipt, or `None`: pure, so each way in is a test. The
/// app must be the installed program of an app with a take-back (`app`); a call that carries an agent token
/// or comes from the mind account is not an app's framework.
fn refusal(app: Option<&'static str>, carries_token: bool, mind_account: bool) -> Option<&'static str> {
    if carries_token || mind_account {
        return Some("refused: only an app's own framework says what it made, and an agent or a mind is not one.");
    }
    app.is_none().then_some("refused: only the installed program of an app that can be taken back from says what it made.")
}

/// `record_made`: the receipt for a thing an app says a helper made through it.
fn made(args: &Value) -> Result<Value, String> {
    let peer = yantrik_app_runtime::control::caller();
    let mind_account = peer.is_some_and(|c| c.the_mind || yantrik_ipc_transport::mind_door::is_mind(c.uid));
    // Which app is speaking is the program on the socket, never an argument (`args["app"]` is not read).
    let app = receipts::app_of(|binary| yantrik_ipc_transport::owner::is_the_installed_helper(peer.map(Into::into), binary).is_ok());
    if let Some(why) = refusal(app, yantrik_app_runtime::control::agent_is_calling(), mind_account) {
        return Err(why.into());
    }
    let field = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let object: Value = serde_json::from_str(&field("object_json")).map_err(|e| format!("`object_json` is not JSON ({e})"))?;
    let (object, _) = receipts::object_of(&json!({ "object": object })).ok_or("`object_json` names no object")?;
    let caller = receipts::clean(&field("caller")).unwrap_or_else(|| "a helper".into());
    let kept = app.is_some_and(|app| receipts::made(app, &field("action"), object, &field("key"), &caller));
    if kept { Ok(json!({ "recorded": true })) } else { Err("there is no take-back for that, so no receipt was written for it".into()) }
}

/// One receipt as `describe shell` shows it. For an agent reader: what and when, not whose or which.
fn shown(r: &Receipt, for_agent: bool) -> Value {
    let mut v = r.to_json();
    v["can_take_back"] = json!(r.state == State::Done && r.take_back.is_some());
    if for_agent {
        v["helper"] = Value::Null;
        v["card"] = Value::Null;
        v["object"] = v["object"].as_object().map(|o| json!({ "kind": o["kind"] })).unwrap_or(Value::Null);
    }
    v
}

/// `receipts_today`, oldest first.
pub fn receipts_today(for_agent: bool) -> Value {
    Value::Array(receipts::since(today().0).iter().map(|r| shown(r, for_agent)).collect())
}

/// `left_today`: the sentence, and whether the connections could be read (`connections_known`). For an
/// agent reader, the counts only.
pub fn left_today(for_agent: bool) -> Value {
    let (start, day) = today();
    let sends: Vec<Sent> = receipts::since(start)
        .iter()
        .filter(|r| r.state == State::Sent || (r.state == State::TakenBack && receipts::is_send(&r.app, &r.action)))
        .map(|r| Sent { chat: r.action == "send_chat_message", names: r.recipients.clone(), asked: r.source == "grant" })
        .collect();
    let connections = crate::left_today::connections_today(&day);
    let count = connections.as_ref().map(|c| c.iter().map(|(_, n)| n).sum::<u64>());
    let (emails, chats) = (sends.iter().filter(|s| !s.chat).count(), sends.iter().filter(|s| s.chat).count());
    let counts = json!({ "emails": emails, "chat_messages": chats, "connections": count, "connections_known": connections.is_some() });
    if for_agent {
        return counts;
    }
    let mut v = counts;
    v["sentence"] = json!(crate::left_today::sentence(&sends, connections.as_deref()));
    v
}

#[cfg(test)]
mod tests {
    /// The declaration above names its action as a literal so the guard's scan can read it; it must
    /// stay the name apps' frameworks call.
    #[test]
    fn the_declared_name_is_the_one_apps_call() {
        assert_eq!(yantrik_ipc_transport::made::ACTION, "record_made");
    }

    use super::*;
    use crate::mind_view::Requester;

    #[test]
    fn take_back_is_refused_to_an_agent_and_to_a_mind() {
        assert!(may_press(true, &Requester::Person).is_err(), "an agent's token");
        assert!(may_press(false, &Requester::Mind("a mind".into())).is_err(), "a mind");
        assert!(may_press(true, &Requester::Mind("a mind".into())).is_err());
        assert!(may_press(false, &Requester::Person).is_ok());
    }

    #[test]
    fn only_the_installed_program_of_an_app_with_a_take_back_is_answered() {
        assert_eq!(refusal(Some("calendar"), false, false), None);
        assert!(refusal(None, false, false).is_some(), "a program that is not the installed app");
        assert!(refusal(Some("calendar"), true, false).is_some(), "an agent token");
        assert!(refusal(Some("calendar"), false, true).is_some(), "the mind account");
    }

    #[test]
    fn the_action_is_the_one_the_apps_framework_calls() {
        assert_eq!(yantrik_ipc_transport::made::ACTION, "record_made", "declared as a literal here, for the surface scans");
    }

    #[test]
    fn the_app_is_the_program_and_never_an_argument() {
        assert_eq!(receipts::app_of(|binary| binary == "yantrik-calendar"), Some("calendar"));
        assert_eq!(receipts::app_of(|binary| binary == "yantrik-notes"), None, "an app with no row");
        assert_eq!(receipts::app_of(|_| false), None);
        // `made` never reads `app` from the call: its arguments are the action, the object, the key, the caller.
        let src = include_str!("control_receipts.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("field(\"app\")") && !src.contains("[\"app\"]"));
    }
}
