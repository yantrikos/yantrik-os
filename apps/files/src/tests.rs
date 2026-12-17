use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Model as _, PhysicalSize};
use yantrik_ipc_contracts::files_window::FileEntry;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn native_window_draws_and_selection_updates_keep_the_listing() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    let ui = FilesApp::new().unwrap();
    let mut rows = view::Rows::default();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sent = actions.clone();
    view::wire(&ui, move |action| sent.borrow_mut().push(action));
    let view = View {
        listing: 5,
        browser_path: "~/Documents".into(),
        grid_view: true,
        selected_index: -1,
        ..View::default()
    };
    let entries = ["Reports", "Notes.txt", "Photo.jpg"].map(|name| FileEntry {
        name: name.into(),
        is_dir: name == "Reports",
        ..FileEntry::default()
    });
    rows.show(
        &ui,
        View {
            browser_entries: Some(entries.into()),
            ..view.clone()
        },
    );
    ui.show().unwrap();
    for (width, height) in [(640, 400), (998, 580), (1500, 810)] {
        window.set_size(PhysicalSize::new(width, height));
        window.request_redraw();
        slint::platform::update_timers_and_animations();
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
        assert!(window.draw_if_needed(|r| {
            r.render(pixels.make_mut_slice(), width as usize);
        }));
        assert!(pixels.as_bytes().iter().any(|&v| v != 0));
    }
    let original = ui.get_file_browser_entries();
    for index in [1usize, 2] {
        rows.show(
            &ui,
            View {
                selected: vec![index],
                selected_index: index as i32,
                selection_count: 1,
                ..view.clone()
            },
        );
        assert_eq!(original.row_count(), 3);
        for i in 0..3 {
            assert_eq!(original.row_data(i).unwrap().selected, i == index);
        }
    }
    ui.invoke_file_open("Photo.jpg".into());
    assert!(matches!(actions.borrow().last(), Some(Action::Open(name)) if name == "Photo.jpg"));
    ui.hide().unwrap();
}

#[test]
fn private_input_round_trips_names_without_command_parsing() {
    let name = "two words\n\"quoted\".txt";
    let (tx, rx) = mpsc::sync_channel(1);
    send(&tx, 42, Action::Rename(name.into(), "new.txt".into()));
    let message = serde_json::to_vec(&rx.recv().unwrap()).unwrap();
    let event: Input = serde_json::from_slice(&message).unwrap();
    assert_eq!(event.listing, 42);
    assert!(matches!(event.action, Action::Rename(old, new) if old == name && new == "new.txt"));
}
