use super::*;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn typed() -> Source {
    Source { typed: true, switch_on: true, attachments: false, picked_window: false }
}

#[test]
fn only_what_the_person_typed_with_nothing_attached_is_asked() {
    assert!(may_ask(&typed()));
    // A program on the socket, a queued message that was not typed, a mind, a schedule, a mail: all `typed: false`.
    assert!(!may_ask(&Source { typed: false, ..typed() }));
    assert!(!may_ask(&Source { switch_on: false, ..typed() }), "Settings: Plain commands without AI, off");
    assert!(!may_ask(&Source { attachments: true, ..typed() }));
    assert!(!may_ask(&Source { picked_window: true, ..typed() }));
}

struct Fast;
impl World for Fast {
    fn now(&self) -> NaiveDateTime { NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(10, 0, 0).unwrap() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Some(vec![("notes".into(), "Notes".into())]) }
    fn windows(&self) -> Option<Vec<String>> { Some(vec![]) }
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
    fn windows(&self) -> Option<Vec<String>> { Fast.windows() }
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
    assert!(matches!(read("what's on tomorrow", w.clone(), READING_BUDGET), Verdict::Say(t) if t == "Tomorrow: nothing in your calendar."));
    assert_eq!(read("new note", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("write me a poem about the sea", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("open photoshop", w, READING_BUDGET), Verdict::ToMind);
}

#[test]
fn a_question_is_the_line() {
    struct Two;
    impl World for Two {
        fn now(&self) -> NaiveDateTime { Fast.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
        fn windows(&self) -> Option<Vec<String>> { Some(vec!["Terminal 1".into(), "Terminal 2".into()]) }
        fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> { Fast.events() }
        fn volume(&self) -> Option<i64> { None }
    }
    match read("close the terminal", Arc::new(Two), READING_BUDGET) {
        Verdict::Ask(q) => assert!(q.starts_with("Which window?")),
        other => panic!("{other:?}"),
    }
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
    unsettled_on: Option<usize>,
}
impl Doer for Log {
    fn step(&self, s: &Step) -> Result<String, String> {
        let n = self.seen.borrow().len();
        self.seen.borrow_mut().push(format!("{}.{}", s.app, s.action));
        if self.fail_on == Some(n) {
            return Err("Notes did not answer".into());
        }
        if self.unsettled_on == Some(n) {
            return Err("it was not saved".into());
        }
        Ok(String::new())
    }
}

fn two_steps() -> Plan {
    let Verdict::Do(p) = read("open my shopping list", Arc::new(Lists), READING_BUDGET) else { panic!() };
    assert_eq!(p.steps.len(), 2);
    p
}

struct Lists;
impl World for Lists {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
    fn windows(&self) -> Option<Vec<String>> { Fast.windows() }
    fn notes(&self) -> Option<Vec<String>> { Some(vec!["Shopping list".into()]) }
    fn note_text(&self, _: &str) -> Option<String> { Some(String::new()) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Fast.volume() }
}

#[test]
fn done_is_said_after_every_step_has_settled() {
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, unsettled_on: None };
    let plan = two_steps();
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note", "shell.open_app"]);
    assert_eq!(out, Outcome::Done { said: "\u{201c}Shopping list\u{201d} is open.".into() });
    assert!(line(&out).ends_with("No AI used"));
}

#[test]
fn the_first_failure_stops_the_rest_and_the_line_says_what_was_and_was_not_done() {
    let doer = Log { seen: RefCell::new(vec![]), fail_on: Some(0), unsettled_on: None };
    let plan = two_steps();
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note"], "the second step is never tried");
    let Outcome::Stopped { done_steps, of, why } = &out else { panic!("{out:?}") };
    assert_eq!((*done_steps, *of, why.as_str()), (0, 2, "Notes did not answer"));
    let said = line(&out);
    assert!(said.contains("Not done") && said.contains("Notes did not answer"), "{said}");
    assert!(!said.contains("is open"), "never `done` after a failure: {said}");

    let doer = Log { seen: RefCell::new(vec![]), fail_on: Some(1), unsettled_on: None };
    let out = run(&plan, &doer);
    let said = line(&out);
    assert!(said.contains("1 of 2") || said.contains("did the first"), "{said}");
    assert!(said.contains("Notes did not answer"), "{said}");
    assert!(!out_is_done(&out));
}

fn out_is_done(o: &Outcome) -> bool {
    matches!(o, Outcome::Done { .. })
}

#[test]
fn a_stopped_line_has_no_undo_for_what_was_not_done() {
    let plan = two_steps();
    assert_eq!(undo_for(&plan, &Outcome::Done { said: String::new() }), plan.undo);
    // A stopped plan did part of its work; the crate's undo is for the whole, so none is offered.
    assert_eq!(undo_for(&plan, &Outcome::Stopped { done_steps: 1, of: 2, why: "x".into() }), None);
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

#[test]
fn every_step_the_crate_can_make_has_a_road_in_the_shell() {
    let w = Arc::new(Lists);
    let mut roads = 0;
    for said in [
        "open notes", "open my shopping list", "close the calendar", "go to the calendar", "minimise the calendar", "maximise the calendar",
        "volume 30", "louder", "quieter", "mute", "unmute", "brightness 70", "brighter", "dimmer", "lock", "do not disturb", "do not disturb off",
        "dark mode", "light mode", "add milk to my shopping list", "new note called Porto plans", "add lunch with Ravi on Saturday at 1",
        "remind me to call Dana at 5", 
    ] {
        let w2: Arc<dyn World + Send + Sync> = Arc::new(Wide(w.clone()));
        if let Verdict::Do(plan) = read(said, w2, Duration::from_secs(5)) {
            for s in plan.steps.iter().chain(plan.undo.iter()) {
                assert_ne!(route(s), Road::None, "{said}: {}.{} has no road", s.app, s.action);
                roads += 1;
            }
        }
    }
    assert!(roads >= 25, "the sentences were read: {roads}");
}

/// Windows and calendar wide enough for the sentences above.
struct Wide(Arc<Lists>);
impl World for Wide {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Some(vec![("notes".into(), "Notes".into()), ("calendar".into(), "Calendar".into())]) }
    fn windows(&self) -> Option<Vec<String>> { Some(vec!["Calendar".into()]) }
    fn notes(&self) -> Option<Vec<String>> { self.0.notes() }
    fn note_text(&self, t: &str) -> Option<String> { self.0.note_text(t) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Some(50) }
}

/// A sentence with a step the shell has no road for is not started at all: nothing is done on the way
/// to finding out. Files steps wait for a road the shell can settle (#1931).
#[test]
fn a_step_with_no_road_sends_the_whole_sentence_to_the_mind() {
    for said in ["find files about the lighthouse trip", "make a folder called Receipts"] {
        assert_eq!(read(said, Arc::new(Wide(Arc::new(Lists))), READING_BUDGET), Verdict::ToMind, "{said}");
    }
    // The move: even with the switch on, there is no road for it in this step.
    struct Moves;
    impl World for Moves {
        fn now(&self) -> NaiveDateTime { Fast.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
        fn windows(&self) -> Option<Vec<String>> { Fast.windows() }
        fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> {
            Some(vec![Event { id: "a".into(), title: "Dentist".into(), date: NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(), time: None, shared_or_repeats: false }])
        }
        fn volume(&self) -> Option<i64> { None }
        fn may_move_events(&self) -> bool { true }
    }
    assert_eq!(read("move the dentist to 30 december", Arc::new(Moves), READING_BUDGET), Verdict::ToMind);
}

/// An undo the shell has no road for is not offered; the act itself still is.
#[test]
fn an_undo_the_shell_can_do_is_kept() {
    let Verdict::Do(p) = read("volume 30", Arc::new(Wide(Arc::new(Lists))), READING_BUDGET) else { panic!() };
    assert!(p.undo.is_some());
}

#[test]
fn the_roads() {
    let s = |app, action| Step { app, action, args: serde_json::json!({}) };
    assert_eq!(route(&s("shell", "set_do_not_disturb")), Road::SettingsToggle, "Settings' own toggle, never app.act");
    assert_eq!(route(&s("shell", "set_dark_style")), Road::SettingsToggle);
    assert_eq!(route(&s("shell", "open_app")), Road::Dock);
    assert_eq!(route(&s("shell", "set_volume")), Road::Shell);
    assert_eq!(route(&s("shell", "files_find")), Road::None);
    assert_eq!(route(&s("shell", "files_new_folder")), Road::None);
    assert_eq!(route(&s("notes", "append")), Road::AppAct);
    assert_eq!(route(&s("calendar", "add_event")), Road::AppAct);
    // The move is the next step's, with its own road: nothing here reaches it.
    assert_eq!(route(&s("calendar", "update_event")), Road::None);
    // A made-up one is refused, not passed on.
    assert_eq!(route(&s("shell", "power_off")), Road::None);
    assert_eq!(route(&s("email", "send")), Road::None);
}

#[test]
fn most_sentences_are_seen_not_to_be_commands_without_reading_the_machine() {
    for said in ["open notes", "volume 30", "louder", "mute", "lock", "add milk to my shopping list", "move the dentist to Friday", "remind me to call Dana at 5", "what's on tomorrow", "dark mode"] {
        assert!(could_be(said, Fast.now()), "{said}");
    }
    for said in ["", "hello", "write me a poem about the sea", "how do I turn the volume up?", "summarise my inbox", "what can you do", "explain how the calendar works in detail please"] {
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
