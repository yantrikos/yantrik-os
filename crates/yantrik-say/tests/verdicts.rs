//! The test that ends it (#1931, round 2): every line of `sentences.txt` and of `own_sentences.txt`
//! has a verdict, and the verdict is the exact plan or "not mine". A line that acts is listed here,
//! one by one, with its whole plan, so a new act cannot slip in. Anything not listed is `NotMine`.

use yantrik_say::{answer, day_words, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, World};

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

/// Thursday 24 December 2026, 10:00; a machine that can be read in full.
struct Desk {
    notes: Vec<String>,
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
    fn note_text(&self, title: &str) -> Option<String> {
        Some(if title == "Shopping list" { "# Shopping list\n\n- [ ] bread\n- [x] eggs\n".into() } else { String::new() })
    }
    fn events(&self) -> Option<Vec<Event>> {
        Some(vec![Event { id: "a".into(), title: "Dentist".into(), date: d(29), time: Some(NaiveTime::from_hms_opt(9, 0, 0).unwrap()), shared_or_repeats: false }])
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
}

const DEFAULT_NOTES: [&str; 5] = ["Shopping list", "Trip", "Ideas for the garden", "Ideas for work", "Books to read"];

/// What the sentence comes to, as one line: `app.action args; ...`, then ` | undo app.action args`.
fn plan(said: &str, world: &Desk) -> String {
    match answer(said, world) {
        Answer::Do { steps, done, undo } => {
            let steps: Vec<String> = steps.iter().map(|s| format!("{}.{} {}", s.app, s.action, s.args)).collect();
            let undo = undo.map(|u| format!(" | undo {}.{} {}", u.app, u.action, u.args)).unwrap_or_default();
            format!("{} | says {done}{undo}", steps.join("; "))
        }
        Answer::Day(date) => format!("Day {date} | says {}", day_words(date, world.now(), &world.events().unwrap())),
        Answer::Ask(q) => format!("Ask {q}"),
        Answer::NotMine => "NotMine".into(),
    }
}

/// Every sentence of the two files with the notes the machine held when it was said.
fn sentences() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for file in [include_str!("sentences.txt"), include_str!("own_sentences.txt")] {
        let mut notes = DEFAULT_NOTES.join(" | ");
        for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(list) = line.strip_prefix("notes:") {
                notes = list.trim().to_string();
            } else if line.starts_with("windows:") {
                // Windows are not read in this step.
            } else {
                out.push((notes.clone(), line.to_string()));
            }
        }
    }
    out
}

fn desk(notes: &str) -> Desk {
    Desk { notes: notes.split(" | ").map(str::to_string).collect() }
}

/// The only sentences that act, each with its whole plan. The notes a sentence was said among are
/// the first column: `-` for the default list, `*` when the notes make no difference.
const ACTS: &[(&str, &str, &str)] = &[
    // Said among notes that make "list" and "note" part of a title or not: whole titles, exactly.
    ("Shopping | Shopping list ideas | Trip", "add milk to my shopping list", r#"notes.open_note {"title":"Shopping"}; notes.append {"text":"milk\n","title":"Shopping"} | says Added “milk” to “Shopping”."#),
    ("Shopping | Shopping list ideas | Trip", "add milk to my shopping note", r#"notes.open_note {"title":"Shopping"}; notes.append {"text":"milk\n","title":"Shopping"} | says Added “milk” to “Shopping”."#),
    ("Shopping list | Shopping note | Trip", "add milk to my shopping note", r#"notes.open_note {"title":"Shopping note"}; notes.append {"text":"milk\n","title":"Shopping note"} | says Added “milk” to “Shopping note”."#),
    ("Work list | Work", "open the work note", r#"notes.open_note {"title":"Work"}; shell.open_app {"name":"notes"} | says “Work” is open."#),
    ("-", "add milk to my trip", r#"notes.open_note {"title":"Trip"}; notes.append {"text":"milk\n","title":"Trip"} | says Added “milk” to “Trip”."#),
    // The rest of the lines of the two files that act.
    ("*", "switch to dark mode", r#"shell.set_dark_style {"dark":true} | says Dark. | undo shell.set_dark_style {"dark":false}"#),
    ("*", "open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("*", "can you open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("*", "could you please open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("*", "brightness up", r#"shell.set_brightness {"level":60} | says Brightness 60. | undo shell.set_brightness {"level":50}"#),
    ("*", "brightness fifty", r#"shell.set_brightness {"level":50} | says Brightness 50."#),
    ("*", "lock my computer", r#"shell.lock {} | says Locked."#),
    ("*", "volume 30", r#"shell.set_volume {"level":30} | says Volume 30. | undo shell.set_volume {"level":55}"#),
];

/// What the brief says is said so, each with its whole plan, on the default notes. These are not in
/// the files; they are the commands there are.
const SAID_SO: &[(&str, &str)] = &[
    ("set the volume to 30", r#"shell.set_volume {"level":30} | says Volume 30. | undo shell.set_volume {"level":55}"#),
    ("volume up", r#"shell.set_volume {"level":65} | says Volume 65. | undo shell.set_volume {"level":55}"#),
    ("turn the volume down", r#"shell.set_volume {"level":45} | says Volume 45. | undo shell.set_volume {"level":55}"#),
    ("volume down", r#"shell.set_volume {"level":45} | says Volume 45. | undo shell.set_volume {"level":55}"#),
    ("mute the sound", r#"shell.set_mute {"muted":true} | says Muted. | undo shell.set_mute {"muted":false}"#),
    ("unmute the sound", r#"shell.set_mute {"muted":false} | says Sound is on."#),
    ("brightness 60", r#"shell.set_brightness {"level":60} | says Brightness 60. | undo shell.set_brightness {"level":50}"#),
    ("set the brightness to 60", r#"shell.set_brightness {"level":60} | says Brightness 60. | undo shell.set_brightness {"level":50}"#),
    ("brightness down", r#"shell.set_brightness {"level":40} | says Brightness 40. | undo shell.set_brightness {"level":50}"#),
    ("lock the screen", r#"shell.lock {} | says Locked."#),
    ("turn on do not disturb", r#"shell.set_do_not_disturb {"on":true} | says Nothing will disturb you. | undo shell.set_do_not_disturb {"on":false}"#),
    ("turn off do not disturb", r#"shell.set_do_not_disturb {"on":false} | says Notifications are back."#),
    ("turn off dark mode", r#"shell.set_dark_style {"dark":false} | says Light."#),
    ("switch to light mode", r#"shell.set_dark_style {"dark":false} | says Light."#),
    ("turn on dark mode", r#"shell.set_dark_style {"dark":true} | says Dark. | undo shell.set_dark_style {"dark":false}"#),
    ("open music player", r#"shell.open_app {"name":"music"} | says Music Player is open."#),
    ("open the note Trip", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("open the trip note", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("open the note shopping list", r#"notes.open_note {"title":"Shopping list"}; shell.open_app {"name":"notes"} | says “Shopping list” is open."#),
    ("add oat milk to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n","title":"Shopping list"} | says Added “oat milk” to “Shopping list”."#),
    ("add oat milk to my shopping list note", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n","title":"Shopping list"} | says Added “oat milk” to “Shopping list”."#),
    ("add 2 lemons to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] 2 lemons\n","title":"Shopping list"} | says Added “2 lemons” to “Shopping list”."#),
    ("new note called Porto plans", r#"notes.new_note {"title":"Porto plans"}; shell.open_app {"name":"notes"} | says “Porto plans” is ready."#),
    ("what's on my calendar today", "Day 2026-12-24 | says Today: nothing in your calendar."),
    ("what's on my calendar tomorrow", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("what's on my calendar on Friday", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("what's on my calendar on Tuesday", "Day 2026-12-29 | says Tuesday 29 December:\n09:00 Dentist"),
    ("remind me at 5 pm to call Dana", r#"calendar.add_event {"date":"2026-12-24","reminder_minutes":0,"time":"17:00","title":"call Dana"} | says I will remind you: “call Dana”, Thursday 24 December at 17:00. | undo calendar.delete_own_event {"id":"{made}"}"#),
    ("remind me tomorrow at 17:00 to call Dana", r#"calendar.add_event {"date":"2026-12-25","reminder_minutes":0,"time":"17:00","title":"call Dana"} | says I will remind you: “call Dana”, Friday 25 December at 17:00. | undo calendar.delete_own_event {"id":"{made}"}"#),
    ("add lunch with Ravi to my calendar tomorrow at 3 pm", r#"calendar.add_event {"date":"2026-12-25","time":"15:00","title":"lunch with Ravi"} | says In your calendar: “lunch with Ravi”, Friday 25 December at 15:00. | undo calendar.delete_own_event {"id":"{made}"}"#),
];

/// Questions: understood, one thing open, nothing done.
const ASKS: &[(&str, &str, &str)] = &[];

#[test]
fn every_sentence_has_a_verdict_and_only_the_listed_ones_act() {
    let mut wrong = Vec::new();
    let mut seen_acts = vec![false; ACTS.len()];
    let mut seen_asks = vec![false; ASKS.len()];
    let mut count = 0;
    for (notes, said) in sentences() {
        count += 1;
        let key = if notes == DEFAULT_NOTES.join(" | ") { "-" } else { notes.as_str() };
        let got = plan(&said, &desk(&notes));
        let act = ACTS.iter().position(|(n, s, _)| (*n == key || *n == "*") && *s == said);
        let ask = ASKS.iter().position(|(n, s, _)| (*n == key || *n == "*") && *s == said);
        match (act, ask) {
            (Some(i), _) => {
                seen_acts[i] = true;
                if got != ACTS[i].2 {
                    wrong.push(format!("[{key}] {said}\n    wanted {}\n    got    {got}", ACTS[i].2));
                }
            }
            (_, Some(i)) => {
                seen_asks[i] = true;
                if !got.starts_with("Ask ") || !got.contains(ASKS[i].2) {
                    wrong.push(format!("[{key}] {said}\n    wanted an ask holding {:?}\n    got {got}", ASKS[i].2));
                }
            }
            _ if got != "NotMine" => wrong.push(format!("[{key}] {said}\n    wanted NotMine\n    got    {got}")),
            _ => {}
        }
    }
    assert!(count >= 400, "both files were read: {count}");
    for (i, (n, s, _)) in ACTS.iter().enumerate() {
        assert!(seen_acts[i], "listed as an act but not a line of the files: [{n}] {s}");
    }
    for (i, (n, s, _)) in ASKS.iter().enumerate() {
        assert!(seen_asks[i], "listed as an ask but not a line of the files: [{n}] {s}");
    }
    assert!(wrong.is_empty(), "{} wrong of {count}:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn at_least_sixty_own_sentences_that_are_not_commands() {
    let own = include_str!("own_sentences.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).count();
    assert!(own >= 60, "{own}");
}

#[test]
fn what_is_said_so_is_done_exactly() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for (said, want) in SAID_SO {
        assert_eq!(plan(said, &desk), *want, "{said}");
        // And only said so: with a polite word in front the same plan, with a changed word none.
        assert_eq!(plan(&format!("please {said}"), &desk), *want, "please {said}");
    }
}

/// A new note of a name there is, an event or a reminder in the past: a question, and nothing done.
#[test]
fn a_thing_that_cannot_be_done_as_said_is_asked_about() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    assert!(plan("new note called trip", &desk).starts_with("Ask There is already a note"));
    assert!(plan("remind me at 9 am to call Dana", &desk).contains("already past"));
    assert!(plan("add lunch to my calendar today at 9 am", &desk).contains("already past"));
}

/// The "Not" column of the brief, one by one.
#[test]
fn the_not_column_is_the_minds() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for said in [
        // volume
        "turn it down", "louder", "quieter", "mute", "unmute",
        // brightness
        "brighter", "dimmer", "brightness 9", "set the brightness to 0", "brightness 0",
        // lock
        "lock",
        // do not disturb, dark mode
        "go dark", "dark mode", "light mode", "do not disturb",
        // an app: part of a name
        "open music", "open note", "open player", "open the notes",
        // a note: a title that is not exactly the words said
        "open the note shopping", "open the shop note", "add milk to my shop", "add milk to my shopping lists",
        // text that points
        "add this to my trip", "add that to my trip", "add it to my trip", "add these to my trip", "add your answer to my trip",
        "add last night to my trip", "add today's weather to my trip",
        // a new note without "called"
        "new note Porto plans", "new note: Porto plans",
        // a day without the calendar, or without the day
        "what's on tomorrow", "what's on", "what's on my calendar", "what's on my calendar on Thursday",
        // a reminder, time last or unsaid, or denied
        "remind me to book the table for Friday at 8", "remind me at 5 to call Dana", "remind me at 6 to call Dana",
        "remind me at 5 pm to not forget", "remind me at 5 pm to never forget", "remind me to call Dana at 5 pm",
        // an event without the calendar, or one that is another app's
        "add lunch tomorrow at 3 pm", "add lunch to my calendar tomorrow at 3",
        "add reminder to my calendar tomorrow at 3 pm", "add email Ravi to my calendar tomorrow at 3 pm",
        "add mail to my calendar tomorrow at 3 pm", "add message Dana to my calendar tomorrow at 3 pm",
        "add call Dana to my calendar tomorrow at 3 pm", "add alarm to my calendar tomorrow at 3 pm",
        // windows, files, moving an event: not in this step
        "close the calendar", "switch to the calendar", "minimise the calendar", "maximise the calendar", "close notes",
        "find files about the trip", "make a folder called Receipts", "new folder Receipts", "move the dentist to Friday at 3 pm",
        "reschedule the dentist to 30 december",
    ] {
        assert_eq!(plan(said, &desk), "NotMine", "{said}");
    }
}

/// Two things of one name are not chosen between, and a machine that cannot be read is not guessed at.
#[test]
fn a_name_two_things_have_and_a_list_that_is_not_whole_are_the_minds() {
    struct Twins;
    impl World for Twins {
        fn now(&self) -> NaiveDateTime { Desk { notes: vec![] }.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { Some(vec![("notes".into(), "Notes".into()), ("notes-two".into(), "Notes".into())]) }
        fn notes(&self) -> Option<Vec<String>> { Some(vec!["Trip".into(), "trip".into()]) }
        fn note_text(&self, _: &str) -> Option<String> { Some(String::new()) }
        fn events(&self) -> Option<Vec<Event>> { None }
        fn volume(&self) -> Option<i64> { None }
    }
    for said in ["open notes", "open the note trip", "open the trip note", "add milk to my trip", "volume up", "brightness up"] {
        assert_eq!(answer(said, &Twins), Answer::NotMine, "{said}");
    }
    // A level that cannot be read still sets a level that is said; it only has no undo.
    assert!(matches!(answer("volume 30", &Twins), Answer::Do { undo: None, .. }));
    assert!(matches!(answer("mute the sound", &Twins), Answer::Do { undo: None, .. }));
}

/// Undo is there only when something changed, and puts back what was there.
#[test]
fn undo_puts_back_what_was_there_and_only_when_something_changed() {
    struct Level { volume: i64, muted: bool, brightness: i64, quiet: bool, dark: bool }
    impl World for Level {
        fn now(&self) -> NaiveDateTime { Desk { notes: vec![] }.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { None }
        fn notes(&self) -> Option<Vec<String>> { None }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> { None }
        fn volume(&self) -> Option<i64> { Some(self.volume) }
        fn muted(&self) -> Option<bool> { Some(self.muted) }
        fn brightness(&self) -> Option<i64> { Some(self.brightness) }
        fn quiet(&self) -> Option<bool> { Some(self.quiet) }
        fn dark(&self) -> Option<bool> { Some(self.dark) }
    }
    let at = |volume, brightness| Level { volume, muted: false, brightness, quiet: false, dark: false };
    let undo = |said: &str, w: &Level| match answer(said, w) {
        Answer::Do { steps, undo, .. } => format!("{} -> {}", steps[0].args, undo.map_or("none".into(), |u| u.args.to_string())),
        other => format!("{other:?}"),
    };
    // 95 and up is 100; back is 95, not 85.
    assert_eq!(undo("volume up", &at(95, 50)), r#"{"level":100} -> {"level":95}"#);
    assert_eq!(undo("volume up", &at(100, 50)), r#"{"level":100} -> none"#, "nothing changed");
    assert_eq!(undo("volume down", &at(4, 50)), r#"{"level":0} -> {"level":4}"#);
    assert_eq!(undo("volume 30", &at(30, 50)), r#"{"level":30} -> none"#);
    assert_eq!(undo("volume 30", &at(55, 50)), r#"{"level":30} -> {"level":55}"#);
    // The screen is never set under 10 by a sentence, and an undo from there is the level it was.
    assert_eq!(undo("brightness down", &at(55, 15)), r#"{"level":10} -> {"level":15}"#);
    assert_eq!(undo("brightness down", &at(55, 10)), r#"{"level":10} -> none"#);
    assert_eq!(undo("brightness down", &at(55, 5)), r#"{"level":10} -> {"level":5}"#);
    assert_eq!(undo("brightness up", &at(55, 95)), r#"{"level":100} -> {"level":95}"#);
    assert_eq!(undo("brightness 60", &at(55, 60)), r#"{"level":60} -> none"#);
    // "mute" when it is muted has no Undo; unmute when it is not has none.
    let muted = Level { muted: true, ..at(55, 50) };
    assert_eq!(undo("mute the sound", &muted), r#"{"muted":true} -> none"#);
    assert_eq!(undo("unmute the sound", &muted), r#"{"muted":false} -> {"muted":true}"#);
    assert_eq!(undo("mute the sound", &at(55, 50)), r#"{"muted":true} -> {"muted":false}"#);
    assert_eq!(undo("unmute the sound", &at(55, 50)), r#"{"muted":false} -> none"#);
    let both = Level { quiet: true, dark: true, ..at(55, 50) };
    assert_eq!(undo("turn on do not disturb", &both), r#"{"on":true} -> none"#);
    assert_eq!(undo("turn off do not disturb", &both), r#"{"on":false} -> {"on":true}"#);
    assert_eq!(undo("switch to dark mode", &both), r#"{"dark":true} -> none"#);
    assert_eq!(undo("switch to light mode", &both), r#"{"dark":false} -> {"dark":true}"#);
}
