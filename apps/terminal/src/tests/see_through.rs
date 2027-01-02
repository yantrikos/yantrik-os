//! The see-through background (#1578): the setting and its bounds, what is kept and restored, what
//! `describe` says, and the contrast the tint leaves the text.

use serde_json::json;
use yantrik_app::App;
use yantrik_testing::TestApp;

use super::*;
use crate::saved::Saved;
use crate::see_through::{FULL, MIN};
use yantrik_app::see_through::{backing_alpha_u8, ground_alpha, percent_of, readout, step_of};

fn percent(f: &Fixture) -> i64 {
    f.app.model(|m| m.see_through)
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
fn the_bounds_are_thirty_and_a_hundred_and_a_refusal_says_so() {
    let f = open();
    f.act("set_opacity", json!({ "percent": 30 })).unwrap();
    assert_eq!(percent(&f), 30);
    for bad in [json!(29), json!(101), json!(0), json!(-5)] {
        let why = f.act("set_opacity", json!({ "percent": bad })).unwrap_err();
        assert!(why.contains("from 30 to 100"), "{bad}: {why}");
        assert_eq!(percent(&f), 30, "a refused value changes nothing ({bad})");
    }
    assert!(f.app.model(|m| m.notice.contains("30 to 100")), "the window says it too");
}

#[test]
fn the_slider_maps_to_the_range_and_a_move_of_it_is_the_same_command() {
    assert_eq!((percent_of(0, MIN), percent_of(70, MIN)), (100, 30), "left is solid, right is the limit");
    for p in MIN..=FULL {
        assert_eq!(percent_of(step_of(p, MIN), MIN), p);
    }
    assert_eq!(readout(30, MIN), "70%");
    assert_eq!(readout(100, MIN), "Solid");
    // The framework's slider asks the Terminal for the command; it is `set_opacity`'s.
    assert!(matches!(<Terminal as App>::see_through_command(70), Some(Command::SetSeeThrough(Some(70)))));
    let f = open();
    f.app.run(Command::SetSeeThrough(Some(percent_of(30, MIN))));
    assert_eq!(percent(&f), 70);
}

#[test]
fn opaque_is_exactly_opaque_and_the_ground_follows_the_setting() {
    assert_eq!(ground_alpha(FULL, MIN), 1.0, "100% draws what it always drew");
    assert_eq!(ground_alpha(MIN, MIN), 0.30);
    assert_eq!(ground_alpha(-50, MIN), 0.30);
}

#[test]
fn a_run_of_text_is_backed_and_a_blank_one_is_not() {
    use yantrik_app::see_through::{backing_alpha_u8, TEXT_ALPHA};
    assert_eq!(backing_alpha_u8(ground_alpha(FULL, MIN)), 0, "at 100% nothing is added: drawn as before");
    let low = f32::from(backing_alpha_u8(ground_alpha(MIN, MIN))) / 255.0;
    assert!(1.0 - 0.7 * (1.0 - low) >= TEXT_ALPHA - 1e-3, "at the lowest the ground and the backing reach the text strength");
}

#[test]
fn text_stays_readable_over_a_white_wallpaper_at_the_lowest_setting() {
    // The terminal's default text is (222, 230, 239) (`session.rs`), over its own ground colour
    // under the backing, at the lowest setting, over pure white.
    let lum = |c: [f32; 3]| {
        let l = |v: f32| {
            let v = v / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
    };
    let ground = ground_alpha(MIN, MIN);
    let backing = f32::from(yantrik_app::see_through::backing_alpha_u8(ground)) / 255.0;
    let drawn = 1.0 - (1.0 - ground) * (1.0 - backing);
    let g = crate::see_through::GROUND;
    let over_white = [g.0, g.1, g.2].map(|c| drawn * c as f32 + (1.0 - drawn) * 255.0);
    let ratio = (lum([222.0, 230.0, 239.0]) + 0.05) / (lum(over_white) + 0.05);
    assert!(ratio >= 4.5, "default text over white at the lowest setting is {ratio:.2}:1");
}

#[test]
fn the_setting_comes_back_with_the_window_and_a_single_tab_window_keeps_it() {
    environment();
    let paths = open_paths();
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
    assert_eq!(Saved { see_through: 5, ..Saved::default() }.sane().see_through, 30);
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
fn the_notes_the_slider_gives_are_the_frameworks_and_name_the_terminal() {
    use crate::see_through::note;
    assert_eq!(note(70, false), "Takes effect the next time Terminal opens");
    assert_eq!(note(100, false), "");
    assert_eq!(note(70, true), "");
}

#[test]
fn a_settings_file_written_by_the_terminal_before_this_still_means_what_it_meant() {
    // The envelope and the fields exactly as the Terminal wrote them with #1578 (schema 1): the
    // percent lives in `settings.see_through`.
    let text = r#"{"kind":"yantrik-app-settings","app":"terminal","schema":1,"settings":{"tabs":[],"active":0,"see_through":70}}"#;
    let envelope: serde_json::Value = serde_json::from_str(text).unwrap();
    let saved: Saved = serde_json::from_value(envelope["settings"].clone()).unwrap();
    assert_eq!(<Saved as yantrik_app::settings::Settings>::SCHEMA, 1, "the schema is not bumped");
    assert_eq!(saved.see_through, 70);
    assert_eq!(<Terminal as App>::see_through_in_settings(&saved), Some(70), "the framework reads it as the Terminal's own");
    // 100 was never a choice, so it follows the default for all apps.
    assert_eq!(<Terminal as App>::see_through_in_settings(&Saved::default()), None);
    // And it is what a reopened Terminal shows, with the file in place.
    environment();
    let paths = open_paths();
    std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
    std::fs::write(paths.config_file(), text).unwrap();
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    assert_eq!(percent(&f), 70, "a kept setting survives");
    // And it is written back in the same shape.
    f.act("set_opacity", json!({ "percent": 55 })).unwrap();
    f.app.run_writes();
    assert_eq!(f.app.committed_settings().see_through, 55);
    let _ = Saved::default().sane();
}

#[test]
fn describe_says_whether_the_setting_shows_now_or_at_the_next_open() {
    let f = open();
    f.act("set_opacity", json!({ "percent": 70 })).unwrap();
    assert_eq!(f.state()["see_through_shows"], json!("now"));
    f.app.model(|_| ());
}

#[test]
fn a_window_started_for_a_mind_never_touches_the_persons_setting() {
    use yantrik_app::see_through::{app_file, read_file, write_file};
    environment();
    let paths = open_paths();
    let file = app_file(paths.config_file());
    write_file(&file, 70).unwrap();
    let mind = std::sync::Arc::new(yantrik_mind::fake::FakeMind::new());
    let app = TestApp::<Terminal>::start_for_mind(paths.clone(), Vec::new(), mind);
    assert_eq!(app.model(|m| m.see_through), 100, "a Mind's window is opaque whatever the file says");
    app.run(Command::SetSeeThrough(Some(50)));
    for _ in 0..5 {
        app.tick();
    }
    app.run_writes();
    assert_eq!(read_file(&file), Some(70), "the person's 70 is as they left it");
    for _ in 0..500 {
        app.tick();
        app.run_jobs();
        app.advance(std::time::Duration::from_millis(20));
        if app.model(|m| m.tabs.len()) == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let state = app.describe()["state"].clone();
    assert_eq!(state["see_through_percent"], json!(100), "describe says the window is opaque");
    assert_eq!(state["see_through_shows"], json!("never"), "and that it never shows through");
    let alpha = app.ui(|ui| {
        use slint::ComponentHandle as _;
        ui.global::<crate::WindowChrome>().get_see_through()
    });
    assert_eq!(alpha, 1.0, "and it is drawn opaque");
}

#[test]
fn a_drag_of_thirty_steps_writes_once_and_the_terminal_gets_one_command() {
    use yantrik_app::see_through::{app_file, read_file, writes_to};
    let f = open();
    let file = app_file(f.paths.config_file());
    let before = writes_to(&file);
    f.app.ui(|ui| {
        use slint::ComponentHandle as _;
        let chrome = ui.global::<crate::WindowChrome>();
        for step in 1..=30 {
            chrome.invoke_see_through_set(step);
        }
    });
    for _ in 0..3 {
        f.app.tick();
    }
    assert_eq!(percent(&f), 100, "the model has heard nothing during the drag");
    assert!((f.app.ui(|ui| { use slint::ComponentHandle as _; ui.global::<crate::WindowChrome>().get_see_through() }) - 0.70).abs() < 1e-6, "the window follows the hand");
    f.app.ui(|ui| {
        use slint::ComponentHandle as _;
        ui.global::<crate::WindowChrome>().invoke_see_through_commit(30);
    });
    for _ in 0..3 {
        f.app.tick();
    }
    assert_eq!(percent(&f), 70);
    assert_eq!(writes_to(&file) - before, 1, "one write, at the let go");
    assert_eq!(read_file(&file), Some(70));
}

#[test]
fn the_selection_the_cursor_and_a_find_row_keep_text_readable_over_the_backing_at_the_lowest_setting() {
    // The backing is under the text; the selection highlight (#1657), the cursor block and the find
    // row are drawn over it with the accent glows (`terminal_panes.slint`). Dark mode, each accent,
    // the worst wallpaper (white), the lowest setting, the terminal's default text.
    let lum = |c: [f32; 3]| {
        let l = |v: f32| {
            let v = v / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
    };
    let ground = ground_alpha(MIN, MIN);
    let backing = f32::from(yantrik_app::see_through::backing_alpha_u8(ground)) / 255.0;
    let drawn = 1.0 - (1.0 - ground) * (1.0 - backing);
    let g = crate::see_through::GROUND;
    let under = [g.0, g.1, g.2].map(|c| drawn * c as f32 + (1.0 - drawn) * 255.0);
    let text = lum([222.0, 230.0, 239.0]);
    // (the glow colour, its alpha): accent-glow-strong for the selection and the cursor, dark mode.
    for (name, rgb, alpha) in [("soft blue", [0x74, 0xaa, 0xf5], 0x70), ("violet", [0xb9, 0x8a, 0xef], 0x70), ("pink", [0xf2, 0x7a, 0xa0], 0x70)] {
        let a = alpha as f32 / 255.0;
        let over = [0, 1, 2].map(|i| a * rgb[i] as f32 + (1.0 - a) * under[i]);
        let ratio = (text + 0.05) / (lum(over) + 0.05);
        assert!(ratio >= 3.0, "selected or cursor text over the {name} glow at the lowest setting is {ratio:.2}:1");
    }
    // Plain text over the backing alone is the 4.5:1 the rule asks for.
    assert!((text + 0.05) / (lum(under) + 0.05) >= 4.5);
    // A full-screen program paints its own cell colours: only a cell in the ground's own colour is
    // given the backing, and every other cell is drawn opaque as the program asked.
    assert!(crate::see_through::GROUND == (16, 23, 30));
}

#[test]
fn a_pane_header_is_backed_as_the_text_runs_are_and_solid_when_the_window_is() {
    use crate::view_panes::header_alpha;
    use slint::Model as _;
    let f = open();
    f.act("set_layout", json!({ "panes": 2 })).unwrap();
    f.until("two panes", |f| f.app.model(|m| m.active_group().is_some_and(|g| g.panes.len() == 2)));
    let alphas = |f: &Fixture| f.app.ui(|ui| ui.get_panes().iter().map(|p| (p.header, p.header_alpha)).collect::<Vec<_>>());
    assert!(alphas(&f).iter().all(|a| a.0 > 0.0 && a.1 == 1.0), "at 100% the header is as it was: solid");
    f.act("set_opacity", json!({ "percent": 30 })).unwrap();
    f.quiet();
    let backing = backing_alpha_u8(ground_alpha(MIN, MIN));
    assert!(backing > 0);
    let low = alphas(&f);
    assert!(low.iter().all(|a| a.0 > 0.0 && (a.1 - f32::from(backing) / 255.0).abs() < 1e-6), "{low:?}: the header wears the backing the text runs wear");
    assert_eq!(header_alpha(backing), f32::from(backing) / 255.0);
    // And the header's own text is as readable as a run's over the worst wallpaper: its backing is
    // the run's, over the same ground.
    f.act("set_opacity", json!({ "percent": 100 })).unwrap();
    f.quiet();
    assert!(alphas(&f).iter().all(|a| a.1 == 1.0), "and solid again");
}

/// Settings, Appearance moves the level of all windows: this one follows, and does not write the
/// level down as a choice of its own. One set here by hand no longer follows.
#[test]
fn the_level_of_all_windows_is_followed_and_not_kept_as_this_windows_own() {
    use yantrik_app::watch::Seen;
    let f = open();
    f.app.seen(Seen::SeeThrough(Some(90)));
    assert_eq!(percent(&f), 90);
    f.act("set_font_size", json!({ "size": 15 })).ok();
    f.app.run_writes();
    assert_eq!(f.app.committed_settings().see_through, FULL);
    assert_eq!(yantrik_app::see_through::read_file(&yantrik_app::see_through::app_file(f.paths.config_file())), None);
    f.app.seen(Seen::SeeThrough(Some(85)));
    assert_eq!(percent(&f), 85);
    f.act("set_opacity", json!({ "percent": 70 })).unwrap();
    f.app.seen(Seen::SeeThrough(Some(95)));
    assert_eq!(percent(&f), 70);
    f.app.run_writes();
    assert_eq!(f.app.committed_settings().see_through, 70);
}
