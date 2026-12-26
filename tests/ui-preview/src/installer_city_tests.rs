use super::*;
use crate::installer_cities as cities;
use crate::installer_rules as rules;
use slint::platform::Key;
use slint::{ModelRc, SharedPixelBuffer, SharedString, VecModel};

/// The Review's timezone row asks for a city, not for `Region/City` (#1989).
///
/// On a fresh install the row said UTC; "Change" opened a field already holding "UTC" without the
/// cursor in it, and "Chicago" was refused: only "America/Chicago" was taken. A stranger was
/// stuck. Checked as a person meets it, with the production city search (`installer_cities.rs`),
/// the production rules, and the production screen:
///
/// - Change opens the field empty with the cursor in it (typing goes into it with no click), and
///   nothing is complained about while it is empty or being typed;
/// - "chic" lists Chicago, Enter takes it, and the zone handed on is still `America/Chicago`;
/// - Down moves through the matches, a click takes one, Escape keeps the old zone;
/// - nothing found says so, in words, and Enter then takes nothing;
/// - the Review's long rows (Encryption, Keyboard) take a second line instead of an ellipsis.
pub fn run(window: &MinimalSoftwareWindow, output: &str) -> Result<(), Box<dyn std::error::Error>> {
    for (w, h) in [(1280u32, 800u32), (800, 600)] {
        let zoneinfo = fixture_zoneinfo()?;
        city_field(window, output, w, h, &zoneinfo)?;
        typed_text_is_never_lost(window, output, w, h, &zoneinfo)?;
        nothing_cut_off(window, output, w, h, &zoneinfo)?;
        std::fs::remove_dir_all(&zoneinfo)?;
    }
    println!("PASS: the timezone row opens empty with the cursor in it, finds Chicago from \"chic\", takes it with Enter or a click, keeps the old zone on Escape, and says so when nothing is found");
    println!("PASS: Install, Back and Tab with the field open and a place marked take that place; text that finds nothing keeps Install off; Escape leaves the question; the city chosen is the city said");
    println!("PASS: the Review's long values take a second line instead of being cut off, the keyboard reads as its name, at 1280x800 and 800x600");
    Ok(())
}

/// Zones this fixture system has: a slice of zone.tab, in zone.tab's order (by country).
const ZONE_TAB: &str = "\
AU\t-3352+15113\tAustralia/Sydney
AU\t-3749+14458\tAustralia/Melbourne
BR\t-2332-04637\tAmerica/Sao_Paulo
DE\t+5230+01322\tEurope/Berlin
DE\t+4742+00841\tEurope/Busingen
ES\t+4024-00341\tEurope/Madrid
FR\t+4852+00220\tEurope/Paris
GB\t+513030-0000731\tEurope/London
IN\t+2232+08822\tAsia/Kolkata
JP\t+353916+1394441\tAsia/Tokyo
MX\t+1924-09909\tAmerica/Mexico_City
US\t+404251-0740023\tAmerica/New_York
US\t+415100-0873900\tAmerica/Chicago
US\t+340308-1181434\tAmerica/Los_Angeles
ZA\t-2615+02800\tAfrica/Johannesburg
";

const COUNTRIES: &str = "\
AU\tAustralia
BR\tBrazil
DE\tGermany
ES\tSpain
FR\tFrance
GB\tBritain (UK)
IN\tIndia
JP\tJapan
MX\tMexico
US\tUnited States
ZA\tSouth Africa
";

/// A zone database with a file for each zone above, and UTC.
fn fixture_zoneinfo() -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("yos-preview-cities-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for zone in ZONE_TAB.lines().filter_map(|l| l.split('\t').nth(2)).chain(["UTC"]) {
        let path = dir.join(zone);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, b"TZif")?;
    }
    Ok(dir)
}

/// The Review screen as the shell wires it: the production rules and city search, a clock fixed
/// at 16:05 so a picture is the same twice.
fn review(width: u32, height: u32, zoneinfo: &std::path::Path) -> Result<InstallerProbe, Box<dyn std::error::Error>> {
    let ui = InstallerProbe::new()?;
    ui.set_canvas_width(width as f32);
    ui.set_canvas_height(height as f32);
    let zi = zoneinfo.to_path_buf();
    ui.on_check_timezone(move |t| rules::timezone_problem(&t, &zi).unwrap_or_default().into());
    let zi = zoneinfo.to_path_buf();
    ui.on_city_matches(move |typed| {
        let exists = |z: &str| zi.join(z).is_file();
        let found: Vec<CityChoice> = cities::find(ZONE_TAB, COUNTRIES, &typed, &exists)
            .into_iter()
            .map(|c| CityChoice { zone: c.zone.into(), label: c.label.into() })
            .collect();
        ModelRc::new(VecModel::from(found))
    });
    ui.on_zone_display(|zone, chosen_as| {
        *LAST_DISPLAY.lock().unwrap() = (zone.to_string(), chosen_as.to_string());
        let name = if chosen_as.is_empty() {
            cities::label_for(ZONE_TAB, COUNTRIES, &zone).unwrap_or_else(|| zone.to_string())
        } else {
            chosen_as.to_string()
        };
        format!("{name} \u{b7} 16:05").into()
    });
    ui.on_layout_short(|label| rules::layout_short(&label).into());
    ui.set_selected_disk("sda".into());
    ui.on_is_macos_disk(|d, l| rules::disk_in_list(&d, &l));
    let layouts: Vec<KeyboardChoice> = rules::layout_choices("us")
        .into_iter()
        .map(|(code, label)| KeyboardChoice { code: code.into(), label: label.into() })
        .collect();
    ui.set_keyboards(ModelRc::new(VecModel::from(layouts)));
    ui.set_timezone("UTC".into());
    ui.set_step(3);
    ui.show()?;
    Ok(ui)
}

/// The last (zone, words chosen by) the row asked to have said: what the row would read.
static LAST_DISPLAY: std::sync::Mutex<(String, String)> = std::sync::Mutex::new((String::new(), String::new()));

struct Shots<'a> {
    window: &'a MinimalSoftwareWindow,
    output: &'a str,
    width: u32,
    height: u32,
}

impl Shots<'_> {
    fn draw(&self) -> SharedPixelBuffer<slint::Rgb8Pixel> {
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            self.window.request_redraw();
            self.window.draw_if_needed(|_| {});
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        slint::platform::update_timers_and_animations();
        let mut p = SharedPixelBuffer::<slint::Rgb8Pixel>::new(self.width, self.height);
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render(p.make_mut_slice(), self.width as usize);
        });
        p
    }

    fn save(&self, name: &str) -> Result<SharedPixelBuffer<slint::Rgb8Pixel>, Box<dyn std::error::Error>> {
        let pixels = self.draw();
        let path = self.output.replace(".png", &format!("-{}x{}-{name}.png", self.width, self.height));
        let mut e = png::Encoder::new(BufWriter::new(File::create(path)?), self.width, self.height);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(pixels.as_bytes())?;
        Ok(pixels)
    }

    fn press(&self, k: impl Into<SharedString>) {
        key(self.window, k.into());
        self.draw();
    }

    fn type_text(&self, text: &str) {
        for c in text.chars() {
            self.press(c.to_string());
        }
    }
}

fn city_field(
    window: &MinimalSoftwareWindow,
    output: &str,
    width: u32,
    height: u32,
    zoneinfo: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let ui = review(width, height, zoneinfo)?;
    window.set_size(slint::PhysicalSize::new(width, height));
    let shots = Shots { window, output, width, height };
    let at = format!("{width}x{height}");

    let first = shots.save("city-asking")?;
    let amber = crate::installer_timezone_tests::amber_pixels(&first, width);
    assert!(amber.len() >= 100, "{at}: the unanswered row is amber, as before");
    let row_y = amber.iter().map(|p| p.1).min().unwrap() as f32 + 7.0;
    // Change sits at the right end of the card's row; the card is 460 wide, padded 16.
    let change_x = width as f32 / 2.0 + 214.0 - 24.0;
    let open_change = |ui: &InstallerProbe| {
        // Once the question is answered the card is a row shorter and sits lower: try that too.
        for dy in [0.0, 16.0, 8.0, 24.0, -8.0] {
            for dx in [0.0, -10.0, 8.0, -18.0] {
                click(window, change_x + dx, row_y + dy);
                shots.draw();
                if ui.get_timezone_editing() {
                    return true;
                }
            }
        }
        false
    };

    // Change opens the field empty, with the cursor in it.
    assert!(open_change(&ui), "{at}: Change opens the field");
    assert_eq!(ui.get_timezone_query(), "", "{at}: the field is empty, not holding \"UTC\"");
    assert_eq!(ui.get_timezone_matches(), 0, "{at}: nothing is listed for nothing typed");
    let opened = shots.save("city-open")?;
    // Only the question is amber (it stays until a place is taken or Yes is pressed): nothing
    // new is, so nothing is complained about while the field is empty.
    assert!(
        crate::installer_timezone_tests::amber_pixels(&opened, width).len() <= amber.len(),
        "{at}: nothing is complained about while the field is empty"
    );
    assert_eq!(ui.get_timezone(), "UTC", "{at}: opening changes nothing");

    // Typing goes into the field with no click on it: the cursor was there.
    shots.type_text("chic");
    assert_eq!(ui.get_timezone_query(), "chic", "{at}: typed text lands in the field");
    assert_eq!(ui.get_timezone_matches(), 1, "{at}: chic finds one place");
    assert_eq!(ui.get_timezone_first_match(), "Chicago, United States");
    assert_eq!(ui.get_timezone(), "UTC", "{at}: nothing is taken until Enter");
    let typing = shots.save("city-typing")?;
    assert!(
        crate::installer_timezone_tests::amber_pixels(&typing, width).len() <= amber.len(),
        "{at}: nothing is complained about while typing"
    );
    shots.press(Key::UpArrow);
    shots.press(Key::DownArrow);
    assert!(ui.get_timezone_editing(), "{at}: the arrows only move through the list");
    shots.press("\n");
    assert_eq!(ui.get_timezone(), "America/Chicago", "{at}: Enter takes it, and the IANA name is what is kept");
    assert!(!ui.get_timezone_editing(), "{at}: and closes the field");
    let chosen = shots.save("city-chosen")?;
    assert!(
        crate::installer_timezone_tests::amber_pixels(&chosen, width).is_empty(),
        "{at}: choosing answers \"Is this your timezone?\""
    );

    // The arrows: "m" lists Melbourne, Madrid, Mexico City; one Down is Madrid.
    assert!(open_change(&ui), "{at}: Change opens the field again");
    assert_eq!(ui.get_timezone_query(), "", "{at}: empty again, not holding the last zone");
    shots.type_text("m");
    assert!(ui.get_timezone_matches() >= 3, "{at}: m lists several");
    assert_eq!(ui.get_timezone_first_match(), "Melbourne, Australia");
    shots.press(Key::DownArrow);
    shots.save("city-list-second")?;
    shots.press("\n");
    assert_eq!(ui.get_timezone(), "Europe/Madrid", "{at}: Down then Enter takes the second match");

    // Escape keeps the old zone.
    assert!(open_change(&ui), "{at}: Change opens the field");
    shots.type_text("ber");
    assert_eq!(ui.get_timezone_first_match(), "Berlin, Germany");
    shots.press(Key::Escape);
    assert!(!ui.get_timezone_editing(), "{at}: Escape closes the field");
    assert_eq!(ui.get_timezone(), "Europe/Madrid", "{at}: and keeps the old zone");
    shots.save("city-escaped")?;

    // Nothing found: said in words, and Enter takes nothing.
    assert!(open_change(&ui), "{at}: Change opens the field");
    shots.type_text("zzzz");
    assert_eq!(ui.get_timezone_matches(), 0);
    let none = shots.save("city-none")?;
    assert!(
        crate::installer_timezone_tests::amber_pixels(&none, width).is_empty(),
        "{at}: finding nothing is said quietly, not as an error"
    );
    shots.press("\n");
    assert!(ui.get_timezone_editing(), "{at}: Enter with nothing listed takes nothing");
    assert_eq!(ui.get_timezone(), "Europe/Madrid");

    // A click takes a match. The list is found by what typing changed on screen.
    shots.press(Key::Escape);
    assert!(open_change(&ui), "{at}: Change opens the field");
    let before = shots.draw();
    shots.type_text("tok");
    let after = shots.draw();
    // The picked row is drawn in the accent glow: a run of that colour down a column between the
    // row's name and its "Enter" is the row, and a click on its middle takes it. (The card is
    // centred, so everything moved when the list opened; the picture is the only fixed point.)
    let _ = before;
    let column = (width / 2 + 60) as usize;
    let glow = |y: usize| {
        let p = after.as_slice()[y * width as usize + column];
        (30..=70).contains(&p.r) && (70..=130).contains(&p.b) && p.b as i32 - p.r as i32 >= 30
    };
    let start = (0..height as usize).find(|&y| glow(y) && glow(y + 8)).expect("the picked row is drawn");
    let end = (start..height as usize).find(|&y| !glow(y)).unwrap();
    click(window, width as f32 / 2.0, (start + end) as f32 / 2.0);
    shots.draw();
    assert_eq!(ui.get_timezone(), "Asia/Tokyo", "{at}: a click on the match takes it");
    assert!(!ui.get_timezone_editing());

    // Nothing was ever handed on but a real zone.
    assert_eq!(rules::timezone_problem(&ui.get_timezone(), zoneinfo), None);
    ui.hide()?;
    Ok(())
}

/// What typing a place and then moving on does with it (the review of #1992): a place marked in
/// the open field is taken by Install, by Back and by Tab, never dropped; text that finds nothing
/// keeps Install off; Escape leaves the question where it was; the place said is the place chosen.
fn typed_text_is_never_lost(
    window: &MinimalSoftwareWindow,
    output: &str,
    width: u32,
    height: u32,
    zoneinfo: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let at = format!("{width}x{height}");
    let shots = Shots { window, output, width, height };
    window.set_size(slint::PhysicalSize::new(width, height));
    let forward_x = width as f32 / 2.0 + 86.0;
    let back_x = width as f32 / 2.0 - 86.0;
    // Points up a column from the bottom, as a person finds a button, until `done`.
    let press_up = |x: f32, done: &dyn Fn() -> bool| -> bool {
        let mut y = height as f32 - 6.0;
        while y > 0.0 {
            click(window, x, y);
            shots.draw();
            if done() {
                return true;
            }
            y -= 6.0;
        }
        false
    };
    // A fresh Review with the field open and `typed` in it.
    let typed = |text: &str| -> Result<(InstallerProbe, f32), Box<dyn std::error::Error>> {
        let ui = review(width, height, zoneinfo)?;
        let first = shots.draw();
        let amber = crate::installer_timezone_tests::amber_pixels(&first, width);
        let row_y = amber.iter().map(|p| p.1).min().unwrap() as f32 + 7.0;
        for dx in [0.0, -10.0, 8.0] {
            click(window, width as f32 / 2.0 + 190.0 + dx, row_y);
            shots.draw();
            if ui.get_timezone_editing() {
                break;
            }
        }
        assert!(ui.get_timezone_editing(), "{at}: Change opens the field");
        shots.type_text(text);
        Ok((ui, amber.len() as f32))
    };

    // Install with the field open and Chicago marked installs on Chicago.
    let (ui, _) = typed("Chicago")?;
    assert_eq!(ui.get_timezone_first_match(), "Chicago, United States");
    assert!(ui.get_can_install(), "{at}: a marked place does not stop Install");
    assert!(press_up(forward_x, &|| ui.get_step() == 4), "{at}: Install can be pressed with the field open");
    assert!(
        ui.get_installed_with().contains("|America/Chicago|"),
        "{at}: Install took the marked place, not UTC: {}",
        ui.get_installed_with()
    );
    ui.hide()?;

    // Back takes it too, and the Review remembers it.
    let (ui, _) = typed("chic")?;
    assert!(press_up(back_x, &|| ui.get_step() == 2), "{at}: Back can be pressed with the field open");
    assert_eq!(ui.get_timezone(), "America/Chicago", "{at}: Back took the marked place");
    assert!(ui.get_timezone_answered(), "{at}: and that answers the question");
    ui.hide()?;

    // Tab out of the field takes it.
    let (ui, _) = typed("chic")?;
    shots.press(Key::Tab);
    assert_eq!(ui.get_timezone(), "America/Chicago", "{at}: leaving the field took the marked place");
    assert!(!ui.get_timezone_editing());
    ui.hide()?;

    // Text that finds nothing keeps Install off, and the field says why.
    let (ui, _) = typed("zzzz")?;
    assert!(!ui.get_can_install(), "{at}: nothing found, Install stays off");
    let stuck = shots.save("city-stuck")?;
    assert!(!press_up(forward_x, &|| ui.get_step() == 4), "{at}: and pressing it does nothing");
    assert_eq!(ui.get_installed_with(), "", "{at}: nothing was installed");
    drop(stuck);
    shots.press(Key::Escape);
    assert!(ui.get_can_install(), "{at}: Escape closes the field and Install is back");
    assert_eq!(ui.get_timezone(), "UTC");
    ui.hide()?;

    // Escape does not answer the question.
    let (ui, asking) = typed("chic")?;
    shots.press(Key::Escape);
    assert!(!ui.get_timezone_answered(), "{at}: Escape without taking a place leaves the question");
    let after = shots.draw();
    assert!(
        crate::installer_timezone_tests::amber_pixels(&after, width).len() as f32 >= asking * 0.9,
        "{at}: the amber question is still there"
    );
    ui.hide()?;

    // The place said is the place chosen: Bangalore, though the zone is Kolkata's.
    let (ui, _) = typed("bangal")?;
    assert_eq!(ui.get_timezone_first_match(), "Bangalore, India");
    shots.press("\n");
    assert_eq!(ui.get_timezone(), "Asia/Kolkata");
    shots.draw();
    assert_eq!(
        *LAST_DISPLAY.lock().unwrap(),
        ("Asia/Kolkata".to_string(), "Bangalore, India".to_string()),
        "{at}: the row says Bangalore, India, not Kolkata"
    );
    shots.save("city-bangalore")?;
    // A zone set some other way is said by its own city again.
    ui.set_timezone("Europe/Berlin".into());
    shots.draw();
    assert_eq!(LAST_DISPLAY.lock().unwrap().1, "", "{at}: the label belongs to the zone it was chosen for");
    ui.hide()?;

    // A state finds its zone.
    let (ui, _) = typed("Californ")?;
    assert_eq!(ui.get_timezone_first_match(), "California, United States");
    ui.hide()?;
    Ok(())
}

/// A long value takes a second line: the card grows by a line for each, where an ellipsis would
/// have left it the height it was.
fn nothing_cut_off(
    window: &MinimalSoftwareWindow,
    output: &str,
    width: u32,
    height: u32,
    zoneinfo: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let ui = review(width, height, zoneinfo)?;
    window.set_size(slint::PhysicalSize::new(width, height));
    let shots = Shots { window, output, width, height };
    let at = format!("{width}x{height}");
    let card = |ui: &InstallerProbe| {
        shots.draw();
        ui.get_review_card_height()
    };

    ui.set_encrypt(false);
    ui.set_keyboard("gb".into());
    let short = card(&ui);
    assert!(short > 100.0, "{at}: the card has a height ({short})");
    // Encryption's words fit on one line, and so does the keyboard's name, the long layout included.
    ui.set_encrypt(true);
    assert!((card(&ui) - short).abs() < 1.0, "{at}: Encryption is one line ({short} -> {})", ui.get_review_card_height());
    ui.set_keyboard("us".into());
    assert!((card(&ui) - short).abs() < 1.0, "{at}: the Keyboard row says the name only ({short} -> {})", ui.get_review_card_height());
    // A value too long for its row takes a second line, where an ellipsis would hide the rest.
    ui.set_hostname("a-computer-name-that-is-far-too-long-for-one-line-of-the-card-sure".into());
    let wrapped = card(&ui);
    assert!(wrapped >= short + 14.0, "{at}: a long value takes a second line ({short} -> {wrapped})");
    shots.save("review-wrapped")?;
    ui.hide()?;
    Ok(())
}
