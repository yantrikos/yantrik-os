//! The voice in a long chat, round 2 (#2179): what a page, a command, a window and a memory may hold.
use std::time::Duration;

use crate::fake::desk;
use crate::heard::{after_restart, record, verdict, Heard, Verdict};
use crate::looked::{describe_kind, kind_when_read, screen_kind, Seen};
use crate::marks::{kind_of, Kind, MEMORY_NOT_PLAIN};
use crate::turn::Origin;
use crate::{Aloud, Why};

const ON_SCREEN: &str = "That is on the screen.";
const BROWSER: &str = "This chat has read a page in the browser, so I answer on the screen. In a new chat I can speak.";

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn seen<'a>(open: &'a [String], notices: &'a [String], command: Option<&'a str>) -> Seen<'a> {
    Seen { known: true, open: Some(open), notices: Some(notices), command }
}

#[derive(Default)]
struct Chat {
    heard: Vec<Heard>,
    turn: u64,
    open: Vec<String>,
    /// The chat has been told why it is on the screen (the shell keeps that).
    told: std::cell::Cell<bool>,
}

impl Chat {
    fn next(&mut self) {
        self.turn += 1;
    }

    fn read(&mut self, name: &str, app: Option<&str>, command: Option<&str>) {
        let kind = kind_when_read(name, app, &seen(&self.open, &[], command));
        record(&mut self.heard, Heard::new(name, kind, self.turn, false), 64);
    }

    fn ask(&self, aloud: &Aloud, voice: &crate::fake::Fake, text: &str) -> Vec<String> {
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.announce_private(!self.told.get());
        t.chat_heard(&self.heard, self.turn, false);
        t.push(text);
        if t.finish() {
            self.told.set(true);
        }
        assert!(aloud.wait_until_still(Duration::from_secs(3)));
        std::mem::take(&mut *voice.said.lock().unwrap())
    }
}

#[test]
fn every_page_in_a_browser_is_of_the_whole_chat_and_a_search_is_said() {
    let (open, none) = (ids(&[]), ids(&[]));
    for read in ["browser.go", "browser.text", "browser.click", "browser.screenshot", "browser.look", "browser.type", "browser.anything_else"] {
        assert_eq!(kind_when_read(read, None, &seen(&open, &none, None)), Kind::WholeChat, "{read}");
        assert_eq!(kind_of(read), Kind::WholeChat, "{read} by its name alone");
    }
    for read in ["web_fetch", "web_search"] {
        assert_eq!(kind_when_read(read, None, &seen(&open, &none, None)), Kind::Said, "{read}");
    }
}

#[test]
fn a_page_of_webmail_read_in_turn_one_is_not_read_out_in_turn_two() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("browser.go", None, None);
    assert_eq!(verdict(&chat.heard, 1, false), Verdict::WholeChat(Why::Browser));
    assert_eq!(chat.ask(&aloud, &voice, "Priya writes that she is late."), [BROWSER]);
    chat.next();
    assert_eq!(chat.ask(&aloud, &voice, "Priya writes that she is late."), Vec::<String>::new(), "say that again: nothing is read");
}

#[test]
fn a_command_is_of_this_answer_only_when_it_is_known_to_be_a_plain_one() {
    let (open, none) = (ids(&[]), ids(&[]));
    let kind = |command| kind_when_read("a command's output", None, &seen(&open, &none, command));
    assert_eq!(kind(Some("plain")), Kind::ThisAnswer);
    for other in [Some("reach"), Some("terminal"), Some("sealed"), Some(""), Some("anything"), None] {
        assert_eq!(kind(other), Kind::WholeChat, "{other:?}");
    }
    for read in ["terminal.run", "terminal.send_input", "shell.agent_run", "shell.agent_input"] {
        assert_eq!(kind_when_read(read, None, &seen(&open, &none, Some("plain"))), Kind::WholeChat, "{read}");
    }
}

#[test]
fn the_title_of_a_window_is_of_this_answer_unless_a_private_window_is_open() {
    let none = ids(&[]);
    let calm = ids(&["notes", "calendar"]);
    assert_eq!(kind_when_read("shell.focus_window", None, &seen(&calm, &none, None)), Kind::ThisAnswer);
    for window in ["email", "browser", "vault", "terminal", "snippets", "geary"] {
        let open = ids(&["notes", window]);
        assert_eq!(kind_when_read("shell.focus_window", None, &seen(&open, &none, None)), Kind::WholeChat, "{window}");
    }
    let unknown = Seen { known: true, open: None, notices: Some(&none), command: None };
    assert_eq!(kind_when_read("shell.focus_window", None, &unknown), Kind::WholeChat, "what is open cannot be told");
    assert_eq!(kind_of("shell.focus_window"), Kind::WholeChat, "by its name alone");
}

#[test]
fn a_memory_that_is_no_plain_note_has_a_second_mark_that_keeps_the_chat_on_the_screen() {
    assert_eq!(kind_of(MEMORY_NOT_PLAIN), Kind::WholeChat);
    assert_eq!(kind_of("memory_recall"), Kind::Said, "a plain note is read aloud as before");
    let mut list = Vec::new();
    record(&mut list, Heard::new("memory_recall", Kind::Said, 1, false), 64);
    record(&mut list, Heard::new(MEMORY_NOT_PLAIN, kind_of(MEMORY_NOT_PLAIN), 1, false), 64);
    assert_eq!(verdict(&list, 2, false), Verdict::WholeChat(Why::Note));
    record(&mut list, Heard::new("email.search", Kind::WholeChat, 2, false), 64);
    assert_eq!(verdict(&list, 3, false), Verdict::WholeChat(Why::Mail), "the plainer reason first");
    let python = include_str!("../../../harnesses/mind/sayable.py");
    for name in crate::marks::ONLY_FOR_THE_VOICE {
        assert!(python.contains(&format!("\"{name}\"")), "the Mind sends the very name the voice knows: {name}");
    }
}

/// A note of which nobody knows what was read before it (#2209): its own answer is on the screen, and the next is heard again.
#[test]
fn a_note_of_unknown_origin_silences_its_own_answer_and_not_the_chat() {
    use crate::marks::MEMORY_UNSURE;
    assert_eq!(kind_of(MEMORY_UNSURE), Kind::ThisAnswer);
    let mut list = Vec::new();
    record(&mut list, Heard::new(MEMORY_UNSURE, kind_of(MEMORY_UNSURE), 4, false), 64);
    assert_eq!((verdict(&list, 4, false), verdict(&list, 5, false)), (Verdict::ThisAnswer, Verdict::Clear));
    // Asked by typing, the turn cannot be told for certain: that one and the next.
    let typed = [Heard::new(MEMORY_UNSURE, Kind::ThisAnswer, 4, true)];
    assert_eq!((verdict(&typed, 5, false), verdict(&typed, 6, false)), (Verdict::ThisAnswer, Verdict::Clear));
}

#[test]
fn only_our_own_harmless_windows_are_harmless_and_every_other_is_private() {
    for window in ["notes", "calendar", "weather", "music", "editor", "documents", "spreadsheet", "presentation", "image", "downloads", "sysmonitor", "network", "containers", "studio", "arcade", "app-notes", "yantrik-calendar"] {
        assert_eq!(screen_kind(Some(&ids(&[window]))), Kind::ThisAnswer, "{window}");
    }
    for window in ["geary", "Geary", "outlook", "vivaldi", "kwallet", "org.kde.kwalletmanager", "terminal", "snippets", "email", "browser", "vault", "mind-desk", "xterm", "", "some-new-app"] {
        assert_eq!(screen_kind(Some(&ids(&["notes", window]))), Kind::WholeChat, "{window:?}");
    }
    assert_eq!(screen_kind(Some(&ids(&[]))), Kind::ThisAnswer, "nothing open");
}

#[test]
fn a_restart_gives_old_records_no_turn_and_keeps_the_whole_chat() {
    let list = vec![Heard::new("os_describe", Kind::ThisAnswer, 9, false), Heard::new("email.read", Kind::WholeChat, 4, false)];
    let back = after_restart(&list);
    assert_eq!(back.iter().find(|h| h.kind == Kind::ThisAnswer).map(|h| (h.turn, h.loose)), Some((0, true)));
    assert_eq!(back.iter().find(|h| h.kind == Kind::WholeChat).map(|h| h.turn), Some(4), "the whole chat is kept as it was");
    let only: Vec<Heard> = back.iter().filter(|h| h.kind == Kind::ThisAnswer).cloned().collect();
    assert_eq!(verdict(&only, 0, false), Verdict::ThisAnswer, "the running turn");
    assert_eq!(verdict(&only, 1, false), Verdict::ThisAnswer, "and the next");
    assert_eq!(verdict(&only, 2, false), Verdict::Clear);
    assert_eq!(verdict(&back, 9, false), Verdict::WholeChat(Why::Mail));
}

#[test]
fn describing_the_apps_of_the_machine_is_of_this_answer_and_the_private_ones_of_the_whole_chat() {
    let (open, none) = (ids(&[]), ids(&[]));
    for app in ["system-monitor", "sysmonitor", "network", "network-manager", "downloads", "download-manager", "studio"] {
        assert_eq!(describe_kind(Some(app), &seen(&open, &none, None)), Kind::ThisAnswer, "{app}");
    }
    for app in ["terminal", "browser", "snippets", "snippet-manager", "vault", "email", "mail", "mind-desk"] {
        assert_eq!(describe_kind(Some(app), &seen(&open, &none, None)), Kind::WholeChat, "{app}");
    }
}

#[test]
fn the_desktop_describe_lists_notifications_and_one_of_mail_or_of_an_app_not_ours_is_the_whole_chat() {
    let open = ids(&["notes"]);
    for ours in [ids(&[]), ids(&["shell"]), ids(&["shell", "calendar", "weather"])] {
        assert_eq!(describe_kind(Some("shell"), &seen(&open, &ours, None)), Kind::Said, "{ours:?}");
    }
    for theirs in [ids(&["email"]), ids(&["shell", "mail"]), ids(&["geary"]), ids(&["calendar", "other"]), ids(&["terminal"]), ids(&[""])] {
        assert_eq!(describe_kind(Some("shell"), &seen(&open, &theirs, None)), Kind::WholeChat, "{theirs:?}");
    }
    let unknown = Seen { known: true, open: Some(&open), notices: None, command: None };
    assert_eq!(describe_kind(Some("shell"), &unknown), Kind::WholeChat, "who sent them cannot be told");
    // With a browser open the describe of the desktop is of this answer, as the owner decided: it gives titles and no text.
    let browser = ids(&["browser"]);
    assert_eq!(describe_kind(Some("shell"), &seen(&browser, &ids(&[]), None)), Kind::ThisAnswer);
}

#[test]
fn the_line_under_an_answer_comes_for_every_kind_and_the_press_only_for_the_whole_chat() {
    for (read, app, whole, words) in [
        ("email.read", None, true, "mail"),
        ("vault.get", None, true, "passwords"),
        ("browser.go", None, true, "page in the browser"),
        ("card.details", None, true, "something private"),
        ("terminal.run", None, true, "something private"),
        ("shell.focus_window", None, false, ""),
        ("os_describe", Some("system-monitor"), false, ""),
    ] {
        let (aloud, _, _) = desk();
        let mut chat = Chat { open: ids(&["notes"]), ..Chat::default() };
        chat.next();
        chat.read(read, app, None);
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.chat_heard(&chat.heard, chat.turn, false);
        t.push("Here it is.");
        t.finish();
        let note = t.screen_note().unwrap_or_else(|| panic!("{read}: a line under the answer"));
        assert_eq!(note.whole_chat, whole, "{read}: {note:?}");
        assert!(note.line.contains(words), "{read}: {note:?}");
        assert!(!note.line.contains(read), "no name that came from an app");
    }
}

#[test]
fn weather_calendar_notes_and_a_file_over_ten_turns_are_all_read_aloud() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat { open: ids(&["notes", "calendar"]), ..Chat::default() };
    let turns: [(&str, Option<&str>); 10] = [
        ("os_describe", Some("weather")), ("weather.refresh", None), ("calendar.events_between", None), ("os_describe", Some("notes")),
        ("notes.read_notes", None), ("shell.files_look", None), ("memory_recall", None), ("os_describe", Some("calendar")),
        ("calendar.add_event", None), ("shell.files_open", None),
    ];
    for (name, app) in turns {
        chat.next();
        chat.read(name, app, None);
        assert_eq!(chat.ask(&aloud, &voice, "That is all fine."), ["That is all fine."], "{name}");
    }
}

#[test]
fn the_same_ten_turns_with_one_page_of_webmail_in_turn_three_are_silent_from_there_and_say_why_once() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat { open: ids(&["notes", "calendar"]), ..Chat::default() };
    let turns: [(&str, Option<&str>); 10] = [
        ("os_describe", Some("weather")), ("weather.refresh", None), ("browser.go", None), ("os_describe", Some("notes")),
        ("notes.read_notes", None), ("shell.files_look", None), ("memory_recall", None), ("os_describe", Some("calendar")),
        ("calendar.add_event", None), ("shell.files_open", None),
    ];
    for (n, (name, app)) in turns.into_iter().enumerate() {
        chat.next();
        chat.read(name, app, None);
        let said = chat.ask(&aloud, &voice, "That is all fine.");
        match n {
            0 | 1 => assert_eq!(said, ["That is all fine."], "turn {}", n + 1),
            2 => assert_eq!(said, [BROWSER], "the reason, once"),
            _ => assert_eq!(said, Vec::<String>::new(), "turn {}: silent until New chat", n + 1),
        }
    }
}

#[test]
fn a_typed_turn_gets_no_line_and_a_spoken_turn_of_this_answer_says_it_each_time() {
    let (aloud, voice, _) = desk();
    let mut chat = Chat::default();
    chat.next();
    chat.read("shell.focus_window", None, None);
    assert_eq!(chat.ask(&aloud, &voice, "The window is called Notes."), [ON_SCREEN]);
    chat.next();
    chat.read("shell.focus_window", None, None);
    assert_eq!(chat.ask(&aloud, &voice, "The window is called Notes."), [ON_SCREEN], "each time");
    let mut typed = aloud.begin_turn(Origin::Typed);
    typed.chat_heard(&chat.heard, chat.turn, false);
    typed.push("Here.");
    typed.finish();
    assert!(typed.screen_note().is_none(), "not for a typed question");
}
