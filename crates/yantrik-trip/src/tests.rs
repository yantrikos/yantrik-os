use super::*;

fn d(y: i64, m: i64, day: i64) -> Day {
    date(y, m, day)
}

fn ev(title: &str, location: &str, from: Day, to: Day) -> Event {
    Event { title: title.into(), location: location.into(), start: Some(from), end: Some(to), all_day: false }
}

fn whole(title: &str, from: Day, to: Day) -> Event {
    Event { title: title.into(), location: String::new(), start: Some(from), end: Some(to), all_day: true }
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
    assert_eq!(t.more_places, 4, "nine places found, five drawn between the two homes");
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
fn accents_are_folded_for_matching_and_kept_as_written() {
    let events = [ev("Voo para Sao Paulo", "", d(2027, 2, 10), d(2027, 2, 10)), ev("Hotel", "Rua X, São Paulo", d(2027, 2, 10), d(2027, 2, 10))];
    let t = trip(run("the São Paulo trip", &events, &[], &[], now()));
    assert_eq!(t.name, "São Paulo");
    assert_eq!(t.places[0].name, "São Paulo");
    let t = trip(run("the Sao Paulo trip", &events, &[], &[], now()));
    assert_eq!(t.name, "Sao Paulo", "as the person wrote it");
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
    let m = |i: usize| t.things.iter().find(|x| x.of == Of::Note(i)).unwrap().moment;
    assert_eq!(m(2), 0.0);
    assert!((m(0) - 1.0).abs() < 1e-6);
    assert!((m(3) - 0.25).abs() < 1e-6);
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
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let notes: Vec<Note> = (0..15).map(|i| note(&format!("Bangalore {i}"), "")).collect();
    let t = trip(run("the Bangalore trip", &events, &notes, &[file("Bangalore.pdf"), file("Bangalore tickets.pdf")], now()));
    assert_eq!(t.things.len(), 12);
    assert_eq!(t.more_things, 5);
}

#[test]
fn newer_files_are_kept_when_there_are_too_many() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let files: Vec<File> = (0..14).map(|i| File { name: format!("Bangalore {i}.pdf"), changed: i }).collect();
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
    let bad = Event { title: "Bangalore trip".into(), location: String::new(), start: None, end: None, all_day: false };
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
fn for_the_picture_gives_days_and_moments() {
    let events = [whole("Bangalore trip", d(2027, 2, 10), d(2027, 2, 12))];
    let t = trip(run("the Bangalore trip", &events, &[note("Bangalore", "")], &[file("Bangalore.pdf")], now()));
    let (days, things) = t.for_picture();
    assert_eq!(days, vec![3.0]);
    assert_eq!(things.len(), 2);
    assert!(things.iter().any(|(_, note)| *note) && things.iter().any(|(_, note)| !*note));
}

#[test]
fn whether_a_sentence_names_a_trip_is_known_without_any_record() {
    assert!(names_a_trip("the Bangalore trip"));
    assert!(!names_a_trip("what is on today"));
    assert!(!names_a_trip("trip"));
}
