//! #1989: a note made, a folder shown and the week asked, each in one sentence, before any account. Every line of
//! `hello.txt` is a sentence in a fixed world with its exact verdict (`= sentence => code` is taken, `- sentence` goes to the
//! mind), as in `say_more.rs`: a near miss that is taken is a failure, however plain it looks.
//!
//! The other half is who may ask. The new sentences are for typed words only; speech, a tapped card, a program and
//! the queue are the mind's, as they were.

use std::sync::Arc;
use std::time::Duration;
use yantrik_say::lane::{self, may_ask, read_for, Origin, Road, Source, Verdict};
use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, Step, World};

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

#[derive(Clone)]
struct Desk {
    notes: Vec<String>,
    folders: Vec<String>,
    thinks: bool,
}

const NOTES: [&str; 5] = ["Shopping list", "Trip", "Ideas for the garden", "Ideas for work", "Books to read"];
const FOLDERS: [&str; 8] = ["Documents", "Downloads", "Pictures", "Music", "Videos", "Desktop", "Projects", "Receipts"];

impl Desk {
    fn new() -> Desk {
        Desk { notes: NOTES.map(String::from).into(), folders: FOLDERS.map(String::from).into(), thinks: true }
    }
}

impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        // `documents` and `downloads` are apps of the real desktop, named by their ids: the folders of those names are not theirs.
        Some([("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files"), ("music", "Music Player"), ("documents", "Documents"), ("downloads", "Downloads")].map(|(a, b)| (a.to_string(), b.to_string())).into())
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(self.notes.clone())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        let t = |h| Some(NaiveTime::from_hms_opt(h, 0, 0).unwrap());
        Some(vec![Event::new("a", "Standup", d(24), t(9)), Event::new("b", "Lunch with Ravi", d(25), t(13)), Event::new("c", "Team sync", d(28), t(10))])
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
    fn folders(&self) -> Option<Vec<String>> {
        Some(self.folders.clone())
    }
    fn a_mind_can_think(&self) -> bool {
        self.thinks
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

/// The exact plan a code stands for.
fn expand(code: &str, world: &Desk) -> String {
    let (head, rest) = code.split_once(' ').unwrap_or((code, ""));
    match head {
        "note" => {
            let (title, items) = rest.split_once('|').expect("note Title | items");
            let (title, items) = (title.trim(), items.trim());
            let lines: Vec<&str> = if items.is_empty() { Vec::new() } else { items.split(';').map(str::trim).collect() };
            let body: String = lines.iter().map(|l| format!("- {l}\n")).collect();
            let args = if body.is_empty() { serde_json::json!({ "title": title }) } else { serde_json::json!({ "title": title, "text": body }) };
            let things = match lines.len() {
                0 => String::new(),
                1 => ", with 1 thing".to_string(),
                n => format!(", with {n} things"),
            };
            format!("notes.new_note {args} | says Made {title}{things}. | undo notes.take_back_note {{\"from\":\"{{made}}\"}}")
        }
        "folder" => format!("files.go {{\"name\":\"{rest}\"}} | says Files is open at {rest}."),
        "week" => plan("what's on this week", world),
        "open" => {
            let (id, label) = rest.split_once(' ').unwrap();
            format!("shell.open_app {{\"name\":\"{id}\"}} | says {label} is open.")
        }
        "tell" => format!("tell {rest}"),
        _ => panic!("no such code: {code}"),
    }
}

fn run(file: &str) -> (usize, usize, Vec<String>) {
    let mut desk = Desk::new();
    let (mut taken, mut missed, mut wrong) = (0, 0, Vec::new());
    for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(v) = line.strip_prefix("notes:") {
            desk.notes = v.split('|').map(|t| t.trim().to_string()).collect();
        } else if let Some(v) = line.strip_prefix("folders:") {
            desk.folders = v.split('|').map(|t| t.trim().to_string()).collect();
        } else if let Some(v) = line.strip_prefix("thinks:") {
            desk.thinks = v.trim() == "yes";
        } else if line == "reset:" {
            desk = Desk::new();
        } else if let Some(rest) = line.strip_prefix("= ") {
            let (said, code) = rest.split_once(" => ").expect("sentence => code");
            taken += 1;
            let (got, want) = (plan(said, &desk), expand(code, &desk));
            if got != want {
                wrong.push(format!("{said}\n    wanted {want}\n    got    {got}"));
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
fn every_sentence_of_hello_has_its_verdict() {
    let (taken, missed, wrong) = run(include_str!("hello.txt"));
    assert!(taken >= 40, "taken: {taken}");
    assert!(missed >= taken, "near misses: {missed} against {taken} taken");
    assert!(taken + missed >= 100, "{}", taken + missed);
    assert!(wrong.is_empty(), "{} wrong of {}:\n{}", wrong.len(), taken + missed, wrong.join("\n"));
}

/// The three sentences the first run offers, as the chat shows them and as the Lens suggests them, are the same three, and each
/// is done by the desktop itself on a machine with no mind and no account.
#[test]
fn the_three_offers_are_done_by_the_desktop_itself() {
    let lens = include_str!("../../yantrik-ui/src/lens.rs");
    let chat = include_str!("../../yantrik-ui-slint/ui/components/chat_chrome.slint");
    let list = lens.split_once("pub const FIRST_TASKS: [&str; 3] = [").expect("the list").1.split_once("];").unwrap().0;
    let offers: Vec<&str> = list.lines().map(str::trim).filter(|l| l.starts_with('"')).map(|l| l.trim_end_matches(',').trim_matches('"')).collect();
    assert_eq!(offers.len(), 3, "{offers:?}");
    let mut desk = Desk::new();
    desk.thinks = false;
    for offer in &offers {
        assert!(chat.contains(&format!("\"{offer}\"")), "the chat offers {offer}");
        assert!(matches!(answer(offer, &desk), Answer::Do { .. } | Answer::Tell(_)), "{offer}: {:?}", answer(offer, &desk));
        // As the lane reads it, typed: a step it has a road for, or a reading, never the mind.
        let verdict = read_for(Origin::Typed, offer, Arc::new(desk.clone()), Duration::from_secs(2));
        assert!(matches!(verdict, Verdict::Do(_) | Verdict::Say(_)), "{offer}: {verdict:?}");
    }
}

/// Typed words only. Speech, a tapped card, a program and the queue are the mind's, as before.
#[test]
fn only_typed_words_have_these_sentences() {
    use yantrik_say::heard::{judge, Bar, Confidence, Listened};
    let bar = Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 };
    let sure = judge(Some(bar), Some(Confidence { avg_logprob: -0.1, no_speech_prob: 0.01, min_token_logprob: -0.3 }), &Listened::of_a_clean_hold(), "Open music.").unwrap();
    let world = || Arc::new(Desk::new());
    for said in ["make a note called Groceries with milk, eggs and bread", "note: call the plumber", "show my documents", "show my downloads", "What's on my calendar this week?"] {
        assert!(!matches!(read_for(Origin::Typed, said, world(), Duration::from_secs(2)), Verdict::ToMind), "typed: {said}");
        assert_eq!(read_for(Origin::Pressed(sure), said, world(), Duration::from_secs(2)), Verdict::ToMind, "spoken: {said}");
        for origin in [Origin::Spoken, Origin::Tapped, Origin::Program, Origin::Queued] {
            let source = Source { origin, switch_on: true, attachments: false, picked_window: false, mind_asked: false };
            assert!(!may_ask(&source, said), "{origin:?}: {said}");
        }
    }
}

fn step(app: &'static str, action: &'static str, args: serde_json::Value) -> Step {
    Step { app, action, args }
}

/// The roads: the new note, the one take-back of it and Files at a folder are the only things added, and the rest of the list
/// is as it was.
#[test]
fn the_roads_are_the_old_ones_and_three_more() {
    assert_eq!(lane::route(&step("notes", "new_note", serde_json::json!({}))), Road::AppAct);
    assert_eq!(lane::route(&step("notes", "take_back_note", serde_json::json!({}))), Road::TakeBackNote);
    assert_eq!(lane::route(&step("files", "go", serde_json::json!({}))), Road::FilesGo);
    for (app, action) in [("notes", "trash"), ("notes", "update_note"), ("notes", "delete_note"), ("files", "move"), ("files", "delete"), ("files", "open"), ("files", "new_folder"), ("calendar", "delete_event")] {
        assert_eq!(lane::route(&step(app, action, serde_json::json!({}))), Road::None, "{app}.{action}");
    }
}

/// Undo of a note made is the take-back Notes made for exactly that note, and none when Notes made none.
#[test]
fn undo_of_a_note_is_the_take_back_notes_made_and_nothing_else() {
    let made = step("notes", "new_note", serde_json::json!({ "title": "Groceries", "text": "- milk\n" }));
    let key = "ab".repeat(32);
    let reply = serde_json::json!({ "accepted": true, "result": { "filename": "note-1.md", "take_back": { "action": "take_back_note", "args": { "id": "note-1.md", "key": key } } } });
    assert_eq!(lane::made_take_back(&made, &reply), Some(serde_json::json!({ "id": "note-1.md", "key": key })));
    // A key that is not Notes' (not hex, wrong length), a path for a file name, or another action: no take-back.
    for bad in [
        serde_json::json!({ "result": { "take_back": { "action": "take_back_note", "args": { "id": "note-1.md", "key": "zz".repeat(32) } } } }),
        serde_json::json!({ "result": { "take_back": { "action": "take_back_note", "args": { "id": "../note-1.md", "key": key } } } }),
        serde_json::json!({ "result": { "take_back": { "action": "trash", "args": { "id": "note-1.md", "key": key } } } }),
        serde_json::json!({ "result": { "filename": "note-1.md" } }),
    ] {
        assert_eq!(lane::made_take_back(&made, &bad), None, "{bad}");
    }
    let world = Desk::new();
    let Answer::Do { steps, done, undo } = answer("make a note called Groceries with milk, eggs", &world) else { panic!() };
    let plan = lane::Plan { steps, done: done.clone(), undo };
    let outcome = lane::Outcome::Done { said: done, made: Some(serde_json::json!({ "id": "note-1.md", "key": key })) };
    assert_eq!(lane::undo_for(&plan, &outcome), vec![step("notes", "take_back_note", serde_json::json!({ "id": "note-1.md", "key": key }))]);
    assert!(lane::undo_for(&plan, &lane::Outcome::Done { said: String::new(), made: None }).is_empty());
}

/// A reading changes nothing and a folder is not a window to a file: no step of these sentences is a change but the one note.
#[test]
fn nothing_else_is_changed() {
    let world = Desk::new();
    for said in ["open documents", "show my downloads", "What's on my calendar this week?"] {
        match answer(said, &world) {
            Answer::Do { steps, undo, .. } => {
                assert!(steps.iter().all(|s| (s.app, s.action) == ("files", "go")), "{said}");
                assert!(undo.is_empty(), "{said}");
            }
            Answer::Tell(_) => {}
            other => panic!("{said}: {other:?}"),
        }
    }
}

/// A press on one of the three offers is the person's own words (a card's text is not): only for a sentence that is exactly one of
/// the three constants the desktop is built with, and the rules of who may ask the lane are as they were.
#[test]
fn a_press_is_taken_as_typed_only_for_the_three_sentences_the_desktop_wrote() {
    let turn = include_str!("../../yantrik-ui/src/turn_source.rs");
    let door = turn.split_once("pub fn first_task_pressed").expect("the door").1.split_once("\n}\n").unwrap().0;
    let (checked, typed) = (door.find("crate::lens::FIRST_TASKS.contains(&text)").expect("an exact match against the three"), door.find("from_the_composer(f)").expect("typed"));
    assert!(checked < typed, "the match comes first");
    assert!(door.contains("} else {") && door.contains("        f()\n    }"), "any other text is sent as it was");
    // `lane_origin` still reads a program first, and a tapped card is still `Tapped`.
    let origin = turn.split_once("pub fn lane_origin()").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(origin.find("Source::Program => Origin::Program").unwrap() < origin.find("FROM_COMPOSER").unwrap());
    assert!(origin.contains("Source::Typed => Origin::Tapped"));
    // Its two doors: the chat's three offers and the Lens's own first tasks. Nothing else calls it.
    let chat = include_str!("../../yantrik-ui/src/wire/chat.rs").split("\n#[cfg(test)]").next().unwrap();
    let lens = include_str!("../../yantrik-ui/src/wire/lens.rs").split("\n#[cfg(test)]").next().unwrap();
    assert_eq!(chat.matches("first_task_pressed(").count(), 1);
    assert_eq!(lens.matches("first_task_pressed(").count(), 1);
    // The three are the Lens's constants, which the chat's screen is held to (`the_three_offers_are_done_by_the_desktop_itself`).
    let source = Source { origin: Origin::Tapped, switch_on: true, attachments: false, picked_window: false, mind_asked: false };
    assert!(!may_ask(&source, "Open Files and show me what's in Documents"), "a tapped card is still the mind's");
}

/// With no mind, a taken title says "open the note {title}" to see it; that promise is kept: the lane takes exactly that sentence
/// with no mind, and it is a step with a road (so no button is needed: the sentence is the way).
#[test]
fn the_sentence_a_taken_title_offers_is_one_the_lane_takes_with_no_mind() {
    let mut desk = Desk::new();
    desk.thinks = false;
    let said = match answer("make a note called Trip", &desk) {
        Answer::Tell(text) => text,
        other => panic!("{other:?}"),
    };
    assert!(said.contains("Say \u{201c}open the note Trip\u{201d} to see it."), "{said}");
    match answer("open the note Trip", &desk) {
        Answer::Do { steps, .. } => assert!(steps.iter().all(|s| lane::route(s) != Road::None)),
        other => panic!("{other:?}"),
    }
}
