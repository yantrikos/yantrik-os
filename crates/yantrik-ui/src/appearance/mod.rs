//! Settings, Appearance (#2192): eight looks, light or dark or by the sun, accent, window colour,
//! see-through, icons, the wallpaper, and one step back from each.
//!
//! Every choice, by the page, by a tile or by a mind, is one function over [`Kept`] given to
//! [`change`]: it is kept in the settings file, drawn on the shell at once, told to every open app
//! (`apps.rs`) and written for the programs the shell does not draw (`wire/theme.rs`).

mod apps;
mod desk;
pub mod hues;
pub mod kept;
mod sun;

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use slint::{Color, ComponentHandle, ModelRc, SharedPixelBuffer, VecModel};
use yantrik_app_runtime::see_through;
use yantrik_app_runtime::theme::looks::{self, Look, Rgb};
use yantrik_app_runtime::theme::IconStyle;

pub use kept::{Kept, Mode};

use crate::wire::{onboarding, settings, theme};
use crate::{App, Appearance, LookPictureData, TextScale, ThemeMode, ThemeOverrides, YColourDotData};

/// The accents and the window colours offered as dots, in the page's order.
const ACCENTS: [(&str, &str); 9] = [
    ("#FFB07C", "Peach"),
    ("#FF8FB8", "Rose"),
    ("#FF6B6B", "Red"),
    ("#FFD166", "Yellow"),
    ("#7BE0B0", "Mint"),
    ("#5FD6E6", "Turquoise"),
    ("#6FC3FF", "Sky"),
    ("#A794FF", "Violet"),
    ("#F2F3F5", "White"),
];
const WINDOWS: [(&str, &str); 9] = [
    ("#241B48", "Violet"),
    ("#101D3C", "Blue"),
    ("#0F2B28", "Green"),
    ("#331818", "Red"),
    ("#34143A", "Plum"),
    ("#2B2410", "Olive"),
    ("#1B1C20", "Charcoal"),
    ("#E9EBEF", "Silver"),
    ("#F4ECDF", "Cream"),
];

/// The wallpaper in small, and whose it is.
struct Picture {
    source: String,
    pixels: Vec<u8>,
    wide: usize,
}

thread_local! {
    /// What the page changed since it was opened, oldest first.
    static BACK: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
    static PICTURE: RefCell<Option<Picture>> = const { RefCell::new(None) };
}

/// The look as the lock client and the window switcher take it, for any thread.
static LINE: Mutex<String> = Mutex::new(String::new());

/// The look in one line (`yantrik_ui_kit::look_line`). Empty before the desktop has drawn one.
pub fn line() -> String {
    LINE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// More steps than anybody takes back.
const MOST_STEPS: usize = 100;

/// What is kept now.
pub fn now() -> Kept {
    let solid = see_through::read_file(&see_through::default_file()).unwrap_or(see_through::FIRST);
    Kept::read(&settings::now(), solid.clamp(see_through::DEFAULT_LOWEST, see_through::FULL), onboarding::text_percent())
}

/// One choice. `Err` says what could not be kept or used; what could be, is on.
pub fn change(ui: &App, choose: impl FnOnce(&mut Kept, bool)) -> Result<Kept, String> {
    let before = now();
    let mut after = before.clone();
    choose(&mut after, sun::is_day());
    if after == before {
        // A community theme file may lie over the same choice.
        show(ui, &after);
        fill(ui, &after);
        return Ok(after);
    }
    BACK.with_borrow_mut(|back| {
        if back.len() == MOST_STEPS {
            back.remove(0);
        }
        back.push(before.clone());
    });
    let put = put(ui, &before, after);
    fill(ui, &now());
    put
}

/// One step back. Automatic looks at the sun again: it may have moved since.
pub fn take_back(ui: &App) -> Result<Kept, String> {
    let Some(mut last) = BACK.with_borrow_mut(Vec::pop) else {
        return Err("There is nothing to take back.".into());
    };
    if last.mode == Mode::Auto {
        last.turn(!sun::is_day());
    }
    let put = put(ui, &now(), last);
    fill(ui, &now());
    put
}

/// The two strongest hues of the wallpaper, as window colour and accent.
pub fn match_wallpaper(ui: &App) -> Result<Kept, String> {
    let source = settings::now().wallpaper;
    if source.is_empty() {
        return Err("There is no wallpaper to take a colour from.".into());
    }
    let have = PICTURE.with_borrow(|p| p.as_ref().is_some_and(|p| p.source == source));
    if !have {
        let (pixels, wide, _) = crate::lock_wallpaper::small(&source)?;
        PICTURE.set(Some(Picture { source, pixels, wide }));
    }
    change(ui, |k, day| {
        let (window, accent) = PICTURE.with_borrow(|p| hues::from_wallpaper(&p.as_ref().expect("just read").pixels, k.dark));
        k.set_both(window, accent, day);
    })
}

/// At the top of every minute: Automatic turns with the sun.
pub fn on_minute(ui: &App) {
    if settings::now().look_mode != Mode::Auto.id() {
        return;
    }
    let before = now();
    if before.dark != sun::is_day() {
        return;
    }
    let mut after = before.clone();
    after.turn(!before.dark);
    let _ = put(ui, &before, after);
    fill(ui, &now());
}

/// At start: what was kept, on the shell's own windows.
pub fn restore(ui: &App) {
    let mut kept = now();
    if kept.mode == Mode::Auto {
        kept.turn(!sun::is_day());
    }
    // The file is written where this start changed what it says: another app reads it too.
    if kept != now() || (settings::now().look_mode.is_empty() && !kept.now.accent.is_empty()) {
        let _ = settings::record_appearance(&kept, false);
    }
    show(ui, &kept);
    let settings = settings::now();
    theme::set_desk(ui, if settings.desk == "bridge" { "bridge" } else { "lake" });
    // The machine's files only for a look somebody chose: a machine that has never been told
    // keeps its window frames and its terminal's colours exactly as they are.
    if settings.theme_chosen {
        let painted = theme::painted(kept.theme(), &kept.look(), kept.dark);
        std::thread::spawn(move || theme::apply_to_machine(&painted));
    }
}

fn put(ui: &App, before: &Kept, mut after: Kept) -> Result<Kept, String> {
    // Another wallpaper or text size is no reason to touch the terminal's colours.
    let repainted = before.now != after.now || before.dark != after.dark;
    let mut said = Ok(());
    if after.wallpaper != before.wallpaper {
        if let Err(why) = settings::show_wallpaper(ui, &after.wallpaper) {
            after.wallpaper.clone_from(&before.wallpaper);
            ui.set_wallpaper_path(before.wallpaper.as_str().into());
            said = Err(why);
        }
    }
    if after.text != before.text {
        ui.global::<TextScale>().set_factor(after.text as f32 / 100.0);
        onboarding::keep_text_percent(after.text);
    }
    if after.solid != before.solid && see_through::write_file(&see_through::default_file(), after.solid).is_err() {
        said = said.and(Err("The see-through setting could not be saved.".into()));
    }
    let kept = settings::record_appearance(&after, repainted);
    if repainted {
        theme::set_desk(ui, "lake");
    }
    show(ui, &after);
    if repainted || before.icons != after.icons || before.solid != after.solid {
        tell_the_rest(&after, repainted);
    }
    if let Err(why) = &said {
        settings::say_not_done(why.clone());
    }
    said.and(kept).map(|()| after)
}

/// The shell's own windows. UI thread.
fn show(ui: &App, kept: &Kept) {
    let look = kept.look();
    let mode = ui.global::<ThemeMode>();
    ui.global::<ThemeOverrides>().set_enabled(false);
    mode.set_dark(kept.dark);
    looks::apply_look!(&mode, look);
    mode.set_icon_style(kept.icons.index());
    mode.set_plate(desk::plate(&look, kept.solid));
    tint(ui, kept);
    ui.set_settings_dark_mode(kept.dark);
    ui.set_settings_theme(kept.now.theme.as_str().into());
    ui.set_settings_accent_color(hues::hex(look.accent).into());
}

/// The ink and the tint of what lies bare on the wallpaper, here and on the lock; then the two
/// programs beside the shell are told the whole look.
fn tint(ui: &App, kept: &Kept) {
    let look = kept.look();
    // No picture is the window's own colour, and the Bridge has a night sky of its own.
    let plain = if settings::now().desk == "bridge" { Some([0; 3]) } else { kept.wallpaper.is_empty().then_some(look.window) };
    let (words, line, lock) = PICTURE.with_borrow(|p| {
        let seen = p.as_ref().filter(|p| p.source == kept.wallpaper);
        let small = match &plain {
            Some(colour) => Some(desk::Small { pixels: colour, wide: 1 }),
            None => seen.map(|p| desk::Small { pixels: &p.pixels, wide: p.wide }),
        };
        let words = desk::words(&look, small);
        (words, desk::timeline(&words, small), desk::lock(&look, seen.map(|p| desk::Small { pixels: &p.pixels, wide: p.wide })))
    });
    let mode = ui.global::<ThemeMode>();
    mode.set_picture_ink(colour(words.ink));
    mode.set_picture_tint(colour(words.tint));
    mode.set_desk_veil(words.veil);
    mode.set_line_veil(line);
    mode.set_lock_ink(colour(lock.ink));
    mode.set_lock_tint(colour(lock.tint));
    mode.set_lock_veil(lock.veil);
    tell_the_switcher(yantrik_ui_kit::look_of!(&mode).write());
}

/// The window switcher is a program of its own and reads this when it is asked for.
fn tell_the_switcher(line: String) {
    {
        let mut last = LINE.lock().unwrap_or_else(|e| e.into_inner());
        if *last == line {
            return;
        }
        last.clone_from(&line);
    }
    // A test writes nothing into the cache of whoever runs it.
    if cfg!(test) {
        return;
    }
    if let Err(why) = crate::lock_wallpaper::keep_look(&line) {
        tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "the look could not be written for the window switcher");
    }
}

/// The open apps, then the programs the shell does not draw, on a worker. Presses may come faster
/// than files are written: only the last one's are.
fn tell_the_rest(kept: &Kept, repainted: bool) {
    // A test has a folder of its own for a home, and a worker would outlive it.
    if cfg!(test) {
        return;
    }
    static LATEST: AtomicU64 = AtomicU64::new(0);
    static WRITING: Mutex<()> = Mutex::new(());
    let mine = if repainted { LATEST.fetch_add(1, Ordering::AcqRel) + 1 } else { 0 };
    let painted = theme::painted(kept.theme(), &kept.look(), kept.dark);
    std::thread::spawn(move || {
        apps::tell();
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if repainted && LATEST.load(Ordering::Acquire) == mine {
            theme::apply_to_machine(&painted);
        }
    });
}

// ── The page ────────────────────────────────────────────────────────────────────────────────

fn colour([r, g, b]: Rgb) -> Color {
    Color::from_rgb_u8(r, g, b)
}

fn rows<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

/// The looks in the page's order: Dusk leads.
fn ordered() -> Vec<&'static theme::Theme> {
    let mut all: Vec<_> = looks::all().iter().collect();
    all.sort_by_key(|t| t.id != "dusk");
    all
}

fn dots(offered: &[(&str, &str)], on: Rgb) -> Vec<YColourDotData> {
    offered
        .iter()
        .map(|(hex, name)| {
            let c = looks::rgb(hex).expect("a colour written here");
            YColourDotData { colour: colour(c), name: (*name).into(), chosen: c == on }
        })
        .collect()
}

fn hue_dots(of: impl Fn(f64) -> Rgb, on: Rgb) -> Vec<YColourDotData> {
    hues::HUES
        .iter()
        .map(|(hue, name)| {
            let c = of(*hue);
            YColourDotData { colour: colour(c), name: (*name).into(), chosen: c == on }
        })
        .collect()
}

/// What the page says, from what is kept.
fn fill(ui: &App, kept: &Kept) {
    let page = ui.global::<Appearance>();
    let look = kept.look();
    page.set_looks(rows(
        ordered()
            .into_iter()
            .map(|t| {
                let own = Look::resolve(&t.id, t.dark, "", "");
                LookPictureData {
                    id: t.id.as_str().into(),
                    name: t.name.as_str().into(),
                    window: colour(own.window),
                    side: colour(own.side),
                    text: colour(own.text),
                    accent: colour(own.accent),
                    chosen: kept.now.theme == t.id && kept.now.window.is_empty(),
                }
            })
            .collect(),
    ));
    page.set_mode(Mode::ALL.iter().position(|m| *m == kept.mode).unwrap_or(1) as i32);
    page.set_mode_says(if sun::knows_the_sun() { "Automatic follows the sun" } else { "Automatic is light from 7 to 19" }.into());
    let (accents, windows) = (dots(&ACCENTS, look.accent), dots(&WINDOWS, look.window));
    page.set_accent_own(!accents.iter().any(|d| d.chosen));
    page.set_window_own(!windows.iter().any(|d| d.chosen));
    page.set_accents(rows(accents));
    page.set_windows(rows(windows));
    page.set_accent_hex(hues::hex(look.accent).into());
    page.set_window_hex(hues::hex(look.window).into());
    page.set_accent_colour(colour(look.accent));
    page.set_window_colour(colour(look.window));
    page.set_accent_ink(colour(look.on_accent));
    page.set_window_ink(colour(look.text));
    let window = hues::hex(look.window);
    page.set_accent_hues(rows(hue_dots(|h| hues::accent_of(h, &window, kept.dark), look.accent)));
    page.set_window_hues(rows(hue_dots(|h| hues::window_of(h, kept.dark), look.window)));
    page.set_see_through((see_through::FULL - kept.solid) as i32);
    page.set_can_see_through(see_through::shows_through());
    page.set_icons(kept.icons.index());
    page.set_keep_wallpaper(kept.keep_wallpaper);
    page.set_can_take_back(BACK.with_borrow(|b| !b.is_empty()));
    fill_picture(ui, &kept.wallpaper);
    tint(ui, kept);
}

/// The wallpaper in small: at once for a shipped one, from a worker for a picture of the person's.
fn fill_picture(ui: &App, source: &str) {
    if PICTURE.with_borrow(|p| p.as_ref().is_some_and(|p| p.source == source)) {
        return;
    }
    if source.is_empty() {
        PICTURE.set(None);
        ui.global::<Appearance>().set_has_picture(false);
        return;
    }
    if crate::lock_wallpaper::is_shipped(source) {
        show_picture(ui, source.to_string(), crate::lock_wallpaper::small(source));
        return;
    }
    let (weak, source) = (ui.as_weak(), source.to_string());
    std::thread::spawn(move || {
        let small = crate::lock_wallpaper::small(&source);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if settings::now().wallpaper == source {
                show_picture(&ui, source, small);
                tint(&ui, &now());
            }
        });
    });
}

fn show_picture(ui: &App, source: String, small: Result<(Vec<u8>, usize, usize), String>) {
    let page = ui.global::<Appearance>();
    let Ok((pixels, w, h)) = small else {
        page.set_has_picture(false);
        return;
    };
    let image = slint::Image::from_rgb8(SharedPixelBuffer::clone_from_slice(&pixels, w as u32, h as u32));
    PICTURE.set(Some(Picture { source, pixels, wide: w }));
    page.set_picture(image);
    page.set_has_picture(true);
}

pub fn wire(ui: &App) {
    crate::wire::bridge::wire(ui);
    fill(ui, &now());
    let page = ui.global::<Appearance>();

    /// A callback of the page: one change, and whether it was one.
    macro_rules! on {
        ($on:ident, |$k:ident, $day:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
            let weak = ui.as_weak();
            page.$on(move |$($arg: $t),*| {
                let Some(ui) = weak.upgrade() else { return Default::default() };
                let mut done = Default::default();
                // What went wrong is said under the page.
                let _ = change(&ui, |$k, $day| done = $body);
                done
            });
        }};
    }
    on!(on_choose_look, |k, day, id: slint::SharedString| if let Some(t) = looks::find(&id) { k.choose(t, day) });
    on!(on_set_mode, |k, day, i: i32| k.set_mode(Mode::ALL[i.clamp(0, 2) as usize], day));
    on!(on_set_accent, |k, _day, c: slint::SharedString| k.set_accent(&c));
    on!(on_set_window, |k, day, c: slint::SharedString| k.set_window(&c, day));
    on!(on_pick_accent, |k, _day, i: i32| { k.set_accent(ACCENTS[i as usize % ACCENTS.len()].0); });
    on!(on_pick_window, |k, day, i: i32| { k.set_window(WINDOWS[i as usize % WINDOWS.len()].0, day); });
    on!(on_pick_accent_hue, |k, _day, i: i32| {
        let window = hues::hex(k.look().window);
        k.set_accent(&hues::hex(hues::accent_of(hues::HUES[i as usize % hues::HUES.len()].0, &window, k.dark)));
    });
    on!(on_pick_window_hue, |k, day, i: i32| { k.set_window(&hues::hex(hues::window_of(hues::HUES[i as usize % hues::HUES.len()].0, k.dark)), day); });
    on!(on_set_see_through, |k, _day, through: i32| k.solid = see_through::percent_of(through, see_through::DEFAULT_LOWEST));
    on!(on_set_icons, |k, _day, i: i32| k.icons = IconStyle::ALL[i.clamp(0, 2) as usize]);
    on!(on_set_keep_wallpaper, |k, _day, keep: bool| k.keep_wallpaper = keep);
    on!(on_set_text_size, |k, _day, percent: i32| k.text = percent);

    let weak = ui.as_weak();
    page.on_shown(move || {
        let Some(ui) = weak.upgrade() else { return };
        BACK.with_borrow_mut(Vec::clear);
        fill(&ui, &now());
    });
    let weak = ui.as_weak();
    page.on_match_wallpaper(move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(why) = match_wallpaper(&ui) {
            settings::say_not_done(why);
        }
    });
    let weak = ui.as_weak();
    page.on_take_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        let _ = take_back(&ui);
    });

    let weak = ui.as_weak();
    ui.on_wallpaper_changed(move |path| {
        let Some(ui) = weak.upgrade() else { return };
        let _ = change(&ui, |k, _| k.wallpaper = path.to_string());
    });
    // The Dark style tile, the guide's "Do it" and `set_dark_style` all press this.
    let weak = ui.as_weak();
    ui.on_toggle_dark_mode(move || {
        let Some(ui) = weak.upgrade() else { return };
        let _ = change(&ui, |k, day| k.set_mode(if k.dark { Mode::Light } else { Mode::Dark }, day));
    });
}

/// What `describe shell` says beside the look's name.
pub fn for_describe() -> serde_json::Value {
    let kept = now();
    let look = kept.look();
    serde_json::json!({
        "light_or_dark": kept.mode.id(),
        "accent": hues::hex(look.accent),
        "window_colour": hues::hex(look.window),
        "solid_percent": kept.solid,
        "see_through_shows": see_through::shows_through(),
        "icons": kept.icons.id(),
        "keep_wallpaper": kept.keep_wallpaper,
        "can_take_back": BACK.with_borrow(|b| !b.is_empty()),
    })
}

#[cfg(test)]
mod page_tests;
