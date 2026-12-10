//! The one road to `app.act` for a model's call: `app_action`, and `await_app`'s `then_act`.
//!
//! Both name an app and an action, so both go through the same steps in the same order: what the call
//! names says whether it reaches out (refused before anything starts), the app is started, the app's own
//! declaration is read (refused when it fetches an address or runs a line), the person's cap is held,
//! and the act is made asking the person when the app says to. A second copy of these steps is a second
//! place to forget one; a source test (`tests/app_actions_reach.rs`) holds every companion tool that
//! sends `app.act` to this road or to fixed shell actions.

use serde_json::{json, Value};

use super::ToolContext;
use crate::app_reach;
use crate::app_ask::act_asking_with;
use crate::app_ui::{beyond_cap, describe, Desk};
use yantrik_ipc_transport::make_list::{backed_by, is_make};

/// Whether a card must go up before the act (#1554): the action is a listed make and the app's `describe` does
/// not publish its take-back (or could not be read). The app's own door lets a `standard` make through unasked, so
/// only a caller that knows the surface can ask first; the shell's table asks for it too (`Declared::take_back`).
pub(crate) fn card_first(app: &str, action: &str, described: Option<&Value>) -> bool {
    let published: Vec<String> = described
        .and_then(|d| d["take_backs"].as_array())
        .map(|l| l.iter().filter_map(|n| n.as_str().map(String::from)).collect())
        .unwrap_or_default();
    is_make(app, action) && !backed_by(app, action, &published)
}

/// `app_action`'s arguments for this app and action, which is how `reach` and `check_call` read it.
pub(crate) fn as_app_action(app: &str, action: &str, args: &Value) -> Value {
    json!({ "app": app, "action": action, "args": args })
}

/// What a call to this app's action is refused for before the app is started, or `None`.
pub(crate) fn refused_first(app: &str, action: &str, args: &Value) -> Option<String> {
    // What an app keeps is held like the tools that change it (`changes`): by name, Calendar's delete and
    // update and the shell's `files_delete`. Before the app is started, so a refused call starts nothing.
    yantrik_companion_core::changes::check_app_action(app, action)
        .err()
        .or_else(|| app_reach::refused_before_start(&as_app_action(app, action, args)))
}

/// Make the act, or say why not. `Ok` is the app's reply; `Err` is a sentence for the model.
pub(crate) fn gated_act(ctx: &ToolContext, app: &str, action: &str, args: &Value, expect: &str) -> Result<Value, String> {
    // What the companion has its own asking tool for is refused here, with nothing started and no
    // card raised (`app_guard`). Everything else is read against the allow list below, once the app
    // is running and says how it grades the action.
    if let Some(refusal) = crate::app_guard::refused_early(app, action) {
        return Err(refusal);
    }
    if let Some(refusal) = refused_first(app, action, args) {
        return Err(refusal);
    }
    // A Yantrik app that is not running is started with no window first, and the act waits for it; one
    // that cannot run in time is dropped, never queued (#978 step 1).
    crate::app_start::ensure(app, true)?;
    let described = describe(app);
    // The allow list: the action is graded `safe` by the app, or reviewed (`app_reviewed`); else refused.
    crate::app_guard::admit(app, action, described.as_ref().ok())?;
    if let Some(refusal) = app_reach::refused_unattended(app, action, described.as_ref().ok()) {
        return Err(refusal);
    }
    let mut purpose = String::new();
    if let Ok(ref view) = described {
        if let Some(refusal) = beyond_cap(view, app, action, ctx.max_permission) {
            return Err(refusal);
        }
        // The app's own sentence for the action, for the card if one has to go up.
        purpose = app_reach::purpose_of(view, action);
    }
    // The act reaches a bound socket only: with none bound the allow list above read the table's guess.
    crate::app_guard::require_bound(app)?;
    act_asking_with(&Desk::session(), app, action, args, expect, &purpose, card_first(app, action, described.as_ref().ok()))
}

/// A companion tool's own act on an app, for a thing the tool exists to make (`calendar_create_event`
/// makes an event through Calendar's `add_event`, #1557): the app is started if need be and asked
/// through `app.act`, putting a card up when the app says to. Not for a model's `app_action`, which
/// goes through [`gated_act`] and its allow list: this is for a tool whose own name is the act, and
/// whose call names the app and the action as fixed text. `Ok` is the app's reply; `Err` a sentence.
pub fn act_for_own_tool(app: &str, action: &str, args: &Value, purpose: &str) -> Result<Value, String> {
    crate::app_start::ensure(app, true)?;
    crate::app_guard::require_bound(app)?;
    note_own_call(app, action, args);
    // One more read of the surface, for a listed make only: the others are asked for by their own door.
    let described = if is_make(app, action) { describe(app).ok() } else { None };
    act_asking_with(&Desk::session(), app, action, args, "", purpose, card_first(app, action, described.as_ref()))
}

/// Tell the shell that something left this machine by the companion's own hand: `what` went `to` a service
/// outside it (`record_left`). The shell writes a receipt that counts in `left_today`, and answers only a
/// call that came from its own process with no token (the companion); no one else's word counts a send.
///
/// `object_id` is the thing here and `remote_id` its copy there, so that Take back can remove the copy.
pub fn tell_the_shell_it_left(action: &str, to: &str, object_id: &str, remote_id: &str) -> Result<(), String> {
    let call = json!({ "action": "record_left", "args": { "action": action, "to": to, "object_id": object_id, "remote_id": remote_id } });
    let reply = Desk::session().client("app-shell", std::time::Duration::from_secs(10)).call("app.act", call).map_err(|e| e.message)?;
    let said = reply.get("result").filter(|r| r.is_object()).unwrap_or(&reply);
    said["recorded"].as_bool().filter(|r| *r).map(|_| ()).ok_or_else(|| "the shell did not say it counted it".to_string())
}

/// The companion's own acts on apps, noted before each call: (app, action, hash of the arguments, when). The
/// shell's own process calls apps for other reasons too (a notification button), so when an app reports
/// something made by this process, only a call noted here is the companion's; anything else is the person's press.
static OWN_CALLS: std::sync::Mutex<Vec<(String, String, String, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const OWN_CALL_KEPT: std::time::Duration = std::time::Duration::from_secs(900);

fn note_own_call(app: &str, action: &str, args: &Value) {
    let mut list = OWN_CALLS.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|c| c.3.elapsed() < OWN_CALL_KEPT);
    let excess = (list.len() + 1).saturating_sub(64);
    list.drain(..excess);
    list.push((app.into(), action.into(), yantrik_ipc_transport::made::sha_of_args(Some(args)), std::time::Instant::now()));
}

/// Whether the companion made this call (app, action, hash of the arguments): spent once, so one noted call
/// vouches for one report.
pub fn was_own_call(app: &str, action: &str, args_sha: &str) -> bool {
    let mut list = OWN_CALLS.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|c| c.3.elapsed() < OWN_CALL_KEPT);
    match list.iter().position(|c| c.0 == app && c.1 == action && c.2 == args_sha) {
        Some(at) => {
            list.remove(at);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod own_call_tests {
    use super::*;

    #[test]
    fn only_a_noted_call_is_the_companions_and_it_vouches_once() {
        let args = json!({ "title": "own-call-test" });
        let sha = yantrik_ipc_transport::made::sha_of_args(Some(&args));
        assert!(!was_own_call("calendar", "add_event", &sha), "nothing noted: the person's press");
        note_own_call("calendar", "add_event", &args);
        assert!(!was_own_call("calendar", "add_event", "other"), "another act's arguments");
        assert!(!was_own_call("notes", "add_event", &sha), "another app");
        assert!(was_own_call("calendar", "add_event", &sha));
        assert!(!was_own_call("calendar", "add_event", &sha), "spent");
    }
}
