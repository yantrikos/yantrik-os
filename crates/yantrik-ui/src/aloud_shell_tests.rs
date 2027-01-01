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
    for must in ["session_lock::lock_asked_or_up()", "private_mode::is_on()", "why_silent().is_none()", "voice::mic_open()"] {
        assert!(gate.contains(must), "{must}");
    }
    // A lock that was asked for and is not up yet is a lock: `is_locked` is only the shell's own screen.
    assert!(!gate.contains("is_locked()"), "ask `lock_asked_or_up`, not `is_locked`");
}

#[test]
fn every_way_to_be_quiet_reaches_the_speaker() {
    let hooks = [
        (include_str!("voice.rs"), "aloud_shell::quiet()"),
        (include_str!("session_lock.rs"), "aloud_shell::quiet()"),
        (include_str!("private_mode.rs"), "aloud_shell::quiet()"),
        (include_str!("wire/lens_stop.rs"), "aloud_shell::quiet()"),
        (include_str!("wire/chat.rs"), "aloud_shell::quiet()"),
        (include_str!("wire/lens.rs"), "aloud_shell::quiet()"),
        (include_str!("streaming.rs"), "aloud_shell::quiet()"),
    ];
    for (src, mark) in hooks {
        assert!(src.contains(mark), "{mark}");
    }
    // The voice key ends it before the microphone is opened.
    let press = between(include_str!("voice.rs"), "pub fn press(", "let ticket = Ticket::current();");
    assert!(press.contains("aloud_shell::quiet()"));
    // Locking ends it before the lock does anything else a mind could see.
    let lock = between(include_str!("session_lock.rs"), "pub fn screen_up()", "pub fn screen_down()");
    assert!(lock.contains("aloud_shell::quiet()"));
}

#[test]
fn what_the_turn_read_decides_and_never_the_words() {
    let shell = include_str!("aloud_shell.rs");
    assert!(shell.contains("chat_heard(&"), "what the chat read decides");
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
fn the_chat_counts_not_the_turn_and_it_is_the_chat_of_the_mind_that_answers_kept_from_the_start_of_the_turn() {
    let shell = include_str!("aloud_shell.rs");
    // The reads of the chat of the mind that answers, all of them, before every turn and with every piece: not only those since the turn began.
    let chat = between(shell, "fn chat(", "\n}\n");
    assert!(chat.contains("taint_scope::current(mind)"), "{chat}");
    assert!(!chat.contains("active_id()"), "the mind is not asked again here");
    // The mind is read once, when the turn begins, and kept; the marks of every piece are those of that mind.
    let begin = between(shell, "pub fn begin(", "/// A spoken turn as the answer arrives.");
    assert_eq!(begin.matches("active_id()").count(), 1, "{begin}");
    let marks = between(shell, "fn marks(&mut self)", "\n    }\n");
    assert!(marks.contains("self.mind.as_deref()") && marks.contains("chat(mind)") && !marks.contains("active_id()"), "{marks}");
    assert!(!shell.contains("seen"), "no memory of what was there when the turn began");
    // Told once per chat, by the chat's own id; a new chat is a new id.
    assert!(shell.contains("announce_private(") && shell.contains("TOLD"));
    // A list of marks that is full counts as private: the limit is the one the scopes keep.
    assert!(shell.contains("chat_heard(&crate::voice_marks::records(&scope), self.number, scope.read.len() >= crate::taint_scope::READS_KEPT)"));
    assert!(include_str!("taint_scope.rs").contains("pub(crate) const READS_KEPT: usize = 64;"));
}

#[test]
fn a_mind_is_read_aloud_when_it_says_it_marks_what_it_recalls_and_never_by_its_name() {
    let shell = include_str!("aloud_shell.rs");
    let begin = between(shell, "pub fn begin(", "/// A spoken turn as the answer arrives.");
    assert!(begin.contains("host.marks_recall(id)") && begin.contains("turn.unmarked()"), "{begin}");
    assert!(!begin.contains("BUILTIN_ID") && !shell.contains("reads_aloud_for") && !shell.contains("MARKED_MINDS"), "no list of names");
    assert!(!include_str!("../../yantrik-aloud/src/marks.rs").contains("MARKED_MINDS"));
    // The front of Yantrik Mind says it when it attaches; the engine, which attaches under the same id, does not.
    assert!(include_str!("../../../harnesses/mind/yantrik_mind.py").contains("marks_recall=True"));
    assert!(include_str!("../../yantrik-harness/src/protocol.rs").contains("pub marks_recall: bool"));
    // The row says it.
    let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
    assert!(settings.contains("Yantrik Mind's answers. Other minds answer on the screen for now."));
    assert!(settings.contains("Passwords, codes and card numbers are kept on the screen where they are recognised."), "the row says what it does and not more");
    // No judging of step lines or calls anywhere in the shell's part, and no check of which apps are ours: an app that calls itself
    // "calendar" counts as one.
    for gone in ["tool_read", "take_tools", "ours_only", "fn ships(", "all_reads"] {
        assert!(!shell.contains(gone), "{gone}");
    }
    assert!(!include_str!("taint_scope.rs").contains("fn all_reads("));
    assert!(!include_str!("../../yantrik-aloud/src/marks.rs").contains("fn ours_only"));
}

#[test]
fn the_first_question_to_a_mind_that_owes_a_new_chat_does_not_meet_the_old_marks() {
    let shell = include_str!("aloud_shell.rs");
    // The marks are read when the answer begins (its first piece, or its end), never when the word is sent.
    let begin = between(shell, "pub fn begin(", "/// A spoken turn as the answer arrives.");
    assert!(!begin.contains("listening.marks()"), "{begin}");
    let push = between(shell, "pub fn push(", "/// A mind took back");
    assert!(push.contains("self.marks()"), "{push}");
}

#[test]
fn a_spoken_word_to_a_recipe_is_answered_by_the_companion_and_so_stays_on_the_screen() {
    let chat = include_str!("wire/chat.rs");
    let recipe = between(chat, "if let Some(word) = crate::recipes::said_in_chat(text)", "return;");
    assert!(recipe.contains("crate::aloud_shell::by_companion()"), "{recipe}");
    let shell = include_str!("aloud_shell.rs");
    let begin = between(shell, "pub fn begin(", "/// A spoken turn as the answer arrives.");
    assert!(begin.contains("COMPANION"), "{begin}");
}

#[test]
fn the_private_sentence_is_once_per_chat_and_not_once_per_change_of_chat() {
    let shell = include_str!("aloud_shell.rs");
    assert!(shell.contains("static TOLD: Mutex<Told>") && shell.contains("struct Told") && shell.contains(".has(&scope.id)") && shell.contains(".add(&self.chat)"), "a set of chats, not one");
}

#[test]
fn the_end_of_the_shell_saves_first_then_ends_the_voice_and_waits_for_its_programs_at_a_clean_end_and_on_term_alike() {
    let main = include_str!("main.rs");
    let term = between(main, "last_words::on_term(", "
    yantrik_app_runtime");
    assert!(term.contains("save_last(") && term.contains("aloud_shell::shutdown()"), "{term}");
    assert!(term.find("save_last(").unwrap() < term.find("aloud_shell::shutdown()").unwrap(), "{term}");
    let end = between(main, "yantrik_app_runtime::run_until_closed(&ui,", "\n}\n");
    assert!(end.find("save_last(").unwrap() < end.find("aloud_shell::shutdown()").unwrap(), "{end}");
    let voice = include_str!("aloud_voice.rs");
    assert!(between(voice, "pub fn end_all(", "\n    }\n").contains("wait_for_endings(limit)"), "waits for the endings under way, not for what `take` found");
}

#[test]
fn the_question_is_known_to_the_turn_it_began() {
    let shell = include_str!("aloud_shell.rs");
    assert!(shell.contains("listening.turn.question(&question)"));
    let chat = include_str!("wire/chat.rs");
    let hand_over = between(chat, "fn hand_over(", "let words = (!shown)");
    assert!(hand_over.contains("crate::aloud_shell::asking(text)"), "{hand_over}");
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
    let due = between(chat, "if let Some(super::lens_queue::Queued { text, typed, bare, spoken, asked, .. }) = super::lens_queue::due(&ui)", "super::lens_queue::pending()");
    assert!(due.contains("crate::turn_source::spoken(send)"), "sent on a spoken turn: {due}");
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
    assert!(esc.contains("a.speaking()") && esc.contains("aloud.quiet()"), "{esc}");
}

#[test]
fn the_speaker_sign_stands_beside_the_answer_and_a_press_ends_it() {
    let message = include_str!("../../yantrik-ui-slint/ui/components/chat_message.slint");
    assert!(message.contains("ReplyActions.aloud-speaking") && message.contains("ReplyActions.stop-aloud()"));
    let wire = include_str!("wire/reply_actions.rs");
    assert!(between(wire, "on_stop_aloud(", "});").contains("aloud_shell::quiet()"));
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
    assert!(include_str!("setting_index.rs").contains("toggle-answer-aloud"));
    assert!(include_str!("app_context.rs").contains("aloud_shell::enabled()"));
    let shell = include_str!("aloud_shell.rs");
    assert!(!shell.contains("allow(dead_code)"), "nothing is waiting for a screen any more");
}

#[test]
fn when_the_shell_ends_so_does_the_sound() {
    let main = include_str!("main.rs");
    let end = between(main, "yantrik_app_runtime::run_until_closed(&ui,", "\n}\n");
    assert!(end.contains("aloud_shell::shutdown()"), "{end}");
    let voice = include_str!("aloud_voice.rs");
    let play = between(voice, "fn play(", "fn stop(");
    assert!(play.find("if !live()").unwrap() < play.find("self.start(").unwrap(), "a stop before the program starts is heard");
}

#[test]
fn the_switch_is_kept_with_the_other_settings_and_unreadable_settings_count_as_off() {
    let shell = include_str!("aloud_shell.rs");
    assert!(!shell.contains("aloud-off") && !shell.contains("beside("), "no file of its own");
    assert!(shell.contains("crate::wire::settings::answer_aloud()") && shell.contains("crate::wire::settings::set_answer_aloud("));
    let settings = include_str!("wire/settings.rs");
    assert!(settings.contains("pub answer_aloud: bool,") && settings.contains("answer_aloud: true,"), "on until the person turns it off");
    let load = between(settings, "fn load_file()", "thread_local!");
    assert!(load.contains("UserSettings { answer_aloud: false, ..UserSettings::default() }"), "a file that is corrupt: off");
    assert!(load.contains("answer_aloud: !unreadable"), "a file that cannot be read: off");
}

#[test]
fn a_press_on_the_row_never_switches_in_secret() {
    let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
    let row = between(settings, "SettingRow{label:\"Answer aloud when I ask aloud\"", "activated=>");
    // The row says what the setting is, always, and the note stands beside it.
    assert!(row.contains("(root.answer-aloud?\"On\":\"Off\")+(root.answer-aloud-note!=\"\""), "{row}");
    let wire = include_str!("wire/settings.rs");
    let toggle = between(wire, "ui.on_toggle_answer_aloud(", "});");
    assert!(toggle.contains("let new_val = !crate::aloud_shell::enabled();"), "from the setting, not the row: {toggle}");
    assert!(toggle.contains("ui.set_answer_aloud(crate::aloud_shell::enabled())"), "{toggle}");
}

#[test]
fn a_spoken_message_held_for_the_vault_or_a_change_of_model_is_still_a_spoken_one_when_it_is_sent() {
    let chat = include_str!("wire/chat.rs");
    let dispatch = between(chat, "fn dispatch(", "fn hand_over(");
    let hand_over = between(chat, "fn hand_over(", "fn builtin_turn(\n").to_string() + dispatch;
    assert!(chat.matches("crate::turn_source::carried()").count() >= 4, "the lane's hand-over, the vault, the model, the forward");
    for held in ["held_question::hold(", "picker::choose::wait_out(", "forward_question::before_send("] {
        let at = chat.find(held).unwrap_or_else(|| panic!("{held}"));
        assert!(chat[at.saturating_sub(400)..at + 400].contains("how.run(") || chat[at.saturating_sub(400)..at + 400].contains("carried()"), "{held}");
    }
    assert!(!hand_over.is_empty());
    let source = include_str!("turn_source.rs");
    assert!(source.contains("pub fn carried()") && source.contains("scoped(self.0, f)"));
}

#[test]
fn no_answer_begins_during_preparation_capture_or_the_wait_for_recognition() {
    let voice = include_str!("voice.rs");
    assert!(voice.contains("pub fn mic_open()"));
    let press = between(voice, "pub fn press(", "let worker = weak.clone();");
    assert!(press.contains("MIC_OPEN.store(true, Ordering::SeqCst);") && press.find("MIC_OPEN.store(true").unwrap() < press.find("ui.set_voice_active(true)").unwrap());
    assert!(between(voice, "fn hide(", "}").contains("MIC_OPEN.store(false, Ordering::SeqCst);"));
    let wait = between(voice, "drop(input);", "turn.finish(pcm, ticket, ui)?");
    assert!(!wait.contains("MIC_OPEN.store(false") && !wait.contains("hide("));
}

#[test]
fn the_speaker_sign_is_for_the_answer_only() {
    let shell = include_str!("aloud_shell.rs");
    let watch = between(shell, "pub fn watch(", "/// The note in the Settings row");
    assert!(watch.contains("Aloud::speaking_answer"), "{watch}");
    let queue = include_str!("../../yantrik-aloud/src/queue.rs");
    assert!(!queue.contains("fn instruction(") && !queue.contains("redo"), "what nothing uses is gone");
}

#[test]
fn the_lines_of_plain_commands_ask_whether_the_lock_is_asked_for_or_up() {
    let lane = include_str!("say_lane.rs");
    let aloud = between(lane, "fn aloud(", "\n}\n");
    assert!(aloud.contains("lock_asked_or_up()") && !aloud.contains("is_locked()"), "{aloud}");
}

#[test]
fn a_stop_ends_piper_and_aplay_and_never_on_the_thread_that_draws() {
    let voice = include_str!("aloud_voice.rs");
    assert!(voice.contains("piper: Option<Child>") && voice.contains("aplay: Option<Child>"), "both programs are kept");
    assert!(voice.contains("fn make(&self, sentence: &str, live: &dyn Fn() -> bool)") && voice.contains("raw_command()"));
    // The ending (`kill` and `wait`) is in `end`, which runs a thread of its own, and in `play`, which runs on the player's thread.
    let stop = between(voice, "fn stop(&self)", "\n    }\n");
    assert!(stop.contains("end_in_background(self.take())") && !stop.contains(".kill()") && !stop.contains(".wait()"), "{stop}");
    assert!(stop.contains("end_in_background(") || voice.contains("yantrik_aloud::ending"), "the ending is the crate's, on a thread of its own");
    let make = between(voice, "fn run(&self", "impl Voice for PiperVoice");
    assert!(!make.contains(".kill()"), "{make}");
    // A stop before the program was kept is heard right after it is; one sentence at a time, under the lock of Piper's one place.
    assert!(make.find("self.start(&mut command, true)").unwrap() < make.rfind("if !live()").unwrap());
    assert!(make.find("self.making.lock()").unwrap() < make.find("self.start(").unwrap(), "{make}");
    // The end of the shell ends both and waits, off the drawing thread.
    let shell = include_str!("aloud_shell.rs");
    let stop = between(shell, "pub fn shutdown()", "\n}\n");
    let begin = stop.find("voice::begin_shutdown()").unwrap();
    let end = stop.find("end_all(until.saturating_duration_since(").unwrap();
    assert!(begin < end && end < stop.find("voice::wait_until(until)").unwrap());
    assert!(between(voice, "pub fn end_all(", "\n    }\n").contains("end_in_background(self.take())"));
}

#[test]
fn it_is_asked_whether_there_is_a_sound_output_and_not_whether_a_program_exists() {
    let voice = include_str!("aloud_voice.rs");
    assert!(!voice.contains("--version"), "the program is not the output");
    assert!(voice.contains("/proc/asound/cards") && voice.contains("\"sinks\""), "a card or a sink");
    let shell = include_str!("aloud_shell.rs");
    assert!(between(shell, "pub fn begin(", "/// A spoken turn as the answer arrives.").contains("look_again()"), "at the start of a spoken answer");
    assert!(between(shell, "pub fn say_why_in_settings(", "\n}\n").contains("look_now()"), "when Settings opens");
    // The row asks when it is shown, and once at the start.
    assert!(include_str!("../../yantrik-ui-slint/ui/settings.slint").contains("init=>{root.aloud-shown();}"));
    assert!(include_str!("../../yantrik-ui-slint/ui/app.slint").contains("aloud-shown => { root.aloud-shown(); }"));
    assert!(include_str!("wire/settings.rs").contains("ui.on_aloud_shown(move || crate::aloud_shell::say_why_in_settings("));
    assert!(include_str!("app_context.rs").contains("say_why_in_settings("));
}

#[test]
fn a_sink_that_our_own_image_makes_is_no_sound_output_and_one_that_appears_later_is_found_before_the_first_words_are_dropped() {
    let voice = include_str!("aloud_voice.rs");
    assert!(voice.contains("fn has_a_real_sink(") && !voice.contains("yantrik_aloud::output"), "the sinks are judged here, where the look is made");
    // Asked on the thread that draws: it never waits. The thread that makes the sound waits for a look that is out.
    let has_output = between(voice, "pub fn has_output()", "\n}\n");
    assert!(has_output.contains("LOOKING") && !has_output.contains("sleep"), "{has_output}");
    assert!(between(voice, "fn make(", "let mut command").contains("wait_for_output(live)"), "the maker waits, not the gate");
}

#[test]
fn the_end_of_the_shell_closes_the_voice_under_the_lock_that_a_program_is_kept_under() {
    let voice = include_str!("aloud_voice.rs");
    assert!(between(voice, "pub fn end_all(", "\n    }\n").contains("closing = true"), "closed first, then taken and waited for");
    let start = between(voice, "fn start(", "\n    }\n");
    assert!(start.contains("kept.closing") && start.find("kept.closing") < start.find(".spawn()"), "checked under the lock, before the program is started");
    assert!(voice.contains("self.start(&mut command, true)") && voice.contains("self.start(&mut command, false)"), "Piper and aplay both");
    assert!(!voice.contains("fn keep("), "no program is started outside the lock");
}

#[test]
fn a_chat_a_mind_that_marks_nothing_answered_in_stays_on_the_screen_until_new_chat() {
    // `begin` notes the chat in its scope whenever the mind that answers does not say it marks what it recalls: typed turns too, and the
    // old engine that has the same name as the front.
    let begin = between(include_str!("aloud_shell.rs"), "pub fn begin(", "(origin == Origin::Spoken)");
    assert!(begin.contains("origin != Origin::Program") && begin.contains("host.recalls_without_a_mark(&mind)") && begin.contains("taint_scope::note_unmarked(&mind)"), "{begin}");
    // The hand-over lands in a chat that is unmarked when the one it comes from is (the way back too), by the scope and not by a list.
    let seat = include_str!("seat.rs").split("#[cfg(test)]").next().unwrap();
    let between_minds = between(seat, "pub fn between_minds(", "\n}\n");
    assert!(between_minds.contains("taint_scope::current(from).unmarked") && between_minds.contains("taint_scope::note_unmarked(to)"), "{between_minds}");
    assert!(include_str!("wire/chat.rs").contains("crate::seat::between_minds(&handover.from_harness, &active)"), "the hand-over of the chat goes through it");
    // The speaker asks the scope with every piece and the end, and says nothing about it.
    let marks = between(include_str!("aloud_shell.rs"), "fn marks(&mut self)", "\n    }\n");
    assert!(marks.contains("scope.unmarked") && marks.contains("self.turn.unmarked()"), "{marks}");
    // New chat is a new scope, with a fresh id and nothing noted.
    let taint = include_str!("taint_scope.rs");
    assert!(between(taint, "pub fn begin_by_person(&mut self", "\n    }\n").contains("unmarked: false"));
    assert!(!include_str!("main.rs").contains("mod aloud_handover"));
}

#[test]
fn try_it_makes_the_speaker_quiet_first_then_begins_a_new_answer_and_then_says_the_sample() {
    let body = between(include_str!("aloud_shell.rs"), "pub fn try_it()", "\n}\n");
    let (quiet, begin, line) = (body.find("quiet();"), body.find("aloud_voice::try_it()"), body.find(".line("));
    assert!(quiet.is_some() && begin.is_some() && line.is_some(), "{body}");
    assert!(quiet < begin && begin < line, "{body}");
}

#[test]
fn the_voice_row_says_why_lessac_reads_where_the_machine_is_too_slow() {
    let shell = include_str!("aloud_shell.rs");
    let note = between(shell, "pub fn say_why_in_settings(", "\n}\n");
    assert!(note.contains("aloud_voice::voice_note()") && note.contains("set_aloud_voice_note("), "{note}");
    let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
    let row = between(settings, "SettingRow{label:\"Voice: \"+root.aloud-voice-name", "}}\n");
    assert!(row.contains("root.aloud-voice-note"), "{row}");
    assert!(settings.contains("in property <string> aloud-voice-note;"));
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    assert!(app.contains("in property <string> aloud-voice-note;") && app.contains("aloud-voice-note: root.aloud-voice-note;"));
}
