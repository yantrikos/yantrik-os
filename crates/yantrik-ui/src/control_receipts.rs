//! The shell's receipts on its control surface (#1545): `take_back`, and what `describe shell`
//! publishes (`receipts_today`, `left_today`).
//!
//! `take_back` is the person's press, so it needs no card, and it is only theirs: a call that comes
//! from an agent's token, or from a program the shell cannot call the person's own, is refused with
//! nothing pressed. It takes one argument, a receipt's id, and presses nothing but the take-back that
//! receipt holds (`receipts::take_back`).

use serde_json::{json, Value};
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use crate::receipts::{self, Receipt};

/// Local midnight today, as unix seconds, and the day's name as the egress ledger keys it.
fn today() -> (u64, String) {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    let start = Local.from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map_or(0, |t| t.timestamp().max(0) as u64);
    (start, now.format("%Y-%m-%d").to_string())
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
            if yantrik_app_runtime::control::agent_is_calling() || crate::mind_view::requester_now() != crate::mind_view::Requester::Person {
                return Err("Only the person can take something back. Nothing was pressed.".into());
            }
            let said = receipts::take_back(&id, &|t| crate::wire::app_act::press_blocking(&t.app, &t.action, &t.args))?;
            Ok(json!({ "taken_back": true, "said": said }))
        },
    )
}

/// One receipt as `describe shell` shows it: the words a person reads, and the id `take_back` takes.
fn shown(r: &Receipt) -> Value {
    let mut v = r.to_json();
    v["can_take_back"] = json!(r.state == receipts::State::Done && r.take_back.is_some());
    v
}

/// `receipts_today`, oldest first.
pub fn receipts_today() -> Value {
    Value::Array(receipts::since(today().0).iter().map(shown).collect())
}

/// `left_today`: the sentence, and whether the connections could be read (`connections_known`).
pub fn left_today() -> Value {
    let (start, day) = today();
    let today = receipts::since(start);
    let emails: Vec<Vec<String>> = today.iter().filter(|r| r.state == receipts::State::Sent && (r.app.as_str(), r.action.as_str()) == ("shell", "send_mail")).map(|r| r.recipients.clone()).collect();
    let connections = crate::left_today::connections_today(&day);
    json!({
        "sentence": crate::left_today::sentence(&emails, connections.as_deref().unwrap_or_default()),
        "emails": emails.len(),
        "connections": connections.as_ref().map(|c| c.iter().map(|(_, n)| n).sum::<u64>()),
        "connections_known": connections.is_some(),
    })
}
