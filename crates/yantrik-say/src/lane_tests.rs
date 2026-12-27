use super::*;
use std::cell::RefCell;
use std::sync::atomic::AtomicU32;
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
    assert!(mind_is_asking(true, "I can do that two ways. Which do you want?", false, "volume 40"));
    assert!(mind_is_asking(true, "Which one?\n\n", false, "volume 40"));
    assert!(mind_is_asking(true, "Here is the plan.\nShall I go ahead?\n", false, "yes"));
    // A question mark anywhere in the mind's last message: its last line may say something after it.
    assert!(mind_is_asking(true, "Which is done? The first.\nThe note is saved.", false, "volume 40"));
    assert!(mind_is_asking(true, "Which day?\n\n- Monday\n- Friday", false, "volume 40"));
    assert!(mind_is_asking(true, "Do you want the volume lower\u{ff1f} Say so.", false, "volume 40"));
    assert!(mind_is_asking(false, "", true, "volume 40"), "a question card is open");
    assert!(!mind_is_asking(true, "Done. The note is saved.", false, "volume 40"));
    assert!(!mind_is_asking(false, "Which one?", false, "volume 40"), "the desktop's or the person's own line is not a mind's");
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
    fn calendar_whole(&self) -> bool { true }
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
    fn calendar_whole(&self) -> bool { true }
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
    match read("add milk to my shopping list", Arc::new(Lists), READING_BUDGET) {
        Verdict::Do(plan) => assert_eq!((plan.steps.len(), plan.undo.len()), (2, 1)),
        other => panic!("{other:?}"),
    }
    assert_eq!(read("new note", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("write me a poem about the sea", w.clone(), READING_BUDGET), Verdict::ToMind);
    assert_eq!(read("open photoshop", w, READING_BUDGET), Verdict::ToMind);
}

/// Round 3: nothing is asked any more ("Which day did you mean?" is gone), and a reminder and an event are not the lane's at
/// all. (A new note said in the one plain way is, since #1989: `tests/hello.txt`.)
#[test]
fn nothing_is_asked_and_what_comes_back_later_is_the_minds() {
    for said in ["new note", "new note about Plans", "remind me at 5 pm to call Dana", "add lunch to my calendar today at 9 am", "remind me at 9 am to call Dana"] {
        assert_eq!(read(said, Arc::new(Lists), READING_BUDGET), Verdict::ToMind, "{said}");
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
    made: Option<serde_json::Value>,
}
impl Doer for Log {
    fn step(&self, s: &Step) -> Result<Settled, String> {
        let n = self.seen.borrow().len();
        self.seen.borrow_mut().push(format!("{}.{}", s.app, s.action));
        if self.fail_on == Some(n) {
            return Err("Notes did not answer".into());
        }
        Ok(Settled { shown: String::new(), made: self.made.clone() })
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
    assert_eq!((*done_steps, *of, why.as_str()), (0, 2, "That note did not open."), "said to a person, not as the app answered it");
    let said = line(&out);
    assert_eq!(said, "That note did not open. \u{b7} No AI used");
    assert!(!said.contains("Notes did not answer") && !said.contains("Not done"), "{said}");
    assert!(!said.contains("is open"), "never `done` after a failure: {said}");

    // A step that fails in the middle: the first is done, the line says so, and it is not `done`.
    let doer = Log { seen: RefCell::new(vec![]), fail_on: Some(1), made: None };
    let out = run(&plan, &doer);
    assert_eq!(*doer.seen.borrow(), ["notes.open_note", "shell.open_app"]);
    let said = line(&out);
    assert!(said.contains("1 of 2"), "{said}");
    assert!(said.contains("Notes cannot be opened on this machine.") || said.contains("Notes did not open."), "{said}");
    assert!(!said.contains("Notes did not answer"), "{said}");
    assert!(!matches!(out, Outcome::Done { .. }));
}

#[test]
fn a_stopped_line_has_no_undo_for_what_was_not_done() {
    let plan = two_steps();
    assert_eq!(undo_for(&plan, &Outcome::Done { said: String::new(), made: None }), plan.undo);
    // A stopped plan did part of its work; the crate's undo is for the whole, so none is offered.
    let Verdict::Do(vol) = read("volume 10", Arc::new(Lists), READING_BUDGET) else { panic!() };
    assert!(!vol.undo.is_empty());
    assert_eq!(undo_for(&vol, &Outcome::Stopped { done_steps: 0, of: 1, why: "x".into() }), Vec::<Step>::new());
}

fn made_by_notes() -> serde_json::Value {
    serde_json::json!({ "id": "note-1.md", "key": "ab".repeat(32), "added": "- [ ] milk\n" })
}

/// A line added to a list is taken back as exactly that line, by the key Notes answered the append with.
#[test]
fn the_undo_of_an_added_line_is_for_the_line_notes_answered_with() {
    let Verdict::Do(plan) = read("add milk to my shopping list", Arc::new(Lists), READING_BUDGET) else { panic!() };
    assert_eq!(plan.undo.len(), 1);
    let undo = plan.undo[0].clone();
    assert_eq!((undo.app, undo.action), ("notes", "take_back_line"));
    assert_eq!(route(&undo), Road::TakeBackLine);
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, made: Some(made_by_notes()) };
    let out = run(&plan, &doer);
    let back = undo_for(&plan, &out);
    assert_eq!(back.len(), 1);
    assert_eq!((back[0].app, back[0].action, &back[0].args), ("notes", "take_back_line", &made_by_notes()));
    // Notes gave no take-back: there is nothing exact to take back, so no Undo.
    let doer = Log { seen: RefCell::new(vec![]), fail_on: None, made: None };
    assert_eq!(undo_for(&plan, &run(&plan, &doer)), Vec::<Step>::new());
    // A stopped plan has none either.
    assert!(undo_for(&plan, &Outcome::Stopped { done_steps: 1, of: 2, why: "x".into() }).is_empty());
}

/// What the shell takes from the app's answer to an append, and nothing it was not given.
#[test]
fn only_a_take_back_line_notes_made_for_this_append_is_pressed() {
    let append = Step { app: "notes", action: "append", args: serde_json::json!({ "title": "Shopping list", "text": "- [ ] milk\n" }) };
    let reply = |take_back: serde_json::Value| serde_json::json!({ "filename": "note-1.md", "take_back": take_back });
    let good = serde_json::json!({ "action": "take_back_line", "args": made_by_notes() });
    assert_eq!(made_take_back(&append, &reply(good.clone())), Some(made_by_notes()));
    // As `app.act` answers it: the action's own answer is under `result`.
    let acted = serde_json::json!({ "app": "notes", "action_id": "x#1", "accepted": true, "settled": true, "result": reply(good.clone()) });
    assert_eq!(made_take_back(&append, &acted), Some(made_by_notes()));
    // The text added may start with the break Notes put before it.
    let mut broken = made_by_notes();
    broken["added"] = serde_json::json!("\n- [ ] milk\n");
    assert_eq!(made_take_back(&append, &reply(serde_json::json!({ "action": "take_back_line", "args": broken.clone() }))), Some(broken));
    for (what, bad) in [
        ("another action", serde_json::json!({ "action": "take_back_note", "args": made_by_notes() })),
        ("no key", serde_json::json!({ "action": "take_back_line", "args": { "id": "note-1.md", "added": "- [ ] milk\n" } })),
        ("a key that is not hex", serde_json::json!({ "action": "take_back_line", "args": { "id": "note-1.md", "key": "zz".repeat(32), "added": "- [ ] milk\n" } })),
        ("a short key", serde_json::json!({ "action": "take_back_line", "args": { "id": "note-1.md", "key": "ab", "added": "- [ ] milk\n" } })),
        ("text this step did not add", serde_json::json!({ "action": "take_back_line", "args": { "id": "note-1.md", "key": "ab".repeat(32), "added": "- [ ] eggs\n" } })),
        ("no text", serde_json::json!({ "action": "take_back_line", "args": { "id": "note-1.md", "key": "ab".repeat(32), "added": "" } })),
        ("no id", serde_json::json!({ "action": "take_back_line", "args": { "key": "ab".repeat(32), "added": "- [ ] milk\n" } })),
    ] {
        assert_eq!(made_take_back(&append, &reply(bad)), None, "{what}");
    }
    assert_eq!(made_take_back(&append, &serde_json::json!({ "filename": "note-1.md" })), None, "an answer with no take-back");
    // Only an append has one.
    let open = Step { app: "notes", action: "open_note", args: serde_json::json!({}) };
    assert_eq!(made_take_back(&open, &reply(good)), None);
}

#[test]
fn undo_is_there_only_while_the_line_is_the_last() {
    let undo = vec![Step { app: "shell", action: "set_mute", args: serde_json::json!({ "muted": false }) }];
    let mut last = LastLine::default();
    last.line_added(7, undo.clone());
    assert_eq!(last.undo(7), undo);
    assert!(last.undo(6).is_empty(), "not that line");
    assert!(last.is_last(7, 8), "nothing after it");
    assert!(!last.is_last(7, 9), "something was put in the conversation after it: no button");
    assert!(!last.is_last(6, 8));
    last.line_added(8, vec![]);
    assert!(last.undo(7).is_empty(), "another line came after it");
    assert!(last.undo(8).is_empty());
    last.line_added(9, undo.clone());
    assert_eq!(last.take(9), undo, "pressing it uses it up");
    assert!(last.take(9).is_empty());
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
        "turn on dark mode", "switch to light mode", "add milk to my shopping list",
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
    assert!(roads >= 20, "the sentences were read: {roads}");
}

/// A sentence with a step the shell has no road for is not started at all: nothing is done on the way
/// to finding out. No window, no file and no move of an event has one in this step. (`read` is the spoken lane's:
/// a reminder or an entry is the mind's there; only typed words get a line to confirm, `read_for`, #1971.)
#[test]
fn a_step_with_no_road_sends_the_whole_sentence_to_the_mind() {
    for said in ["close the calendar", "find files about the lighthouse trip", "make a folder called Receipts", "move the dentist to 30 december", "new note about Porto plans", "remind me at 5 pm to call Dana", "add lunch to my calendar tomorrow at 3 pm"] {
        assert_eq!(read(said, Arc::new(Wide), READING_BUDGET), Verdict::ToMind, "{said}");
    }
    let s = |app, action| Step { app, action, args: serde_json::json!({}) };
    for (app, action) in [("shell", "close_window"), ("shell", "focus_window"), ("shell", "files_find"), ("shell", "files_new_folder"), ("calendar", "update_event"), ("calendar", "delete_event"), ("calendar", "delete_own_event"), ("notes", "make_note"), ("shell", "power_off"), ("email", "send"), ("notes", "set_content"), ("notes", "trash")] {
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
    assert_eq!(route(&s("notes", "take_back_line")), Road::TakeBackLine, "the app's own take-back, pressed and never app.act");
    assert_eq!(route(&s("notes", "new_note")), Road::AppAct, "a note made is the ordinary call, graded by the gate");
    assert_eq!(route(&s("notes", "take_back_note")), Road::TakeBackNote, "the app's own take-back of it, pressed and never app.act");
    assert_eq!(route(&s("files", "go")), Road::FilesGo);
}

#[test]
fn most_sentences_are_seen_not_to_be_commands_without_reading_the_machine() {
    for said in ["open notes", "volume 30", "volume up", "mute the sound", "lock my computer", "add milk to my shopping list", "what's on my calendar tomorrow", "turn off dark mode", "remind me at 5 pm to call Dana", "mute", "louder", "what time is it", "12 * 7", "new note called Plans", "What's on my calendar this week?", "open documents"] {
        assert!(could_be(said, Fast.now()), "{said}");
    }
    for said in ["", "hello", "write me a poem about the sea", "how do I turn the volume up?", "summarise my inbox", "what can you do", "explain how the calendar works in detail please", "close the calendar", "new note about Plans"] {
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

/// Round 4: an append is "added" only when Notes answers that the file holds the text.
#[test]
fn an_added_line_is_said_only_when_it_is_saved() {
    let append = Step { app: "notes", action: "append", args: serde_json::json!({ "title": "Shopping", "text": "milk\n" }) };
    assert!(saved(&append, &serde_json::json!({ "accepted": true, "result": { "matches_disk": true } })));
    assert!(saved(&append, &serde_json::json!({ "matches_disk": true })), "an answer with no `result` is read as it is");
    for no in [serde_json::json!({ "accepted": true, "result": { "matches_disk": false } }), serde_json::json!({ "accepted": true, "result": {} }), serde_json::json!({ "accepted": true })] {
        assert!(!saved(&append, &no), "{no}");
    }
    // Any other step is not asked.
    let open = Step { app: "notes", action: "open_note", args: serde_json::json!({}) };
    assert!(saved(&open, &serde_json::json!({ "accepted": true })));
}

/// Round 4: the rule looks back past the desktop's own lines and the person's own rows to the mind's last message.
#[test]
fn the_question_rule_looks_past_the_desktops_lines_to_the_minds_last_message() {
    let row = |role: &'static str, content: &'static str| Row { role, content, streaming: false };
    let asked = [row("assistant", "Which one do you want?"), row("user", "volume 30"), row("desktop", "Volume 30. \u{b7} No AI used")];
    assert!(mind_is_asking_in(&asked, false, "volume 40"), "the desktop's line after the question does not answer it");
    let queued = [row("assistant", "Which day?"), row("user", "tomorrow"), row("user", "volume 30")];
    assert!(mind_is_asking_in(&queued, false, "volume 40"));
    let answered = [row("assistant", "Which one?"), row("user", "the second"), row("assistant", "Done. The note is saved."), row("desktop", "Volume 30.")];
    assert!(!mind_is_asking_in(&answered, false, "volume 40"), "the mind spoke last, and asked nothing");
    assert!(!mind_is_asking_in(&[row("desktop", "Locked."), row("user", "hi")], false, "volume 40"), "no mind has spoken");
    assert!(!mind_is_asking_in(&[], false, "volume 40"));
    assert!(mind_is_asking_in(&[], true, "volume 40"), "a question card is open");
    let writing = |content: &'static str| [Row { role: "assistant", content, streaming: true }];
    assert!(!mind_is_asking_in(&writing(""), false, "volume 40"), "it works and has said nothing");
    assert!(!mind_is_asking_in(&writing("Let me look at the folder first."), false, "volume 40"));
    assert!(mind_is_asking_in(&writing("Which level do you want? I can also"), false, "volume 40"), "seen already");
}

// ── Spoken, with the push-to-talk key held (#1945) ──────────────────

fn sure() -> crate::heard::Sure {
    let bar = crate::heard::Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 };
    crate::heard::judge(Some(bar), Some(crate::heard::Confidence { avg_logprob: -0.1, no_speech_prob: 0.01, min_token_logprob: -0.3 }), &crate::heard::Listened::of_a_clean_hold(), "Lock my computer.").unwrap()
}

#[test]
fn speech_is_asked_only_when_it_came_from_the_held_key_and_is_sure() {
    let pressed = Source { origin: Origin::Pressed(sure()), ..typed() };
    assert!(may_ask(&pressed, "volume thirty"));
    // Every other kind of speech, however well heard, is the mind's as it is today.
    assert!(!may_ask(&Source { origin: Origin::Spoken, ..typed() }, "volume thirty"));
    // The rest of the rules hold for it as for typing.
    assert!(!may_ask(&Source { switch_on: false, ..pressed }, "volume thirty"));
    assert!(!may_ask(&Source { attachments: true, ..pressed }, "volume thirty"));
    assert!(!may_ask(&Source { picked_window: true, ..pressed }, "volume thirty"));
    assert!(!may_ask(&Source { mind_asked: true, ..pressed }, "volume thirty"), "it may be the answer to a mind");
    assert!(!may_ask(&pressed, "volume thirty\nlock my computer"));
}

#[test]
fn what_the_lane_reads_is_the_typed_words_or_the_cleaned_transcript_and_nothing_else() {
    assert_eq!(reads(Origin::Typed, "volume 30").as_deref(), Some("volume 30"));
    assert_eq!(reads(Origin::Pressed(sure()), "Volume thirty five.").as_deref(), Some("Volume thirty-five."));
    assert_eq!(reads(Origin::Pressed(sure()), "One. Two."), None);
    for origin in [Origin::Spoken, Origin::Tapped, Origin::Program, Origin::Queued] {
        assert_eq!(reads(origin, "volume 30"), None, "{origin:?}");
    }
}

#[test]
fn a_spoken_add_says_what_was_heard_and_keeps_its_undo() {
    let undo = vec![Step { app: "notes", action: "take_back_line", args: serde_json::json!({ "from": crate::MADE }) }];
    let plan = Plan {
        steps: vec![Step { app: "notes", action: "append", args: serde_json::json!({ "text": "oat milk\n", "title": "Party list" }) }],
        done: "Added “oat milk” to “Party list”.".into(),
        undo: undo.clone(),
    };
    let said = spoken_plan(plan.clone(), "Add oat milk, to my party list.");
    assert_eq!(said.done, "I heard “Add oat milk, to my party list”. Added “oat milk” to “Party list”.");
    assert_eq!(said.steps, plan.steps);
    assert_eq!(said.undo, undo);
    // A level or a lock has one fixed meaning: its line is as typed.
    let level = Plan { steps: vec![Step { app: "shell", action: "set_volume", args: serde_json::json!({ "level": 30 }) }], done: "Volume 30.".into(), undo: vec![] };
    assert_eq!(spoken_plan(level.clone(), "Volume thirty."), level);
}

// ── A reminder or an entry in one line, shown first and written on Add (#1971) ──

fn same_desk() -> Arc<dyn World + Send + Sync> {
    Arc::new(Fast)
}

#[test]
fn a_line_to_confirm_is_for_typed_words_only_and_the_mind_has_every_other_way_of_saying_it() {
    let said = "remind me tomorrow at 9 to send the invoice";
    // Typed: shown first. Nothing is done by reading.
    match read_for(Origin::Typed, said, same_desk(), Duration::from_secs(2)) {
        Verdict::Confirm(offer) => {
            assert_eq!(offer.shown, "Send the invoice \u{b7} Tomorrow, Fri 25 December, 09:00 \u{b7} Reminder");
            assert_eq!(offer.plan.steps.len(), 1);
            assert_eq!((offer.plan.steps[0].app, offer.plan.steps[0].action), ("calendar", "add_event"));
            assert_eq!(offer.plan.undo.len(), 1);
        }
        other => panic!("{other:?}"),
    }
    // Spoken, however sure, and every other origin: the mind's, as it is today.
    for origin in [Origin::Spoken, Origin::Pressed(sure()), Origin::Tapped, Origin::Program, Origin::Queued] {
        assert_eq!(read_for(origin, said, same_desk(), Duration::from_secs(2)), Verdict::ToMind, "{origin:?}");
    }
    // `read`, which the spoken lane uses, never makes one.
    assert_eq!(read(said, same_desk(), Duration::from_secs(2)), Verdict::ToMind);
    assert_eq!(read_for(Origin::Typed, "add dentist to my calendar", same_desk(), Duration::from_secs(2)), Verdict::ToMind);
}

#[test]
fn the_shell_reads_the_shapes_of_a_reminder_and_an_entry_for_the_lane() {
    let now = Fast.now();
    for yes in ["remind me to call mum at 5", "add dentist to my calendar tomorrow", "put dentist in my calendar on friday"] {
        assert!(could_be(yes, now), "{yes}");
    }
    for no in ["what is the weather", "remind", "tell me a story", "calendar"] {
        assert!(!could_be(no, now), "{no}");
    }
}

#[test]
fn adding_to_the_calendar_and_taking_it_back_have_a_road_and_nothing_else_of_the_calendar_does() {
    let step = |action: &'static str| Step { app: "calendar", action, args: serde_json::json!({}) };
    assert_eq!(route(&step("add_event")), Road::AppAct);
    assert_eq!(route(&step("delete_made_event")), Road::DeleteMadeEvent);
    for other in ["update_event", "update_own_event", "delete_event", "delete_own_event", "list_events"] {
        assert_eq!(route(&step(other)), Road::None, "{other}");
    }
}

#[test]
fn the_event_that_was_made_is_what_undo_deletes() {
    let step = Step { app: "calendar", action: "add_event", args: serde_json::json!({ "title": "Dentist" }) };
    let made = crate::confirm::made_event(&step, &serde_json::json!({ "result": { "added": "Dentist", "id": "ev-9" } })).unwrap();
    let stored = serde_json::json!({ "id": "ev-9", "title": "Dentist", "start": "2026-12-25T15:00:00", "end": "2026-12-25T16:00:00" });
    let made = crate::confirm::read_back(&made, &stored).unwrap();
    let plan = Plan { steps: vec![step], done: "Added.".into(), undo: vec![Step { app: "calendar", action: "delete_made_event", args: serde_json::json!({ "from": crate::MADE }) }] };
    let outcome = Outcome::Done { said: "Added.".into(), made: Some(made.clone()) };
    assert_eq!(undo_for(&plan, &outcome)[0].args, made);
    // Whatever the calendar did not answer an id for has no undo: nothing is deleted by guess.
    assert!(undo_for(&plan, &Outcome::Done { said: "Added.".into(), made: None }).is_empty());
}

#[test]
fn a_calendar_step_that_failed_says_so_in_the_lanes_own_words() {
    let add = Step { app: "calendar", action: "add_event", args: serde_json::json!({}) };
    assert_eq!(crate::failure::plain(&add, "boom: the store is locked"), "It could not be added to your calendar.");
    let del = Step { app: "calendar", action: "delete_made_event", args: serde_json::json!({}) };
    assert_eq!(crate::failure::plain(&del, crate::confirm::CHANGED_SINCE), crate::confirm::CHANGED_SINCE);
    assert_eq!(crate::failure::plain(&del, "no such file"), "That event could not be taken back.");
    assert_eq!(crate::failure::plain(&del, "No event here with id ev-1"), "It was already gone.");
    assert_eq!(crate::failure::plain(&del, crate::confirm::ALREADY_GONE), "It was already gone.");
}

/// "what's on my calendar tuesday" is read as every other day question is: an empty day of a calendar that is not whole
/// (an entry unread, an event that repeats) is not "nothing", and an event of several days is on each of them.
#[test]
fn the_older_day_question_reads_the_same_way() {
    struct Holiday { whole: bool }
    impl World for Holiday {
        fn now(&self) -> NaiveDateTime { Fast.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
        fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> {
            let day = |n| NaiveDate::from_ymd_opt(2026, 12, n).unwrap();
            Some(vec![Event::new("h", "Holiday", day(23), None).lasting(day(27), None)])
        }
        fn calendar_whole(&self) -> bool { self.whole }
        fn volume(&self) -> Option<i64> { None }
    }
    let said = |w: bool, s: &str| read(s, Arc::new(Holiday { whole: w }), READING_BUDGET);
    assert!(matches!(said(true, "what's on my calendar sunday"), Verdict::Say(t) if t == "Sunday 27 December:\nAll day: Holiday"));
    assert!(matches!(said(true, "what's on my calendar today"), Verdict::Say(t) if t == "Today:\nAll day: Holiday, until Sun 27 December"));
    assert_eq!(said(true, "what's on my calendar monday"), Verdict::Say("Monday 28 December: nothing in your calendar.".into()));
    assert_eq!(said(false, "what's on my calendar monday"), Verdict::ToMind);
    assert!(matches!(said(false, "what's on my calendar sunday"), Verdict::Say(_)));
}

/// "turn it up" is the volume only straight after a volume line of this conversation (#1987, round 3): "volume 30", New chat,
/// "hi" and an answer leave a row at the same number, and it is not the line.
#[test]
fn the_kept_volume_line_is_the_last_row_of_this_conversation_and_no_other() {
    let row = |role: &'static str, content: &'static str| Row { role, content, streaming: false };
    let kept = KeptLine { row: 1, text: "Volume is 30. \u{b7} Done on this computer".into() };
    let line = || row("desktop", "Volume is 30. \u{b7} Done on this computer");
    // Straight after it.
    assert!(volume_line_is_last(Some(&kept), &[row("user", "volume 30"), line()]));
    // Something after it, by anyone.
    assert!(!volume_line_is_last(Some(&kept), &[row("user", "volume 30"), line(), row("user", "hi")]));
    // New chat, "hi", an answer: the same row number, another conversation.
    assert!(!volume_line_is_last(Some(&kept), &[row("user", "hi"), row("assistant", "Hello.")]));
    // New chat, "hi", and a line of the desktop's of another kind at that row.
    assert!(!volume_line_is_last(Some(&kept), &[row("user", "mute"), row("desktop", "Muted.")]));
    // A person's own words that happen to be the line's words are not a line of the desktop's.
    assert!(!volume_line_is_last(Some(&kept), &[row("user", "volume 30"), row("user", "Volume is 30. \u{b7} Done on this computer")]));
    // The conversation emptied, or shorter than the line was.
    assert!(!volume_line_is_last(Some(&kept), &[]));
    assert!(!volume_line_is_last(Some(&kept), &[line()]));
    // Nothing kept.
    assert!(!volume_line_is_last(None, &[row("user", "volume 30"), line()]));
    // A row of the desktop's still being written is not the kept one.
    assert!(!volume_line_is_last(Some(&kept), &[row("user", "x"), Row { streaming: true, ..line() }]));
}

/// #1989, round 2: a note that Notes could not save is not "Made". A new note is said only when Notes answers that the file holds it.
#[test]
fn a_made_note_is_said_only_when_it_is_saved() {
    let new = Step { app: "notes", action: "new_note", args: serde_json::json!({ "title": "Groceries", "text": "- milk\n" }) };
    assert!(saved(&new, &serde_json::json!({ "accepted": true, "result": { "matches_disk": true } })));
    assert!(saved(&new, &serde_json::json!({ "matches_disk": true })));
    for no in [serde_json::json!({ "accepted": true, "result": { "matches_disk": false } }), serde_json::json!({ "accepted": true, "result": {} }), serde_json::json!({ "accepted": true })] {
        assert!(!saved(&new, &no), "{no}");
    }
    assert_eq!(
        crate::failure::plain(&new, crate::failure::NOT_SAVED),
        "I could not save Groceries. It is open in Notes, not yet on the disk."
    );
    // The older sentence for an add stays as it was.
    let add = Step { app: "notes", action: "append", args: serde_json::json!({ "title": "Shopping", "text": "milk\n" }) };
    assert_eq!(crate::failure::plain(&add, crate::failure::NOT_SAVED), "It is in the note, but could not be saved.");
}

// ── #1985: the sentence works wherever the person is ──

/// A world with Resident switched on (or not) and a calendar that names a Bangalore trip (or not). It counts how often the
/// calendar is read: nothing is read for a sentence that is not about a trip.
struct Trips {
    on: bool,
    named: bool,
    read: AtomicU32,
}

impl Trips {
    fn with(on: bool, named: bool) -> Arc<Trips> {
        Arc::new(Trips { on, named, read: AtomicU32::new(0) })
    }
}

impl World for Trips {
    fn now(&self) -> NaiveDateTime { Fast.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Fast.apps() }
    fn notes(&self) -> Option<Vec<String>> { Fast.notes() }
    fn note_text(&self, t: &str) -> Option<String> { Fast.note_text(t) }
    fn events(&self) -> Option<Vec<Event>> { Fast.events() }
    fn volume(&self) -> Option<i64> { Fast.volume() }
    fn resident_on(&self) -> bool { self.on }
    fn trip_events(&self) -> Option<Vec<yantrik_trip::Event>> {
        self.read.fetch_add(1, Ordering::SeqCst);
        let day = |m, d| yantrik_trip::date(2027, m, d);
        Some(if self.named {
            vec![
                yantrik_trip::Event { title: "Bangalore trip".into(), location: String::new(), start: Some(day(1, 9)), end: Some(day(1, 12)), all_day: true, long: true },
                yantrik_trip::Event { title: "Goa holiday".into(), location: String::new(), start: Some(day(3, 9)), end: Some(day(3, 12)), all_day: true, long: true },
                yantrik_trip::Event { title: "Christmas holiday".into(), location: String::new(), start: Some(day(12, 24)), end: Some(day(12, 27)), all_day: true, long: true },
            ]
        } else {
            vec![yantrik_trip::Event { title: "Dentist".into(), location: String::new(), start: Some(day(1, 9)), end: Some(day(1, 9)), all_day: false, long: false }]
        })
    }
}

fn trip_said(origin: Origin, said: &str, w: Arc<Trips>) -> Verdict {
    read_for(origin, said, w, READING_BUDGET)
}

#[test]
fn a_trip_said_with_resident_on_and_a_calendar_that_names_it_is_the_instant_lane() {
    let v = trip_said(Origin::Typed, "I'm planning the Bangalore trip", Trips::with(true, true));
    assert_eq!(v, Verdict::Trip { said: "I'm planning the Bangalore trip".into(), line: "Here is Bangalore.".into() });
    // Held key: the same.
    let Verdict::Trip { line, .. } = trip_said(Origin::Pressed(sure()), "The Bangalore trip", Trips::with(true, true)) else { panic!("a held key says it too") };
    assert_eq!(line, "Here is Bangalore.");
}

#[test]
fn without_resident_or_without_an_event_that_names_it_the_mind_has_it_as_before() {
    assert_eq!(trip_said(Origin::Typed, "the Bangalore trip", Trips::with(false, true)), Verdict::ToMind, "Resident is off");
    assert_eq!(trip_said(Origin::Typed, "the Bangalore trip", Trips::with(true, false)), Verdict::ToMind, "no event names it");
}

/// Who may ask is not loosened: only the person's own typed or held-key words open a trip.
#[test]
fn a_mind_a_program_a_card_or_the_queue_cannot_open_a_trip() {
    for origin in [Origin::Spoken, Origin::Tapped, Origin::Program, Origin::Queued] {
        let w = Trips::with(true, true);
        assert_eq!(trip_said(origin, "the Bangalore trip", w.clone()), Verdict::ToMind, "{origin:?}");
        assert_eq!(w.read.load(Ordering::SeqCst), 0, "{origin:?}: nothing is read for it");
    }
    assert!(!may_ask(&Source { origin: Origin::Program, ..typed() }, "the Bangalore trip"));
    assert!(!may_ask(&Source { switch_on: false, ..typed() }, "the Bangalore trip"), "Settings: plain commands off");
}

#[test]
fn a_message_that_has_a_trip_in_it_is_the_minds_and_the_calendar_is_not_read_for_it() {
    for said in ["send the Bangalore trip to Ravi", "remind me about the Bangalore trip tomorrow", "mute the sound", "open notes", "I am not going on the Bangalore trip", "the \"Bangalore trip\""] {
        let w = Trips::with(true, true);
        assert!(!matches!(trip_said(Origin::Typed, said, w.clone()), Verdict::Trip { .. }), "{said}");
        assert_eq!(w.read.load(Ordering::SeqCst), 0, "{said}: the calendar is not read");
    }
}

#[test]
fn the_other_instant_phrases_keep_their_place() {
    let w = Trips::with(true, true);
    assert!(matches!(trip_said(Origin::Typed, "open notes", w), Verdict::Do(_)));
}

#[test]
fn a_trip_said_is_worth_reading_the_calendar_for_and_other_words_are_not() {
    let now = Fast.now();
    assert!(could_be("I'm planning the Bangalore trip", now));
    assert!(could_be("trip to the Maldives", now));
    assert!(!could_be("send the Bangalore trip to Ravi", now));
    assert!(!could_be("how was your weekend", now));
}

/// Whatever asks, asks for work or says something about a trip goes to the mind, whole, with a calendar that names both trips.
#[test]
fn a_sentence_that_asks_works_or_says_something_about_a_trip_is_the_minds_even_when_the_calendar_names_it() {
    for said in [
        "plan the Bangalore trip",
        "plan a family trip to Goa for next summer",
        "find me a Goa holiday",
        "what's the plan for my Goa trip?",
        "is the Bangalore trip next weekend?",
        "the Bangalore trip is great",
        "the Christmas holiday",
    ] {
        for origin in [Origin::Typed, Origin::Pressed(sure())] {
            assert_eq!(trip_said(origin, said, Trips::with(true, true)), Verdict::ToMind, "{said}");
        }
    }
    // The safe forms are still the trip's.
    for said in ["the Bangalore trip", "Bangalore trip", "my trip to Goa", "please open the Goa trip", "go to the Bangalore trip please"] {
        assert!(matches!(trip_said(Origin::Typed, said, Trips::with(true, true)), Verdict::Trip { .. }), "{said}");
    }
}

#[test]
fn what_a_trip_verdict_prints_is_no_word_of_the_person() {
    let v = Verdict::Trip { said: "my secret Bangalore trip".into(), line: "Here is Bangalore.".into() };
    let shown = format!("{v:?} {:#?}", v);
    assert!(!shown.contains("secret") && !shown.contains("Bangalore"), "{shown}");
    assert!(shown.contains("Trip"));
}

/// A mind writes into the note that is open. No command of the person's may open another one under it.
#[test]
fn a_note_is_not_opened_under_a_mind_that_works() {
    let plan = |steps: &[(&'static str, &'static str)]| Plan {
        steps: steps.iter().map(|(app, action)| Step { app, action, args: serde_json::json!({}) }).collect(),
        done: String::new(),
        undo: Vec::new(),
    };
    for steps in [&[("notes", "open_note"), ("notes", "append")][..], &[("shell", "open_app"), ("notes", "open_note")], &[("notes", "new_note")]] {
        assert!(!plan(steps).may_run_beside_a_mind(), "{steps:?}");
    }
    for steps in [&[("shell", "set_volume")][..], &[("shell", "open_app")], &[("shell", "lock")], &[("shell", "set_dark_style")]] {
        assert!(plan(steps).may_run_beside_a_mind(), "{steps:?}");
    }
}

/// Which words go on as a command after a mind's question, and which may be its answer.
#[test]
fn an_offer_at_the_end_does_not_hold_the_next_command() {
    let command = |minds: &str, said: &str| !mind_is_asking(true, minds, false, said);
    // The ends of answers on the test desktop, 27 December, and the other common ones.
    for minds in [
        "You have the Party list and Shopping list in there \u{2014} want me to show you either?",
        "Volume is still at 25%, unchanged. Anything else?",
        "The Downloads folder has five files. Want me to open any of them?",
        "It has been there since your last request. Want me to change it to something else?",
        "Done. Would you like a shorter version too?\n",
        "Fertig. Anything else\u{ff1f}",
        "Is it done? Yes.\nThe note is saved.",
        "Here is the plan for the garden.\nShall I go ahead?",
        "Hello! How can I help?",
        "Good morning! How may I help you today?",
        "Hi, I am here. What can I help you with?",
        "All done. Do you need anything else?",
        "Is there anything else you'd like?",
        "Done. Anything else you'd like me to do?",
        "Done. What else can I do for you?",
        "The note is saved, want me to open it?",
        "Saved it (want me to open it?)",
        "It is there now. And do you want a copy as a file?",
        "**Done.** Want me to open it?**",
    ] {
        assert!(command(minds, "volume 40"), "{minds}");
        assert!(command(minds, "do not disturb on"), "{minds}");
    }
    assert!(command("The Downloads folder has five files. Want me to open any of them?", "open notes"));
    // It may be meant: the same thing is named, a choice is offered, words are asked for, or it is one word.
    for (minds, said) in [
        ("Want me to open Notes?", "open notes"),
        ("Shall I set the volume to 40?", "volume 40"),
        ("Should it be 40 or 60?", "volume 40"),
        ("Do you want Notes or Files?", "show the desktop"),
        ("What should the note say?", "do not disturb"),
        ("Which level do you want?", "volume 40"),
        ("I can add it. When?", "volume 40"),
        ("How loud?", "volume 40"),
        ("Want me to go ahead?", "dark"),
        ("The plan: volume to 30, then the film. Shall I go ahead?", "volume 40"),
        ("Anything else? And what shall I call the folder?", "open notes"),
        ("Do you know which one?", "open notes"),
        ("The name?", "open notes"),
        // Found by the reviewer: the lane had acted on what was an answer.
        ("The recipe Evening sets the volume to 30 and dims the light. Does that look right?", "volume 40"),
        ("I made the recipe: volume 30, then the film. Want me to save it?", "volume 40"),
        ("Every morning at 8: brightness 80 and the news. Is that OK?", "brightness 60"),
        ("Do you have a title in mind for the note?", "do not disturb"),
        ("Can you tell me how the note should be called?", "do not disturb"),
        ("Okay, how loud should the alarm be?", "volume 40"),
        ("Do you want one of these as the heading?\n\n- Dark mode\n- Night", "dark mode"),
        ("Do you want one of these?\n1. Dark mode\n2. Night", "light mode"),
        ("Was soll ich schreiben?", "volume 40"),
        ("The recipe Evening opens Notes at 20:00. Anything else you want in it?", "volume 40"),
        ("The recipe is saved so far. Anything else to add to it?", "do not disturb on"),
        ("The scene has the lamp and the film. What else can I add?", "volume 40"),
        ("I have three lines for the sign. What else can I write on it?", "do not disturb"),
        ("How loud, would you say?", "volume 40"),
        ("What should the note be called, do you think?", "do not disturb"),
        ("Which one, do you think?", "open notes"),
        ("The recipe dims the screen to 60 at night. Is that OK?", "brightness 40"),
        ("The recipe turns the sound down to 30 at ten. Does that look right?", "volume 40"),
        ("At night it goes quiet: no notifications after ten. Want me to save that?", "do not disturb on"),
        ("It switches to the dark theme at 20:00. Is that right?", "light mode"),
        // Another device's sound.
        ("Want me to turn the TV down?", "turn the sound down to 25"),
        ("The kitchen speaker is at 60. Should I lower it?", "turn the sound down to 25"),
    ] {
        assert!(!command(minds, said), "{minds} / {said}");
    }
}
