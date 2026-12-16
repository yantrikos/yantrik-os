//! A single read when the dock opens or a hold starts. Only the receipt can authorise a
//! button or put an object's name in the gold ink. Never match a title on the desktop.
use super::{block, record, row_of, Row};
use crate::receipts::{self, Checked, Receipt, State};
use crate::{App, DockRecord};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const UNAVAILABLE: &str = "Couldn’t read today’s changes.";

fn change(r: &Receipt) -> Option<Row> {
    // A spent grant or an unasked attempt is recorded before the app replies.
    // Even a refusal can therefore have state Done. The app attaches the object
    // later, sometimes to that same grant. Keep sends and reversals as history.
    if r.state == State::Done && super::object_app(r).is_none() {
        return None;
    }
    let mut row = row_of(r, &record(r)?);
    // A send has its own wording. Do not expose its recipients or suggest it can be recalled.
    if r.state == State::Sent || receipts::is_send(&r.app, &r.action) {
        let (what, app) = match r.action.as_str() {
            "send_chat_message" => ("Sent a chat message", "Chat"),
            "push_to_google" => ("Sent an event to Google Calendar", "Calendar"),
            "send_mail" => ("Sent an email", "Mail"),
            _ => ("Sent from this computer", ""),
        };
        row.sentence = what.into();
        row.app = app.into();
        row.can_take_back = false;
        row.can_open = false;
        row.object_app.clear();
    } else if r.source == "prepared" {
        row.app = "Prepared a folder".into();
    }
    Some(row)
}

fn today(mut receipts: Vec<Receipt>, now: u64) -> Vec<Row> {
    // Reverse first so that ties within a second show the last write first.
    receipts.reverse();
    receipts.sort_by_key(|r| std::cmp::Reverse(r.unix));
    receipts
        .iter()
        .filter(|r| r.unix <= now)
        .filter_map(change)
        .collect()
}

fn in_ink(row: &Row) -> bool {
    row.state == "done" && !row.object_app.is_empty()
}

/// Hold shows only live objects. Account for the rest of Changes before truncating
/// the fan, including a day consisting entirely of sends and reversals.
fn hold_summary(total: usize, made: usize) -> String {
    match (total, made) {
        (0, _) => "No changes today".into(),
        (1, 0) => "1 change today · None active".into(),
        (n, active) if n != active => format!("{n} changes today · {active} active"),
        _ => String::new(), // The usual “Made today” label and count.
    }
}

pub(super) fn wire(ui: &App) {
    let weak = ui.as_weak();
    let generation = Arc::new(AtomicU64::new(0));
    ui.global::<DockRecord>().on_read(move |show| {
        let Some(ui) = weak.upgrade() else { return };
        let view = ui.global::<DockRecord>();
        // A release, dismissal or new request invalidates any earlier result.
        let generation = generation.clone();
        let request = generation.fetch_add(1, Ordering::Relaxed) + 1;
        view.set_recent(ModelRc::default());
        view.set_made(0);
        let panel = ui.get_changes_open();
        if !show || crate::attention::describe_gated() {
            view.set_rows(ModelRc::default());
            view.set_status(UNAVAILABLE.into());
            return;
        }
        // Leave the list in place while a reversal refreshes it, so the panel
        // does not shrink to its empty height and lose the scroll position.
        view.set_status("Reading today’s changes…".into());
        let weak = ui.as_weak();
        let spawned = std::thread::Builder::new()
            .name("yos-dock-changes".into())
            .spawn(move || {
                let since = crate::control_receipts::day_start();
                let (mut rows, status) = match receipts::checked_since(since) {
                    Checked::Read(all) => (today(all, crate::mind_mode::unix_now()), ""),
                    Checked::Absent => (Vec::new(), ""),
                    Checked::Unreadable => (Vec::new(), UNAVAILABLE),
                };
                let made = rows.iter().filter(|r| in_ink(r)).count();
                let status = if !panel && status.is_empty() {
                    hold_summary(rows.len(), made)
                } else {
                    status.to_owned()
                };
                if !panel {
                    rows.retain(in_ink);
                    rows.truncate(3);
                }
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    if generation.load(Ordering::Relaxed) != request
                        || crate::attention::describe_gated()
                    {
                        return;
                    }
                    let view = ui.global::<DockRecord>();
                    let data = ModelRc::new(VecModel::from(
                        rows.iter().map(|r| block(r).deed).collect::<Vec<_>>(),
                    ));
                    view.set_status(status.into());
                    view.set_made(made as i32);
                    if panel {
                        view.set_rows(data);
                    } else {
                        view.set_recent(data);
                    }
                });
            });
        if spawned.is_err() {
            view.set_rows(ModelRc::default());
            view.set_status(UNAVAILABLE.into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipts::{Object, TakeBack};

    fn note(id: &str, state: State) -> Receipt {
        let mut r = Receipt::for_test(id, "notes", "new_note", state);
        r.object = Some(Object {
            kind: "note".into(),
            id: id.into(),
            label: "Garden".into(),
        });
        r.take_back = Some(TakeBack::for_test("notes", "delete", serde_json::json!({})));
        r
    }

    #[test]
    fn only_current_named_objects_get_ink_and_a_reversal_keeps_its_record() {
        let mut unconfirmed = note("unknown", State::Done);
        unconfirmed.object = None;
        unconfirmed.take_back = None;
        let rows = today(
            vec![
                note("gone", State::Gone),
                note("here", State::Done),
                note("back", State::TakenBack),
                unconfirmed,
            ],
            300,
        );
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["back", "here"]
        );
        assert_eq!(rows.iter().filter(|r| in_ink(r)).count(), 1);
        assert!(in_ink(&rows[1]) && rows[1].can_open && rows[1].can_take_back);
        assert!(!rows[0].can_open && !rows[0].can_take_back && !rows[0].taken_back_at.is_empty());
    }

    #[test]
    fn a_grant_and_a_refused_present_make_nothing_on_either_surface() {
        let mut approval = Receipt::for_test("a", "shell", "use_harness", State::Done);
        approval.source = "grant".into();
        let mut refused = Receipt::for_test("b", "notes", "present", State::Done);
        refused.source = "grant".into();
        let rows = today(vec![approval, refused], 300);
        assert!(rows.is_empty());
        assert_eq!(hold_summary(rows.len(), 0), "No changes today");
    }

    #[test]
    fn a_grant_becomes_a_change_only_when_the_app_attaches_the_object() {
        let mut r = note("joined", State::Done);
        r.source = "grant".into();
        r.object.as_mut().unwrap().id = " ".into();
        assert!(change(&r).is_none());
        r.object.as_mut().unwrap().id = "n1".into();
        let row = change(&r).unwrap();
        assert!(in_ink(&row) && row.can_take_back);
    }

    #[test]
    fn history_is_counted_even_when_there_is_nothing_to_highlight() {
        let sent = Receipt::for_test("mail", "shell", "send_mail", State::Sent);
        let rows = today(vec![sent, note("undone", State::TakenBack)], 300);
        assert_eq!(rows.len(), 2);
        let made = rows.iter().filter(|r| in_ink(r)).count();
        assert_eq!(hold_summary(rows.len(), made), "2 changes today · 0 active");
        assert_eq!(hold_summary(1, 0), "1 change today · None active");
        assert_eq!(hold_summary(3, 1), "3 changes today · 1 active");
        assert!(hold_summary(4, 4).is_empty());
    }

    #[test]
    fn sends_never_offer_undo_or_name_recipients() {
        let mut sent = note("mail", State::Sent);
        sent.app = "shell".into();
        sent.action = "send_mail".into();
        sent.recipients.push("hidden".into());
        let row = change(&sent).unwrap();
        assert_eq!(row.sentence, "Sent an email");
        assert_eq!(row.state, "sent");
        assert!(!row.can_take_back && !row.can_open && !in_ink(&row));
    }

    #[test]
    fn newest_first_with_no_future_items() {
        let mut recent = note("recent", State::Done);
        recent.unix = 101;
        let mut future = note("future", State::Done);
        future.unix = 104;
        let rows = today(vec![recent, future, note("older", State::Done)], 102);
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["recent", "older"]
        );
    }
}
