//! #1987: more things that happen at once, said the way people say them. Every line of `say_more.txt` is a
//! sentence in a fixed world with its exact verdict: `= sentence => code` is taken (the act or the answer, in full),
//! `- sentence` is not (it goes to the mind, as it does today). Silence before a wrong act: a near miss that is
//! taken is a failure, however plain it looks.
//!
//! Directives: `notes: A | B` the notes the machine holds from here on; `volume_line: yes|no` whether the
//! last line of the conversation was a volume line; `extra_event: Title` one more event (Saturday 26 December,
//! 08:00); `multi: yes|no` the events of several days (see `Desk::events`); `whole: yes|no` whether the calendar is
//! the whole one (it is, unless said); `today: N` the day of December (past 31, of January) it is, at 10:00 (24, unless said); `mind: yes|no` whether a mind has spoken in the conversation (no, unless
//! said); `pulled: all|none|A..B` the days of December (past 31, of January) pulled from Google in the last 30 minutes (all, unless said); `reset:` back to the default world.
//!
//! Codes: `vol N` `bri N` (from 55 and 50), `mute` `unmute` `lock` `dnd on|off` `dark on|off`, `open id Label`,
//! `tell text` (a reading, `¶` for a new line).

use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, World};

fn d(day: u32) -> NaiveDate {
    if day > 31 { NaiveDate::from_ymd_opt(2027, 1, day - 31).unwrap() } else { NaiveDate::from_ymd_opt(2026, 12, day).unwrap() }
}

#[derive(Clone)]
struct Desk {
    notes: Vec<String>,
    volume_line: bool,
    extra_event: Option<String>,
    multi: bool,
    whole: bool,
    mind: bool,
    today: u32,
    /// The days of December (past 31, of January) that were pulled from Google in the last 30 minutes, first and last; all of them unless said.
    pulled: (u32, u32),
}

impl Desk {
    fn new() -> Desk {
        Desk { notes: DEFAULT_NOTES.map(String::from).into(), volume_line: false, extra_event: None, multi: false, whole: true, mind: false, today: 24, pulled: (1, 99) }
    }
}

fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
    d(day).and_hms_opt(h, m, 0).unwrap()
}

impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        at(self.today, 10, 0)
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(
            [("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files"), ("terminal", "Terminal"), ("editor", "Editor"), ("weather", "Weather"), ("music", "Music Player"), ("browser", "Browser"), ("calculator", "Calculator"), ("settings", "Settings")]
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .into(),
        )
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(self.notes.clone())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        // One hour long, unless it has no time.
        let e = |id: &str, title: &str, day: u32, time: Option<(u32, u32)>| {
            let ev = Event::new(id, title, d(day), time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).unwrap()));
            match time {
                Some((h, m)) => ev.lasting(d(day), Some(at(day, h, m) + chrono::Duration::hours(1))),
                None => ev,
            }
        };
        let mut all = vec![
            e("a", "Dentist", 29, Some((9, 0))),
            e("b", "Team sync", 28, Some((10, 0))),
            e("c", "Team sync", 28, Some((14, 0))),
            e("d", "Market day", 30, None),
            e("e", "Lunch with Ravi", 25, Some((13, 0))),
            e("f", "Standup", 24, Some((9, 0))),
            e("g", "Planning", 24, Some((15, 0))),
        ];
        if let Some(t) = &self.extra_event {
            all.push(e("x", t, 26, Some((8, 0))));
        }
        if self.multi {
            let timed = |id: &str, title: &str, from: NaiveDateTime, to: NaiveDateTime| {
                // Until midnight is not on the next day.
                let until = if to.time() == NaiveTime::MIN { to.date().pred_opt().unwrap() } else { to.date() };
                Event::new(id, title, from.date(), Some(from.time())).lasting(until, Some(to))
            };
            let all_day = |id: &str, title: &str, from: u32, to: u32| Event::new(id, title, d(from), None).lasting(d(to), None);
            all.extend([
                // Wednesday to Sunday, begun before today.
                all_day("m1", "Holiday", 23, 27),
                // Over midnight, Saturday to Sunday.
                timed("m2", "Night train", at(26, 22, 0), at(27, 7, 0)),
                // Over a year's end.
                all_day("m3", "Conference", 30, 33),
                timed("m4", "Hotel", at(31, 15, 0), at(33, 11, 0)),
                // Until midnight, and no more.
                timed("m5", "Late show", at(28, 21, 0), at(29, 0, 0)),
                timed("m6", "Dinner", at(29, 19, 0), at(29, 21, 0)),
                // Over the end of a month.
                timed("m7", "Ferry", at(31, 23, 0), at(32, 6, 30)),
            ]);
        }
        Some(all)
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
    fn muted(&self) -> Option<bool> {
        Some(false)
    }
    fn brightness(&self) -> Option<i64> {
        Some(50)
    }
    fn quiet(&self) -> Option<bool> {
        Some(false)
    }
    fn dark(&self) -> Option<bool> {
        Some(false)
    }
    fn volume_line_before(&self) -> bool {
        self.volume_line
    }
    fn events_at_hand(&self) -> Option<Vec<Event>> {
        self.events()
    }
    fn calendar_whole(&self) -> bool {
        self.whole
    }
    fn mind_has_spoken(&self) -> bool {
        self.mind
    }
    fn days_pulled(&self, from: NaiveDate, to: NaiveDate) -> bool {
        let n = |date: NaiveDate| (date - d(1)).num_days() + 1;
        n(from) >= i64::from(self.pulled.0) && n(to) <= i64::from(self.pulled.1)
    }
}

fn plan(said: &str, world: &Desk) -> String {
    match answer(said, world) {
        Answer::Do { steps, done, undo } => {
            let steps: Vec<String> = steps.iter().map(|s| format!("{}.{} {}", s.app, s.action, s.args)).collect();
            let undo: Vec<String> = undo.iter().map(|u| format!("{}.{} {}", u.app, u.action, u.args)).collect();
            let undo = if undo.is_empty() { String::new() } else { format!(" | undo {}", undo.join("; ")) };
            format!("{} | says {done}{undo}", steps.join("; "))
        }
        Answer::Tell(text) => format!("tell {}", text.replace('\n', "¶")),
        Answer::NotMine => "NotMine".into(),
        other => format!("{other:?}"),
    }
}

fn level(n: i64, before: i64, what: &str, action: &str, says: &str) -> String {
    let undo = if n != before { format!(" | undo shell.{action} {{\"level\":{before}}}") } else { String::new() };
    format!("shell.{action} {{\"level\":{n}}} | says {says} {n}.{undo}").replace(what, what)
}

/// The exact plan a code stands for.
fn expand(code: &str) -> String {
    let (head, rest) = code.split_once(' ').unwrap_or((code, ""));
    match head {
        "vol" => level(rest.parse().unwrap(), 55, "", "set_volume", "Volume"),
        "bri" => level(rest.parse().unwrap(), 50, "", "set_brightness", "Brightness"),
        "mute" => r#"shell.set_mute {"muted":true} | says Muted. | undo shell.set_mute {"muted":false}"#.into(),
        "unmute" => r#"shell.set_mute {"muted":false} | says Sound is on."#.into(),
        "lock" => r#"shell.lock {} | says Locked."#.into(),
        "desktop" => r#"shell.show_desktop {} | says This is your desktop. Open windows are in the dock."#.into(),
        "dnd" if rest == "on" => r#"shell.set_do_not_disturb {"on":true} | says Nothing will disturb you. | undo shell.set_do_not_disturb {"on":false}"#.into(),
        "dnd" => r#"shell.set_do_not_disturb {"on":false} | says Notifications are back."#.into(),
        "dark" if rest == "on" => r#"shell.set_dark_style {"dark":true} | says Dark. | undo shell.set_dark_style {"dark":false}"#.into(),
        "dark" => r#"shell.set_dark_style {"dark":false} | says Light."#.into(),
        "open" => {
            let (id, label) = rest.split_once(' ').unwrap();
            format!("shell.open_app {{\"name\":\"{id}\"}} | says {label} is open.")
        }
        "tell" => format!("tell {rest}"),
        _ => panic!("no such code: {code}"),
    }
}

const DEFAULT_NOTES: [&str; 5] = ["Shopping list", "Trip", "Ideas for the garden", "Ideas for work", "Books to read"];

fn run(file: &str) -> (usize, usize, Vec<String>) {
    let mut desk = Desk::new();
    let (mut taken, mut missed, mut wrong) = (0, 0, Vec::new());
    for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(v) = line.strip_prefix("notes:") {
            desk.notes = v.split('|').map(|t| t.trim().to_string()).collect();
        } else if let Some(v) = line.strip_prefix("volume_line:") {
            desk.volume_line = v.trim() == "yes";
        } else if let Some(v) = line.strip_prefix("extra_event:") {
            desk.extra_event = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("multi:") {
            desk.multi = v.trim() == "yes";
        } else if let Some(v) = line.strip_prefix("whole:") {
            desk.whole = v.trim() == "yes";
        } else if let Some(v) = line.strip_prefix("today:") {
            desk.today = v.trim().parse().unwrap();
        } else if let Some(v) = line.strip_prefix("pulled:") {
            desk.pulled = match v.trim() {
                "all" => (1, 99),
                "none" => (100, 100),
                days => days.split_once("..").map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).expect("all, none or A..B"),
            };
        } else if let Some(v) = line.strip_prefix("mind:") {
            desk.mind = v.trim() == "yes";
        } else if line == "reset:" {
            desk = Desk::new();
        } else if let Some(rest) = line.strip_prefix("= ") {
            let (said, code) = rest.split_once(" => ").expect("sentence => code");
            taken += 1;
            let got = plan(said, &desk);
            if got != expand(code) {
                wrong.push(format!("{said}\n    wanted {}\n    got    {got}", expand(code)));
            }
            // A question may end in a question mark, an order may not. "What's next?" is as often said to a mind.
            let marked = plan(&format!("{said}?"), &desk);
            let same = code.starts_with("tell ") && !said.ends_with(['.', '!']) && !said.ends_with("next");
            let spaced = plan(&format!("{said} ?"), &desk);
            if spaced != marked {
                wrong.push(format!("{said} ?\n    got    {spaced}"));
            }
            if marked != if same { expand(code) } else { "NotMine".to_string() } {
                wrong.push(format!("{said}?\n    got    {marked}"));
            }
        } else if let Some(said) = line.strip_prefix("- ") {
            missed += 1;
            let got = plan(said, &desk);
            if got != "NotMine" {
                wrong.push(format!("{said}\n    wanted NotMine\n    got    {got}"));
            }
        } else {
            panic!("a line that is nothing: {line}");
        }
    }
    (taken, missed, wrong)
}

#[test]
fn every_sentence_of_say_more_has_its_verdict() {
    let (taken, missed, wrong) = run(include_str!("say_more.txt"));
    assert!(taken >= 130, "taken: {taken}");
    assert!(missed >= 120, "near misses: {missed}");
    assert!(taken + missed >= 250, "{}", taken + missed);
    assert!(wrong.is_empty(), "{} wrong of {}:\n{}", wrong.len(), taken + missed, wrong.join("\n"));
}

/// A line is not read for its own sake: what the lane reads of a sentence is never written anywhere. The
/// answer of a reading carries no step at all.
#[test]
fn a_reading_changes_nothing() {
    let desk = Desk::new();
    for said in ["what's on friday", "what time is it", "12 * 7", "when is the dentist"] {
        assert!(matches!(answer(said, &desk), Answer::Tell(_) | Answer::NotMine), "{said}");
    }
}

/// Typed words have the new forms. Speech from a held key keeps exactly what it had (a word the engine may have heard wrong is
/// never a bare `mute` or `lock`), and every other origin is the mind's, as before.
#[test]
fn only_typed_words_have_the_new_forms() {
    use std::sync::Arc;
    use std::time::Duration;
    use yantrik_say::heard::{judge, Bar, Confidence, Listened};
    use yantrik_say::lane::{may_ask, read_for, Origin, Source, Verdict};
    let bar = Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 };
    let sure = judge(Some(bar), Some(Confidence { avg_logprob: -0.1, no_speech_prob: 0.01, min_token_logprob: -0.3 }), &Listened::of_a_clean_hold(), "Mute.").unwrap();
    let world = || Arc::new(Desk::new());
    for said in ["mute", "lock", "louder", "dark mode", "open my notes", "launch notes", "what time is it", "what's on friday", "12 * 7"] {
        assert!(!matches!(read_for(Origin::Typed, said, world(), Duration::from_secs(2)), Verdict::ToMind), "typed: {said}");
        assert_eq!(read_for(Origin::Pressed(sure), said, world(), Duration::from_secs(2)), Verdict::ToMind, "spoken: {said}");
        for origin in [Origin::Spoken, Origin::Tapped, Origin::Program, Origin::Queued] {
            let source = Source { origin, switch_on: true, attachments: false, picked_window: false, mind_asked: false };
            assert!(!may_ask(&source, said), "{origin:?}: {said}");
        }
    }
    // What spoken words had, they keep.
    for said in ["mute the sound", "volume up", "lock my computer", "turn on dark mode"] {
        assert!(matches!(read_for(Origin::Pressed(sure), said, world(), Duration::from_secs(2)), Verdict::Do(_)), "{said}");
    }
}

/// "mute", "louder", "lock" and "2 + 2" do not wait for the calendar service: titles are checked against what is at hand (the
/// notes, and the events only when the service answers without being started), and a sum is checked against nothing.
#[test]
fn acts_do_not_wait_for_a_calendar_that_is_slow() {
    use std::time::{Duration, Instant};
    struct Slow(Desk);
    impl World for Slow {
        fn now(&self) -> NaiveDateTime {
            self.0.now()
        }
        fn apps(&self) -> Option<Vec<(String, String)>> {
            self.0.apps()
        }
        fn notes(&self) -> Option<Vec<String>> {
            self.0.notes()
        }
        fn note_text(&self, t: &str) -> Option<String> {
            self.0.note_text(t)
        }
        fn events(&self) -> Option<Vec<Event>> {
            std::thread::sleep(Duration::from_secs(5));
            self.0.events()
        }
        // The service is not up: nothing at hand (the default).
        fn calendar_whole(&self) -> bool {
            true
        }
        fn volume(&self) -> Option<i64> {
            self.0.volume()
        }
        fn muted(&self) -> Option<bool> {
            self.0.muted()
        }
    }
    let world = Slow(Desk::new());
    for said in ["mute", "unmute", "louder", "quieter", "lock", "dark mode", "open my notes", "2 + 2", "12 * 7", "10% of 240", "1.5 + 2.5"] {
        let t = Instant::now();
        let got = answer(said, &world);
        assert!(t.elapsed() < Duration::from_millis(500), "{said} waited {:?}", t.elapsed());
        assert!(matches!(got, Answer::Do { .. } | Answer::Tell(_)), "{said}: {got:?}");
    }
    // Still the mind's, at once, when a note has that very title (the notes are at hand).
    let mut desk = Desk::new();
    desk.notes.push("Mute".into());
    let t = Instant::now();
    assert_eq!(answer("mute", &Slow(desk)), Answer::NotMine);
    assert!(t.elapsed() < Duration::from_millis(500));
}

/// An event of that title that the service knows of **now** is still looked at; one it would have to be started for is not waited for.
#[test]
fn an_event_that_is_at_hand_still_makes_a_title() {
    let mut desk = Desk::new();
    desk.extra_event = Some("Mute".into());
    assert_eq!(answer("mute", &desk), Answer::NotMine);
}

/// A calendar that is up but slow (1.5 s was seen) does not hold "mute", "louder", "lock" or "what time is it": the check of titles
/// has about 50 ms of its own (`budget::within`, as the shell reads `events_at_hand`), and not back by then is no title.
#[test]
fn acts_do_not_wait_for_a_calendar_that_is_up_and_slow() {
    use std::time::{Duration, Instant};
    use yantrik_say::budget;
    struct UpButSlow(Desk, Duration);
    impl World for UpButSlow {
        fn now(&self) -> NaiveDateTime {
            self.0.now()
        }
        fn apps(&self) -> Option<Vec<(String, String)>> {
            self.0.apps()
        }
        fn notes(&self) -> Option<Vec<String>> {
            self.0.notes()
        }
        fn note_text(&self, t: &str) -> Option<String> {
            self.0.note_text(t)
        }
        fn events(&self) -> Option<Vec<Event>> {
            self.events_at_hand()
        }
        fn events_at_hand(&self) -> Option<Vec<Event>> {
            let (events, wait) = (self.0.events(), self.1);
            budget::within(budget::AT_HAND, move || {
                std::thread::sleep(wait);
                events
            })
        }
        fn calendar_whole(&self) -> bool {
            true
        }
        fn volume(&self) -> Option<i64> {
            self.0.volume()
        }
        fn muted(&self) -> Option<bool> {
            self.0.muted()
        }
    }
    let slow = UpButSlow(Desk::new(), Duration::from_millis(1500));
    for said in ["mute", "louder", "lock", "what time is it"] {
        let t = Instant::now();
        let got = answer(said, &slow);
        assert!(t.elapsed() < Duration::from_millis(400), "{said} waited {:?}", t.elapsed());
        assert!(matches!(got, Answer::Do { .. } | Answer::Tell(_)), "{said}: {got:?}");
    }
    // A calendar that answers inside the 50 ms is still looked at: an event called Mute is the mind's.
    let mut desk = Desk::new();
    desk.extra_event = Some("Mute".into());
    assert_eq!(answer("mute", &UpButSlow(desk, Duration::from_millis(5))), Answer::NotMine);
}

#[test]
fn a_read_that_is_late_is_no_read_and_one_in_time_is() {
    use std::time::{Duration, Instant};
    use yantrik_say::budget::within;
    let t = Instant::now();
    assert_eq!(within(Duration::from_millis(50), || { std::thread::sleep(Duration::from_millis(1500)); Some(1) }), None);
    assert!(t.elapsed() < Duration::from_millis(300), "{:?}", t.elapsed());
    assert_eq!(within(Duration::from_millis(500), || Some(7)), Some(7));
    // A read that has nothing is nothing, in time or not.
    assert_eq!(within::<u8>(Duration::from_millis(500), || None), None);
    // A read that panics is no read, and the caller goes on.
    assert_eq!(within::<u8>(Duration::from_millis(500), || panic!("the service fell over")), None);
}
