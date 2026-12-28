//! The desktop brief is optional, even when the once-a-day timer fired.
#[test]
fn no_filler_when_the_day_is_empty() {
    let bridge = include_str!("../../yantrik-ui/src/bridge.rs");
    assert!(
        !bridge.contains("Looks like a quiet day ahead"),
        "the bridge fabricated an item"
    );
    let card = include_str!("../ui/components/morning_brief.slint");
    assert!(
        !card.contains("Have a great day."),
        "evening greetings must not promise a great day"
    );
    assert!(
        card.contains("sections.length > 0"),
        "empty data has no card or click target"
    );
}

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowAdapter;
use slint::ComponentHandle;
use std::rc::Rc;
use yantrik_ui_slint::{App, BriefSection};

struct Screen(Rc<MinimalSoftwareWindow>);

impl slint::platform::Platform for Screen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(1)
    }
}

#[test]
fn an_expanded_item_shows_its_words_beside_the_open_chat() {
    std::thread::Builder::new()
        .stack_size(24 * 1024 * 1024)
        .spawn(render)
        .unwrap()
        .join()
        .unwrap();
}

fn render() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Screen(window.clone()))).unwrap();
    let ui = App::new().unwrap();
    ui.set_current_screen(1);
    ui.set_lens_chat_mode(true);
    ui.set_lens_open(true);
    ui.show().unwrap();
    window.set_size(slint::PhysicalSize::new(1280, 800));
    let draw = || {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1280, 800);
        slint::platform::update_timers_and_animations();
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(pixels.make_mut_slice(), 1280);
        });
        pixels
    };
    let _ = draw();
    let off = draw();
    ui.set_morning_brief_visible(true);
    assert!(
        off.as_bytes() == draw().as_bytes(),
        "no painted card without items"
    );
    let item = |words: &str| {
        ui.set_morning_brief_sections(slint::ModelRc::new(slint::VecModel::from(vec![
            BriefSection {
                label: "Calendar".into(),
                content: words.into(),
                expanded: true,
                ..Default::default()
            },
        ])));
        draw()
    };
    let first = item("Design review at nine");
    let second = item("Dentist at three");
    // Same header, same row height. Only the body of the item can change these pixels.
    assert!(
        (100..200).any(|y| {
            let x = y * 1280 + 420;
            first.as_slice()[x..x + 365] != second.as_slice()[x..x + 365]
        }),
        "the expanded row clipped its content"
    );
}
