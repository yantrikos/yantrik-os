//! The shell's side of the natural voice (#2111, 1b), held by reading the places it hangs on: the behaviour is in
//! `aloud_pick_tests`, `aloud_kokoro_tests` and `aloud_natural_tests`, with stand-ins; the shell cannot be started in a test.

fn between<'a>(src: &'a str, from: &str, to: &str) -> &'a str {
    let start = src.find(from).unwrap_or_else(|| panic!("{from}"));
    let rest = &src[start..];
    &rest[..rest.find(to).unwrap_or(rest.len())]
}

#[test]
fn the_voice_loads_when_the_ears_are_ready_or_the_microphone_has_closed_and_at_no_other_time() {
    let voice = include_str!("voice.rs");
    // The press loads nothing itself: the ears are loading and the memory is read once the ears are there, not in the same second.
    let press = between(voice, "pub fn press(", "\n    }\n");
    assert!(!press.contains("prepare_voice("), "the press does not start the voice: {press}");
    let body = between(voice, "fn recognize(", "\n}\n");
    assert_eq!(body.matches("prepare_voice(").count(), 2, "when the ears are ready, and when the microphone has closed");
    let begin = body.find("hearing::begin(").unwrap();
    let first = body.find("prepare_voice(").unwrap();
    let last = body.rfind("prepare_voice(").unwrap();
    assert!(begin < first && first < last, "after the ears were asked to load");
    assert!(body[..first].rfind("turn.loaded()").is_some_and(|at| first - at < 120), "the first is when the ears are ready");
    assert!(body.rfind("drop(input)").unwrap() < last && last < body.find("turn.finish(").unwrap(), "the second is after the microphone closed");
    assert!(body[last - 80..last].contains("!prepared"), "and only if the first did not come");
    assert_eq!(voice.matches("prepare_voice(").count(), 2);
    // Nowhere else is it started: not at sign-in, not by the speaker, not by a mind.
    for (name, src) in [("main.rs", include_str!("main.rs")), ("aloud_shell.rs", include_str!("aloud_shell.rs")), ("streaming.rs", include_str!("streaming.rs"))] {
        let uses = src.matches("prepare_voice(").count() + src.matches("aloud_voice::prepare(").count() + src.matches(".keeper()").count();
        assert_eq!(uses, if name == "aloud_shell.rs" { 2 } else { 0 }, "{name}");
    }
    let shell = include_str!("aloud_shell.rs");
    assert!(between(shell, "pub fn prepare_voice()", "}\n").contains("if enabled()"), "only where answering aloud is on");
}

#[test]
fn what_is_said_is_decided_before_the_voice_sees_it_and_the_voice_decides_nothing_about_it() {
    let natural = include_str!("aloud_natural.rs");
    // The voice is `yantrik_aloud::Voice`: it is given a sentence and makes sound. It never sees the turn, the marks or the chat.
    for forbidden in ["Turn", "marks", "taint_scope", "Origin", "Gate", "allow"] {
        assert!(!natural.contains(forbidden), "{forbidden}");
    }
    assert!(natural.contains("impl<P: Voice + Ending> Voice for NaturalVoice<P>"));
    let aloud = include_str!("../../yantrik-aloud/src/lib.rs");
    assert!(aloud.contains("pub use speech::english;"), "the one change to the crate: the check of English is given out");
}

#[test]
fn a_mind_cannot_switch_it_on_and_only_the_shell_reaches_the_worker() {
    let shell = include_str!("aloud_shell.rs");
    assert!(!shell.contains("pub fn set_natural") && !shell.contains("fn natural_enabled"), "no setting of its own");
    // The one door in is the person's press, and "Try it" from Settings.
    let wire = include_str!("wire/settings.rs");
    assert!(between(wire, "ui.on_try_aloud(", "});").contains("crate::aloud_shell::try_it"));
    for (name, src) in [
        ("harness.rs", include_str!("wire/harness.rs")),
        ("chat.rs", include_str!("wire/chat.rs")),
        ("streaming.rs", include_str!("streaming.rs")),
    ] {
        for word in ["yantrik_speaking", "aloud_natural", "aloud_kokoro", "aloud_voice::prepare", "try_it"] {
            assert!(!src.contains(word), "{name}: {word}");
        }
    }
}

#[test]
fn nothing_spoken_is_logged_or_kept() {
    for (name, src) in [
        ("aloud_natural.rs", include_str!("aloud_natural.rs")),
        ("aloud_kokoro.rs", include_str!("aloud_kokoro.rs")),
        ("aloud_pick.rs", include_str!("aloud_pick.rs")),
        ("aloud_memory.rs", include_str!("aloud_memory.rs")),
    ] {
        for word in ["tracing::", "println!", "eprintln!", "dbg!", "log::", "std::fs::write", "File::create", "OpenOptions"] {
            assert!(!src.contains(word), "{name}: {word}");
        }
    }
    // The sound is handed to `aplay` through its pipe, as Piper's is: no file.
    let voice = include_str!("aloud_voice.rs");
    assert!(!voice.contains("File::create") && !voice.contains("fs::write"));
}

#[test]
fn nothing_is_spoken_while_the_lock_is_asked_for_or_up_the_worker_included() {
    let voice = include_str!("aloud_voice.rs");
    let keeper = between(voice, "fn keeper()", "\n}\n");
    assert!(keeper.contains("!crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on()"), "{keeper}");
    // The keeper asks it for a load and, while a sentence is made, for every step of the exchange.
    let kokoro = include_str!("aloud_kokoro.rs");
    assert!(between(kokoro, "pub fn prepare(", "fn load(").contains("(self.outside.allowed)()"));
    assert!(between(kokoro, "fn load(", "fn watch(").contains("(self.outside.allowed)()"));
    assert!(between(kokoro, "pub fn speak(", "pub fn end_all(").contains("(self.outside.allowed)()"));
    // And the queue's own gate is unchanged: asked before every sentence is made and while it is said.
    assert!(include_str!("aloud_shell.rs").contains("!crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on() && why_silent().is_none()"));
}

#[test]
fn the_end_of_the_shell_ends_the_workers_with_the_voices_and_a_stop_leaves_the_worker_alone() {
    let shell = include_str!("aloud_shell.rs");
    let end = between(shell, "pub fn shutdown()", "\n}\n");
    assert!(end.contains("quiet();") && end.contains("voice().end_all(until.saturating_duration_since(std::time::Instant::now()))") && end.contains("crate::voice::wait_until(until)"), "{end}");
    let natural = include_str!("aloud_natural.rs");
    let end_all = between(natural, "pub fn end_all(", "\n    }\n");
    assert!(end_all.contains("self.keeper.clone()") && end_all.contains("self.piper.end_all(limit)") && end_all.contains("worker.join()"), "{end_all}");
    let stop = between(natural, "fn stop(&self)", "\n    }\n");
    assert!(stop.contains("self.piper.stop()") && !stop.contains("end_all"), "a stop ends Piper's programs, not the worker: {stop}");
}

#[test]
fn settings_names_the_voice_that_speaks_and_has_try_it() {
    let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
    let row = between(settings, "SettingRow{label:\"Voice: \"+root.aloud-voice-name", "}}\n");
    assert!(row.contains("value:\"Try it\"") && row.contains("root.try-aloud()"), "{row}");
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    assert!(app.contains("aloud-voice-name: root.aloud-voice-name;") && app.contains("try-aloud => { root.try-aloud(); }"));
    let shell = include_str!("aloud_shell.rs");
    assert!(between(shell, "pub fn say_why_in_settings(", "\n}\n").contains("set_aloud_voice_name("));
    let voice = include_str!("aloud_voice.rs");
    let name = between(voice, "pub fn voice_name()", "\n}\n");
    assert!(name.contains("\"Heart\"") && name.contains("\"Lessac\""), "{name}");
}

#[test]
fn the_natural_voices_files_and_the_models_are_read_only_places_of_the_image() {
    let voice = include_str!("aloud_voice.rs");
    let files = between(voice, "const NATURAL_FILES", "];");
    for path in ["/opt/yantrik/models/kokoro/model_uint8.onnx", "/opt/yantrik/models/kokoro/voices/af_heart.bin", "/opt/yantrik/lib/hearing/libonnxruntime.so", "/usr/lib/yantrik/yantrik-speaking", "/usr/bin/espeak-ng"] {
        assert!(files.contains(path), "{path}");
    }
    let cargo = include_str!("../Cargo.toml");
    assert!(cargo.contains("yantrik-speaking = { path = \"../yantrik-speaking\", default-features = false }"), "the client alone is linked");
}

#[test]
fn the_natural_voice_asks_the_memory_of_the_room_of_the_ears_and_has_no_reader_of_its_own() {
    let memory = include_str!("aloud_memory.rs");
    assert!(memory.contains("Room::read()"), "the memory is read as the ears read it");
    assert!(!memory.contains("/proc/meminfo") && !memory.contains("read_to_string"), "no second reader");
    let room = include_str!("voice/memory.rs");
    assert!(room.contains("pub(crate) struct Room") && room.contains("pub fn total(self)") && room.contains("pub fn available(self)"));
    assert!(include_str!("voice.rs").contains("pub(crate) mod memory;"));
}
