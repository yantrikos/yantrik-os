use super::*;

/// Thursday 24 December 2026, 10:00.
struct Desk;
impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some([("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files"), ("terminal", "Terminal"), ("editor", "Editor"), ("weather", "Weather"), ("music", "Music Player")]
            .map(|(a, b)| (a.to_string(), b.to_string())).into())
    }
    fn windows(&self) -> Option<Vec<String>> {
        Some(["Notes: Trip", "Calendar", "Terminal 1", "Terminal 2"].map(String::from).into())
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(["Shopping list", "Trip", "Ideas for the garden", "Ideas for work", "Books to read"].map(String::from).into())
    }
    fn note_text(&self, title: &str) -> Option<String> {
        Some(match title {
            "Shopping list" => "# Shopping list\n\n- [ ] bread\n- [x] eggs\n".into(),
            "Trip" => "Trip\nferry at nine".into(),
            _ => String::new(),
        })
    }
    fn events(&self) -> Option<Vec<Event>> {
        let e = |id: &str, title: &str, day, time: Option<(u32, u32)>| Event { id: id.into(), title: title.into(), date: d(day), time: time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).unwrap()), shared_or_repeats: id == "r" };
        Some(vec![e("a", "Dentist", 29, Some((9, 0))), e("b", "Team sync", 28, Some((10, 0))), e("c", "Team sync", 28, Some((14, 0))), e("d", "Market day", 30, None), e("r", "Choir", 29, Some((19, 0)))])
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
    fn may_move_events(&self) -> bool {
        true
    }
}

/// The desk as the shell has it in this step: the switch for moving an event is left at its default.
struct Shut;
impl World for Shut {
    fn now(&self) -> NaiveDateTime { Desk.now() }
    fn apps(&self) -> Option<Vec<(String, String)>> { Desk.apps() }
    fn windows(&self) -> Option<Vec<String>> { Desk.windows() }
    fn notes(&self) -> Option<Vec<String>> { Desk.notes() }
    fn note_text(&self, t: &str) -> Option<String> { Desk.note_text(t) }
    fn events(&self) -> Option<Vec<Event>> { Desk.events() }
    fn volume(&self) -> Option<i64> { Desk.volume() }
}

/// #1931, step two: moving an event is the next step's. With the switch at its default the sentence
/// is not this crate's, however plainly it is put, and the rest is untouched.
#[test]
fn moving_an_event_is_the_minds_until_the_switch_is_turned_on() {
    assert!(!Shut.may_move_events(), "the default is off");
    for said in ["move the dentist to Friday at three", "reschedule the dentist to 30 december", "move market day to 31 december", "move the team sync to Friday at three", "move choir to 30 december", "move the dentist to Tuesday at 9"] {
        assert_eq!(answer(said, &Shut), Answer::NotMine, "{said}");
    }
    assert!(matches!(answer("move the dentist to Friday at three", &Desk), Answer::Do { .. }), "on, it is the same move");
    for said in ["open notes", "volume 30", "add lunch with Ravi on Saturday at 1", "remind me to call Dana at 5", "what's on tomorrow", "switch to dark mode", "lock my computer"] {
        assert_eq!(answer(said, &Shut), answer(said, &Desk), "{said}");
    }
}

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

/// `app.action args; ...` of what would be done.
fn acts(said: &str) -> String {
    match answer(said, &Desk) {
        Answer::Do { steps, .. } => steps.iter().map(|s| format!("{}.{} {}", s.app, s.action, s.args)).collect::<Vec<_>>().join("; "),
        other => format!("{other:?}"),
    }
}

#[test]
fn the_twenty() {
    for (said, want) in [
        ("open notes", r#"shell.open_app {"name":"notes"}"#),
        ("launch the music player", r#"shell.open_app {"name":"music"}"#),
        ("open my shopping list", r#"notes.open_note {"title":"Shopping list"}; shell.open_app {"name":"notes"}"#),
        ("close the calendar", r#"shell.close_window {"title":"Calendar"}"#),
        ("switch to the trip window", r#"shell.focus_window {"title":"Notes: Trip"}"#),
        ("minimise the calendar", r#"shell.minimise_window {"title":"Calendar"}"#),
        ("volume 30", r#"shell.set_volume {"level":30}"#),
        ("Turn the volume down to twenty five percent", r#"shell.set_volume {"level":25}"#),
        ("louder", r#"shell.set_volume {"step":10}"#),
        ("mute", r#"shell.set_mute {"muted":true}"#),
        ("brightness 70", r#"shell.set_brightness {"level":70}"#),
        ("lock my computer", "shell.lock {}"),
        ("turn on do not disturb", r#"shell.set_do_not_disturb {"on":true}"#),
        ("switch to dark mode", r#"shell.set_dark_style {"dark":true}"#),
        ("Add oat milk to my shopping list", r#"notes.open_note {"title":"Shopping list"}; notes.append {"text":"- [ ] oat milk\n"}"#),
        ("new note called Porto plans", r#"notes.new_note {"title":"Porto plans"}; shell.open_app {"name":"notes"}"#),
        ("what's on tomorrow", "Day(2026-12-25)"),
        ("add lunch with Ravi on Saturday at 1", r#"calendar.add_event {"date":"2026-12-26","time":"13:00","title":"lunch with Ravi"}"#),
        ("move the dentist to Friday at three", r#"calendar.update_event {"date":"2026-12-25","id":"a","time":"15:00"}"#),
        ("remind me to call Dana at 5", r#"calendar.add_event {"date":"2026-12-24","reminder_minutes":0,"time":"17:00","title":"call Dana"}"#),
        ("remind me to water the plants tomorrow at 11", r#"calendar.add_event {"date":"2026-12-25","reminder_minutes":0,"time":"11:00","title":"water the plants"}"#),
        ("remind me on Saturday at 9 to call Dana", r#"calendar.add_event {"date":"2026-12-26","reminder_minutes":0,"time":"09:00","title":"call Dana"}"#),
        ("find files about the lighthouse trip", r#"shell.files_find {"words":"the lighthouse trip"}"#),
        ("make a folder called Receipts", r#"shell.files_new_folder {"name":"~/Receipts"}"#),
    ] {
        assert_eq!(acts(said), want, "{said}");
    }
}

/// None of these is this crate's. Doing any part of one would be a wrong act.
#[test]
fn what_is_not_a_plain_command_goes_to_the_mind_whole() {
    for said in [
        // More than was understood.
        "open notes and write a poem", "add milk to my shopping list and email it to Ravi", "volume 30 and then lock",
        "close the calendar, then open notes", "move the dentist to Friday at three and tell Dana", "new note Plans and share it",
        "add milk to my shopping list unless it is there", "open notes tomorrow", "mute in ten minutes", "lock the front door",
        // Not an order, or the opposite of one.
        "don't open notes", "do not mute", "never lock my computer", "why did you open notes", "how do I turn the volume up?",
        "is the volume 30", "volume 30?", "should I move the dentist to Friday at three", "I moved the dentist to Friday at three",
        "you could open notes", "what if I mute", "stop reminding me to call Dana at 5",
        // Things that are not there: never the nearest.
        "open notse", "open photoshop", "close the browser", "add milk to my shoping list", "move the doctor to Friday at three",
        // It repeats, or others are in it: more than a move.
        "move choir to 30 december",
        // Two readings, or a moment that has two.
        "remind me to call Dana at 7", "move the dentist to next friday", "move the dentist to thursday at three",
        "add milk to friday at 3", "remind me to call Dana", "remind me tomorrow to call Dana at 5", "add lunch on Saturday", "add lunch at 1",
        // What this never does.
        "delete the trip note", "send the trip note to Dana", "pay the plumber", "shut down", "turn off wifi", "empty the trash",
        "delete all my notes", "reply yes to Dana", "log out", "sign out of my mail",
        // Pointing back at something said before.
        "open it", "close that", "add it to my shopping list", "move it to friday at 3", "add this to my trip note", "close everything", "close all",
        // Out of range, odd or empty.
        "volume 130", "volume -5", "volume", "brightness lots", "open", "add to my shopping list", "", "   ", "?", "find files",
        "make a folder called ../../etc", "make a folder called .ssh", "new folder ~/x", "open notes\nand lock",
        // Conversation.
        "hello", "thanks", "good night", "what can you do", "tell me about the calendar", "music", "notes",
        "show me how to add milk to a list", "the volume is 30 in the other room", "write a note about the trip",
    ] {
        assert_eq!(answer(said, &Desk), Answer::NotMine, "{said:?}");
    }
}

#[test]
fn two_of_one_name_are_asked_about_and_nothing_is_done() {
    for (said, holds) in [
        ("move the team sync to Friday at three", "Monday 28 December at 10:00"),
        ("open my ideas note", "Ideas for work"),
        ("close the terminal", "Terminal 2"),
        ("new note called trip", "already a note"),
        ("remind me to call Dana today at 9", "already past"),
        ("add lunch today at 8 am", "already past"),
        ("move the dentist to Tuesday at 9", "already on Tuesday 29 December at 09:00"),
    ] {
        match answer(said, &Desk) {
            Answer::Ask(q) => assert!(q.contains(holds), "{said}: {q}"),
            other => panic!("{said}: {other:?}"),
        }
    }
}

#[test]
fn a_move_keeps_what_was_not_said_and_can_be_put_back() {
    let Answer::Do { steps, done, undo } = answer("move the dentist to 30 december", &Desk) else { panic!() };
    assert_eq!(steps[0].args, json!({ "id": "a", "date": "2026-12-30", "time": "09:00" }));
    assert_eq!(done, "\u{201c}Dentist\u{201d} is on Wednesday 30 December at 09:00.");
    assert_eq!(undo.unwrap().args, json!({ "id": "a", "date": "2026-12-29", "time": "09:00" }));
    // An all-day event moves by day, and is not given an hour.
    let Answer::Do { steps, .. } = answer("move market day to 31 december", &Desk) else { panic!() };
    assert_eq!(steps[0].args, json!({ "id": "d", "date": "2026-12-31" }));
    assert_eq!(answer("move market day to 31 december at 3", &Desk), Answer::NotMine);
    let Answer::Do { undo, .. } = answer("volume 10", &Desk) else { panic!() };
    assert_eq!(undo.unwrap().args, json!({ "level": 55 }));
}

#[test]
fn a_line_joins_a_note_the_way_the_note_is_written() {
    for (note, want) in [
        ("", "milk\n"),
        ("- bread\n", "- milk\n"),
        ("- bread", "\n- milk\n"),
        ("* [x] bread\n\n", "* [ ] milk\n"),
        ("1. bread\n2. eggs\n", "3. milk\n"),
        ("  - bread\n", "  - milk\n"),
        ("Dear Dana,\n", "milk\n"),
        ("Version 2. More", "\nmilk\n"),
    ] {
        assert_eq!(as_next_line(note, "milk"), want, "{note:?}");
    }
}

#[test]
fn a_day_is_told_in_order() {
    let now = Desk.now();
    let e = Desk.events().unwrap();
    assert_eq!(day_words(d(28), now, &e), "Monday 28 December:\n10:00 Team sync\n14:00 Team sync");
    assert_eq!(day_words(d(30), now, &e), "Wednesday 30 December:\nAll day: Market day");
    assert_eq!(day_words(d(25), now, &e), "Tomorrow: nothing in your calendar.");
}

/// A machine that cannot be read: nothing is done on a guess.
#[test]
fn what_cannot_be_read_is_not_acted_on() {
    struct Dark;
    impl World for Dark {
        fn now(&self) -> NaiveDateTime { Desk.now() }
        fn apps(&self) -> Option<Vec<(String, String)>> { None }
        fn windows(&self) -> Option<Vec<String>> { None }
        fn notes(&self) -> Option<Vec<String>> { None }
        fn note_text(&self, _: &str) -> Option<String> { None }
        fn events(&self) -> Option<Vec<Event>> { None }
        fn volume(&self) -> Option<i64> { None }
    }
    for said in ["open notes", "close the calendar", "add milk to my shopping list", "new note X", "move the dentist to Friday at three"] {
        assert_eq!(answer(said, &Dark), Answer::NotMine, "{said}");
    }
    assert!(matches!(answer("volume 30", &Dark), Answer::Do { undo: None, .. }));
}

/// The direct lane is for a machine with nothing to spare: a sentence costs well under a millisecond's
/// worth of work even at its longest.
#[test]
fn the_longest_sentence_is_read_quickly() {
    let long = format!("add {} to my shopping list", "a ".repeat(85).trim());
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let _ = answer(&long, &Desk);
    }
    assert!(t.elapsed().as_millis() < 2000, "{:?} for 20", t.elapsed());
}
