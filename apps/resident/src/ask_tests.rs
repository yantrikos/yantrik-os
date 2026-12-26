//! Asking for a trip, and what comes of it (#1985, part 2): the line at the bottom, the look, the flight and the way back.
//! The shell is not here: what it would say is handed in as `Heard`.
use crate::model::*;
use std::sync::{Arc, Mutex};
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_resident_wire::trip::{NothingShown, PlaceLine, ThingLine, TripShown};
use yantrik_river::{Day, Form, Kind, Moment};

type Sent = Arc<Mutex<Vec<String>>>;

thread_local! {
    /// The clock of the one-a-second rules: a test moves it by hand.
    static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(10_000) };
}

fn later(ms: u64) {
    NOW.with(|n| n.set(n.get() + ms));
}

fn live() -> (Model, Sent) {
    let sent: Sent = Arc::new(Mutex::new(Vec::new()));
    let out = sent.clone();
    let mut m = Model::new(Link::Waiting, Arc::new(move |l: String| out.lock().unwrap().push(l)));
    m.set_size(320, 200);
    m.set_clock(Arc::new(|| NOW.with(|n| n.get())));
    m.heard(Heard::Day(Frame {
        seq: 1,
        day: Day { now: 600.0, flow: [0.3; 96], moments: vec![Moment { at: 540.0, kind: Kind::Meeting, waits: false }] },
        lines: vec!["Standup.".into()],
        names: vec!["Standup".into()],
        ends: vec![None],
        carried: vec![false],
        more: vec![String::new()],
        opens: vec![0],
        unreadable: vec![],
        summary: String::new(),
        reduce_motion: false,
        openable: vec![true],
    }));
    m.draw();
    (m, sent)
}

fn type_in(m: &mut Model, s: &str) {
    for c in s.chars() {
        m.text(&c.to_string());
    }
}

fn place(name: &str, days: u32, dates: &str, open: u32) -> PlaceLine {
    PlaceLine { name: name.into(), days, dates: dates.into(), home: false, open, more: 0 }
}

fn thing(name: &str, kind: &str, moment: f32, open: u32) -> ThingLine {
    ThingLine { name: name.into(), kind: kind.into(), moment, open }
}

fn trip() -> TripShown {
    TripShown {
        look: 1,
        seq: 7,
        name: "Bangalore".into(),
        sentence: "Five days, three places. No notes or files for Mysore yet.".into(),
        places: vec![place("Bangalore", 2, "10 to 11 Feb", 0), place("Mysore", 2, "12 to 13 Feb", 1), place("Coorg", 1, "14 Feb", 2)],
        things: vec![thing("Packing list", "note", 0.1, 3), thing("Ticket", "file", 0.9, 4)],
        more_places: 0,
        more_things: 0,
    }
}

fn nothing() -> NothingShown {
    NothingShown { look: 1, seq: 8, line: "I found no dates for Bangalore. Two notes name it.".into(), things: vec![thing("Ideas", "note", 0.0, 0), thing("Hotels", "note", 0.0, 1)] }
}

/// Time passes 100 ms at a time, a picture each, until the light is still or `most` seconds have gone.
fn settle(m: &mut Model, most: f32) -> f32 {
    let mut spent = 0.0;
    while (m.flying() || m.looking()) && spent < most {
        m.advance(0.1);
        m.draw();
        spent += 0.1;
    }
    spent
}

fn ask(m: &mut Model, said: &str) {
    later(2000);
    type_in(m, said);
    assert_eq!(m.key("enter", false), Keyed::Handled);
    m.draw();
}

fn on_a_trip() -> (Model, Sent) {
    let (mut m, sent) = live();
    ask(&mut m, "the Bangalore trip");
    m.heard(Heard::Trip(trip()));
    settle(&mut m, 10.0);
    (m, sent)
}

// ── the line ──

#[test]
fn a_letter_or_a_slash_opens_the_line_and_nothing_else_does() {
    let (mut m, _) = live();
    assert!(!m.typing());
    assert_eq!(m.text("1"), Keyed::Ignored);
    assert_eq!(m.text(" "), Keyed::Ignored);
    assert_eq!(m.text("\u{f700}"), Keyed::Ignored, "a special key is no letter");
    assert!(!m.typing());
    assert_eq!(m.text("b"), Keyed::Handled);
    assert!(m.typing());
    assert_eq!(m.entry(), ("b".to_string(), String::new()));
    let (mut m, _) = live();
    assert_eq!(m.text("/"), Keyed::Handled);
    assert!(m.typing());
    assert_eq!(m.entry(), (String::new(), String::new()), "the slash only opens it");
    let mut waiting = Model::new(Link::Waiting, Arc::new(|_| {}));
    assert_eq!(waiting.text("a"), Keyed::Ignored, "no day, nobody to ask");
}

#[test]
fn g_t_b_home_and_the_arrows_belong_to_the_line_while_it_is_open() {
    let (mut m, _) = live();
    let eye = m.eye_at();
    type_in(&mut m, "gtb");
    assert_eq!(m.entry().0, "gtb");
    assert!(m.scene().is_river() && !m.flying(), "g, t and b are no switches");
    for k in ["left", "left", "home", "right", "up", "down"] {
        assert_eq!(m.key(k, false), Keyed::Handled, "{k}");
    }
    assert_eq!(m.eye_at(), eye, "the eye did not move");
    // home, then right: the cursor is after the first letter.
    assert_eq!(m.entry(), ("g".to_string(), "tb".to_string()));
    m.key("backspace", false);
    assert_eq!(m.entry(), (String::new(), "tb".to_string()));
    m.text("x");
    assert_eq!(m.entry(), ("x".to_string(), "tb".to_string()));
    m.key("end", false);
    assert_eq!(m.entry(), ("xtb".to_string(), String::new()));
    m.key("delete", false);
    assert_eq!(m.entry().0, "xtb");
}

#[test]
fn without_the_line_the_letters_are_no_hidden_switches() {
    let (mut m, _) = live();
    for k in ["g", "t", "b", "d"] {
        assert_ne!(m.key(k, false), Keyed::Handled, "{k}");
    }
    assert!(!m.flying() && m.scene().is_river());
    assert!(!std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs")).unwrap().contains("RESIDENT_SCENES"));
}

#[test]
fn the_line_is_at_most_two_hundred_characters() {
    let (mut m, _) = live();
    for _ in 0..250 {
        m.text("a");
    }
    assert_eq!(m.entry().0.chars().count(), 200);
}

#[test]
fn escape_closes_the_line_first_and_then_leaves() {
    let (mut m, _) = live();
    m.text("a");
    assert_eq!(m.key("escape", false), Keyed::Handled);
    assert!(!m.typing());
    assert_eq!(m.key("escape", false), Keyed::Leave);
}

#[test]
fn enter_writes_one_look_with_what_was_typed_at_most_once_a_second() {
    let (mut m, sent) = live();
    type_in(&mut m, "the Bangalore trip");
    m.key("enter", false);
    let lines = sent.lock().unwrap().clone();
    assert_eq!(lines, vec!["{\"v\":1,\"say\":\"look\",\"text\":\"the Bangalore trip\",\"look\":1}\n".to_string()]);
    assert!(!m.typing(), "the line closes");
    // Looking: typing is not taken, and Esc stops it.
    assert_eq!(m.text("x"), Keyed::Ignored);
    assert!(m.looking());
    assert_eq!(m.key("escape", false), Keyed::Handled);
    assert!(!m.looking());
    // Another at once is held back: the line stays open and says so.
    type_in(&mut m, "Goa holiday");
    m.key("enter", false);
    assert_eq!(sent.lock().unwrap().len(), 1, "one a second");
    assert!(m.typing());
    assert!(!m.notice().is_empty());
    // An empty line looks for nothing.
    let (mut m, sent) = live();
    m.text("/");
    assert_eq!(m.key("enter", false), Keyed::Handled);
    assert!(sent.lock().unwrap().is_empty());
}

// ── the flight ──

#[test]
fn the_river_lets_go_at_once_and_goes_to_the_trip_never_before_one_point_two_seconds() {
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    assert!(m.flying(), "gathering at once");
    assert_eq!(m.pace(), Pace::Moving);
    m.heard(Heard::Looking(1));
    m.heard(Heard::Trip(trip()));
    for _ in 0..11 {
        m.advance(0.1);
        m.draw();
        assert!(!matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))), "not before 1.2 s");
    }
    assert!(m.words().sentence == "Looking." || m.looking());
    m.advance(0.2);
    m.draw();
    assert!(!m.looking());
    settle(&mut m, 10.0);
    assert!(matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))));
    assert_eq!(m.eye_at(), 0.0, "the eye is at the first day");
}

#[test]
fn an_answer_that_comes_late_is_taken_when_it_comes_and_none_for_twenty_five_seconds_is_said() {
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    settle(&mut m, 3.0);
    assert!(m.looking(), "still waiting");
    m.heard(Heard::Trip(trip()));
    m.advance(0.1);
    m.draw();
    assert!(!m.looking(), "taken at once: it has been more than 1.2 s");
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    for _ in 0..260 {
        m.advance(0.1);
        m.draw();
    }
    assert!(!m.looking());
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    assert_eq!(m.words().sentence, "The desktop did not answer.");
}

#[test]
fn a_trip_nobody_asked_for_is_left_out() {
    let (mut m, _) = live();
    m.heard(Heard::Trip(trip()));
    m.advance(5.0);
    m.draw();
    assert!(m.scene().is_river() && !m.flying());
    m.heard(Heard::Nothing(nothing()));
    assert_ne!(m.words().sentence, nothing().line);
}

#[test]
fn nothing_found_flows_home_and_says_why_with_the_notes_to_open() {
    let (mut m, sent) = live();
    ask(&mut m, "the Bangalore trip");
    sent.lock().unwrap().clear();
    m.heard(Heard::Nothing(nothing()));
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    assert_eq!(m.words().sentence, "I found no dates for Bangalore. Two notes name it.");
    assert_eq!(m.list(), vec![("Note".to_string(), "Ideas".to_string()), ("Note".to_string(), "Hotels".to_string())]);
    m.choose(1);
    assert_eq!(sent.lock().unwrap().clone(), vec!["trip 8 1\n".to_string()]);
    m.key("home", false);
    assert_ne!(m.words().sentence, nothing().line, "gone when the eye goes home");
    assert!(m.list().len() == 1, "the day's own knots are back");
}

// ── in the trip ──

#[test]
fn in_the_trip_the_name_is_large_the_sentence_beside_it_and_the_list_has_the_places_then_the_things() {
    let (m, _) = on_a_trip();
    let w = m.words();
    assert_eq!((w.time.as_str(), w.sentence.as_str()), ("Bangalore", "Five days, three places. No notes or files for Mysore yet."));
    assert!(w.at_now, "the large name is in the gold of the clock (the window colours `time` by this word)");
    assert_eq!(
        m.list(),
        vec![
            ("10 to 11 Feb".to_string(), "Bangalore".to_string()),
            ("12 to 13 Feb".to_string(), "Mysore".to_string()),
            ("14 Feb".to_string(), "Coorg".to_string()),
            ("Note".to_string(), "Packing list".to_string()),
            ("File".to_string(), "Ticket".to_string()),
        ]
    );
    assert!(m.spoken().contains("Bangalore") && m.spoken().contains("Five days"));
    let l = m.labels();
    let names: Vec<&str> = l.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"Bangalore") && names.contains(&"Mysore"), "{names:?}");
    let given = ["Bangalore", "Mysore", "Coorg", "Packing list", "Ticket"];
    assert!(l.iter().all(|l| given.contains(&l.name.as_str())), "only what it was handed");
    assert!(m.hour_for_mind().is_empty(), "a mind is told nothing of a trip");
}

#[test]
fn a_row_of_the_list_opens_what_it_is_by_its_number() {
    let (mut m, sent) = on_a_trip();
    sent.lock().unwrap().clear();
    m.choose(1);
    m.choose(4);
    assert_eq!(sent.lock().unwrap().clone(), vec!["trip 7 1\n".to_string(), "trip 7 4\n".to_string()]);
    m.choose(9);
    assert_eq!(sent.lock().unwrap().len(), 2, "a row that is not there opens nothing");
}

#[test]
fn enter_opens_the_lantern_nearest_the_eye_or_else_the_place_under_it() {
    let (mut m, sent) = on_a_trip();
    sent.lock().unwrap().clear();
    m.eye_to(0.1 * 1439.0);
    assert_eq!(m.key("enter", false), Keyed::Handled);
    assert_eq!(sent.lock().unwrap().clone(), vec!["trip 7 3\n".to_string()], "the packing list, at 0.1");
    m.eye_to(0.5 * 1439.0);
    m.key("enter", false);
    assert_eq!(sent.lock().unwrap().last().cloned(), Some("trip 7 1\n".to_string()), "no lantern near: the place under the eye");
}

#[test]
fn a_click_on_a_lantern_opens_it_and_a_click_on_nothing_does_not() {
    let (mut m, sent) = on_a_trip();
    sent.lock().unwrap().clear();
    let (w, h) = m.picture_size();
    let looks = match m.scene().parts() {
        [p] => match &p.form {
            Form::Trip(t) => t.looks(w, h, m.eye(), m.seconds()),
            _ => panic!("a trip"),
        },
        _ => panic!("one part"),
    };
    let lamp = looks.lamps[1];
    m.press(lamp.x, lamp.y);
    m.release(lamp.x, lamp.y);
    assert_eq!(sent.lock().unwrap().clone(), vec!["trip 7 4\n".to_string()]);
    sent.lock().unwrap().clear();
    m.press(1.0, 1.0);
    m.release(1.0, 1.0);
    assert!(sent.lock().unwrap().is_empty());
}

#[test]
fn escape_backspace_on_an_empty_line_and_home_flow_back_to_today() {
    for how in ["escape", "home", "backspace-line", "backspace"] {
        let (mut m, _) = on_a_trip();
        assert!(!m.scene().is_river());
        match how {
            "backspace-line" => {
                m.text("a");
                m.key("backspace", false);
                assert!(m.typing(), "a letter is gone, the line is empty and open");
                assert!(!m.flying());
                m.key("backspace", false);
            }
            other => assert_eq!(m.key(other, false), Keyed::Handled, "{other}"),
        }
        m.draw();
        assert!(m.flying(), "{how}");
        settle(&mut m, 10.0);
        assert!(m.scene().is_river(), "{how}");
        assert!(!m.typing());
        assert_eq!(m.eye_at(), 600.0, "the eye is at now again");
        assert!(m.list().len() == 1, "the day's knots are back");
    }
}

#[test]
fn travelling_goes_along_the_way_and_home_is_not_the_first_day_any_more() {
    let (mut m, _) = on_a_trip();
    let a = m.eye_at();
    m.key("right", false);
    assert!(m.eye_at() - a > 30.0, "{}", m.eye_at() - a);
    m.wheel(-40.0);
    for _ in 0..30 {
        m.key("right", true);
    }
    assert_eq!(m.eye_at(), 1439.0);
    m.key("home", false);
    m.draw();
    assert!(m.flying(), "home flows back to today");
}

#[test]
fn a_new_question_in_a_trip_goes_through_the_gathering_to_the_next() {
    let (mut m, sent) = on_a_trip();
    sent.lock().unwrap().clear();
    later(2000);
    m.text("g");
    type_in(&mut m, "oa holiday");
    m.key("enter", false);
    m.draw();
    assert_eq!(sent.lock().unwrap().len(), 1);
    assert!(m.looking() && m.flying());
    // The second look of this window has the number 2: the answer says so.
    let mut none = nothing();
    none.look = 2;
    m.heard(Heard::Nothing(none));
    let took = settle(&mut m, 10.0);
    assert!(m.scene().is_river(), "nothing found: home ({took}, {:?}, looking {}, flying {})", m.scene().parts().len(), m.looking(), m.flying());
}

// ── Private mode and the lock ──

#[test]
fn private_mode_forgets_the_line_the_look_and_the_trip() {
    let (mut m, _) = on_a_trip();
    m.text("a");
    m.privacy(true);
    assert!(!m.typing() && !m.looking());
    assert!(m.scene().is_river() && m.labels().is_empty() && m.list().is_empty());
    assert!(!m.words().sentence.contains("Five days") && !m.spoken().contains("Bangalore"));
    m.privacy(false);
    assert_eq!(m.text("a"), Keyed::Ignored, "no day yet");
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    m.heard(Heard::Private);
    m.heard(Heard::Trip(trip()));
    settle(&mut m, 5.0);
    assert!(m.scene().is_river() && m.list().is_empty());
    let (mut m, _) = live();
    m.heard(Heard::Nothing(nothing()));
    m.heard(Heard::Private);
    assert_eq!(m.list(), vec![]);
}

#[test]
fn the_shell_sending_the_picture_home_ends_a_look_and_a_trip() {
    let (mut m, _) = on_a_trip();
    m.heard(Heard::River);
    m.draw();
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    m.heard(Heard::River);
    assert!(!m.looking());
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
}

#[test]
fn reduce_motion_is_one_short_cross_fade_each_way_and_still_waits_for_the_answer() {
    let (mut m, _) = live();
    m.set_reduce_motion(true);
    ask(&mut m, "the Bangalore trip");
    m.heard(Heard::Trip(trip()));
    let took = settle(&mut m, 10.0);
    assert!((1.2..=2.0).contains(&took), "{took}");
    assert!(matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))));
    assert_eq!(m.pace(), Pace::Still);
}

#[test]
fn covered_nothing_moves() {
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    m.focus(false);
    assert_eq!(m.pace(), Pace::Still);
}

// ── the hints on the screen each do what they say ──

#[test]
fn each_hint_is_true() {
    let (mut m, _) = live();
    assert_eq!(m.hint(), "Type to plan a trip · Esc for the desktop");
    assert_eq!(m.text("t"), Keyed::Handled, "type");
    assert_eq!(m.hint(), "Enter to look · Esc to close the line");
    assert_eq!(m.key("escape", false), Keyed::Handled, "close the line");
    assert_eq!(m.key("escape", false), Keyed::Leave, "the desktop");
    ask(&mut m, "the Bangalore trip");
    assert_eq!(m.hint(), "Looking · Esc to stop");
    assert_eq!(m.key("escape", false), Keyed::Handled);
    let (mut m, sent) = on_a_trip();
    assert_eq!(m.hint(), "Enter to open · Esc for today · type to ask again");
    sent.lock().unwrap().clear();
    m.key("enter", false);
    assert_eq!(sent.lock().unwrap().len(), 1, "Enter opens");
    assert_eq!(m.text("g"), Keyed::Handled, "type to ask again");
    assert_eq!(m.key("escape", false), Keyed::Handled, "the line first");
    assert_eq!(m.key("escape", false), Keyed::Handled, "then today");
    let mut closed = Model::new(Link::Closed, Arc::new(|_| {}));
    closed.set_size(320, 200);
    assert_eq!(closed.hint(), "Esc for the desktop");
    assert_eq!(closed.text("a"), Keyed::Ignored);
    assert_eq!(Model::new(Link::Private, Arc::new(|_| {})).hint(), "Esc for the desktop");
}

// ── part 2b ──

#[test]
fn a_look_has_a_number_and_an_answer_for_another_is_dropped() {
    // Bangalore, Esc, then Goa while the shell still looks: the answer for Bangalore is not shown for Goa.
    let (mut m, sent) = live();
    ask(&mut m, "the Bangalore trip");
    assert!(sent.lock().unwrap()[0].contains("\"look\":1"));
    assert_eq!(m.key("escape", false), Keyed::Handled);
    assert!(!m.looking());
    later(2000);
    type_in(&mut m, "the Goa trip");
    m.key("enter", false);
    m.draw();
    assert!(sent.lock().unwrap()[1].contains("\"look\":2") && sent.lock().unwrap()[1].contains("Goa"));
    // The shell, still on the first, answers it (number 1, the Bangalore trip): it is not taken.
    m.heard(Heard::Trip(trip()));
    for _ in 0..20 {
        m.advance(0.1);
        m.draw();
    }
    assert!(m.looking(), "still waiting for Goa");
    assert!(!matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))));
    // The answer for Goa is.
    let mut goa = trip();
    goa.look = 2;
    goa.name = "Goa".into();
    m.heard(Heard::Trip(goa));
    m.advance(0.1);
    m.draw();
    assert!(!m.looking());
    settle(&mut m, 10.0);
    assert_eq!(m.words().time, "Goa");
}

#[test]
fn an_answer_after_the_look_was_left_is_not_taken_at_all() {
    let (mut m, _) = live();
    ask(&mut m, "the Bangalore trip");
    m.key("escape", false);
    settle(&mut m, 5.0);
    m.heard(Heard::Trip(trip()));
    m.heard(Heard::Nothing(nothing()));
    for _ in 0..30 {
        m.advance(0.1);
        m.draw();
    }
    assert!(m.scene().is_river() && !m.looking());
    assert_ne!(m.words().sentence, nothing().line);
}

#[test]
fn a_new_look_replaces_the_old_one_without_waiting_for_it() {
    let (mut m, sent) = live();
    ask(&mut m, "the Bangalore trip");
    m.key("escape", false);
    later(1500);
    type_in(&mut m, "the Goa trip");
    m.key("enter", false);
    assert!(m.looking());
    assert_eq!(sent.lock().unwrap().len(), 2);
}

#[test]
fn when_the_pipe_closes_on_a_trip_the_picture_and_its_words_stay_and_no_clock_is_said() {
    let (mut m, _) = on_a_trip();
    let before = m.words();
    m.heard(Heard::Closed);
    let after = m.words();
    assert_eq!((after.time.as_str(), after.sentence.as_str()), (before.time.as_str(), before.sentence.as_str()));
    assert_eq!(after.time, "Bangalore");
    assert!(!after.time.contains(':'), "no 00:00");
    assert!(!m.list().is_empty() && m.list().iter().any(|(_, name)| name == "Mysore"));
    assert!(m.spoken().starts_with("Bangalore"));
    // The way home still flies, though nobody will write again.
    assert_eq!(m.key("escape", false), Keyed::Handled);
    assert_eq!(m.pace(), Pace::Moving);
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    assert!(m.words().sentence.starts_with("This is how it was at"), "{}", m.words().sentence);
}

#[test]
fn enter_on_a_trip_opens_the_lantern_where_the_picture_put_it() {
    // Three papers at one moment stand apart; the one nearest the eye is the one Enter opens.
    let (mut m, sent) = live();
    ask(&mut m, "the Bangalore trip");
    let mut t = trip();
    t.things = vec![thing("A", "note", 0.5, 3), thing("B", "file", 0.5, 4), thing("C", "note", 0.5, 5)];
    m.heard(Heard::Trip(t));
    settle(&mut m, 10.0);
    sent.lock().unwrap().clear();
    later(2000);
    m.eye_to(0.5 * 1439.0 + 0.05 * 1439.0);
    m.key("enter", false);
    let said = sent.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("trip 7 "), "{said:?}");
}

// ── #1985: a trip said from anywhere: the shell says "go" ──

const GO: u64 = (1 << 32) + 1;

fn frame() -> Frame {
    Frame {
        seq: 1,
        day: Day { now: 600.0, flow: [0.3; 96], moments: vec![Moment { at: 540.0, kind: Kind::Meeting, waits: false }] },
        lines: vec!["Standup.".into()],
        names: vec!["Standup".into()],
        ends: vec![None],
        carried: vec![false],
        more: vec![String::new()],
        opens: vec![0],
        unreadable: vec![],
        summary: String::new(),
        reduce_motion: false,
        openable: vec![true],
    }
}

fn went(look: u64) -> Heard {
    Heard::Go { look, text: "the Bangalore trip".into() }
}

/// A Resident that has just been started: the pipe is there, nothing is drawn, and the shell says go and then the day.
fn opened_for_a_trip() -> (Model, Sent) {
    let sent: Sent = Arc::new(Mutex::new(Vec::new()));
    let out = sent.clone();
    let mut m = Model::new(Link::Waiting, Arc::new(move |l: String| out.lock().unwrap().push(l)));
    m.set_size(320, 200);
    m.set_clock(Arc::new(|| NOW.with(|n| n.get())));
    m.heard(went(GO));
    m.heard(Heard::Day(frame()));
    (m, sent)
}

#[test]
fn a_window_opened_for_a_trip_never_shows_today_s_river_first() {
    let (mut m, sent) = opened_for_a_trip();
    assert!(m.looking() && m.flying(), "the light is letting go from the first picture");
    let mut shown = Vec::new();
    for _ in 0..6 {
        m.draw();
        shown.push(m.scene().is_river());
        m.advance(1.0 / 24.0);
    }
    assert!(shown.iter().all(|river| !river), "no picture is the river: {shown:?}");
    assert!(sent.lock().unwrap().is_empty(), "nothing is typed twice, and nothing is asked of the shell: it is already looking");
}

#[test]
fn from_the_go_to_the_names_is_one_movement_of_under_two_seconds() {
    let (mut m, _) = opened_for_a_trip();
    m.draw();
    m.heard(Heard::Trip(TripShown { look: GO, ..trip() }));
    let (mut spent, mut rivers) = (0.0, 0);
    while (m.flying() || m.looking()) && spent < 5.0 {
        m.advance(1.0 / 24.0);
        m.draw();
        rivers += m.scene().is_river() as u32;
        spent += 1.0 / 24.0;
    }
    assert!(m.labels().iter().any(|l| l.name.starts_with("Bangalore")), "the names came: {:?}", m.labels().iter().map(|l| &l.name).collect::<Vec<_>>());
    assert!(spent <= 1.8, "{spent} s from the answer to the names");
    assert_eq!(rivers, 0);
    assert_eq!(m.words().time, "Bangalore");
}

#[test]
fn a_late_answer_is_met_by_the_gathering_and_then_the_trip_comes_in_one_point_six_seconds() {
    let (mut m, _) = opened_for_a_trip();
    for _ in 0..30 {
        m.advance(1.0 / 24.0);
        m.draw();
    }
    assert!(m.looking(), "still looking");
    m.heard(Heard::Trip(TripShown { look: GO, ..trip() }));
    let spent = settle(&mut m, 5.0);
    assert!(spent <= 1.9, "{spent}");
    assert!(m.scene().land() > 0.0 && !m.looking());
}

#[test]
fn a_running_resident_lets_go_at_once_and_takes_the_answer_at_once() {
    let (mut m, sent) = live();
    m.heard(went(GO));
    assert!(m.looking() && m.flying(), "the river lets go as soon as the shell says go");
    m.heard(Heard::Trip(TripShown { look: GO, ..trip() }));
    m.advance(0.05);
    m.draw();
    assert!(m.scene().land() > 0.0, "no 1.2 s wait for a trip nobody was looking at the light for");
    assert!(sent.lock().unwrap().is_empty());
}

#[test]
fn a_go_after_private_mode_or_with_the_pipe_never_opened_does_nothing() {
    let (mut m, _) = live();
    m.heard(Heard::Private);
    m.heard(went(GO));
    assert!(!m.looking() && !m.flying());
    let mut none = Model::new(Link::NoPipe, Arc::new(|_| {}));
    none.heard(went(GO));
    assert!(!none.looking());
}

#[test]
fn a_go_puts_away_what_was_typed_and_a_newer_go_replaces_it_and_esc_goes_home() {
    let (mut m, _) = live();
    m.text("b");
    assert!(m.typing());
    m.heard(went(GO));
    assert!(!m.typing(), "the line the person was typing in is put away: it was for something else");
    m.heard(went(GO + 1));
    m.heard(Heard::Trip(TripShown { look: GO, ..trip() }));
    settle(&mut m, 1.0);
    assert!(m.looking(), "an answer for the go that was replaced is not taken");
    assert_eq!(m.key("escape", false), Keyed::Handled);
    settle(&mut m, 5.0);
    assert!(m.scene().is_river() && !m.looking());
}

#[test]
fn with_reduce_motion_the_way_in_is_one_cross_fade() {
    let (mut m, _) = live();
    m.heard(Heard::Day(Frame { seq: 2, reduce_motion: true, ..frame() }));
    m.heard(went(GO));
    m.heard(Heard::Trip(TripShown { look: GO, ..trip() }));
    let spent = settle(&mut m, 5.0);
    assert!(spent <= 0.5, "{spent}");
    assert!(m.scene().land() > 0.0);
}

// ── #1985: the land costs twice the river, and is drawn less often ──

#[test]
fn the_timer_of_a_land_is_slower_and_the_rivers_is_as_it_was() {
    let (mut m, _) = live();
    m.idle_for(1.0);
    assert_eq!(m.period_ms(), Some(100), "the river drifts 10 a second, as it did");
    m.key("left", false);
    assert_eq!(m.period_ms(), Some(1000 / 24), "and moves 24 a second");
    ask(&mut m, "the Bangalore trip");
    assert_eq!(m.period_ms(), Some(50), "the light letting go for a trip is a change of shape: 20 a second, from the first picture");
    m.heard(Heard::Trip(trip()));
    settle(&mut m, 0.2);
    m.advance(1.3);
    m.draw();
    assert!(m.flying(), "on its way to the land");
    assert_eq!(m.period_ms(), Some(50), "flying into a land: 20 a second");
    settle(&mut m, 10.0);
    m.idle_for(2.0);
    assert_eq!(m.pace(), Pace::Drifting);
    assert_eq!(m.period_ms(), Some(125), "the land drifting: 8 a second");
    m.key("right", false);
    assert_eq!(m.period_ms(), Some(50), "travelling along it: 20 a second");
    m.key("escape", false);
    m.draw();
    assert_eq!(m.period_ms(), Some(50), "and on the way home it is still a land until it is the river");
    settle(&mut m, 10.0);
    m.idle_for(2.0);
    assert_eq!(m.period_ms(), Some(100), "home: the river as it was");
}
