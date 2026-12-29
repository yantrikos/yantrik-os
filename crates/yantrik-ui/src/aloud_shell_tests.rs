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
    for must in ["session_lock::is_locked()", "private_mode::is_on()", "why_silent().is_none()"] {
        assert!(gate.contains(must), "{must}");
    }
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
    assert!(shell.contains("note_read(&read)") && shell.contains("taint_scope::all_reads()"));
    assert!(!shell.contains("contains(\"mail\")"), "the words of an answer never decide");
}

#[test]
fn the_voice_stays_on_the_machine() {
    let voice = include_str!("aloud_voice.rs");
    for out in ["http://", "https://", "reqwest", "TcpStream", "curl"] {
        assert!(!voice.contains(out), "{out}");
    }
}
