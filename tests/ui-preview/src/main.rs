#[path="../../../crates/yantrik-ui/src/models.rs"]
mod production_models;
// The installer's rules, the production file: the installer probe validates its fields with it.
#[path="../../../crates/yantrik-ui/src/installer_rules.rs"]
#[allow(dead_code)]
mod installer_rules;
// The city search behind the Review's timezone row: the production file, so the row is checked
// with what the shell runs.
#[path="../../../crates/yantrik-ui/src/installer_cities.rs"]
#[allow(dead_code)]
mod installer_cities;
mod installer_tests;
mod installer_timezone_tests;
mod installer_city_tests;
mod files_tests;
mod settings_tests;
// The lock screen's blur, the production file: the lock scene blurs the same way the shell does.
#[path="../../../crates/yantrik-ui/src/lock_wallpaper.rs"]
#[allow(dead_code)]
mod lock_wallpaper;
mod lock_theme_tests;
mod decision_tests;
mod free_ai_tests;
mod agents_tests;
mod mind_panel_tests;
mod recipes_tests;
mod formations_tests;
mod screen_controls_tests;
mod apps_button_tests;
mod launcher_tests;
mod lens_tests;
mod chat_tests;
mod reply_markdown_tests;
mod approval_tests;
mod approval_fit_tests;
mod approval_pane_tests;
mod dock_tests;
mod bench_tests;
mod taskbar_menu_tests;
mod alt_tab_tests;
mod cards_waiting_tests;
mod kit_controls_tests;
mod colour_system_tests;
mod bar_overlays_tests;
mod cheat_sheet_tests;
mod quick_settings_tests;
mod osd_tests;
mod capture_bar_tests;
mod battery_tests;
mod network_tests;
mod monitor_tests;
mod weather_tests;
mod mind_desk_tests;
mod minds_tests;
mod for_you_tests;
mod desk_scenes;
mod meeting_brief_tests;
mod email_setup_tests;
mod jump_tests;
mod handoff_card_tests;
mod picker_tests;
mod first_run_tests;
mod accounts_page_tests;
mod ai_map_tests;
mod ai_scroll_tests;
mod provider_panel_tests;
mod rail_tests;
mod calendar_tests;
mod top_bar_tests;
mod icon_tests;
mod label_tests;
mod memory_busy_tests;
mod review_stills;
mod icon_stills;
mod ink_reference_tests;
use slint::{
    platform::{
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        Platform, WindowAdapter,
    },
    ComponentHandle,
};
use std::{fs::File, io::BufWriter, rc::Rc};
slint::include_modules!();

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let output = args.get(1).map(String::as_str).unwrap_or("preview.png");
    let width: u32 = args.get(2).map(|s| s.parse()).transpose()?.unwrap_or(1280);
    let height: u32 = args.get(3).map(|s| s.parse()).transpose()?.unwrap_or(800);
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone())))?;
    if args.get(4).is_some_and(|a| a == "ink-reference") { return ink_reference_tests::run(&window, output, width, height); }
    if let Some(i) = args.iter().position(|a| a == "review-still") {
        return review_stills::run(&window, output, args.get(i + 1).map(String::as_str).unwrap_or(""));
    }
    if args.iter().any(|a| a == "verify-settings") { return settings_tests::run(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-lock") { return lock_theme_tests::run_lock(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-themes") { return lock_theme_tests::run_themes(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-lake-desktop") { return lock_theme_tests::run_desktop(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-decision") { return decision_tests::run(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-free-ai") { return free_ai_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-files") { return files_tests::run(&window); }
    if args.iter().any(|a| a == "verify-agents") { return agents_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-agents-catalog") { return agents_tests::run_catalog(&window, output); }
    if args.iter().any(|a| a == "verify-mind-panel") { return mind_panel_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-minds") { return minds_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-for-you") { return for_you_tests::run(&window, output, width, height); }
    if let Some(scene) = args.get(4).filter(|a| a.starts_with("desk-")) { return desk_scenes::run(&window, output, width, height, scene); }
    if args.iter().any(|a| a == "verify-meeting-brief") { return meeting_brief_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-email-setup") { return email_setup_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-jump-to-present") { return jump_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-handoff-card") { return handoff_card_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-picker") { return picker_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-first-run") { return first_run_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-accounts-page") { return accounts_page_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-ai-map") { return ai_map_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-ai-scroll") { return ai_scroll_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-ai-scroll-shell") { return ai_scroll_tests::run_in_shell(&window, output); }
    if args.iter().any(|a| a == "verify-providers-in-use") { return ai_map_tests::run_providers(&window, output); }
    if args.iter().any(|a| a == "verify-provider-panel") { return provider_panel_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-context-rail") { return rail_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-calendar") { return calendar_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-recipes") { return recipes_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-memory-busy") { return memory_busy_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-formations") { return formations_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-lens-agents") { return agents_tests::run_lens(&window, output); }
    if args.iter().any(|a| a == "verify-screen-controls") { return screen_controls_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-launcher-scenes") { return launcher_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-apps-button") { return apps_button_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-dock") { return dock_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-bench") { return bench_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-alt-tab") { return alt_tab_tests::run(&window, output, width, height); }
    if args.iter().any(|a| a == "verify-taskbar-menu") { return taskbar_menu_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-cards-waiting") { return cards_waiting_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-kit-controls") { return kit_controls_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-icons") { return icon_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-labels") { return label_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-colour-system") { return colour_system_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-top-bar") { return top_bar_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-bar-overlays") { return bar_overlays_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-cheat-sheet") { return cheat_sheet_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-quick-settings") { return quick_settings_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-osd") { return osd_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-capture-bar") { return capture_bar_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-battery") { return battery_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-network") { return network_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-lens-answers") { return lens_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-chat") { return chat_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-reply-markdown") { return reply_markdown_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-approval-card") { return approval_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-approval-pointer-only") { return approval_tests::run_pointer_only(&window, output); }
    if args.iter().any(|a| a == "verify-approval-fit") { return approval_fit_tests::run(&window, output, width, height); }
    if args.iter().any(|a| a == "lens-stop") { return lens_tests::run_stop(&window, output); }
    if args.iter().any(|a| a == "lens-answer") { return lens_tests::run_lens(&window, output); }
    if args.iter().any(|a| a == "verify-monitor") { return monitor_tests::run(&window); }
    if args.iter().any(|a| a == "verify-mind-desk") { return mind_desk_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-weather") { return weather_tests::run(&window); }
    if args.iter().any(|a| a == "verify-weather-snapped") { return weather_tests::snapped(&window, output); }
    if args.iter().any(|a| a == "verify-installer") { return installer_tests::run(&window, output); }
    if args.iter().any(|a| a == "verify-editor") {
        // #328: the production text editor drawing the very document from the crash report.
        // Slint's software renderer casts glyph coordinates to i16 without a guard; this used
        // to abort the window mid-draw, and bigger documents on the VM made every restart die.
        let probe = EditorProbe::new()?;
        probe.show()?;
        window.set_size(slint::PhysicalSize::new(width, height));
        let content = include_str!("../../../apps/text-editor/repro-328-content.py");
        probe.set_repro_content(content.into());
        let lines = content.lines().count();
        probe.set_repro_lines(lines as i32);
        probe.set_repro_numbers(
            (1..=lines)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
        );
        slint::platform::update_timers_and_animations();
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        window.request_redraw();
        assert!(
            window.draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            }),
            "the editor scene drew nothing"
        );
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(output)?), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()?
            .write_image_data(pixels.as_bytes())?;
        println!("PASS: the production editor drew the #328 repro document ({lines} lines)");
        return Ok(());
    }
    if args.iter().any(|a| a == "verify-idle") {
        let probe = TerminalProbe::new()?;
        probe.show()?;
        window.set_size(slint::PhysicalSize::new(800, 600));
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(800, 600);
        for _ in 0..8 {
            slint::platform::update_timers_and_animations();
            window.draw_if_needed(|r| { r.render(pixels.make_mut_slice(), 800); });
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let mut redraws = 0;
        for _ in 0..15 {
            slint::platform::update_timers_and_animations();
            if window.draw_if_needed(|r| { r.render(pixels.make_mut_slice(), 800); }) {
                redraws += 1;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(redraws, 0, "Idle Terminal must not continuously repaint");
        println!("PASS: idle Terminal produced zero requested redraws over 1.5 seconds");
        return Ok(());
    }
    if args.iter().any(|a| a == "verify-overflow") {
        let probe = HeaderProbe::new()?;
        probe.show()?;
        window.set_size(slint::PhysicalSize::new(800, 600));
        let redraw = || {
            slint::platform::update_timers_and_animations();
            let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(800, 600);
            window.request_redraw();
            window.draw_if_needed(|r| { r.render(buffer.make_mut_slice(), 800); });
        };
        redraw();
        click(&window, 750., 24.);
        redraw();
        key(&window, "\n".into());
        assert_eq!(probe.get_count(), 0, "Disabled menu entry cannot run");
        key(&window, slint::platform::Key::DownArrow.into());
        key(&window, "\n".into());
        assert_eq!(probe.get_chosen(), "export", "Arrow/Enter reaches overflow action");
        assert_eq!(probe.get_count(), 1);
        click(&window, 750., 24.);
        redraw();
        click(&window, 660., 180.);
        assert_eq!(probe.get_chosen(), "close", "Last menu action is reachable by pointer");
        assert_eq!(probe.get_count(), 2);
        click(&window, 750., 24.);
        redraw();
        key(&window, slint::platform::Key::Escape.into());
        click(&window, 660., 180.);
        assert_eq!(probe.get_count(), 2, "Escape dismisses the menu");
        println!("PASS: overflow keyboard activation, disabled guard, last action and Escape");
        return Ok(());
    }
    if args.iter().any(|a| a == "verify-controls") {
        let probe = ControlsProbe::new()?;
        probe.show()?;
        window.set_size(slint::PhysicalSize::new(360, 180));
        probe.invoke_focus_action();
        key(&window, "\n".into());
        assert_eq!(
            probe.get_activations(),
            1,
            "Enter activates a focused button"
        );
        key(&window, " ".into());
        assert_eq!(
            probe.get_activations(),
            2,
            "Space activates a focused button"
        );
        probe.set_disabled(true);
        key(&window, "\n".into());
        click(&window, 306., 116.);
        assert_eq!(
            probe.get_activations(),
            2,
            "Disabled buttons cannot activate"
        );
        assert_eq!(
            probe.get_input_value(),
            "Keep me",
            "Disabled inputs cannot be cleared"
        );
        probe.set_disabled(false);
        probe.set_loading(true);
        probe.invoke_focus_action();
        key(&window, "\n".into());
        assert_eq!(
            probe.get_activations(),
            2,
            "Loading buttons cannot activate"
        );
        probe.set_loading(false);
        probe.invoke_focus_action();
        key(&window, "\n".into());
        assert_eq!(
            probe.get_activations(),
            3,
            "Re-enabled buttons remain usable"
        );
        click(&window, 306., 116.);
        assert_eq!(probe.get_input_value(), "", "Enabled input clear works");
        println!(
            "PASS: Enter, Space, disabled/loading activation, disabled and enabled input clear"
        );
        return Ok(());
    }
    let ui = Preview::new()?;
    ui.set_canvas_width(width as f32);
    ui.set_canvas_height(height as f32);
    ui.set_light(args.iter().any(|a| a == "light"));
    ui.set_scene(
        args.get(4)
            .filter(|a| {
                ["notes", "files", "files-grid", "files-empty", "files-home", "files-home-list", "settings"].contains(&a.as_str())
            })
            .cloned()
            .unwrap_or_default()
            .into(),
    );
    ui.set_app_view(args.iter().any(|a| a == "app"));
    ui.set_actual_desktop(args.iter().any(|a| a == "desktop" || a == "agent"));
    ui.set_agent_view(args.iter().any(|a| a == "agent"));
    ui.set_launcher_open(args.iter().any(|a| a == "launcher"));
    ui.set_empty_launcher(args.iter().any(|a| a == "empty-launcher"));
    ui.show()?;
    window.set_size(slint::PhysicalSize::new(width, height));
    slint::platform::update_timers_and_animations();
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
    window.request_redraw();
    assert!(window.draw_if_needed(|renderer| {
        renderer.render(pixels.make_mut_slice(), width as usize);
    }));
    if args.iter().any(|a| a == "verify-apps") {
        assert_eq!((width, height), (1280, 800), "App probe requires 1280x800");
        let redraw = || {
            slint::platform::update_timers_and_animations();
            let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.render(buffer.make_mut_slice(), width as usize);
            });
        };
        ui.set_scene("settings".into());
        let page = ui.global::<Appearance>();
        lock_theme_tests::fill_looks(&page, "dusk");
        let modes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (heard, weak) = (modes.clone(), ui.as_weak());
        page.on_set_mode(move |mode| {
            heard.borrow_mut().push(mode);
            weak.unwrap().global::<Appearance>().set_mode(mode);
        });
        redraw();
        click(&window, 1121., 469.);
        assert!(modes.borrow().is_empty(), "Dark is on already: pressing it asks for nothing");
        click(&window, 1072., 469.);
        assert_eq!(*modes.borrow(), [0], "Light asks for the light look");
        redraw();
        key(&window, " ".into());
        assert_eq!(*modes.borrow(), [0], "Space on the choice in force asks for nothing");
        // The wallpapers are below the fold. First light is the third since Lake became the first (#601).
        window.dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(900., 500.),
            delta_x: 0.,
            delta_y: -420.,
        });
        std::thread::sleep(std::time::Duration::from_millis(350));
        redraw();
        click(&window, 682., 590.);
        assert_eq!(ui.get_app_action(), "wallpaper:first-light");
        key(&window, "\n".into());
        assert_eq!(
            ui.get_app_action_count(),
            2,
            "Wallpaper choices also activate with Enter"
        );
        ui.set_scene("files".into());
        redraw();
        let previous = ui.get_app_action_count();
        click(&window, 62., 74.);
        assert_eq!(
            ui.get_app_action_count(),
            previous,
            "Disabled Forward does not navigate"
        );
        click(&window, 26., 74.);
        assert_eq!(ui.get_app_action(), "back");
        assert_eq!(ui.get_app_action_count(), previous + 1);
        ui.set_scene("files-grid".into());
        redraw();
        click(&window, 260., 230.);
        key(&window, "\n".into());
        assert_eq!(
            ui.get_app_action(),
            "folder:Projects",
            "First grid cell navigates its own folder"
        );
        click(&window, 418., 230.);
        key(&window, "\n".into());
        assert_eq!(
            ui.get_app_action(),
            "folder:Personal",
            "Second grid cell is independently reachable"
        );
        // Resize the real component and verify the second grid row at 800.
        ui.set_canvas_width(800.);
        ui.set_canvas_height(600.);
        window.set_size(slint::PhysicalSize::new(800, 600));
        redraw();
        click(&window, 718., 340.);
        assert_eq!(
            ui.get_app_action(),
            "file:Budget.csv",
            "Compact grid wraps and selects the correct file after resizing"
        );
        ui.set_scene("notes".into());
        redraw();
        assert!(ui.get_notes_library() && !ui.get_notes_assistant());
        click(&window, 360., 24.);
        redraw();
        assert!(ui.get_notes_assistant() && !ui.get_notes_library(), "Assistant preserves compact writing space");
        click(&window, 675., 24.);
        assert_eq!(ui.get_app_action(), "save-note", "Save remains reachable beside the open assistant");
        click(&window, 260., 24.);
        redraw();
        assert!(ui.get_notes_library() && !ui.get_notes_assistant(), "Library also preserves compact writing space");
        ui.set_canvas_width(1280.);
        window.set_size(slint::PhysicalSize::new(1280, 600));
        redraw();
        click(&window, 410., 24.);
        redraw();
        assert!(ui.get_notes_library() && ui.get_notes_assistant(), "Wide Notes can show both panels");
        ui.set_canvas_width(800.);
        window.set_size(slint::PhysicalSize::new(800, 600));
        redraw();
        assert!(!ui.get_notes_library() && ui.get_notes_assistant(), "Resizing keeps the assistant without squeezing the editor");
        println!("PASS: Notes panel toggles, reachable Save, and resize handling");
        println!("PASS: light or dark and its idempotence, keyboard wallpaper activation, disabled navigation, adaptive file grid hit targets");
        return Ok(());
    }
    if args.iter().any(|a| a == "verify-launcher") {
        ui.set_launcher_open(true);
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        key(&window, slint::platform::Key::RightArrow.into());
        key(&window, "\n".into());
        assert_eq!(
            ui.get_launched(),
            "notes",
            "Right + Enter launches the selected app"
        );
        assert!(!ui.get_launcher_open(), "Launching closes the launcher");
        ui.set_launcher_open(true);
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        key(&window, "n".into());
        key(&window, slint::platform::Key::Tab.into());
        key(&window, "\n".into());
        assert_eq!(
            ui.get_launched(),
            "notes",
            "Tab selects a result while search contains text"
        );
        assert!(!ui.get_launcher_open());
        ui.set_empty_launcher(true);
        ui.set_launcher_open(true);
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        key(&window, "\n".into());
        assert!(
            ui.get_launcher_open(),
            "Enter with no results does not launch or close"
        );
        key(&window, slint::platform::Key::Escape.into());
        assert!(
            !ui.get_launcher_open(),
            "Escape dismisses the reopened launcher"
        );
        println!("PASS: launcher arrow/Tab selection, launch, reopen, empty results and Escape");
        return Ok(());
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(output)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(pixels.as_bytes())?;
    println!("Rendered {output} ({width}×{height})");
    Ok(())
}

fn key(window: &MinimalSoftwareWindow, text: slint::SharedString) {
    use slint::platform::WindowEvent;
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

fn click(window: &MinimalSoftwareWindow, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

/// The press a context menu is summoned with: the same shape as `click`, right button.
fn right_click(window: &MinimalSoftwareWindow, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Right,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Right,
    });
}
