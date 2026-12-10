use super::*;

fn pic(id: u64, path: &str, taken: i64, source: &str) -> Picture {
    Picture { id, path: PathBuf::from(path), mtime_ns: 0, size: 10, width: 300, height: 200, taken, source: source.into(), agent_ok: true }
}

fn at(y: i32, m: u32, d: u32) -> i64 {
    Local.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap().timestamp()
}

fn lib() -> Library {
    let mut l = Library { width: 1000.0, density: 1, ..Library::default() };
    l.set_pics(vec![
        pic(1, "/h/Pictures/trip/Pump-room.jpg", at(2026, 12, 9), "From trip"),
        pic(2, "/h/Pictures/Screenshot 1.png", at(2026, 12, 9), "A screenshot"),
        pic(3, "/h/Pictures/trip/beach.jpg", at(2026, 10, 2), "From trip"),
        pic(4, "/h/Downloads/pump.png", at(2026, 8, 20), "From Downloads"),
    ]);
    l.relayout();
    l
}

#[test]
fn the_whole_wall_is_every_picture_in_rows() {
    let l = lib();
    assert_eq!(l.shown, [0, 1, 2, 3]);
    assert_eq!(l.rows.iter().map(|r| r.tiles.len()).sum::<usize>(), 4);
    assert_eq!(l.status(), "4 pictures");
    assert!(l.answer().is_empty());
    assert_eq!(l.river.len(), 5, "Aug to Dec");
    assert!(l.lit.is_empty());
}

#[test]
fn an_answer_says_why_and_lights_the_months() {
    let mut l = lib();
    l.ask("pump", false);
    l.relayout();
    assert_eq!(l.shown, [0, 3]);
    assert_eq!(l.whys(), ["its name", "its name"]);
    assert_eq!(l.answer(), "2 pictures match \u{201c}pump\u{201d}");
    assert_eq!(l.lit, ["2026-08", "2026-12"]);
    l.ask("trip", false);
    l.relayout();
    assert_eq!(l.whys(), ["its folder", "its folder"]);
    l.ask("9 dec", false);
    l.relayout();
    assert_eq!(l.shown, [0, 1]);
    assert_eq!(l.whys(), ["the day", "the day"]);
    l.ask("screenshot", false);
    assert_eq!(l.question.as_ref().unwrap().hits.len(), 1);
    l.ask("nothing like this", false);
    l.relayout();
    assert!(l.rows.is_empty());
    assert_eq!(l.answer(), "No picture matches \u{201c}nothing like this\u{201d}");
    l.ask("   ", false);
    l.relayout();
    assert!(l.question.is_none(), "an empty question brings the whole wall back");
    assert_eq!(l.shown.len(), 4);
}

#[test]
fn a_month_jumps_to_its_first_row_and_the_scroll_names_the_month() {
    let mut l = lib();
    l.width = 200.0; // one to a row
    l.relayout();
    let top = l.scroll_for_month("2026-08").unwrap();
    assert!(top > 0.0);
    assert_eq!(l.scroll_for_month("2026-12"), Some(0.0));
    assert_eq!(l.scroll_for_month("2025-01"), None);
    assert_eq!(l.month_at(0.0), "2026-12");
    assert_eq!(l.month_at(top + 1.0), "2026-08");
    assert_eq!(l.month_at(1.0e9), "2026-08", "past the end is the last month");
}

#[test]
fn numbers_and_dates_are_said_plainly() {
    assert_eq!(group(2341), "2,341");
    assert_eq!(group(999), "999");
    assert_eq!(group(200_000), "200,000");
    assert_eq!(when(Local.with_ymd_and_hms(2026, 12, 10, 14, 2, 0).unwrap().timestamp()), "Thursday 10 December 2026, 14:02");
    let mut l = Library::default();
    assert_eq!(l.status(), "");
    l.capped = true;
    assert!(l.status().contains("200,000"));
}
