use crate::aloud_pick::*;
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;

fn facts(files: bool, available: u64, english: bool, retired: bool) -> Facts {
    Facts { files, available, english, retired }
}

#[test]
fn natural_needs_its_files_two_gib_available_english_and_no_recent_failure() {
    assert_eq!(choose(&facts(true, 2 * GIB, true, false)), Maker::Natural);
    assert_eq!(choose(&facts(false, 8 * GIB, true, false)), Maker::Piper, "no files: nothing changes for anybody");
    assert_eq!(choose(&facts(true, 2 * GIB - 1, true, false)), Maker::Piper, "short of memory");
    assert_eq!(choose(&facts(true, 8 * GIB, false, false)), Maker::Piper, "not English");
    assert_eq!(choose(&facts(true, 8 * GIB, true, true)), Maker::Piper, "failed lately");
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
    assert!(!let_go(16 * GIB, 8 * GIB, Duration::from_secs(599)));
    assert!(let_go(16 * GIB, 8 * GIB, Duration::from_secs(600)));
    assert!(!let_go(8 * GIB, 4 * GIB, Duration::from_secs(14)));
    assert!(let_go(8 * GIB, 4 * GIB, Duration::from_secs(15)));
    assert!(let_go(16 * GIB, GIB - 1, Duration::ZERO), "pressure: at once");
    assert!(!let_go(16 * GIB, GIB, Duration::ZERO));
}

#[test]
fn the_first_sentence_waits_a_second_and_a_half_for_it() {
    assert_eq!(FIRST_WAIT, Duration::from_millis(1500));
}
