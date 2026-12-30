use crate::aloud_pick::*;
use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;

fn facts(files: bool, available: u64, english: bool, retired: bool) -> Facts {
    Facts { held: false, files, available, english, retired }
}

/// The figure for loading: the model of 178 MB takes 404 MB, and 1.5 GiB is asked for (the ears are loaded beside it).
const LOADING: u64 = GIB * 3 / 2;

#[test]
fn natural_needs_its_files_one_and_a_half_gib_available_to_load_english_and_no_recent_failure() {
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
    assert_eq!(choose(&held(GIB / 4)), Maker::Natural, "the memory that it holds is no longer free");
    assert_eq!(choose(&Facts { english: false, ..held(8 * GIB) }), Maker::Piper, "still only English");
    assert_eq!(choose(&Facts { files: false, ..held(8 * GIB) }), Maker::Piper);
    assert_eq!(choose(&Facts { retired: true, ..held(8 * GIB) }), Maker::Piper);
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
    let _ = long;
    // `let_go(total, available, playing, a turn is open, since the last sound)`
    assert!(!let_go(16 * GIB, 8 * GIB, false, false, secs(599)));
    assert!(let_go(16 * GIB, 8 * GIB, false, false, secs(600)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, false, secs(14)));
    assert!(let_go(8 * GIB, 4 * GIB, false, false, secs(15)));
    assert!(let_go(16 * GIB, PRESSURE_BELOW - 1, false, false, Duration::ZERO), "pressure: at once");
    assert!(let_go(16 * GIB, PRESSURE_BELOW - 1, true, true, Duration::ZERO), "pressure: even while it plays");
    assert!(!let_go(16 * GIB, PRESSURE_BELOW, false, false, Duration::ZERO));
    assert_eq!(PRESSURE_BELOW, GIB / 2, "as the ears: under 512 MiB");
}

#[test]
fn it_stays_while_a_turn_is_open_and_while_a_sound_plays_and_counts_from_the_end_of_the_answer() {
    let secs = Duration::from_secs;
    // A press loaded it and no answer came yet: 17 s later it is still there, with 8 GiB (15 s kept) too.
    assert!(!let_go(8 * GIB, 4 * GIB, false, turn_open(secs(17), false), secs(17)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, turn_open(NO_ANSWER - secs(1), false), secs(900)));
    assert!(let_go(8 * GIB, 4 * GIB, false, turn_open(NO_ANSWER, false), secs(900)), "with no answer at all: three minutes");
    assert_eq!(NO_ANSWER, secs(180));
    // A long sentence plays for 30 s: it is in use all that time, and then 15 s are counted from the end of it.
    assert!(!let_go(8 * GIB, 4 * GIB, true, false, secs(900)));
    assert!(!let_go(8 * GIB, 4 * GIB, false, false, secs(14)));
    assert!(let_go(8 * GIB, 4 * GIB, false, false, secs(15)));
    // The three minutes of a press count only until a sound of that turn has ended: then it is 15 s from the end, not 166 s.
    assert!(!turn_open(secs(17), true), "a sound of the turn has ended");
    assert!(turn_open(secs(17), false));
}

#[test]
fn the_first_sentence_waits_a_second_and_a_half_for_it() {
    assert_eq!(FIRST_WAIT, Duration::from_millis(1500));
}

#[test]
fn the_speed_is_the_seconds_of_sound_for_each_second_of_work_and_the_row_says_why_lessac_reads() {
    // 2 s of sound, 16-bit mono at 24,000 Hz, made in 1 s.
    let two_seconds = 2 * 24_000 * 2;
    assert!((speed(two_seconds, Duration::from_secs(1)) - 2.0).abs() < 0.01);
    assert!((speed(two_seconds, Duration::from_millis(1250)) - 1.6).abs() < 0.01);
    assert!(speed(0, Duration::ZERO) == 0.0, "no sound is no speed, and no work is no division by zero");
    assert_eq!((MIN_SPEED, JUDGED_FROM, SLOW_IN_A_ROW), (1.2, 2.0, 3));
    assert_eq!(TOO_SLOW, "This computer is too slow for the natural voice, so Lessac reads.");
}

#[test]
fn one_slow_moment_is_not_a_slow_machine_and_a_slow_machine_is_tried_again_after_hours() {
    let (now, hours) = (Instant::now(), SLOW_FOR);
    let mut pace = Pace::default();
    assert!(!pace.first_line(Some(1.1), now, hours), "Lessac for this answer");
    assert!(!pace.first_line(None, now, hours), "one that does not come in its time is slow too");
    assert!(!pace.too_slow(now));
    assert!(pace.first_line(Some(1.75), now, hours), "a fast one starts the count again");
    for _ in 0..2 {
        pace.first_line(Some(0.9), now, hours);
    }
    assert!(!pace.too_slow(now));
    pace.first_line(Some(0.9), now, hours);
    assert!(pace.too_slow(now) && pace.too_slow(now + hours - Duration::from_secs(1)));
    assert!(!pace.too_slow(now + hours), "a machine that was busy, or on battery");
    // Then it takes three again.
    let later = now + hours;
    pace.first_line(Some(0.9), later, hours);
    assert!(!pace.too_slow(later));
    // Long sentences count for themselves.
    let mut pace = Pace::default();
    for speed in [0.9, 0.9, 1.0, 0.9, 0.9] {
        pace.sentence(speed, now, hours);
    }
    assert!(!pace.too_slow(now));
    pace.sentence(0.5, now, hours);
    assert!(pace.too_slow(now));
}
