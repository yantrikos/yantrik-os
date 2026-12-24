use super::*;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn typed() -> Source {
    Source { origin: Origin::Typed, switch_on: true, attachments: false, picked_window: false, mind_asked: false }
}

/// A test for each way a sentence is not the person's own typed words (#1931, round 2).
#[test]
fn only_what_the_person_typed_with_nothing_attached_is_asked() {
    assert!(may_ask(&typed(), "mute the sound"));
    for origin in [Origin::Spoken, Origin::Tapped, Origin::Program, Origin::Queued] {
        assert!(!may_ask(&Source { origin, ..typed() }, "mute the sound"), "{origin:?}");
    }
    assert!(!may_ask(&Source { switch_on: false, ..typed() }, "mute the sound"), "Settings: Plain commands without AI, off");
    assert!(!may_ask(&Source { attachments: true, ..typed() }, "mute the sound"));
    assert!(!may_ask(&Source { picked_window: true, ..typed() }, "mute the sound"));
    assert!(!may_ask(&Source { mind_asked: true, ..typed() }, "mute the sound"), "it may be the answer to a mind");
    assert!(!may_ask(&typed(), "volume 30\nvolume 40"), "pasted text of more than one line");
    assert!(!may_ask(&typed(), "mute the sound\r"));
}

#[test]
fn a_mind_that_asked_is_answered_by_the_mind() {
    assert!(mind_is_asking(true, "I can do that two ways. Which do you want?", false));
    assert!(mind_is_asking(true, "Which one?\n\n", false));
    assert!(mind_is_asking(true, "Here is the plan.\nShall I go ahead?\n", false));
    assert!(mind_is_asking(false, "", true), "a question card is open");
    assert!(!mind_is_asking(true, "Done. The note is saved.", false));
    assert!(!mind_is_asking(true, "Is it done? Yes.\nThe note is saved.", false), "its last line says something");
    assert!(!mind_is_asking(false, "Which one?", false), "the desktop's or the person's own line is not a mind's");
}

#[test]
fn the_same_words_while_they_are_being_done_are_done_once() {
    let mut running = Running::default();
    assert!(running.begin("Mute the sound"));
    assert!(!running.begin("mute the sound."), "Enter again on the same words");
    assert!(running.begin("lock my computer"), "other words are another command");
    running.end("mute the sound");
    assert!(running.begin("mute the sound"), "and once it has ended, they can be said again");
}

struct Fast;
impl World for Fast {
    fn now(&self) -> NaiveDateTime { NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(10, 0, 0).unwrap() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Some(vec![("notes".into(), "Notes".into())]) }
    fn notes(&self) -> Option<Vec<String>> { Some(vec![]) }
    fn note_text(&self, _: &str) -> Option<String> { None }
    fn events(&self) -> Option<Vec<Event>> { Some(vec![]) }
    fn volume(&self) -> Option<i64> { Some(40) }
}

struct Slow(Duration);
impl World for Slow {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        std::thread::sleep(self.0);
        Fast.apps()
    }
    fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
    fn note_text(&self, t: &str) -> Option<String> { Fast.note_text(t) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Fast.volume() }
}

#[test]
fn a_done_an_ask_and_a_not_mine_sentence_through_the_lane() {
    let w = Arc::new(Fast);
    match read("open notes", w.clone(), READING_BUDGET) {
        Verdict::Do(plan) => {
            assert_eq!(plan.done, "Notes is open.");
            assert_eq!(plan.steps.len(), 1);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(read("what's on my calendar tomorrow", w.clone(), READING_BUDGET), Verdict::Say(t) if t == "Tomorrow: nothing in your calendar."));
    match read("new note called Plans", Arc::new(Lists), READING_BUDGET) {
        Verdict::Do(plan) => assert_eq!(plan.steps.len(), 2),
        other => panic!("{other:?}"),
    }
    assert_eq!(read("new note", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("write me a poem about the sea", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("open photoshop", w, READING_BUDGET), Verdict::ToMind);
}

#[test]
fn a_question_is_the_line() {
    match read("new note called Trip", Arc::new(Lists), READING_BUDGET) {
        Verdict::ToMind => panic!("a note of that name is not there in `Lists`"),
        _ => {}
    }
    match read("new note called Shopping list", Arc::new(Lists), READING_BUDGET) {
        Verdict::Ask(q) => assert!(q.starts_with("There is already a note")),
        other => panic!("{other:?}"),
    }
}

/// A calendar that could not be read whole is not a day with nothing on it.
#[test]
fn a_day_of_a_calendar_that_was_not_read_is_the_minds() {
    struct NoCalendar;
    impl World for NoCalendar {
        fn now(&self) -> NaiveDateTime { Fast.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
        fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> { None }
        fn volume(&self) -> Option<i64> { None }
    }
    assert_eq!(read("what's on my calendar tomorrow", Arc::new(NoCalendar), READING_BUDGET), Verdict::ToMind);
}

/// Reading the machine takes over its budget: the sentence goes to the mind and nothing is done.
#[test]
fn a_slow_reader_sends_the_sentence_to_the_mind() {
    let t = Instant::now();
    let got = read("open notes", Arc::new(Slow(Duration::from_millis(600))), Duration::from_millis(100));
    assert_eq!(got, Verdict::ToMind);
    assert!(t.elapsed() < Duration::from_millis(400), "it gave up at the budget, not when the reader finished: {:?}", t.elapsed());
    // Within the budget, the same sentence is taken.
    assert!(matches!(read("open notes", Arc::new(Slow(Duration::from_millis(10))), Duration::from_millis(500)), Verdict::Do(_)));
}

#[test]
fn the_budget_is_three_hundred_milliseconds() {
    assert_eq!(READING_BUDGET, Duration::from_millis(300));
}

struct Log {
    seen: RefCell<Vec<String>>,
    fail_on: Option<usize>,
    made: Option<&'static str>,
}
impl Doer for Log {
    fn step(&self, s: &Step) -> Result<Settled, String> {
        let n = self.seen.borrow().len();
        self.seen.borrow_mut().push(format!("{}.{}", s.app, s.action));
        if self.fail_on == Some(n) {
            return Err("Notes did not answer".into());
        }
        Ok(Settled { shown: String::new(), made: self.made.map(str::to_string) })
    }
}

fn two_steps() -> Plan {
    let Verdict::Do(p) = read("open the note shopping list", Arc::new(Lists), READING_BUDGET) else { panic!() };
    assert_eq!(p.steps.len(), 2);
    p
}

struct Lists;
impl World for Lists {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
    fn notes(&self) -> Option<Vec<String>> { Some(vec!["Shopping list".into()]) }
    fn note_text(&self, _: &str) -> Option<String> { Some(String::new()) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Fast.volume() }
}

#[test]
fn done_is_said_after_every_step_has_settled() {
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, made: None };
    let plan = two_steps();
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note", "shell.open_app"]);
    assert_eq!(out, Outcome::Done { said: "\u{201c}Shopping list\u{201d} is open.".into(), made: None });
    assert!(line(&out).ends_with("No AI used"));
}

#[test]
fn the_first_failure_stops_the_rest_and_the_line_says_what_was_and_was_not_done() {
    let doer = Log { seen: RefCell::new(vec![]), fail_on: Some(0), made: None };
    let plan = two_steps();
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note"], "the second step is never tried");
    let Outcome::Stopped { done_steps, of, why } = &out else { panic!("{out:?}") };
    assert_eq!((*done_steps, *of, why.as_str()), (0, 2, "Notes did not answer"));
    let said = line(&out);
    assert!(said.contains("Not done") && said.contains("Notes did not answer"), "{said}");
    assert!(!said.contains("is open"), "never `done` after a failure: {said}");

    // A step that fails in the middle: the first is done, the line says so, and it is not `done`.
    let doer = Log { seen: RefCell::new(vec![]), fail_on: Some(1), made: None };
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note", "shell.open_app"]);
    let said = line(&out);
    assert!(said.contains("1 of 2"), "{said}");
    assert!(said.contains("Notes did not answer"), "{said}");
    assert!(!matches!(out, Outcome::Done { .. }));
}

#[test]
fn a_stopped_line_has_no_undo_for_what_was_not_done() {
    let plan = two_steps();
    assert_eq!(undo_for(&plan, &Outcome::Done { said: String::new(), made: None }), plan.undo);
    // A stopped plan did part of its work; the crate's undo is for the whole, so none is offered.
    let Verdict::Do(vol) = read("volume 10", Arc::new(Lists), READING_BUDGET) else { panic!() };
    assert!(vol.undo.is_some());
    assert_eq!(undo_for(&vol, &Outcome::Stopped { done_steps: 0, of: 1, why: "x".into() }), None);
}

/// A new event or reminder is taken back as exactly the one it made, by the id the calendar gave.
#[test]
fn the_undo_of_a_new_event_is_for_the_event_the_calendar_made() {
    let Verdict::Do(plan) = read("add lunch with Ravi to my calendar tomorrow at 3 pm", Arc::new(Lists), READING_BUDGET) else { panic!() };
    let undo = plan.undo.clone().expect("an undo is offered");
    assert_eq!((undo.app, undo.action), ("calendar", "delete_own_event"));
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, made: Some("ev-77") };
    let out = run(&plan, &doer);
    assert_eq!(undo_for(&plan, &out).unwrap().args, serde_json::json!({ "id": "ev-77" }));
    // The calendar gave no id: there is nothing exact to take back, so no Undo.
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, made: None };
    assert_eq!(undo_for(&plan, &run(&plan, &doer)), None);
    // The id is read from the app's own answer, for the add and for nothing else.
    let add = &plan.steps[0];
    assert_eq!(made_id(add, &serde_json::json!({ "added": "x", "id": "ev-9" })).as_deref(), Some("ev-9"));
    assert_eq!(made_id(add, &serde_json::json!({ "added": "x" })), None);
    assert_eq!(made_id(add, &serde_json::json!({ "id": " " })), None);
    let other = Step { app: "notes", action: "append", args: serde_json::json!({}) };
    assert_eq!(made_id(&other, &serde_json::json!({ "id": "n" })), None);
}

#[test]
fn undo_is_there_only_while_the_line_is_the_last() {
    let undo = Step { app: "shell", action: "set_mute", args: serde_json::json!({ "muted": false }) };
    let mut last = LastLine::default();
    last.line_added(7, Some(undo.clone()));
    assert_eq!(last.undo(7), Some(undo.clone()));
    assert_eq!(last.undo(6), None, "not that line");
    last.line_added(8, None);
    assert_eq!(last.undo(7), None, "another line came after it");
    assert_eq!(last.undo(8), None);
    last.line_added(9, Some(undo.clone()));
    assert_eq!(last.take(9), Some(undo), "pressing it uses it up");
    assert_eq!(last.take(9), None);
}

/// Windows and calendar wide enough for the sentences below, with every level readable.
struct Wide;
impl World for Wide {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Some(vec![("notes".into(), "Notes".into()), ("calendar".into(), "Calendar".into())]) }
    fn notes(&self) -> Option<Vec<String>> { Lists.notes() }
    fn note_text(&self, t: &str) -> Option<String> { Lists.note_text(t) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Some(50) }
    fn muted(&self) -> Option<bool> { Some(false) }
    fn brightness(&self) -> Option<i64> { Some(50) }
    fn quiet(&self) -> Option<bool> { Some(false) }
    fn dark(&self) -> Option<bool> { Some(false) }
}

#[test]
fn every_step_the_crate_can_make_has_a_road_in_the_shell() {
    let mut roads = 0;
    for said in [
        "open notes", "open the note shopping list", "volume 30", "volume up", "volume down", "mute the sound", "unmute the sound",
        "brightness 70", "brightness up", "brightness down", "lock the screen", "turn on do not disturb", "turn off do not disturb",
        "turn on dark mode", "switch to light mode", "add milk to my shopping list", "new note called Porto plans",
        "add lunch with Ravi to my calendar tomorrow at 3 pm", "remind me at 5 pm to call Dana",
    ] {
        let w: Arc<dyn World + Send + Sync> = Arc::new(Wide);
        match read(said, w, Duration::from_secs(5)) {
            Verdict::Do(plan) => {
                for s in plan.steps.iter().chain(plan.undo.iter()) {
                    assert_ne!(route(s), Road::None, "{said}: {}.{} has no road", s.app, s.action);
                    roads += 1;
                }
            }
            other => panic!("{said}: {other:?}"),
        }
    }
    assert!(roads >= 25, "the sentences were read: {roads}");
}

/// A sentence with a step the shell has no road for is not started at all: nothing is done on the way
/// to finding out. No window, no file and no move of an event has one in this step.
#[test]
fn a_step_with_no_road_sends_the_whole_sentence_to_the_mind() {
    for said in ["close the calendar", "find files about the lighthouse trip", "make a folder called Receipts", "move the dentist to 30 december"] {
        assert_eq!(read(said, Arc::new(Wide), READING_BUDGET), Verdict::ToMind, "{said}");
    }
    let s = |app, action| Step { app, action, args: serde_json::json!({}) };
    for (app, action) in [("shell", "close_window"), ("shell", "focus_window"), ("shell", "files_find"), ("shell", "files_new_folder"), ("calendar", "update_event"), ("calendar", "delete_event"), ("shell", "power_off"), ("email", "send"), ("notes", "set_content"), ("notes", "trash")] {
        assert_eq!(route(&s(app, action)), Road::None, "{app}.{action}");
    }
}

#[test]
fn the_roads() {
    let s = |app, action| Step { app, action, args: serde_json::json!({}) };
    assert_eq!(route(&s("shell", "set_do_not_disturb")), Road::SettingsToggle, "Settings' own toggle, never app.act");
    assert_eq!(route(&s("shell", "set_dark_style")), Road::SettingsToggle);
    assert_eq!(route(&s("shell", "open_app")), Road::Dock);
    assert_eq!(route(&s("shell", "set_volume")), Road::Shell);
    assert_eq!(route(&s("shell", "lock")), Road::Shell);
    assert_eq!(route(&s("notes", "append")), Road::AppAct);
    assert_eq!(route(&s("calendar", "add_event")), Road::AppAct);
    assert_eq!(route(&s("calendar", "delete_own_event")), Road::AppAct, "the take-back of the event the lane made, graded standard");
}

#[test]
fn most_sentences_are_seen_not_to_be_commands_without_reading_the_machine() {
    for said in ["open notes", "volume 30", "volume up", "mute the sound", "lock my computer", "add milk to my shopping list", "remind me at 5 pm to call Dana", "what's on my calendar tomorrow", "turn off dark mode"] {
        assert!(could_be(said, Fast.now()), "{said}");
    }
    for said in ["", "hello", "write me a poem about the sea", "how do I turn the volume up?", "summarise my inbox", "what can you do", "explain how the calendar works in detail please", "close the calendar", "mute", "louder"] {
        assert!(!could_be(said, Fast.now()), "{said}");
    }
}

#[test]
fn one_of_the_two_holds_a_sentence() {
    let c = Claim::new();
    assert!(c.act());
    assert!(!c.mind(), "the lane has started: it is never also the mind's");
    assert!(c.act(), "and asking again changes nothing");
    let c = Claim::new();
    assert!(c.mind());
    assert!(!c.act(), "the mind has it: the lane does nothing, however late it is");
    assert!(c.mind());
}

#[test]
fn only_one_thread_wins() {
    for _ in 0..200 {
        let c = Claim::new();
        let (a, b) = (c.clone(), c.clone());
        let t = std::thread::spawn(move || a.act());
        let m = b.mind();
        let acted = t.join().unwrap();
        assert!(acted != m, "exactly one: acted {acted}, mind {m}");
    }
}

#[test]
fn an_app_is_called_by_the_name_a_person_says() {
    assert_eq!(app_label("notes"), "Notes");
    assert_eq!(app_label("system-monitor"), "System Monitor");
    assert_eq!(app_label("music_player"), "Music Player");
}
