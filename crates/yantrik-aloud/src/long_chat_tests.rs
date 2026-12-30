//! The voice in a long chat (#2179): what a turn reads keeps its own answer on the screen, and only mail, passwords and what nobody
//! has named keep the whole chat there.
use std::time::Duration;

use crate::fake::desk;
use crate::heard::{record, verdict, Heard, Verdict};
use crate::looked::{kind_when_read, Seen};
use crate::marks::Kind;
use crate::turn::Origin;
use crate::{Aloud, Why};

const ON_SCREEN: &str = "That is on the screen.";

fn said(voice: &crate::fake::Fake, aloud: &Aloud) -> Vec<String> {
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    let all = voice.said.lock().unwrap().clone();
    voice.said.lock().unwrap().clear();
    all
}

/// A chat as the shell keeps it: what each read was, in which turn.
#[derive(Default)]
struct Chat {
    heard: Vec<Heard>,
    turn: u64,
    open: Vec<String>,
}

impl Chat {
    fn next(&mut self) -> u64 {
        self.turn += 1;
        self.turn
    }

    fn read(&mut self, name: &str, app: Option<&str>) {
        let kind = kind_when_read(name, app, &Seen { known: true, open: Some(&self.open), notices: Some(&[]), command: Some("plain") });
        record(&mut self.heard, Heard::new(name, kind, self.turn, false), 64);
    }

    fn answer(&self, aloud: &Aloud, text: &str) -> Vec<String> {
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.chat_heard(&self.heard, self.turn, false);
        t.push(text);
        t.finish();
        let voice_said = aloud.wait_until_still(Duration::from_secs(3));
        assert!(voice_said);
        Vec::new()
    }
}

fn spoken(aloud: &Aloud, voice: &crate::fake::Fake, chat: &Chat, text: &str) -> Vec<String> {
    chat.answer(aloud, text);
    said(voice, aloud)
}

#[test]
fn weather_in_a_new_chat_is_read_aloud() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("os_describe", Some("weather"));
    chat.read("weather.refresh", None);
    assert_eq!(kind_when_read("os_describe", Some("weather"), &Seen { known: true, open: Some(&[]), notices: Some(&[]), command: None }), Kind::Said, "a look at Weather is said");
    assert_eq!(kind_when_read("weather.refresh", None, &Seen { known: true, open: Some(&[]), notices: Some(&[]), command: None }), Kind::Said);
    assert_eq!(spoken(&aloud, &voice, &chat, "It is 21 degrees and sunny."), ["It is 21 degrees and sunny."]);
}

#[test]
fn the_laptops_day_and_then_a_new_turn_that_reads_only_the_calendar_is_read_aloud() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    // The laptop's own list, without the two reads that are now of the whole chat (a page in the browser, a command in the person's Terminal).
    let day: [(&str, Option<&str>); 12] = [
        ("os_describe", Some("shell")), ("a command's output", None), ("memory_recall", None), ("calendar.events_between", None),
        ("weather.add_location", None), ("calendar.add_event", None), ("calendar.update_own_event", None),
        ("shell.show_screen", None), ("shell.files_open", None), ("shell.focus_window", None),
        ("shell.files_look", None), ("os_perception", None),
    ];
    // What each of them keeps on the screen: its own answer (`true`) or nothing.
    let own = [false, true, false, false, false, false, false, false, false, true, false, true];
    for ((name, app), own) in day.into_iter().zip(own) {
        chat.next();
        chat.read(name, app);
        let want = if own { Verdict::ThisAnswer } else { Verdict::Clear };
        assert_eq!(verdict(&chat.heard, chat.turn, false), want, "{name}");
    }
    chat.next();
    chat.read("calendar.events_between", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "You have a meeting at ten."), ["You have a meeting at ten."]);
}

#[test]
fn notes_files_and_memory_are_read_to_the_person_who_asks_and_mail_and_secrets_are_not() {
    for (name, app) in [("notes.read_notes", None), ("os_describe", Some("notes")), ("shell.files_look", None), ("editor.read", None), ("memory_recall", None)] {
        let (aloud, voice, _) = desk();
        let mut chat = Chat::default();
        chat.next();
        chat.read(name, app);
        assert_eq!(spoken(&aloud, &voice, &chat, "Chicken, cilantro and garlic."), ["Chicken, cilantro and garlic."], "{name}");
        // A secret in a note stays on the screen, as everywhere.
        let secret = spoken(&aloud, &voice, &chat, "Your router password is bluehorse.");
        assert!(!secret.is_empty() && !secret.concat().contains("bluehorse"), "{name}: {secret:?}");
        chat.read("email.read", None);
        assert!(!spoken(&aloud, &voice, &chat, "Priya writes that she is late.").concat().contains("Priya"), "{name}");
    }
}

#[test]
fn a_browser_that_is_open_all_day_does_not_silence_the_chat() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat { open: vec!["browser".into()], ..Chat::default() };
    chat.next();
    chat.read("os_describe", Some("shell"));
    assert_eq!(spoken(&aloud, &voice, &chat, "The browser is open."), [ON_SCREEN]);
    chat.next();
    chat.read("weather.refresh", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "It is 8 degrees and clear."), ["It is 8 degrees and clear."]);
}

#[test]
fn the_answer_of_the_turn_that_read_something_ordinary_stays_on_the_screen_and_the_next_is_read() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("a command's output", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "The disk is half full."), [ON_SCREEN]);
    chat.next();
    assert_eq!(spoken(&aloud, &voice, &chat, "It is noon."), ["It is noon."]);
}

#[test]
fn a_second_describe_in_a_later_turn_keeps_that_answer_on_the_screen() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("os_perception", None);
    chat.read("a command's output", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "Here is what is open."), [ON_SCREEN]);
    chat.next();
    chat.read("a command's output", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "And more."), [ON_SCREEN], "the chat had read it before; this turn read it again");
    chat.next();
    assert_eq!(spoken(&aloud, &voice, &chat, "Fine."), ["Fine."]);
}

#[test]
fn one_read_of_mail_anywhere_keeps_every_later_answer_on_the_screen_with_the_reason_once() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("email.search", None);
    let mail = "This chat has read your mail, so I answer on the screen. In a new chat I can speak.";
    let mut first = aloud.begin_turn(Origin::Spoken);
    first.chat_heard(&chat.heard, chat.turn, false);
    first.push("You have two mails.");
    assert!(first.finish(), "the chat is told");
    assert_eq!(said(&voice, &aloud), [mail]);
    for _ in 0..3 {
        chat.next();
        chat.read("calendar.events_between", None);
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.announce_private(false);
        t.chat_heard(&chat.heard, chat.turn, false);
        t.push("You are free at noon.");
        assert!(!t.finish());
        assert_eq!(said(&voice, &aloud), Vec::<String>::new());
    }
}

#[test]
fn each_reason_is_said_in_words_of_ours() {
    for (read, words) in [
        ("email.read", "This chat has read your mail, so I answer on the screen. In a new chat I can speak."),
        ("vault.get", "This chat has seen your passwords, so I answer on the screen. In a new chat I can speak."),
        ("brand_new_tool", "This chat has read something private, so I answer on the screen. In a new chat I can speak."),
        ("card.details", "This chat has read something private, so I answer on the screen. In a new chat I can speak."),
    ] {
        let (aloud, voice, _) = desk();
        let mut chat = Chat::default();
        chat.next();
        chat.read(read, None);
        assert_eq!(spoken(&aloud, &voice, &chat, "Here it is."), [words], "{read}");
        assert!(!words.contains(read), "a name from an app or a mind is never said");
    }
    assert_eq!(Why::Mail.notice(), "This chat has read your mail, so I answer on the screen. In a new chat I can speak.");
}

#[test]
fn an_unknown_name_keeps_the_whole_chat_on_the_screen() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("some_tool_nobody_met", None);
    chat.next();
    chat.read("calendar.events_between", None);
    assert_eq!(spoken(&aloud, &voice, &chat, "Free at noon."), ["This chat has read something private, so I answer on the screen. In a new chat I can speak."]);
    let kind = kind_when_read("some_tool_nobody_met", None, &Seen { known: true, open: Some(&[]), notices: Some(&[]), command: None });
    assert_eq!(kind, Kind::WholeChat);
}

#[test]
fn a_mark_that_arrives_in_the_middle_of_a_spoken_sentence_stops_it() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut chat = Chat::default();
    chat.next();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.chat_heard(&chat.heard, chat.turn, false);
    t.push("The first sentence is long enough. The second comes later. ");
    assert!(crate::fake::until(|| !voice.began.lock().unwrap().is_empty()));
    chat.read("terminal.run", None);
    t.chat_heard(&chat.heard, chat.turn, false);
    voice.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    t.push("The third sentence arrives after it. ");
    t.finish();
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    let said = voice.said.lock().unwrap().clone();
    assert!(!said.iter().any(|s| s.contains("second") || s.contains("third")), "{said:?}");
    // A mark of the whole chat in the middle stops it the same way.
    let (aloud, voice, _) = desk();
    voice.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("The first sentence is long enough. The second comes later. ");
    assert!(crate::fake::until(|| !voice.began.lock().unwrap().is_empty()));
    let mut chat = Chat::default();
    chat.next();
    chat.read("email.read", None);
    t.chat_heard(&chat.heard, chat.turn, false);
    voice.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    t.push("The third sentence arrives after it. ");
    t.finish();
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    let said = voice.said.lock().unwrap().clone();
    assert!(!said.iter().any(|s| s.contains("second") || s.contains("third")), "{said:?}");
}

#[test]
fn the_screen_is_told_why_for_a_question_asked_aloud_and_not_read() {
    let (aloud, _, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("email.read", None);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.chat_heard(&chat.heard, chat.turn, false);
    t.push("Here.");
    t.finish();
    let note = t.screen_note().expect("a line under the answer");
    assert!(note.whole_chat && note.line.contains("mail"), "{note:?}");
    chat.next();
    chat.read("a command's output", None);
    let mut t = aloud.begin_turn(Origin::Spoken);
    let (aloud2, _, _) = desk();
    drop(aloud2);
    t.chat_heard(&chat.heard[1..], chat.turn, false);
    t.push("Here.");
    t.finish();
    let note = t.screen_note().expect("this answer");
    assert!(!note.whole_chat, "no New chat press for one answer: {note:?}");
    let mut clear = aloud.begin_turn(Origin::Spoken);
    clear.chat_heard(&[], chat.turn, false);
    clear.push("Here.");
    clear.finish();
    assert!(clear.screen_note().is_none());
}
