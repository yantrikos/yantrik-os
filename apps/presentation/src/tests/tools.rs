//! The window's tools through real presses: the list's drag, the keys, Save as, a slide's picture,
//! and the whole screen while presenting.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle as _, LogicalPosition, Model as _, SharedString};
use yantrik_testing::TestApp;

use super::{act, current, notice, outline, path_of, press, read_deck, scratch, settle, started, state, with_file};
use crate::command::{Command, WindowAction};
use crate::deck::{PICTURE, THEMES};
use crate::files::picker::{Choice, Wanted};
use crate::YPresent;

/// Slides A to D, the first selected, in a window of 1280 by 800 that has been drawn.
fn four() -> TestApp<YPresent> {
    let app = started();
    app.ui(|ui| ui.window().set_size(slint::PhysicalSize::new(1280, 800)));
    act(&app, "set_slide", json!({ "index": 0, "title": "A" })).unwrap();
    for title in ["B", "C", "D"] {
        act(&app, "add_slide", json!({ "title": title })).unwrap();
    }
    act(&app, "go_to", json!({ "index": 0 })).unwrap();
    drawn(&app);
    app
}

fn drawn(app: &TestApp<YPresent>) {
    for _ in 0..2 {
        app.ui(|ui| ui.window().take_snapshot().unwrap().width());
        app.ui(|_| slint::platform::update_timers_and_animations());
    }
}

fn send(app: &TestApp<YPresent>, event: WindowEvent) {
    app.ui(move |ui| ui.window().dispatch_event(event));
    settle(app);
    drawn(app);
}

/// A key, with others held. All at once: Slint keeps one record of what is held for every window on
/// the thread, and the windows of the tests beside this one are on it too.
fn key(app: &TestApp<YPresent>, held: &[Key], text: impl Into<SharedString>) {
    let (text, held): (SharedString, Vec<SharedString>) = (text.into(), held.iter().map(|k| (*k).into()).collect());
    app.ui(move |ui| {
        let down = held.iter().cloned().map(|text| WindowEvent::KeyPressed { text });
        let up = held.iter().cloned().map(|text| WindowEvent::KeyReleased { text });
        let own = [WindowEvent::KeyPressed { text: text.clone() }, WindowEvent::KeyReleased { text }];
        for event in down.chain(own).chain(up) {
            ui.window().dispatch_event(event);
        }
    });
    settle(app);
    drawn(app);
}

fn pick(app: &TestApp<YPresent>, choice: Choice) -> Arc<Mutex<Vec<Wanted>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    app.run(Command::UseAsk(Arc::new(move |wanted: &Wanted| {
        seen.lock().unwrap().push(wanted.clone());
        choice.clone()
    })));
    asked
}

fn picture(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("lake.png");
    image::RgbImage::from_pixel(460, 540, image::Rgb([10, 90, 200])).save(&path).unwrap();
    path
}

// ── The list ─────────────────────────────────────────────────────────

#[test]
fn a_slide_dragged_down_the_list_lands_where_it_is_let_go() {
    let app = four();
    // The first slide's middle, and the gap under the third: a row is 94 at this size.
    let at = |y: f32| LogicalPosition::new(110.0, y);
    let button = PointerEventButton::Left;
    send(&app, WindowEvent::PointerMoved { position: at(150.0) });
    send(&app, WindowEvent::PointerPressed { position: at(150.0), button });
    for y in [170.0, 250.0, 330.0, 395.0] {
        send(&app, WindowEvent::PointerMoved { position: at(y) });
    }
    send(&app, WindowEvent::PointerReleased { position: at(395.0), button });
    assert_eq!(outline(&app), vec!["B", "C", "A", "D"]);
    assert_eq!(current(&app), 2, "the slide that was carried is the one selected");

    // A press that does not travel selects.
    send(&app, WindowEvent::PointerMoved { position: at(150.0) });
    send(&app, WindowEvent::PointerPressed { position: at(150.0), button });
    send(&app, WindowEvent::PointerReleased { position: at(151.0), button });
    assert_eq!((current(&app), outline(&app)[0].as_str()), (0, "B"));
}

#[test]
fn a_slide_is_moved_by_key_and_the_arrows_walk_the_deck() {
    let app = four();
    key(&app, &[], Key::DownArrow);
    assert_eq!(current(&app), 1);
    key(&app, &[Key::Alt], Key::DownArrow);
    assert_eq!((outline(&app), current(&app)), (vec!["A".into(), "C".into(), "B".into(), "D".into()], 2));
    key(&app, &[Key::Alt], Key::UpArrow);
    assert_eq!(outline(&app), vec!["A", "B", "C", "D"]);
    key(&app, &[], Key::Delete);
    assert_eq!(outline(&app), vec!["A", "C", "D"]);
    key(&app, &[Key::Control], "z");
    assert_eq!(outline(&app), vec!["A", "B", "C", "D"]);
}

#[test]
fn a_drag_from_the_window_to_a_place_that_is_not_there_changes_nothing() {
    let app = four();
    press(&app, WindowAction::Move { from: 9, to: 0 });
    press(&app, WindowAction::Move { from: -1, to: 0 });
    assert_eq!(outline(&app), vec!["A", "B", "C", "D"]);
    assert!(notice(&app).contains("no such slide"), "{}", notice(&app));
}

#[test]
fn the_selected_slide_is_brought_into_the_list() {
    let app = four();
    for n in 0..30 {
        act(&app, "add_slide", json!({ "title": format!("s{n}") })).unwrap();
    }
    act(&app, "go_to", json!({ "index": 33 })).unwrap();
    drawn(&app);
    super::shots::screenshot(&app, "list-at-its-foot.png");
    // The last slide is at the foot of the list, and a press there keeps it.
    let position = LogicalPosition::new(110.0, 740.0);
    let button = PointerEventButton::Left;
    send(&app, WindowEvent::PointerMoved { position });
    send(&app, WindowEvent::PointerPressed { position, button });
    send(&app, WindowEvent::PointerReleased { position, button });
    assert_eq!(current(&app), 33);
}

/// The designed lines are not a picture of the text: a press in them is a press in the text, and
/// what is typed goes where the press was.
#[test]
fn a_press_in_the_points_puts_the_cursor_in_the_text_and_leaving_it_draws_them_again() {
    let app = four();
    act(&app, "set_slide", json!({ "index": 1, "body": "Mail: in order
Files: found" })).unwrap();
    act(&app, "go_to", json!({ "index": 1 })).unwrap();
    drawn(&app);
    let press_at = |x: f32, y: f32| {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        send(&app, WindowEvent::PointerMoved { position });
        send(&app, WindowEvent::PointerPressed { position, button });
        send(&app, WindowEvent::PointerReleased { position, button });
    };
    // Far to the right of the first line: its end.
    press_at(1000.0, 340.0);
    assert!(app.ui(|ui| ui.get_typing()), "the person is in the text");
    key(&app, &[], "!");
    assert_eq!(app.model(|m| m.deck().current_slide().body.clone()), "Mail: in order!
Files: found");
    key(&app, &[], Key::Escape);
    key(&app, &[], Key::DownArrow);
    assert_eq!(current(&app), 2, "out of the text, the arrows are the deck's again");
}

#[test]
fn the_wheel_scrolls_the_list_and_stops_at_its_ends() {
    let app = four();
    for n in 0..20 {
        act(&app, "add_slide", json!({ "title": format!("s{n}") })).unwrap();
    }
    act(&app, "go_to", json!({ "index": 0 })).unwrap();
    drawn(&app);
    let position = LogicalPosition::new(110.0, 150.0);
    let press_here = || {
        let button = PointerEventButton::Left;
        send(&app, WindowEvent::PointerPressed { position, button });
        send(&app, WindowEvent::PointerReleased { position, button });
        current(&app)
    };
    send(&app, WindowEvent::PointerMoved { position });
    send(&app, WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -94.0 * 3.0 });
    assert_eq!(press_here(), 3, "three rows down, the fourth slide is under the pointer");
    send(&app, WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 9_000.0 });
    assert_eq!(press_here(), 0);
}

// ── Save as ──────────────────────────────────────────────────────────

#[test]
fn save_as_asks_where_and_the_deck_lives_there_from_then_on() {
    let (app, first) = with_file("save-as", &["One"]);
    app.ui(|ui| ui.window().set_size(slint::PhysicalSize::new(1280, 800)));
    let there = scratch("save-as-there").join("copy");
    let asked = pick(&app, Choice::Chosen(there.clone()));
    key(&app, &[Key::Control, Key::Shift], "S");
    assert_eq!(*asked.lock().unwrap(), vec![Wanted::SaveAs(first.clone())], "its own place is suggested");
    let saved = there.with_extension("ydeck");
    assert_eq!(path_of(&app), Some(saved.clone()), "{}", notice(&app));
    assert_eq!(read_deck(&saved).slides.len(), 1);
    assert_eq!(app.ui(|ui| (ui.get_to_save(), ui.get_save_status().to_string())), (false, "Saved".to_string()));
}

#[test]
fn with_no_picker_to_ask_the_window_asks_for_the_path_itself() {
    let app = started();
    pick(&app, Choice::Unavailable("no session bus".into()));
    press(&app, WindowAction::SaveAs);
    assert!(app.ui(|ui| ui.get_path_question().contains("Save the deck as")));
    assert!(app.ui(|ui| ui.get_path_answer().ends_with("untitled.ydeck")), "a place is offered");
    press(&app, WindowAction::PathEntered("talk".into()));
    assert!(notice(&app).contains("whole path"), "{}", notice(&app));
    assert!(app.ui(|ui| !ui.get_path_question().is_empty()), "and it is still asked");
    let there = scratch("typed").join("talk.ydeck");
    press(&app, WindowAction::PathEntered(there.display().to_string()));
    assert_eq!(path_of(&app), Some(there));
    assert!(app.ui(|ui| ui.get_path_question().is_empty()));
    press(&app, WindowAction::SaveAs);
    press(&app, WindowAction::Escape);
    assert!(app.ui(|ui| ui.get_path_question().is_empty()), "Escape puts the question away");
}

// ── Pictures ─────────────────────────────────────────────────────────

fn shown_picture(app: &TestApp<YPresent>) -> (String, u32) {
    app.ui(|ui| {
        let row = ui.get_slides().row_data(ui.get_current_slide_index() as usize).unwrap();
        (row.picture_key.to_string(), row.picture.size().width)
    })
}

#[test]
fn a_picture_slide_shows_the_wallpaper_until_a_picture_is_chosen() {
    let app = started();
    act(&app, "add_slide", json!({ "title": "x", "body": "y", "layout": "picture" })).unwrap();
    assert_eq!(shown_picture(&app).0, "wallpaper");
    let file = picture(&scratch("chosen"));
    pick(&app, Choice::Chosen(file.clone()));
    press(&app, WindowAction::ChoosePicture);
    assert_eq!(shown_picture(&app), (file.display().to_string(), 460));
    assert_eq!(app.model(|m| m.deck().current_slide().picture.clone()), Some(file.display().to_string()));
    press(&app, WindowAction::UseWallpaper);
    assert_eq!(shown_picture(&app).0, "wallpaper");
    press(&app, WindowAction::Undo);
    assert_eq!(shown_picture(&app).0, file.display().to_string(), "and Undo brings it back");
    act(&app, "set_slide", json!({ "index": 1, "layout": "points" })).unwrap();
    assert_eq!(shown_picture(&app), (String::new(), 0), "only the picture layout has one");
    assert!(app.model(|m| m.pictures.files.is_empty()), "and it is let go");
}

#[test]
fn a_picture_that_is_gone_is_said_to_the_person_and_not_named_to_an_agent() {
    let app = started();
    act(&app, "add_slide", json!({ "title": "x", "layout": "picture" })).unwrap();
    let gone = scratch("gone").join("private-name.png");
    pick(&app, Choice::Chosen(gone.clone()));
    press(&app, WindowAction::ChoosePicture);
    assert!(notice(&app).contains("private-name.png"), "{}", notice(&app));
    assert_eq!(shown_picture(&app).0, "wallpaper");
    let heard = app.describe_as_agent("agent")["state"]["notice"].to_string();
    assert!(!heard.contains("private-name"), "{heard}");
    assert_eq!(app.jobs_waiting(), 0, "and it is not asked for again and again");
}

#[test]
fn the_picture_theme_asks_for_the_wallpaper_and_the_others_do_not() {
    let app = started();
    assert!(app.model(|m| m.pictures.wallpaper.is_none()));
    let dawn = THEMES.iter().position(|t| t.picture).unwrap() as i32;
    app.ui(move |ui| ui.invoke_set_theme(dawn));
    settle(&app);
    assert!(app.ui(|ui| ui.get_slide_ground().size().width) > 0);
    assert_eq!(state(&app)["theme"], "Dawn");
    assert_eq!(PICTURE, 5);
}

#[test]
fn with_no_wallpaper_the_picture_theme_keeps_its_plain_ground() {
    let app = started();
    app.run(Command::UseWallpaper(String::new()));
    app.ui(|ui| ui.invoke_set_theme(2));
    settle(&app);
    assert_eq!(app.ui(|ui| ui.get_slide_ground().size().width), 0);
    assert_eq!(notice(&app), "", "a plain colour is a choice, not a fault");
}

// ── What the window says ─────────────────────────────────────────────

#[test]
fn save_is_a_word_when_there_is_nothing_to_save_and_undo_is_off_when_there_is_nothing_to_undo() {
    let (app, _) = with_file("word", &["One"]);
    let said = |app: &TestApp<YPresent>| app.ui(|ui| (ui.get_to_save(), ui.get_can_undo(), ui.get_can_redo()));
    assert_eq!(said(&app), (false, false, false));
    super::type_notes(&app, "one two three");
    assert_eq!(said(&app), (true, true, false));
    assert_eq!(app.ui(|ui| ui.get_notes_words().to_string()), "3 words");
    press(&app, WindowAction::Undo);
    assert_eq!(said(&app), (false, false, true));
    assert_eq!(app.ui(|ui| ui.get_notes_words().to_string()), "");
}

#[test]
fn presenting_fills_the_screen_and_escape_gives_the_window_back() {
    let app = four();
    assert!(!app.ui(|ui| ui.window().is_fullscreen()));
    key(&app, &[], Key::F5);
    assert!(app.ui(|ui| ui.get_is_presenting() && ui.window().is_fullscreen()));
    key(&app, &[], " ");
    assert_eq!(current(&app), 1);
    key(&app, &[], Key::Escape);
    assert!(!app.ui(|ui| ui.get_is_presenting() || ui.window().is_fullscreen()));
    act(&app, "presenter_view", json!({ "mode": "on" })).unwrap();
    assert!(app.ui(|ui| ui.window().is_fullscreen()), "a Mind's act is the same");
}

// ── Presenting ───────────────────────────────────────────────────────

/// The line with the keys, the two buttons, and the speaker's panel: what is on the screen now.
fn over_the_slide(app: &TestApp<YPresent>) -> (bool, bool, bool) {
    app.ui(|ui| (ui.get_present_hint(), ui.get_present_controls(), ui.get_speaker_panel()))
}

#[test]
fn the_audience_sees_the_slide_alone() {
    let app = four();
    let time = app.still_time();
    let pass = |ms: u64| {
        time.pass(Duration::from_millis(ms));
        drawn(&app);
    };
    // Every word of the window about the pointer, in order.
    let heard = Arc::new(Mutex::new(Vec::new()));
    let said = heard.clone();
    app.ui(move |ui| ui.on_pointer_wanted(move |shown| said.lock().unwrap().push(shown)));

    key(&app, &[], Key::F5);
    assert_eq!(over_the_slide(&app), (true, false, false), "for a moment, the two keys are named");
    assert_eq!(*heard.lock().unwrap(), [false], "and the pointer is gone");
    pass(3200);
    assert_eq!(over_the_slide(&app), (false, false, false), "then nothing but the slide");

    // Where the pointer was left is not a move; a move is.
    let at = |x: f32, y: f32| WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) };
    send(&app, at(600.0, 300.0));
    assert_eq!(over_the_slide(&app), (false, false, false));
    send(&app, at(640.0, 320.0));
    assert_eq!(over_the_slide(&app), (false, true, false));
    assert_eq!(*heard.lock().unwrap(), [false, true]);
    // A move while they show keeps them for three seconds more.
    pass(2000);
    send(&app, at(660.0, 330.0));
    pass(2000);
    assert!(over_the_slide(&app).1, "still there two seconds after the last move");
    pass(1500);
    assert_eq!(over_the_slide(&app), (false, false, false));
    assert_eq!(*heard.lock().unwrap(), [false, true, false]);

    // Going on by key brings nothing up.
    key(&app, &[], " ");
    assert_eq!((current(&app), over_the_slide(&app)), (1, (false, false, false)));
    key(&app, &[], Key::Escape);
    assert_eq!(heard.lock().unwrap().last(), Some(&true), "and the window has its pointer again");
}

#[test]
fn the_speakers_panel_comes_and_goes_and_every_start_is_without_it() {
    let app = four();
    let _time = app.still_time();
    key(&app, &[], Key::F5);
    key(&app, &[], "n");
    assert!(over_the_slide(&app).2);
    let small = app.ui(|ui| ui.get_presented_width());
    key(&app, &[], "N");
    assert!(!over_the_slide(&app).2 && app.ui(|ui| ui.get_presented_width()) > small);

    // By the button beside End; the keys stay the deck's.
    let at = |x: f32, y: f32| LogicalPosition::new(x, y);
    send(&app, WindowEvent::PointerMoved { position: at(600.0, 300.0) });
    let (position, button) = (at(1120.0, 760.0), PointerEventButton::Left);
    send(&app, WindowEvent::PointerMoved { position });
    assert!(over_the_slide(&app).1);
    send(&app, WindowEvent::PointerPressed { position, button });
    send(&app, WindowEvent::PointerReleased { position, button });
    assert_eq!((over_the_slide(&app).1, over_the_slide(&app).2), (false, true), "the panel has the two buttons now");
    assert_eq!(current(&app), 0, "a press on a button is not a press on the slide");
    key(&app, &[], " ");
    assert_eq!((current(&app), over_the_slide(&app).2), (1, true), "Space is the next slide, not the button again");

    key(&app, &[], Key::Escape);
    key(&app, &[], Key::F5);
    assert!(!over_the_slide(&app).2, "the next audience does not see them either");
}
