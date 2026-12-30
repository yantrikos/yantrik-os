use crate::aloud_pick::*;
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;

fn facts(files: bool, available: u64, english: bool, retired: bool) -> Facts {
    Facts { held: false, files, available, english, retired }
}

/// The figure for loading: the model of 178 MB takes 404 MB, and 1.2 GiB is asked for.
const LOADING: u64 = GIB * 6 / 5;

#[test]
fn natural_needs_its_files_one_point_two_gib_available_to_load_english_and_no_recent_failure() {
    assert_eq!(choose(&facts(true, LOADING, true, false)), Maker::Natural);
    assert_eq!(choose(&facts(false, 8 * GIB, true, false)), Maker::Piper, "no files: nothing changes for anybody");
    assert_eq!(choose(&facts(true, LOADING - 1, true, false)), Maker::Piper, "short of memory");
    assert_eq!(choose(&facts(true, 8 * GIB, false, false)), Maker::Piper, "not English");
    assert_eq!(choose(&facts(true, 8 * GIB, true, true)), Maker::Piper, "failed lately");
    assert!(may_load(true, LOADING, false) && !may_load(true, LOADING - 1, false));
}

#[test]
fn a_worker_that_is_ready_or_loading_is_used_whatever_memory_is_left_it_took_some_itself() {
    let held = |available| Facts { held: true, ..facts(true, available, true, false) };
    assert_eq!(choose(&held(GIB / 2)), Maker::Natural, "the memory that it holds is no longer free");
    assert_eq!(choose(&Facts { english: false, ..held(8 * GIB) }), Maker::Piper, "still only English");
    assert_eq!(choose(&Facts { files: false, ..held(8 * GIB) }), Maker::Piper);
    assert_eq!(choose(&Facts { retired: true, ..held(8 * GIB) }), Maker::Piper);
}

#[test]
fn only_the_first_sentence_of_an_answer_is_the_first() {
    let mut answers = Answers::default();
    let gen = answers.generation();
    assert!(answers.is_first(gen));
    assert!(!answers.is_first(gen));
    assert!(!answers.is_first(gen));
    answers.next_answer();
    assert!(!answers.is_first(gen), "a sentence of an answer that is over is nobody's first");
    let new = answers.generation();
    assert!(answers.is_first(new) && !answers.is_first(new));
}

#[test]
fn the_choice_is_made_once_per_answer_and_never_changes_in_the_middle_of_it() {
    let mut answers = Answers::default();
    let gen = answers.generation();
    assert_eq!(answers.maker(gen, || Maker::Natural), Some(Maker::Natural));
    // memory ran short, the sentence is German: the answer's voice stays
    assert_eq!(answers.maker(gen, || Maker::Piper), Some(Maker::Natural));
    assert_eq!(answers.maker(gen, || panic!("asked again")), Some(Maker::Natural));
}

#[test]
fn the_next_answer_chooses_again_and_an_answer_that_is_over_takes_no_part() {
    let mut answers = Answers::default();
    let old = answers.generation();
    assert_eq!(answers.maker(old, || Maker::Natural), Some(Maker::Natural));
    answers.next_answer();
    assert_eq!(answers.maker(old, || Maker::Natural), None, "a sentence of the old answer");
    answers.fall_back(old);
    let new = answers.generation();
    assert_eq!(answers.maker(new, || Maker::Natural), Some(Maker::Natural), "a failure of the old answer does not touch the new one");
}

#[test]
fn a_failed_sentence_gives_the_rest_of_the_answer_to_piper() {
    let mut answers = Answers::default();
    let gen = answers.generation();
    assert_eq!(answers.maker(gen, || Maker::Natural), Some(Maker::Natural));
    answers.fall_back(gen);
    assert_eq!(answers.maker(gen, || Maker::Natural), Some(Maker::Piper));
    assert_eq!(answers.maker(gen, || Maker::Natural), Some(Maker::Piper));
    answers.next_answer();
    assert_eq!(answers.maker(answers.generation(), || Maker::Natural), Some(Maker::Natural), "the next answer is not punished");
}

#[test]
fn a_failed_worker_is_tried_again_after_ten_minutes_and_not_before() {
    let now = Instant::now();
    let mut retired = Retired::default();
    assert!(!retired.at(now));
    retired.from(now);
    assert!(retired.at(now) && retired.at(now + Duration::from_secs(599)));
    assert!(!retired.at(now + Duration::from_secs(600)));
    assert_eq!(RETRY_AFTER, Duration::from_secs(600));
}

#[test]
fn it_is_kept_ten_minutes_with_twelve_gib_and_fifteen_seconds_with_less_and_dropped_at_once_under_pressure() {
    assert_eq!(kept_for(12 * GIB), Duration::from_secs(600));
    assert_eq!(kept_for(16 * GIB), Duration::from_secs(600));
    assert_eq!(kept_for(12 * GIB - 1), Duration::from_secs(15));
    assert_eq!(kept_for(8 * GIB), Duration::from_secs(15));
    let long = Duration::from_secs(3600);
    let secs = Duration::from_secs;
    // `let_go(total, available, playing, since the press, since the last sound)`
    assert!(!let_go(16 * GIB, 8 * GIB, false, long, secs(599)));
    assert!(let_go(16 * GIB, 8 * GIB, false, long, secs(600)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, long, secs(14)));
    assert!(let_go(8 * GIB, 4 * GIB, false, long, secs(15)));
    assert!(let_go(16 * GIB, GIB - 1, false, long, Duration::ZERO), "pressure: at once");
    assert!(let_go(16 * GIB, GIB - 1, true, Duration::ZERO, Duration::ZERO), "pressure: even while it plays");
    assert!(!let_go(16 * GIB, GIB, false, long, Duration::ZERO));
}

#[test]
fn it_stays_while_a_turn_is_open_and_while_a_sound_plays_and_counts_from_the_end_of_the_answer() {
    let secs = Duration::from_secs;
    // A press loaded it and no answer came yet: 17 s later it is still there, with 8 GiB (15 s kept) too.
    assert!(!let_go(8 * GIB, 4 * GIB, false, secs(17), secs(17)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, NO_ANSWER - secs(1), secs(900)));
    assert!(let_go(8 * GIB, 4 * GIB, false, NO_ANSWER, secs(900)), "with no answer at all: three minutes");
    assert_eq!(NO_ANSWER, secs(180));
    // A long sentence plays for 30 s: it is in use all that time, and then 15 s are counted from the end of it.
    assert!(!let_go(8 * GIB, 4 * GIB, true, secs(900), secs(900)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, secs(900), secs(14)));
    assert!(let_go(8 * GIB, 4 * GIB, false, secs(900), secs(15)));
}

#[test]
fn the_first_sentence_waits_a_second_and_a_half_for_it() {
    assert_eq!(FIRST_WAIT, Duration::from_millis(1500));
}
