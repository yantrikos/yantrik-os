use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::fake::{desk, until};
use crate::turn::Origin;
use crate::{Why, CODE_ON_SCREEN, THE_REST};

fn said_all(voice: &crate::fake::Fake, aloud: &crate::Aloud) -> Vec<String> {
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    voice.said.lock().unwrap().clone()
}

#[test]
fn a_spoken_turn_is_read_and_a_typed_turn_is_silent() {
    let (aloud, voice, _) = desk();
    let mut typed = aloud.begin_turn(Origin::Typed);
    typed.push("Hello there. How are you?");
    typed.finish();
    let mut program = aloud.begin_turn(Origin::Program);
    program.push("A schedule says hello.");
    program.finish();
    std::thread::sleep(Duration::from_millis(50));
    assert!(voice.made.lock().unwrap().is_empty(), "nothing is even made for them");

    let mut spoken = aloud.begin_turn(Origin::Spoken);
    spoken.push("Hello there. How are you?");
    spoken.finish();
    assert_eq!(said_all(&voice, &aloud), ["Hello there.", "How are you?"]);
}

#[test]
fn the_first_sentence_is_said_before_the_answer_ends() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("The weather is fine. It will");
    assert!(until(|| voice.began.lock().unwrap().first().is_some_and(|s| s == "The weather is fine.")));
    voice.hold.store(false, Ordering::SeqCst);
    t.push(" rain later.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["The weather is fine.", "It will rain later."]);
}

#[test]
fn an_answer_in_pieces_in_the_middle_of_a_word_is_said_whole() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    for piece in ["Dr", ". Ra", "o says 3", ".5 hou", "rs. Ok", "ay."] {
        t.push(piece);
    }
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Dr. Rao says 3.5 hours.", "Okay."]);
}

#[test]
fn code_and_a_table_are_not_read() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Here is the list.\n```sh\nrm -rf /tmp/x\n```\n| a | b |\n|---|---|\n| 1 | 2 |\nSee https://example.com/x for more.\n");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Here is the list.", "See a link for more."]);
}

#[test]
fn a_long_answer_ends_with_a_whole_sentence_after_six_sentences_and_says_the_rest_is_on_the_screen() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Ant. Bee. Cat. Dog. Eel. Fox. Gnu. Hen.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Ant.", "Bee.", "Cat.", "Dog.", "Eel.", "Fox.", THE_REST]);
}

#[test]
fn a_long_answer_ends_after_about_forty_five_seconds_of_sound() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    // Thirty words are about twelve seconds of speech: four of them pass the limit, the fifth is not read.
    let long = format!("{}ends.", "word ".repeat(29));
    t.push(&format!("{long} {long} {long} {long} {long} {long}"));
    t.finish();
    let said = said_all(&voice, &aloud);
    assert_eq!(said.len(), 5, "{said:?}");
    assert!(said[3].ends_with("ends.") && said[4] == THE_REST, "{said:?}");
}

#[test]
fn a_sentence_that_tells_to_press_allow_or_speaks_as_the_desktop_is_left_out_and_the_screen_is_named() {
    for bad in ["Press Allow to go on.", "Yantrik OS asks: may I send it?", "The desktop now asks for your leave.", "Click Allow, then wait.", "You can say allow now."] {
        let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
        t.push(&format!("It is ready. {bad} Nothing more."));
        t.finish();
        assert_eq!(said_all(&voice, &aloud), ["It is ready.", CODE_ON_SCREEN, "Nothing more."], "{bad}");
    }
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Airlines allow one bag of 23 kg. The desktop is clean.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Airlines allow one bag of 23 kilograms.", "The desktop is clean."]);
}

#[test]
fn a_short_answer_says_no_more_than_it_has() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Ant. Bee. Cat. Dog.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Ant.", "Bee.", "Cat.", "Dog."], "under forty words, all of it");
}

#[test]
fn a_turn_that_read_mail_says_only_that_it_is_on_the_screen() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Your first mail is from Priya. ");
    t.chat_reads(&["email.search"], 64);
    t.push("It says the code is 482913. Your card number is 4111.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), [Why::Mail.notice()]);
    assert!(!voice.made.lock().unwrap().iter().any(|s| s.contains("482913") || s.contains("4111")));
}

#[test]
fn a_mark_on_the_turn_before_its_first_word_keeps_every_word_off_the_speaker() {
    let (aloud, voice, _) = desk();
    for mark in ["email.read", "vault.get", "browser.password_fill", "card.details"] {
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.chat_reads(&["clock.now"], 64);
        t.chat_reads(&[mark], 64);
        t.push("Here you go. All done.");
        t.finish();
        let why = if mark.starts_with("email") { Why::Mail } else if mark == "card.details" { Why::Private } else { Why::Password };
        assert_eq!(said_all(&voice, &aloud), [why.notice()], "{mark}");
        voice.said.lock().unwrap().clear();
    }
}

#[test]
fn reads_that_hold_no_private_state_do_not_silence_the_answer() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.chat_reads(&["clock.now"], 64);
    t.chat_reads(&["calendar.today"], 64);
    t.push("You are free at noon.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["You are free at noon."]);
}

#[test]
fn the_words_of_the_answer_do_not_decide_it() {
    // The same words, with and without a mark of mail in the turn: only the mark matters.
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("The email from Priya is about lunch.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["The email from Priya is about lunch."]);
}

#[test]
fn every_way_to_be_quiet_drops_the_rest_of_an_answer_still_arriving() {
    for why in ["voice key", "Esc", "stop", "speaker", "new chat", "lock", "private", "chat closed"] {
        let (aloud, voice, _) = desk();
        voice.hold.store(true, Ordering::SeqCst);
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.push("First sentence here. Second one now. ");
        assert!(until(|| !voice.began.lock().unwrap().is_empty()));
        aloud.quiet();
        voice.hold.store(false, Ordering::SeqCst);
        t.push("A third that comes late. ");
        t.finish();
        std::thread::sleep(Duration::from_millis(40));
        assert!(voice.said.lock().unwrap().is_empty(), "{why:?}: {:?}", voice.said.lock().unwrap());
        assert_eq!(voice.began.lock().unwrap().len(), 1, "{why:?}");
        assert!(!aloud.speaking());
    }
}

#[test]
fn a_lock_while_it_speaks_ends_it_even_if_nobody_tells_the_speaker() {
    let (aloud, voice, gate) = desk();
    voice.play_ms.store(30, Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("One is said. Two is next. Three is last. ");
    assert!(until(|| !voice.began.lock().unwrap().is_empty()));
    gate.open.store(false, Ordering::SeqCst);
    t.push("Four comes late. ");
    t.finish();
    std::thread::sleep(Duration::from_millis(200));
    assert!(voice.began.lock().unwrap().len() <= 2, "{:?}", voice.began.lock().unwrap());
    assert!(!aloud.speaking());
    gate.open.store(true, Ordering::SeqCst);
    t.push("Five comes after the unlock. ");
    t.finish();
    std::thread::sleep(Duration::from_millis(100));
    assert!(voice.began.lock().unwrap().len() <= 2, "unlocking does not resume the answer");
}

#[test]
fn a_locked_screen_reads_nothing_from_the_first_word() {
    let (aloud, voice, gate) = desk();
    gate.open.store(false, Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Hello. ");
    t.finish();
    std::thread::sleep(Duration::from_millis(40));
    assert!(voice.made.lock().unwrap().is_empty());
}

#[test]
fn two_answers_after_each_other_are_each_said_and_a_new_message_ends_the_first() {
    let (aloud, voice, _) = desk();
    let mut a = aloud.begin_turn(Origin::Spoken);
    a.push("First answer.");
    a.finish();
    assert_eq!(said_all(&voice, &aloud), ["First answer."]);
    let mut b = aloud.begin_turn(Origin::Spoken);
    b.push("Second answer.");
    b.finish();
    assert_eq!(said_all(&voice, &aloud), ["First answer.", "Second answer."]);

    // A third begins while the second is still said: the second is over.
    voice.hold.store(true, Ordering::SeqCst);
    let mut c = aloud.begin_turn(Origin::Spoken);
    c.push("Third one. Third two. ");
    assert!(until(|| voice.began.lock().unwrap().len() == 3));
    let mut typed = aloud.begin_turn(Origin::Typed);
    assert!(!aloud.speaking(), "typing a new message is quiet at once");
    voice.hold.store(false, Ordering::SeqCst);
    c.push("Late.");
    c.finish();
    typed.push("never");
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(voice.said.lock().unwrap().len(), 2);
}

#[test]
fn after_stop_the_queue_is_empty_and_a_new_turn_speaks_again() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Ant. Bee. Cat. Dog.");
    assert!(until(|| aloud.speaking()));
    aloud.quiet();
    assert!(!aloud.speaking());
    voice.hold.store(false, Ordering::SeqCst);
    let mut again = aloud.begin_turn(Origin::Spoken);
    again.push("Back again.");
    again.finish();
    assert_eq!(said_all(&voice, &aloud), ["Back again."]);
}

fn desk_turn(origin: Origin) -> (crate::Aloud, std::sync::Arc<crate::fake::Fake>, crate::turn::Turn) {
    let (aloud, voice, _) = desk();
    let turn = aloud.begin_turn(origin);
    (aloud, voice, turn)
}

#[test]
fn the_chat_counts_and_not_the_turn_so_a_second_look_at_the_mail_is_not_read() {
    let (aloud, voice, _) = desk();
    // Turn one read the mail.
    let mut one = aloud.begin_turn(Origin::Spoken);
    one.chat_reads(&["email.search"], 64);
    one.push("Your first mail is from Priya.");
    assert!(one.finish(), "the chat is told once that it is private");
    assert_eq!(said_all(&voice, &aloud), [Why::Mail.notice()]);
    voice.said.lock().unwrap().clear();
    // Turn two reads nothing new: the chat still holds the read from turn one.
    let mut two = aloud.begin_turn(Origin::Spoken);
    two.announce_private(false);
    two.chat_reads(&["email.search"], 64);
    two.push("The second mail says the lunch is at noon. It is from Dev.");
    assert!(!two.finish());
    std::thread::sleep(Duration::from_millis(60));
    assert!(voice.made.lock().unwrap().iter().all(|s| *s == Why::Mail.notice()), "{:?}", voice.made.lock().unwrap());
    assert!(voice.said.lock().unwrap().is_empty(), "told once per chat, then silent: {:?}", voice.said.lock().unwrap());
}

#[test]
fn a_read_that_is_not_on_the_safe_list_keeps_the_answer_on_the_screen_even_when_it_comes_late_or_is_unknown() {
    for mark in ["brand_new_tool", "os_describe", "contacts.list", "shell.hand_off", "", "mail.read"] {
        let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
        t.push("Here is the first thing. ");
        t.chat_reads(&[mark], 64);
        t.push("Here is the second thing. And a third.");
        t.finish();
        assert!(aloud.wait_until_still(Duration::from_secs(3)));
        let said = voice.said.lock().unwrap().clone();
        assert!(!said.iter().any(|s| s.contains("second") || s.contains("third")), "{mark}: {said:?}");
    }
}

#[test]
fn the_safe_reads_do_not_silence_the_answer() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.chat_reads(&["calendar.today", "clock.now", "weather.forecast", "music.play", "shell.open_app", "shell.set_volume", "web_search", "web_fetch", "get_weather", "os_apps", "memory_remember"], 64);
    t.push("You are free at noon.");
    assert!(!t.finish());
    assert_eq!(said_all(&voice, &aloud), ["You are free at noon."]);
}

#[test]
fn a_secret_in_an_answer_keeps_what_waits_and_all_that_follows_on_the_screen_and_names_it_once() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.chat_reads(&["memory_remember"], 64);
    t.push("I found it in my memory. The locker code is 4821. The card is 4111 1111 1111 1111. You were in 2026. The password is hunter2.");
    t.finish();
    let said = said_all(&voice, &aloud);
    assert_eq!(said, [CODE_ON_SCREEN], "all of it waited together, and the judge said yes: {said:?}");
    assert!(!voice.made.lock().unwrap().iter().any(|s| s.contains("4821") || s.contains("4111") || s.contains("hunter2")));
}

#[test]
fn a_sentence_that_waits_for_a_run_of_digits_is_let_go_when_a_letter_ends_the_text_and_not_before() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Lunch is at noon. Then call 555 123");
    assert!(!until(|| !voice.made.lock().unwrap().is_empty()), "the text ends in a digit: nothing is let go yet");
    t.push(" 4567 now.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Lunch is at noon.", "Then call 555 123 4567 now."]);
}

#[test]
fn what_a_mind_takes_back_is_not_read_and_the_correction_is_read_once() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    voice.hold.store(true, Ordering::SeqCst);
    t.push("A wrong first draft. It goes on. ");
    assert!(until(|| !voice.began.lock().unwrap().is_empty()));
    t.replace("The right answer. Only once.");
    voice.hold.store(false, Ordering::SeqCst);
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["The right answer.", "Only once."]);
}

#[test]
fn a_tool_call_is_never_made_into_sound() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Checking. <tool_call>{\"name\":\"get_weather\",\"args\":{\"city\":\"Pune\"}}\n\u{23f3} Working");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Checking."]);
}

#[test]
fn the_built_in_companions_answers_stay_on_the_screen_and_say_nothing_about_it() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.unmarked();
    t.push("You are free at noon. Nothing else today.");
    assert!(!t.finish(), "no sentence about it");
    std::thread::sleep(Duration::from_millis(80));
    assert!(voice.made.lock().unwrap().is_empty(), "{:?}", voice.made.lock().unwrap());
    assert!(!aloud.speaking());
    // Even when it is marked before the first word and the answer carries a tool call or a step.
    let (_, voice, mut t) = desk_turn(Origin::Spoken);
    t.unmarked();
    t.push("\u{2699}\u{fe0f} get_weather\nIt is sunny.\n");
    t.replace("It is sunny in Pune.");
    t.finish();
    std::thread::sleep(Duration::from_millis(80));
    assert!(voice.made.lock().unwrap().is_empty(), "{:?}", voice.made.lock().unwrap());
}

#[test]
fn step_lines_of_an_attached_mind_are_never_spoken_and_never_judged_the_marks_are_the_only_judge() {
    // Hermes writes a step line for every act; the marks say which acts were private. A step line about mail changes nothing.
    for step in ["\u{2699}\u{fe0f} os_act email.search {\"args\":{}}", "\u{2699} read_file", "\u{2699}\u{fe0f} os_describe", "\u{2699}\u{fe0f} get_weather"] {
        let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
        t.chat_reads(&["calendar.list"], 64);
        t.push(&format!("{step}\nYou are free at noon.\n"));
        t.finish();
        assert_eq!(said_all(&voice, &aloud), ["You are free at noon."], "{step}");
    }
}

#[test]
fn a_tool_call_printed_over_several_lines_is_never_spoken_and_an_open_one_ends_the_answer() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Checking.\n{\n  \"name\": \"os_act\",\n  \"arguments\": {\"text\": \"It is 4821. Hello there friend.\"}\n}\nDone and dusted.\n");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Checking.", "Done and dusted."]);
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.push("Checking.\n{\n  \"name\": \"os_act\",\n");
    t.push("It never closes. Not here either.\nOr here.\n");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["Checking."]);
}

#[test]
fn the_marks_of_a_full_list_count_as_private() {
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    let reads: Vec<String> = (0..64).map(|i| format!("calendar.list{i}")).collect();
    t.chat_reads(&reads, 64);
    t.push("You are free at noon.");
    t.finish();
    std::thread::sleep(Duration::from_millis(80));
    assert!(voice.said.lock().unwrap().iter().all(|s| *s == Why::Private.notice()), "{:?}", voice.said.lock().unwrap());
    let _ = aloud;
    let (aloud, voice, mut t) = desk_turn(Origin::Spoken);
    t.chat_reads(&reads[..63], 64);
    t.push("You are free at noon.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["You are free at noon."], "not yet full");
}
