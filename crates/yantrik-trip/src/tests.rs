use super::*;

fn d(y: i64, m: i64, day: i64) -> Day {
    date(y, m, day)
}

fn ev(title: &str, location: &str, from: Day, to: Day) -> Event {
    Event { title: title.into(), location: location.into(), start: Some(from), end: Some(to), all_day: false, long: to > from }
}

fn whole(title: &str, from: Day, to: Day) -> Event {
    Event { title: title.into(), location: String::new(), start: Some(from), end: Some(to), all_day: true, long: true }
}

fn note(title: &str, text: &str) -> Note {
    Note { title: title.into(), text: text.into() }
}

fn file(name: &str) -> File {
    File { name: name.into(), changed: 0 }
}

fn run(said: &str, events: &[Event], notes: &[Note], files: &[File], now: Day) -> Found {
    find(said, &Records { events, notes, files }, now)
}

fn trip(f: Found) -> Trip {
    match f {
        Found::Trip(t) => t,
        other => panic!("a trip, got {other:?}"),
    }
}

fn names(t: &Trip) -> Vec<&str> {
    t.places.iter().map(|p| p.name.as_str()).collect()
}


fn now() -> Day {
    d(2027, 1, 1)
}

// ── what was said ──

#[test]
fn what_was_said_gives_the_name_as_written_or_nothing() {
    let cases: &[(&str, Option<&str>)] = &[
        ("I'm planning the Bangalore trip", Some("Bangalore")),
        ("the Bangalore trip", Some("Bangalore")),
        ("show me my trip to Bangalore", Some("Bangalore")),
        ("trip to New Delhi", Some("New Delhi")),
        ("our Goa holiday", Some("Goa")),
        ("my Goa vacation", Some("Goa")),
        ("Show me the Lisbon trip.", Some("Lisbon")),
        ("what about the São Paulo trip?", Some("São Paulo")),
        ("trip to बेंगलुरु", Some("बेंगलुरु")),
        ("the बेंगलुरु trip", Some("बेंगलुरु")),
        ("planning a trip to Kyoto please", Some("Kyoto")),
        ("trip to bangalore", Some("bangalore")),
        ("I am planning", None),
        ("trip", None),
        ("the trip", None),
        ("my trip", None),
        ("I'm planning a trip", None),
        ("trip to", None),
        ("show me my day", None),
        ("hello", None),
        ("", None),
        ("   ", None),
        ("a nice trip", None),
        ("holiday", None),
        ("12345 trip", None),
        ("the Nice trip", Some("Nice")),
        ("trip to Nice", Some("Nice")),
    ];
    for (said, want) in cases {
        let got = match run(said, &[], &[], &[], now()) {
            Found::NotATrip => None,
            Found::NoDates(w) => Some(w.name),
            Found::Trip(t) => Some(t.name),
        };
        assert_eq!(got.as_deref(), *want, "{said:?}");
    }
}

#[test]
fn a_sentence_it_does_not_know_is_not_a_trip_even_with_records() {
    let events = [ev("Bangalore trip", "", d(2027, 1, 5), d(2027, 1, 5))];
    assert_eq!(run("what is on today", &events, &[], &[], now()), Found::NotATrip);
}

// ── the span ──

#[test]
fn an_event_of_several_days_that_names_it_is_the_span() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 14)));
    assert_eq!(names(&t), ["Bangalore"], "nothing better is known for its days: the name itself");
    assert_eq!(t.places[0].days, 5);
    assert!(t.sentence.starts_with("Five days, one place."), "{}", t.sentence);
}

#[test]
fn single_events_are_one_trip_when_no_more_than_three_days_apart() {
    let events = [
        ev("Flight to Bangalore", "", d(2027, 2, 10), d(2027, 2, 10)),
        ev("Dinner in Bangalore", "", d(2027, 2, 13), d(2027, 2, 13)),
        ev("Bangalore meeting", "", d(2027, 2, 17), d(2027, 2, 17)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 13)), "3 days between the first two joins them; 4 to the third does not");
}

#[test]
fn a_gap_of_more_than_three_days_ends_the_trip() {
    let events = [ev("Bangalore dinner", "", d(2027, 2, 10), d(2027, 2, 10)), ev("Bangalore lunch", "", d(2027, 2, 15), d(2027, 2, 15))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 10)));
}

#[test]
fn the_location_names_it_too() {
    let events = [ev("Conference", "Taj, Bangalore", d(2027, 2, 10), d(2027, 2, 11))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 11)));
    assert_eq!(names(&t), ["Bangalore"]);
}

#[test]
fn from_now_on_and_then_the_nearest_past_one_within_sixty_days() {
    let past = ev("Goa trip", "", d(2026, 12, 20), d(2026, 12, 22));
    let next = ev("Goa trip", "", d(2027, 3, 1), d(2027, 3, 3));
    let t = trip(run("our Goa holiday", &[past.clone(), next.clone()], &[], &[], now()));
    assert_eq!(t.from, d(2027, 3, 1), "two trips to the same town: the next one");
    let t = trip(run("our Goa holiday", &[past.clone()], &[], &[], now()));
    assert_eq!(t.from, d(2026, 12, 20), "only a past one, and it is near: that one");
    let old = ev("Goa trip", "", d(2026, 9, 1), d(2026, 9, 3));
    assert!(matches!(run("our Goa holiday", &[old], &[], &[], now()), Found::NoDates(_)), "more than sixty days ago");
}

#[test]
fn the_nearest_past_one_is_the_latest_that_ended() {
    let a = ev("Goa trip", "", d(2026, 11, 20), d(2026, 11, 22));
    let b = ev("Goa trip", "", d(2026, 12, 20), d(2026, 12, 22));
    let t = trip(run("our Goa holiday", &[a, b], &[], &[], now()));
    assert_eq!(t.from, d(2026, 12, 20));
}

#[test]
fn a_trip_going_on_now_is_taken() {
    let on = whole("Goa holiday", d(2026, 12, 30), d(2027, 1, 4));
    let t = trip(run("our Goa holiday", &[on, whole("Goa holiday", d(2027, 6, 1), d(2027, 6, 3))], &[], &[], now()));
    assert_eq!(t.from, d(2026, 12, 30));
}

#[test]
fn a_trip_over_new_year() {
    let events = [whole("Goa holiday", d(2026, 12, 29), d(2027, 1, 3))];
    let t = trip(run("our Goa holiday", &events, &[], &[], d(2026, 12, 1)));
    assert_eq!(t.places[0].days, 6);
    assert_eq!(say_range(t.from, t.to), "29 Dec 2026 to 3 Jan 2027");
    assert!(t.sentence.starts_with("Six days"), "{}", t.sentence);
}

#[test]
fn no_event_names_it_is_no_dates_with_the_notes_and_files_found() {
    let notes = [note("Bangalore ideas", "x"), note("Groceries", "milk"), note("Plan", "Bangalore hotels, Bangalore food")];
    let files = [file("Bangalore_ticket.pdf"), file("tax.pdf")];
    let Found::NoDates(w) = run("the Bangalore trip", &[], &notes, &files, now()) else { panic!("no dates") };
    assert_eq!(w.name, "Bangalore");
    assert_eq!(w.notes.len(), 2);
    assert_eq!(w.files.len(), 1);
    assert_eq!(w.line, "I found no dates for Bangalore. Two notes and one file name it.");
}

#[test]
fn nothing_at_all_is_said_as_nothing() {
    let Found::NoDates(w) = run("the Bangalore trip", &[], &[], &[], now()) else { panic!() };
    assert_eq!(w.line, "I found no dates for Bangalore. No notes or files name it.");
}

#[test]
fn one_note_is_said_in_the_singular() {
    let Found::NoDates(w) = run("the Bangalore trip", &[], &[note("Bangalore", "")], &[], now()) else { panic!() };
    assert_eq!(w.line, "I found no dates for Bangalore. One note names it.");
}

// ── the places ──

#[test]
fn a_location_is_its_town_the_last_part_that_is_no_country_postcode_or_number() {
    let cases = [
        ("Lalitha Mahal, Mysore", "Mysore"),
        ("Lalitha Mahal, Mysore, India", "Mysore"),
        ("12 MG Road, Bangalore 560001", "Bangalore"),
        ("Hotel Taj, Coorg, 571201", "Coorg"),
        ("Mysore", "Mysore"),
        ("Calle Mayor 4, Madrid, Spain", "Madrid"),
        ("Gare du Nord, Paris, France", "Paris"),
    ];
    for (loc, town) in cases {
        let events = [ev("Stay", loc, d(2027, 2, 10), d(2027, 2, 10)), ev("Bangalore trip", "", d(2027, 2, 10), d(2027, 2, 10))];
        let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
        assert_eq!(t.places[0].name, town, "{loc}");
    }
}

#[test]
fn places_in_order_the_same_town_on_days_in_a_row_is_one_place_with_those_days() {
    let events = [
        whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 16)),
        ev("Stay", "Hotel, Bangalore", d(2027, 2, 10), d(2027, 2, 11)),
        ev("Palace", "Lalitha Mahal, Mysore", d(2027, 2, 12), d(2027, 2, 12)),
        ev("Safari", "Mysore", d(2027, 2, 13), d(2027, 2, 13)),
        whole("Coorg (3 days)", d(2027, 2, 14), d(2027, 2, 16)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Bangalore", "Mysore", "Coorg"]);
    assert_eq!(t.places.iter().map(|p| p.days).collect::<Vec<_>>(), [2, 2, 3]);
    assert_eq!((t.places[1].from, t.places[1].to), (d(2027, 2, 12), d(2027, 2, 13)));
    assert_eq!(t.sentence, "Seven days, three places. No notes or files for Bangalore, Mysore and Coorg yet.");
}

#[test]
fn a_whole_day_event_whose_title_is_the_place_is_a_place() {
    for title in ["Coorg", "Coorg (3 days)", "Coorg (2 nights)"] {
        let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12)), whole(title, d(2027, 2, 11), d(2027, 2, 12))];
        let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
        assert_eq!(names(&t), ["Bangalore", "Coorg"], "{title}");
    }
}

#[test]
fn a_whole_day_title_that_is_no_place_is_not_one() {
    for title in ["Birthday", "Holiday", "Anna's birthday", "Out of office", "Flight home", "Meeting notes 2", "dentist"] {
        let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12)), whole(title, d(2027, 2, 11), d(2027, 2, 11))];
        let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
        assert_eq!(names(&t), ["Bangalore"], "{title}");
    }
}

#[test]
fn a_day_in_two_places_is_in_both() {
    let events = [
        whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 11)),
        ev("Breakfast", "Cafe, Bangalore", d(2027, 2, 10), d(2027, 2, 10)),
        ev("Dinner", "Hotel, Mysore", d(2027, 2, 10), d(2027, 2, 10)),
        ev("Palace", "Mysore", d(2027, 2, 11), d(2027, 2, 11)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Bangalore", "Mysore"]);
    assert_eq!(t.places.iter().map(|p| p.days).collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn the_name_stands_for_the_days_nothing_better_is_known_for() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 13)), ev("Dinner", "Hotel, Mysore", d(2027, 2, 12), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Bangalore", "Mysore", "Bangalore"]);
    assert_eq!(t.places.iter().map(|p| p.days).sum::<u32>(), 4);
}

#[test]
fn at_most_seven_places_and_the_rest_are_said() {
    let mut events = vec![whole("Tour trip", d(2027, 2, 1), d(2027, 2, 9))];
    for (i, town) in ["Aa", "Bb", "Cc", "Dd", "Ee", "Ff", "Gg", "Hh", "Ii"].iter().enumerate() {
        events.push(ev("Stay", &format!("Hotel, {town}"), d(2027, 2, 1 + i as i64), d(2027, 2, 1 + i as i64)));
    }
    let t = trip(run("the Tour trip", &events, &[], &[], now()));
    assert_eq!(t.places.len(), 7);
    assert_eq!(t.more_places, 2);
    assert!(t.sentence.contains("seven places and 2 more"), "{}", t.sentence);
    assert!(t.sentence.starts_with("Nine days"), "{}", t.sentence);
}

#[test]
fn home_is_drawn_at_both_ends_only_with_travel_on_the_first_and_last_day() {
    let base = |first: &str, last: &str| {
        vec![
            whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 13)),
            ev(first, "", d(2027, 2, 10), d(2027, 2, 10)),
            ev(last, "", d(2027, 2, 13), d(2027, 2, 13)),
            ev("Stay", "Hotel, Mysore", d(2027, 2, 11), d(2027, 2, 12)),
        ]
    };
    let t = trip(run("the Bangalore trip", &base("Flight to Bangalore", "Train home"), &[], &[], now()));
    assert_eq!(names(&t).first(), Some(&"Home"));
    assert_eq!(names(&t).last(), Some(&"Home"));
    assert!(t.places.first().unwrap().home && t.places.last().unwrap().home);
    assert!(t.sentence.contains("places") || t.sentence.contains("place"), "{}", t.sentence);
    for (a, b) in [("Flight to Bangalore", "Dinner"), ("Lunch", "Bus home"), ("Lunch", "Dinner")] {
        let t = trip(run("the Bangalore trip", &base(a, b), &[], &[], now()));
        assert!(t.places.iter().all(|p| !p.home), "{a} / {b}");
    }
    let t = trip(run("the Bangalore trip", &base("Drive to Bangalore", "Bus back"), &[], &[], now()));
    assert!(t.places.first().unwrap().home);
}

#[test]
fn home_is_not_counted_among_the_places_or_the_days() {
    let events = [
        whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 13)),
        ev("Flight out", "", d(2027, 2, 10), d(2027, 2, 10)),
        ev("Train home", "", d(2027, 2, 13), d(2027, 2, 13)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert!(t.sentence.starts_with("Four days, one place."), "{}", t.sentence);
}

#[test]
fn home_and_the_places_together_are_at_most_seven() {
    let mut events = vec![whole("Tour trip", d(2027, 2, 1), d(2027, 2, 9)), ev("Flight out", "", d(2027, 2, 1), d(2027, 2, 1)), ev("Train home", "", d(2027, 2, 9), d(2027, 2, 9))];
    for (i, town) in ["Aa", "Bb", "Cc", "Dd", "Ee", "Ff", "Gg"].iter().enumerate() {
        events.push(ev("Stay", &format!("Hotel, {town}"), d(2027, 2, 2 + i as i64), d(2027, 2, 2 + i as i64)));
    }
    let t = trip(run("the Tour trip", &events, &[], &[], now()));
    assert_eq!(t.places.len(), 7);
    assert!(t.places[0].home && t.places[6].home);
    assert_eq!(t.more_places, 3, "eight different places found, five drawn between the two homes");
}

#[test]
fn with_no_location_anywhere_the_trip_is_the_name_alone() {
    let events = [ev("Bangalore", "", d(2027, 2, 10), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Bangalore"]);
    assert_eq!(t.places[0].days, 3);
}

#[test]
fn the_trip_starts_at_its_first_place_without_travel() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 11)), ev("Palace", "Mysore", d(2027, 2, 10), d(2027, 2, 11))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Mysore"]);
}

// ── a town that is also a word ──

#[test]
fn a_town_that_is_also_a_word_needs_a_capital_a_whole_word_and_a_location_or_a_trip_title() {
    let n = now();
    let at = |title: &str, loc: &str| vec![ev(title, loc, d(2027, 2, 10), d(2027, 2, 10))];
    let found = |events: Vec<Event>| matches!(run("the Nice trip", &events, &[], &[], n), Found::Trip(_));
    assert!(found(at("Meeting", "Hotel, Nice")), "capital, whole, location");
    assert!(found(at("Nice trip", "")), "title of a trip");
    assert!(found(at("Holiday in Nice", "")), "title of a trip");
    assert!(!found(at("Nice meeting", "")), "a word in a title of no trip");
    assert!(!found(at("Dinner", "a nice place")), "lower case");
    assert!(!found(at("Dinner", "Nicest cafe")), "not a whole word");
    assert!(!found(at("Niceville trip", "")), "not a whole word");
    for (word, said) in [("Reading", "the Reading trip"), ("Bath", "the Bath trip")] {
        let ok = vec![ev("Stay", &format!("Hotel, {word}"), d(2027, 2, 10), d(2027, 2, 10))];
        assert!(matches!(run(said, &ok, &[], &[], n), Found::Trip(_)), "{word}");
        let bad = vec![ev("Reading group", "Library", d(2027, 2, 10), d(2027, 2, 10)), ev("Bath time", "Home", d(2027, 2, 10), d(2027, 2, 10))];
        assert!(matches!(run(said, &bad, &[], &[], n), Found::NoDates(_)), "{word}");
    }
}

#[test]
fn a_whole_word_for_any_town() {
    let events = [ev("Dinner", "Goaway Street", d(2027, 2, 10), d(2027, 2, 10))];
    assert!(matches!(run("our Goa holiday", &events, &[], &[], now()), Found::NoDates(_)));
}

// ── names in other scripts and with accents ──

#[test]
fn names_in_devanagari_match_whole() {
    let events = [ev("बेंगलुरु यात्रा", "", d(2027, 2, 10), d(2027, 2, 12)), ev("Stay", "होटल, मैसूर", d(2027, 2, 11), d(2027, 2, 12))];
    let t = trip(run("the बेंगलुरु trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["बेंगलुरु", "मैसूर"]);
    assert_eq!(t.places[0].days, 1);
}

#[test]
fn accents_are_folded_for_matching_and_the_name_is_the_calendars_own() {
    let events = [ev("Voo para São Paulo", "", d(2027, 2, 10), d(2027, 2, 10)), ev("Hotel", "Rua X, São Paulo", d(2027, 2, 10), d(2027, 2, 10))];
    let t = trip(run("the São Paulo trip", &events, &[], &[], now()));
    assert_eq!(t.name, "São Paulo");
    assert_eq!(t.places[0].name, "São Paulo");
    // Typed without the accent: the large name is as the calendar writes it (#1985).
    let t = trip(run("the Sao Paulo trip", &events, &[], &[], now()));
    assert_eq!(t.name, "São Paulo");
}

// ── things ──

#[test]
fn notes_by_title_or_by_text_twice_and_files_by_name() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 13)), ev("Stay", "Hotel, Mysore", d(2027, 2, 12), d(2027, 2, 13))];
    let notes = [
        note("Bangalore packing", "socks"),
        note("Groceries", "milk"),
        note("Ideas", "see Mysore palace, then more of Mysore"),
        note("Ideas two", "once Bangalore only"),
    ];
    let files = [file("Bangalore_ticket.pdf"), file("Mysore.jpg"), file("taxes.pdf")];
    let t = trip(run("the Bangalore trip", &events, &notes, &files, now()));
    let of: Vec<Of> = t.things.iter().map(|x| x.of).collect();
    assert_eq!(of.len(), 4, "{of:?}");
    for want in [Of::Note(0), Of::Note(2), Of::File(0), Of::File(1)] {
        assert!(of.contains(&want), "{want:?} in {of:?}");
    }
    assert!(!of.contains(&Of::Note(1)) && !of.contains(&Of::Note(3)) && !of.contains(&Of::File(2)));
}

#[test]
fn a_thing_has_its_moment_the_event_it_names_else_the_place_else_the_first_day() {
    let events = [
        whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14)),
        ev("Palace tour", "Mysore", d(2027, 2, 12), d(2027, 2, 12)),
        ev("Dinner at Karavalli", "Bangalore", d(2027, 2, 14), d(2027, 2, 14)),
    ];
    let notes = [
        note("Bangalore: Dinner at Karavalli", ""),
        note("Bangalore, Mysore", "Mysore"),
        note("Bangalore", "nothing else"),
        note("Bangalore", "on 2027-02-11 we rest"),
        note("Bangalore", "on 13 Feb we rest"),
    ];
    let t = trip(run("the Bangalore trip", &events, &notes, &[], now()));
    let day = |i: usize| t.things.iter().find(|x| x.of == Of::Note(i)).unwrap().day;
    assert_eq!(day(0), d(2027, 2, 14), "the event it names");
    assert_eq!(day(1), d(2027, 2, 12), "the place it names, first day");
    assert_eq!(day(2), d(2027, 2, 10), "the first day");
    assert_eq!(day(3), d(2027, 2, 11), "the date it names");
    assert_eq!(day(4), d(2027, 2, 13), "the date it names, in words");
    let at = |i: usize| t.things.iter().find(|x| x.of == Of::Note(i)).unwrap().place;
    assert_eq!(t.places[at(0)].name, "Bangalore");
    assert_eq!(t.places[at(1)].name, "Mysore");
    assert_eq!(t.places[at(2)].name, "Bangalore");
}

#[test]
fn a_date_outside_the_span_is_not_taken() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14))];
    let t = trip(run("the Bangalore trip", &events, &[note("Bangalore", "2027-05-01 and 3 Mar")], &[], now()));
    assert_eq!(t.things[0].day, d(2027, 2, 10));
}

#[test]
fn a_note_or_a_file_never_makes_a_place_or_a_date() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let notes = [note("Bangalore and Coorg", "Coorg, Coorg, Hampi 2027-02-11 and 2027-06-01"), note("Hampi", "Bangalore")];
    let t = trip(run("the Bangalore trip", &events, &notes, &[file("Bangalore_Hampi.pdf")], now()));
    assert_eq!(names(&t), ["Bangalore"]);
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 12)));
}

#[test]
fn at_most_twelve_things_are_drawn_and_the_rest_counted() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12)), ev("Palace", "Mysore", d(2027, 2, 11), d(2027, 2, 11)), ev("Walk", "Coorg", d(2027, 2, 12), d(2027, 2, 12))];
    let notes: Vec<Note> = (0..15).map(|i| note(&format!("{} {i}", ["Bangalore", "Mysore", "Coorg"][i % 3]), "")).collect();
    let t = trip(run("the Bangalore trip", &events, &notes, &[file("Bangalore.pdf"), file("Bangalore tickets.pdf")], now()));
    assert_eq!(t.things.len(), 12);
    assert_eq!(t.more_things, 5);
}

#[test]
fn newer_files_are_kept_when_there_are_too_many() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12)), ev("Palace", "Mysore", d(2027, 2, 11), d(2027, 2, 11)), ev("Walk", "Coorg", d(2027, 2, 12), d(2027, 2, 12))];
    let files: Vec<File> = (0..14).map(|i| File { name: format!("{} {i}.pdf", ["Bangalore", "Mysore", "Coorg"][i as usize % 3]), changed: i }).collect();
    let t = trip(run("the Bangalore trip", &events, &[], &files, now()));
    let kept: Vec<usize> = t.things.iter().map(|x| match x.of { Of::File(i) => i, _ => 99 }).collect();
    assert!(kept.contains(&13) && kept.contains(&2) && !kept.contains(&0) && !kept.contains(&1), "{kept:?}");
}

// ── the sentence ──

#[test]
fn the_sentence_says_only_what_was_counted() {
    let events = [
        whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 19)),
        whole("Coorg (3 days)", d(2027, 2, 12), d(2027, 2, 14)),
        ev("Palace", "Mysore", d(2027, 2, 15), d(2027, 2, 16)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[note("Bangalore", ""), note("Mysore", "")], &[], now()));
    assert!(t.sentence.starts_with("Ten days, "), "{}", t.sentence);
    assert!(t.sentence.contains("No notes or files for Coorg yet."), "{}", t.sentence);
    for word in ["booked", "confirmed", "reserved", "paid"] {
        assert!(!t.sentence.contains(word));
    }
}

#[test]
fn the_sentence_for_a_trip_with_things_everywhere_counts_them() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 11))];
    let t = trip(run("the Bangalore trip", &events, &[note("Bangalore", "")], &[file("Bangalore.pdf")], now()));
    assert_eq!(t.sentence, "Two days, one place. One note and one file.");
}

#[test]
fn the_sentence_for_one_day() {
    let events = [ev("Bangalore trip", "", d(2027, 2, 10), d(2027, 2, 10))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(t.sentence, "One day, one place. No notes or files for Bangalore yet.");
}

// ── what cannot be read ──

#[test]
fn an_event_that_cannot_be_read_is_said() {
    let bad = Event { title: "Bangalore trip".into(), location: String::new(), start: None, end: None, all_day: false, long: false };
    let events = [bad.clone(), ev("Bangalore dinner", "", d(2027, 2, 10), d(2027, 2, 10))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(t.unread, 1);
    assert!(t.sentence.ends_with("One calendar entry could not be read."), "{}", t.sentence);
    let Found::NoDates(w) = run("the Bangalore trip", &[bad], &[], &[], now()) else { panic!() };
    assert!(w.line.contains("One calendar entry could not be read."), "{}", w.line);
}

// ── the dates in words ──

#[test]
fn dates_in_words() {
    assert_eq!(say_range(d(2027, 1, 9), d(2027, 1, 9)), "9 Jan");
    assert_eq!(say_range(d(2027, 1, 9), d(2027, 1, 13)), "9 to 13 Jan");
    assert_eq!(say_range(d(2027, 1, 30), d(2027, 2, 2)), "30 Jan to 2 Feb");
    assert_eq!(say_range(d(2026, 12, 30), d(2027, 1, 2)), "30 Dec 2026 to 2 Jan 2027");
}

#[test]
fn days_are_read_from_the_calendars_own_text() {
    assert_eq!(parse_day("2027-02-10T09:00:00"), Some(d(2027, 2, 10)));
    assert_eq!(parse_day("2027-02-10"), Some(d(2027, 2, 10)));
    assert_eq!(parse_day("2027-13-10"), None);
    assert_eq!(parse_day("2027-02-30"), None);
    assert_eq!(parse_day("tomorrow"), None);
    assert_eq!(parse_day(""), None);
    assert_eq!(civil(d(2028, 2, 29)), (2028, 2, 29));
    let e = event_from("Goa", "", "2027-02-10T00:00:00", "2027-02-13T00:00:00", true);
    assert_eq!((e.start, e.end), (Some(d(2027, 2, 10)), Some(d(2027, 2, 12))), "an all-day event ends at midnight: the day before is its last");
    let e = event_from("Goa", "", "2027-02-10T09:00:00", "2027-02-10T10:00:00", false);
    assert_eq!((e.start, e.end), (Some(d(2027, 2, 10)), Some(d(2027, 2, 10))));
    let e = event_from("Goa", "", "2027-02-10T22:00:00", "2027-02-11T00:00:00", false);
    assert_eq!(e.end, Some(d(2027, 2, 10)));
    let e = event_from("Goa", "", "nonsense", "2027-02-11T00:00:00", false);
    assert_eq!(e.start, None);
    let e = event_from("Goa", "", "2027-02-10", "", true);
    assert_eq!((e.start, e.end), (Some(d(2027, 2, 10)), Some(d(2027, 2, 10))), "no end is the start day");
}

// ── load ──

#[test]
fn four_hundred_notes_in_under_fifty_milliseconds() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14)), ev("Palace", "Mysore", d(2027, 2, 12), d(2027, 2, 12))];
    let notes: Vec<Note> = (0..400)
        .map(|i| note(&format!("Note {i}"), &"The quick brown fox jumps over the lazy dog, again and again, while the notes go on. ".repeat(40)))
        .collect();
    let files: Vec<File> = (0..400).map(|i| file(&format!("Picture number {i}.jpg"))).collect();
    let started = std::time::Instant::now();
    let t = trip(run("the Bangalore trip", &events, &notes, &files, now()));
    let took = started.elapsed();
    assert!(took.as_millis() < 50, "{took:?}");
    assert!(t.things.is_empty());
}

#[test]
fn nothing_in_the_sentence_or_the_names_is_made_up() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(t.places.len(), 1);
    assert!(t.things.is_empty());
    assert_eq!(t.more_places + t.more_things + t.unread, 0);
}

#[test]
fn for_the_picture_gives_days_and_where_each_thing_hangs() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[note("Bangalore", "")], &[file("Bangalore.pdf")], now()));
    let (days, things) = t.for_picture();
    assert_eq!(days, vec![3.0]);
    assert_eq!(things.len(), 2);
    assert!(things.iter().any(|(_, _, note)| *note) && things.iter().any(|(_, _, note)| !*note));
    assert!(things.iter().all(|(place, within, _)| *place == 0 && (0.0..=1.0).contains(within)));
}

#[test]
fn whether_a_sentence_names_a_trip_is_known_without_any_record() {
    assert!(names_a_trip("the Bangalore trip"));
    assert!(!names_a_trip("what is on today"));
    assert!(!names_a_trip("trip"));
}

// ── part 2b: the trip says only what is true ──

fn brief_events() -> Vec<Event> {
    vec![
        ev("Flight to Bangalore", "", d(2027, 1, 9), d(2027, 1, 9)),
        whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 18)),
        ev("Dinner", "Karavalli, Bangalore", d(2027, 1, 10), d(2027, 1, 10)),
        ev("Stay", "Whitefield, Bangalore 560066, India", d(2027, 1, 11), d(2027, 1, 13)),
        ev("Mysore Palace", "Mysore Palace, Mysore", d(2027, 1, 14), d(2027, 1, 14)),
        whole("Coorg", d(2027, 1, 15), d(2027, 1, 17)),
        ev("Flight home", "", d(2027, 1, 18), d(2027, 1, 18)),
    ]
}

fn brief() -> Trip {
    let notes = [note("Packing for Bangalore", "socks"), note("Notes for Ravi", "Bangalore is hot. Bring water to Bangalore.")];
    let files = [file("Mysore palace tickets.pdf"), file("Bangalore boarding pass.pdf")];
    trip(run("the Bangalore trip", &brief_events(), &notes, &files, now()))
}

#[test]
fn the_records_of_the_review_say_what_is_true() {
    let t = brief();
    assert_eq!(t.sentence, "Ten days, three places. No notes or files for Coorg yet.");
    assert_eq!(names(&t), ["Home", "Bangalore", "Mysore", "Coorg", "Bangalore", "Home"]);
}

#[test]
fn a_place_is_lacking_by_what_a_title_or_name_names_not_by_the_day_it_hangs_on() {
    // Both papers name Bangalore and hang on a day of Mysore: Bangalore is not lacking.
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14)), ev("Palace", "Mysore", d(2027, 2, 12), d(2027, 2, 12))];
    let notes = [note("Bangalore", "on 12 Feb")];
    let files = [file("Bangalore.pdf")];
    let t = trip(run("the Bangalore trip", &events, &notes, &files, now()));
    assert!(t.sentence.contains("No notes or files for Mysore yet."), "{}", t.sentence);
    assert!(!t.sentence.contains("for Bangalore"), "{}", t.sentence);
    // And one more than is drawn still counts.
    let many: Vec<File> = (0..20).map(|i| file(&format!("Bangalore {i}.pdf"))).collect();
    let t = trip(run("the Bangalore trip", &events, &[], &many, now()));
    assert!(!t.sentence.contains("for Bangalore"), "{}", t.sentence);
}

#[test]
fn a_place_is_counted_once_by_its_name() {
    let t = brief();
    assert!(t.sentence.starts_with("Ten days, three places."), "{}", t.sentence);
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 13)), ev("Dinner", "Hotel, Mysore", d(2027, 2, 11), d(2027, 2, 11)), ev("Dinner", "Hotel, Coorg", d(2027, 2, 12), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
    assert_eq!(names(&t), ["Bangalore", "Mysore", "Coorg", "Bangalore"]);
    assert!(t.sentence.starts_with("Four days, three places."), "{}", t.sentence);
}

#[test]
fn a_location_that_is_no_place_nobody_travels_to_is_none() {
    let cases: &[(&str, Option<&str>)] = &[
        ("https://zoom.us/j/123456", None),
        ("http://meet.google.com/abc-defg", None),
        ("www.example.com/room", None),
        ("Zoom", None),
        ("Google Meet", None),
        ("Microsoft Teams", None),
        ("Webex", None),
        ("Phone", None),
        ("Call", None),
        ("Online", None),
        ("Office", None),
        ("Home", None),
        ("Conference Room 4", None),
        ("Meeting Room", None),
        ("TBD", None),
        ("Office, Bangalore", Some("Bangalore")),
        ("Mysore, Karnataka, India", Some("Mysore")),
        ("Whitefield, Bangalore 560066, India", Some("Bangalore")),
        ("Sydney NSW", Some("Sydney")),
        ("Sydney NSW, Australia", Some("Sydney")),
        ("Austin, TX", Some("Austin")),
        ("Portland, OR, USA", Some("Portland")),
        ("New York", Some("New York")),
        ("New York, NY", Some("New York")),
        ("Toronto, Ontario, Canada", Some("Toronto")),
        ("Munich, Bavaria, Germany", Some("Munich")),
        ("Leeds, England, UK", Some("Leeds")),
        ("221B Baker Street, London, UK", Some("London")),
        ("Karnataka, India", Some("Karnataka")),
        ("Mysore", Some("Mysore")),
        ("Lalitha Mahal, Mysore", Some("Mysore")),
        ("12 MG Road, Bangalore 560001", Some("Bangalore")),
        ("560001", None),
        ("", None),
    ];
    for (loc, want) in cases {
        assert_eq!(crate::places::town(loc).as_deref(), *want, "{loc}");
    }
}

#[test]
fn a_whole_day_title_is_a_place_only_when_something_else_names_it_or_it_is_a_known_town() {
    let span = whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 14));
    for title in ["Good Friday", "Rent Due", "Team Offsite", "Pay Taxes"] {
        let events = [span.clone(), whole(title, d(2027, 2, 11), d(2027, 2, 11))];
        let t = trip(run("the Bangalore trip", &events, &[], &[], now()));
        assert_eq!(names(&t), ["Bangalore"], "{title}");
    }
    // The same titles, when a note or a file names them, or a location does, are places.
    let events = [span.clone(), whole("Hampi", d(2027, 2, 11), d(2027, 2, 12))];
    assert_eq!(names(&trip(run("the Bangalore trip", &events, &[], &[], now()))), ["Bangalore", "Hampi", "Bangalore"], "a known town");
    let events = [span.clone(), whole("Kudremukh", d(2027, 2, 11), d(2027, 2, 12))];
    assert_eq!(names(&trip(run("the Bangalore trip", &events, &[], &[], now()))), ["Bangalore"], "unknown");
    assert_eq!(names(&trip(run("the Bangalore trip", &events, &[note("Kudremukh trek", "")], &[], now()))), ["Bangalore", "Kudremukh", "Bangalore"], "a note names it");
    assert_eq!(names(&trip(run("the Bangalore trip", &events, &[], &[file("Kudremukh permit.pdf")], now()))), ["Bangalore", "Kudremukh", "Bangalore"], "a file names it");
    let with_location = [span.clone(), whole("Kudremukh", d(2027, 2, 11), d(2027, 2, 12)), ev("Stay", "Camp, Kudremukh", d(2027, 2, 13), d(2027, 2, 13))];
    assert!(names(&trip(run("the Bangalore trip", &with_location, &[], &[], now()))).contains(&"Kudremukh"), "a location names it");
    let own_title = [whole("Bangalore and Kudremukh trip", d(2027, 2, 10), d(2027, 2, 14)), whole("Kudremukh", d(2027, 2, 11), d(2027, 2, 12))];
    assert!(names(&trip(run("the Bangalore trip", &own_title, &[], &[], now()))).contains(&"Kudremukh"), "the trip's own title names it");
}

#[test]
fn a_span_is_a_whole_day_event_or_one_of_twenty_four_hours() {
    // A night flight touches two days: it is not the trip.
    let night = Event { title: "Night flight to Goa".into(), location: String::new(), start: Some(d(2027, 2, 10)), end: Some(d(2027, 2, 11)), all_day: false, long: false };
    let later = ev("Dinner in Goa", "Goa", d(2027, 2, 12), d(2027, 2, 12));
    let t = trip(run("the Goa trip", &[night.clone(), later], &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 12)), "joined as single days, not taken as a span of its own");
    let lone = trip(run("the Goa trip", &[night.clone()], &[], &[], now()));
    assert_eq!((lone.from, lone.to), (d(2027, 2, 10), d(2027, 2, 11)));
    let far = ev("Dinner in Goa", "Goa", d(2027, 2, 20), d(2027, 2, 20));
    let t = trip(run("the Goa trip", &[night.clone(), far.clone()], &[], &[], now()));
    assert_eq!(t.to, d(2027, 2, 11), "the dinner nine days on is not within three days of the flight");
    let long = Event { long: true, ..night };
    let t = trip(run("the Goa trip", &[long, far], &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 2, 10), d(2027, 2, 11)));
    // The calendar's own text: 24 hours or more is long, less is not.
    assert!(event_from("Villa in Goa", "", "2027-02-10T10:00:00", "2027-02-11T10:00:00", false).long);
    assert!(!event_from("Night flight", "", "2027-02-10T22:00:00", "2027-02-11T03:00:00", false).long);
    assert!(event_from("Goa", "", "2027-02-10", "2027-02-12", true).long);
}

#[test]
fn a_paper_hangs_at_the_picture_s_own_place_not_the_calendar_s_day() {
    let t = brief();
    let hangs = |name: &str| {
        let th = t.things.iter().find(|x| x.name.starts_with(name)).unwrap();
        (t.places[th.place].name.clone(), th.place)
    };
    // The tickets name the Mysore Palace event of the 14th; Mysore is the third stop of six, Coorg the fourth.
    assert_eq!(hangs("Mysore palace tickets"), ("Mysore".to_string(), 2));
    // A paper that names only the trip hangs at the place of that name, not at Home and not on the first day of the calendar.
    assert_eq!(hangs("Bangalore boarding pass").0, "Bangalore");
    assert_eq!(hangs("Packing for Bangalore").0, "Bangalore");
    assert!(t.things.iter().all(|x| !t.places[x.place].home), "nothing hangs over Home");
    assert!(t.things.iter().all(|x| (0.0..=1.0).contains(&x.within)));
}

#[test]
fn at_most_four_hang_at_a_place_and_the_rest_are_said_with_it() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12)), ev("Palace", "Mysore", d(2027, 2, 12), d(2027, 2, 12))];
    let files: Vec<File> = (0..7).map(|i| file(&format!("Mysore ticket {i}.pdf"))).collect();
    let t = trip(run("the Bangalore trip", &events, &[], &files, now()));
    let at = t.places.iter().position(|p| p.name == "Mysore").unwrap();
    assert_eq!(t.things.iter().filter(|x| x.place == at).count(), 4);
    assert_eq!(t.places[at].more, 3);
    assert_eq!(t.more_things, 3);
    assert!(t.places.iter().enumerate().all(|(i, p)| i == at || p.more == 0));
}

#[test]
fn the_name_is_found_in_the_ways_it_is_written() {
    let maldives = [whole("Maldives trip", d(2027, 2, 10), d(2027, 2, 14))];
    assert_eq!(trip(run("trip to the Maldives", &maldives, &[], &[], now())).from, d(2027, 2, 10));
    let york = [whole("New York", d(2027, 2, 10), d(2027, 2, 14))];
    assert_eq!(trip(run("the New York City trip", &york, &[], &[], now())).from, d(2027, 2, 10));
    assert_eq!(trip(run("trip to New York City", &york, &[], &[], now())).from, d(2027, 2, 10));
    for said in ["bank holiday", "the bank holiday", "don't trip", "I don't want a trip", "not going to Bangalore", "I am not going on the Bangalore trip", "public holiday"] {
        assert!(matches!(run(said, &[], &[], &[], now()), Found::NotATrip), "{said}");
        assert!(!names_a_trip(said), "{said}");
    }
}

#[test]
fn a_search_over_a_thousand_events_and_four_hundred_long_notes_is_linear() {
    let events: Vec<Event> = (0..1000).map(|i| ev(&format!("Meeting {i}"), "Room 4", d(2027, 1, 1) + (i % 300), d(2027, 1, 1) + (i % 300))).chain([whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 18))]).collect();
    let text = "word ".repeat(4000);
    let notes: Vec<Note> = (0..400).map(|i| note(&format!("Note {i}"), &text)).collect();
    let files: Vec<File> = (0..5000).map(|i| file(&format!("file {i}.pdf"))).collect();
    let began = std::time::Instant::now();
    let _ = run("the Bangalore trip", &events, &notes, &files, now());
    eprintln!("a thousand events, four hundred long notes, five thousand files: {:?}", began.elapsed());
    assert!(began.elapsed() < std::time::Duration::from_millis(200), "{:?}", began.elapsed());
}

#[test]
fn the_worst_case_for_the_search_is_linear_too() {
    // A thousand events in the span, and four hundred long notes that all name the trip and repeat the words of the events.
    let mut events: Vec<Event> = (0..1000).map(|i| ev(&format!("Meeting {i}"), "Room 4", d(2027, 1, 9) + (i % 10), d(2027, 1, 9) + (i % 10))).collect();
    events.push(whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 18)));
    let text = "meeting Bangalore ".repeat(1200);
    let notes: Vec<Note> = (0..400).map(|i| note(&format!("Bangalore notes {i}"), &text)).collect();
    let began = std::time::Instant::now();
    let t = trip(run("the Bangalore trip", &events, &notes, &[], now()));
    eprintln!("worst case: {:?}", began.elapsed());
    // Not the reviewer's case (above, under 200 ms) but the worst one: it only has to stay out of the squares.
    assert!(began.elapsed() < std::time::Duration::from_millis(500), "{:?}", began.elapsed());
    assert_eq!(t.things.len(), crate::MOST_AT_A_PLACE, "four at the one place");
}

// ── review of 67dd5fd35: two wrong sentences, and the places they stand on ──

/// A note is found when its text names the trip's places twice in all, and so it counts for each place it names, once or twice.
#[test]
fn a_note_found_by_two_places_counts_for_both_of_them() {
    let events = [whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 13)), ev("Coorg stay", "Coorg, Karnataka", d(2027, 1, 10), d(2027, 1, 11))];
    let notes = [note("Both", "Coorg and Bangalore once each")];
    let t = trip(run("the Bangalore trip", &events, &notes, &[], now()));
    assert!(names(&t).contains(&"Coorg"), "{:?}", names(&t));
    assert!(!t.sentence.contains("No notes or files"), "{}", t.sentence);
    assert_eq!(t.things.len(), 1, "the note hangs once");
}

/// ... but a note that names one place once is not found at all: the rule for being found is as it was.
#[test]
fn a_note_that_names_one_place_once_is_not_found() {
    let events = [whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 13)), ev("Coorg stay", "Coorg, Karnataka", d(2027, 1, 10), d(2027, 1, 11))];
    let t = trip(run("the Bangalore trip", &events, &[note("Coorg", "once Coorg")], &[], now()));
    assert_eq!(t.things.len(), 1, "its title names a place: that is found");
    let t = trip(run("the Bangalore trip", &events, &[note("Packing", "Coorg only once")], &[], now()));
    assert!(t.things.is_empty(), "{:?}", t.things);
}

/// The full name is looked for first, the short one only when nothing has the full: "Oklahoma City" is not any "Oklahoma".
#[test]
fn the_full_name_of_a_city_is_searched_before_the_short_one() {
    let events = [ev("Call with Oklahoma office", "", d(2027, 1, 2), d(2027, 1, 2)), whole("Oklahoma City trip", d(2027, 1, 9), d(2027, 1, 12))];
    let t = trip(run("trip to Oklahoma City", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 1, 9), d(2027, 1, 12)), "{}", t.sentence);
    assert!(t.sentence.starts_with("Four days"), "{}", t.sentence);
    // "Mexico City" is not caught by "New Mexico" when the person has a Mexico City trip.
    let events = [whole("New Mexico hike", d(2027, 1, 3), d(2027, 1, 5)), whole("Mexico City trip", d(2027, 1, 20), d(2027, 1, 22))];
    let t = trip(run("trip to Mexico City", &events, &[], &[], now()));
    assert_eq!((t.from, t.to), (d(2027, 1, 20), d(2027, 1, 22)));
    // With nothing at the full name, the short one still finds it, as before.
    let events = [whole("New York trip", d(2027, 1, 9), d(2027, 1, 12))];
    assert_eq!(trip(run("trip to New York City", &events, &[], &[], now())).from, d(2027, 1, 9));
}

/// "New York City" and "New York" are one place.
#[test]
fn the_city_and_its_short_name_are_one_place() {
    let events = [whole("New York City trip", d(2027, 1, 9), d(2027, 1, 12)), ev("Lunch", "New York, NY 10001, USA", d(2027, 1, 10), d(2027, 1, 10))];
    let t = trip(run("the New York City trip", &events, &[], &[], now()));
    assert_eq!(names(&t).len(), 1, "{:?}", names(&t));
    assert_eq!(t.places[0].days, 4);
    assert_eq!(t.more_places, 0);
}

/// One city of two names is one place, shown as the person's own event writes it.
#[test]
fn the_old_and_the_new_names_of_a_city_are_one_place() {
    for (said, other, written) in [("Bangalore", "Bengaluru, Karnataka", "Bengaluru"), ("Mumbai", "Bombay", "Bombay"), ("Chennai", "Madras", "Madras"), ("Kolkata", "Calcutta, West Bengal", "Calcutta"), ("Mysore", "Mysuru", "Mysuru")] {
        let events = [whole(&format!("{said} trip"), d(2027, 1, 9), d(2027, 1, 13)), ev("Dinner", other, d(2027, 1, 10), d(2027, 1, 10))];
        let t = trip(run(&format!("the {said} trip"), &events, &[], &[], now()));
        assert_eq!(names(&t), vec![written], "{said}");
        assert_eq!(t.places[0].days, 5, "{said}");
    }
    // ... and two places that merely share a first letter are two.
    let events = [whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 13)), ev("Dinner", "Mysuru", d(2027, 1, 10), d(2027, 1, 10))];
    assert!(names(&trip(run("the Bangalore trip", &events, &[], &[], now()))).len() >= 2);
}

/// The town of a location: "Washington, DC" is a city and the part before it is not the town.
#[test]
fn washington_dc_is_washington_and_online_is_no_place() {
    assert_eq!(places::town("Smithsonian, Washington, DC").as_deref(), Some("Washington"));
    assert_eq!(places::town("Washington, DC").as_deref(), Some("Washington"));
    assert_eq!(places::town("Seattle, Washington, USA").as_deref(), Some("Seattle"));
    assert_eq!(places::town("Mysore Palace, Mysore, Karnataka, India").as_deref(), Some("Mysore"));
    assert_eq!(places::town("New York, NY 10001, USA").as_deref(), Some("New York"));
    for none in ["Online", "online", "Online, India", "Zoom, Online", "Meeting room, Online"] {
        assert_eq!(places::town(none), None, "{none}");
    }
    // A whole-day title "Online" is no place either.
    let events = [whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 13)), whole("Online", d(2027, 1, 10), d(2027, 1, 11))];
    assert_eq!(names(&trip(run("the Bangalore trip", &events, &[note("x", "Online online")], &[], now()))), vec!["Bangalore"]);
}

// ── a place carries every spelling it has, and papers and events are searched by each ──

/// The trip found by its full name ("New York City") has a note that says "New York": found, and it counts.
#[test]
fn a_note_that_has_the_short_name_of_the_city_is_found_and_counts() {
    let events = [whole("New York City trip", d(2027, 1, 9), d(2027, 1, 12))];
    let t = trip(run("the New York City trip", &events, &[note("New York food", "where to eat")], &[], now()));
    assert_eq!(t.things.len(), 1, "{:?}", t.things);
    assert!(!t.sentence.contains("No notes or files"), "{}", t.sentence);
}

/// Bangalore, Coorg, then lunch in "Bengaluru, India": a note "Bengaluru guide" counts for Bangalore; only Coorg is lacking.
#[test]
fn a_note_with_the_other_name_of_a_city_counts_for_it() {
    let events = [
        whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 13)),
        ev("Coorg stay", "Coorg, Karnataka", d(2027, 1, 10), d(2027, 1, 11)),
        ev("Lunch", "Bengaluru, India", d(2027, 1, 12), d(2027, 1, 12)),
    ];
    let t = trip(run("the Bangalore trip", &events, &[note("Bengaluru guide", "buses and coffee")], &[], now()));
    assert_eq!(t.things.len(), 1);
    assert!(t.sentence.contains("for Coorg yet"), "{}", t.sentence);
    assert!(!t.sentence.contains("Bangalore yet") && !t.sentence.contains("Bengaluru yet") && !t.sentence.contains("Bangalore and"), "{}", t.sentence);
    // ... and an event that says Bengaluru is the trip's too, whichever is said.
    let events = [ev("Bengaluru offsite", "Bengaluru", d(2027, 1, 9), d(2027, 1, 13))];
    assert_eq!(trip(run("the Bangalore trip", &events, &[], &[], now())).from, d(2027, 1, 9));
}

/// The full name has only a past date: the short name is tried too, and January is the trip.
#[test]
fn a_past_dinner_does_not_hide_the_coming_trip_of_the_short_name() {
    let events = [ev("Dinner", "New York City", d(2026, 12, 1), d(2026, 12, 1)), whole("New York trip", d(2027, 1, 9), d(2027, 1, 12))];
    assert_eq!(trip(run("trip to New York City", &events, &[], &[], now())).from, d(2027, 1, 9));
    // With nothing coming, the past one is still the trip, as before.
    let events = [ev("Dinner", "New York City", d(2026, 12, 20), d(2026, 12, 20))];
    assert_eq!(trip(run("trip to New York City", &events, &[], &[], now())).from, d(2026, 12, 20));
}

#[test]
fn washington_dc_with_dots_is_washington() {
    assert_eq!(places::town("Washington, D.C.").as_deref(), Some("Washington"));
    assert_eq!(places::town("Smithsonian, Washington, D.C.").as_deref(), Some("Washington"));
    assert_eq!(places::town("Smithsonian, Washington, D.C., USA").as_deref(), Some("Washington"));
}

/// An event found by the short name alone needs a travel word, a whole day or a location: a call is no trip.
#[test]
fn a_call_that_has_the_short_name_is_no_trip() {
    let call = ev("Call with New York office", "", d(2027, 1, 12), d(2027, 1, 12));
    assert!(matches!(run("trip to New York City", &[call.clone()], &[], &[], now()), Found::NoDates(_)));
    for (event, what) in [
        (whole("New York", d(2027, 1, 12), d(2027, 1, 14)), "a whole day"),
        (ev("Dinner", "New York, USA", d(2027, 1, 12), d(2027, 1, 12)), "a location"),
        (ev("New York flight", "", d(2027, 1, 12), d(2027, 1, 12)), "a travel word"),
    ] {
        assert!(matches!(run("trip to New York City", &[event], &[], &[], now()), Found::Trip(_)), "{what}");
    }
}

// ── #1985 part 3: the sentence that is only a trip, said from anywhere ──

#[test]
fn only_a_trip_said_is_a_phrase_for_the_instant_lane() {
    for (said, name) in [
        ("I'm planning the Bangalore trip", "Bangalore"),
        ("the Bangalore trip", "Bangalore"),
        ("show me the Bangalore trip", "Bangalore"),
        ("trip to the Maldives", "Maldives"),
        ("our Goa holiday", "Goa"),
        ("Bangalore trip", "Bangalore"),
        ("my trip to Goa", "Goa"),
        ("open the Bangalore trip", "Bangalore"),
        ("go to the Bangalore trip", "Bangalore"),
        ("please show me the Bangalore trip", "Bangalore"),
        ("the Bangalore trip please", "Bangalore"),
        ("Please open the Bangalore trip, please", "Bangalore"),
        ("I am planning the Bangalore trip", "Bangalore"),
        ("the New Delhi trip", "New Delhi"),
    ] {
        assert_eq!(phrase_name(said).as_deref(), Some(name), "{said}");
    }
}

#[test]
fn a_message_that_has_a_trip_in_it_is_not_a_phrase() {
    for said in [
        "send the Bangalore trip to Ravi",
        "write me an itinerary for the Bangalore trip and email it to Dana",
        "remind me about the Bangalore trip tomorrow",
        "I am not going on the Bangalore trip",
        "the bank holiday",
        "don't trip",
        "",
        "the Bangalore trip\nand then the Goa trip",
        "plan the Bangalore trip, book flights, find hotels and tell me the weather there",
    ] {
        assert_eq!(phrase_name(said), None, "{said:?}");
    }
}

#[test]
fn a_question_a_job_or_a_word_about_the_trip_is_the_minds_and_not_a_phrase() {
    for said in [
        "plan the Bangalore trip",
        "plan a family trip to Goa for next summer",
        "find me a Goa holiday",
        "what's the plan for my Goa trip?",
        "is the Bangalore trip next weekend?",
        "the Bangalore trip is great",
        "What's the Bangalore trip?",
        "show me the Bangalore trip?",
        "book the Bangalore trip",
        "look for the Bangalore trip",
        "when is the Bangalore trip",
        "the Bangalore trip next weekend",
        "the family trip",
        "the Christmas holiday",
        "our Diwali holiday",
    ] {
        assert_eq!(phrase_name(said), None, "{said:?}");
    }
}

// ── #1985 part 3 of "say it from anywhere": names ──

#[test]
fn the_large_name_is_as_the_calendar_writes_it_and_not_as_it_was_typed() {
    let events = [whole("Bangalore trip", d(2027, 1, 9), d(2027, 1, 12))];
    for said in ["the bangalore trip", "the BANGALORE trip", "the Bangalore trip"] {
        assert_eq!(trip(run(said, &events, &[], &[], now())).name, "Bangalore", "{said}");
    }
    // Found in a location, the name is the location's own.
    let events = [whole("Stay", d(2027, 1, 9), d(2027, 1, 12)), ev("Dinner", "Karavalli, Mysore", d(2027, 1, 10), d(2027, 1, 10))];
    assert_eq!(trip(run("trip to mysore", &events, &[], &[], now())).name, "Mysore");
    // The other name of a city: the one the person's own event uses.
    let events = [whole("Bengaluru trip", d(2027, 1, 9), d(2027, 1, 12))];
    assert_eq!(trip(run("the bangalore trip", &events, &[], &[], now())).name, "Bengaluru");
}

#[test]
fn york_does_not_take_new_york_and_new_york_is_still_new_york() {
    let new_york = [whole("New York trip", d(2027, 1, 9), d(2027, 1, 12))];
    assert!(matches!(run("trip to York", &new_york, &[], &[], now()), Found::NoDates(_)), "York is not New York");
    let both = [whole("New York trip", d(2027, 1, 9), d(2027, 1, 12)), whole("York trip", d(2027, 3, 1), d(2027, 3, 3))];
    let t = trip(run("trip to York", &both, &[], &[], now()));
    assert_eq!((t.from, t.name.as_str()), (d(2027, 3, 1), "York"));
    assert_eq!(trip(run("trip to New York", &both, &[], &[], now())).from, d(2027, 1, 9));
    // Notes and files too: "New York food" is not about York.
    let york = [whole("York trip", d(2027, 3, 1), d(2027, 3, 3))];
    let t = trip(run("trip to York", &york, &[note("New York food", "x"), note("York walls", "x")], &[file("New_York_ticket.pdf")], now()));
    assert_eq!(t.things.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["York walls"], "{:?}", t.things);
}

#[test]
fn the_short_name_without_city_is_for_the_names_that_are_used_so_only() {
    // Used so: New York City is New York.
    let events = [whole("New York trip", d(2027, 1, 9), d(2027, 1, 12))];
    assert_eq!(trip(run("trip to New York City", &events, &[], &[], now())).from, d(2027, 1, 9));
    // Not used so: nobody's Oklahoma is Oklahoma City, and Salt Lake City is not Salt Lake.
    let oklahoma = [whole("Oklahoma", d(2027, 1, 12), d(2027, 1, 14))];
    assert!(matches!(run("trip to Oklahoma City", &oklahoma, &[], &[], now()), Found::NoDates(_)));
    let salt = [whole("Salt Lake", d(2027, 1, 12), d(2027, 1, 14))];
    assert!(matches!(run("trip to Salt Lake City", &salt, &[], &[], now()), Found::NoDates(_)));
    let full = [whole("Oklahoma City trip", d(2027, 1, 12), d(2027, 1, 14))];
    assert_eq!(trip(run("trip to Oklahoma City", &full, &[], &[], now())).from, d(2027, 1, 12));
    // As places: "Oklahoma" and "Oklahoma City" are two, "New York" and "New York City" are one.
    assert!(!names::same_place("Oklahoma", "Oklahoma City"));
    assert!(names::same_place("New York", "New York City"));
}

#[test]
fn an_event_that_could_not_be_read_does_not_hide_a_coming_trip() {
    let unreadable = Event { title: "New York City dinner".into(), location: String::new(), start: None, end: None, all_day: false, long: false };
    let events = [unreadable, whole("New York trip", d(2027, 1, 9), d(2027, 1, 12))];
    let t = trip(run("trip to New York City", &events, &[], &[], now()));
    assert_eq!(t.from, d(2027, 1, 9));
    assert!(t.unread >= 1 && t.sentence.contains("could not be read"), "{}", t.sentence);
}
