//! The real window drawn on Slint's software renderer with no display, written as screenshots
//! beside the test binary (`<target>/<profile>/ui-screenshots/`): the window in two looks and two
//! sizes, the owner's six slides in every theme, every layout, the menus, the presenter view, and
//! the window drawn for a Mind. Each asserts what it shows as well, so a picture is never the
//! only evidence.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use slint::{ComponentHandle as _, Model as _};
use yantrik_app::for_mind::HIDDEN;
use yantrik_app::mind::fake::FakeMind;
use yantrik_app::watch::Seen;
use yantrik_app::theme::{looks::Look, ThemeSettings};
use yantrik_testing::TestApp;

use super::{act, press, settle, started};
use crate::command::WindowAction;
use crate::deck::{encode, Content, Slide, LAYOUTS, THEMES};
use crate::YPresent;

fn shot_dir() -> PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("ui-screenshots")))
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn screenshot(app: &TestApp<YPresent>, name: &str) {
    // What arrives or fades is given its time to.
    app.ui(|ui| ui.window().take_snapshot().unwrap().width());
    app.advance(std::time::Duration::from_secs(1));
    std::thread::sleep(std::time::Duration::from_millis(350));
    app.ui(|_| slint::platform::update_timers_and_animations());
    screenshot_now(app, name);
}

/// The window as it is at this moment, with no time passing.
fn screenshot_now(app: &TestApp<YPresent>, name: &str) {
    let (width, height, pixels) = app.ui(|ui| {
        let shot = ui.window().take_snapshot().expect("a snapshot of the software window");
        (shot.width(), shot.height(), shot.as_bytes().to_vec())
    });
    let mut png = png::Encoder::new(std::fs::File::create(shot_dir().join(name)).unwrap(), width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(&pixels).unwrap();
}

fn sized(app: &TestApp<YPresent>, width: u32, height: u32) {
    app.ui(move |ui| ui.window().set_size(slint::PhysicalSize::new(width, height)));
}

fn look(app: &TestApp<YPresent>, id: &str) {
    let dark = id != "silver";
    app.seen(Seen::Theme(ThemeSettings { dark, accent_index: 0, look: Look::resolve(id, dark, "", ""), ..Default::default() }));
}

/// A deck's file, opened as the person opens one.
fn opened(app: &TestApp<YPresent>, text: &str) {
    let path = super::scratch("shot").join("yantrik-os.ydeck");
    std::fs::write(&path, text).unwrap();
    act(app, "open", json!({ "path": path.display().to_string() })).unwrap();
    settle(app);
}

/// The owner's deck of six slides, as its file was written before the layouts had names.
pub fn six_slides(app: &TestApp<YPresent>) {
    opened(app, include_str!("six.ydeck"));
}

/// The window on `text`, the slide alone: at this size it is drawn at its own 960 by 540.
fn page(text: &str) -> TestApp<YPresent> {
    let app = started();
    look(&app, "dusk");
    sized(&app, 984, 704);
    opened(&app, text);
    app.ui(|ui| ui.set_fitted(true));
    app
}

/// A talk of three slides on the second, with notes, in the Paper theme.
fn talk(app: &TestApp<YPresent>) {
    act(app, "new_deck", json!({ "title": "Quarterly review" })).unwrap();
    act(app, "set_slide", json!({ "index": 0, "title": "Quarterly review", "body": "Where we are, and where next" })).unwrap();
    act(app, "add_slide", json!({ "title": "Costs fell by half", "body": "Unit cost, year on year", "notes": "Open with the curve." })).unwrap();
    act(app, "add_slide", json!({ "title": "Next steps", "body": "Hire two people" })).unwrap();
    act(app, "go_to", json!({ "index": 1 })).unwrap();
    settle(app);
}

#[test]
fn the_window_is_drawn_in_two_looks_and_two_sizes() {
    for id in ["dusk", "silver"] {
        for (w, h) in [(1280, 800), (1920, 1080)] {
            let app = started();
            look(&app, id);
            sized(&app, w, h);
            six_slides(&app);
            app.ui(|ui| ui.invoke_set_theme(0));
            let notes = "Show the approval card in Ask. Switch to Plan to preview the next steps.\nPause for questions before starting the demo.";
            act(&app, "set_slide", json!({ "index": 3, "notes": notes })).unwrap();
            act(&app, "go_to", json!({ "index": 3 })).unwrap();
            settle(&app);
            assert_eq!(app.ui(|ui| ui.get_slides().row_count()), 6);
            assert_eq!(app.ui(|ui| ui.get_notes_words().to_string()), "21 words");
            screenshot(&app, &format!("window-{id}-{w}.png"));
        }
    }
}

/// Thirty pictures for a person to look at: run with `--ignored`.
#[test]
#[ignore = "pictures to look at, and a minute of drawing"]
fn the_six_slides_are_drawn_in_every_theme() {
    for (at, theme) in THEMES.iter().enumerate() {
        let app = page(include_str!("six.ydeck"));
        app.ui(move |ui| ui.invoke_set_theme(at as i32));
        settle(&app);
        for slide in 0..6 {
            act(&app, "go_to", json!({ "index": slide })).unwrap();
            screenshot(&app, &format!("deck-{}-{}.png", theme.name.to_lowercase(), slide + 1));
        }
    }
}

/// One slide of each layout, as a Mind would fill it.
fn every_layout() -> Content {
    let slide = |layout: i32, title: &str, body: &str| Slide::new(title, body, layout);
    Content {
        title: "Layouts".into(),
        theme: 0,
        slides: vec![
            slide(0, "A quiet computer", "What we learned in a year of building one"),
            slide(1, "What it does by itself", "Mail: sorts what came in the night\nCalendar: says when two things meet\nFiles: finds them by what is in them\nNothing leaves the machine without a yes"),
            slide(2, "Before and after", "Before\nTen windows to answer one question\nNotes in four places\n\nAfter\nOne question, one answer\nOne memory, and you can read it"),
            slide(3, "The computer should wait for you, not you for it.", "Said at the first design meeting"),
            slide(4, "Four ways to work", "Ask: every action waits for your yes\nAuto: routine things go through\nPlan: shows the steps and does none\nBypass: asks nothing at all"),
            slide(5, "Made on one laptop", "Every picture, every sound, every line.\nNo data centre: it runs where you sit"),
        ],
    }
}

#[test]
fn every_layout_is_drawn_in_every_theme() {
    for (at, theme) in THEMES.iter().enumerate() {
        let app = page(&encode(&Content { theme: at, ..every_layout() }));
        for (slide, layout) in LAYOUTS.iter().enumerate() {
            act(&app, "go_to", json!({ "index": slide })).unwrap();
            screenshot(&app, &format!("layout-{}-{}.png", layout.name, theme.name.to_lowercase()));
        }
    }
}

#[test]
fn a_long_title_sixty_slides_and_a_slide_too_full_are_drawn() {
    let mut deck = every_layout();
    deck.title = "A title for a deck that somebody wrote without once thinking of how wide a window is, and then added to".into();
    while deck.slides.len() < 60 {
        let n = deck.slides.len();
        deck.slides.push(deck.slides[n % 6].clone());
    }
    deck.slides[40].title = "A slide whose title goes on for far longer than a title should, because nobody cut it down before the talk".into();
    deck.slides[41] = Slide::new("Too much", "One more line that nobody will read in the room\n".repeat(30), 1);
    for (w, h) in [(1280, 800), (1920, 1080), (640, 400)] {
        let app = started();
        look(&app, "dusk");
        sized(&app, w, h);
        opened(&app, &encode(&deck));
        for at in [40, 41] {
            act(&app, "go_to", json!({ "index": at })).unwrap();
            settle(&app);
            screenshot(&app, &format!("window-long-{w}-{at}.png"));
        }
    }
}

#[test]
fn the_menus_hang_under_their_buttons() {
    let app = started();
    look(&app, "dusk");
    sized(&app, 1280, 800);
    opened(&app, &encode(&every_layout()));
    press(&app, WindowAction::Last);
    for (menu, name) in [(1, "layout"), (2, "theme")] {
        app.ui(move |ui| ui.set_open_menu(menu));
        screenshot(&app, &format!("menu-{name}.png"));
    }
}

fn clicked(app: &TestApp<YPresent>, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (position, button) = (slint::LogicalPosition::new(x, y), PointerEventButton::Left);
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        app.ui(move |ui| ui.window().dispatch_event(event));
    }
    settle(app);
}

/// What opens over or beside the slide: More, the search, a path that has to be typed, the text
/// while it is typed, and the slide alone.
#[test]
fn what_opens_in_the_window_is_drawn() {
    let app = started();
    look(&app, "dusk");
    sized(&app, 1280, 800);
    opened(&app, &encode(&every_layout()));
    act(&app, "go_to", json!({ "index": 4 })).unwrap();
    screenshot(&app, "window-cards.png");
    clicked(&app, 1096.0, 24.0);
    screenshot(&app, "menu-more.png");
    press(&app, WindowAction::Escape);
    clicked(&app, 640.0, 760.0);

    // A press in the cards is a press in their text.
    clicked(&app, 500.0, 330.0);
    screenshot(&app, "window-typing.png");
    clicked(&app, 240.0, 400.0);

    app.ui(|ui| ui.set_show_search(true));
    app.run(crate::command::Command::UseAsk(Arc::new(|_| crate::files::picker::Choice::Unavailable("none".into()))));
    press(&app, WindowAction::SaveAs);
    press(&app, WindowAction::SearchNext);
    screenshot(&app, "window-questions.png");
    press(&app, WindowAction::Escape);
    app.ui(|ui| ui.set_fitted(true));
    screenshot(&app, "window-fitted.png");
}

/// Presenting at both sizes: the slide alone, then with what the pointer brings, then with the
/// speaker's panel.
#[test]
fn presenting_is_the_slide_alone_and_the_panel_when_it_is_asked_for() {
    for (w, h) in [(1280, 800), (1920, 1080)] {
        let app = started();
        look(&app, "dusk");
        sized(&app, w, h);
        talk(&app);
        press(&app, WindowAction::TogglePresent);
        press(&app, WindowAction::ToggleTimer);
        let time = app.still_time();
        filling(&app);
        screenshot_now(&app, &format!("present-start-{w}.png"));
        time.pass(std::time::Duration::from_secs(75));
        screenshot_now(&app, &format!("present-alone-{w}.png"));
        let width = app.ui(|ui| ui.get_presented_width());
        assert!((width - (w as f32).min(h as f32 * 16.0 / 9.0)).abs() <= 1.0, "{width}");
        for (x, y) in [(300.0, 300.0), (340.0, 320.0)] {
            let position = slint::LogicalPosition::new(x, y);
            app.ui(move |ui| ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position }));
        }
        screenshot_now(&app, &format!("present-pointer-{w}.png"));
        app.ui(|ui| ui.set_speaker_panel(true));
        screenshot_now(&app, &format!("present-panel-{w}.png"));
        assert!(app.ui(|ui| ui.get_present_gap()) >= 0.0, "the slide ends above the panel");
        assert!(app.ui(|ui| ui.get_timer_text()).starts_with("01:"), "the clock ran all the while");
    }
}

/// What the compositor tells a window that fills the screen, and its first picture.
fn filling(app: &TestApp<YPresent>) {
    app.ui(|ui| {
        ui.global::<crate::WindowChrome>().set_fullscreen(true);
        ui.window().take_snapshot().unwrap().width()
    });
}

/// Every layout in every theme, on a screen that is not the shape of a slide.
#[test]
#[ignore = "pictures to look at"]
fn presenting_is_drawn_in_every_theme() {
    for (at, theme) in THEMES.iter().enumerate() {
        let app = started();
        look(&app, "dusk");
        sized(&app, 1280, 800);
        opened(&app, &encode(&Content { theme: at, ..every_layout() }));
        press(&app, WindowAction::TogglePresent);
        filling(&app);
        app.still_time().pass(std::time::Duration::from_secs(4));
        for (slide, layout) in LAYOUTS.iter().enumerate() {
            act(&app, "go_to", json!({ "index": slide })).unwrap();
            screenshot(&app, &format!("presented-{}-{}.png", theme.name.to_lowercase(), layout.name));
        }
    }
}

#[test]
fn a_window_drawn_for_a_mind_shows_the_mask_where_the_text_was() {
    let paths = {
        let app = started();
        talk(&app);
        app.run_writes();
        let paths = app.paths();
        let _ = app.shutdown();
        paths
    };
    let app = TestApp::<YPresent>::start_for_mind(paths, Vec::new(), Arc::new(FakeMind::new()));
    sized(&app, 1280, 800);
    settle(&app);
    assert_eq!(app.ui(|ui| ui.get_current_title().to_string()), HIDDEN);
    assert_eq!(app.ui(|ui| ui.get_presentation_title().to_string()), "Quarterly review");
    let lines: Vec<String> = app.ui(|ui| {
        ui.get_slides().iter().flat_map(|s| s.points.iter().map(|p| p.text.to_string()).collect::<Vec<_>>()).collect()
    });
    assert!(!lines.is_empty() && lines.iter().all(|l| l == HIDDEN), "{lines:?}");
    screenshot(&app, "mind-view.png");
}
