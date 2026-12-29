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
fn a_card_instruction_goes_first_and_is_never_allow() {
    let (aloud, voice, _) = desk();
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two.", "Three."]);
    assert!(until(|| voice.made.lock().unwrap().len() >= 2));
    assert!(aloud.instruction("Choose a folder."));
    assert!(!aloud.instruction("Allow"), "Allow is never spoken");
    assert!(!aloud.instruction("Say allow to continue."));
    voice.hold.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.said.lock().unwrap(), ["One.", "Choose a folder.", "Two.", "Three."]);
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
