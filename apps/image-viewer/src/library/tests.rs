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

#[test]
fn the_file_fact_says_the_kind_and_size_and_the_folder_is_from_home() {
    use std::path::Path;
    assert_eq!(file_text(Path::new("/h/Pictures/a.png"), 1920, 1080, 2_516_582), "PNG, 1920 \u{d7} 1080, 2.4 MB");
    assert_eq!(file_text(Path::new("/h/Pictures/a.jpg"), 0, 0, 2048), "JPEG, 2.0 KB", "what the index does not have is left out");
    assert_eq!(file_text(Path::new("/h/Pictures/noext"), 10, 10, 5), "10 \u{d7} 10, 5 B");
    let home = Path::new("/home/fresh");
    assert_eq!(folder_text(Path::new("/home/fresh/Pictures/trips"), Some(home)), "Pictures/trips");
    assert_eq!(folder_text(Path::new("/home/fresh"), Some(home)), "Home");
    assert_eq!(folder_text(Path::new("/mnt/usb/photos"), Some(home)), "/mnt/usb/photos", "outside home: the full path");
    assert_eq!(folder_text(Path::new("/home/freshman/x"), Some(home)), "/home/freshman/x", "a name that only begins like home's");
    assert_eq!(folder_text(Path::new("/a/b"), None), "/a/b");
}

#[test]
fn the_river_marks_where_the_wall_is_from_the_first_look() {
    let l = lib();
    assert_eq!(l.river_here, "2026-12", "the first row in view, with no scroll yet");
}

#[test]
fn words_stored_while_a_lookup_runs_are_looked_for_again_when_it_ends() {
    use crate::model::{Command, Model};
    use yantrik_app::effects::{Effects, Request};
    use yantrik_app::mind::fake::FakeMind;
    let spawns = |fx: &Effects<crate::ImageViewer>| fx.requests().iter().filter(|r| matches!(r, Request::Spawn { .. })).count();
    let mut m = Model::new(std::sync::Arc::new(FakeMind::new()));
    m.library.places = Some(Places {
        db: "/nonexistent/library.db".into(),
        thumbs: "/nonexistent/thumbs".into(),
        roots: yantrik_photos::Roots::default(),
        scratch: "/nonexistent/reading".into(),
        reader: None,
    });
    m.library.set_pics(lib().pics.as_ref().clone());
    m.library.ready = true;
    let terms = vec!["diesel".to_string()];
    let mut fx = Effects::<crate::ImageViewer>::recording();
    // The person asks; the lookup starts.
    update::update(&mut m, Command::Ask("diesel".into()), &mut fx).unwrap();
    assert_eq!(spawns(&fx), 1);
    assert_eq!(m.library.looking.as_ref(), Some(&terms));
    // Something is read meanwhile and the same words come up again: no second lookup yet.
    let mut fx = Effects::<crate::ImageViewer>::recording();
    update::update(&mut m, Command::Ask("diesel".into()), &mut fx).unwrap();
    assert_eq!(spawns(&fx), 0, "one lookup of these words at a time");
    assert_eq!(m.library.look_again.as_ref(), Some(&terms));
    // The first lookup ends (without the new words): one more starts, and the answer then
    // catches up without the question changing.
    let mut fx = Effects::<crate::ImageViewer>::recording();
    update::update(&mut m, Command::WordHits { terms: terms.clone(), sets: vec![Default::default()] }, &mut fx).unwrap();
    assert_eq!(spawns(&fx), 1, "the lookup that was asked for meanwhile");
    assert_eq!(m.library.look_again, None);
    let mut fx = Effects::<crate::ImageViewer>::recording();
    let found = std::collections::HashSet::from([2u64]);
    update::update(&mut m, Command::WordHits { terms, sets: vec![found] }, &mut fx).unwrap();
    assert_eq!(m.library.question.as_ref().unwrap().hits.len(), 1, "the picture read meanwhile answers");
    assert_eq!(m.library.looking, None);
}
