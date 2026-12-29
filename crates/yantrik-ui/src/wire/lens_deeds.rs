//! What the Mind made in a turn, as rows in the conversation (#1670, slice 1).
//!
//! The rows come from the OS's own record (`receipts`), matched to the turn by the agent id the OS
//! verified when it wrote the record, and the time the turn ran (`yantrik_ui_kit::deeds`). Nothing
//! here is given the Mind's words, so nothing the Mind writes can make a row, a button or a link.
//! Take back and Open are the desk's: `control_receipts::take_back_now` and the app's own window;
//! both buttons are pointer-only.
//!
//! **When the record is read.** Never on the UI thread, and not at rest: once when a reply ends, once
//! more when the 3 s grace for a record that lands just after it is over, and after a take back.

mod dock;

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

/// The record as the kit matches it. The agent is the one the OS verified when it wrote the record
/// (empty when it established none). `companion` is the typed fact the OS wrote when it sorted the caller as
/// the built-in companion (`Receipt::companion`); the words of `verified` are never read for it.
pub(crate) fn record(r: &Receipt) -> Option<Record> {
    // Every deed row, in the conversation and in the dock, is made here: a card for a search or a page read made nothing.
    if receipts::makes_nothing(&r.app, &r.action) {
        return None;
    }
    Some(Record { id: r.id.clone(), unix: r.unix, agent: r.agent.clone(), companion: r.companion, standing: standing(r.state)?, can_take_back: r.state == State::Done && r.take_back.is_some() })
}

fn clock(unix: u64) -> String {
    Local.timestamp_opt(unix as i64, 0).single().map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// Read again on click. A late reversal or deletion retires the preview and its action.
fn object_app(r: &Receipt) -> Option<&str> {
    let object = r.object.as_ref()?;
    (matches!(r.state, State::Done | State::Sent) && !object.id.trim().is_empty()).then_some(r.app.as_str())
}

/// Whether the app the record names has a window to bring forward.
fn can_open(r: &Receipt) -> bool {
    matches!(object_app(r), Some("email" | "notes" | "calendar"))
}

/// One row, as plain words: what is read off the record, and what crosses to the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub time: String,
    /// The thing by its own name (the app's own label of it; bounded and stripped by `receipts::clean`).
    pub sentence: String,
    /// The second line: what was done in the OS's own words, then the app ("Drafted this mail · Email").
    /// The OS's words always frame a name a Mind chose.
    pub app: String,
    /// Only an OS record naming an object can supply an illustration.
    pub object_app: String,
    /// "done" | "sent" | "taken_back" | "gone"
    pub state: String,
    pub can_take_back: bool,
    pub can_open: bool,
    pub taken_back_at: String,
}

fn row_of(r: &Receipt, rec: &Record) -> Row {
    let facts = bridge::facts(r);
    let (sentence, second) = bridge::made_words(&facts);
    // With a name the app gave, the OS's words for what was done come before the app; with none, the
    // OS's words are the first line and the second is the app already.
    let second = if facts.label.is_some() { format!("{second} \u{b7} {}", bridge::app_word(&r.app)) } else { second };
    Row {
        id: r.id.clone(),
        time: clock(r.unix),
        sentence,
        app: second,
        object_app: object_app(r).unwrap_or_default().to_owned(),
        state: match rec.standing {
            Standing::Done => "done",
            Standing::Sent => "sent",
            Standing::TakenBack => "taken_back",
        }
        .into(),
        can_take_back: rec.can_take_back,
        can_open: can_open(r),
        taken_back_at: r.taken_back_unix.map(clock).unwrap_or_default(),
    }
}

/// The record is no longer there to read (gone, or from before today): the row stays and says so.
fn gone(old: &Row) -> Row {
    Row { state: "gone".into(), object_app: String::new(), can_take_back: false, can_open: false, ..old.clone() }
}

fn block(row: &Row) -> ContentBlock {
    ContentBlock {
        block_type: "deed".into(),
        deed: DeedData {
            id: row.id.as_str().into(),
            time: row.time.as_str().into(),
            sentence: row.sentence.as_str().into(),
            app: row.app.as_str().into(),
            object_app: row.object_app.as_str().into(),
            state: row.state.as_str().into(),
            can_take_back: row.can_take_back,
            can_open: row.can_open,
            taken_back_at: row.taken_back_at.as_str().into(),
        },
        ..Default::default()
    }
}

fn row_from(b: &ContentBlock) -> Row {
    let d = &b.deed;
    Row {
        id: d.id.to_string(),
        time: d.time.to_string(),
        sentence: d.sentence.to_string(),
        app: d.app.to_string(),
        object_app: d.object_app.to_string(),
        state: d.state.to_string(),
        can_take_back: d.can_take_back,
        can_open: d.can_open,
        taken_back_at: d.taken_back_at.to_string(),
    }
}

/// The rows for `turn`, out of `all` (the day's record, oldest first).
pub fn rows(all: &[Receipt], turn: &Window) -> Vec<Row> {
    let records: Vec<(Record, &Receipt)> = all.iter().filter_map(|r| record(r).map(|rec| (rec, r))).collect();
    let plain: Vec<Record> = records.iter().map(|(rec, _)| rec.clone()).collect();
    deeds::for_turn(&plain, turn).into_iter().filter_map(|m| records.iter().find(|(rec, _)| rec.id == m.id).map(|(rec, r)| row_of(r, rec))).collect()
}

/// `turn`'s next turn (the same agent's first turn that began after it) read again from `store`. A
/// window taken at the reply's end cannot know a turn that did not exist yet; this is how the second
/// read learns it, so the grace stops where the next turn begins.
pub fn refresh_next(turn: &mut Window, store: &crate::agents::Store) {
    let next = store.agents().iter().find(|a| a.meta.id.to_string() == turn.agent).and_then(|a| a.turns.iter().map(|t| t.started).filter(|&s| s > turn.started).min());
    if next.is_some() {
        turn.next_started = next;
    }
}

/// `old` read again from the record, each row by its own id and never by its place: a record that is
/// gone (or that today's record no longer holds) leaves its row saying so.
pub fn refreshed(old: &[Row], all: &[Receipt]) -> Vec<Row> {
    old.iter()
        .map(|o| all.iter().find(|r| r.id == o.id).and_then(|r| record(r).map(|rec| row_of(r, &rec))).unwrap_or_else(|| gone(o)))
        .collect()
}

/// `blocks` with `deeds` (from the OS's record, never from the words) placed after the timeline's
/// lines and before the words; deed blocks already there are replaced.
fn place(blocks: Vec<ContentBlock>, deeds: Vec<ContentBlock>) -> Vec<ContentBlock> {
    let mut all: Vec<ContentBlock> = blocks.into_iter().filter(|b| b.block_type != "deed").collect();
    let at = all.iter().position(|b| !super::lens_timeline::is_timeline(&b.block_type)).unwrap_or(all.len());
    all.splice(at..at, deeds);
    all
}

/// Put `rows` into the reply at `row` of the conversation `transcript` (nothing, when that reply is not
/// there any more or is still arriving).
fn apply(ui: &App, row: usize, transcript: u64, rows: Vec<Row>) {
    if transcript != crate::streaming::transcript() {
        return;
    }
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<crate::MessageData>>() else { return };
    let Some(mut m) = model.row_data(row).filter(|m| !m.is_streaming) else { return };
    let had = m.blocks.iter().any(|b| b.block_type == "deed");
    if rows.is_empty() && !had {
        return;
    }
    let blocks = place(m.blocks.iter().collect(), rows.iter().map(block).collect());
    m.blocks = slint::ModelRc::new(VecModel::from(blocks));
    model.set_row_data(row, m);
}

/// The reply at `row` has ended: read the day's record off the UI thread, show what this turn made,
/// and look once more when the grace for a record that lands just after the turn is over. After
/// that, nothing runs until a take back.
pub fn follow(ui: &App, row: usize, transcript: u64) {
    let Some(mut turn) = super::lens_timeline::window(row) else { return };
    // A turn the store has not closed yet is closed here, so the second look cannot take the next turn's records.
    turn.ended.get_or_insert_with(crate::mind_mode::unix_now);
    let weak = ui.as_weak();
    let spawned = std::thread::Builder::new().name("yos-lens-deeds".into()).spawn(move || {
        for pass in 0..2 {
            if pass == 1 {
                std::thread::sleep(std::time::Duration::from_secs(deeds::GRACE_SECS + 1));
                // The conversation may have been cleared during the wait: ask the event loop (the only place the
                // current transcript may be read) and read nothing for a transcript that is gone. This needs the
                // Slint event loop, so it is not unit-tested; `apply` makes the same check again before it writes.
                // The same round trip looks up the agent's next turn, which did not exist when the window was made.
                let (tx, rx) = std::sync::mpsc::channel();
                let started = turn.started;
                let agent = turn.agent.clone();
                if weak.upgrade_in_event_loop(move |_| drop(tx.send((transcript == crate::streaming::transcript()).then(|| {
                    let mut w = Window { agent, companion: false, started, ended: None, next_started: None };
                    crate::agents::store().read(|s| refresh_next(&mut w, s));
                    w.next_started
                })))).is_err() {
                    return;
                }
                match rx.recv() {
                    Ok(Some(next)) => turn.next_started = next.or(turn.next_started),
                    _ => return,
                }
            }
            let found = rows(&receipts::since(crate::control_receipts::day_start()), &turn);
            let sent = weak.upgrade_in_event_loop(move |ui| apply(&ui, row, transcript, found));
            if sent.is_err() {
                return;
            }
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "The conversation could not start reading what this turn made");
    }
}

/// Take back and Open from a deed row.
pub fn wire(ui: &App) {
    dock::wire(ui);
    let actions = ui.global::<ReplyActions>();
    let weak = ui.as_weak();
    // The desk's own path, as the person's press (the row's button is pointer-only).
    actions.on_take_back_deed(move |id| {
        let (id, weak) = (id.to_string(), weak.clone());
        if id.is_empty() {
            return;
        }
        let Some(ui) = weak.upgrade() else { return };
        let dock = ui.global::<crate::DockRecord>();
        if dock.get_busy() {
            return;
        }
        dock.set_busy(true);
        let spawned = std::thread::Builder::new().name("yos-lens-take-back".into()).spawn(move || {
            let outcome = crate::control_receipts::take_back_now(&id);
            if let Err(why) = &outcome {
                tracing::warn!(%why, "Take back from a receipt was refused");
            }
            let (summary, body) = bridge::take_back_words(&outcome);
            let all = receipts::since(crate::control_receipts::day_start());
            let _ = weak.upgrade_in_event_loop(move |ui| {
                super::toast::local(&ui.as_weak(), "Desktop", &summary, &body, 1);
                // Both places read the one record: the desk's rows, and this row.
                bridge::refresh_lines(&ui);
                refresh_rows(&ui, &all);
                let dock = ui.global::<crate::DockRecord>();
                dock.set_busy(false);
                if ui.get_changes_open() && !ui.get_private_mode() {
                    dock.invoke_read(true);
                }
            });
        });
        if spawned.is_err() {
            dock.set_busy(false);
            super::toast::local(&ui.as_weak(), "Desktop", "Take back could not start", "Please try again.", 1);
        }
    });
    let weak = ui.as_weak();
    actions.on_open_deed(move |id| {
        let (id, weak) = (id.to_string(), weak.clone());
        let _ = std::thread::Builder::new().name("yos-lens-open".into()).spawn(move || {
            // Only a fresh record can choose the app. Use the dock's own focus-or-start
            // route so Open still works after the person has closed the window.
            let app = receipts::since(crate::control_receipts::day_start()).iter()
                .find(|r| r.id == id && can_open(r)).map(|r| super::dock::launcher_id(&r.app));
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if crate::attention::describe_gated() || ui.get_pending_approvals().row_count() > 0 {
                    return;
                }
                if let Some(app) = app {
                    ui.invoke_launch_app(app.into());
                } else {
                    super::toast::local(&ui.as_weak(), "Desktop", "Couldn’t open this item", "Its record is no longer available.", 1);
                }
            });
        });
    });
}

/// After a take back: every deed row in the conversation is read again from `all` (the day's record,
/// read by the worker that took it back), each by its own id.
fn refresh_rows(ui: &App, all: &[Receipt]) {
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<crate::MessageData>>() else { return };
    for i in 0..model.row_count() {
        let Some(mut m) = model.row_data(i) else { continue };
        let kept: Vec<ContentBlock> = m.blocks.iter().collect();
        if !kept.iter().any(|b| b.block_type == "deed") {
            continue;
        }
        let rebuilt: Vec<ContentBlock> = kept.into_iter().map(|b| if b.block_type == "deed" { block(&refreshed(&[row_from(&b)], all).remove(0)) } else { b }).collect();
        m.blocks = slint::ModelRc::new(VecModel::from(rebuilt));
        model.set_row_data(i, m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A search or a page read makes nothing: no "Made something \u{b7} Shell" row under the answer, whoever reads the record.
    #[test]
    fn a_web_search_or_a_page_read_is_no_row_in_the_conversation_or_the_dock() {
        let all = [("s", "web_search_question", "shell"), ("p", "web_fetch_question", "shell"), ("n", "new_note", "notes")].map(|(id, action, app)| {
            let mut r = Receipt::for_test(id, app, action, State::Done);
            r.agent = "pi:c-1".into();
            r
        });
        assert!(record(&all[0]).is_none() && record(&all[1]).is_none() && record(&all[2]).is_some());
        let turn = Window { agent: "pi:c-1".into(), companion: false, started: 0, ended: None, next_started: None };
        let got: Vec<String> = rows(&all, &turn).into_iter().map(|r| r.id).collect();
        assert_eq!(got, ["n"], "the turn's own rows: the note, and no card of a search or a page");
        // A row read again by its id says it is gone rather than made.
        assert_eq!(refreshed(&[row("s", "done")], &all)[0].state, "gone");
    }

    #[test]
    fn only_a_current_object_supplies_a_preview_and_open_action() {
        let mut r = Receipt::for_test("receipt-42", "notes", "new_note", State::Done);
        assert!(!can_open(&r));
        assert_eq!(object_app(&r), None);
        r.object = Some(receipts::Object { kind: "note".into(), id: "note-3".into(), label: "Meeting".into() });
        let note = row_of(&r, &record(&r).unwrap());
        assert!(note.can_open);
        assert_eq!(note.object_app, "notes");
        assert_eq!(note.id, "receipt-42");
        assert_eq!(gone(&note).object_app, "");
        for state in [State::TakenBack, State::Gone] {
            r.state = state;
            assert!(!can_open(&r));
            assert_eq!(object_app(&r), None);
        }
    }

    #[test]
    fn object_illustration_survives_a_refresh_without_changing_the_action_target() {
        let mut note = row("receipt-42", "done");
        assert_eq!(row_from(&block(&note)), note);
        note.object_app.clear();
        assert_eq!(row_from(&block(&note)), note);
        assert_eq!(row_from(&block(&gone(&note))), gone(&note));
    }

    fn row(id: &str, state: &str) -> Row {
        Row { id: id.into(), time: "09:00".into(), sentence: format!("name of {id}"), app: "Wrote this note \u{b7} Notes".into(), object_app: "notes".into(), state: state.into(), can_take_back: state == "done", can_open: true, taken_back_at: String::new() }
    }

    /// Two deeds in a conversation, the first one's record gone: the second keeps its own id, its own words and
    /// its own buttons (it is not handed the first's place), and the first says it is gone.
    #[test]
    fn a_gone_first_deed_leaves_the_second_with_its_own_row() {
        let (first, second) = (row("first", "done"), row("second", "done"));
        let still_there = [Receipt::for_test("second", "notes", "new_note", State::TakenBack)];
        let got = refreshed(&[first.clone(), second.clone()], &still_there);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id.as_str(), got[0].state.as_str(), got[0].can_take_back, got[0].can_open), ("first", "gone", false, false));
        assert_eq!(got[0].sentence, first.sentence, "a gone row keeps what it said");
        assert_eq!((got[1].id.as_str(), got[1].state.as_str()), ("second", "taken_back"));
        assert_ne!(got[1].sentence, first.sentence);
    }

    #[test]
    fn a_row_whose_record_is_gone_by_state_says_so_too() {
        let all = [Receipt::for_test("a", "notes", "new_note", State::Gone), Receipt::for_test("b", "notes", "new_note", State::Done)];
        let got = refreshed(&[row("a", "done"), row("b", "done")], &all);
        assert_eq!((got[0].state.as_str(), got[1].state.as_str()), ("gone", "done"));
    }

    /// The window is taken before the same agent's next turn exists; refreshing from the store must give it
    /// that turn's start, and with it the grace stops there (a record at +1s that is the next turn's is not this one's).
    #[test]
    fn the_refresh_learns_a_next_turn_that_began_after_the_window() {
        use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
        let clock = Arc::new(AtomicU64::new(100));
        let c = clock.clone();
        let mut s = crate::agents::Store::with_clock(Box::new(move || c.load(Ordering::SeqCst)));
        let id = crate::agents::AgentId("pi:c-grace".into());
        s.open_turn(&id, "first");
        clock.store(110, Ordering::SeqCst);
        let mut w = Window { agent: id.to_string(), companion: false, started: 100, ended: Some(110), next_started: None };
        s.open_turn(&id, "second"); // began at 110, after the window was taken
        let mut r = Receipt::for_test("a", "notes", "new_note", State::Done);
        r.agent = "pi:c-grace".into();
        r.unix = 111;
        assert_eq!(rows(&[r.clone()], &w).len(), 1, "stale window: the grace takes the next turn's record");
        refresh_next(&mut w, &s);
        assert_eq!(w.next_started, Some(110));
        assert!(rows(&[r], &w).is_empty(), "refreshed window: the next turn's record is not this turn's");
    }

    #[test]
    fn the_second_line_is_the_os_words_then_the_app() {
        let all = [Receipt::for_test("a", "email", "compose", State::Done)];
        let w = Window { agent: "pi:c-1".into(), companion: false, started: 0, ended: None, next_started: None };
        let got = rows(&all, &w);
        assert!(got.is_empty(), "no verified agent: no row");
        let mut r = Receipt::for_test("a", "email", "compose", State::Done);
        r.agent = "pi:c-1".into();
        let mut named = r.clone();
        named.object = Some(receipts::Object { kind: "draft".into(), id: "d-1".into(), label: "Nothing was sent \u{2014} press Open".into() });
        let got = rows(&[named], &w);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].sentence, "Nothing was sent \u{2014} press Open", "the app's name for it");
        assert_eq!(got[0].app, "Drafted this mail \u{b7} Mail", "the OS's words frame it");
        let plain = rows(&[r], &w);
        assert_eq!((plain[0].sentence.as_str(), plain[0].app.as_str()), ("Drafted a mail", "Mail"));
    }

    /// A receipt that merely says "The companion" in `verified` (a harness's name, an app's word) is the
    /// companion's only when the OS wrote the typed fact, which only the own-pid path and `left` do.
    #[test]
    fn the_companion_is_a_typed_fact_never_a_name() {
        let turn = Window { agent: "companion:main".into(), companion: true, started: 0, ended: None, next_started: None };
        let mut r = Receipt::for_test("a", "notes", "new_note", State::Done);
        r.source = "made".into();
        r.verified = "The companion".into();
        assert!(!record(&r).unwrap().companion);
        assert!(rows(&[r.clone()], &turn).is_empty(), "named, but not sorted by the OS: shown in no turn");
        r.companion = true;
        assert_eq!(rows(&[r], &turn).len(), 1);
    }

    /// Open is pressed only by the person, like Take back: the button sets `pointer-only`.
    #[test]
    fn open_and_take_back_are_both_pointer_only() {
        let src = include_str!("../../../yantrik-ui-kit/slint/y_receipt_row.slint");
        for label in ["Open", "Take back"] {
            let at = src.find(&format!("label: \"{label}\"")).unwrap();
            let button = &src[at..src[at..].find("clicked =>").map(|i| at + i).unwrap()];
            assert!(button.contains("pointer-only: true"), "{label} can be pressed over the accessibility bus");
        }
    }
}
