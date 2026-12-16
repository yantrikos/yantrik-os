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
            ["unknown", "back", "here"]
        );
        assert_eq!(rows.iter().filter(|r| in_ink(r)).count(), 1);
        assert!(in_ink(&rows[2]) && rows[2].can_open && rows[2].can_take_back);
        assert!(!rows[1].can_open && !rows[1].can_take_back && !rows[1].taken_back_at.is_empty());
        assert!(!rows[0].can_open && !rows[0].can_take_back);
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
