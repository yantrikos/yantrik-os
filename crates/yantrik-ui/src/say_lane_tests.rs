//! What cannot run without the shell is held to its source here, as the other wiring is.
const SELF_SRC: &str = include_str!("say_lane.rs");

#[test]
fn a_where_question_only_passes_the_minds_text_question() {
    use super::{can_ask_where, lane, Origin, Source};
    let words = "where do I change the wallpaper";
    let last = "Want me to change the wallpaper?";
    let source = Source {
        origin: Origin::Typed, switch_on: true, attachments: false, picked_window: false,
        mind_asked: lane::may_answer(last, words),
    };
    assert!(source.mind_asked);
    assert!(can_ask_where(source, words, false, false));
    assert!(!can_ask_where(source, words, true, false));
    assert!(!can_ask_where(source, words, false, true));
    assert!(!can_ask_where(source, "where do I\nchange the wallpaper", false, false));
    for blocked in [
        Source { origin: Origin::Program, ..source },
        Source { origin: Origin::Queued, ..source },
        Source { origin: Origin::Tapped, ..source },
        Source { switch_on: false, ..source },
        Source { attachments: true, ..source },
        Source { picked_window: true, ..source },
    ] {
        assert!(!can_ask_where(blocked, words, false, false));
    }
    let rows = [
        lane::Row { role: "assistant", content: last, streaming: false },
        lane::Row { role: "user", content: words, streaming: false },
        lane::Row { role: "desktop", content: "In Settings, under Appearance…", streaming: false },
    ];
    assert!(lane::mind_is_asking_in(&rows, false, "yes"));
}

/// The code above the tests, without its comments: what is said about a rule is not a use of it.
fn code() -> String {
    let above = SELF_SRC.split("#[cfg(test)]").next().unwrap();
    above.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_two_toggles_are_the_settings_own_press_and_never_an_app_act() {
    let code = code();
    let toggle = code.split_once("fn toggle(").unwrap().1;
    assert!(toggle.contains("invoke_toggle_dnd_mode()") && toggle.contains("invoke_toggle_dark_mode()"));
    assert!(!toggle.contains("act_blocking") && !toggle.contains("app.act"));
}

#[test]
fn nothing_here_moves_an_event_or_raises_a_card() {
    let code = code();
    assert!(!code.contains("fn may_move_events"), "the switch stays at the crate's default, off");
    assert!(!code.contains("update_event"));
    for gone in ["close_window", "focus_window", "minimise_window", "maximise_window", "files_find", "files_new_folder"] {
        assert!(!code.contains(gone), "{gone}: windows are only ever put away (show_desktop), and no file is made");
    }
    for forbidden in ["approval", "grant", "must_be_the_shell", "set_ceiling", "tool_permission"] {
        assert!(!code.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn a_line_goes_only_to_the_transcript() {
    let code = code();
    for forbidden in ["now_line", "handover", "memory", "bridge", "host()"] {
        assert!(!code.contains(forbidden), "{forbidden}: a line is shown, and told to nobody");
    }
}

#[test]
fn every_road_the_crate_names_is_done_here() {
    let code = code();
    let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
    for road in ["Road::Dock", "Road::Shell", "Road::SettingsToggle", "Road::AppAct", "Road::TakeBackLine", "Road::TakeBackNote", "Road::FilesGo", "Road::DeleteMadeEvent", "Road::None"] {
        assert!(doer.contains(road), "{road}");
    }
}

#[test]
fn the_persons_words_show_at_once_and_the_same_words_are_done_once() {
    let code = code();
    let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
    let begin = take.find("begin(text)").expect("the words are registered as running");
    let spawn = take.find("thread::Builder").expect("the worker");
    let shown = take.find("streaming::person_said(").expect("the person's words are put in the conversation");
    let wait = take.find("streaming::wait_for(").expect("and the line is waited for");
    assert!(begin < spawn && spawn < shown && shown < wait, "registered, started, shown, then waited for");
    assert!(take.contains("None => ") || take.contains("return true"), "a second Enter on the same words does nothing");
    // Every way the lane ends lets the same words be said again.
    assert!(take.matches("line_ended()").count() == 1 && take.contains("tick_ended()") && take.contains("gone_ended()"));
    // The line goes under the words and does not repeat them.
    assert!(code.contains("streaming::offer(ui_weak, None, text, link)"));
}

#[test]
fn an_added_line_is_taken_back_by_the_press_notes_made_for_it() {
    let code = code();
    let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
    assert!(doer.contains("lane::made_take_back(step, &reply)"), "what Notes answered the append with is kept for the Undo");
    assert!(doer.contains("Road::TakeBackLine => crate::control_receipts::take_back_line_now(&step.args)"));
    // The press is the shell's own and is spelled in one place: not here.
    assert!(!code.contains("press_blocking") && !code.contains(concat!("ap", "p.pr", "ess")));
}

#[test]
fn undo_is_for_the_last_line_only_and_is_steps_in_order() {
    let code = code();
    let wire = code.split_once("pub fn wire(").unwrap().1;
    assert!(wire.contains("is_last(") && wire.contains("try_for_each"), "the Undo is for the last row, and its steps run in order, the first failure stopping the rest");
    assert!(code.contains("undo: Vec<Step>") && !code.contains("Option<Step>"));
}

#[test]
fn it_is_asked_only_for_what_the_lane_says_and_a_mind_that_asked_is_answered_by_the_mind() {
    let code = code();
    let take = code.split_once("pub fn take(").unwrap().1;
    assert!(take.contains("mind_asked: mind_is_asking(ui_weak, question_open, text)"));
    assert!(take.contains("lane::may_ask(&source, text)"));
    // The whole conversation is read, and the crate's rule looks back to the mind's last message.
    let asking = code.split_once("fn mind_is_asking(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(asking.contains("(0..messages.row_count())") && asking.contains("lane::mind_is_asking_in(&rows, question_card_open, said)"));
    assert!(asking.contains("r.is_streaming"));
}

#[test]
fn a_failure_is_said_in_the_lanes_own_words_and_the_detail_goes_to_the_log() {
    let code = code();
    let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
    assert!(doer.contains("tracing::warn!(app = step.app, action = step.action, kind = yantrik_ipc_transport::service_kind(&detail.to_string()), \"plain command step failed\")"), "the kind of the detail is logged, not its words");
    // `lane::run` turns a failure into the lane's sentence; nothing here shows what an app answered.
    assert!(!code.contains("Not done") && !code.contains("Not undone"));
    let wire = code.split_once("pub fn wire(").unwrap().1;
    assert!(wire.contains("yantrik_say::failure::plain(step, &why)"), "an undo that fails says so in the same words");
}

#[test]
fn added_is_said_only_when_notes_says_it_is_saved() {
    let code = code();
    let app = code.split_once("fn app(&self").unwrap().1.split_once("fn shell(&self").unwrap().0;
    let saved = app.find("lane::saved(step, &v)").expect("the append's answer is read");
    let accepted = app.find("Ok(v) if v[\"accepted\"].as_bool().unwrap_or(true) => Ok(v)").expect("and then it is accepted");
    assert!(saved < accepted && app.contains("failure::NOT_SAVED"));
}

/// The note a mind writes into stays open: its plan goes to the queue before the worker claims the sentence.
#[test]
fn no_note_is_opened_under_a_mind_or_a_card() {
    let code = code();
    let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
    let held = work.find("!plan.may_run_beside_a_mind() && (talk.mind_works || crate::card_watch::hold_windows(\"open_note\").is_err())").expect("asked");
    assert!(held < work.find("lane::run(&plan").unwrap());
    assert!(code.contains("r.role == \"assistant\" && r.streaming"));
}

#[test]
fn nothing_is_written_before_the_persons_own_press_on_the_line_and_no_one_else_can_press_it() {
    let code = code();
    // Showing it runs nothing: the offer arm of the worker only sends the line to the UI thread.
    let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
    let offer = work.split_once("Verdict::Confirm(").unwrap().1.split_once("Verdict::Do(").unwrap().0;
    assert!(!offer.contains("lane::run") && !offer.contains("ShellDoer") && offer.contains("Msg::Offer"));
    let show = code.split_once("fn show_offer(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(!show.contains("lane::run") && !show.contains("ShellDoer"));
    // The steps of an offer are run in `add` alone, after the crate's `Pending` has let the press through.
    let add = code.split_once("fn add(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(add.contains("p.borrow_mut().add(press, rows, Instant::now())") && add.contains("let Ok(offer) = got else { return };"));
    assert!(add.find("let Ok(offer) = got").unwrap() < add.find("lane::run(&plan").unwrap());
    assert_eq!(code.matches("lane::run(&plan").count(), 2, "the worker's own plans, and Add");
    // `add` is private and has two ways in, both the person's: the line's button and Enter on an empty composer.
    // Nothing here makes `Press::Outside`, the press the crate refuses.
    assert!(!code.contains("pub fn add(") && !code.contains("pub fn ask_the_mind("));
    assert_eq!(code.matches("add(&weak, Press::").count(), 2);
    assert!(code.contains("ui.on_say_add(move || add(&weak, Press::Button))"));
    assert!(code.contains("ui.on_say_add_enter(move || add(&weak, Press::Enter { composer_empty: true }))"));
    assert!(!code.contains("Press::Outside"));
    // A mind's stream cannot put the buttons on its own bubble.
    assert!(include_str!("streaming.rs").contains("r == crate::say_lane::CONFIRM_LINK"));
}

#[test]
fn a_line_shown_first_is_put_away_by_a_new_message_a_lock_private_mode_and_five_minutes() {
    let code = code();
    let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(take.contains("put_away(ui_weak)"), "a new message");
    let watch = code.split_once("fn watch(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(watch.contains("session_lock::lock_asked_or_up()") && watch.contains("private_mode::changes()") && watch.contains(".expire(Instant::now())"));
    // Pressing looks first, so a line a lock or Private mode should have put away is gone before it is used.
    for press in ["fn add(", "fn ask_the_mind("] {
        let body = code.split_once(press).unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(body.contains("if !watch(ui_weak)"), "{press}");
    }
    // "Ask the Mind instead" writes nothing and sends no step.
    let ask = code.split_once("fn ask_the_mind(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(!ask.contains("lane::run") && !ask.contains("ShellDoer"));
}

#[test]
fn enter_is_a_press_only_when_let_go_and_never_a_held_key_and_add_does_not_open_calendar() {
    let code = code();
    // The key's release reaches `Pending`, which holds the time rule (`confirm::ENTER_AFTER`, tested in the crate).
    assert!(code.contains("ui.on_say_enter_released(move || PENDING.with(|p| p.borrow_mut().enter_released(Instant::now())))"));
    // An Enter that is not meant leaves the line and its buttons.
    let add = code.split_once("fn add(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(add.contains("confirm::Refused::EnterTooSoon"));
    // A held key's repeats and the release are the field's to say; the Slint side is held to it here.
    let field = include_str!("../../yantrik-ui-kit/slint/composer_field.slint");
    assert!(field.contains("event.repeat"), "a repeated Enter is not an Enter");
    assert!(field.contains("key-released") && field.contains("enter-released()"));
    // A new chat puts the line away, and Private mode's changes are counted.
    assert!(include_str!("wire/chat.rs").contains("crate::say_lane::put_away("));
    // Calendar is started with no window for Add, never opened.
    let app = code.split_once("fn app(&self").unwrap().1.split_once("\n    }\n").unwrap().0;
    assert!(app.contains("step.app == \"calendar\"") && app.contains("app_start::ensure(step.app, true)"));
    // What Undo compares is the event read back from the service, and a missing one is said so.
    assert!(code.contains("confirm::read_back(&made, &stored)") && code.contains("confirm::ALREADY_GONE"));
}

/// #1987 round 2: the answer to a question is open for "Ask the Mind instead" alone, by the reminder line's road, and the world
/// is told what only the shell knows.
#[test]
fn an_answer_can_be_asked_of_the_mind_instead_and_the_world_knows_what_the_conversation_was() {
    let code = code();
    assert!(code.contains("asked: a_mind_can_think().then(|| own_words.to_string())"), "a reading carries the person's words, where there is a mind to ask");
    assert!(code.contains("steps: Vec::new(), done: String::new()"), "an answer has no step to add");
    assert!(include_str!("streaming.rs").contains("r == crate::say_lane::ASKED_LINK"), "a mind's stream cannot set it");
    assert!(include_str!("../../yantrik-ui-slint/ui/components/chat_message.slint").contains("root.data.run == \"say:asked\""));
    let world = code.split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
    // Events are at hand only if the service is up already: a title is never worth starting it for.
    let hand = world.split_once("fn events_at_hand(").unwrap().1.split_once("\n    }\n").unwrap().0;
    assert!(hand.contains("service::is_up(\"calendar\")") && !hand.contains("ServiceCalendar"));
    assert!(world.contains("method::GAPS") && world.contains("fn mind_has_spoken(") && world.contains("fn volume_line_before("));
    // "turn it up" is the volume only straight after a volume line of this lane.
    // ... of this conversation: the row and the words are kept (round 3), and New chat forgets them.
    assert!(code.contains("lane::volume_line_is_last(k.borrow().as_ref(), &rows)") && !code.contains("VOLUME_ROW"));
    assert!(code.contains("KeptLine { row, text: text.to_string() }"));
    assert!(include_str!("wire/chat.rs").contains("crate::say_lane::forget_volume_line()"), "New chat forgets the kept line");
}

/// #1987 round 3: "yes", "nothing" and "next" over Google's calendar need days a pull covered; a slow calendar is no title;
/// "Ask the Mind instead" sends the words alone.
#[test]
fn google_days_a_slow_calendar_and_what_was_picked_after_the_answer() {
    let code = code();
    let world = code.split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
    let pulled_days = world.split_once("fn days_pulled(").unwrap().1.split_once("\n    }\n").unwrap().0;
    assert!(pulled_days.contains("pulled::days_read(pulled::path().as_deref(), from, to, now)"));
    // Only "there is no account" says every day is read; not knowing is as good as an account.
    assert!(pulled_days.contains("!google_is_set_up()"));
    let asked = code.split_once("fn google_is_set_up(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(asked.contains("from_yaml(path)") && asked.contains("Err(_) => true") && asked.contains("return true"), "read when asked, and not knowing is an account");
    let hand = world.split_once("fn events_at_hand(").unwrap().1.split_once("\n    }\n").unwrap().0;
    assert!(hand.contains("budget::within(budget::AT_HAND, || yantrik_app_runtime::service::is_up(\"calendar\").then(calendar_events).flatten())"), "the connection check is inside the 50 ms too");
    let main = include_str!("main.rs");
    assert!(main.contains("say_lane::config_is_at("), "the shell tells the lane where its config is");
    let ask = code.split_once("fn ask_the_mind(").unwrap().1.split_once("\n}\n").unwrap().0;
    let aside = ask.find("crate::picker::set_files_aside()").expect("files picked since are set aside");
    assert!(aside < ask.find("invoke_send_message").unwrap(), "before the send");
    // Afterwards the files are back and the chips are drawn from them again; queued words stay bare.
    let back = ask.find("drop(aside);").expect("the files are put back");
    assert!(back > ask.find("invoke_send_message").unwrap() && ask[back..].contains("crate::picker::files_sent(ui_weak)"));
    assert!(ask.contains("BARE.with(|b| b.set(true))") && include_str!("wire/lens_queue.rs").contains("crate::say_lane::sending_bare()"));
}

#[test]
fn the_shells_world_has_the_machines_own_zone_and_not_the_defaults() {
    let world = code().split_once("impl World for ShellWorld").unwrap().1.split_once("\n}\n").unwrap().0.to_string();
    assert!(world.contains("fn zone(&self") && world.contains("clock::zone_in(&Local, at)"));
    assert!(world.contains("fn after(&self") && world.contains("clock::after_in(&Local, from, minutes)"));
}

#[test]
fn the_undo_of_an_entry_deletes_only_the_unchanged_event_that_was_made() {
    let code = code();
    let delete = code.split_once("fn delete_made(").unwrap().1.split_once("\n    }\n").unwrap().0;
    assert!(delete.contains("confirm::check_undo(&step.args, stored.as_ref())"));
    assert_eq!(code.matches(".delete(").count(), 1, "one delete, in that function");
    assert!(delete.contains("confirm::UndoCheck::Changed => Err(confirm::CHANGED_SINCE.to_string())"));
}

#[test]
fn speech_is_read_in_the_typed_shape_and_answered_aloud_only_by_the_crates_rules() {
    let code = code();
    let take = code.split_once("pub fn take(").unwrap().1.split_once("\n}\n").unwrap().0;
    let reads = take.find("lane::reads(origin, text)").expect("what the lane reads is the crate's to say");
    let could = take.find("lane::could_be(&read_as").expect("the shape is asked of what is read, not of the raw transcript");
    assert!(take.find("lane::may_ask(&source, text)").unwrap() < reads && reads < could);
    assert!(take.contains("streaming::person_said(ui_weak, text)"), "the person's own words are shown as they were said");
    // Said aloud: one door, the crate's rules, never in Private mode, never on a locked screen.
    assert_eq!(code.matches("crate::aloud_shell::say_line(").count(), 1);
    let aloud = code.split_once("fn aloud(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(aloud.contains("heard::aloud(said, screen)"));
    assert!(aloud.contains("private_mode::is_on()") && aloud.contains("session_lock::lock_asked_or_up()"));
    assert!(aloud.contains("shared_or_recorded: true"), "the shell has no signal that nothing is shared, so it never says so");
    // Only a press of the key is answered aloud, and each time through `by_voice`.
    let work = code.split_once("fn work(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(work.contains("let by_voice = matches!(origin, Origin::Pressed(_));"));
    assert_eq!(work.matches("aloud(&heard::").count(), 3);
    for call in work.match_indices("aloud(&heard::").map(|(i, _)| i) {
        let before = &work[..call];
        let guard = before.rfind("if by_voice").expect("every spoken answer sits under `if by_voice`");
        assert!(call - guard < 600, "the guard is the one above this call");
    }
    assert!(work.contains("lane::spoken_plan(plan, own_words)"), "an added line says what was heard");
}
