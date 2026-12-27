//! Lanes on the grids, the cell's lines, what is ahead, and the hour a grid opens on.

use chrono::NaiveTime;

use super::super::{ahead, day_view, month_lines, open_hour, week_view, WeekStart};
use super::{all_day, date, event};
use crate::events::CalEvent;

fn lanes_of(events: &[super::SourceEvent]) -> Vec<(String, i32, i32)> {
    day_view(events, date(2026, 12, 10)).events.iter().map(|b| (b.title.clone(), b.lane, b.lanes)).collect()
}

fn t(title: &str, from: &str, to: &str) -> super::SourceEvent {
    event(title, &format!("2026-12-10T{from}:00"), &format!("2026-12-10T{to}:00"))
}

#[test]
fn an_event_alone_is_lane_0_of_1() {
    assert_eq!(lanes_of(&[t("A", "09:00", "10:00")]), [("A".into(), 0, 1)]);
}

#[test]
fn two_overlapping_events_stand_side_by_side() {
    assert_eq!(
        lanes_of(&[t("A", "09:00", "10:00"), t("B", "09:30", "10:30")]),
        [("A".into(), 0, 2), ("B".into(), 1, 2)]
    );
}

#[test]
fn a_third_event_fits_back_into_lane_0_after_the_first_ended() {
    assert_eq!(
        lanes_of(&[t("A", "09:00", "10:00"), t("B", "09:30", "10:30"), t("C", "10:00", "11:00")]),
        [("A".into(), 0, 2), ("B".into(), 1, 2), ("C".into(), 0, 2)]
    );
}

#[test]
fn a_chain_of_overlaps_is_one_group_though_the_ends_never_meet() {
    assert_eq!(
        lanes_of(&[t("A", "09:00", "10:00"), t("B", "09:50", "10:50"), t("C", "10:40", "11:40"), t("D", "12:00", "13:00")]),
        [("A".into(), 0, 2), ("B".into(), 1, 2), ("C".into(), 0, 2), ("D".into(), 0, 1)]
    );
}

#[test]
fn events_that_only_touch_do_not_share_a_lane_count() {
    assert_eq!(lanes_of(&[t("A", "09:00", "10:00"), t("B", "10:00", "11:00")]), [("A".into(), 0, 1), ("B".into(), 0, 1)]);
}

#[test]
fn an_event_cut_at_midnight_is_alone_on_each_day_and_a_column_does_not_borrow_anothers_lanes() {
    let week = week_view(
        &[event("Night", "2026-12-10T22:00:00", "2026-12-11T01:00:00"), t("Other", "22:30", "23:00")],
        date(2026, 12, 10),
        WeekStart::Sunday,
    );
    let lanes: Vec<(String, i32, i32, i32)> =
        week.events.iter().map(|b| (b.title.clone(), b.day_index, b.lane, b.lanes)).collect();
    assert_eq!(
        lanes,
        [("Night".into(), 4, 0, 2), ("Other".into(), 4, 1, 2), ("Night".into(), 5, 0, 1)],
        "Thursday has two, Friday's tail of Night is alone"
    );
}

fn block(hour: i32, min: i32) -> super::super::TimeEvent {
    super::super::TimeEvent {
        id: String::new(),
        title: String::new(),
        start_hour: hour,
        start_min: min,
        duration_min: 30,
        day_index: 0,
        lane: 0,
        lanes: 1,
    }
}

#[test]
fn the_grid_opens_an_hour_before_the_earliest_thing_and_never_later_than_08() {
    let hour = |blocks: &[super::super::TimeEvent], now: Option<NaiveTime>| open_hour(blocks, now);
    assert_eq!(hour(&[], None), 8, "nothing in view");
    assert_eq!(hour(&[block(9, 30), block(14, 0)], None), 8, "08:30 opens at 8");
    assert_eq!(hour(&[block(10, 0)], None), 8, "09:00 is later than 8: capped");
    assert_eq!(hour(&[block(6, 45)], None), 5, "05:45 opens at 5");
    assert_eq!(hour(&[block(0, 20)], None), 0, "floored at midnight");
    let now = NaiveTime::from_hms_opt(6, 10, 0);
    assert_eq!(hour(&[block(9, 0)], now), 5, "now counts when today is in view");
    assert_eq!(hour(&[block(9, 0)], NaiveTime::from_hms_opt(15, 0, 0)), 8);
}

fn cal(id: &str, title: &str, start: &str, end: &str, all_day: bool) -> CalEvent {
    CalEvent {
        id: id.into(),
        title: title.into(),
        start: start.into(),
        end: end.into(),
        notes: String::new(),
        is_all_day: all_day,
        creator: None,
        place: None,
        stamp: String::new(),
    }
}

#[test]
fn a_cells_lines_are_the_days_events_in_the_ledgers_order_and_at_most_eight() {
    let mut events = vec![
        cal("b", "Later", "2026-12-10T15:00:00", "2026-12-10T16:00:00", false),
        cal("a", "Early", "2026-12-10T09:30:00", "2026-12-10T10:00:00", false),
        cal("c", "Holiday", "2026-12-10T00:00:00", "2026-12-10T23:59:59", true),
        cal("x", "Other day", "2026-12-11T09:00:00", "2026-12-11T10:00:00", false),
    ];
    let lines: Vec<(String, String)> =
        month_lines(&events, date(2026, 12, 10)).into_iter().map(|l| (l.time, l.title)).collect();
    assert_eq!(
        lines,
        [("".into(), "Holiday".into()), ("09:30".into(), "Early".into()), ("15:00".into(), "Later".into())]
    );
    for i in 0..12 {
        events.push(cal(&format!("n{i}"), &format!("N{i}"), "2026-12-10T12:00:00", "2026-12-10T12:30:00", false));
    }
    assert_eq!(month_lines(&events, date(2026, 12, 10)).len(), 8);
}

#[test]
fn ahead_lists_the_next_events_after_the_day_each_with_its_day_and_blanks_a_repeated_day() {
    let events = [
        cal("0", "Today", "2026-12-10T09:00:00", "2026-12-10T10:00:00", false),
        cal("1", "Tomorrow late", "2026-12-11T16:00:00", "2026-12-11T17:00:00", false),
        cal("2", "Tomorrow early", "2026-12-11T11:00:00", "2026-12-11T12:00:00", false),
        cal("3", "Saturday", "2026-12-12T00:00:00", "2026-12-12T23:59:59", true),
        cal("4", "Monday", "2026-12-14T09:00:00", "2026-12-14T10:00:00", false),
    ];
    let rows: Vec<(String, String, String)> = ahead(&events, date(2026, 12, 10), date(2026, 12, 10), 6)
        .into_iter()
        .map(|a| (a.day, a.time, a.title))
        .collect();
    assert_eq!(
        rows,
        [
            ("Tomorrow".into(), "11:00".into(), "Tomorrow early".into()),
            ("".into(), "16:00".into(), "Tomorrow late".into()),
            ("Sat 12 Dec".into(), "".into(), "Saturday".into()),
            ("Mon 14 Dec".into(), "09:00".into(), "Monday".into()),
        ]
    );
    assert_eq!(ahead(&events, date(2026, 12, 10), date(2026, 12, 10), 2).len(), 2, "no more than asked for");
    let _ = all_day;
}

#[test]
fn two_10_minute_events_back_to_back_stand_side_by_side_as_drawn() {
    assert_eq!(
        lanes_of(&[t("A", "10:00", "10:10"), t("B", "10:10", "10:20")]),
        [("A".into(), 0, 2), ("B".into(), 1, 2)],
        "each is drawn at least as tall as the minimum, so the first covers the second's top"
    );
}

#[test]
fn two_30_minute_events_back_to_back_do_not_share_a_group() {
    assert_eq!(lanes_of(&[t("A", "10:00", "10:30"), t("B", "10:30", "11:00")]), [("A".into(), 0, 1), ("B".into(), 0, 1)]);
}

/// `MIN_DRAWN` must not fall below the shortest height either grid draws a block at.
#[test]
fn the_lane_minimum_is_at_least_both_slint_minimum_heights() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/yantrik-ui-slint/ui/calendar.slint");
    let slint = std::fs::read_to_string(path).expect("calendar.slint is readable");
    let heights: Vec<i32> = slint
        .lines()
        .filter(|l| l.contains("Math.max(ev.duration-min * 1px,"))
        .map(|l| {
            let tail = l.split("Math.max(ev.duration-min * 1px,").nth(1).unwrap();
            tail.trim().split("px").next().unwrap().trim().parse().expect("a pixel height")
        })
        .collect();
    assert!(heights.len() >= 2, "the week and the day block both set a minimum height: {heights:?}");
    let larger = *heights.iter().max().unwrap();
    assert!(super::super::grid::MIN_DRAWN >= larger, "MIN_DRAWN {} < Slint {larger}", super::super::grid::MIN_DRAWN);
}

#[test]
fn an_event_whose_start_carries_an_offset_is_in_no_cell_count_as_in_no_line() {
    let events = [
        cal("a", "Plain", "2026-12-10T09:00:00", "2026-12-10T10:00:00", false),
        cal("b", "Offset", "2026-12-10T09:30:00-05:00", "2026-12-10T10:30:00-05:00", false),
        cal("c", "Zulu", "2026-12-10T11:00:00Z", "2026-12-10T12:00:00Z", false),
    ];
    let cell = crate::events::month_cells(2026, 12, &events, None, WeekStart::Monday)
        .into_iter()
        .find(|c| c.is_current_month && c.day == 10)
        .unwrap();
    assert_eq!(cell.event_count as usize, month_lines(&events, date(2026, 12, 10)).len());
    assert_eq!(cell.event_count, 1);
    assert_eq!(crate::events::events_in_month(&events, 2026, 12), 1);
}
