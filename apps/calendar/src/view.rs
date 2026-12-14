//! The window: its callbacks bound to commands, and the model drawn for the parts that changed.
//! The only code that touches Slint.

use slint::{Model as _, ModelRc, SharedString, VecModel};
use yantrik_app::app::Changed;
use yantrik_app::cx::Cx;
use yantrik_app::rail::{self, Proposal, RailView as _};

use crate::command::Command;
use crate::events::{self, CalEvent};
use crate::model::*;
use crate::views::{self, WeekStart};
use crate::{AgentProposal, Calendar, CalendarApp, CalendarDay, CalendarDayLine, CalendarTimeEvent, DayAhead, DayRow};

pub fn wire(cx: &Cx<Calendar>) {
    let ui = cx.ui();
    ui.on_prev_month(cx.cmd(|| Command::PrevMonth));
    ui.on_next_month(cx.cmd(|| Command::NextMonth));
    ui.on_day_clicked(cx.cmd1(Command::DayClicked));
    // The screen sets `view-mode` itself and then says so; the model follows.
    ui.on_switch_view(cx.cmd1(Command::SwitchView));
    ui.on_today_pressed(cx.cmd(|| Command::Today));
    ui.on_add_event(cx.cmd(|| Command::OpenForm));
    ui.on_cal_use_template(cx.cmd2(|title: SharedString, minutes: i32| Command::UseTemplate {
        title: title.to_string(),
        minutes,
    }));
    let save = cx.clone();
    ui.on_save_event(move |title, date, time, notes| {
        save.run(Command::SaveForm {
            title: title.to_string(),
            date: date.to_string(),
            time: time.to_string(),
            notes: notes.to_string(),
        })
    });
    ui.on_cancel_event_form(cx.cmd(|| Command::CancelForm));
    ui.on_delete_event(cx.cmd1(Command::DeleteRow));
    ui.on_dismiss_notice(cx.cmd(|| Command::DismissNotice));
    ui.on_open_notice_event(cx.cmd(|| Command::OpenNoticeEvent));
    drop(ui);
    // The rail's suggestions and the card's buttons.
    rail::wire(cx);
    // `describe` hands a read it had to make back through this (`follow.rs`).
    cx.run(Command::Attach(Inbox(cx.post())));
}

/// Whether a command named `part`. The parts that write the window's in-out properties are drawn
/// only then, never on a redraw of everything (see `model::PART_FORM_FIELDS`).
fn named(changed: &Changed, part: &str) -> bool {
    matches!(changed, Changed::Parts(parts) if parts.contains(&part))
}

pub fn render(ui: &CalendarApp, m: &Model, changed: &Changed) {
    if changed.has(PART_CALENDAR) {
        calendar(ui, m);
    }
    if changed.has(PART_CALENDAR) || changed.has(PART_CLOCK) {
        // The ledger and the hour the grids open on follow the minute: "now" is a row in one and
        // the earliest thing in the other. One timer drives them, the one the clock already has.
        day_column(ui, m);
        ui.set_open_hour(m.open_hour);
        ui.set_current_hour(chrono::Timelike::hour(&m.now) as i32);
        ui.set_current_minute(chrono::Timelike::minute(&m.now) as i32);
        // The offset is all `chrono::Local` carries -- there is no zone database in this
        // dependency set -- so the strip says the offset and no more.
        ui.set_cal_timezone_display(views::timezone_label(m.utc_offset).into());
    }
    if changed.has(PART_NOTICE) {
        ui.set_notice(m.notice.text.as_str().into());
        ui.set_notice_event(m.notice.event.as_str().into());
    }
    if changed.has(PART_FORM) {
        ui.set_show_event_form(m.form.open);
    }
    if named(changed, PART_FORM_FIELDS) {
        ui.set_event_date(m.form.date.as_str().into());
        ui.set_event_time(m.form.time.as_str().into());
        ui.set_event_title(m.form.title.as_str().into());
        ui.set_event_notes(m.form.notes.as_str().into());
    }
    if changed.has(PART_AI) || changed.has(rail::PART) {
        ui.render_rail(&m.rail);
        // The header's own card, when the rail could not ask and has none of its own up.
        if m.rail.proposal().is_none() {
            if let Some(card) = &m.ai.card {
                ui.set_proposal(proposal(card));
                ui.set_proposal_working(m.ai.asking);
            }
        }
    }
}

/// Everything drawn from where the window is and the events in hand.
fn calendar(ui: &CalendarApp, m: &Model) {
    // The day the window last saw as today, not a fresh read of the clock: the marker and the
    // window's idea of today are one value, so they cannot disagree about which day it is.
    let today_day = events::today_in(m.year, m.month, m.today.date());
    ui.set_month_title(m.month_title().into());
    ui.set_days(rows(month_grid(m.year, m.month, &m.events, today_day, m.week_start)));
    ui.set_week_starts_monday(m.week_start == WeekStart::Monday);
    ui.set_selected_day(m.selected_day);
    ui.set_view_mode(m.view.index());

    // The same events, placed on the hour grids. `views` decides where each one goes; this side
    // only turns the answer into Slint rows.
    let source = events::source_events(&m.events);
    let selected = m.selected_date();
    let week = views::week_view(&source, selected, m.week_start);
    let labels: Vec<SharedString> = week.labels.iter().map(|l| SharedString::from(l.as_str())).collect();
    ui.set_week_day_labels(rows(labels));
    // "Now" belongs to today: the week grid draws it in today's column, the day grid on today.
    let today = m.today.date();
    ui.set_week_today_column(views::today_column(week.start, today));
    ui.set_day_is_today(selected == today);
    ui.set_week_events(rows(time_events(&week.events)));
    let day = views::day_view(&source, selected);
    ui.set_day_events(rows(time_events(&day.events)));
    ui.set_day_view_title(day.title.into());
}

fn rows<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

/// The month grid's cells, as the screen draws them: the day's events by name in a roomy cell.
pub fn month_grid(
    year: i32,
    month: u32,
    events: &[CalEvent],
    today_day: Option<u32>,
    week_start: WeekStart,
) -> Vec<CalendarDay> {
    events::month_cells(year, month, events, today_day, week_start)
        .into_iter()
        .map(|c| {
            // A day spilling in from a neighbouring month is not read: its count is not either.
            let on = c.is_current_month.then(|| chrono::NaiveDate::from_ymd_opt(year, month, c.day)).flatten();
            let lines = on.map(|d| views::month_lines(events, d)).unwrap_or_default();
            CalendarDay {
                day_number: c.day as i32,
                is_today: c.is_today,
                is_selected: false,
                is_current_month: c.is_current_month,
                has_events: c.event_count > 0,
                event_count: c.event_count,
                lines: rows(
                    lines
                        .into_iter()
                        .map(|l| CalendarDayLine { time: l.time.into(), title: l.title.into() })
                        .collect(),
                ),
            }
        })
        .collect()
}

/// The selected day as a ledger, and what comes after it.
fn day_column(ui: &CalendarApp, m: &Model) {
    let ledger = m.ledger();
    ui.set_day_title(ledger.title.as_str().into());
    ui.set_day_from_now(ledger.from_now.as_str().into());
    ui.set_day_sum(ledger.sum.as_str().into());
    // A model is replaced only when it differs: a minute that changes nothing on screen must not
    // draw (the kit's rule that nothing redraws at rest).
    let day_rows: Vec<DayRow> = ledger.rows.iter().map(day_row).collect();
    if ui.get_day_rows().iter().ne(day_rows.iter().cloned()) {
        ui.set_day_rows(rows(day_rows));
    }
    let coming: Vec<DayAhead> = views::ahead(&m.events, m.ledger_day(), m.now.date(), AHEAD_SHOWN)
        .into_iter()
        .map(|a| DayAhead { day: a.day.into(), time: a.time.into(), title: a.title.into() })
        .collect();
    if ui.get_day_ahead().iter().ne(coming.iter().cloned()) {
        ui.set_day_ahead(rows(coming));
    }
}

/// How many of the events after the day shown "Ahead" lists.
const AHEAD_SHOWN: usize = 6;

fn day_row(r: &views::Row) -> DayRow {
    DayRow {
        kind: r.kind as i32,
        id: r.index,
        start: r.start.as_str().into(),
        end: r.end.as_str().into(),
        length: r.length.as_str().into(),
        title: r.title.as_str().into(),
        r#where: r.place.as_str().into(),
        note: r.note.as_str().into(),
        overlap: r.overlap.as_str().into(),
        by_y: r.by_y.as_str().into(),
        by_id: Default::default(),
        past: r.past,
    }
}

/// The hour the grid on screen opens on.
pub(crate) fn open_hour(m: &Model) -> i32 {
    let source = events::source_events(&m.events);
    let selected = m.selected_date();
    let today = m.now.date();
    let (blocks, today_in_view) = match m.view {
        views::ViewMode::Week => {
            let week = views::week_view(&source, selected, m.week_start);
            let in_view = (week.start..=week.end).contains(&today);
            (week.events, in_view)
        }
        _ => (views::day_view(&source, selected).events, selected == today),
    };
    views::open_hour(&blocks, today_in_view.then(|| m.now.time()))
}

/// Derived blocks, turned into the rows the two time grids draw.
///
/// The id is dropped on the way: `CalendarTimeEvent` has no field for one, and a grid block is
/// drawn, not named. `describe` reports the ids from the same derivation.
fn time_events(blocks: &[views::TimeEvent]) -> Vec<CalendarTimeEvent> {
    blocks
        .iter()
        .map(|b| CalendarTimeEvent {
            title: b.title.as_str().into(),
            start_hour: b.start_hour,
            start_min: b.start_min,
            duration_min: b.duration_min,
            day_index: b.day_index,
            lane: b.lane,
            lanes: b.lanes,
        })
        .collect()
}

fn proposal(p: &Proposal) -> AgentProposal {
    AgentProposal {
        title: p.title.as_str().into(),
        body: p.body.as_str().into(),
        source: p.source.as_str().into(),
        impact: p.impact.as_str().into(),
        destructive: p.destructive,
        verb: p.verb.as_str().into(),
    }
}
