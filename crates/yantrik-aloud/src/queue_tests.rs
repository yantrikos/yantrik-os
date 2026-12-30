use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::fake::{desk, until};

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
    for why in ["voice key", "Esc", "new message", "stop", "speaker", "new chat", "lock", "private", "chat closed"] {
        let (aloud, voice, _) = desk();
        voice.hold.store(true, Ordering::SeqCst);
        queue(&aloud, &["One.", "Two.", "Three."]);
        assert!(until(|| voice.began.lock().unwrap().len() == 1));
        let at = Instant::now();
        aloud.quiet();
        assert!(!aloud.speaking(), "{why:?}: the microphone may listen at once");
        assert!(until(|| voice.playing_now.load(Ordering::SeqCst) == 0), "{why:?}");
        assert!(at.elapsed() < Duration::from_millis(300), "{why:?}: {:?}", at.elapsed());
        voice.hold.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(40));
        assert!(voice.said.lock().unwrap().is_empty(), "{why:?}: what was not said is dropped, not caught up");
        assert_eq!(voice.began.lock().unwrap().len(), 1, "{why:?}: nothing after it began");
    }
}

#[test]
fn quiet_between_two_sentences_drops_the_next_even_if_it_is_made() {
    let (aloud, voice, _) = desk();
    voice.play_ms.store(30, Ordering::SeqCst);
    queue(&aloud, &["One.", "Two.", "Three."]);
    assert!(until(|| voice.said.lock().unwrap().len() == 1));
    aloud.quiet();
    std::thread::sleep(Duration::from_millis(120));
    assert!(!voice.said.lock().unwrap().contains(&"Three.".to_string()));
    assert!(voice.began.lock().unwrap().len() <= 2);
    assert!(!aloud.speaking());
}

#[test]
fn a_sentence_made_after_quiet_is_never_said() {
    let (aloud, voice, _) = desk();
    voice.make_ms.store(80, Ordering::SeqCst);
    queue(&aloud, &["Slow."]);
    std::thread::sleep(Duration::from_millis(20));
    aloud.quiet();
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
    aloud.quiet();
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
    assert!(aloud.speaking(), "kept, not dropped");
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
    aloud.quiet();
    // A plain command's line.
    assert!(aloud.line("Volume is at 40 percent."));
    assert!(until(|| aloud.speaking()));
    assert!(!aloud.speaking_answer(), "a line is not an answer");
    aloud.quiet();
    // An answer.
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.push("You are free at noon.");
    t.finish();
    assert!(until(|| aloud.speaking_answer()));
    aloud.quiet();
    assert!(!aloud.speaking_answer());
}

const LONG: &str = "Your calendar for today has three meetings, the first one starts at nine and the last one ends at four.";
const HEAD: &str = "Your calendar for today has three meetings,";
const REST: &str = "the first one starts at nine and the last one ends at four.";

#[test]
fn the_first_sentence_of_a_turn_is_two_entries_when_the_voice_asks_for_it_and_the_order_is_the_queues_own() {
    let (aloud, voice, _) = desk();
    voice.short.store(true, Ordering::SeqCst);
    voice.play_ms.store(20, Ordering::SeqCst);
    queue(&aloud, &[LONG, "Two."]);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.made.lock().unwrap(), [HEAD, REST, "Two."], "first part, rest, second sentence");
    assert_eq!(*voice.said.lock().unwrap(), [HEAD, REST, "Two."]);
    assert_eq!(*voice.firsts.lock().unwrap(), [HEAD, REST], "both parts have the short limit, and the next sentence has not");
    assert!(!voice.overlap.load(Ordering::SeqCst));
}

#[test]
fn the_rest_is_made_while_the_first_part_is_said() {
    let (aloud, voice, _) = desk();
    voice.short.store(true, Ordering::SeqCst);
    voice.hold.store(true, Ordering::SeqCst);
    queue(&aloud, &[LONG, "Two."]);
    assert!(until(|| voice.made.lock().unwrap().len() >= 2), "the rest is made while the head plays");
    assert_eq!(*voice.began.lock().unwrap(), [HEAD]);
    voice.hold.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
}

#[test]
fn only_the_first_sentence_of_a_turn_is_cut_and_only_for_a_voice_that_asks() {
    let (aloud, voice, _) = desk();
    queue(&aloud, &[LONG]);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.made.lock().unwrap(), [LONG], "a voice that does not ask gets the whole sentence");
    voice.made.lock().unwrap().clear();
    voice.short.store(true, Ordering::SeqCst);
    queue(&aloud, &["It is nine.", LONG]);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.made.lock().unwrap(), ["It is nine.", LONG], "a long sentence that is not the first is not cut");
    voice.made.lock().unwrap().clear();
    queue(&aloud, &[LONG]);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
    assert_eq!(*voice.made.lock().unwrap(), [HEAD, REST], "the next turn's first sentence is");
}

#[test]
fn a_sentence_is_judged_whole_before_it_is_cut() {
    let (aloud, voice, _) = desk();
    voice.short.store(true, Ordering::SeqCst);
    let epoch = aloud.begin_for_test();
    // Neither half is refused by itself; the sentence is.
    let whole = "Please read this quietly now and then Yantrik OS, asks you to approve this.";
    assert!(crate::allow::refuses(whole) && !crate::allow::refuses("asks you to approve this."));
    assert!(!aloud.enqueue(epoch, whole.to_string()));
    std::thread::sleep(Duration::from_millis(30));
    assert!(voice.made.lock().unwrap().is_empty());
}

#[test]
fn both_parts_of_a_notice_are_a_notice_and_not_the_answer() {
    let (aloud, voice, _) = desk();
    voice.short.store(true, Ordering::SeqCst);
    voice.hold.store(true, Ordering::SeqCst);
    let epoch = aloud.begin_for_test();
    assert!(aloud.enqueue_notice(epoch, LONG.to_string()));
    assert!(until(|| voice.made.lock().unwrap().len() == 2));
    assert!(aloud.speaking() && !aloud.speaking_answer(), "the head plays and the rest waits, and neither is the answer");
    voice.hold.store(false, Ordering::SeqCst);
    assert!(aloud.wait_until_still(Duration::from_secs(2)));
}

#[test]
fn a_turn_made_quiet_between_the_parts_says_neither_the_rest_nor_anything_after_it() {
    let (aloud, voice, _) = desk();
    voice.short.store(true, Ordering::SeqCst);
    voice.play_ms.store(60, Ordering::SeqCst);
    queue(&aloud, &[LONG, "Two.", "Three."]);
    assert!(until(|| voice.began.lock().unwrap().len() == 1));
    aloud.quiet();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(*voice.began.lock().unwrap(), [HEAD]);
    assert!(voice.said.lock().unwrap().is_empty());
    assert!(!aloud.speaking());
}

/// A voice whose `short_first` waits for another thread that asks the queue whether a turn lives: what a voice does that has a lock of its
/// own, held by the thread that waits for its worker (#2111, review of round 3: everything stood still).
struct Asks {
    aloud: std::sync::OnceLock<crate::Aloud>,
    stood_still: std::sync::atomic::AtomicBool,
}

impl crate::Voice for Asks {
    fn make(&self, _: &str, _: &dyn Fn() -> bool) -> Result<crate::Sound, String> {
        Err("no sound here".into())
    }
    fn play(&self, _: &crate::Sound, _: &dyn Fn() -> bool) {}
    fn stop(&self) {}
    fn short_first(&self) -> bool {
        let Some(aloud) = self.aloud.get().cloned() else { return false };
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || said.send(aloud.speaking()));
        if heard.recv_timeout(Duration::from_millis(500)).is_err() {
            self.stood_still.store(true, Ordering::SeqCst);
        }
        true
    }
}

struct Open;
impl crate::Gate for Open {
    fn may_speak(&self) -> bool {
        true
    }
}

#[test]
fn the_voice_is_not_asked_anything_while_the_queue_is_locked() {
    let voice = std::sync::Arc::new(Asks { aloud: Default::default(), stood_still: Default::default() });
    let aloud = crate::Aloud::new(voice.clone(), std::sync::Arc::new(Open));
    let _ = voice.aloud.set(aloud.clone());
    let epoch = aloud.begin_for_test();
    assert!(aloud.enqueue(epoch, "A sentence.".into()));
    assert!(!voice.stood_still.load(Ordering::SeqCst), "a thread that asked the queue meanwhile got no answer");
}
