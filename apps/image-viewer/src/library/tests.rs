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

#[test]
fn a_mind_matches_and_counts_only_pictures_it_may_be_shown() {
    let mut l = lib();
    // Only the Downloads picture and one in trip are shown to a mind.
    let mut pics: Vec<Picture> = (*l.pics).clone();
    pics[0].agent_ok = false;
    pics[1].agent_ok = false;
    pics[2].agent_ok = true;
    pics[3].agent_ok = true;
    l.set_pics(pics);
    l.ask("pump", true);
    assert_eq!(l.question.as_ref().unwrap().hits.len(), 1, "Pump-room.jpg is not shown to a mind");
    assert_eq!(l.answer_for(true), "1 picture matches \u{201c}pump\u{201d}");
    assert_eq!(l.count_for(true), 2);
    assert_eq!(l.count_for(false), 4);
    // The person's own question finds both, and a mind is not told its words.
    l.ask("pump", false);
    assert_eq!(l.question.as_ref().unwrap().hits.len(), 2);
    assert_eq!(l.answer_for(true), "");
    assert_eq!(l.answer_for(false), "2 pictures match \u{201c}pump\u{201d}");
}

#[test]
fn laying_out_again_keeps_each_pictures_date_and_month_at_hands_back_a_borrowed_name() {
    let mut l = lib();
    let dates = l.dates.clone();
    l.width = 640.0;
    l.relayout();
    l.width = 320.0;
    l.relayout();
    assert_eq!(l.dates, dates, "worked out once, with the list");
    assert_eq!(l.rows.iter().flat_map(|r| &r.tiles).filter(|t| !t.day.is_empty()).count(), 3, "three days");
    let here: &str = l.month_at(0.0);
    assert_eq!(here, "2026-12");
}

#[test]
fn words_read_in_a_picture_answer_the_person_and_a_mind_only_where_it_may_be_shown_the_file() {
    let mut l = lib();
    // Picture 1 (index 0) may be shown to a mind; picture 3 (index 2) may not.
    let mut pics = l.pics.as_ref().clone();
    pics[2].agent_ok = false;
    l.set_pics(pics);
    // "diesel" was read in pictures 2 and 3 (ids), and nowhere in a name.
    l.word_sets = Some((vec!["diesel".into()], vec![[2u64, 3].into_iter().collect()]));
    l.ask("diesel", false);
    assert_eq!(l.question.as_ref().unwrap().hits.len(), 2, "the person's own pictures: both");
    assert_eq!(l.answer(), "2 pictures: the word \u{201c}diesel\u{201d} is in all of them");
    assert_eq!(l.whys(), ["the word \u{201c}diesel\u{201d}", "the word \u{201c}diesel\u{201d}"]);

    l.ask("diesel", true);
    let q = l.question.as_ref().unwrap();
    assert_eq!(q.hits.iter().map(|(i, _)| l.pics[*i].id).collect::<Vec<_>>(), [2], "a mind: only the one it may be shown");
    // What the mind is told is its own question and a count, never what was read.
    let said = l.answer_for(true);
    assert_eq!(said, "1 picture: the word \u{201c}diesel\u{201d} is in it");
    // The person's question is not read back to a mind at all.
    l.ask("diesel", false);
    assert_eq!(l.answer_for(true), "");
    // Words looked up for another question are not used for this one.
    l.ask("invoice", false);
    assert_eq!(l.question.as_ref().unwrap().hits.len(), 0);
}

#[test]
fn a_mind_is_not_told_how_far_the_listing_was_cut() {
    let mut l = lib();
    l.capped = true;
    assert!(l.status_of(4).contains("the first"), "the person is told");
    assert_eq!(l.status_for(4, false), "4 pictures");
}
