//! The page as the person has it: the shell's own window and wiring, pressed by pointer, and what
//! is then on the disk. Set `YANTRIK_LOOK_SHOTS` to a folder to keep the pictures.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, Model as _, Rgb8Pixel, SharedPixelBuffer};

use super::*;

struct Screen(Rc<MinimalSoftwareWindow>, Rc<Cell<u64>>);
impl Platform for Screen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(self.1.get())
    }
}

struct Page {
    ui: App,
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<u64>>,
    home: crate::test_home::Home,
}

impl Page {
    fn open(tag: &str, size: (u32, u32), settings: &str) -> Self {
        let home = crate::test_home::Home::new(tag);
        let folder = home.path().join(".config/yantrik");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("settings.yaml"), settings).unwrap();
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(1));
        slint::platform::set_platform(Box::new(Screen(window.clone(), clock.clone()))).unwrap();
        let ui = App::new().unwrap();
        ui.set_wallpaper_path(settings::now().wallpaper.into());
        restore(&ui);
        wire(&ui);
        ui.set_settings_display_resolution(format!("{} x {}", size.0, size.1).into());
        ui.set_clock_text("19:19".into());
        ui.set_date_text("Fri 1 Jan".into());
        let pages = crate::config_store::setting_index::PAGES.iter().enumerate();
        ui.set_settings_categories(rows(
            pages.map(|(id, label)| crate::SettingsCategoryItem { id: id as i32, label: (*label).into(), icon: "".into() }).collect(),
        ));
        ui.set_current_screen(7);
        ui.show().unwrap();
        window.set_size(slint::PhysicalSize::new(size.0, size.1));
        let page = Page { ui, window, clock, home };
        page.draw();
        page
    }

    fn draw(&self) -> SharedPixelBuffer<Rgb8Pixel> {
        let size = self.window.size();
        let mut image = SharedPixelBuffer::new(size.width, size.height);
        for _ in 0..3 {
            self.clock.set(self.clock.get() + 300);
            slint::platform::update_timers_and_animations();
            self.window.request_redraw();
            self.window.draw_if_needed(|r| {
                r.render(image.make_mut_slice(), size.width as usize);
            });
        }
        image
    }

    fn press(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        self.window.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        self.window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        self.window.dispatch_event(WindowEvent::PointerExited);
        self.draw();
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.home.path().join(".config/yantrik/settings.yaml")).unwrap()
    }

    /// What an open app reads of it.
    fn an_app_reads(&self) -> Look {
        Kept::read(&serde_yaml::from_str(&self.file()).unwrap(), 95, 100).look()
    }

    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("YANTRIK_LOOK_SHOTS") else { return };
        let image = self.draw();
        let file = std::fs::File::create(Path::new(&folder).join(format!("{name}.png"))).unwrap();
        let mut png = png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        png.write_header().unwrap().write_image_data(image.as_bytes()).unwrap();
    }
}

fn on_a_wide_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(24 * 1024 * 1024).spawn(test).unwrap().join().unwrap();
}

const BEFORE: &str = "dark_mode: true\naccent_color: cyan\ntheme: lake\nwallpaper: lake\nuser_name: Ana\n";

/// Where the look at `i` (in the page's order) stands, in the window.
fn picture(page: &Page, i: usize) -> (f32, f32) {
    let themes = page.ui.global::<crate::SettingGuide>().get_layout().themes;
    let (w, h) = (themes.w / 4.0, themes.h / 2.0);
    (themes.x + w * (i % 4) as f32 + w / 2.0, themes.y + h * (i / 4) as f32 + 60.0)
}

#[test]
fn a_press_on_each_look_changes_the_shell_and_the_file_and_take_back_undoes_it() {
    // One window to a thread: Slint's platform is set once in each.
    for size in [(1280, 800), (1920, 1080)] {
        on_a_wide_stack(move || {
            let page = Page::open(&format!("look-page-{}", size.0), size, BEFORE);
            let at = |name: &str| page.keep(&format!("appearance-{}-{name}", size.0));
            at("before");
            assert!(!page.ui.global::<Appearance>().get_can_take_back());
            for (i, t) in ordered().into_iter().enumerate() {
                let (x, y) = picture(&page, i);
                page.press(x, y);
                let own = Look::resolve(&t.id, t.dark, "", "");
                assert_eq!(page.ui.get_settings_theme().as_str(), t.id, "{}", t.id);
                assert_eq!(page.an_app_reads(), own, "{}: an open app reads the same", t.id);
                let mode = page.ui.global::<ThemeMode>();
                assert_eq!((mode.get_dark(), mode.get_look_window()), (t.dark, colour(own.window)), "{}", t.id);
                // The page's own ground wears it in the same frame.
                let image = page.draw();
                let guide = page.ui.global::<crate::SettingGuide>().get_layout();
                let corner = image.as_slice()[(guide.port.y as usize + 6) * image.width() as usize + guide.port.x as usize + 6];
                assert_eq!([corner.r, corner.g, corner.b], own.window, "{}", t.id);
                at(&t.id);
            }
            assert!(page.file().contains("wallpaper: lake"), "the wallpaper stays: {}", page.file());
            assert!(page.file().contains("user_name: Ana"), "and everything else");
            // One step for each press, and back to what was there.
            let mut steps = 0;
            while page.ui.global::<Appearance>().get_can_take_back() {
                page.ui.global::<Appearance>().invoke_take_back();
                steps += 1;
            }
            assert_eq!((steps, page.ui.get_settings_theme().as_str()), (ordered().len(), "midnight"));
            page.ui.hide().unwrap();
        });
    }
}

#[test]
fn every_other_choice_of_the_page_is_kept_and_taken_back() {
    on_a_wide_stack(|| {
        let page = Page::open("look-rows", (1280, 800), BEFORE);
        let shown = page.ui.global::<Appearance>();
        let start = now();
        shown.invoke_pick_accent(4);
        assert_eq!(page.an_app_reads().accent, looks::rgb("#7BE0B0").unwrap());
        shown.invoke_pick_window(5);
        assert_eq!(page.an_app_reads().window, looks::rgb("#2B2410").unwrap());
        assert!(!shown.get_looks().iter().any(|l| l.chosen), "with a window colour of the person's own none of the eight is on");
        page.draw();
        page.keep("appearance-1280-own-colours");
        assert!(shown.invoke_set_accent("ff8fb8".into()));
        assert!(!shown.invoke_set_accent("pinkish".into()), "no colour, and it says so");
        assert_eq!(now().now.accent, "#FF8FB8");
        shown.invoke_set_see_through(12);
        assert_eq!(see_through::read_file(&page.home.path().join(".config/yantrik").join(see_through::DEFAULT_FILE)), Some(88));
        shown.invoke_set_icons(1);
        assert_eq!(page.ui.global::<ThemeMode>().get_icon_style(), 1);
        shown.invoke_set_keep_wallpaper(false);
        shown.invoke_choose_look("ember".into());
        assert_eq!(page.ui.get_wallpaper_path().as_str(), looks::find("ember").unwrap().wallpaper, "the look brought its picture");
        shown.invoke_set_text_size(125);
        assert_eq!(page.ui.global::<TextScale>().get_factor(), 1.25);
        page.ui.invoke_wallpaper_changed("aurora".into());
        assert!(shown.get_has_picture());
        page.ui.invoke_toggle_dark_mode();
        assert_eq!((page.ui.get_settings_dark_mode(), page.ui.get_settings_theme().as_str()), (false, "sand"), "the Dark style tile");
        while shown.get_can_take_back() {
            shown.invoke_take_back();
        }
        assert_eq!(now(), start);
        assert_eq!(page.ui.get_wallpaper_path().as_str(), "lake");
        assert_eq!(page.ui.global::<TextScale>().get_factor(), 1.0);
        // Leaving and coming back: what was done before stays.
        shown.invoke_pick_accent(1);
        shown.invoke_shown();
        assert!(!shown.get_can_take_back());
        page.ui.hide().unwrap();
    });
}

#[test]
fn match_my_wallpaper_shows_at_once_and_a_lost_picture_changes_nothing() {
    on_a_wide_stack(|| {
        let page = Page::open("look-match", (1280, 800), BEFORE);
        let shown = page.ui.global::<Appearance>();
        for wallpaper in ["lake", "sunset", "first-light"] {
            page.ui.invoke_wallpaper_changed(wallpaper.into());
            let before = page.an_app_reads();
            shown.invoke_match_wallpaper();
            let look = page.an_app_reads();
            assert_ne!(look, before, "{wallpaper}");
            assert!(look.readable(look.text) && look.readable(look.second_text) && look.readable(look.accent), "{wallpaper}");
            assert_eq!(page.ui.global::<ThemeMode>().get_look_window(), colour(look.window));
            page.keep(&format!("appearance-1280-match-{wallpaper}"));
        }
        let kept = now();
        page.ui.invoke_wallpaper_changed("/nowhere/boat.jpg".into());
        assert_eq!(now(), kept);
        assert_eq!(page.ui.get_wallpaper_path().as_str(), "first-light");
        page.ui.hide().unwrap();
    });
}

#[test]
fn a_wallpaper_or_the_text_size_leaves_the_terminals_colours_alone() {
    on_a_wide_stack(|| {
        let page = Page::open("look-quiet", (1280, 800), BEFORE);
        page.ui.invoke_wallpaper_changed("aurora".into());
        page.ui.global::<Appearance>().invoke_set_text_size(125);
        assert!(page.file().contains("theme_chosen: false"), "nobody chose a look: {}", page.file());
        page.ui.global::<Appearance>().invoke_choose_look("dusk".into());
        assert!(page.file().contains("theme_chosen: true"));
        page.ui.hide().unwrap();
    });
}

/// Silver with nightfall kept was grey on a real machine: the picture is drawn as it is, to the
/// pixel, and the words on it and on the lock are white.
#[test]
fn a_light_look_leaves_a_dark_wallpaper_alone() {
    on_a_wide_stack(|| {
        let page = Page::open("look-night", (1280, 800), "dark_mode: true\ntheme: dusk\nwallpaper: nightfall\nkeep_wallpaper: true\nuser_name: Ana\n");
        page.ui.set_current_screen(1);
        // Right of the words, under the card, over the timeline: nothing stands there.
        let bare = |image: &SharedPixelBuffer<Rgb8Pixel>| -> Vec<Rgb8Pixel> {
            (340..360).flat_map(|y| (20..600).map(move |x| y * 1280 + x)).map(|at| image.as_slice()[at]).collect()
        };
        let dusk = bare(&page.draw());
        page.ui.global::<Appearance>().invoke_choose_look("silver".into());
        assert_eq!(page.ui.get_wallpaper_path().as_str(), "nightfall");
        assert!(bare(&page.draw()) == dusk, "the picture itself changed with the look");
        let mode = page.ui.global::<ThemeMode>();
        let white = Color::from_rgb_u8(255, 255, 255);
        assert_eq!((mode.get_picture_ink(), mode.get_lock_ink()), (white, white));
        assert_eq!((mode.get_desk_veil(), mode.get_line_veil(), mode.get_lock_veil()), (0.0, 0.0, 0.0));
        let line = yantrik_ui_kit::look_line::LookLine::read(&line()).unwrap();
        assert!(!line.dark && line.lock_veil == 0.0, "the lock client is told the same");
        page.keep("home-1280-silver-over-nightfall");
        page.ui.hide().unwrap();
    });
}
