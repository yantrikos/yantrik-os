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
