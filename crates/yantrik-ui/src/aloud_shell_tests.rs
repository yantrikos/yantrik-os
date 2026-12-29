//! The shell's part of "answered aloud", held by reading the places it hangs on (the crate `yantrik-aloud` holds the behaviour,
//! with a stand-in for the voice; the shell cannot be started in a test).

fn between<'a>(src: &'a str, from: &str, to: &str) -> &'a str {
    let start = src.find(from).unwrap_or_else(|| panic!("{from}"));
    let rest = &src[start..];
    &rest[..rest.find(to).unwrap_or(rest.len())]
}

#[test]
fn only_a_turn_the_person_spoke_is_read_aloud_and_it_is_known_from_the_turn_source() {
    let shell = include_str!("aloud_shell.rs");
    let begin = between(shell, "pub fn begin(", "/// What every conversation");
    assert!(begin.contains("Source::Spoken => Origin::Spoken"));
    assert!(begin.contains("Source::Typed => Origin::Typed") && begin.contains("Source::Program => Origin::Program"));
    let streaming = include_str!("streaming.rs");
    // The two places a person's turn is sent to a bubble ask `turn_source` and nothing else; a brief, a restored
    // conversation and a mind's own talk pass none.
    assert_eq!(streaming.matches("aloud_shell::begin(crate::turn_source::source())").count(), 2);
    assert!(streaming.contains("bubble, streams, None);"));
    assert!(!streaming.contains("aloud_shell::begin(Source::Spoken"));
}

#[test]
fn the_gate_is_shut_on_a_locked_screen_and_in_private_mode() {
    let gate = between(include_str!("aloud_shell.rs"), "impl Gate for ShellGate", "fn speaker()");
    for must in ["session_lock::lock_asked_or_up()", "private_mode::is_on()", "why_silent().is_none()"] {
        assert!(gate.contains(must), "{must}");
    }
    // A lock that was asked for and is not up yet is a lock: `is_locked` is only the shell's own screen.
    assert!(!gate.contains("is_locked()"), "ask `lock_asked_or_up`, not `is_locked`");
}

#[test]
fn every_way_to_be_quiet_reaches_the_speaker() {
    let hooks = [
        (include_str!("voice.rs"), "Quiet::VoiceKey"),
        (include_str!("session_lock.rs"), "Quiet::Lock"),
        (include_str!("private_mode.rs"), "Quiet::Private"),
        (include_str!("wire/lens_stop.rs"), "Quiet::Stop"),
        (include_str!("wire/chat.rs"), "Quiet::NewChat"),
        (include_str!("wire/lens.rs"), "Quiet::ChatClosed"),
        (include_str!("streaming.rs"), "Quiet::NewChat"),
    ];
    for (src, mark) in hooks {
        assert!(src.contains(mark), "{mark}");
    }
    // The voice key ends it before the microphone is opened.
    let press = between(include_str!("voice.rs"), "pub fn press(", "disarm();\n        let ticket");
    assert!(press.contains("Quiet::VoiceKey"));
    // Locking ends it before the lock does anything else a mind could see.
    let lock = between(include_str!("session_lock.rs"), "pub fn screen_up()", "pub fn screen_down()");
    assert!(lock.contains("Quiet::Lock"));
}

#[test]
fn what_the_turn_read_decides_and_never_the_words() {
    let shell = include_str!("aloud_shell.rs");
    assert!(shell.contains("chat_reads(&"), "what the chat read decides");
    assert!(!shell.contains("contains(\"mail\")"), "the words of an answer never decide");
}

#[test]
fn the_voice_stays_on_the_machine() {
    let voice = include_str!("aloud_voice.rs");
    for out in ["http://", "https://", "reqwest", "TcpStream", "curl"] {
        assert!(!voice.contains(out), "{out}");
    }
}

#[test]
fn the_chat_counts_not_the_turn() {
    let shell = include_str!("aloud_shell.rs");
    // The reads of the chat of the mind that answers, all of them, before every turn and with every piece: not only those since the turn began.
    let chat = between(shell, "fn chat()", "\n}\n");
    assert!(chat.contains("taint_scope::current(") && chat.contains("active_id()"), "{chat}");
    assert!(!shell.contains("seen"), "no memory of what was there when the turn began");
    // Told once per chat, by the chat's own id; a new chat is a new id.
    assert!(shell.contains("announce_private(") && shell.contains("TOLD"));
    // Where no mind can be told, every scope counts.
    assert!(chat.contains("all_reads()"));
}

#[test]
fn what_a_mind_takes_back_is_read_again_corrected_not_added() {
    let streaming = include_str!("streaming.rs");
    let at = streaming.find("std::mem::take(&mut self.replace_next)").unwrap();
    let branch = &streaming[at..at + 400];
    assert!(branch.contains("aloud.replace(&token)"), "{branch}");
}

#[test]
fn a_spoken_message_that_waited_in_the_queue_is_answered_aloud_when_its_turn_comes() {
    let queue = include_str!("wire/lens_queue.rs");
    assert!(queue.contains("pub spoken: bool") && queue.contains("mark_spoken("), "the queue remembers how it was said");
    let hold = between(queue, "pub fn hold_at(", "if crate::say_lane::sending_bare()");
    assert!(hold.contains("turn_source::source() == crate::turn_source::Source::Spoken"));
    let chat = include_str!("wire/chat.rs");
    let due = between(chat, "if let Some((text, typed, bare, spoken)) = super::lens_queue::due(&ui)", "super::lens_queue::pending()");
    assert!(due.contains("crate::turn_source::spoken(|| dispatch("), "sent on a spoken turn: {due}");
}

#[test]
fn the_short_lines_of_plain_commands_go_through_the_same_queue() {
    let lane = include_str!("say_lane.rs");
    let aloud = between(lane, "fn aloud(", "\n}\n");
    assert!(aloud.contains("crate::aloud_shell::say_line("), "{aloud}");
    assert!(!lane.contains("onboarding::speak("), "one door");
    let shell = include_str!("aloud_shell.rs");
    let line = between(shell, "pub fn say_line(", "\n}\n");
    assert!(line.contains("speaker().line("), "{line}");
}

#[test]
fn esc_makes_quiet_first_and_closes_the_chat_only_when_nothing_is_spoken() {
    let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
    assert_eq!(lens.matches("ReplyActions.aloud-escape()").count(), 3, "the field, the composer and the panel");
    for around in lens.match_indices("ReplyActions.aloud-escape()").map(|(i, _)| &lens[i.saturating_sub(80)..(i + 160).min(lens.len())]) {
        assert!(around.contains("close-lens()"), "{around}");
    }
    let wire = include_str!("wire/reply_actions.rs");
    assert!(wire.contains("on_aloud_escape(") && wire.contains("crate::aloud_shell::escape()"));
    let shell = include_str!("aloud_shell.rs");
    let esc = between(shell, "pub fn escape()", "\n}\n");
    assert!(esc.contains("speaker().speaking()") && esc.contains("Quiet::Esc"), "{esc}");
}

#[test]
fn the_speaker_sign_stands_beside_the_answer_and_a_press_ends_it() {
    let message = include_str!("../../yantrik-ui-slint/ui/components/chat_message.slint");
    assert!(message.contains("ReplyActions.aloud-speaking") && message.contains("ReplyActions.stop-aloud()"));
    let wire = include_str!("wire/reply_actions.rs");
    assert!(between(wire, "on_stop_aloud(", "});").contains("Quiet::Speaker"));
    let streaming = include_str!("streaming.rs");
    assert_eq!(streaming.matches("crate::aloud_shell::watch(&ui_weak)").count(), 2, "both places a spoken turn begins");
}

#[test]
fn settings_has_the_switch_and_says_why_when_there_is_no_voice() {
    let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
    assert!(settings.contains("Answer aloud when I ask aloud") && settings.contains("toggle-answer-aloud"));
    assert!(settings.contains("answer-aloud-note"), "the reason is shown in the row");
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    assert!(app.contains("answer-aloud <=> root.answer-aloud") && app.contains("toggle-answer-aloud => { root.toggle-answer-aloud(); }"));
    let wire = include_str!("wire/settings.rs");
    let toggle = between(wire, "ui.on_toggle_answer_aloud(", "});");
    assert!(toggle.contains("crate::aloud_shell::set_enabled("), "{toggle}");
    assert!(include_str!("setting_index.rs").contains("\"toggle-answer-aloud\""));
    assert!(include_str!("app_context.rs").contains("aloud_shell::enabled()"));
    let shell = include_str!("aloud_shell.rs");
    assert!(!shell.contains("allow(dead_code)"), "nothing is waiting for a screen any more");
}

#[test]
fn when_the_shell_ends_so_does_the_sound() {
    let main = include_str!("main.rs");
    let end = between(main, "// Clean shutdown", "\n}\n");
    assert!(end.contains("aloud_shell::shutdown()"), "{end}");
    let voice = include_str!("aloud_voice.rs");
    let play = between(voice, "fn play(", "fn stop(");
    assert!(play.find("if !live()").unwrap() < play.find(".spawn()").unwrap(), "a stop before the program starts is heard");
}
