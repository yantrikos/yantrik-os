use super::*;

// The shipped paths, with the actual font scale and Settings viewport.
#[test]
fn thirty_questions_on_all_pages() {
    std::thread::Builder::new()
        .stack_size(24 * 1024 * 1024)
        .spawn(all_pages)
        .unwrap()
        .join()
        .unwrap();
}

const QUESTIONS: [(&str, i32, bool); 30] = [
    ("Where do I change my wallpaper?", 1, true),
    ("How do I turn on dark mode?", 2, true),
    ("Show me where to switch to light mode", 3, true),
    ("How do I make the text bigger?", 4, true),
    ("Where can I change my accent colour?", 5, true),
    ("Where do I add a provider?", 10, true),
    ("Show me where to refresh models", 11, true),
    ("Where do I change my name?", 12, true),
    ("Where can I find the memory browser?", 16, true),
    ("How do I turn off sharing?", 17, false),
    ("Where do I change tool permissions?", 20, false),
    ("Where can I change bypass mode?", 21, false),
    ("Where do I change my workspace?", 30, false),
    ("Show me where to personalize my desktop", 31, true),
    ("Where can I find my IP address?", 41, true),
    ("Where can I change Wi-Fi?", 42, true),
    ("How do I change the search engine?", 43, false),
    ("Where do I add an account?", 50, true),
    ("Where do I find my vendor accounts?", 51, false),
    ("Where can I turn on Incognito?", 60, false),
    ("How do I turn off Do Not Disturb?", 61, false),
    ("Where do I change my lock timeout?", 64, false),
    ("Where can I review permissions?", 65, false),
    ("Where can I see my OS version?", 70, true),
    ("Where can I see running processes?", 72, true),
    ("Where do I find notification history?", 73, true),
    ("Show me where to search skills", 80, true),
    ("Where can I change quiet hours?", 92, true),
    ("How do I turn off meeting briefs?", 93, false),
    ("Where can I change which mind answers?", 90, false),
];

fn in_settings(check: impl FnOnce(&App, &dyn Fn(u64)) + Send + 'static) {
    std::thread::Builder::new().stack_size(24 * 1024 * 1024).spawn(move || {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(1));
        slint::platform::set_platform(Box::new(Screen(window.clone(), clock.clone()))).unwrap();
        let ui = App::new().unwrap();
        wire(&ui);
        ui.global::<SettingGuide>().set_focused(true);
        ui.set_current_screen(1);
        ui.show().unwrap();
        window.set_size(slint::PhysicalSize::new(1280, 800));
        let tick = |ms| {
            clock.set(clock.get() + ms);
            slint::platform::update_timers_and_animations();
            let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1280, 800);
            ui.window().request_redraw();
            window.draw_if_needed(|r| { r.render(pixels.make_mut_slice(), 1280); });
        };
        tick(1);
        check(&ui, &tick);
        ui.hide().unwrap();
    }).unwrap().join().unwrap();
}

fn ask_about_size(ui: &App, tick: &dyn Fn(u64)) {
    use crate::wire::shell_overlays::{Overlay, OverlayCoordinator};
    ui.set_lens_chat_mode(true);
    assert!(OverlayCoordinator::make_room(ui, Overlay::Lens));
    ui.set_lens_open(true);
    tick(1);
    let covered = ui.get_app_window_in_front();
    let mut raised = false;
    take_with_raise(&ui.as_weak(), "how do i make the text bigger", || {
        raised = true;
        true
    }).unwrap();
    assert_eq!(raised, covered);
    input(ui, ElementState::Released);
    for ms in [1, 105, 105] {
        tick(ms);
    }
    assert_eq!(ui.get_current_screen(), 7);
    assert!(!ui.get_lens_open());
    assert_eq!(ui.global::<SettingGuide>().get_phase(), 3);
}

#[test]
fn text_size_stays_lit_for_eight_seconds_from_the_first_outline() {
    in_settings(|ui, tick| {
        ask_about_size(ui, tick);
        let guide = ui.global::<SettingGuide>();
        let hit = guide.get_hit();
        for frame in 1..=19 {
            tick(400);
            if frame == 5 {
                // Another row finished laying out. The lit control did not move.
                let mut sample = guide.get_layout();
                sample.wallpaper.h += 1.;
                guide.invoke_measured(sample);
                window_event(ui, &WindowEvent::Focused(true));
                input(ui, ElementState::Released);
            }
            assert_eq!(guide.get_hit(), hit);
            assert_eq!(guide.get_phase(), 3, "frame {frame}");
        }
        tick(350);
        assert_eq!(guide.get_phase(), 3);
        tick(60);
        assert_eq!(guide.get_phase(), 0);
        assert!(!guide.get_instruction().is_empty());
    });
}

#[test]
fn a_slow_raise_gets_eight_seconds_after_confirmation_or_two_seconds_of_silence() {
    in_settings(|ui, tick| {
        let guide = ui.global::<SettingGuide>();
        for delay in [1000, 2000] {
            ui.set_current_screen(1);
            ui.set_app_window_in_front(true);
            tick(1);
            ask_about_size(ui, tick);
            if delay == 1000 {
                tick(950);
                crate::toplevel_watch::confirm_shell_for_test();
                tick(50);
            } else {
                tick(2000);
            }
            tick(7950);
            assert_eq!(guide.get_phase(), 3, "delay {delay}");
            tick(60);
            assert_eq!(guide.get_phase(), 0, "delay {delay}");
        }
    });
}

#[test]
fn asking_again_restores_settings_from_the_dock() {
    in_settings(|ui, tick| {
        let mut dock = crate::wire::open_screens::OpenScreens::default();
        ask_about_size(ui, tick);
        dock.shown(7, |id| id == 7);
        ui.set_current_screen(1);
        dock.shown(1, |id| id == 7);
        ui.set_app_window_in_front(true);
        tick(400);
        assert!(dock.entries(1, Some(false))[0].minimized());
        ask_about_size(ui, tick);
        dock.shown(ui.get_current_screen(), |id| id == 7);
        assert!(dock.entries(7, Some(!ui.get_app_window_in_front()))[0].front);
        assert_eq!(ui.get_settings_category(), 0);
        assert_eq!(ui.global::<SettingGuide>().get_target(), 4);
    });
}

fn all_pages() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(1));
    slint::platform::set_platform(Box::new(Screen(window.clone(), clock.clone()))).unwrap();
    let ui = App::new().unwrap();
    wire(&ui);
    let guide = ui.global::<SettingGuide>();
    guide.set_focused(true);
    ui.set_settings_categories(slint::ModelRc::new(slint::VecModel::from(
        PAGES
            .iter()
            .enumerate()
            .map(|(id, label)| crate::SettingsCategoryItem {
                id: id as i32,
                label: (*label).into(),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )));
    ui.set_current_screen(1);
    ui.show().unwrap();
    let settle = || {
        for ms in [1, 105, 105, 170] {
            clock.set(clock.get() + ms);
            slint::platform::update_timers_and_animations();
        }
    };
    // Slint constructs a conditional page (and its timer) on its first
    // frame. Present that frame before advancing the virtual clock.
    let present = || {
        let slint::PhysicalSize { width, height } = window.size();
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(pixels.make_mut_slice(), width as usize);
        });
        pixels
    };
    let mut misses = Vec::new();
    for (w, h) in [(1280, 800), (1920, 1200)] {
        window.set_size(slint::PhysicalSize::new(w, h));
        for scale in [1., 1.5] {
            ui.global::<crate::TextScale>().set_factor(scale);
            for (query, target, ring) in QUESTIONS {
                ui.set_current_screen(1);
                settle();
                let p = numbered(target).unwrap();
                // Dark or Light that is on already says so (#2166); every other place says what it always said.
                let said = crate::theme_style::already(p.target, ui.get_settings_dark_mode()).unwrap_or(p.instruction);
                assert_eq!(take(&ui.as_weak(), query), Some(said), "{query}");
                present();
                settle();
                let pixels = present();
                let hit = rect(&ui, p);
                if let Some(b) = &hit {
                    // Check the painted outline, not just the state machine.
                    let painted = pixels
                        .as_slice()
                        .chunks(w as usize)
                        .skip(b.y as usize)
                        .take(b.h as usize)
                        .flat_map(|row| row.iter().take(b.x as usize).rev().take(6))
                        .any(|px| {
                            px.r > 240 && px.g > 200 && px.g < 230 && px.b > 140 && px.b < 180
                        });
                    if ring && !painted {
                        misses.push(format!("{w}x{h} {scale} {} missing paint {b:?}", p.id));
                    }
                }
                let lit = guide.get_phase() == 3;
                if ui.get_settings_category() != p.page
                    || guide.get_instruction() != said
                    || lit != ring
                    || hit.is_some() != ring
                {
                    misses.push(format!(
                        "{w}x{h} {scale} {} page={} phase={} hit={:?} port={:?}",
                        p.id,
                        ui.get_settings_category(),
                        guide.get_phase(),
                        guide.get_hit(),
                        guide.get_layout().port
                    ));
                }
                guide.invoke_stop();
                if !ring || matches!(p.target, 10 | 50) {
                    if ring {
                        assert!(rect(&ui, p).is_some());
                        assert!(!guide.get_mind_pointed());
                    }
                    assert_eq!(
                        show_where(&ui, &json!({"id":p.id})).unwrap()["pointing"],
                        false
                    );
                }
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
    for second in [false, true] {
        ui.set_current_screen(1);
        settle();
        take(&ui.as_weak(), "Where can I change notifications?").unwrap();
        settle();
        assert_eq!(guide.get_first(), "Do Not Disturb");
        assert_eq!(guide.get_second(), "Notifications");
        assert_eq!(guide.get_phase(), 0);
        guide.invoke_choose(second);
        present();
        settle();
        assert_eq!(ui.get_settings_category(), if second { 6 } else { 5 });
        assert_eq!(guide.get_phase() == 3, second);
        guide.invoke_stop();
    }
    ui.hide().unwrap();
}

#[test]
fn unknown_questions_get_static_names_and_pages_only() {
    let text = "Where can I change the wallpaper on my phone?";
    let context = r#"{"notes":["existing"],"machine":{}}"#;
    let turn = yantrik_harness::Turn::typed(text).with_context(with_directory(context.into(), text, true));
    assert_eq!(turn.text, text);
    let data: Value = serde_json::from_str(turn.context.as_deref().unwrap()).unwrap();
    assert_eq!(data["notes"][0], "existing");
    let intro = data["notes"][1].as_str().unwrap();
    assert!(intro.starts_with("From the Yantrik desktop"));
    assert!(!intro.contains(text));
    for name in PAGES {
        assert!(intro.contains(name));
    }
    for p in PLACES {
        assert!(intro.contains(p.name));
    }
    assert_eq!(with_directory(context.into(), text, false), context);
    for unrelated in ["Hi", "How do I cook rice?", "How do I share a recipe?", "Where can I read about birds?", "Where do I change my wallpaper?"] {
        assert_eq!(with_directory(context.into(), unrelated, true), context, "{unrelated}");
    }
    for subject in ["settings", "desktop", "computer", "Wi-Fi", "text size"] {
        assert!(directory(&format!("Where can I get help with {subject}?"), true).is_some());
    }
}

#[test]
fn grants_modes_and_personal_data_choices_have_no_geometry() {
    let layout = crate::PlaceLayout::default();
    for p in PLACES {
        if matches!(p.target, 17..=25 | 30 | 43 | 51 | 60..=66 | 82 | 90..=91 | 93..=100) {
            assert!(bounds(p.target, &layout).is_none(), "{}", p.id);
        }
    }
}
