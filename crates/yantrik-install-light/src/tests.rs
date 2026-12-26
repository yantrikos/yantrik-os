use super::*;

fn run(light: &mut Light, seconds: f32, percent: i32) {
    for _ in 0..(seconds * FRAMES_A_SECOND) as usize {
        light.frame(1.0 / FRAMES_A_SECOND, percent, false);
    }
}

#[test]
fn a_name_is_written_and_a_picture_is_four_bytes_a_pixel() {
    let mut l = Light::new("Maya", 320, 200, false);
    assert!(l.has_name());
    assert_eq!(l.size(), (320, 200));
    assert_eq!(l.frame(0.1, 0, false).len(), 320 * 200 * 4);
}

#[test]
fn the_writing_is_the_installers_share_eased_and_never_ahead() {
    let mut l = Light::new("Maya", 320, 200, false);
    // A jump to 38 %: a second later, at most 4 % is written.
    l.frame(1.0, 38, false);
    assert!(l.written() <= 0.04 + 1e-4 && l.written() > 0.0, "{}", l.written());
    run(&mut l, 30.0, 38);
    assert!((l.written() - 0.38).abs() < 1e-3, "it gets there: {}", l.written());
    assert!(!l.done());
}

#[test]
fn the_line_says_the_percentage_what_is_happening_and_the_time_once_it_can_be_told() {
    let mut l = Light::new("Maya", 320, 200, false);
    assert_eq!(l.title(), "Making this computer yours");
    l.frame(1.0, 6, false);
    assert_eq!(l.line(), "6% · preparing the disk");
    // The install goes from 0 to 38 % in 60 s, as an install does: the time left can be told now.
    for k in 0..60 {
        l.frame(1.0, k * 38 / 60, false);
    }
    l.frame(1.0, 38, false);
    let line = l.line();
    assert!(line.starts_with("38% · copying the system · about "), "{line}");
    assert!(line.ends_with(" left"), "{line}");
}

#[test]
fn at_the_end_the_name_stands_and_the_line_is_welcome() {
    let mut l = Light::new("Maya", 320, 200, false);
    run(&mut l, 2.0, 100);
    assert!(!l.done(), "2 s is not the whole name yet");
    run(&mut l, 30.0, 100);
    assert!(l.done());
    assert_eq!(l.title(), "Welcome. Your computer is ready.");
    assert_eq!(l.line(), "");
    assert_eq!(l.spoken(), "Welcome. Your computer is ready.");
}

#[test]
fn a_screen_reader_is_told_each_tenth_not_each_picture() {
    let mut l = Light::new("Maya", 160, 100, false);
    let mut told = std::collections::BTreeSet::new();
    for k in 0..120 {
        l.frame(1.0 / 12.0, (k / 12) * 10, false);
        told.insert(l.spoken().to_string());
    }
    assert!(told.len() <= 11, "{} different texts in 120 pictures", told.len());
}

#[test]
fn an_error_takes_the_light_back_to_dust_in_a_little_over_a_second() {
    let mut l = Light::new("Maya", 160, 100, false);
    run(&mut l, 20.0, 60);
    assert!(l.written() > 0.5);
    let lit = l.frame(0.0, 60, true).to_vec();
    assert!(!l.dust());
    for _ in 0..((DUST + 0.2) * FRAMES_A_SECOND) as usize {
        l.frame(1.0 / FRAMES_A_SECOND, 60, true);
    }
    assert!(l.dust());
    assert_ne!(l.frame(0.0, 60, true), &lit[..], "the picture is not the writing any more");
}

#[test]
fn without_a_name_in_light_there_is_the_river_and_the_line() {
    // U+10FFFF is a noncharacter: no font has a glyph for it.
    let mut l = Light::new("Ma\u{10FFFF}", 160, 100, false);
    assert!(!l.has_name());
    assert_eq!(l.frame(1.0, 38, false).len(), 160 * 100 * 4);
    assert!(l.line().starts_with("38%"));
    assert!(l.frame(0.1, 38, false).iter().any(|&b| b > 20), "the band is there");
}

#[test]
fn nothing_typed_is_yantrik_and_reduce_motion_draws_without_flight() {
    let mut a = Light::new("", 160, 100, true);
    assert!(a.has_name());
    run(&mut a, 20.0, 50);
    let one = a.frame(0.0, 50, false).to_vec();
    // The share stands still, and in Reduce motion so does the picture.
    let two = a.frame(3.0, 50, false).to_vec();
    assert_eq!(one, two, "no flight and no dust to move");
}

#[test]
fn the_same_name_and_the_same_steps_are_the_same_pictures() {
    let make = || {
        let mut l = Light::new("Maya", 160, 100, false);
        run(&mut l, 10.0, 40);
        l.frame(1.0 / 12.0, 40, false).to_vec()
    };
    assert_eq!(make(), make());
}

#[test]
fn the_picture_is_the_windows_size_within_bounds() {
    assert_eq!(size_for(0, 0), (1280, 800));
    assert_eq!(size_for(1366, 768), (1366, 768));
    assert_eq!(size_for(3840, 2160), (1920, 1080));
    assert_eq!(size_for(320, 200), (640, 400));
}

// Round 2 (#1989).

#[test]
fn the_name_is_whole_when_the_swell_is_over_and_within_eight_seconds_of_the_install_saying_a_hundred() {
    // The worst: the install was at 20 % and says 100 at once (the pace has only got to 20 %).
    let mut l = Light::new("Maya", 160, 100, false);
    run(&mut l, 60.0, 20);
    assert!(!l.whole());
    let mut seconds = 0.0;
    while !l.whole() {
        l.frame(1.0 / FRAMES_A_SECOND, 100, false);
        seconds += 1.0 / FRAMES_A_SECOND;
        assert!(seconds < 8.0, "held for {seconds} s");
    }
    assert!(l.done() && seconds > 1.2, "the swell is part of it: {seconds}");
    // From 93 % it is soon.
    let mut l = Light::new("Maya", 160, 100, false);
    run(&mut l, 30.0, 93);
    let mut seconds = 0.0;
    while !l.whole() {
        l.frame(1.0 / FRAMES_A_SECOND, 100, false);
        seconds += 1.0 / FRAMES_A_SECOND;
    }
    assert!(seconds < 4.5, "{seconds}");
}

#[test]
fn welcome_comes_in_with_the_swell_and_not_before() {
    let mut l = Light::new("Maya", 160, 100, false);
    run(&mut l, 60.0, 99);
    assert_eq!(l.welcome(), 0.0);
    let mut seen = vec![];
    for _ in 0..60 {
        l.frame(1.0 / FRAMES_A_SECOND, 100, false);
        seen.push(l.welcome());
        if l.whole() {
            break;
        }
    }
    assert!(seen.windows(2).all(|p| p[1] >= p[0]));
    assert_eq!(*seen.last().unwrap(), 1.0);
    assert!(seen.iter().any(|&v| v > 0.0 && v < 1.0), "it comes in, it does not jump");
}

#[test]
fn without_a_name_the_screen_is_whole_when_the_pace_gets_there() {
    let mut l = Light::new("Ma\u{10FFFF}", 160, 100, false);
    assert!(!l.whole());
    run(&mut l, 60.0, 100);
    assert!(l.whole() && l.welcome() == 1.0);
}

#[test]
fn an_error_is_not_whole() {
    let mut l = Light::new("Maya", 160, 100, false);
    run(&mut l, 60.0, 100);
    assert!(l.whole());
    l.frame(0.1, 100, true);
    assert!(!l.whole());
}
