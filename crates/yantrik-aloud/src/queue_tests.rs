use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::fake::{desk, until};
use crate::queue::Quiet;

fn queue(aloud: &crate::Aloud, sentences: &[&str]) {
    let epoch = aloud.begin_for_test();
    for s in sentences {
        assert!(aloud.enqueue(epoch, s.to_string()));
    }
}

#[test]
fn sentences_are_said_in_order_one_at_a_time() {
    let (aloud, voice, _) = desk();
    voice.play_ms.store(10, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two.", "Three."]);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["One.", "Two.", "Three."]);
    assert!(!voice.overlap.load(Ordering::SeqCst), "never two voices at once");
}

#[test]
fn the_next_sentence_is_made_while_one_is_said() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two.", "Three."]);
    assert!(until(|| voice.made.lock().unwrap().len() >= 2), "Two is made while One is said");
    assert_eq!(voice.began.lock().unwrap().len(), 1);
    assert!(voice.said.lock().unwrap().is_empty());
    voice.hold.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
}

#[test]
fn every_way_to_be_quiet_ends_it_at_once_in_the_middle_of_a_sentence() {
    for why in [Quiet::VoiceKey, Quiet::Esc, Quiet::NewMessage, Quiet::Stop, Quiet::Speaker, Quiet::NewChat, Quiet::Lock, Quiet::Private, Quiet::ChatClosed] {
        let (aloud, voice, _) = desk();
        voice.hold.store(true, Ordering::SeqCst);
        queue(&aloud, &["One.", "Two.", "Three."]);
        assert!(until(|| voice.began.lock().unwrap().len() == 1));
        let at = Instant::now();
        aloud.quiet(why);
        assert!(!aloud.speaking(), "{why:?}: the microphone may listen at once");
        assert!(until(|| voice.playing_now.load(Ordering::SeqCst) == 0), "{why:?}");
        assert!(at.elapsed() < Duration::from_millis(300), "{why:?}: {:?}", at.elapsed());
        voice.hold.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(40));
        assert!(voice.said.lock().unwrap().is_empty(), "{why:?}: what was not said is dropped, not caught up");
        assert_eq!(voice.began.lock().unwrap().len(), 1, "{why:?}: nothing after it began");
        assert_eq!(aloud.waiting(), 0);
        assert_eq!(aloud.last_quiet(), Some(why));
    }
}

#[test]
fn quiet_between_two_sentences_drops_the_next_even_if_it_is_made() {
    let (aloud, voice, _) = desk();
    voice.play_ms.store(30, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two.", "Three."]);
    assert!(until(|| voice.said.lock().unwrap().len() == 1));
    aloud.quiet(Quiet::Esc);
    std::thread::sleep(Duration::from_millis(120));
    assert!(!voice.said.lock().unwrap().contains(&"Three.".to_string()));
    assert!(voice.began.lock().unwrap().len() <= 2);
    assert!(!aloud.speaking());
    assert_eq!(aloud.waiting(), 0, "the queue after Stop is empty");
}

#[test]
fn a_sentence_made_after_quiet_is_never_said() {
    let (aloud, voice, _) = desk();
    voice.make_ms.store(80, Ordering::SeqCst);
    queue(&aloud, &["Slow."]);
    std::thread::sleep(Duration::from_millis(20));
    aloud.quiet(Quiet::Stop);
    assert!(!aloud.speaking(), "work for a turn that was silenced does not count");
    std::thread::sleep(Duration::from_millis(200));
    assert!(voice.began.lock().unwrap().is_empty());
}

#[test]
fn a_closed_gate_says_nothing_and_ends_what_is_said() {
    let (aloud, voice, gate) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two."]);
    assert!(until(|| voice.began.lock().unwrap().len() == 1));
    gate.open.store(false, Ordering::SeqCst);
    let epoch = aloud.begin_for_test();
    assert!(!aloud.enqueue(epoch, "Three.".into()), "a locked screen queues nothing");
    voice.hold.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert!(voice.said.lock().unwrap().is_empty());
}

#[test]
fn enqueue_is_the_one_way_in_and_refuses_what_tells_the_person_to_press_or_say_allow_or_speaks_as_the_desktop() {
    let (aloud, voice, _) = desk();
    let epoch = aloud.begin_for_test();
    for refused in [
        "Press Allow to go on.", "Say allow to continue.", "Allow", "allow.", "You can ALLOW it.", "The desktop asks for your leave.",
        "The desktop says you must press the button.", "Yantrik asks whether it may open the file.",
    ] {
        assert!(!aloud.enqueue(epoch, refused.to_string()), "{refused}");
    }
    for fine in ["The desktop is clean.", "Choose a folder.", "I allowed nothing.", "That will do."] {
        assert!(aloud.enqueue(epoch, fine.to_string()), "{fine}");
    }
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["The desktop is clean.", "Choose a folder.", "I allowed nothing.", "That will do."]);
}

#[test]
fn a_running_sentence_asks_the_gate_and_stops_within_two_hundred_milliseconds() {
    let (aloud, voice, gate) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two."]);
    assert!(until(|| voice.playing_now.load(Ordering::SeqCst) == 1));
    let at = Instant::now();
    gate.open.store(false, Ordering::SeqCst);
    assert!(until(|| voice.playing_now.load(Ordering::SeqCst) == 0), "the sentence goes on after the gate shut");
    assert!(at.elapsed() < Duration::from_millis(200), "{:?}", at.elapsed());
    voice.hold.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    assert!(voice.said.lock().unwrap().is_empty());
    assert_eq!(voice.began.lock().unwrap().len(), 1, "nothing after it");
    assert_eq!(aloud.waiting(), 0);
}

#[test]
fn an_old_turn_cannot_queue_after_a_new_one_began() {
    let (aloud, voice, _) = desk();
    let old = aloud.begin_for_test();
    let _new = aloud.begin_for_test();
    assert!(!aloud.enqueue(old, "Late.".into()));
    std::thread::sleep(Duration::from_millis(30));
    assert!(voice.began.lock().unwrap().is_empty());
}

#[test]
fn the_short_line_of_a_plain_command_waits_its_turn_behind_the_answer_and_never_overlaps_it() {
    let (aloud, voice, _) = desk();
    voice.play_ms.store(20, Ordering::SeqCst);
    queue(&aloud, &["The answer, first.", "The answer, second."]);
    assert!(until(|| !voice.began.lock().unwrap().is_empty()));
    assert!(aloud.line("Volume is at 40 percent."));
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["The answer, first.", "The answer, second.", "Volume is at 40 percent."]);
    assert!(!voice.overlap.load(Ordering::SeqCst), "two voices never overlap");
}

#[test]
fn a_line_is_refused_on_a_locked_screen_and_never_says_allow() {
    let (aloud, voice, gate) = desk();
    assert!(!aloud.line("Press Allow to go on."));
    assert!(!aloud.line("  "));
    gate.open.store(false, Ordering::SeqCst);
    assert!(!aloud.line("Volume is at 40 percent."));
    std::thread::sleep(Duration::from_millis(40));
    assert!(voice.made.lock().unwrap().is_empty());
}

#[test]
fn quiet_ends_the_voices_program_while_the_sentence_is_still_being_made() {
    let (aloud, voice, _) = desk();
    voice.make_ms.store(120, Ordering::SeqCst);
    queue(&aloud, &["A sentence that takes a while."]);
    assert!(until(|| aloud.speaking()));
    std::thread::sleep(Duration::from_millis(20));
    let before = voice.stops.load(Ordering::SeqCst);
    aloud.quiet(Quiet::Stop);
    assert!(voice.stops.load(Ordering::SeqCst) > before, "the voice's program is told to stop at once, not when the sentence is made");
    assert!(!aloud.speaking(), "and the microphone may listen at once");
    std::thread::sleep(Duration::from_millis(200));
    assert!(voice.began.lock().unwrap().is_empty(), "what was being made is never played");
}

#[test]
fn the_sound_ends_with_the_speaker() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &["Long one."]);
    assert!(until(|| !voice.began.lock().unwrap().is_empty()));
    let stops = voice.stops.load(Ordering::SeqCst);
    drop(aloud);
    assert!(until(|| voice.stops.load(Ordering::SeqCst) > stops), "dropping the speaker (the shell ends) stops the sound");
}

#[test]
fn the_next_answer_never_waits_for_an_old_sentence_that_is_still_being_made() {
    let (aloud, voice, _) = desk();
    voice.ends_with_live.store(true, Ordering::SeqCst);
    voice.make_ms.store(2_000, Ordering::SeqCst);
    queue(&aloud, &["An old sentence that takes long."]);
    assert!(until(|| aloud.speaking()));
    std::thread::sleep(Duration::from_millis(30));
    // A new question: whatever was being made is over, and the next answer is made at once.
    let epoch = aloud.begin_for_test();
    voice.make_ms.store(0, Ordering::SeqCst);
    let at = Instant::now();
    assert!(aloud.enqueue(epoch, "The new answer.".to_string()));
    assert!(until(|| voice.said.lock().unwrap().len() == 1), "{:?}", voice.said.lock().unwrap());
    assert!(at.elapsed() < Duration::from_millis(400), "{:?}", at.elapsed());
    assert_eq!(*voice.said.lock().unwrap(), ["The new answer."]);
}

#[test]
fn while_the_microphone_is_open_no_answer_begins_and_it_begins_when_it_closes() {
    let (aloud, voice, gate) = desk();
    gate.mic.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two."]);
    std::thread::sleep(Duration::from_millis(120));
    assert!(voice.began.lock().unwrap().is_empty(), "{:?}", voice.began.lock().unwrap());
    assert!(aloud.speaking() && aloud.waiting() <= 2, "kept, not dropped");
    gate.mic.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["One.", "Two."]);
}

#[test]
fn what_waited_for_the_microphone_is_dropped_when_a_new_question_came() {
    let (aloud, voice, gate) = desk();
    gate.mic.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two."]);
    std::thread::sleep(Duration::from_millis(60));
    let epoch = aloud.begin_for_test();
    gate.mic.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(120));
    assert!(voice.began.lock().unwrap().is_empty(), "{:?}", voice.began.lock().unwrap());
    assert!(aloud.enqueue(epoch, "Three.".into()));
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["Three."]);
}

#[test]
fn the_speaker_sign_is_for_the_answer_that_is_read_and_not_for_a_notice_or_a_plain_commands_line() {
    use crate::turn::Origin;
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    // A private chat: only the notice is said.
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.chat_reads(&["email.search"], 64);
    t.push("Your first mail is from Priya.");
    t.finish();
    assert!(until(|| !voice.began.lock().unwrap().is_empty()));
    assert!(aloud.speaking());
    assert!(!aloud.speaking_answer(), "the notice is not the answer");
    aloud.quiet(Quiet::Stop);
    // A plain command's line.
    assert!(aloud.line("Volume is at 40 percent."));
    assert!(until(|| aloud.speaking()));
    assert!(!aloud.speaking_answer(), "a line is not an answer");
    aloud.quiet(Quiet::Stop);
    // An answer.
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("You are free at noon.");
    t.finish();
    assert!(until(|| aloud.speaking_answer()));
    aloud.quiet(Quiet::Stop);
    assert!(!aloud.speaking_answer());
}
