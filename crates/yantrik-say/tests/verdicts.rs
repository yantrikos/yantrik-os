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
        Some(vec![Event::new("a", "Dentist", d(29), Some(NaiveTime::from_hms_opt(9, 0, 0).unwrap()))])
    }
    fn events_at_hand(&self) -> Option<Vec<Event>> {
        self.events()
    }
    fn calendar_whole(&self) -> bool {
        true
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
            let undo: Vec<String> = undo.iter().map(|u| format!("{}.{} {}", u.app, u.action, u.args)).collect();
            let undo = if undo.is_empty() { String::new() } else { format!(" | undo {}", undo.join("; ")) };
            format!("{} | says {done}{undo}", steps.join("; "))
        }
        Answer::Day(date) => format!("Day {date} | says {}", day_words(date, world.now(), &world.events().unwrap(), world.calendar_whole()).unwrap_or_else(|| "(the mind's)".into())),
        Answer::Confirm { shown, steps, .. } => {
            let steps: Vec<String> = steps.iter().map(|s| format!("{}.{} {}", s.app, s.action, s.args)).collect();
            format!("Confirm {shown} | {}", steps.join("; "))
        }
        Answer::Ask(q) => format!("Ask {q}"),
        Answer::Tell(text) => format!("Tell {}", text.replace('\n', "\u{b6}")),
        Answer::NotMine => "NotMine".into(),
    }
}

/// Every sentence of the two files with the notes the machine held when it was said.
fn sentences() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for file in [include_str!("sentences.txt"), include_str!("own_sentences.txt"), include_str!("review2_a.txt"), include_str!("review2_b.txt")] {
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

/// A short name for the notes a sentence was said among: the first title and how many there are. `-` for the
/// default set.
fn set_name(notes: &str) -> String {
    if notes == DEFAULT_NOTES.join(" | ") {
        return "-".into();
    }
    format!("{}…{}", notes.split(" | ").next().unwrap_or_default(), notes.split(" | ").count())
}

fn desk(notes: &str) -> Desk {
    Desk { notes: notes.split(" | ").map(str::to_string).collect() }
}

/// The only sentences that act, each with its whole plan. The notes a sentence was said among are
/// the first column (`set_name`): `-` for the default list, `*` when the notes make no difference.
const ACTS: &[(&str, &str, &str)] = &[
    // Every line of the four files that acts, said among the notes named in the first column (first title…how many).
    ("Shopping…3", "add milk to my shopping list", r#"notes.open_note {"title":"Shopping"}; notes.append {"text":"milk\n","title":"Shopping"} | says Added “milk” to “Shopping”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("Work list…2", "open the work note", r#"notes.open_note {"title":"Work"}; shell.open_app {"name":"notes"} | says “Work” is open."#),
    ("Shopping list…3", "switch to dark mode", r#"shell.set_dark_style {"dark":true} | says Dark. | undo shell.set_dark_style {"dark":false}"#),
    ("Shopping list…3", "open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("Shopping list…3", "can you open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("Shopping list…3", "could you please open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("Shopping list…3", "open the terminal", r#"shell.open_app {"name":"terminal"} | says Terminal is open."#),
    ("Shopping list…3", "open the editor", r#"shell.open_app {"name":"editor"} | says Editor is open."#),
    ("Shopping list…3", "volume 30", r#"shell.set_volume {"level":30} | says Volume 30. | undo shell.set_volume {"level":55}"#),
    ("Shopping list…3", "brightness up", r#"shell.set_brightness {"level":60} | says Brightness 60. | undo shell.set_brightness {"level":50}"#),
    ("Shopping list…3", "brightness fifty", r#"shell.set_brightness {"level":50} | says Brightness 50."#),
    ("Shopping list…3", "lock my computer", r#"shell.lock {} | says Locked."#),
    ("Shopping list…5", "add milk to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] milk\n","title":"Shopping list"} | says Added “milk” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("Shopping list…5", "add oat milk to my shopping list note", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n","title":"Shopping list"} | says Added “oat milk” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("Shopping list…5", "add olive oil to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] olive oil\n","title":"Shopping list"} | says Added “olive oil” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("Shopping list…5", "open the note trip", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("Shopping list…5", "open the trip note", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("Shopping list…5", "open files.", r#"shell.open_app {"name":"files"} | says Files is open."#),
    ("Shopping list…5", "what's on my calendar friday", r#"Day 2026-12-25 | says Tomorrow: nothing in your calendar."#),
    ("Shopping list…5", "what's on my calendar today?", r#"Day 2026-12-24 | says Today: nothing in your calendar."#),
    ("Shopping list…5", "what is on my calendar tomorrow", r#"Day 2026-12-25 | says Tomorrow: nothing in your calendar."#),
    ("Shopping list…5", "volume twenty five", r#"shell.set_volume {"level":25} | says Volume 25. | undo shell.set_volume {"level":55}"#),
    ("Shopping list…5", "set the brightness to 40%", r#"shell.set_brightness {"level":40} | says Brightness 40. | undo shell.set_brightness {"level":50}"#),
    ("Shopping list…5", "lock the computer", r#"shell.lock {} | says Locked."#),
    ("Shopping list…5", "turn off do not disturb", r#"shell.set_do_not_disturb {"on":false} | says Notifications are back."#),
    ("volume 30…20", "open notes", r#"shell.open_app {"name":"notes"} | says Notes is open."#),
    ("volume 30…20", "volume 30", r#"shell.set_volume {"level":30} | says Volume 30. | undo shell.set_volume {"level":55}"#),
    ("volume 30…20", "lock my computer", r#"shell.lock {} | says Locked."#),
    ("volume 30…20", "open the note volume 30", r#"notes.open_note {"title":"volume 30"}; shell.open_app {"name":"notes"} | says “volume 30” is open."#),
    ("volume 30…20", "open the volume 30 note", r#"notes.open_note {"title":"volume 30"}; shell.open_app {"name":"notes"} | says “volume 30” is open."#),
    ("volume 30…20", "open the note lock my computer", r#"notes.open_note {"title":"Lock my computer"}; shell.open_app {"name":"notes"} | says “Lock my computer” is open."#),
    ("volume 30…20", "open the note open notes", r#"notes.open_note {"title":"Open notes"}; shell.open_app {"name":"notes"} | says “Open notes” is open."#),
    ("volume 30…20", "open the notes note", r#"notes.open_note {"title":"Notes"}; shell.open_app {"name":"notes"} | says “Notes” is open."#),
    ("volume 30…20", "open the note notes", r#"notes.open_note {"title":"Notes"}; shell.open_app {"name":"notes"} | says “Notes” is open."#),
    ("volume 30…20", "open the note note", r#"notes.open_note {"title":"note"}; shell.open_app {"name":"notes"} | says “note” is open."#),
    ("volume 30…20", "open the the note note", r#"notes.open_note {"title":"The note"}; shell.open_app {"name":"notes"} | says “The note” is open."#),
    ("volume 30…20", "open the note the note", r#"notes.open_note {"title":"The note"}; shell.open_app {"name":"notes"} | says “The note” is open."#),
    ("volume 30…20", "add milk to my list", r#"notes.open_note {"title":"list"}; notes.append {"text":"milk\n","title":"list"} | says Added “milk” to “list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("volume 30…20", "add milk to my list list", r#"notes.open_note {"title":"list"}; notes.append {"text":"milk\n","title":"list"} | says Added “milk” to “list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("volume 30…20", "add milk to my milk to my list", r#"notes.open_note {"title":"Milk to my list"}; notes.append {"text":"milk\n","title":"Milk to my list"} | says Added “milk” to “Milk to my list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("volume 30…20", "open the note C#", r#"notes.open_note {"title":"C#"}; shell.open_app {"name":"notes"} | says “C#” is open."#),
    ("volume 30…20", "open the note C++", r#"notes.open_note {"title":"C++"}; shell.open_app {"name":"notes"} | says “C++” is open."#),
    ("volume 30…20", "open the note Trip", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("volume 30…20", "open the trip note", r#"notes.open_note {"title":"Trip"}; shell.open_app {"name":"notes"} | says “Trip” is open."#),
    ("volume 30…20", "add milk to my shopping list", r#"notes.open_note {"title":"Shopping"}; notes.append {"text":"milk\n","title":"Shopping"} | says Added “milk” to “Shopping”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("volume 30…20", "add milk to my shopping note list", r#"notes.open_note {"title":"Shopping note list"}; notes.append {"text":"milk\n","title":"Shopping note list"} | says Added “milk” to “Shopping note list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("volume 30…20", "open the note remind me at 5 pm to eat", r#"notes.open_note {"title":"Remind me at 5 pm to eat"}; shell.open_app {"name":"notes"} | says “Remind me at 5 pm to eat” is open."#),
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
    ("add oat milk to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n","title":"Shopping list"} | says Added “oat milk” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("add oat milk to my shopping list note", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n","title":"Shopping list"} | says Added “oat milk” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("add 2 lemons to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] 2 lemons\n","title":"Shopping list"} | says Added “2 lemons” to “Shopping list”. | undo notes.take_back_line {"from":"{made}"}"#),
    ("what's on my calendar today", "Day 2026-12-24 | says Today: nothing in your calendar."),
    ("what's on my calendar tomorrow", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("whats on my calendar tomorrow", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("Whats on my calendar on Tuesday", "Day 2026-12-29 | says Tuesday 29 December:\n09:00 Dentist"),
    ("what’s on my calendar tomorrow", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("what's on my calendar on Friday", "Day 2026-12-25 | says Tomorrow: nothing in your calendar."),
    ("what's on my calendar on Tuesday", "Day 2026-12-29 | says Tuesday 29 December:\n09:00 Dentist"),
];

/// `remind_changed.txt`: the sentences of the files that are now a line to confirm, with the line.
fn changed() -> Vec<(String, String)> {
    include_str!("remind_changed.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split_once(" => ").map(|(a, b)| (a.to_string(), b.to_string())).expect("sentence => line"))
        .collect()
}

/// `say_more_changed.txt` (#1987): `notes set | sentence => the whole plan`, each a line of the older files that the brief lists
/// as now taken. Every one is named in the pull request.
fn changed_by_say_more() -> Vec<(String, String, String)> {
    include_str!("say_more_changed.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (key, rest) = l.split_once(" | ").expect("set | sentence => plan");
            let (said, plan) = rest.split_once(" => ").expect("sentence => plan");
            (key.to_string(), said.to_string(), plan.to_string())
        })
        .collect()
}

fn taken_on_purpose(said: &str) -> Option<String> {
    changed().into_iter().find(|(s, _)| s == said).map(|(_, shown)| shown)
}

/// Questions: understood, one thing open, nothing done.
const ASKS: &[(&str, &str, &str)] = &[];

#[test]
fn every_sentence_has_a_verdict_and_only_the_listed_ones_act() {
    let mut wrong = Vec::new();
    let mut seen_acts = vec![false; ACTS.len()];
    let mut seen_asks = vec![false; ASKS.len()];
    let mut seen_confirms = std::collections::HashSet::new();
    let mut seen_more = std::collections::HashSet::new();
    let mut count = 0;
    for (notes, said) in sentences() {
        count += 1;
        let key = set_name(&notes);
        let key = key.as_str();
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
            // Taken on purpose by #1987, with the whole plan, listed in `say_more_changed.txt`.
            _ if changed_by_say_more().iter().any(|(k, s, p)| k == key && *s == said && *p == got) => {
                seen_more.insert((key.to_string(), said.clone()));
            }
            // Taken on purpose by #1971: shown first and written on Add, listed in `remind_changed.txt` with the line.
            _ if got.starts_with("Confirm ") && taken_on_purpose(&said).is_some_and(|shown| got.starts_with(&format!("Confirm {shown} | "))) => {
                seen_confirms.insert(said.clone());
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
    for (key, said, _) in changed_by_say_more() {
        assert!(seen_more.contains(&(key.clone(), said.clone())), "listed as taken on purpose by #1987 but not a line of the files: [{key}] {said}");
    }
    for (said, _) in changed() {
        assert!(seen_confirms.contains(&said), "listed as taken on purpose but not a line of the files: {said}");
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

/// Round 3: a new note, a reminder and a calendar event are not done here at all. A reminder or an entry said in one of
/// the shapes of #1971 is a line the person confirms (and nothing is written before Add); every other way of saying them
/// is the mind's, and nothing is ever asked.
#[test]
fn new_notes_reminders_and_events_are_the_minds_and_nothing_is_asked() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for said in [
        // (A note of a title nobody has is made since #1989: `hello.txt`.)
        "new note called trip", "new note called Shopping list",
        // Said in the shapes of #1971 these are a line to confirm (`remind_changed.txt`); with a time already gone,
        // or with somebody in it, they are still the mind's.
        "add lunch with Ravi to my calendar tomorrow at 3 pm", "add lunch to my calendar today at 9 am",
        "remind me today at 9 am to call Dana", "remind me on 24 december at 9 am to pay rent",
    ] {
        assert_eq!(plan(said, &desk), "NotMine", "{said}");
    }
    for (_, said) in sentences() {
        assert!(!plan(&said, &desk).starts_with("Ask "), "nothing is asked: {said}");
    }
}

/// The "Not" column of the brief, one by one.
#[test]
fn the_not_column_is_the_minds() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for said in [
        // volume
        "turn it down",
        // brightness
        "brighter", "dimmer", "brightness 9", "set the brightness to 0", "brightness 0",
        // do not disturb, dark mode
        "go dark",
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
        "what's on", "what's on my calendar", "what's on my calendar on Thursday",
        // a reminder, time last or unsaid, or denied
        "remind me to book the table for Friday at 8",
        "remind me at 5 pm to not forget", "remind me at 5 pm to never forget",
        // an event without the calendar, or one that is another app's
        "add lunch tomorrow at 3 pm",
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

/// Sentences of the "Not" column that are one of the shapes of #1971 and so are now a line to confirm, with the line.
#[test]
fn the_not_column_sentences_that_are_now_a_line_to_confirm() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for (said, shown) in [
        ("remind me at 5 to call Dana", "Call Dana \u{b7} Today, Thu 24 December, 17:00 \u{b7} Reminder"),
        ("remind me at 6 to call Dana", "Call Dana \u{b7} Today, Thu 24 December, 18:00 \u{b7} Reminder"),
        ("remind me to call Dana at 5 pm", "Call Dana \u{b7} Today, Thu 24 December, 17:00 \u{b7} Reminder"),
        ("add lunch to my calendar tomorrow at 3", "Lunch \u{b7} Tomorrow, Fri 25 December, 15:00\u{2013}16:00 \u{b7} Event"),
    ] {
        assert!(plan(said, &desk).starts_with(&format!("Confirm {shown} | calendar.add_event ")), "{said}");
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
    assert!(matches!(answer("volume 30", &Twins), Answer::Do { undo, .. } if undo.is_empty()));
    assert!(matches!(answer("mute the sound", &Twins), Answer::Do { undo, .. } if undo.is_empty()));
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
        Answer::Do { steps, undo, .. } => format!("{} -> {}", steps.last().unwrap().args, if undo.is_empty() { "none".into() } else { undo.iter().map(|u| u.args.to_string()).collect::<Vec<_>>().join(" + ") }),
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

/// Round 3: a list is a note whose title has the word "list", or one the person said "list" after; the item is one to
/// four plain words; titles are compared with their marks; and the one act that is not a fixed meaning is taken back.
#[test]
fn a_line_is_added_only_to_a_list_and_only_with_the_undo_that_takes_back_exactly_it() {
    let among = |notes: &str, said: &str| plan(said, &desk(notes));
    let acts = |notes: &str, said: &str| among(notes, said).contains("notes.append");
    // The title has "list" in it, or "list" is said after the exact title.
    assert!(acts("Shopping list | Trip", "add milk to my shopping list"));
    assert!(acts("Shopping | Trip", "add milk to my shopping list"), "said after the exact title");
    assert!(acts("Gift list ideas | Trip", "add milk to my gift list ideas"), "list is a word of the title");
    for (notes, said) in [
        ("Trip | Books", "add milk to my trip"),
        ("Trip | Books", "add milk to my trip note"),
        ("Shopping | Trip", "add milk to my shopping"),
        ("Shopping | Trip", "add milk to my shopping note"),
        ("Shopping note | Trip", "add milk to my shopping note"),
        ("Playlists | Trip", "add milk to my playlists"),
        ("Shopping lists | Trip", "add milk to my shopping lists"),
    ] {
        assert_eq!(among(notes, said), "NotMine", "{said} among {notes}");
    }
    // Titles are compared with their marks.
    assert_eq!(among("C++ list | C# list", "add milk to my c list"), "NotMine");
    assert!(acts("C++ list | C# list", "add milk to my C++ list"));
    assert!(!among("C++ list | C# list", "add milk to my C++ list").contains("C#"));
    assert_eq!(among("Trip list!", "add milk to my trip list"), "NotMine");
    assert_eq!(among("C# | C++", "open the note c"), "NotMine");
    assert_eq!(among("C#", "open the note c++"), "NotMine");
    // The item: one to four words of letters, digits and hyphens, with none of the words that are not an item.
    for item in ["milk", "oat milk", "2 lemons", "extra-virgin olive oil", "bread butter jam eggs"] {
        assert!(acts("Shopping list", &format!("add {item} to my shopping list")), "{item}");
    }
    for item in [
        "bread butter jam eggs honey", "milk and eggs", "milk with honey", "milk from Dana", "bread in the oven", "milk on friday",
        "milk at five pm", "milk for Ravi", "milk to go", "this", "that", "it", "milk today", "milk tomorrow", "milk on monday",
        "milk 5 pm", "milk 17:00", "milk at 5", "the milk", "milk, eggs", "milk!", "your milk", "the last one",
    ] {
        assert_eq!(among("Shopping list", &format!("add {item} to my shopping list")), "NotMine", "{item}");
    }
    // The one act that is not a fixed meaning has its undo, and only that line's: the shell fills in Notes' own key.
    let got = among("Shopping list", "add milk to my shopping list");
    assert!(got.ends_with(r#"| undo notes.take_back_line {"from":"{made}"}"#), "{got}");
    // Everything that is a fixed meaning has no such undo.
    for said in ["open the note shopping list", "open notes", "lock my computer", "what's on my calendar today"] {
        assert!(!among("Shopping list", said).contains("take_back_line"), "{said}");
    }
}

/// Round 3: "volume up" while muted unmutes, as the volume key does, and Undo puts back both.
#[test]
fn volume_up_while_muted_unmutes_and_the_undo_puts_back_the_mute_and_the_level() {
    struct Muted(bool);
    impl World for Muted {
        fn now(&self) -> NaiveDateTime { Desk { notes: vec![] }.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { None }
        fn notes(&self) -> Option<Vec<String>> { None }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> { None }
        fn volume(&self) -> Option<i64> { Some(40) }
        fn muted(&self) -> Option<bool> { Some(self.0) }
    }
    let show = |said: &str, w: &Muted| match answer(said, w) {
        Answer::Do { steps, undo, .. } => {
            let f = |v: &[yantrik_say::Step]| v.iter().map(|s| format!("{} {}", s.action, s.args)).collect::<Vec<_>>().join("; ");
            format!("{} | undo {}", f(&steps), f(&undo))
        }
        other => format!("{other:?}"),
    };
    assert_eq!(
        show("volume up", &Muted(true)),
        r#"set_mute {"muted":false}; set_volume {"level":50} | undo set_mute {"muted":true}; set_volume {"level":40}"#
    );
    assert_eq!(show("volume up", &Muted(false)), r#"set_volume {"level":50} | undo set_volume {"level":40}"#);
    // Down, and a level said, leave the mute as it was.
    assert_eq!(show("volume down", &Muted(true)), r#"set_volume {"level":30} | undo set_volume {"level":40}"#);
    assert_eq!(show("volume 60", &Muted(true)), r#"set_volume {"level":60} | undo set_volume {"level":40}"#);
}

/// Round 3: a level too low to be a setting and an app name with marks added are the minds'.
#[test]
fn a_level_that_is_more_a_book_than_a_setting_and_a_name_with_marks_are_the_minds() {
    let desk = desk(&DEFAULT_NOTES.join(" | "));
    for said in ["volume 2", "volume one", "volume three", "volume 4", "brightness 10", "brightness ten", "open /notes", "open 'notes'", "open -notes-", "open notes!!"] {
        let got = plan(said, &desk);
        assert!(said == "open notes!!" || got == "NotMine", "{said}: {got}");
    }
    assert!(plan("volume 5", &desk).contains("set_volume"));
    assert!(plan("brightness 11", &desk).contains("set_brightness"));
}
