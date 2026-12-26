//! Resident through the framework: the window, the timer and what a Mind may read. The rules of the day itself are
//! in `model_tests.rs`; the line that carries it is tested in `yantrik-resident-wire`.

use std::time::Duration;
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_river::{Day, Kind, Moment};
use slint::{ComponentHandle as _, Model as _};
use yantrik_testing::TestApp;

use crate::{Command, Resident};

fn day() -> Frame {
    Frame {
        seq: 1,
        day: Day { now: 600.0, flow: [0.4; 96], moments: vec![Moment { at: 540.0, kind: Kind::Meeting, waits: false }] },
        lines: vec!["Therapy with Dr. Rao, 09:00 to 10:00.".into()],
        names: vec!["Therapy".into()],
        ends: vec![Some(600.0)],
        carried: vec![false; 1],
        more: vec![String::new()],
        opens: vec![0],
        unreadable: vec![],
        summary: "1 on record for today.".into(),
        reduce_motion: false,
        openable: vec![true],
    }
}

fn started() -> (TestApp<Resident>, usize) {
    let app = TestApp::<Resident>::start();
    // A small window: a debug build draws a full-size picture slowly, and the timer test draws a thousand.
    app.run(Command::Size(160, 100));
    let base = app.timers_armed();
    (app, base)
}

#[test]
fn started_without_a_pipe_it_says_so_and_draws_nothing() {
    let (app, base) = started();
    assert_eq!(app.ui(|ui| ui.get_sentence().to_string()), "Open Resident from the launcher.");
    assert!(!app.ui(|ui| ui.get_has_picture()), "no record, no light");
    assert_eq!(app.timers_armed(), base, "nothing runs");
    assert_eq!(app.describe()["summary"], "Resident — not started from the launcher");
}

#[test]
fn escape_leaves_at_once_and_super_does_not() {
    let (app, _) = started();
    app.run(Command::Key { name: "super".into(), shift: false });
    assert!(app.exit_reason().is_none());
    app.run(Command::Key { name: "escape".into(), shift: false });
    assert!(app.exit_reason().is_some());
}

#[test]
fn a_day_from_the_shell_is_drawn_listed_and_said() {
    let (app, _) = started();
    app.run(Command::Size(640, 400));
    app.run(Command::Heard(Heard::Day(day())));
    assert!(app.ui(|ui| ui.get_has_picture()));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 1);
    assert_eq!(app.ui(|ui| ui.get_sentence().to_string()), "Nothing more today.", "the eye is at now and the knot is behind it; the count is never the sentence");
    assert_eq!(app.ui(|ui| ui.get_time().to_string()), "10:00");
    assert!(!app.ui(|ui| ui.get_can_open()));
    app.run(Command::Choose(0));
    assert_eq!(app.ui(|ui| ui.get_sentence().to_string()), "Therapy with Dr. Rao, 09:00 to 10:00.");
    assert!(app.ui(|ui| ui.get_can_open()), "one button that opens the real thing");
}

#[test]
fn a_mind_is_told_that_it_is_open_and_at_what_hour_and_none_of_the_lines() {
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Choose(0));
    let d = app.describe();
    assert_eq!(d["state"]["open"], true);
    assert_ne!(d["state"]["hour"], "09:00", "an event's own time is the person's, not a mind's");
    let all = d.to_string();
    assert!(!all.contains("09:00"), "{all}");
    assert!(!all.contains("Therapy") && !all.contains("Rao"), "{all}");
}

#[test]
fn private_mode_empties_the_window_and_the_description() {
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Private(true));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 0);
    let said = app.ui(|ui| ui.get_sentence().to_string());
    assert_eq!(said, "Private mode is on. Nothing of your day is shown.");
    assert!(!app.describe().to_string().contains("Therapy"));
}

#[test]
fn the_timer_follows_the_pace_and_nothing_runs_when_still() {
    let (app, base) = started();
    app.run(Command::Heard(Heard::Day(day())));
    assert_eq!(app.timers_armed(), base + 1, "drifting: one timer");
    app.advance(Duration::from_secs(25));
    assert_eq!(app.model(|m| m.pace()), crate::model::Pace::Drifting);
    app.advance(Duration::from_secs(120));
    assert_eq!(app.model(|m| m.pace()), crate::model::Pace::Still);
    assert_eq!(app.timers_armed(), base, "after a minute without a touch: a still picture, no timer");
    app.run(Command::Key { name: "left".into(), shift: false });
    assert_eq!(app.timers_armed(), base + 1, "a touch wakes it");
    app.run(Command::Focus(false));
    assert_eq!(app.timers_armed(), base, "covered: nothing runs");
}

#[test]
fn a_closed_pipe_leaves_the_last_picture_and_stops_the_timer() {
    let (app, base) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Heard(Heard::Closed));
    assert_eq!(app.timers_armed(), base + 1, "only the one timer that ends it");
    assert!(app.ui(|ui| ui.get_has_picture()));
    assert_eq!(app.ui(|ui| ui.get_sentence().to_string()), "This is how it was at 10:00.");
}

#[test]
fn without_its_pipe_for_a_minute_it_closes_itself() {
    // The shell restarted: the pipe closed, and nobody will write or switch it off from the other end.
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Heard(Heard::Closed));
    app.advance(Duration::from_secs(59));
    assert!(app.exit_reason().is_none(), "the last picture stays for a minute");
    app.advance(Duration::from_secs(2));
    assert!(app.exit_reason().is_some(), "and then it is gone");
}

#[test]
fn a_day_that_comes_after_private_waits_for_the_shells_live() {
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Heard(Heard::Private));
    let mut later = day();
    later.seq = 2;
    app.run(Command::Heard(Heard::Day(later.clone())));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 0, "no day after private until `live`");
    assert!(!app.describe().to_string().contains("Therapy"));
    app.run(Command::Heard(Heard::Live));
    later.seq = 3;
    app.run(Command::Heard(Heard::Day(later)));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 1);
}

#[test]
fn a_window_that_lost_the_keyboard_is_covered_and_one_that_has_it_flows() {
    let (app, base) = started();
    app.run(Command::Heard(Heard::Day(day())));
    assert_eq!(app.timers_armed(), base + 1);
    app.run(Command::Focus(false));
    assert_eq!(app.model(|m| m.pace()), crate::model::Pace::Still);
    app.run(Command::Focus(true));
    assert_eq!(app.timers_armed(), base + 1);
}

/// The text between the braces that follow `start` in `text`.
fn block<'a>(text: &'a str, start: &str) -> &'a str {
    let from = text.find(start).unwrap_or_else(|| panic!("{start}")) + start.len();
    let mut depth = 1;
    for (i, c) in text[from..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[from..from + i];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced");
}

#[test]
fn the_key_handler_is_around_everything_so_escape_leaves_from_the_list_and_the_button_too() {
    let ui = include_str!("../ui/app.slint");
    let keys = block(ui, "keys := FocusScope {");
    for inside in ["Key.Escape", "Knots of today", "YButton", "root.sentence", "root.time", "TouchArea"] {
        assert!(keys.contains(inside), "{inside} must be inside the one FocusScope that handles keys");
    }
    // The list's own scopes pass what they do not use on, so Esc reaches the scope around them.
    let row = block(ui, "knots := FocusScope {");
    assert!(row.contains("return reject;"));
    assert!(!row.contains("Key.Escape"));
    assert!(!ui.contains("Key.Meta"), "the desktop's own shortcuts begin with Super");
}

/// Round 3, B2 and B3: the picture is the page. No band across the bottom, names at the knots, a list that comes on Tab or at
/// the right edge, and a big light clock at the left that is gold at now.
#[test]
fn the_picture_is_the_page_names_on_the_water_the_list_on_demand_and_a_clock() {
    let ui = include_str!("../ui/app.slint");
    assert!(!ui.contains("Theme.bg-deep.with-alpha(0.55)"), "no dark band across the bottom");
    assert!(ui.contains("@linear-gradient(180deg, transparent 0%"), "the text stands on the water with a soft fade");
    assert!(ui.contains("for l in root.labels"), "names stand at their knots");
    assert!(ui.contains("l.warm ? Theme.amber"), "what waits is warm");
    assert!(ui.contains("opacity: root.list-shown ? 1 : 0;"), "the list is seen only on demand");
    let shown = ui.lines().find(|l| l.contains("property <bool> list-shown")).expect("list-shown");
    assert!(shown.contains("edge.has-hover") && shown.contains("knots.has-focus"), "at the right edge, or when Tab reaches it: {shown}");
    assert!(ui.contains("font-weight: 200") && ui.contains("root.at-now ? Theme.amber-light"), "big and light, gold at now");
}

#[test]
fn names_and_the_gold_clock_reach_the_window() {
    let (app, _) = started();
    app.run(Command::Size(640, 400));
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Key { name: "left".into(), shift: false });
    assert_eq!(app.ui(|ui| ui.get_labels().row_count()), 1, "the one knot is within reach of the eye and is named");
    assert!(!app.ui(|ui| ui.get_at_now()), "the eye was moved off now");
    app.run(Command::Key { name: "home".into(), shift: false });
    assert!(app.ui(|ui| ui.get_at_now()), "back at now it is gold");
}

#[test]
fn the_window_asks_for_the_whole_screen_and_leaves_through_one_key_it_names_and_has_its_words_as_text() {
    let ui = include_str!("../ui/app.slint");
    assert!(ui.contains("full-screen: true;"));
    assert!(ui.contains("Key.Escape") && ui.contains("text: root.hint;"), "the way out is said by the hint");
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    assert_eq!(app.ui(|ui| ui.get_hint().to_string()), "Type to plan a trip · Esc for the desktop");
    assert!(ui.contains("accessible-role: list;") && ui.contains("accessible-role: button;"), "the knots are a list, reachable with Tab");
    assert!(ui.contains("accessible-role: text;"), "the words are text for the screen reader, not pixels");
}

#[test]
fn it_reads_no_file_opens_no_socket_and_draws_no_example_day() {
    let src = [include_str!("lib.rs"), include_str!("model.rs"), include_str!("model/ask.rs"), include_str!("update.rs"), include_str!("view.rs")].join("\n");
    let prod: String = src.split("#[cfg(test)]").next().unwrap().to_string();
    for forbidden in ["std::fs::read", "File::open", "UnixStream", "TcpStream", "service::client", "describe shell", "receipts"] {
        assert!(!prod.contains(forbidden), "{forbidden}");
    }
    assert!(!prod.contains("Standup") && !prod.contains("example"), "no example data in the app");
}

/// `present` and `launch` are the framework's, given to every app: Resident adds none.
#[test]
fn it_has_no_action_at_all_which_is_why_it_has_no_kinds_to_declare() {
    let d = TestApp::<Resident>::start().describe();
    let none = d["actions"].as_array().map_or(true, |a| a.iter().all(|x| matches!(x["name"].as_str(), Some("present" | "launch")) || x["shell_only"] == true));
    assert!(none, "an action would need a kind (and Resident off NOT_YET_DECLARED): {}", d["actions"]);
}

/// More knots than the list's height holds, so that the list could scroll.
fn day_of_twelve() -> Frame {
    let mut f = day();
    let n = 12;
    f.day.moments = (0..n).map(|i| Moment { at: 100.0 + 60.0 * i as f32, kind: Kind::Made, waits: false }).collect();
    f.lines = (0..n).map(|i| format!("Thing {i} was made.")).collect();
    f.names = (0..n).map(|i| format!("Thing {i}")).collect();
    f.ends = vec![None; n];
    f.carried = vec![false; n];
    f.more = vec![String::new(); n];
    f.opens = (0..n as u32).collect();
    f.openable = vec![true; n];
    f
}

/// Round 4, A1: the list, unseen, is not there for the hand. A wheel or a click over it reaches the river.
fn over_the_list() -> (TestApp<Resident>, slint::LogicalPosition) {
    let (app, _) = started();
    app.run(Command::Size(640, 400));
    app.ui(|ui| ui.window().set_size(slint::PhysicalSize::new(640, 400)));
    // More knots than the list's height holds, so that the list could scroll.
    let f = day_of_twelve();
    app.run(Command::Heard(Heard::Day(f)));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 12);
    // Inside the list's rectangle (x from 640 - 320 - 16, y from 16, rows 34 high), clear of the right edge's strip.
    (app, slint::LogicalPosition::new(640.0 - 160.0, 16.0 + 17.0))
}

#[test]
fn a_wheel_over_the_unseen_list_moves_the_eye() {
    let (app, at) = over_the_list();
    assert!(!app.ui(|ui| ui.get_list_shown()));
    let before = app.ui(|ui| ui.get_time().to_string());
    app.ui(move |ui| {
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at });
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -60.0 });
    });
    assert_ne!(app.ui(|ui| ui.get_time().to_string()), before, "the wheel reached the river");
}

#[test]
fn a_click_over_the_unseen_list_reaches_the_river_and_does_not_take_the_keyboard() {
    let (app, at) = over_the_list();
    assert!(!app.ui(|ui| ui.get_list_shown()));
    app.ui(move |ui| {
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at });
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left });
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position: at, button: slint::platform::PointerEventButton::Left });
    });
    assert!(!app.ui(|ui| ui.get_list_focused()), "a row did not take the keyboard from a click on what is unseen");
    assert!(!app.ui(|ui| ui.get_list_shown()), "and the list did not come up");
}

#[test]
fn a_row_that_disappears_while_held_or_hovered_does_not_keep_the_list_open() {
    let (app, _) = over_the_list();
    let point = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
    // The pointer comes in at the right edge (the list is brought) and rests on a row.
    app.ui(move |ui| {
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: point(630.0, 33.0) });
    });
    // The list opens over the fade's time; only then is a row there to rest on.
    std::thread::sleep(Duration::from_millis(600));
    app.ui(move |ui| {
        slint::platform::update_timers_and_animations();
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: point(480.0, 33.0) });
    });
    assert!(app.ui(|ui| ui.get_list_shown()), "a row is under the pointer");
    // Private mode takes every row away at once; the pointer moves off to the river.
    app.run(Command::Heard(Heard::Private));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 0);
    app.ui(move |ui| ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: point(100.0, 200.0) }));
    assert!(!app.ui(|ui| ui.get_list_shown()));
    app.run(Command::Heard(Heard::Live));
    app.run(Command::Heard(Heard::Day(day())));
    assert_eq!(app.ui(|ui| ui.get_rows().row_count()), 1);
    assert!(!app.ui(|ui| ui.get_list_shown()), "the list is not open when the day comes back");
}

/// Round 5: real keys on the window, as a person presses them.
fn press(app: &TestApp<Resident>, text: impl Into<slint::SharedString>) {
    let text: slint::SharedString = text.into();
    app.ui(move |ui| {
        ui.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        ui.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    });
}

fn with_keyboard() -> TestApp<Resident> {
    let (app, _) = over_the_list();
    app.ui(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true)));
    app
}

#[test]
fn tab_reaches_the_list_at_the_knot_after_the_eye_the_arrows_walk_it_and_enter_comes_closer() {
    use slint::platform::Key;
    let app = with_keyboard();
    press(&app, Key::Tab);
    assert!(app.ui(|ui| ui.get_list_focused() && ui.get_list_shown()));
    // The eye is at 10:00 (600); the knots are at 100, 160, ... 640 is the tenth.
    assert_eq!(app.ui(|ui| ui.get_list_current()), 9);
    press(&app, Key::UpArrow);
    press(&app, Key::UpArrow);
    press(&app, Key::DownArrow);
    press(&app, Key::Return);
    assert_eq!(app.model(|m| m.selected()), Some(8));
    for _ in 0..30 {
        press(&app, Key::DownArrow);
    }
    assert_eq!(app.ui(|ui| ui.get_list_current()), 11, "it ends at the last");
}

#[test]
fn escape_leaves_wherever_tab_and_shift_tab_have_put_the_keyboard() {
    use slint::platform::Key;
    for keys in [vec![Key::Tab], vec![Key::Backtab], vec![Key::Tab, Key::Tab], vec![Key::Tab, Key::Backtab], vec![Key::Backtab, Key::Backtab, Key::Backtab]] {
        let app = with_keyboard();
        for k in &keys {
            press(&app, *k);
        }
        press(&app, Key::Escape);
        assert!(app.exit_reason().is_some(), "after {} keys", keys.len());
    }
}

#[test]
fn the_keyboard_is_not_lost_when_open_goes_away_behind_another_window() {
    use slint::platform::Key;
    let app = with_keyboard();
    let settle = |on: Option<bool>| {
        app.ui(move |ui| {
            if let Some(on) = on {
                ui.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(on));
            }
            slint::platform::update_timers_and_animations();
        })
    };
    app.run(Command::Choose(3));
    press(&app, Key::Tab);
    press(&app, Key::Tab);
    assert!(app.ui(|ui| ui.get_can_open() && !ui.get_list_focused()), "on the button");
    settle(Some(false));
    app.run(Command::Heard(Heard::Private));
    settle(None);
    settle(Some(true));
    press(&app, Key::Escape);
    assert!(app.exit_reason().is_some());
}

#[test]
fn the_marked_row_stays_on_its_knot_when_one_is_added_above() {
    use slint::platform::Key;
    let app = with_keyboard();
    press(&app, Key::Tab);
    let at = app.ui(|ui| ui.get_list_current());
    let mut f = day();
    let n = 13;
    f.seq = 2;
    f.day.moments = (0..n).map(|i| Moment { at: 40.0 + 60.0 * i as f32, kind: Kind::Made, waits: false }).collect();
    f.lines = std::iter::once("New.".to_string()).chain((0..n - 1).map(|i| format!("Thing {i} was made."))).collect();
    f.names = f.lines.clone();
    f.ends = vec![None; n];
    f.carried = vec![false; n];
    f.more = vec![String::new(); n];
    f.opens = (0..n as u32).collect();
    f.openable = vec![true; n];
    app.run(Command::Heard(Heard::Day(f)));
    assert_eq!(app.ui(|ui| ui.get_list_current()), at + 1);
}

#[test]
fn a_row_is_not_marked_chosen_after_the_eye_has_travelled_on() {
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    app.run(Command::Choose(0));
    assert!(app.ui(|ui| ui.get_rows().row_data(0).unwrap().chosen));
    app.run(Command::Wheel(-60.0));
    assert!(!app.ui(|ui| ui.get_rows().row_data(0).unwrap().chosen));
}

#[test]
fn when_the_open_button_or_the_rows_go_away_the_keyboard_is_not_lost() {
    use slint::platform::Key;
    // Chosen, Tab to the button, and travel on: the button is gone.
    let app = with_keyboard();
    app.run(Command::Choose(3));
    press(&app, Key::Tab);
    press(&app, Key::Tab);
    assert!(app.ui(|ui| ui.get_can_open() && !ui.get_list_focused()), "on the button");
    press(&app, Key::RightArrow);
    assert!(!app.ui(|ui| ui.get_can_open()));
    app.ui(|_| slint::platform::update_timers_and_animations());
    press(&app, Key::Escape);
    assert!(app.exit_reason().is_some());
    // On the list, and Private mode takes the rows away.
    let app = with_keyboard();
    press(&app, Key::Tab);
    app.run(Command::Heard(Heard::Private));
    app.ui(|_| slint::platform::update_timers_and_animations());
    assert!(!app.ui(|ui| ui.get_list_shown()));
    press(&app, Key::Escape);
    assert!(app.exit_reason().is_some());
}

#[test]
fn the_keyboard_is_counted_only_while_the_window_is_active() {
    // Behind another window the button goes away and the app gives the keyboard to the river (`keys.focus()`): Slint
    // then says the river has it. The window is not the active one, so the app does not have it, and does not draw.
    let (app, _) = over_the_list();
    let base = app.timers_armed();
    // Slint tells of a change at its next turn, which a test takes itself: without it, this passed only when another
    // test on the same UI thread took one in between.
    let active = |on: bool| {
        app.ui(move |ui| {
            ui.global::<crate::WindowChrome>().set_active(on);
            slint::platform::update_timers_and_animations();
        })
    };
    assert_ne!(app.model(|m| m.pace()), crate::model::Pace::Still, "active and open: it flows");
    active(false);
    assert_eq!(app.model(|m| m.pace()), crate::model::Pace::Still, "not the active window: covered");
    app.run(Command::Choose(3));
    app.run(Command::Wheel(-60.0));
    app.ui(|_| slint::platform::update_timers_and_animations());
    assert_eq!(app.model(|m| m.pace()), crate::model::Pace::Still, "the button came and went behind another window: still covered");
    active(true);
    assert_ne!(app.model(|m| m.pace()), crate::model::Pace::Still, "active again: it flows");
    assert_eq!(app.timers_armed(), base, "and the timer is the one it had");
}

#[test]
fn the_list_scrolls_with_the_marked_row_when_a_knot_is_added_above_it() {
    use slint::platform::Key;
    let (app, _) = over_the_list();
    app.ui(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true)));
    press(&app, Key::Tab);
    for _ in 0..20 {
        press(&app, Key::DownArrow);
    }
    let last = app.ui(|ui| ui.get_rows().row_count()) as i32 - 1;
    assert_eq!(app.ui(|ui| ui.get_list_current()), last, "at the bottom");
    // A knot is added above it: every row moves down by one, and the marked row stays on its own knot.
    let mut f = day();
    let n = 13;
    f.day.moments = (0..n).map(|i| Moment { at: 40.0 + 60.0 * i as f32, kind: Kind::Made, waits: false }).collect();
    f.lines = (0..n).map(|i| if i == 0 { "A new thing was made.".to_string() } else { format!("Thing {} was made.", i - 1) }).collect();
    f.names = (0..n).map(|i| if i == 0 { "A new thing".to_string() } else { format!("Thing {}", i - 1) }).collect();
    f.ends = vec![None; n];
    f.carried = vec![false; n];
    f.more = vec![String::new(); n];
    f.opens = (0..n as u32).collect();
    f.openable = vec![true; n];
    f.seq = 2;
    app.run(Command::Heard(Heard::Day(f)));
    let current = app.ui(|ui| ui.get_list_current());
    assert_eq!(current, last + 1, "the mark went with its knot");
    let (y, height) = app.ui(|ui| (ui.get_list_viewport_y(), ui.get_list_view_height()));
    let (top, bottom) = (current as f32 * 34.0 + y, (current as f32 + 1.0) * 34.0 + y);
    assert!(top >= 0.0 && bottom <= height, "the marked row is in view: {top}..{bottom} of {height}");
}

#[test]
fn the_list_stays_where_the_person_scrolled_it_when_the_same_day_comes_again() {
    use slint::platform::Key;
    let (app, at) = over_the_list();
    app.ui(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true)));
    press(&app, Key::Tab);
    assert!(app.ui(|ui| ui.get_list_focused()), "the list has the keyboard");
    // The mark goes to the first row, then the wheel scrolls the list: the marked row is above the view.
    for _ in 0..12 {
        press(&app, Key::UpArrow);
    }
    assert_eq!(app.ui(|ui| ui.get_list_current()), 0);
    app.ui(move |ui| {
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at });
        ui.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -100.0 });
    });
    let scrolled = app.ui(|ui| ui.get_list_viewport_y());
    assert!(scrolled < 0.0, "the wheel scrolled the list: {scrolled}");
    // The day comes again every 30 s, the same: the place is kept, the marked row is not dragged back.
    for seq in 2..5 {
        let mut again = day_of_twelve();
        again.seq = seq;
        again.day.now = 600.0 + seq as f32;
        app.run(Command::Heard(Heard::Day(again)));
        assert_eq!(app.ui(|ui| ui.get_list_viewport_y()), scrolled, "the same day sent again (seq {seq}) kept the place");
    }
}

#[test]
fn what_is_typed_and_what_is_found_reach_the_window_but_never_a_mind() {
    let (app, _) = started();
    app.run(Command::Heard(Heard::Day(day())));
    for c in "Bangalore trip".chars() {
        app.run(Command::Text(c.to_string()));
    }
    assert!(app.ui(|ui| ui.get_typing()));
    assert_eq!(app.ui(|ui| ui.get_entry_before().to_string()), "Bangalore trip");
    assert_eq!(app.ui(|ui| ui.get_prompt().to_string()), "What are you planning?");
    assert_eq!(app.ui(|ui| ui.get_hint().to_string()), "Enter to look · Esc to close the line");
    let seen = app.describe().to_string();
    assert!(!seen.contains("Bangalore"), "{seen}");
    assert_eq!(app.describe()["state"]["asking"], true);
    app.run(Command::Key { name: "escape".into(), shift: false });
    assert!(!app.ui(|ui| ui.get_typing()));
    assert!(app.exit_reason().is_none(), "Esc closed the line and did not leave");
    app.run(Command::Private(true));
    assert!(!app.ui(|ui| ui.get_typing()) && app.ui(|ui| ui.get_entry_before().is_empty()));
}

#[test]
fn with_the_list_focused_letters_the_space_and_enter_belong_to_the_line_once_it_is_open() {
    use slint::platform::Key;
    let app = with_keyboard();
    press(&app, Key::Tab);
    assert!(app.ui(|ui| ui.get_list_focused()));
    // A letter opens the line even from the list.
    press(&app, "g");
    assert!(app.ui(|ui| ui.get_typing()));
    assert_eq!(app.ui(|ui| ui.get_entry_before().to_string()), "g");
    // The space is a space of the line, not a row chosen.
    let chosen = app.model(|m| m.selected());
    press(&app, " ");
    press(&app, "o");
    press(&app, "a");
    assert_eq!(app.ui(|ui| ui.get_entry_before().to_string()), "g oa");
    assert_eq!(app.model(|m| m.selected()), chosen, "no knot was chosen by the space");
    // The arrows up and down are not the list's while the line is open either.
    let at = app.ui(|ui| ui.get_list_current());
    press(&app, Key::UpArrow);
    assert_eq!(app.ui(|ui| ui.get_list_current()), at);
    // Enter looks.
    press(&app, Key::Return);
    assert!(app.model(|m| m.looking()), "Enter looked");
    assert!(!app.ui(|ui| ui.get_typing()));
    assert_eq!(app.model(|m| m.selected()), chosen, "and chose no row");
}
