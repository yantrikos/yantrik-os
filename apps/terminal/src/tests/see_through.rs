//! The see-through background (#1578): the setting and its bounds, what is kept and restored, what
//! `describe` says, and the contrast the tint leaves the text.

use serde_json::json;
use yantrik_app::App;
use yantrik_testing::TestApp;

use super::*;
use crate::saved::Saved;
use crate::see_through::{ground_alpha, percent_of, readout, step_of, ALPHA_FLOOR, FULL, GROUND, MIN};

fn percent(f: &Fixture) -> i64 {
    f.app.model(|m| m.see_through)
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: [f32; 3]) -> f32 {
    let l = |v: f32| {
        let v = v / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

#[test]
fn a_window_starts_opaque_and_says_so() {
    let f = open();
    assert_eq!(percent(&f), 100);
    assert_eq!(f.state()["see_through_percent"], json!(100));
}

#[test]
fn set_opacity_sets_it_and_describe_reports_it() {
    let f = open();
    let said = f.act("set_opacity", json!({ "percent": 70 })).unwrap();
    assert_eq!(said["percent"], json!(70));
    assert_eq!(percent(&f), 70);
    assert_eq!(f.state()["see_through_percent"], json!(70));
    f.act("set_opacity", json!({ "percent": 100 })).unwrap();
    assert_eq!(f.state()["see_through_percent"], json!(100), "and back to opaque");
}

#[test]
fn the_bounds_are_sixty_and_a_hundred_and_a_refusal_says_so() {
    let f = open();
    f.act("set_opacity", json!({ "percent": 60 })).unwrap();
    assert_eq!(percent(&f), 60);
    for bad in [json!(59), json!(101), json!(0), json!(-5)] {
        let why = f.act("set_opacity", json!({ "percent": bad })).unwrap_err();
        assert!(why.contains("from 60 to 100"), "{bad}: {why}");
        assert_eq!(percent(&f), 60, "a refused value changes nothing ({bad})");
    }
    assert!(f.app.model(|m| m.notice.contains("60 to 100")), "the window says it too");
}

#[test]
fn the_slider_maps_to_the_range_and_never_leaves_it() {
    assert_eq!((percent_of(0), percent_of(40)), (60, 100));
    assert_eq!((percent_of(-9), percent_of(900)), (60, 100));
    for p in MIN..=FULL {
        assert_eq!(percent_of(step_of(p)), p);
    }
    assert_eq!(readout(70), "70%");
    assert_eq!(readout(5), "60%");
    let f = open();
    f.app.run(Command::SetSeeThrough(Some(percent_of(10))));
    assert_eq!(percent(&f), 70);
}

#[test]
fn opaque_is_exactly_opaque_and_the_ground_never_goes_below_its_floor() {
    assert_eq!(ground_alpha(FULL), 1.0, "100% draws what it always drew");
    assert_eq!(ground_alpha(MIN), ALPHA_FLOOR);
    assert_eq!(ground_alpha(-50), ALPHA_FLOOR);
    let mut last = 0.0;
    for p in MIN..=FULL {
        let a = ground_alpha(p);
        assert!(a >= last, "more percent is never less ground");
        last = a;
    }
}

#[test]
fn text_stays_readable_over_a_white_wallpaper_at_the_floor() {
    // The worst case: the most see-through setting, over pure white. The terminal's default text is
    // (222, 230, 239) (`session.rs`).
    let over_white = [0, 1, 2].map(|i| ALPHA_FLOOR * [GROUND.0, GROUND.1, GROUND.2][i] as f32 + (1.0 - ALPHA_FLOOR) * 255.0);
    let text = luminance([222.0, 230.0, 239.0]);
    let ratio = (text + 0.05) / (luminance(over_white) + 0.05);
    assert!(ratio >= 4.5, "default text over white at the floor is {ratio:.2}:1");
}

#[test]
fn the_setting_comes_back_with_the_window_and_a_single_tab_window_keeps_it() {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    {
        let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths: paths.clone() };
        f.until("the first shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
        f.act("set_opacity", json!({ "percent": 70 })).unwrap();
        f.app.run_writes();
        let kept = f.app.committed_settings();
        assert_eq!(kept.see_through, 70);
        assert!(kept.tabs.is_empty(), "no layout is kept for a window of single tabs");
    }
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    assert_eq!(percent(&f), 70, "reopened at 70%");
    f.until("the first shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
    assert_eq!(f.state()["see_through_percent"], json!(70));
}

#[test]
fn it_is_kept_beside_a_split_layout_too() {
    let f = open();
    f.act("set_layout", json!({ "panes": 2 })).unwrap();
    f.until("two panes", |f| f.app.model(|m| m.active_group().is_some_and(|g| g.panes.len() == 2)));
    f.act("set_opacity", json!({ "percent": 80 })).unwrap();
    f.app.run_writes();
    let kept = f.app.committed_settings();
    assert_eq!((kept.tabs.len(), kept.see_through), (1, 80));
}

#[test]
fn a_saved_file_is_held_to_the_range_and_an_old_one_is_opaque() {
    assert_eq!(Saved { see_through: 5, ..Saved::default() }.sane().see_through, 60);
    assert_eq!(Saved { see_through: 500, ..Saved::default() }.sane().see_through, 100);
    let old: Saved = serde_json::from_str(r#"{"tabs":[],"active":0}"#).unwrap();
    assert_eq!(old.see_through, 100, "a file from before the setting is opaque");
    assert_eq!(Saved::default().see_through, 100);
}

#[test]
fn a_mind_may_set_it_and_is_held_to_the_same_bounds() {
    let f = open();
    f.agent("set_opacity", json!({ "percent": 65 })).unwrap();
    assert_eq!(percent(&f), 65);
    assert!(f.agent("set_opacity", json!({ "percent": 10 })).is_err());
}

#[test]
fn a_setting_below_a_hundred_asks_for_a_window_that_shows_through_and_a_hundred_does_not() {
    use crate::see_through::{backend_has_alpha, note, wants_alpha, NEXT_OPEN};
    for p in MIN..FULL {
        assert!(wants_alpha(p), "{p}% starts on a renderer with alpha");
    }
    assert!(!wants_alpha(FULL), "exactly 100 leaves the session's renderer alone");
    assert!(!backend_has_alpha("winit-software"));
    for b in ["", "winit", "winit-femtovg"] {
        assert!(backend_has_alpha(b), "{b:?}");
    }
    // The slider never silently does nothing: below 100 on the software renderer it says when.
    assert_eq!(note(70, false), NEXT_OPEN);
    assert_eq!(note(100, false), "");
    assert_eq!(note(70, true), "");
}

#[test]
fn what_a_saved_file_asks_for_is_read_the_same_way_the_window_reads_it() {
    use crate::Terminal;
    let ask = |p: i64| <Terminal as App>::wants_alpha_window(&Saved { see_through: p, ..Saved::default() });
    assert!(ask(70));
    assert!(!ask(100));
    assert!(!ask(900), "a file out of range is held to 100 first");
    assert!(ask(1), "and to 60 at the other end");
    assert!(!<Terminal as App>::wants_alpha_window(&Saved::default()));
}

#[test]
fn describe_says_whether_the_setting_shows_now_or_at_the_next_open() {
    let f = open();
    f.act("set_opacity", json!({ "percent": 70 })).unwrap();
    assert_eq!(f.state()["see_through_shows"], json!("now"));
    f.app.model(|_| ());
}
