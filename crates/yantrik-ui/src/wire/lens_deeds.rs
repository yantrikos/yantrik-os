//! What the Mind made in a turn, as rows in the conversation (#1670, slice 1).
//!
//! The rows come from the OS's own record (`receipts`), matched to the turn by the agent that made
//! them and the time the turn ran (`yantrik_ui_kit::deeds`). Nothing here is given the Mind's
//! words, so nothing the Mind writes can make a row, a button or a link. Take back and Open are the
//! desk's: `control_receipts::take_back_now` and the app's own window.

use chrono::{Local, TimeZone};
use slint::{ComponentHandle, Model, VecModel};
use yantrik_ui_kit::deeds::{self, Record, Standing, Window};

use crate::receipts::{self, Receipt, State};
use crate::{App, ContentBlock, DeedData, ReplyActions};

use super::bridge;

fn standing(s: State) -> Option<Standing> {
    match s {
        State::Done => Some(Standing::Done),
        State::Sent => Some(Standing::Sent),
        State::TakenBack => Some(Standing::TakenBack),
        // Nothing is left of it to show or to take back.
        State::Gone => None,
    }
}

fn record(r: &Receipt) -> Option<Record> {
    Some(Record { id: r.id.clone(), unix: r.unix, maker: r.verified.clone(), standing: standing(r.state)?, can_take_back: r.state == State::Done && r.take_back.is_some() })
}

fn clock(unix: u64) -> String {
    Local.timestamp_opt(unix as i64, 0).single().map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// Whether the app the record names has a window to bring forward.
fn can_open(r: &Receipt) -> bool {
    r.object.is_some() && matches!(r.app.as_str(), "email" | "notes" | "calendar")
}

fn block(r: &Receipt, rec: &Record) -> ContentBlock {
    let facts = bridge::facts(r);
    let (sentence, _) = bridge::made_words(&facts);
    ContentBlock {
        block_type: "deed".into(),
        deed: DeedData {
            id: r.id.as_str().into(),
            time: clock(r.unix).into(),
            sentence: sentence.into(),
            app: bridge::app_word(&r.app).into(),
            state: match rec.standing {
                Standing::Done => "done",
                Standing::Sent => "sent",
                Standing::TakenBack => "taken_back",
            }
            .into(),
            can_take_back: rec.can_take_back,
            can_open: can_open(r) && rec.standing != Standing::TakenBack,
            taken_back_at: r.taken_back_unix.map(clock).unwrap_or_default().into(),
        },
        ..Default::default()
    }
}

/// The rows for `turn`, out of `all` (the record, oldest first).
pub fn rows(all: &[Receipt], turn: &Window) -> Vec<ContentBlock> {
    let records: Vec<(Record, &Receipt)> = all.iter().filter_map(|r| record(r).map(|rec| (rec, r))).collect();
    let plain: Vec<Record> = records.iter().map(|(rec, _)| rec.clone()).collect();
    deeds::for_turn(&plain, turn)
        .into_iter()
        .filter_map(|m| records.iter().find(|(rec, _)| rec.id == m.id).map(|(rec, r)| block(r, rec)))
        .collect()
}

/// The rows of the turn the Lens followed into the reply at `row`: none when it followed none.
pub fn for_reply(row: usize) -> Vec<ContentBlock> {
    let Some(turn) = super::lens_timeline::window(row) else { return Vec::new() };
    rows(&receipts::since(turn.started), &turn)
}

/// Take back and Open from a deed row.
pub fn wire(ui: &App) {
    let actions = ui.global::<ReplyActions>();
    let weak = ui.as_weak();
    // The desk's own path, as the person's press (the row's button is pointer-only).
    actions.on_take_back_deed(move |id| {
        let (id, weak) = (id.to_string(), weak.clone());
        if id.is_empty() {
            return;
        }
        let _ = std::thread::Builder::new().name("yos-lens-take-back".into()).spawn(move || {
            let outcome = crate::control_receipts::take_back_now(&id);
            if let Err(why) = &outcome {
                tracing::warn!(%why, "Take back from the conversation was refused");
            }
            let (summary, body) = bridge::take_back_words(&outcome);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                super::toast::local(&ui.as_weak(), "Desktop", &summary, &body, 1);
                // Both places read the one record: the desk's rows, and this row.
                bridge::refresh_lines(&ui);
                refresh_rows(&ui);
            });
        });
    });
    actions.on_open_deed(|id| {
        let id = id.to_string();
        let _ = std::thread::Builder::new().name("yos-lens-open".into()).spawn(move || {
            let Some(r) = receipts::since(crate::control_receipts::day_start()).into_iter().find(|r| r.id == id) else { return };
            if can_open(&r) && !crate::windows::present_app(&super::dock::launcher_id(&r.app)) {
                tracing::warn!(app = %r.app, "Open from the conversation found no window to bring forward");
            }
        });
    });
}

/// After a take back: every deed row in the conversation is built again from the record.
fn refresh_rows(ui: &App) {
    let all = receipts::since(crate::control_receipts::day_start());
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<crate::MessageData>>() else { return };
    for i in 0..model.row_count() {
        let Some(mut m) = model.row_data(i) else { continue };
        let kept: Vec<ContentBlock> = m.blocks.iter().collect();
        if !kept.iter().any(|b| b.block_type == "deed") {
            continue;
        }
        let ids: Vec<String> = kept.iter().filter(|b| b.block_type == "deed").map(|b| b.deed.id.to_string()).collect();
        let fresh: Vec<ContentBlock> = ids
            .iter()
            .filter_map(|id| all.iter().find(|r| &r.id == id))
            .filter_map(|r| record(r).map(|rec| block(r, &rec)))
            .collect();
        let mut again = fresh.into_iter();
        let rebuilt: Vec<ContentBlock> = kept.into_iter().map(|b| if b.block_type == "deed" { again.next().unwrap_or(b) } else { b }).collect();
        m.blocks = slint::ModelRc::new(slint::VecModel::from(rebuilt));
        model.set_row_data(i, m);
    }
}
