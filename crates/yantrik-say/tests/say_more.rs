//! #1987: more things that happen at once, said the way people say them. Every line of `say_more.txt` is a
//! sentence in a fixed world with its exact verdict: `= sentence => code` is taken (the act or the answer, in full),
//! `- sentence` is not (it goes to the mind, as it does today). Silence before a wrong act: a near miss that is
//! taken is a failure, however plain it looks.
//!
//! Directives: `notes: A | B` the notes the machine holds from here on; `volume_line: yes|no` whether the
//! last line of the conversation was a volume line; `extra_event: Title` one more event (Saturday 26 December,
//! 08:00); `reset:` back to the default world.
//!
//! Codes: `vol N` `bri N` (from 55 and 50), `mute` `unmute` `lock` `dnd on|off` `dark on|off`, `open id Label`,
//! `tell text` (a reading, `¶` for a new line).

use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, World};

fn d(day: u32) -> NaiveDate {
    if day > 31 { NaiveDate::from_ymd_opt(2027, 1, day - 31).unwrap() } else { NaiveDate::from_ymd_opt(2026, 12, day).unwrap() }
}

struct Desk {
    notes: Vec<String>,
    volume_line: bool,
    extra_event: Option<String>,
}

impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some(
            [("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files"), ("terminal", "Terminal"), ("editor", "Editor"), ("weather", "Weather"), ("music", "Music Player")]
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
        let e = |id: &str, title: &str, day: u32, time: Option<(u32, u32)>| Event {
            id: id.into(),
            title: title.into(),
            date: d(day),
            time: time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).unwrap()),
            shared_or_repeats: false,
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
    let mut desk = Desk { notes: DEFAULT_NOTES.map(String::from).into(), volume_line: false, extra_event: None };
    let (mut taken, mut missed, mut wrong) = (0, 0, Vec::new());
    for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(v) = line.strip_prefix("notes:") {
            desk.notes = v.split('|').map(|t| t.trim().to_string()).collect();
        } else if let Some(v) = line.strip_prefix("volume_line:") {
            desk.volume_line = v.trim() == "yes";
        } else if let Some(v) = line.strip_prefix("extra_event:") {
            desk.extra_event = Some(v.trim().to_string());
        } else if line == "reset:" {
            desk = Desk { notes: DEFAULT_NOTES.map(String::from).into(), volume_line: false, extra_event: None };
        } else if let Some(rest) = line.strip_prefix("= ") {
            let (said, code) = rest.split_once(" => ").expect("sentence => code");
            taken += 1;
            let got = plan(said, &desk);
            if got != expand(code) {
                wrong.push(format!("{said}\n    wanted {}\n    got    {got}", expand(code)));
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
    let desk = Desk { notes: DEFAULT_NOTES.map(String::from).into(), volume_line: false, extra_event: None };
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
    let world = || Arc::new(Desk { notes: DEFAULT_NOTES.map(String::from).into(), volume_line: false, extra_event: None });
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
