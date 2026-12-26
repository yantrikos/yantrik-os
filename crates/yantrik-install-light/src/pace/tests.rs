use super::*;

#[test]
fn the_share_follows_the_installer_at_four_percent_a_second_and_never_ahead() {
    let mut p = Pace::new();
    // A jump from 0 to 90 %: a second later no more than 4 % is written.
    assert!((p.step(1.0, 0.9) - 0.04).abs() < 1e-6);
    let mut q = Pace::new();
    q.step(10.0, 0.30);
    assert!(q.shown() <= 0.30 + 1e-6);
    let mut r = Pace::new();
    for _ in 0..1000 {
        let s = r.step(1.0 / 12.0, 0.5);
        assert!(s <= 0.5 + 1e-6);
    }
    assert!((r.shown() - 0.5).abs() < 1e-6, "it gets there");
}

#[test]
fn a_smaller_target_is_not_followed_back_and_nonsense_is_nothing() {
    let mut p = Pace::new();
    p.step(10.0, 0.3);
    let at = p.shown();
    assert_eq!(p.step(1.0, 0.1), at);
    assert_eq!(p.step(1.0, f32::NAN), at);
    assert_eq!(p.step(-5.0, 0.9), at, "time does not run backwards");
}

#[test]
fn the_words_are_the_installers_bands() {
    assert_eq!(phase(0), "preparing the disk");
    assert_eq!(phase(17), "preparing the disk");
    assert_eq!(phase(18), "copying the system");
    assert_eq!(phase(54), "copying the system");
    assert_eq!(phase(55), "setting up your account");
    assert_eq!(phase(73), "installing the bootloader");
    assert_eq!(phase(90), "finishing");
    assert_eq!(phase(99), "writing everything to the disk");
    assert_eq!(phase(100), "finishing");
}

#[test]
fn the_time_is_in_words_that_promise_no_more_than_they_know() {
    assert_eq!(words_left(5.0), "a few seconds left");
    assert_eq!(words_left(30.0), "about half a minute left");
    assert_eq!(words_left(70.0), "about 1 minute left");
    assert_eq!(words_left(300.0), "about 5 minutes left");
    assert_eq!(words_left(f32::NAN), "a few seconds left");
}

#[test]
fn the_line_is_the_percentage_what_is_happening_and_when_it_can_be_told_the_time() {
    assert_eq!(line(38, Some(70.0)), "38% · copying the system · about 1 minute left");
    assert_eq!(line(6, None), "6% · preparing the disk");
    assert_eq!(line(250, None), "100% · finishing");
    assert_eq!(line(73, Some(4.0)), "73% · installing the bootloader", "no time is told after the copy");
    assert_eq!(line(99, Some(1.0)), "99% · writing everything to the disk");
}

#[test]
fn the_time_is_told_only_after_fifteen_percent() {
    let mut l = Left::new();
    assert_eq!(l.update(1.0, 5.0, 10.0), None);
    assert_eq!(l.update(1.0, 14.9, 30.0), None);
    // 20 % after 60 s: 240 s to go at that rate.
    let t = l.update(1.0, 20.0, 60.0).unwrap();
    assert!((t - 240.0).abs() < 1e-3, "{t}");
}

#[test]
fn the_time_left_does_not_grow_by_more_than_it_must() {
    let mut l = Left::new();
    l.update(1.0, 20.0, 60.0);
    // The estimate at once doubles (the copy slowed down): the countdown only slows, it does not jump.
    let before = l.shown().unwrap();
    let after = l.update(1.0, 20.0, 600.0).unwrap();
    assert!(after <= before - 1.0 + MOST_GROWTH + 1e-3, "{before} -> {after}");
    // And it counts down meanwhile, second by second, when the estimate agrees.
    let mut l = Left::new();
    l.update(1.0, 50.0, 100.0);
    let a = l.update(1.0, 50.5, 101.0).unwrap();
    assert!(a <= 99.0 + 1e-3, "{a}");
    // A better estimate is taken at once.
    let b = l.update(1.0, 90.0, 100.0).unwrap();
    assert!(b < a);
}

#[test]
fn a_screen_reader_is_told_each_tenth_and_the_end() {
    let mut s = Spoken::new();
    let first = s.at(3, false).to_string();
    assert!(first.contains(TITLE) && first.contains("0%"), "{first}");
    assert_eq!(s.at(9, false), first, "the same until the next tenth");
    let second = s.at(12, false).to_string();
    assert_ne!(second, first);
    assert!(second.contains("10%"), "{second}");
    assert_eq!(s.at(13, false), second);
    assert_eq!(s.at(100, true), WELCOME);
    assert_eq!(s.at(100, true), WELCOME);
}

// Round 2 (#1989): nobody's restart is held for long by the writing.

#[test]
fn once_the_install_is_done_the_name_is_whole_within_five_seconds_from_wherever_it_was() {
    for from in [0.2f32, 0.55, 0.93, 0.99] {
        let mut p = Pace::new();
        // The writing is where it was (never faster than 4 % a second to get there).
        while p.shown() < from {
            p.step(1.0 / 12.0, from);
        }
        let mut seconds = 0.0;
        while p.shown() < 1.0 {
            p.step(1.0 / 12.0, 1.0);
            seconds += 1.0 / 12.0;
            assert!(seconds <= FINISH_BY + 0.1, "from {from}: {seconds} s and at {}", p.shown());
        }
        assert!(p.shown() <= 1.0);
    }
}

#[test]
fn an_install_that_is_still_going_is_never_hurried() {
    let mut p = Pace::new();
    let before = p.step(1.0, 0.99);
    assert!((before - MOST_A_SECOND).abs() < 1e-6);
    // Done at the pace it had: 93 % to 100 % in two seconds is faster than 4 % a second only when the budget needs it; with
    // 7 % to go and 5 s, it is not.
    let mut q = Pace::new();
    while q.shown() < 0.93 {
        q.step(1.0 / 12.0, 0.93);
    }
    let after = q.step(1.0, 1.0);
    assert!((after - 0.93 - MOST_A_SECOND).abs() < 1e-3, "the usual pace when it is enough: {after}");
}
