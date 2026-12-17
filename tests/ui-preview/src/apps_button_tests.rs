//! The taskbar's Apps button, pressed on the screens it did nothing on (#219): the whole shell,
//! app.slint's App, with a real pointer press on the button. The launcher is drawn on the desktop
//! screen, so from About, Notifications, Recipes or Settings the press flipped a property nothing
//! drew. Now it goes to the desktop, puts the Lens away, and the launcher is on screen.
use super::*;

fn save(pixels: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, path: &str, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels.as_bytes())?;
    println!("Rendered {path} ({width}×{height})");
    Ok(())
}

pub fn run(w: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = (1280u32, 800u32);
    let ui = App::new()?;
    ui.set_current_screen(1);
    ui.show()?;
    w.set_size(slint::PhysicalSize::new(width, height));
    let draw = || {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        for _ in 0..2 {
            slint::platform::update_timers_and_animations();
            w.request_redraw();
            w.draw_if_needed(|r| { r.render(pixels.make_mut_slice(), width as usize); });
        }
        pixels
    };
    draw();

    // The button is the first thing in the dock, at its left end; the dock is centred. Found by pressing
    // along the dock from the left until the launcher opens, so a change of padding does not break this.
    let taskbar_y = height as f32 - 24.0;
    let mut button_x = None;
    for x in (556..720).step_by(4) {
        click(w, x as f32, taskbar_y);
        draw();
        if ui.get_app_grid_open() {
            button_x = Some(x as f32);
            break;
        }
    }
    let button_x = button_x.expect("the Apps button opens the launcher from the desktop");
    click(w, button_x, taskbar_y);
    draw();
    assert!(!ui.get_app_grid_open(), "a second press closes it again");

    // Exercise the launcher over screens the shell still hosts.
    for (screen, name) in [(16, "About"), (9, "Notifications"), (35, "Recipes"), (7, "Settings")] {
        ui.set_app_grid_open(false);
        ui.set_current_screen(screen);
        ui.set_lens_open(true);
        let before = draw();
        click(w, button_x, taskbar_y);
        let after = draw();
        assert!(ui.get_app_grid_open(), "the Apps button opens the launcher from {name}");
        assert_eq!(ui.get_current_screen(), 1, "from {name} it goes to the desktop, where the launcher is drawn");
        assert!(!ui.get_lens_open(), "and from {name} it puts the Lens away, which would cover the launcher");
        // It is on screen: the middle of the display changed.
        let (x0, x1, y0, y1) = (320usize, 960usize, 200usize, 600usize);
        let changed = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| y * width as usize + x))
            .filter(|&i| before.as_slice()[i] != after.as_slice()[i])
            .count();
        assert!(changed > 20_000, "from {name}, the launcher is drawn: only {changed} pixels changed");
        if screen == 16 {
            save(&after, output, width, height)?;
        }
    }

    // Tapping Y shows Changes on the current screen. Ask still reaches the Lens
    // from anywhere (#241). Find Y from the right, as for Apps above.
    let shown: Rc<std::cell::Cell<u32>> = Rc::default();
    {
        let shown = shown.clone();
        ui.on_show_desktop(move || shown.set(shown.get() + 1));
    }
    ui.set_active_harness_name("Hermes".into());
    ui.set_app_grid_open(false);
    ui.set_lens_open(false);
    ui.set_current_screen(16);
    draw();
    let mut chat_x = None;
    for x in (556..720).rev().step_by(4).map(|x| x as f32) {
        click(w, x, taskbar_y);
        draw();
        if ui.get_changes_open() {
            chat_x = Some(x);
            break;
        }
    }
    let chat_x = chat_x.expect("the Y button opens Changes");
    assert_eq!(ui.get_current_screen(), 16, "Changes stays over About");
    assert!(!ui.get_lens_open());
    assert_eq!(shown.get(), 0, "finding Y did not press Show desktop");
    key(w, slint::platform::Key::Escape.into());
    draw();
    assert!(!ui.get_changes_open() && !ui.get_lens_open(), "Escape dismisses Changes");
    click(w, chat_x, taskbar_y);
    draw();
    // The empty dock is centred and the footer sits just above it.
    let ask = || click(w, width as f32 / 2.0 - 10.0, height as f32 - 110.0);
    ask();
    draw();
    assert!(ui.get_lens_open() && !ui.get_changes_open());
    assert_eq!(ui.get_current_screen(), 1, "Ask reaches the desktop from About");
    for (screen, name) in [(7, "Settings"), (35, "Recipes")] {
        ui.set_lens_open(false);
        ui.set_app_grid_open(true);
        ui.set_current_screen(screen);
        draw();
        click(w, chat_x, taskbar_y);
        draw();
        assert!(ui.get_changes_open() && !ui.get_lens_open());
        ask();
        draw();
        assert!(ui.get_lens_open() && !ui.get_changes_open(), "Ask opens the Lens from {name}");
        assert_eq!(ui.get_current_screen(), 1, "from {name}, on the desktop");
        assert!(!ui.get_app_grid_open(), "and from {name} it puts the launcher away");
    }

    // Show desktop is the very corner: a pointer thrown there lands on the last pixel of both
    // edges, and that press reaches it without touching Chat.
    let lens_before = ui.get_lens_open();
    click(w, width as f32 - 1.0, height as f32 - 1.0);
    draw();
    assert_eq!(shown.get(), 1, "a press on the bottom-right pixel is Show desktop");
    assert_eq!(ui.get_lens_open(), lens_before, "and not Chat");
    click(w, width as f32 - 6.0, taskbar_y);
    draw();
    assert_eq!(shown.get(), 2, "the strip is the corner's whole height, not just its last pixel");
    save(&draw(), &output.replace(".png", "-chat.png"), width, height)?;

    // Files launches outside the shell. Check the launch without a screen
    // change, then exercise Hold Y over a real shell screen (#1777).
    // Deliver motion to the shell before pressing, as a single pointer would.
    use slint::platform::{PointerEventButton, WindowEvent};
    ui.set_lens_open(false);
    let pins = |opened| {
        let buttons = ["files", "browser", "terminal", "notes", "email", "calendar"].into_iter().map(|id| {
            let active = opened && id == "files";
            DockButton {
                app_id: id.into(), icon_id: id.into(), label: id.into(), title: id.into(),
                running: active, focused: active, windows: i32::from(active), pinned: true,
                ..Default::default()
            }
        }).collect::<Vec<_>>();
        ui.set_dock_buttons(slint::ModelRc::new(slint::VecModel::from(buttons)));
    };
    pins(false);
    let launched = Rc::new(std::cell::Cell::new(false));
    let seen = launched.clone();
    ui.on_launch_app(move |id| {
        assert_eq!(id, "files");
        seen.set(true);
    });
    ui.on_taskbar_window_clicked(|_, _| panic!("a hold on Y reached an app tile"));
    let edges = Rc::new(std::cell::RefCell::new(Vec::new()));
    let events = edges.clone();
    ui.on_y_held(move |on| events.borrow_mut().push(on));
    draw();
    let before = ui.get_current_screen();
    click(w, 498., 768.);
    assert!(launched.get());
    assert_eq!(ui.get_current_screen(), before);
    pins(true);
    ui.set_current_screen(16);
    let about = draw();
    assert_eq!(ui.get_current_screen(), 16);
    let position = slint::LogicalPosition::new(840., 768.);
    let button = PointerEventButton::Left;
    for pass in 0..2 {
        w.dispatch_event(WindowEvent::PointerMoved { position });
        w.dispatch_event(WindowEvent::PointerPressed { position, button });
        draw();
        std::thread::sleep(std::time::Duration::from_millis(320));
        let held = draw();
        assert_eq!(edges.take(), [true]);
        let changed = (100..600).flat_map(|y| (100..1100).map(move |x| y * width as usize + x))
            .filter(|&i| about.as_slice()[i] != held.as_slice()[i]).count();
        assert!(changed > 200_000, "About dimmed during Hold Y");
        if pass == 0 {
            save(&held, &output.replace(".png", "-about-hold.png"), width, height)?;
        }
        w.dispatch_event(WindowEvent::PointerReleased { position, button });
        draw();
        assert_eq!(edges.take(), [false]);
        assert_eq!(ui.get_current_screen(), 16, "About stayed in front");
        assert!(!ui.get_changes_open() && !ui.get_lens_open());
        assert_eq!(shown.get(), 2, "neither hold invoked Show desktop");
    }

    println!(
        "PASS: the Apps button opens the launcher from the desktop and closes it again; from About, Notifications, Recipes and Settings it goes to the desktop, puts the Lens away and the launcher is drawn; Y opens Changes and Ask reaches the Lens from About, Settings and Recipes; Show desktop is the bottom-right corner and two holds on Y leave About in front"
    );
    Ok(())
}
