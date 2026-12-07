//! A note's line becomes a promise (S4): the table of lines, then the pass over a note.

use std::fs;

use super::notes_dir::read_lines;
use super::promise_from_note::{gather_promises, parse, When, SOURCE};
use super::senses::CalEvent;
use super::store::{find, note_promises};
use super::told::told;
use super::tick::Switches;
use super::test_support::*;
use super::{describe, State};
use crate::people::People;

fn ev(id: &str, title: &str, start: f64) -> CalEvent {
    CalEvent { id: id.into(), title: title.into(), start, others: 1, attendees: Vec::new() }
}

/// The `n`th promise made (oldest first), whatever its id.
fn entry(c: &rusqlite::Connection, n: usize) -> Option<super::Entry> {
    let sid: Option<String> = c
        .query_row("SELECT source_id FROM agenda WHERE source = ?1 ORDER BY id LIMIT 1 OFFSET ?2", rusqlite::params![SOURCE, n as i64], |r| r.get(0))
        .ok();
    sid.and_then(|sid| find(c, SOURCE, &sid).unwrap())
}

fn one_priya() -> People {
    let mut p = People::new();
    p.see("Priya Rao", "priya@example.test", T0 - DAY);
    p
}

fn two_priyas() -> People {
    let mut p = one_priya();
    p.see("Priya Nair", "pn@example.test", T0 - 2.0 * DAY);
    p
}

/// (line, who it is to, what, when).
#[test]
fn twelve_lines_are_a_promise_or_not() {
    let before = |ws: &[&str]| When::Before(ws.iter().map(|w| w.to_string()).collect());
    let rows: Vec<(&str, Option<(&str, &str, When)>)> = vec![
        ("send Priya the pump quote before the review", Some(("Priya", "the pump quote", before(&["review"])))),
        ("buy stamps", None),
        ("email Anil the floor plan by 3pm", Some(("Anil", "the floor plan", When::Clock { hour: 15, min: 0 }))),
        ("tell Meera we are late", Some(("Meera", "we are late", When::Unsaid))),
        ("Bring Sam the keys by 15:30.", Some(("Sam", "the keys", When::Clock { hour: 15, min: 30 }))),
        ("give Priya a call", Some(("Priya", "a call", When::Unsaid))),
        ("send the quote to Priya", None),
        ("send it", None),
        ("share Anil's draft", None),
        ("call Priya about the pump", None),
        ("send everyone the minutes", None),
        ("forward Ravi the invoice before the demo day", Some(("Ravi", "the invoice", before(&["demo", "day"])))),
    ];
    assert_eq!(rows.len(), 12);
    for (line, want) in rows {
        let got = parse(line).map(|p| (p.name, p.what, p.when));
        let want = want.map(|(n, w, t)| (n.to_string(), w.to_string(), t));
        assert_eq!(got, want, "{line}");
    }
}

#[test]
fn a_clock_reads_am_pm_and_twenty_four_hour_and_nothing_else() {
    for (line, want) in [
        ("send Sam x by 12am", Some((0, 0))),
        ("send Sam x by 12pm", Some((12, 0))),
        ("send Sam x by 9:05am", Some((9, 5))),
        ("send Sam x by 13pm", None),
        ("send Sam x by 25:00", None),
        ("send Sam x by friday", None),
        ("send Sam x by 9", None),
    ] {
        let got = match parse(line).unwrap().when {
            When::Clock { hour, min } => Some((hour, min)),
            _ => None,
        };
        assert_eq!(got, want, "{line}");
    }
}

fn run(c: &rusqlite::Connection, items: &[&str], events: &[CalEvent], people: &People) -> Vec<super::promise_from_note::Made> {
    use super::senses::NoteInfo;
    let items: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    let note = super::notes_dir::NoteLines { info: NoteInfo::new("pump.md", "Pump visit", T0 - 60.0, &items), items };
    gather_promises(c, T0, T0 - 9.0 * HOUR, &[note], events, people, None).unwrap()
}

#[test]
fn a_line_to_one_priya_before_the_review_is_due_when_the_review_starts_and_inferred() {
    let c = mem();
    let review = ev("r1", "Pump design review", T0 + 3.0 * HOUR);
    let made = run(&c, &["send Priya the pump quote before the review", "buy stamps"], &[review], &one_priya());
    assert_eq!(made.len(), 1, "one promise, one receipt; 'buy stamps' is none");
    let e = entry(&c, 0).expect("the promise");
    assert_eq!((e.kind.as_str(), e.due_at), ("promise", Some(T0 + 3.0 * HOUR)));
    assert!(entry(&c, 1).is_none());
    let rows = note_promises(&c, SOURCE).unwrap();
    assert_eq!((rows[0].person.as_str(), rows[0].person_state.as_str(), rows[0].inferred), ("Priya Rao", "matched", true));
    assert_eq!(rows[0].person_id.as_deref(), Some("priya@example.test"));
    // What `yos screen` reads.
    let d = describe(&c, T0).unwrap();
    let p = &d["promises"][0];
    assert_eq!((p["to"].as_str(), p["match"].as_str(), p["inferred"].as_bool(), p["when"].as_str()), (Some("Priya Rao"), Some("matched"), Some(true), Some("in 3 hours")));
}

#[test]
fn two_priyas_means_it_asks_who() {
    let c = mem();
    let made = run(&c, &["send Priya the pump quote"], &[], &two_priyas());
    assert_eq!(made.len(), 1, "still a promise, still a receipt");
    let rows = note_promises(&c, SOURCE).unwrap();
    assert_eq!((rows[0].person.as_str(), rows[0].person_state.as_str(), rows[0].person_id.clone()), ("Priya", "ambiguous", None));
    assert_eq!(describe(&c, T0).unwrap()["promises"][0]["to"], "Priya (who?)");
}

#[test]
fn a_clock_time_is_today_and_an_unmatched_before_has_no_time() {
    let c = mem();
    run(&c, &["email Anil the plan by 3pm", "send Priya the quote before the gala"], &[ev("e", "Standup", T0 + HOUR)], &one_priya());
    let by = entry(&c, 0).unwrap();
    assert_eq!(by.due_at, Some(T0 - 9.0 * HOUR + 15.0 * HOUR));
    assert_eq!(by.title, "email Anil the plan by 3pm");
    let before = entry(&c, 1).unwrap();
    assert_eq!(before.due_at, None);
}

#[test]
fn a_second_pass_makes_no_second_receipt_and_a_removed_line_closes_its_promise() {
    let c = mem();
    assert_eq!(run(&c, &["send Priya the quote"], &[], &one_priya()).len(), 1);
    assert_eq!(run(&c, &["send Priya the quote"], &[], &one_priya()).len(), 0, "the same line, the same promise");
    run(&c, &["buy stamps"], &[], &one_priya());
    assert_eq!(entry(&c, 0).unwrap().state, State::Dropped);
    assert!(note_promises(&c, SOURCE).unwrap().is_empty());
}

#[test]
fn a_model_that_says_no_stops_it_and_with_none_the_first_pass_stands() {
    let c = mem();
    let items = vec!["send Priya the quote".to_string()];
    let note = super::notes_dir::NoteLines { info: super::senses::NoteInfo::new("n.md", "N", T0, &items), items };
    let no = |_: &str| false;
    assert!(gather_promises(&c, T0, T0, &[note], &[], &one_priya(), Some(&no)).unwrap().is_empty());
    assert!(note_promises(&c, SOURCE).unwrap().is_empty());
}

#[test]
fn a_ticked_line_in_a_real_note_gives_none() {
    let dir = std::env::temp_dir().join(format!("yos-s4-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.md"), "# Pump\n- [ ] send Priya the quote\n- [x] send Anil the plan\n- [ ] buy stamps\n").unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let notes = read_lines(&dir, now, 3600.0).unwrap();
    let c = mem();
    let mut people = People::new();
    people.see("Priya Rao", "priya@example.test", now);
    let made = gather_promises(&c, now, now, &notes, &[], &people, None).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(notes[0].items, ["send Priya the quote", "buy stamps"], "an item's index is its place among the unticked");
    fs::remove_dir_all(&dir).ok();
}

const ON: Switches = Switches { private: false, enabled: true };

fn at(t: f64) -> String {
    format!("at {}", (t - T0) / HOUR)
}

#[test]
fn an_agent_reads_no_name_and_no_line_of_a_promise_even_in_the_top_entries() {
    let c = mem();
    run(&c, &["send Priya the pump quote before the review"], &[ev("r1", "Pump design review", T0 + HOUR)], &one_priya());
    let mut d = describe(&c, T0).unwrap();
    let person = d.to_string();
    assert!(person.contains("pump quote") && person.contains("Priya Rao"), "the person's own view has both: {person}");
    assert!(d["top"].as_array().unwrap().iter().any(|e| e["kind"] == "promise"), "the promise ranks in the top entries");
    super::redact_for_agent(&mut d);
    let agent = d.to_string();
    for private in ["Priya", "pump", "quote", "Rao", "priya@"] {
        assert!(!agent.contains(private), "{private} reached the agent view: {agent}");
    }
    assert_eq!(d["promises"], serde_json::json!({ "count": 1 }));
    assert_eq!(d["top"][0]["kind"], "promise", "its kind, score and time stay");
}

#[test]
fn an_inferred_promise_is_not_in_told_and_a_confirmed_one_is_the_first_name_only() {
    let c = mem();
    run(&c, &["send Priya the pump quote before the review"], &[ev("r1", "Pump design review", T0 + 3.0 * HOUR)], &one_priya());
    assert!(told(&c, T0, ON, at).is_none(), "inferred: no harness sees it");
    c.execute("UPDATE agenda SET inferred = 0 WHERE source = ?1", [SOURCE]).unwrap(); // S19's Right press
    let t = told(&c, T0, ON, at).expect("confirmed: it joins").text;
    assert!(t.contains("Promise to Priya, at 3"), "{t}");
    for private in ["Rao", "pump", "quote", "priya@"] {
        assert!(!t.contains(private), "{private} is in told: {t}");
    }
}

#[test]
fn a_dropped_promise_is_not_made_again_and_inferred_is_not_rewritten() {
    let c = mem();
    assert_eq!(run(&c, &["send Priya the quote"], &[], &one_priya()).len(), 1);
    let id = entry(&c, 0).unwrap().id;
    super::store::move_to(&c, id, State::Dropped, super::store::By::Agenda, T0).unwrap();
    for _ in 0..3 {
        assert!(run(&c, &["send Priya the quote"], &[], &one_priya()).is_empty(), "the person dropped it: no second receipt");
    }
    let d = mem();
    run(&d, &["send Priya the quote"], &[], &one_priya());
    d.execute("UPDATE agenda SET inferred = 0", []).unwrap();
    run(&d, &["send Priya the quote"], &[], &one_priya());
    assert!(!note_promises(&d, SOURCE).unwrap()[0].inferred, "a confirmation is not overwritten by the next pass");
}

#[test]
fn an_edited_line_closes_the_old_promise_and_makes_a_new_one_with_its_own_receipt() {
    let c = mem();
    let first = run(&c, &["send Priya the quote"], &[], &one_priya());
    let second = run(&c, &["send Priya the invoice"], &[], &one_priya());
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].object_id, second[0].object_id);
    let rows = note_promises(&c, SOURCE).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "send Priya the invoice");
    assert_eq!(rows[0].note, "pump.md");
}

#[test]
fn a_receipt_id_is_bounded_and_unique_however_long_the_note_path_is() {
    use super::notes_dir::NoteLines;
    use super::senses::NoteInfo;
    let c = mem();
    let long = format!("{}/n.md", "folder/".repeat(60));
    let items: Vec<String> = vec!["send Priya the quote".into(), "send Priya the invoice".into()];
    let note = NoteLines { info: NoteInfo::new(&long, "N", T0, &items), items };
    let made = gather_promises(&c, T0, T0, &[note], &[], &one_priya(), None).unwrap();
    assert_eq!(made.len(), 2);
    assert!(made.iter().all(|m| m.object_id.len() <= 64), "{}", made[0].object_id);
    assert_ne!(made[0].object_id, made[1].object_id);
}

#[test]
fn ticking_the_item_above_changes_nothing_about_a_dropped_or_a_confirmed_promise() {
    let both = ["buy stamps", "send Priya the quote"];
    let after_tick = ["send Priya the quote"];
    // Dropped stays dropped.
    let c = mem();
    assert_eq!(run(&c, &both, &[], &one_priya()).len(), 1);
    let id = entry(&c, 0).unwrap().id;
    super::store::move_to(&c, id, State::Dropped, super::store::By::Agenda, T0).unwrap();
    assert!(run(&c, &after_tick, &[], &one_priya()).is_empty(), "nothing is made");
    assert!(note_promises(&c, SOURCE).unwrap().is_empty(), "no open promise came back");
    assert_eq!(entry(&c, 0).unwrap().state, State::Dropped);
    assert!(entry(&c, 1).is_none(), "no second row");
    // Confirmed stays confirmed.
    let d = mem();
    run(&d, &both, &[], &one_priya());
    d.execute("UPDATE agenda SET inferred = 0 WHERE source = ?1", [SOURCE]).unwrap();
    assert!(run(&d, &after_tick, &[], &one_priya()).is_empty());
    let rows = note_promises(&d, SOURCE).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].inferred, "still confirmed after the item above it was ticked");
}

#[test]
fn the_same_line_twice_is_two_promises_and_each_keeps_its_own_row() {
    let c = mem();
    let made = run(&c, &["send Priya the quote", "send Priya the quote"], &[], &one_priya());
    assert_eq!(made.len(), 2, "two rows");
    assert_eq!(note_promises(&c, SOURCE).unwrap().len(), 2);
    assert_eq!(made[0].object_id, made[1].object_id, "one object id, so one receipt");
}
