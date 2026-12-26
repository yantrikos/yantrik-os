use crate::host::{Handed, Host};
use crate::reader::{Heard, Reader};
use crate::{EVERY_SECONDS, MAX_KNOTS, MAX_LINE};
use yantrik_river::record::*;

fn recs() -> Records {
    Records {
        events: Source::Read(vec![EventRec::timed("Standup", 540.0, 555.0)]),
        unread_events: 0,
        promises: Source::Read(vec![PromiseRec { text: "Send the plan".into(), due: 500.0, done: false }]),
        mail: Source::Read(vec![]),
        made: Source::Read(vec![MadeRec { what: "Added the dentist".into(), at: 580.0, ..MadeRec::default() }]),
    }
}

fn heard(line: &str) -> Heard {
    Reader::new(format!("{line}\n").into_bytes().as_slice()).next_heard()
}

#[test]
fn the_first_day_is_written_at_once_and_reads_back_as_sentences() {
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&recs(), 600.0, Guard::Open)).expect("the first one is written");
    assert!(!line.contains('\n') && line.len() <= MAX_LINE);
    let Heard::Day(f) = heard(&line) else { panic!("a day") };
    assert_eq!(f.lines, vec!["Send the plan, due 08:20, still waiting.", "Standup, 09:00 to 09:15.", "Added the dentist"]);
    assert_eq!(f.opens.len(), 3);
    assert_eq!(f.day.now, 600.0);
    assert_eq!(f.day.moments[0].waits, true);
}

#[test]
fn nothing_about_the_records_goes_in_only_their_sentences() {
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&recs(), 600.0, Guard::Open)).unwrap();
    for word in ["Event", "Promise", "Made", "origin", "card", "helper", "receipt"] {
        assert!(!line.contains(word), "{word} in {line}");
    }
}

#[test]
fn a_day_waits_for_thirty_seconds_and_an_unchanged_one_is_written_again_after_them() {
    let mut h = Host::new();
    let b = build(&recs(), 600.0, Guard::Open);
    assert!(h.offer(100, Guard::Open, &b).is_some());
    assert!(h.offer(110, Guard::Open, &b).is_none(), "same day");
    let mut r2 = recs();
    r2.made = Source::Read(vec![]);
    let b2 = build(&r2, 601.0, Guard::Open);
    assert!(h.offer(100 + EVERY_SECONDS - 1, Guard::Open, &b2).is_none(), "changed, but too soon");
    assert!(h.offer(100 + EVERY_SECONDS, Guard::Open, &b2).is_some());
    assert!(h.offer(100 + EVERY_SECONDS + 1, Guard::Open, &b2).is_none(), "unchanged, and just written");
    assert!(
        h.offer(100 + 2 * EVERY_SECONDS, Guard::Open, &b2).is_some(),
        "the same day is written again every thirty seconds, so an app that dropped or hid it (Private mode that came and went between two looks) shows it again"
    );
}

#[test]
fn private_mode_writes_one_line_that_says_so_and_nothing_else_until_it_is_off() {
    let mut h = Host::new();
    h.offer(0, Guard::Open, &build(&recs(), 600.0, Guard::Open)).unwrap();
    let said = h.offer(1, Guard::Private, &build(&recs(), 600.0, Guard::Private)).expect("at once, not held for 30 s");
    assert_eq!(heard(&said), Heard::Private);
    assert!(!said.contains("Standup"));
    assert!(h.offer(2, Guard::Private, &build(&recs(), 601.0, Guard::Private)).is_none());
    assert!(h.offer(500, Guard::Private, &build(&recs(), 700.0, Guard::Private)).is_none());
    let back = h.offer(501, Guard::Open, &build(&recs(), 700.0, Guard::Open)).expect("the day returns when it is off, at once");
    assert!(matches!(heard(&back), Heard::Day(_)));
}

#[test]
fn locked_writes_nothing_and_what_it_held_is_not_kept_for_later_but_remade() {
    let mut h = Host::new();
    assert!(h.offer(0, Guard::Locked, &build(&recs(), 600.0, Guard::Locked)).is_none());
    h.offer(1, Guard::Open, &build(&recs(), 600.0, Guard::Open)).unwrap();
    assert!(h.offer(2, Guard::Locked, &build(&recs(), 600.0, Guard::Locked)).is_none());
    assert!(h.offer(3, Guard::Locked, &build(&recs(), 600.0, Guard::Locked)).is_none());
    assert!(h.offer(4, Guard::Open, &build(&recs(), 600.0, Guard::Open)).is_some(), "unlocked: written again at once");
}

#[test]
fn a_number_the_shell_handed_out_resolves_and_one_it_did_not_does_nothing() {
    let mut h = Host::new();
    let b = build(&recs(), 600.0, Guard::Open);
    let line = h.offer(0, Guard::Open, &b).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    // Knot 0 is the promise (08:20), knot 1 the event, knot 2 the made.
    assert_eq!(h.resolve(&Handed::line(f.seq, f.opens[0])), Some(Origin::Promise(0)));
    assert_eq!(h.resolve(&Handed::line(f.seq, f.opens[2])), Some(Origin::Made(0)));
    assert_eq!(h.resolve(&Handed::line(f.seq, 9999)), None, "not handed");
    assert_eq!(h.resolve(&Handed::line(f.seq + 7, f.opens[0])), None, "a day it never wrote");
    for junk in ["", "open", "open 1", "open x y", "open 1 2 3", "close 1 2", "open -1 0", "\u{0}"] {
        assert_eq!(h.resolve(junk), None, "{junk:?}");
    }
}

#[test]
fn private_mode_forgets_what_was_handed_so_an_old_number_opens_nothing() {
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&recs(), 600.0, Guard::Open)).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    h.offer(1, Guard::Private, &build(&recs(), 600.0, Guard::Private)).unwrap();
    assert_eq!(h.resolve(&Handed::line(f.seq, f.opens[0])), None);
}

#[test]
fn only_the_latest_two_days_are_remembered() {
    let mut h = Host::new();
    let mut seqs = vec![];
    for i in 0..4u64 {
        let mut r = recs();
        r.made = Source::Read(vec![MadeRec { what: format!("m{i}"), at: 580.0, ..MadeRec::default() }]);
        let line = h.offer(i * 100, Guard::Open, &build(&r, 600.0 + i as f32, Guard::Open)).unwrap();
        let Heard::Day(f) = heard(&line) else { panic!() };
        seqs.push((f.seq, f.opens[0]));
    }
    assert_eq!(h.resolve(&Handed::line(seqs[0].0, seqs[0].1)), None);
    assert!(h.resolve(&Handed::line(seqs[2].0, seqs[2].1)).is_some());
    assert!(h.resolve(&Handed::line(seqs[3].0, seqs[3].1)).is_some());
}

#[test]
fn more_than_two_hundred_knots_keep_the_nearest_to_now_and_say_so() {
    let mut r = recs();
    r.made = Source::Read((0..450).map(|i| MadeRec { what: format!("m{i}"), at: i as f32 * 1.3, ..MadeRec::default() }).collect());
    let b = build(&r, 600.0, Guard::Open);
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &b).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    assert_eq!(f.lines.len(), MAX_KNOTS);
    assert!(f.lines.iter().any(|l| l.contains("m449")), "the one at now is kept");
    assert!(!f.lines.iter().any(|l| l.ends_with("m0")), "the far one is not");
    assert!(f.summary.contains("200"), "{}", f.summary);
    // What was dropped does not resolve either: every number belongs to a knot that was written.
    assert_eq!(f.opens.len(), MAX_KNOTS);
}

#[test]
fn a_line_that_would_pass_the_bound_loses_its_farthest_knots_until_it_fits() {
    let mut r = recs();
    let long = "日".repeat(2000); // 200 characters is 600 bytes
    r.made = Source::Read((0..190).map(|i| MadeRec { what: format!("{long}{i}"), at: i as f32 * 3.1, ..MadeRec::default() }).collect());
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&r, 600.0, Guard::Open)).unwrap();
    assert!(line.len() <= MAX_LINE, "{}", line.len());
    let Heard::Day(f) = heard(&line) else { panic!("the reader takes what the host wrote") };
    assert!(!f.lines.is_empty() && f.lines.len() < 190);
}

#[test]
fn unreadable_sources_travel_as_their_sentences() {
    let mut r = recs();
    r.events = Source::Unreadable;
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&r, 600.0, Guard::Open)).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    assert_eq!(f.unreadable, vec!["I cannot read your calendar just now."]);
}

#[test]
fn reduce_motion_travels_with_the_day_and_a_change_of_it_is_a_change() {
    let mut h = Host::new();
    let b = build(&recs(), 600.0, Guard::Open);
    let Heard::Day(f) = heard(&h.offer(0, Guard::Open, &b).unwrap()) else { panic!() };
    assert!(!f.reduce_motion, "off unless the shell says so");
    h.set_reduce_motion(true);
    let Heard::Day(f) = heard(&h.offer(EVERY_SECONDS, Guard::Open, &b).expect("the same day, but the setting changed")) else { panic!() };
    assert!(f.reduce_motion);
}

#[test]
fn a_knot_the_shell_cannot_open_says_so_and_a_number_for_it_still_does_nothing() {
    use yantrik_river::record::Origin;
    let mut h = Host::new();
    let b = build(&recs(), 600.0, Guard::Open);
    let line = h.offer_with(0, Guard::Open, &b, &|o| !matches!(o, Origin::Made(_))).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    assert_eq!(f.openable, vec![true, true, false], "the made one has no screen to open");
    assert_eq!(h.resolve(&Handed::line(f.seq, f.opens[2])), None, "and asking anyway does nothing");
    assert!(h.resolve(&Handed::line(f.seq, f.opens[1])).is_some());
}

#[test]
fn offer_without_a_rule_makes_every_knot_openable() {
    let mut h = Host::new();
    let Heard::Day(f) = heard(&h.offer(0, Guard::Open, &build(&recs(), 600.0, Guard::Open)).unwrap()) else { panic!() };
    assert_eq!(f.openable, vec![true; 3]);
}

fn said_all(lines: &[String]) -> String {
    lines.join("\n")
}

#[test]
fn private_that_begins_while_the_slow_source_is_read_is_seen_again_right_before_the_write() {
    // The shell looked (open), read the calendar for two seconds, and in those seconds Private mode began.
    let mut h = Host::new();
    let built = build(&recs(), 600.0, Guard::Open);
    let asked = std::cell::Cell::new(0);
    let lines = h.offer_checked(0, Guard::Open, &built, &|_| true, &|| {
        asked.set(asked.get() + 1);
        Guard::Private
    });
    assert_eq!(asked.get(), 1, "asked once more, under the same look as the write");
    assert_eq!(lines.len(), 1);
    assert_eq!(heard(&lines[0]), Heard::Private, "the line that says so, and none of the day");
    for word in ["Standup", "Send the plan", "dentist"] {
        assert!(!said_all(&lines).contains(word), "{word}");
    }
    // And nothing of that day is kept for a number to open.
    assert_eq!(h.resolve("open 1 0"), None);
}

#[test]
fn locked_in_between_writes_nothing() {
    let mut h = Host::new();
    let built = build(&recs(), 600.0, Guard::Open);
    assert!(h.offer_checked(0, Guard::Open, &built, &|_| true, &|| Guard::Locked).is_empty());
}

#[test]
fn still_open_at_the_second_look_writes_the_day() {
    let mut h = Host::new();
    let built = build(&recs(), 600.0, Guard::Open);
    let lines = h.offer_checked(0, Guard::Open, &built, &|_| true, &|| Guard::Open);
    assert_eq!(lines.len(), 1);
    assert!(matches!(heard(&lines[0]), Heard::Day(_)));
}

#[test]
fn when_private_ends_the_shell_says_live_in_a_line_of_its_own_and_then_the_day() {
    let mut h = Host::new();
    let open = |h: &mut Host, t| h.offer_checked(t, Guard::Open, &build(&recs(), 600.0, Guard::Open), &|_| true, &|| Guard::Open);
    assert_eq!(open(&mut h, 0).len(), 1, "the first day: no `live`, the app has not been told Private");
    h.offer_checked(1, Guard::Private, &build(&recs(), 600.0, Guard::Private), &|_| true, &|| Guard::Private);
    let back = open(&mut h, 2);
    assert_eq!(back.len(), 2, "{back:?}");
    assert_eq!(heard(&back[0]), Heard::Live);
    assert!(!back[0].contains("Standup"), "`live` is a line of its own and carries nothing");
    assert!(matches!(heard(&back[1]), Heard::Day(_)));
    assert_eq!(open(&mut h, 3).len(), 0, "and only once");
}

#[test]
fn the_app_takes_no_day_after_private_until_live_and_a_day_before_it_is_dropped() {
    use crate::reader::Dropped;
    let mut h = Host::new();
    let day = |h: &mut Host, t| h.offer(t, Guard::Open, &build(&recs(), 600.0 + t as f32, Guard::Open)).unwrap();
    let first = day(&mut h, 0);
    let private = h.offer(1, Guard::Private, &build(&recs(), 600.0, Guard::Private)).unwrap();
    let second = day(&mut h, 100);
    // The lines in the wrong order: the day before `live`.
    let wire = format!("{first}\n{private}\n{second}\n{live}\n{third}\n", live = r#"{"v":1,"say":"live"}"#, third = day(&mut h, 200));
    let mut r = Reader::new(wire.as_bytes());
    assert!(matches!(r.next_heard(), Heard::Day(_)));
    assert_eq!(r.next_heard(), Heard::Private);
    assert_eq!(r.next_heard(), Heard::Dropped(Dropped::AfterPrivate), "no day while private, even a later one");
    assert_eq!(r.next_heard(), Heard::Live);
    assert!(matches!(r.next_heard(), Heard::Day(_)), "after `live`, days are taken again");
}

#[test]
fn live_with_anything_else_in_it_is_not_live() {
    use crate::reader::Dropped;
    let mut r = Reader::new(b"{\"v\":1,\"say\":\"live\",\"summary\":\"x\"}\n".as_slice());
    assert_eq!(r.next_heard(), Heard::Dropped(Dropped::Shape));
}

#[test]
fn a_line_the_shell_writes_has_no_break_or_control_character_in_a_sentence_and_at_most_200_characters() {
    let mut r = recs();
    r.events = Source::Read(vec![EventRec::timed(&format!("A\nB\u{7}{}", "z".repeat(900)), 540.0, 555.0)]);
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&r, 600.0, Guard::Open)).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!() };
    assert!(f.lines.iter().all(|l| l.chars().count() <= 200 && !l.chars().any(char::is_control)), "{:?}", f.lines);
}

#[test]
fn what_the_app_writes_is_at_most_200_characters_a_line_and_four_lines_a_second() {
    use crate::host::Outbox;
    let mut o = Outbox::new();
    assert_eq!(o.send("open 1 0\n".into(), 0).as_deref(), Some("open 1 0\n"));
    assert_eq!(o.send(format!("open 1 {}\n", "9".repeat(300)), 1), None, "too long: dropped, not cut");
    for t in 2..4 {
        assert!(o.send("open 1 1\n".into(), t).is_some());
    }
    assert!(o.send("open 1 2\n".into(), 5).is_some(), "the fourth in the second");
    assert_eq!(o.send("open 1 3\n".into(), 6), None, "the fifth is dropped");
    assert_eq!(o.send("open 1 3\n".into(), 999), None);
    assert!(o.send("open 1 3\n".into(), 1001).is_some(), "a second after the first, there is room again");
    assert_eq!(o.send("open 1 3\n".into(), 1001), None, "and the second is full again");
}

#[test]
fn a_knot_carries_its_short_name_its_end_and_what_is_said_when_it_is_chosen() {
    let mut r = recs();
    r.made = Source::Read(
        (0..3).map(|i| MadeRec { what: format!("N{i} was added."), at: 580.0 + i as f32, group: "g".into(), many: "{N} things were added.".into(), label: format!("N{i}"), ..MadeRec::default() }).collect(),
    );
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&r, 600.0, Guard::Open)).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!("a day") };
    assert_eq!(f.lines, vec!["Send the plan, due 08:20, still waiting.", "Standup, 09:00 to 09:15.", "Three things were added."]);
    assert_eq!(f.names, vec!["Send the plan", "Standup", "Three things were added"]);
    assert_eq!(f.ends, vec![None, Some(555.0), None]);
    assert_eq!(f.more, vec!["", "", "\"N0\", \"N1\" and \"N2\"."]);
}

#[test]
fn a_name_and_a_more_are_held_to_a_line_and_two_hundred_characters() {
    let line = r#"{"v":1,"say":"day","seq":1,"now":600.0,"flow":[],"knots":[],"unreadable":[],"summary":""}"#.replace("\"flow\":[]", &format!("\"flow\":{:?}", vec![0.0f32; 96]));
    let long = "x\ny".repeat(300);
    let knot = format!(r#"{{"at":10.0,"kind":"made","waits":false,"line":"l","open":0,"name":{long:?},"more":{long:?}}}"#);
    let Heard::Day(f) = heard(&line.replace("\"knots\":[]", &format!("\"knots\":[{knot}]"))) else { panic!("a day") };
    for t in [&f.names[0], &f.more[0]] {
        assert!(t.chars().count() <= 200 && !t.chars().any(char::is_control), "{t:?}");
    }
}

#[test]
fn live_follows_every_end_of_private_the_shell_sees_even_through_the_lock_screen() {
    let b = |g| build(&recs(), 600.0, g);
    let mut h = Host::new();
    h.offer(0, Guard::Open, &b(Guard::Open)).unwrap();
    assert_eq!(heard(&h.offer(1, Guard::Private, &b(Guard::Private)).unwrap()), Heard::Private);
    assert!(h.lines(2, Guard::Locked, &b(Guard::Locked), &|_| true).is_empty(), "locked: nothing is written");
    let after = h.lines(3, Guard::Open, &b(Guard::Open), &|_| true);
    assert_eq!(after.len(), 2, "live, then the day: {after:?}");
    assert_eq!(heard(&after[0]), Heard::Live);
    assert!(matches!(heard(&after[1]), Heard::Day(_)));
    // And again for a second Private after that, however soon.
    assert_eq!(heard(&h.offer(4, Guard::Private, &b(Guard::Private)).unwrap()), Heard::Private);
    let again = h.lines(5, Guard::Open, &b(Guard::Open), &|_| true);
    assert_eq!(again.len(), 2);
    assert_eq!(heard(&again[0]), Heard::Live);
}

#[test]
fn an_event_that_began_before_today_says_so_on_the_wire_and_nothing_else_does() {
    let mut r = recs();
    r.events = Source::Read(vec![EventRec::carried("Night shift", 840.0), EventRec::timed("Standup", 540.0, 555.0), EventRec::all_day("Offsite")]);
    let mut h = Host::new();
    let line = h.offer(0, Guard::Open, &build(&r, 600.0, Guard::Open)).unwrap();
    let Heard::Day(f) = heard(&line) else { panic!("a day") };
    let at = |name: &str| f.names.iter().position(|n| n == name).unwrap();
    assert_eq!(f.carried[at("Night shift")], true);
    assert_eq!(f.ends[at("Night shift")], Some(840.0));
    assert!(!f.carried[at("Standup")] && !f.carried[at("Offsite")]);
    assert_eq!(f.carried.len(), f.lines.len());
}

// ── #1985 round 2 ──

#[test]
fn the_end_of_private_mode_is_told_before_a_go_so_that_a_trip_said_at_once_is_not_lost() {
    let mut h = Host::new();
    let built = build(&recs(), 600.0, Guard::Open);
    let private = h.lines(1, Guard::Private, &built, &|_| true);
    assert_eq!(private.len(), 1);
    let crate::host::Asked::Look { live, looking, .. } = h.go("the Bangalore trip", 2_000, Guard::Open) else { panic!("a go") };
    let live = live.expect("Private was the last thing told: `live` goes first");
    assert_eq!(heard(&live), Heard::Live);
    assert!(looking.contains(r#""say":"go""#));
    // Told once: the day after it does not say it again.
    let day = h.lines(40, Guard::Open, &built, &|_| true);
    assert_eq!(day.len(), 1, "{day:?}");
    assert_ne!(heard(&day[0]), Heard::Live);
    // And nothing is said when Private was not the last thing told.
    let crate::host::Asked::Look { live, .. } = h.go("the Goa trip", 9_000, Guard::Open) else { panic!() };
    assert_eq!(live, None);
}

