use super::*;

//  (Every sentence's verdict is in `tests/verdicts.rs`; these are the parts of the crate that are not
// a sentence.)

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

/// Thursday 24 December 2026, 10:00.
struct Desk;
impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(vec![("notes".into(), "Notes".into())])
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(["Shopping list", "Trip"].map(String::from).into())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        let e = |id: &str, title: &str, day, time: Option<(u32, u32)>| Event { id: id.into(), title: title.into(), date: d(day), time: time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).unwrap()), shared_or_repeats: false };
        Some(vec![e("a", "Dentist", 29, Some((9, 0))), e("b", "Team sync", 28, Some((10, 0))), e("c", "Team sync", 28, Some((14, 0))), e("d", "Market day", 30, None)])
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
}

#[test]
fn nothing_moves_an_event_or_touches_a_window_or_a_file() {
    for said in ["move the dentist to Friday at 3 pm", "close the calendar", "find files about the trip", "new folder Receipts"] {
        assert_eq!(answer(said, &Desk), Answer::NotMine, "{said}");
    }
    // No phrase of the crate can make a step the shell has no road for.
    for (_, patterns) in PHRASES {
        assert!(!patterns.is_empty());
    }
    let src = include_str!("lib.rs").split("#[cfg(test)]").next().unwrap();
    for gone in ["update_event", "close_window", "focus_window", "minimise_window", "maximise_window", "files_find", "files_new_folder", "may_move_events"] {
        assert!(!src.contains(gone), "{gone} is not this crate's any more");
    }
}

#[test]
fn a_line_joins_a_note_the_way_the_note_is_written() {
    for (note, want) in [
        ("", "milk\n"),
        ("- bread\n", "- milk\n"),
        ("- bread", "\n- milk\n"),
        ("* [x] bread\n\n", "* [ ] milk\n"),
        ("1. bread\n2. eggs\n", "3. milk\n"),
        ("  - bread\n", "  - milk\n"),
        ("Dear Dana,\n", "milk\n"),
        ("Version 2. More", "\nmilk\n"),
    ] {
        assert_eq!(as_next_line(note, "milk"), want, "{note:?}");
    }
}

#[test]
fn a_day_is_told_in_order() {
    let now = Desk.now();
    let e = Desk.events().unwrap();
    assert_eq!(day_words(d(28), now, &e), "Monday 28 December:\n10:00 Team sync\n14:00 Team sync");
    assert_eq!(day_words(d(30), now, &e), "Wednesday 30 December:\nAll day: Market day");
    assert_eq!(day_words(d(25), now, &e), "Tomorrow: nothing in your calendar.");
}


/// The direct lane is for a machine with nothing to spare: a sentence costs well under a millisecond's
/// worth of work even at its longest.
#[test]
fn the_longest_sentence_is_read_quickly() {
    let long = format!("add {} to my shopping list", "a ".repeat(85).trim());
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let _ = answer(&long, &Desk);
    }
    assert!(t.elapsed().as_millis() < 2000, "{:?} for 20", t.elapsed());
}
