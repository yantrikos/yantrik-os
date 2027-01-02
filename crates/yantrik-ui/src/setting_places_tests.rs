use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowAdapter;
use std::{cell::Cell, rc::Rc};

struct Screen(Rc<MinimalSoftwareWindow>, Rc<Cell<u64>>);
impl slint::platform::Platform for Screen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.1.get())
    }
}

#[test]
fn real_settings_points_only_while_the_target_is_visible() {
    std::thread::Builder::new()
        .stack_size(24 * 1024 * 1024)
        .spawn(guide_walk)
        .unwrap()
        .join()
        .unwrap();
}

fn guide_walk() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(1));
    slint::platform::set_platform(Box::new(Screen(window.clone(), clock.clone()))).unwrap();
    let ui = App::new().unwrap();
    wire(&ui);
    let guide = ui.global::<SettingGuide>();
    guide.set_focused(true);
    ui.set_settings_categories(
        std::rc::Rc::new(slint::VecModel::from(
            [
                "Appearance",
                "AI & Intelligence",
                "Desktop",
                "Network",
                "Accounts",
                "Privacy & Security",
                "System",
                "Skills",
                "Minds",
                "Phone",
            ]
            .into_iter()
            .enumerate()
            .map(|(id, label)| crate::SettingsCategoryItem {
                id: id as i32,
                label: label.into(),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
        ))
        .into(),
    );
    ui.set_current_screen(1);
    ui.show().unwrap();
    let (w, h) = (1024, 640);
    window.set_size(slint::PhysicalSize::new(w, h));
    let draw = |ms| {
        let slint::PhysicalSize { width: w, height: h } = window.size();
        clock.set(clock.get() + ms);
        slint::platform::update_timers_and_animations();
        let mut image = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(image.make_mut_slice(), w as usize);
        });
        image
    };
    let settle = || {
        for ms in [1, 105, 105, 170] {
            draw(ms);
        }
    };
    settle();
    assert!(rect(&ui, &PLACES[0]).is_none());
    let request = json!({"id":PLACES[0].id});
    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], false);
    assert_eq!(ui.get_current_screen(), 1);
    let list = show_where(&ui, &json!({})).unwrap();
    assert_eq!(list["places"].as_array().unwrap().len(), PLACES.len());
    assert!(serde_json::to_string_pretty(&list).unwrap().len() < 6000);
    for (row, p) in list["places"].as_array().unwrap().iter().zip(PLACES) {
        assert_eq!(row, &json!({"id":p.id, "name":p.name}));
    }
    for (words, status) in [
        ("wallpaper", "matched"),
        ("appearance", "ambiguous"),
        ("wifi", "matched"),
        ("unindexed", "no_match"),
    ] {
        assert_eq!(show_where(&ui, &json!({"words":words})).unwrap()["status"], status);
    }
    assert!(show_where(&ui, &json!({"id":"shell.delete"})).is_err());
    // A synchronous answer destroys the composer during the Enter callback.
    // The next composer must not inherit the first question.
    let sent = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = sent.clone();
    let weak = ui.as_weak();
    ui.on_typed_message(move |text| {
        seen.borrow_mut().push(text.to_string());
        take(&weak, &text);
    });
    let key = |text: slint::SharedString| {
        use slint::platform::WindowEvent as Key;
        window.dispatch_event(Key::KeyPressed { text: text.clone() });
        window.dispatch_event(Key::KeyReleased { text });
    };
    for words in ["where can I turn on dark mode", "where do I change the wallpaper"] {
        use crate::wire::shell_overlays::{Overlay, OverlayCoordinator};
        ui.set_current_screen(1);
        ui.set_lens_chat_mode(true);
        assert!(OverlayCoordinator::make_room(&ui, Overlay::Lens));
        ui.set_lens_open(true);
        settle();
        assert!(ui.get_lens_input_text().is_empty());
        for c in words.chars() {
            key(c.to_string().into());
        }
        draw(20);
        assert_eq!(ui.get_lens_input_text().as_str(), words);
        key(slint::platform::Key::Return.into());
        settle();
        assert_eq!(sent.borrow().last().unwrap(), words);
        assert!(ui.get_lens_input_text().is_empty(), "leftover draft after {words}");
    }
    assert_eq!(sent.borrow().len(), 2);
    assert_eq!(ui.get_current_screen(), 7);
    assert_eq!(guide.get_phase(), 3, "{:?}", guide.get_layout());
    assert!(rect(&ui, &PLACES[0]).is_some());
    assert!(rect(&ui, &PLACES[1]).is_none());
    let layout = guide.get_layout();
    let image = draw(20);
    let hit = layout.wallpaper;
    assert!(hit.w > 500. && hit.h > 200., "the whole wallpaper group {hit:?}");
    let lit = image
        .as_slice()
        .chunks(w as usize)
        .skip(hit.y as usize)
        .take(hit.h as usize)
        .flat_map(|row| row.iter().take(hit.x as usize).rev().take(6))
        .any(|p| p.r > 240 && p.g > 200 && p.g < 230 && p.b > 140 && p.b < 180);
    assert!(lit, "the ring must be beside the measured hit {hit:?}");
    let details = show_where(&ui, &json!({"words":"background"})).unwrap();
    assert_eq!(details["place"]["visible"], true);
    for key in ["rect", "window", "revision"] {
        assert!(details["place"].get(key).is_none());
    }
    assert_eq!(show_where(&ui, &json!({"id":PLACES[1].id})).unwrap()["pointing"], false);
    assert_eq!(
        show_where(&ui, &request).unwrap()["pointing"],
        false,
        "must not displace the person's answers"
    );
    let before = ui.get_wallpaper_path();
    use slint::winit_030::winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, MouseButton},
    };
    draw(6600);
    window_event(
        &ui,
        &WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Left,
        },
    );
    assert_eq!(guide.get_phase(), 0);
    // Press Do it on the existing footer strip using the real hit path.
    let position = slint::LogicalPosition::new(
        w as f32 - 120.,
        guide.get_layout().port.y + guide.get_layout().port.h + 19.,
    );
    let button = slint::platform::PointerEventButton::Left;
    window.dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
    window.dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    settle();
    draw(2000);
    assert!(guide.get_asking());
    assert_eq!(ui.get_wallpaper_path(), before);
    let picker_y = guide.get_layout().wallpaper.y;
    guide.invoke_answer(false);
    assert_eq!(guide.get_target(), 0);

    settle();
    assert_eq!(
        guide.get_layout().wallpaper.y,
        picker_y,
        "closing help moved the picker"
    );
    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], true);
    assert_eq!(guide.get_phase(), 3);
    assert!(guide.get_instruction().is_empty());
    let revision = guide.get_revision();
    window_event(&ui, &WindowEvent::Moved(PhysicalPosition::new(54, 23)));
    assert_eq!(guide.get_target(), 0);
    assert_ne!(guide.get_revision(), revision);
    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], false);
    input(&ui, ElementState::Pressed);
    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], true);
    draw(8001);
    assert_eq!(guide.get_target(), 0);
    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], false);
    input(&ui, ElementState::Pressed);

    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], true);
    input(&ui, ElementState::Released);
    assert_eq!(guide.get_phase(), 3);
    input(&ui, ElementState::Pressed);
    assert_eq!(guide.get_phase(), 0);

    assert_eq!(show_where(&ui, &request).unwrap()["pointing"], true);
    let mut moved = guide.get_layout();
    moved.wallpaper.y += 1.;
    guide.invoke_measured(moved);
    assert_eq!(guide.get_target(), 0);

    for p in &PLACES[1..3] {
        point(&ui, p, true);
        settle();
        assert!(rect(&ui, p).is_some(), "{:?}", guide.get_layout());
        assert_eq!(guide.get_phase(), 3);
        draw(8001);
        assert_eq!(guide.get_phase(), 0);
        let said = crate::theme_style::already(p.target, ui.get_settings_dark_mode()).unwrap_or(p.instruction);
        assert_eq!(guide.get_instruction().as_str(), said);
        guide.invoke_answer(false);
        assert_eq!(guide.get_target(), 0);
    }
    for blocked in 0..9 {
        point(&ui, &PLACES[0], true);
        settle();
        assert_eq!(guide.get_phase(), 3, "case {blocked}");
        match blocked {
            0 => ui.set_private_mode(true),
            1 => ui.set_approvals_waiting(1),
            2 => {
                use crate::wire::shell_overlays::{Overlay, OverlayCoordinator};
                assert!(OverlayCoordinator::make_room(&ui, Overlay::QuickSettings));
                ui.set_quick_settings_open(true);
            }
            3 => guide.set_focused(false),
            4 => ui.set_settings_category(1),
            5 => ui.set_wallpaper_path("lake".into()),
            6 => window_event(&ui, &WindowEvent::Occluded(true)),
            7 => ui.set_app_window_in_front(true),
            _ => ui.set_current_screen(3),
        }
        settle();
        assert_eq!(guide.get_target(), 0, "case {blocked}");
        if blocked != 5 {
            assert!(rect(&ui, &PLACES[0]).is_none());
        }
        ui.set_private_mode(false);
        ui.set_approvals_waiting(0);
        ui.set_quick_settings_open(false);
        guide.set_focused(true);
        ui.set_app_window_in_front(false);
        window_event(&ui, &WindowEvent::Occluded(false));
        ui.set_settings_category(0);
        ui.set_current_screen(7);
        settle();
    }
    window.set_size(slint::PhysicalSize::new(800, 600));
    settle();
    for p in &PLACES[..3] {
        point(&ui, p, true);
        settle();
        assert!(rect(&ui, p).is_some(), "compact {:?} {:?}", p.id, guide.get_layout());
        assert_eq!(guide.get_phase(), 3);
        guide.invoke_answer(false);
        settle();
    }
    // A 720p window at 150% scale cannot show the full picker. Keep the
    // offer and its keyboard path without advertising a clipped target.
    window.set_size(slint::PhysicalSize::new(853, 480));
    for answer in [slint::platform::Key::Escape, slint::platform::Key::Return] {
        ui.set_current_screen(1);
        settle();
        take(&ui.as_weak(), "where do I change the wallpaper").unwrap();
        settle();
        assert!(rect(&ui, &PLACES[0]).is_none(), "{:?}", guide.get_layout());
        assert_eq!(guide.get_phase(), 0);
        assert_eq!(guide.get_instruction().as_str(), PLACES[0].instruction);
        if answer == slint::platform::Key::Return {
            key(slint::platform::Key::Tab.into());
        }
        key(answer.into());
        settle();
        if answer == slint::platform::Key::Escape {
            assert!(guide.get_instruction().is_empty());
        } else {
            assert!(guide.get_asking(), "Tab then Enter should open the picture field");
            assert_eq!(ui.get_wallpaper_path().as_str(), "lake");
            let layout = guide.get_layout();
            assert!(layout.wallpaper.y + layout.wallpaper.h <= layout.port.y + layout.port.h);
            // The test window has no persistence callbacks. Typing must go
            // straight to the field, without another Tab or a pointer press.
            key("p".into());
            key(slint::platform::Key::Return.into());
            settle();
            assert_eq!(ui.get_wallpaper_path().as_str(), "p");
        }
    }
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    ui.on_toggle_dark_mode(move || count.set(count.get() + 1));
    ui.set_settings_dark_mode(false);
    ui.set_current_screen(1);
    settle();
    take(&ui.as_weak(), "where can I turn on dark mode").unwrap();
    settle();
    for text in [slint::platform::Key::Return.into(), slint::platform::Key::Return.into(), " ".into()] {
        key(text);
        draw(20);
    }
    assert_eq!(calls.get(), 0);
    assert_eq!(guide.get_instruction().as_str(), PLACES[1].instruction);
    key(slint::platform::Key::Tab.into());
    key(slint::platform::Key::Return.into());
    assert_eq!(calls.get(), 1);
    guide.invoke_answer(true);
    assert_eq!(calls.get(), 1);
    // Dark already on: the guide says so, rings the place, and offers no "Do it" (#2166).
    ui.set_settings_dark_mode(true);
    settle();
    let said = take(&ui.as_weak(), "where can I turn on dark mode").unwrap();
    settle();
    assert_eq!(said, "Dark mode is on already. This is where you change it.");
    assert_eq!(guide.get_instruction().as_str(), said);
    assert_eq!(guide.get_target(), 2);
    assert!(!guide.get_has_action(), "nothing to do: no Do it");
    ui.hide().unwrap();
}

#[test]
fn every_published_word_names_its_control_and_a_search_page() {
    for p in PLACES {
        assert_eq!(by_id(p.id), Some(p));
        assert_eq!(numbered(p.target), Some(p));
        for words in p.words {
            assert_eq!(lookup(words), Found::One(p), "{words}");
            assert!(crate::config_store::search_categories(words).contains(&p.page), "{words}");
        }
    }
    for query in [
        "Where do I change the wallpaper?",
        "Where can I set my desktop background?",
        "Show me where to change wallpaper.",
        "where do I find the wallpaper picker",
    ] {
        assert_eq!(question(query), Some(Found::One(&PLACES[0])), "{query}");
    }
    assert_eq!(question("How do I turn off dark mode?"), Some(Found::One(&PLACES[2])));
    assert_eq!(question("Where do I turn on dark mode?"), Some(Found::One(&PLACES[1])));
    assert_eq!(
        question("Show me where to switch to light mode"),
        Some(Found::One(&PLACES[2]))
    );
}

#[test]
fn everyday_words_need_a_desktop_qualifier() {
    for ask in [
        "How do I change the lock?",
        "Where can I find my username?",
        "How do I manage my subscriptions?",
        "How do I see usage?",
        "Where can I see my history?",
        "How do I manage storage?",
        "Where can I change my login?",
    ] {
        assert_eq!(question(ask), None, "{ask}");
    }
    for (ask, target) in [
        ("How do I change the lock timeout?", 64),
        ("How do I change the lock screen?", 64),
        ("How do I see storage on this computer?", 72),
    ] {
        assert_eq!(question(ask), Some(Found::One(numbered(target).unwrap())));
    }
}

#[test]
fn two_choices_and_missing_places_never_point() {
    assert!(matches!(question("Where do I change my appearance?"), Some(Found::Pair(..))));
    assert!(matches!(lookup("wi-fi"), Found::One(p) if p.page == 3));
    for s in [
        "change wallpaper",
        "where do I change wallpaper and delete files?",
        "where is London?",
        "show me where to hide this note",
        "where can I change nothing",
        "where can I change wallpaper\nnow",
    ] {
        assert_eq!(question(s), None, "{s}");
    }
    assert!(matches!(lookup("notifications"), Found::Pair(a,b,_) if (a.page,b.page)==(5,6)));
    assert!(matches!(lookup("accent color"), Found::One(p) if p.page == 0));
    assert_eq!(question("Where do I work?"), None);
    assert_eq!(question("Where do I start?"), None);
    assert_eq!(lookup("unknown"), Found::None);
    assert!(by_id("shell.delete").is_none());
}

#[test]
fn the_sidebar_is_not_a_reason_to_answer_a_person() {
    for s in [
        "where can I find my email",
        "where can I find my inbox",
        "where can I find my drafts",
        "where do I set reminders",
        "where do I change my address",
        "where can I sign in",
        "where can I find my desktop",
        "where can I find my windows",
        "where can I turn on the light",
        "where do I turn on dark",
        "where can I change the background",
        "where can I find my flight",
        "where do I change it",
        "where can I change the wallpaper in Teams",
        "where can I change the wallpaper on my phone",
    ] {
        assert_eq!(question(s), None, "{s}");
    }
    for p in PLACES {
        assert!(p.instruction.starts_with(&format!("In Settings, under {},", PAGES[p.page as usize])));
    }
}

fn box_at(x: f32, y: f32, w: f32, h: f32) -> crate::PlaceBox {
    crate::PlaceBox { x, y, w, h }
}

#[test]
fn nowhere_outside_the_viewport_and_never_behind_another_surface() {
    let viewport = box_at(100., 40., 200., 135.);
    let target = box_at(125., 55., 90., 32.);
    assert!(visible(&target, &viewport, true));
    assert!(!visible(&target, &viewport, false));
    for q in [
        box_at(85., 55., 90., 32.),
        box_at(125., 155., 90., 32.),
        box_at(125., -55., 90., 32.),
        box_at(125., 55., 0., 32.),
        box_at(f32::NAN, 0., 20., 20.),
    ] {
        assert!(!visible(&q, &viewport, true));
    }
}

#[test]
fn the_question_cannot_call_a_mind_or_apply_a_change() {
    let source = include_str!("setting_places.rs");
    let route = source
        .split("pub fn take(")
        .nth(1)
        .unwrap()
        .split("\n}")
        .next()
        .unwrap();
    for bad in [
        "invoke_send",
        "hand_over(",
        "toggle_dark_mode",
        "wallpaper_changed",
        "send_message",
    ] {
        assert!(!route.contains(bad), "{bad}");
    }
    let lane = include_str!("say_lane.rs");
    let at = lane.find("setting_places::take(").unwrap();
    assert!(lane.find("lane::may_ask(").unwrap() < at);
    assert!(lane.find("lane::reads(").unwrap() < at);
    let end = lane.find("lane::could_be(").unwrap();
    assert!(at < end);
    assert!(lane[at..end].contains("show_setting(ui_weak, text, line, origin)"));
    let show = lane
        .split_once("fn show_setting(")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert_eq!(show.matches("streaming::person_said(").count(), 1);
    assert!(show.contains("a_mind_can_think().then(|| text.to_string())"));
    assert!(show.contains("show_line(ui_weak, line, Vec::new(), false, asked, None)"));
    assert!(lane[at..].contains("if !ordinary || !lane::could_be("));
}

#[path = "setting_walk.rs"]
mod walk;
