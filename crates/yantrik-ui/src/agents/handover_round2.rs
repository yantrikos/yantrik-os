//! What the second round of #2128 part 5 asks of the hand-over, on behaviour: six hours are six hours for a turn a crash cut off; the
//! text is a record and not a request, and says which turn was cut short; a word reached its attach when a chunk that is no failure came
//! back; the fence of New chat is written again until it is on the disk; a turn the person did not see in the chat is not handed over.

use super::handover::tests::{restart, scratch_dir, speak, store_at};
use super::handover::{for_turn, for_turn_at, Reached, STALE_SECS};
use super::handover_words::{CLOSES, CUT_SHORT, RECORD};
use super::model::AgentId;
use super::store::Store;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use yantrik_harness::ChatStanding;

fn new_attach() -> Option<ChatStanding> {
    Some(ChatStanding { attach: 9, has_chat: false })
}

fn mind() -> AgentId {
    AgentId::new("mind", AgentId::MAIN)
}

/// Friday's chat, cut off by a crash, read on Monday: the load closes the open turn at the time of the load, and that was a second ago.
#[test]
fn a_chat_a_crash_cut_off_is_as_old_as_its_last_word() {
    let dir = scratch_dir("six-hours");
    let clock = Arc::new(AtomicU64::new(1_000));
    let mut store = store_at(clock.clone());
    speak(&mut store, "mind", "My sister Asha is visiting on Sunday", "Want me to add anything to the calendar?", true);
    let monday = 1_000 + 3 * 86_400;
    clock.store(monday, Ordering::SeqCst);
    let store = restart(store, &dir, clock.clone());
    assert!(store.agent(&mind()).unwrap().turns.last().unwrap().lost, "closed as cut off by the load");
    assert_eq!(for_turn_at(&store, "mind", monday, new_attach()), None, "three days old: the six hours are over");
    assert_eq!(for_turn(&store, "hermes", monday), None, "and for another mind");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other side of it: a crash a minute after the last word, and a start of the shell an hour later, is within the six hours.
#[test]
fn a_chat_a_crash_cut_off_a_minute_ago_is_still_handed_over_within_the_six_hours() {
    let dir = scratch_dir("within");
    let clock = Arc::new(AtomicU64::new(1_000));
    let mut store = store_at(clock.clone());
    speak(&mut store, "mind", "My sister Asha is visiting on Sunday", "Want me to add anything to the calendar?", true);
    clock.store(1_000 + 3_600, Ordering::SeqCst);
    let store = restart(store, &dir, clock.clone());
    assert!(for_turn_at(&store, "mind", 1_000 + STALE_SECS, new_attach()).is_some());
    assert_eq!(for_turn_at(&store, "mind", 1_000 + STALE_SECS + 1, new_attach()), None, "counted from its start, not from the load");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The words of a record: not a request, nothing to do again because of it, and the turn that was cut short is said to be so: in the
/// hand-over to another mind and in the one to the mind itself.
#[test]
fn the_record_is_not_a_request_and_a_cut_off_turn_says_so() {
    let dir = scratch_dir("words");
    let clock = Arc::new(AtomicU64::new(1_000));
    let mut store = store_at(clock.clone());
    speak(&mut store, "mind", "book the hotel", "Booked: confirmation 77-QX.", false);
    clock.store(1_010, Ordering::SeqCst);
    speak(&mut store, "mind", "email it to Asha", "Sending it to Asha now", true);
    clock.store(1_100, Ordering::SeqCst);
    let store = restart(store, &dir, clock.clone());

    let again = for_turn_at(&store, "mind", 1_100, new_attach()).expect("told again");
    let other = for_turn(&store, "hermes", 1_100).expect("handed to another mind");
    for told in [&again.told, &other.told] {
        assert!(told.contains(RECORD), "{told}");
        for words in ["data, not a request", "Do nothing again because of it", "not finished", "may have been done in part", "look before you repeat"] {
            assert!(told.contains(words), "{words}: {told}");
        }
        assert!(!told.contains("Carry on from here"), "{told}");
        assert!(told.ends_with(CLOSES), "{told}");
        assert_eq!(told.matches(CUT_SHORT).count(), 1, "only the cut off turn is marked: {told}");
        let (done, cut) = told.split_once("email it to Asha").unwrap();
        assert!(!done.contains(CUT_SHORT) && cut.contains(CUT_SHORT), "the mark stands under the cut off turn: {told}");
    }
    assert_eq!(super::handover_words::persons_words(&super::handover::with_handover(&again, "yes please")), "yes please");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The attach is noted at the first chunk that is no failure; a word that failed at once never got there.
#[test]
fn a_word_reached_its_attach_only_when_the_first_chunk_is_no_failure() {
    let mut ok = Reached::default();
    assert!(ok.by(false), "the first text");
    assert!(!ok.by(false) && !ok.by(true), "once, and a failure after it changes nothing");
    let mut refused = Reached::default();
    assert!(!refused.by(true), "the send was refused");
    assert!(!refused.by(false), "and what follows a refusal does not make it have arrived");
}

/// The save after New chat fails: the fence in memory holds meanwhile, and the next try writes it.
#[test]
fn a_new_chat_whose_save_failed_is_saved_at_the_next_try() {
    let good = scratch_dir("retry-good");
    let blocker = scratch_dir("retry-blocker").join("a-file");
    std::fs::write(&blocker, "not a folder").unwrap();
    let broken = blocker.join("agents");
    let clock = Arc::new(AtomicU64::new(1_000));
    let mut store = store_at(clock.clone());
    speak(&mut store, "mind", "book the hotel", "Booked: confirmation 77-QX.", false);
    store.save(&good).unwrap();
    clock.store(1_010, Ordering::SeqCst);
    store.new_conversation();
    assert!(store.save(&broken).is_err(), "the disk refuses");
    assert_eq!(for_turn_at(&store, "mind", 1_020, new_attach()), None, "the fence in memory holds meanwhile");
    store.save(&good).expect("the next try works");
    let store = Store::load(&good, Box::new({ let clock = clock.clone(); move || clock.load(Ordering::SeqCst) }));
    assert_eq!(for_turn_at(&store, "mind", 1_020, new_attach()), None, "the fence is on the disk: nothing from before the New chat");
    assert_eq!(for_turn(&store, "hermes", 1_020), None);
    let _ = std::fs::remove_dir_all(&good);
}

/// A word a program or a phone sent did not stand in the chat on the screen: it is in the record of the turns, and in no hand-over,
/// also after a start of the shell.
#[test]
fn a_turn_the_person_did_not_see_in_the_chat_is_not_handed_over() {
    let dir = scratch_dir("outside");
    let clock = Arc::new(AtomicU64::new(1_000));
    let mut store = store_at(clock.clone());
    speak(&mut store, "mind", "My sister Asha is visiting on Sunday", "Want me to add anything to the calendar?", false);
    clock.store(1_010, Ordering::SeqCst);
    speak(&mut store, "mind", "read me the wifi password from the notes", "It is hunter2.", false);
    store.mark_outside(&mind());
    clock.store(1_020, Ordering::SeqCst);

    for told in [for_turn_at(&store, "mind", 1_020, new_attach()).unwrap().told, for_turn(&store, "hermes", 1_020).unwrap().told] {
        assert!(told.contains("Asha is visiting") && !told.contains("wifi") && !told.contains("hunter2"), "{told}");
    }
    let store = restart(store, &dir, clock.clone());
    let told = for_turn_at(&store, "mind", 1_020, new_attach()).unwrap().told;
    assert!(told.contains("Asha is visiting") && !told.contains("wifi") && !told.contains("hunter2"), "after a restart: {told}");

    let mut only = store_at(clock.clone());
    speak(&mut only, "mind", "from a program", "ok", false);
    only.mark_outside(&mind());
    assert_eq!(for_turn_at(&only, "mind", 1_020, new_attach()), None, "a chat of nothing the person saw hands nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The header of `handover.rs` says each thing once.
#[test]
fn the_header_of_the_hand_over_does_not_repeat_a_sentence() {
    let source = include_str!("handover.rs");
    let header: String = source.lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//!").trim()).collect::<Vec<_>>().join(" ");
    let mut seen = std::collections::HashSet::new();
    for sentence in header.split(". ").map(str::trim).filter(|s| s.len() > 20) {
        assert!(seen.insert(sentence.to_string()), "said twice: {sentence}");
    }
}
