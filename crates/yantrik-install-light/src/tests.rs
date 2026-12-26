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
    assert_eq!(size_for(1280, 720), (1280, 720));
    assert_eq!(size_for(1024, 768), (1024, 768));
    assert_eq!(size_for(3840, 2160), (1280, 720), "never more than 1280 by 800: the window scales it");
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

// Round 4 (#1989): never in the way.

#[test]
fn the_picture_is_never_bigger_than_1280_by_800_and_keeps_the_windows_shape() {
    assert_eq!(size_for(1280, 800), (1280, 800), "the picture of record");
    assert_eq!(size_for(1920, 1080), (1280, 720));
    assert_eq!(size_for(1920, 1200), (1280, 800));
    assert_eq!(size_for(2560, 1080), (1280, 540));
    assert_eq!(size_for(1000, 2000), (640, 800), "a tall window: at least 640 wide, and the screen covers with it");
    for (w, h) in [(1600, 900), (3000, 3000), (1281, 801), (5120, 1440)] {
        let (pw, ph) = size_for(w, h);
        assert!(pw <= 1280 && ph <= 800, "{w}x{h} -> {pw}x{ph}");
    }
}

#[test]
fn with_reduce_motion_and_no_name_the_river_stands_still() {
    // U+10FFFF: no font has it, so there is no word, only the river.
    let mut l = Light::new("Ma\u{10FFFF}a", 160, 100, true);
    assert!(!l.has_name());
    let first = l.frame(0.1, 10, false).to_vec();
    let later = l.frame(5.0, 10, false).to_vec();
    assert_eq!(first, later, "it must stand");
    // Without Reduce motion it flows.
    let mut moving = Light::new("Ma\u{10FFFF}a", 160, 100, false);
    let a = moving.frame(0.1, 10, false).to_vec();
    assert_ne!(a, moving.frame(5.0, 10, false).to_vec());
    // And the words still tell the install's progress.
    assert_eq!(l.line(), "10% · preparing the disk");
}

#[test]
fn the_line_is_the_percentage_and_a_tail_that_the_screen_can_put_after_its_own_number() {
    let mut l = Light::new("Maya", 160, 100, false);
    l.frame(1.0, 6, false);
    assert_eq!(l.tail(), "preparing the disk");
    assert_eq!(l.line(), format!("6% · {}", l.tail()));
    for k in 0..60 {
        l.frame(1.0, k * 38 / 60, false);
    }
    l.frame(1.0, 38, false);
    assert!(l.tail().starts_with("copying the system · about "), "{}", l.tail());
    assert_eq!(l.line(), format!("38% · {}", l.tail()));
    run(&mut l, 40.0, 100);
    assert_eq!(l.tail(), "");
}

#[test]
fn a_name_too_long_to_be_cut_is_the_first_word_and_a_first_word_too_long_is_no_light() {
    let long = format!("Maya {}", "a".repeat(60));
    let (mut l, mut first) = (Light::new(&long, 320, 200, false), Light::new("Maya", 320, 200, false));
    assert!(l.has_name());
    assert_eq!(l.frame(1.0, 10, false), first.frame(1.0, 10, false), "it is Maya's light");
    assert!(!Light::new(&"a".repeat(60), 320, 200, false).has_name());
    let pile = format!("e{}", "\u{301}".repeat(199));
    assert!(!Light::new(&pile, 320, 200, false).has_name(), "199 accents on one letter: the plain progress");
}

// The screen's own text: the Slint is read here so that what the screen says and what is decided here cannot drift apart.

fn slint(path: &str) -> String {
    std::fs::read_to_string(format!("{}/../yantrik-ui-slint/ui/{path}", env!("CARGO_MANIFEST_DIR"))).expect("the screen's file")
}

#[test]
fn the_title_and_the_percentage_are_the_screens_own_and_do_not_wait_for_the_light() {
    let light = slint("components/installer_light.slint");
    assert!(light.contains(&format!("\"{}\"", pace::TITLE)) && light.contains(&format!("\"{}\"", pace::WELCOME)));
    assert!(light.contains("root.progress + \"%\""), "the number is install-progress");
    assert!(!light.contains("InstallLightState.line") && !light.contains("InstallLightState.title:"), "nothing the thread says stands for them");
    let installer = slint("installer.slint");
    assert!(installer.contains("progress: root.install-progress;"), "the screen gives the light the installer's number");
}

#[test]
fn the_lines_on_the_light_take_the_light_inks_whatever_the_theme_is() {
    let light = slint("components/installer_light.slint");
    let installer = slint("installer.slint");
    let tokens = std::fs::read_to_string(format!("{}/../yantrik-design-tokens/slint/theme.slint", env!("CARGO_MANIFEST_DIR"))).unwrap();
    for (name, c) in [("light-ink:", ink::INK), ("light-ink-dim:", ink::INK_DIM), ("light-ink-note:", ink::INK_NOTE)] {
        let line = tokens.lines().find(|l| l.contains(name)).expect(name);
        assert!(line.contains(&ink::hex(c)), "{name} is {} in the tokens", ink::hex(c));
    }
    // The three lines of the Installed screen: the medium's advice, the note and the countdown.
    assert!(installer.matches("InstallLightState.on ? InstallLightState.").count() >= 3, "advice, note and countdown");
    assert!(!light.contains("Theme.text-"), "no theme colour on the light's lines");
}

#[test]
fn the_last_picture_goes_when_the_installed_screen_is_left_and_the_light_makes_room() {
    let installer = slint("installer.slint");
    assert!(installer.contains("changed step =>") && installer.contains("InstallLightState.picture = InstallLightState.empty"));
    assert!(slint("components/installer_light.slint").contains("InstallLightState.arrange("), "the lines and the light are placed by arrange()");
}

// Round 5 (#1989).

#[test]
fn a_picture_is_the_same_as_before_when_nothing_in_it_moved() {
    let mut l = Light::new("Maya", 160, 100, true);
    run(&mut l, 40.0, 30);
    l.frame(1.0, 30, false);
    l.frame(1.0, 30, false);
    assert!(l.same_as_before(), "Reduce motion, the share where it will stay: the same picture");
    l.frame(1.0, 90, false);
    assert!(!l.same_as_before(), "the writing goes on");
    let mut moving = Light::new("Maya", 160, 100, false);
    run(&mut moving, 40.0, 30);
    moving.frame(1.0, 30, false);
    moving.frame(1.0, 30, false);
    assert!(!moving.same_as_before(), "the water flows");
}

fn wiring() -> String {
    std::fs::read_to_string(format!("{}/../yantrik-ui/src/wire/installer_light.rs", env!("CARGO_MANIFEST_DIR"))).expect("the wiring's file")
}

#[test]
fn the_wiring_shapes_at_the_normal_priority_and_draws_at_nice_five() {
    let w = wiring();
    let (shape, new, draw, run) = (w.find("set_nice(SHAPING_NICE)"), w.find("Light::new("), w.find("set_nice(NICE)"), w.find("drive(&mut light"));
    assert!(shape.is_some() && new.is_some() && draw.is_some() && run.is_some(), "{shape:?} {new:?} {draw:?} {run:?}");
    assert!(shape < new && new < draw && draw < run, "the name is shaped at the normal priority, then the thread goes to nice 5 and runs the loop");
    assert!(!w.contains(", 19)"), "no nice 19");
    assert!(w.contains("CLOCK_THREAD_CPUTIME_ID"), "a picture is measured by the thread's processor time");
}

#[test]
fn the_ui_threads_own_clock_says_what_a_picture_cost_on_any_renderer() {
    let w = wiring();
    // The software renderer refuses the rendering notifier: the cost is the UI thread's processor time, read at each picture.
    assert!(!w.contains("set_rendering_notifier"), "no notifier is needed");
    assert!(w.contains("Meter") && w.contains(".taken(thread_cpu(), pixels.is_some())"), "the UI thread reads its own processor clock");
    assert!(w.contains("fn paint(&mut self)") && w.contains("fn pending(&mut self)"));
    // The thread no longer measures the wall: nothing in the wiring decides how long to rest.
    assert!(!w.contains("brake.after") && !w.contains("Brake::new"), "the brake is in the crate");
}

#[test]
fn a_picture_is_waited_for_without_a_limit_in_the_wiring_too() {
    let w = wiring();
    assert!(w.contains("handover.waiting()") && w.contains("handover.sent()") && w.contains("handover.taken()"));
    assert!(!w.contains("from_secs(2)"), "no 2 s after which another 4 MB picture is handed over");
}

#[test]
fn the_names_glide_is_the_crates_and_none_with_reduce_motion() {
    let w = wiring();
    assert!(w.contains("glide::millis(reduced)"), "the shell does not decide the time");
    let light = slint("components/installer_light.slint");
    assert!(light.contains("in-out property <int> glide-ms"));
    assert_eq!(light.matches("duration: InstallLightState.glide-ms == 0 ? 0ms : Motion.glide;").count(), 2, "the picture and the lines glide together");
    assert!(light.contains("easing: Motion.glide-ease;"));
    // The tokens hold the crate's numbers.
    let tokens = std::fs::read_to_string(format!("{}/../yantrik-design-tokens/slint/theme.slint", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(tokens.contains(&format!("<duration> glide: {}ms;", crate::glide::millis(false))));
    assert!(tokens.contains("<easing> glide-ease: cubic-bezier(0.42, 0, 0.58, 1);"));
}

#[test]
fn the_pointer_is_the_arrow_over_the_install_when_the_button_that_made_it_a_hand_is_gone() {
    let installer = slint("installer.slint");
    assert!(installer.contains("if root.step >= 4 : TouchArea {"), "something under the pointer that says arrow");
    let at = installer.find("if root.step >= 4 : TouchArea {").unwrap();
    assert!(installer[at..at + 200].contains("mouse-cursor: default;"));
}

#[test]
fn words_top_follows_the_words_wherever_the_window_puts_them() {
    let installer = slint("installer.slint");
    // A binding on where the words are on the screen, so that a resize of the window moves it too: the handlers on the layout's
    // own y and height do not run when only the window changed.
    assert!(installer.contains("property <length> top: self.absolute-position.y;"), "a property bound to the words' place");
    assert!(installer.contains("changed top => { root.words-top = self.top; }"));
    assert!(!installer.contains("changed y => { root.words-top"), "the old handlers");
}

#[test]
fn the_helpers_half_of_a_picture_is_told_by_the_light() {
    let mut l = Light::new("Maya", 640, 400, false);
    assert_eq!(l.helper_cpu(), 0.0);
    l.frame(0.1, 10, false);
    assert!(l.helper_cpu() > 0.0, "the river drew half of it on a thread of its own");
    assert_eq!(l.helper_cpu(), 0.0, "told once");
}
