use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::fake::{desk, until};
use crate::queue::Quiet;
use crate::turn::Origin;
use crate::{ON_THE_SCREEN, THE_REST};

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
fn a_long_answer_is_cut_after_three_sentences_and_forty_words() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    // Three short sentences are not yet forty words: the cut comes at the sentence where both are reached.
    let long = "word ".repeat(20);
    t.push(&format!("One. Two. Three. {long}ends. {long}ends. Six. Seven."));
    t.finish();
    let said = said_all(&voice, &aloud);
    assert_eq!(said.len(), 6, "{said:?}");
    assert_eq!(said.last().unwrap(), THE_REST);
    assert!(said[3].ends_with("ends.") && !said.contains(&"Seven.".to_string()));
}

#[test]
fn a_short_answer_says_no_more_than_it_has() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("One. Two. Three. Four.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), ["One.", "Two.", "Three.", "Four."], "under forty words, all of it");
}

#[test]
fn a_turn_that_read_mail_says_only_that_it_is_on_the_screen() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("Your first mail is from Priya. ");
    t.note_read("email.search");
    t.push("It says the code is 482913. Your card number is 4111.");
    t.finish();
    assert_eq!(said_all(&voice, &aloud), [ON_THE_SCREEN]);
    assert!(!voice.made.lock().unwrap().iter().any(|s| s.contains("482913") || s.contains("4111")));
}

#[test]
fn a_mark_on_the_turn_before_its_first_word_keeps_every_word_off_the_speaker() {
    let (aloud, voice, _) = desk();
    for mark in ["email.read", "vault.get", "browser.password_fill", "card.details"] {
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.note_read("os_describe");
        t.note_read(mark);
        t.push("Here you go. All done.");
        t.finish();
        assert_eq!(said_all(&voice, &aloud), [ON_THE_SCREEN], "{mark}");
        voice.said.lock().unwrap().clear();
    }
}

#[test]
fn reads_that_hold_no_private_state_do_not_silence_the_answer() {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.note_read("os_describe");
    t.note_read("calendar.today");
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
    for why in [Quiet::VoiceKey, Quiet::Esc, Quiet::Stop, Quiet::Speaker, Quiet::NewChat, Quiet::Lock, Quiet::Private, Quiet::ChatClosed] {
        let (aloud, voice, _) = desk();
        voice.hold.store(true, Ordering::SeqCst);
        let mut t = aloud.begin_turn(Origin::Spoken);
        t.push("First sentence here. Second one now. ");
        assert!(until(|| !voice.began.lock().unwrap().is_empty()));
        aloud.quiet(why);
        voice.hold.store(false, Ordering::SeqCst);
        t.push("A third that comes late. ");
        t.finish();
        std::thread::sleep(Duration::from_millis(40));
        assert!(voice.said.lock().unwrap().is_empty(), "{why:?}: {:?}", voice.said.lock().unwrap());
        assert_eq!(voice.began.lock().unwrap().len(), 1, "{why:?}");
        assert!(!aloud.speaking());
        assert!(!t.is_read_aloud());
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
    assert!(!t.is_read_aloud(), "unlocking does not resume the answer");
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
    assert_eq!(aloud.last_quiet(), Some(Quiet::NewMessage));
}

#[test]
fn after_stop_the_queue_is_empty_and_a_new_turn_speaks_again() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("One. Two. Three. Four.");
    assert!(until(|| aloud.waiting() > 0));
    aloud.quiet(Quiet::Stop);
    assert_eq!(aloud.waiting(), 0);
    voice.hold.store(false, Ordering::SeqCst);
    let mut again = aloud.begin_turn(Origin::Spoken);
    again.push("Back again.");
    again.finish();
    assert_eq!(said_all(&voice, &aloud), ["Back again."]);
}
