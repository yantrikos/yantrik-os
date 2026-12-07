//! The shell's receipts on its control surface (#1545): `take_back`, and what `describe shell`
//! publishes (`receipts_today`, `left_today`).
//!
//! `take_back` is the person's press, so it needs no card, and it is only theirs: a call that comes
//! from an agent's token, or from a program the shell cannot call the person's own, is refused with
//! nothing pressed. It takes one argument, a receipt's id, and presses nothing but the take-back that
//! receipt derives (`receipts::take_back`). The press waits on the app, so it is answered off the UI
//! thread. This is the one place `wire::app_act::press_blocking` is called from (`press_scan`).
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
    surface.action(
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
    use super::*;
    use crate::mind_view::Requester;

    #[test]
    fn take_back_is_refused_to_an_agent_and_to_a_mind() {
        assert!(may_press(true, &Requester::Person).is_err(), "an agent's token");
        assert!(may_press(false, &Requester::Mind("a mind".into())).is_err(), "a mind");
        assert!(may_press(true, &Requester::Mind("a mind".into())).is_err());
        assert!(may_press(false, &Requester::Person).is_ok());
    }
}
