use crate::host::{Asked, Host, Opening, OUT_LINE_CHARS};
use crate::reader::{Dropped, Heard, Reader};
use std::path::PathBuf;
use yantrik_river::record::Guard;
use yantrik_trip::{date, find, Event, File, Found, Note, Of, Records};

fn heard(line: &str) -> Heard {
    Reader::new(format!("{line}\n").into_bytes().as_slice()).next_heard()
}

fn events() -> Vec<Event> {
    let e = |title: &str, loc: &str, a: i64, b: i64, all| Event { title: title.into(), location: loc.into(), start: Some(date(2027, 2, a)), end: Some(date(2027, 2, b)), all_day: all, long: all || b > a };
    vec![e("Bangalore trip", "", 10, 14, true), e("Stay", "Lalitha Mahal, Mysore", 12, 13, false)]
}

fn notes() -> Vec<Note> {
    vec![Note { title: "Bangalore packing".into(), text: "SECRET words of a note".into() }, Note { title: "Mysore".into(), text: "x".into() }]
}

fn files() -> Vec<File> {
    vec![File { name: "Bangalore_ticket.pdf".into(), changed: 1 }]
}

fn found() -> Found {
    find("the Bangalore trip", &Records { events: &events(), notes: &notes(), files: &files() }, date(2027, 1, 1))
}

fn path_of(of: Of) -> Option<PathBuf> {
    match of {
        Of::File(i) => Some(PathBuf::from(format!("/home/someone/Documents/secret-folder/file{i}.pdf"))),
        Of::Note(_) => None,
    }
}

/// The number of the look every test below is answering.
const LOOK: u64 = 4;

fn open_host() -> Host {
    let mut h = Host::new();
    // The person asked for look 4 (they have only to be waiting for it).
    h.asked(&format!(r#"{{"v":1,"say":"look","look":{LOOK},"text":"the Bangalore trip"}}"#), 1_000, Guard::Open);
    h
}

#[test]
fn a_look_is_accepted_when_open_at_most_once_a_second_and_at_most_200_characters() {
    let mut h = open_host();
    let line = r#"{"v":1,"say":"look","look":5,"text":"the Bangalore trip"}"#;
    let Asked::Look { look, text, looking, .. } = h.asked(line, 5_000, Guard::Open) else { panic!("a look") };
    assert_eq!((look, text.as_str()), (5, "the Bangalore trip"));
    assert_eq!(heard(&looking), Heard::Looking(5), "said at once, with its number");
    assert!(matches!(h.asked(line, 5_500, Guard::Open), Asked::Nothing), "not twice in a second");
    assert!(matches!(h.asked(line, 6_000, Guard::Open), Asked::Look { .. }));
    let long = format!(r#"{{"v":1,"say":"look","look":6,"text":"{}"}}"#, "a".repeat(201));
    assert!(matches!(h.asked(&long, 20_000, Guard::Open), Asked::Nothing), "too long");
    let ok = format!(r#"{{"v":1,"say":"look","look":7,"text":"{}"}}"#, "a".repeat(200));
    assert!(matches!(h.asked(&ok, 30_000, Guard::Open), Asked::Look { .. }));
    for bad in ["", "{", r#"{"v":2,"say":"look","look":1,"text":"x"}"#, r#"{"v":1,"say":"look","look":1}"#, r#"{"v":1,"say":"look","look":1,"text":"   "}"#, r#"{"v":1,"say":"other","look":1,"text":"x"}"#, r#"{"v":1,"say":"look","text":"no number"}"#, "look x"] {
        assert!(matches!(h.asked(bad, 90_000, Guard::Open), Asked::Nothing), "{bad:?}");
    }
}

#[test]
fn private_mode_and_the_lock_give_no_look_at_all() {
    for g in [Guard::Private, Guard::Locked] {
        let mut h = open_host();
        assert!(matches!(h.asked(r#"{"v":1,"say":"look","look":1,"text":"the Bangalore trip"}"#, 5_000, g), Asked::Nothing));
    }
}

#[test]
fn the_trip_is_numbers_and_short_words_with_no_path_and_no_text_of_a_note() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert!(!line.contains('\n') && line.len() < crate::MAX_LINE);
    for secret in ["/home", "secret-folder", "SECRET", "pdf", ".md"] {
        assert!(!line.contains(secret), "{secret} in {line}");
    }
    let Heard::Trip(t) = heard(line) else { panic!("a trip: {line}") };
    assert_eq!(t.name, "Bangalore");
    assert_eq!(t.places.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Bangalore", "Mysore", "Bangalore"]);
    assert_eq!(t.places[1].dates, "12 to 13 Feb");
    assert_eq!(t.places[1].days, 2);
    assert_eq!(t.things.len(), 3);
    assert!(t.things.iter().all(|x| x.kind == "note" || x.kind == "file"));
    assert!(t.sentence.starts_with("Five days, two places."), "Bangalore, Mysore, Bangalore is two places, not three stops: {}", t.sentence);
    let numbers: Vec<u32> = t.places.iter().map(|p| p.open).chain(t.things.iter().map(|x| x.open)).collect();
    let mut sorted = numbers.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), numbers.len(), "each has a number of its own");
}

#[test]
fn a_number_opens_what_it_was_handed_out_for_and_nothing_else() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    let seq = t.seq;
    let ask = |n: u32| h.resolve_trip(&format!("trip {seq} {n}\n"));
    assert_eq!(ask(t.places[0].open), Some(Opening::Calendar));
    let note = t.things.iter().find(|x| x.kind == "note").unwrap();
    assert_eq!(ask(note.open), Some(Opening::Note));
    let file = t.things.iter().find(|x| x.kind == "file").unwrap();
    assert_eq!(ask(file.open), Some(Opening::File(PathBuf::from("/home/someone/Documents/secret-folder/file0.pdf"))));
    assert_eq!(ask(999), None, "a number that was not handed out");
    assert_eq!(h.resolve_trip(&format!("trip {} 0", seq + 1)), None, "a day that was not written");
    for bad in ["", "trip", "trip x 0", "trip 1", "open 1 0", "trip 1 0 0", "trip -1 0"] {
        assert_eq!(h.resolve_trip(bad), None, "{bad:?}");
    }
}

#[test]
fn a_newer_trip_replaces_the_numbers_of_an_older_one() {
    let mut h = open_host();
    let a = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(first) = heard(&a[0]) else { panic!() };
    let b = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(second) = heard(&b[0]) else { panic!() };
    assert!(second.seq > first.seq);
    assert_eq!(h.resolve_trip(&format!("trip {} {}", first.seq, first.places[0].open)), None);
    assert_eq!(h.resolve_trip(&format!("trip {} {}", second.seq, second.places[0].open)), Some(Opening::Calendar));
}

#[test]
fn the_guard_is_looked_at_again_right_before_the_line_is_written() {
    for (later, said) in [(Guard::Private, "private"), (Guard::Locked, "")] {
        let mut h = open_host();
        let lines = h.reply(LOOK, Guard::Open, &move || later, &found(), &path_of);
        assert!(lines.iter().all(|l| !l.contains("Bangalore") && !l.contains("Mysore")), "{lines:?}");
        if said.is_empty() {
            assert_eq!(lines.iter().map(|l| heard(l)).collect::<Vec<_>>(), vec![Heard::River], "locked: the picture only goes home, with nothing in the line");
        } else {
            assert_eq!(lines.iter().map(|l| heard(l)).collect::<Vec<_>>(), vec![Heard::Private]);
        }
        assert_eq!(h.resolve_trip("trip 1 0"), None);
    }
}

#[test]
fn a_trip_that_was_showing_is_forgotten_with_private_mode_and_the_lock() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    let said = format!("trip {} {}", t.seq, t.places[0].open);
    assert!(h.resolve_trip(&said).is_some());
    // The day's own line carries Private mode to the app (which goes back to the river by itself).
    let built = yantrik_river::record::build(&yantrik_river::record::Records { events: yantrik_river::record::Source::Read(vec![]), unread_events: 0, promises: yantrik_river::record::Source::Read(vec![]), mail: yantrik_river::record::Source::Read(vec![]), made: yantrik_river::record::Source::Read(vec![]) }, 600.0, Guard::Private);
    let out = h.lines(10, Guard::Private, &built, &|_| true);
    assert_eq!(out.iter().map(|l| heard(l)).collect::<Vec<_>>(), vec![Heard::Private]);
    assert_eq!(h.resolve_trip(&said), None);
    // Locked after a trip: one line that only sends the picture home, then nothing.
    let mut h = open_host();
    h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let out = h.lines(10, Guard::Locked, &built, &|_| true);
    assert_eq!(out.iter().map(|l| heard(l)).collect::<Vec<_>>(), vec![Heard::River]);
    assert!(h.lines(11, Guard::Locked, &built, &|_| true).is_empty());
    assert_eq!(h.resolve_trip(&said), None);
}

#[test]
fn nothing_found_is_a_line_and_the_notes_and_files_to_open() {
    let mut h = open_host();
    let none = find("the Bangalore trip", &Records { events: &[], notes: &notes(), files: &files() }, date(2027, 1, 1));
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &none, &path_of);
    let Heard::Nothing(n) = heard(&lines[0]) else { panic!("nothing: {}", lines[0]) };
    assert_eq!(n.line, "I found no dates for Bangalore. One note and one file name it.");
    assert_eq!(n.things.len(), 2);
    assert!(!lines[0].contains("secret-folder") && !lines[0].contains("SECRET"));
    let seq = n.seq;
    assert_eq!(h.resolve_trip(&format!("trip {seq} {}", n.things[0].open)), Some(Opening::Note));
}

#[test]
fn a_sentence_that_names_no_trip_is_said_without_inventing_one() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &Found::NotATrip, &path_of);
    let Heard::Nothing(n) = heard(&lines[0]) else { panic!() };
    assert!(n.things.is_empty());
    assert!(!n.line.is_empty() && n.line.chars().count() <= 200, "{}", n.line);
}

#[test]
fn the_reader_takes_a_trip_only_in_shape_and_never_after_private() {
    let good = r#"{"v":1,"say":"trip","look":1,"seq":1,"name":"Goa","sentence":"One day, one place.","places":[{"name":"Goa","days":1,"dates":"9 Jan","open":0}],"things":[],"more_places":0,"more_things":0}"#;
    assert!(matches!(heard(good), Heard::Trip(_)));
    let bad = [
        good.replace(r#""days":1"#, r#""days":0"#),
        good.replace(r#""days":1"#, r#""days":15"#),
        good.replace(r#""places":[{"name":"Goa","days":1,"dates":"9 Jan","open":0}]"#, r#""places":[]"#),
        good.replace(r#""things":[]"#, r#""things":[{"name":"x","kind":"photo","moment":0.5,"open":1}]"#),
        good.replace(r#""things":[]"#, r#""things":[{"name":"x","kind":"note","moment":2.0,"open":1}]"#),
        good.replace(r#""seq":1,"#, ""),
        good.replace(r#""look":1,"#, ""),
        good.replace(r#""name":"Goa","sentence""#, r#""sentence""#),
        r#"{"v":1,"say":"trip"}"#.to_string(),
        r#"{"v":1,"say":"looking","name":"x"}"#.to_string(),
        r#"{"v":1,"say":"river","seq":3}"#.to_string(),
    ];
    for b in &bad {
        assert!(matches!(heard(b), Heard::Dropped(_)), "{b}");
    }
    let many = (0..8).map(|i| format!(r#"{{"name":"P{i}","days":1,"dates":"9 Jan","open":{i}}}"#)).collect::<Vec<_>>().join(",");
    let eight = good.replace(r#"{"name":"Goa","days":1,"dates":"9 Jan","open":0}"#, &many);
    assert!(matches!(heard(&eight), Heard::Dropped(Dropped::TooManyKnots)), "more than seven places");
    let script = format!("{{\"v\":1,\"say\":\"private\"}}\n{good}\n{{\"v\":1,\"say\":\"live\"}}\n{good}\n").into_bytes();
    let mut r = Reader::new(script.as_slice());
    assert_eq!(r.next_heard(), Heard::Private);
    assert_eq!(r.next_heard(), Heard::Dropped(Dropped::AfterPrivate));
    assert_eq!(r.next_heard(), Heard::Live);
    assert!(matches!(r.next_heard(), Heard::Trip(_)));
}

#[test]
fn the_look_the_app_writes_is_bounded() {
    let mut out = crate::host::Outbox::new();
    let (number, line) = out.look("the Bangalore trip", 10_000).expect("the first");
    assert_eq!(number, 1);
    assert!(line.ends_with('\n'));
    let mut h = open_host();
    assert!(matches!(h.asked(line.trim_end(), 20_000, Guard::Open), Asked::Look { .. }));
    assert!(out.look("again", 10_900).is_none(), "one a second");
    assert!(out.look("   ", 12_000).is_none(), "nothing typed");
    assert!(out.look(&"x".repeat(201), 13_000).is_none(), "too long");
    assert_eq!(out.look(&"x".repeat(200), 14_000).map(|(n, _)| n), Some(2), "each look has the next number; a look that went out of bounds had none");
    assert!(Outbox_open_line_is_still_short());
}

#[allow(non_snake_case)]
fn Outbox_open_line_is_still_short() -> bool {
    crate::host::Handed::line(1, 2).chars().count() < OUT_LINE_CHARS && crate::host::Handed::trip_line(1, 2).starts_with("trip ")
}

#[test]
fn the_looking_and_river_lines_carry_nothing() {
    assert_eq!(heard(&crate::host::looking(3)), Heard::Looking(3));
    assert_eq!(heard(crate::host::RIVER), Heard::River);
    assert!(!crate::host::looking(3).contains("text") && !crate::host::RIVER.contains("text"));
    assert!(matches!(heard(r#"{"v":1,"say":"looking"}"#), Heard::Dropped(_)), "a looking with no number is no looking");
    assert!(matches!(heard(r#"{"v":1,"say":"looking","look":1,"name":"x"}"#), Heard::Dropped(_)));
}

#[test]
fn a_source_that_was_not_whole_is_said_with_what_was_found() {
    use crate::trip::{with_sources, Sources};
    let all = Sources { calendar_unread: true, notes_unread: true, files_cut: true, files_slow: false };
    let Found::Trip(t) = with_sources(found(), &all) else { panic!() };
    assert!(t.sentence.ends_with("The calendar could not be read. Your notes could not all be read. Only the first 5,000 files were looked through."), "{}", t.sentence);
    let none = find("the Bangalore trip", &Records { events: &[], notes: &[], files: &[] }, date(2027, 1, 1));
    let Found::NoDates(w) = with_sources(none, &Sources { calendar_unread: true, ..Sources::default() }) else { panic!() };
    assert!(w.line.ends_with("No notes or files name it. The calendar could not be read."), "{}", w.line);
    assert_eq!(with_sources(Found::NotATrip, &all), Found::NotATrip);
    assert_eq!(with_sources(found(), &Sources::default()), found());
}

#[test]
fn a_number_that_the_app_writes_back_is_a_trip_ask_not_a_day_ask() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    assert_eq!(h.asked(&format!("trip {} {}", t.seq, t.places[0].open), 1, Guard::Open), Asked::Trip(Opening::Calendar));
    assert_eq!(h.asked("open 1 0", 2, Guard::Open), Asked::Nothing);
    assert_eq!(h.asked("trip 1 99", 3, Guard::Open), Asked::Nothing);
}

// ── part 2b ──

#[test]
fn a_look_has_a_number_and_an_answer_with_another_number_is_dropped() {
    let mut h = Host::new();
    let ask = |h: &mut Host, look: u64, at: u64| h.asked(&format!(r#"{{"v":1,"say":"look","look":{look},"text":"the Goa trip"}}"#), at, Guard::Open);
    assert!(matches!(ask(&mut h, 1, 5_000), Asked::Look { look: 1, .. }));
    // The person left that one and asked for Goa while the shell was still looking for Bangalore.
    assert!(matches!(ask(&mut h, 2, 7_000), Asked::Look { look: 2, .. }));
    assert!(h.reply(1, Guard::Open, &|| Guard::Open, &found(), &path_of).is_empty(), "what was found for look 1 is not written: look 2 replaced it");
    let lines = h.reply(2, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    assert_eq!(t.look, 2, "the shell says the number again with the answer");
    assert!(h.reply(3, Guard::Open, &|| Guard::Open, &found(), &path_of).is_empty(), "a look that was never asked");
    // Nothing found says it too.
    let lines = h.reply(2, Guard::Open, &|| Guard::Open, &Found::NotATrip, &path_of);
    let Heard::Nothing(n) = heard(&lines[0]) else { panic!() };
    assert_eq!(n.look, 2);
}

#[test]
fn the_app_numbers_each_look_one_more_and_the_numbers_are_in_its_line() {
    let mut out = crate::host::Outbox::new();
    let (a, la) = out.look("the Goa trip", 10_000).unwrap();
    let (b, lb) = out.look("the Coorg trip", 12_000).unwrap();
    assert_eq!((a, b), (1, 2));
    assert!(la.contains(r#""look":1"#) && lb.contains(r#""look":2"#));
}

#[test]
fn nothing_is_taken_unless_the_guard_is_open_and_a_number_to_open_is_no_exception() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    let trip_say = format!("trip {} {}", t.seq, t.places[0].open);
    for g in [Guard::Private, Guard::Locked] {
        assert_eq!(h.asked(&trip_say, 10_000, g), Asked::Nothing, "{g:?}");
        assert_eq!(h.asked("open 1 0", 10_000, g), Asked::Nothing, "{g:?}");
    }
    assert_eq!(h.asked(&trip_say, 20_000, Guard::Open), Asked::Trip(Opening::Calendar), "and Open still opens it");
}

#[test]
fn the_switch_off_is_the_lock_for_everything_that_reads_writes_or_opens() {
    use crate::shell::guard_for;
    assert_eq!(guard_for(true, false, false), Guard::Open);
    assert_eq!(guard_for(true, true, false), Guard::Private);
    assert_eq!(guard_for(true, false, true), Guard::Locked);
    for private in [false, true] {
        for locked in [false, true] {
            assert_eq!(guard_for(false, private, locked), Guard::Locked, "switched off: {private} {locked}");
        }
    }
}

#[test]
fn at_most_four_numbers_to_open_in_a_second() {
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &found(), &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    let say = format!("trip {} {}", t.seq, t.places[0].open);
    let got: Vec<bool> = (0..6).map(|i| h.asked(&say, 10_000 + i * 100, Guard::Open) == Asked::Trip(Opening::Calendar)).collect();
    assert_eq!(got, [true, true, true, true, false, false], "{got:?}");
    assert_eq!(h.asked(&say, 11_050, Guard::Open), Asked::Trip(Opening::Calendar), "a second after the first four it goes on");
    let mut out = crate::host::Outbox::new();
    let sent = (0..6).filter(|i| out.send(crate::host::Handed::trip_line(1, 0), 10_000 + i * 50).is_some()).count();
    assert_eq!(sent, 4, "the app holds itself to four a second too");
    assert_eq!(crate::host::IN_LINE_BYTES, 4096);
}

#[test]
fn a_place_says_how_many_more_hang_there_and_a_lantern_is_over_the_pictures_own_place() {
    let events = [
        Event { title: "Bangalore trip".into(), location: String::new(), start: Some(date(2027, 2, 10)), end: Some(date(2027, 2, 12)), all_day: true, long: true },
        Event { title: "Palace".into(), location: "Mysore".into(), start: Some(date(2027, 2, 12)), end: Some(date(2027, 2, 12)), all_day: false, long: false },
    ];
    let files: Vec<File> = (0..6).map(|i| File { name: format!("Mysore ticket {i}.pdf"), changed: i }).collect();
    let f = find("the Bangalore trip", &Records { events: &events, notes: &[], files: &files }, date(2027, 1, 1));
    let mut h = open_host();
    let lines = h.reply(LOOK, Guard::Open, &|| Guard::Open, &f, &path_of);
    let Heard::Trip(t) = heard(&lines[0]) else { panic!() };
    assert_eq!(t.places.iter().map(|p| (p.name.as_str(), p.more)).collect::<Vec<_>>(), [("Bangalore", 0), ("Mysore", 2)]);
    assert_eq!(t.things.len(), 4);
    // Over Mysore, the second of two: the picture's own place (1 of 2), not the calendar's day.
    let days: Vec<f32> = t.places.iter().map(|p| p.days as f32).collect();
    for th in &t.things {
        assert!((th.moment - yantrik_river::Trip::new(days.clone(), vec![]).along(1)).abs() <= 0.16, "{}", th.moment);
    }
    assert!(!lines[0].contains("secret-folder"));
}

// ── #1985: the sentence works wherever the person is: the shell says "go" ──

use crate::going::Going;
use crate::host::GO_LOOKS_FROM;

#[test]
fn go_is_one_line_with_the_look_and_the_words_and_nothing_else_and_the_app_reads_it_back() {
    let mut h = Host::new();
    let Asked::Look { look, text, looking, .. } = h.go("I'm planning the Bangalore trip", 10_000, Guard::Open) else { panic!("a go") };
    assert!(look >= GO_LOOKS_FROM, "numbered apart from the looks the app asks for");
    assert_eq!(text, "I'm planning the Bangalore trip");
    assert!(!looking.contains('\n') && looking.len() < 400);
    assert!(looking.contains(r#""say":"go""#), "{looking}");
    assert_eq!(heard(&looking), Heard::Go { look, text: "I'm planning the Bangalore trip".into() });
}

#[test]
fn a_go_is_taken_only_when_open_one_line_a_second_and_at_most_200_characters_on_one_line() {
    let mut h = Host::new();
    for guard in [Guard::Private, Guard::Locked] {
        assert!(matches!(h.go("the Bangalore trip", 5_000, guard), Asked::Nothing), "{guard:?}");
    }
    assert!(matches!(h.go("the Bangalore trip", 5_000, Guard::Open), Asked::Look { .. }));
    assert!(matches!(h.go("the Goa trip", 5_500, Guard::Open), Asked::Nothing), "not twice in a second");
    assert!(matches!(h.go("the Goa trip", 6_000, Guard::Open), Asked::Look { .. }));
    for bad in ["", "   ", "line\none", "a\rb", &"a".repeat(201)] {
        assert!(matches!(h.go(bad, 60_000, Guard::Open), Asked::Nothing), "{bad:?}");
    }
    assert!(matches!(h.go(&"a".repeat(200), 90_000, Guard::Open), Asked::Look { .. }));
}

#[test]
fn what_is_found_for_a_go_is_written_for_that_go_and_for_no_other() {
    let mut h = Host::new();
    let Asked::Look { look, .. } = h.go("the Bangalore trip", 5_000, Guard::Open) else { panic!() };
    let lines = h.reply(look, Guard::Open, &|| Guard::Open, &found(), &path_of);
    assert!(matches!(heard(&lines[0]), Heard::Trip(t) if t.look == look), "the trip answers the go's own number");
    let Asked::Look { look: second, .. } = h.go("the Goa trip", 7_000, Guard::Open) else { panic!() };
    assert_ne!(look, second);
    assert!(h.reply(look, Guard::Open, &|| Guard::Open, &found(), &path_of).is_empty(), "the first go was replaced by the second");
}

#[test]
fn a_go_after_private_mode_or_with_anything_else_in_it_is_dropped_by_the_app() {
    let go = r#"{"v":1,"say":"go","look":9,"text":"the Bangalore trip"}"#;
    assert!(matches!(heard(go), Heard::Go { look: 9, .. }));
    for bad in [
        r#"{"v":1,"say":"go","look":9}"#,
        r#"{"v":1,"say":"go","text":"the Bangalore trip"}"#,
        r#"{"v":1,"say":"go","look":9,"text":"  "}"#,
        r#"{"v":1,"say":"go","look":9,"text":"x","name":"y"}"#,
        r#"{"v":1,"say":"go","look":9,"text":"x","seq":3}"#,
    ] {
        assert!(matches!(heard(bad), Heard::Dropped(Dropped::Shape)), "{bad}");
    }
    let long = format!(r#"{{"v":1,"say":"go","look":9,"text":"{}"}}"#, "a".repeat(201));
    assert!(matches!(heard(&long), Heard::Dropped(Dropped::Shape)));
    let both = format!("{}\n{go}\n", r#"{"v":1,"say":"private"}"#).into_bytes();
    let mut r = Reader::new(both.as_slice());
    assert_eq!(r.next_heard(), Heard::Private);
    assert!(matches!(r.next_heard(), Heard::Dropped(Dropped::AfterPrivate)), "a go after Private mode is not taken");
}

#[test]
fn the_words_wait_for_a_resident_that_is_starting_once_and_not_for_long() {
    let mut g = Going::default();
    assert_eq!(g.take(0, 0), None);
    g.ask(100, "the Bangalore trip", 0);
    assert_eq!(g.take(105, 0).as_deref(), Some("the Bangalore trip"));
    assert_eq!(g.take(105, 0), None, "once");
    g.ask(100, "the Bangalore trip", 0);
    assert_eq!(g.take(100 + crate::going::WAITS_SECONDS + 1, 0), None, "a Resident that never came is not waited for");
    g.ask(200, "the Bangalore trip", 0);
    g.ask(201, "the Goa trip", 0);
    assert_eq!(g.take(202, 0).as_deref(), Some("the Goa trip"), "the newest replaces");
    g.ask(300, "the Goa trip", 0);
    g.forget();
    assert_eq!(g.take(301, 0), None, "Private mode and the lock forget it");
}

#[test]
fn the_words_that_wait_are_never_in_a_log() {
    let mut g = Going::default();
    g.ask(1, "the Bangalore trip", 0);
    assert!(!format!("{g:?}").contains("Bangalore"));
}

#[test]
fn what_is_said_is_not_printed_by_debug() {
    let heard = Heard::Go { look: 3, text: "my secret Bangalore trip".into() };
    let asked = Asked::Look { look: 3, text: "my secret Bangalore trip".into(), looking: "{\"looking\":3}".into(), live: None };
    for shown in [format!("{heard:?}"), format!("{heard:#?}"), format!("{asked:?}"), format!("{asked:#?}")] {
        assert!(!shown.contains("secret") && !shown.contains("Bangalore"), "{shown}");
        assert!(shown.contains('3'), "the number of the look is still said: {shown}");
    }
    assert!(format!("{heard:?}").contains("Go") && format!("{asked:?}").contains("Look"));
}

// ── #1985 round 2: a lock or Private drops the words that wait; "live" before "go"; a go that came to nothing says so ──

use crate::epoch::Epoch;
use crate::went::{why, Why};

#[test]
fn the_epoch_rises_at_every_lock_and_every_change_of_private_and_at_nothing_else() {
    let e = Epoch::new();
    let then = e.now();
    assert!(e.is_current(then));
    e.observe(Guard::Open);
    assert!(e.is_current(then), "the first look at Open is no change");
    e.observe(Guard::Open);
    assert!(e.is_current(then), "Open again is no change");
    e.observe(Guard::Locked);
    assert!(!e.is_current(then), "a lock");
    let then = e.now();
    e.observe(Guard::Locked);
    assert!(e.is_current(then), "still locked is no change");
    e.observe(Guard::Open);
    e.observe(Guard::Private);
    e.observe(Guard::Open);
    assert!(!e.is_current(then));
    // A change seen by the shell's own hook, however quick, counts: locked and unlocked between two looks.
    let then = e.now();
    e.rise();
    e.rise();
    assert!(!e.is_current(then));
}

#[test]
fn words_that_waited_through_a_lock_or_private_mode_are_not_given_out() {
    let e = Epoch::new();
    let mut g = Going::default();
    g.ask(100, "the Bangalore trip", e.now());
    e.rise(); // locked and unlocked in a second
    assert_eq!(g.take(101, e.now()), None, "the old trip is not gone to when Resident is opened from the dock");
    g.ask(200, "the Goa trip", e.now());
    assert_eq!(g.take(201, e.now()).as_deref(), Some("the Goa trip"), "words asked after it are fine");
}

#[test]
fn a_look_under_way_is_not_answered_after_a_lock_or_private_mode_even_a_quick_one() {
    let e = Epoch::new();
    let at = e.now();
    assert!(e.is_current(at), "the worker asks before it reads and again before it writes");
    e.rise();
    assert!(!e.is_current(at));
}

#[test]
fn a_go_that_came_to_nothing_says_what_is_so_in_one_plain_line_with_no_word_of_the_person() {
    assert_eq!(why(false, false), Why::Missing);
    assert_eq!(why(true, false), Why::NoPipe);
    assert_eq!(why(true, true), Why::NotOurs);
    assert_eq!(why(false, true), Why::NotOurs, "a Resident that is there is there, whatever else");
    let lines: Vec<&str> = [Why::Missing, Why::NoPipe, Why::NotOurs, Why::Shut, Why::Again].iter().map(|w| w.line()).collect();
    for line in &lines {
        assert!(!line.contains('\n') && line.ends_with('.') && line.len() < 90, "{line}");
        assert!(!line.contains("Here is"), "no trip is said that did not happen: {line}");
        assert!(line.contains("Resident"), "{line}");
    }
    assert_eq!(lines.iter().collect::<std::collections::HashSet<_>>().len(), 5, "each says what is so");
}
