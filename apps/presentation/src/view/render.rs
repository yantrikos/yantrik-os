//! The only code that writes the window.
//!
//! The canvas is given the slide's text only when the command asked for it (`Model::reload`): it
//! is bound both ways, and setting the text of the slide the person is typing into would put their
//! cursor back at the start of the field on every word. Everything else (the rail, the counts, the
//! bars, the themes, the notice) is derived from the model each time and written only where it
//! differs, so no two of them can disagree and a deck at rest draws nothing.
//!
//! The deck is untrusted: its titles and text reach the window as plain strings in `Text` and
//! `TextInput`, which draw them and interpret nothing.
//!
//! Drawn for a Mind (`Model::for_mind`), every slide's text is the framework's one sentence
//! instead, and the canvas takes no typing (mind_view.rs).

use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};
use yantrik_app::app::Changed;
use yantrik_app::chrome::fill_screen;
use yantrik_app::for_mind::{shown_if_any, HIDDEN};
use yantrik_app::rows;

use crate::deck::{columns, points, theme_spec, words, Slide, COLUMNS, LAYOUTS, PICTURE, THEMES};
use crate::files::picker::Wanted;
use crate::files::pictures::Pixels;
use crate::model::{Cue, Model};
use crate::update::clock;
use crate::update::pictures::Slot;
use crate::{PresentTheme, PresentationApp, SlideData, SlidePoint};

/// The slide on the canvas: its text and layout.
pub const CANVAS: &str = "canvas";
/// Everything else: the rail, the counts, the bars, the themes, the notice. Drawn after every
/// command.
pub const CHROME: &str = "chrome";
/// The presenter's clock alone, which ticks once a second.
pub const CLOCK: &str = "clock";

pub fn render(ui: &PresentationApp, m: &Model, changed: &Changed) {
    if changed.has(CANVAS) {
        canvas(ui, m);
    }
    if changed.has(CHROME) {
        chrome(ui, m);
    }
    if changed.has(CHROME) || changed.has(CLOCK) {
        ui.set_timer_text(clock::text(m.clock.seconds).into());
    }
    for cue in &m.cues {
        match cue {
            Cue::CloseOverlays => {
                ui.set_show_search(false);
                ui.set_open_menu(0);
            }
            Cue::Query => ui.set_search_query(m.query.clone().into()),
        }
    }
}

fn masked(m: &Model, text: &str) -> slint::SharedString {
    shown_if_any(m.for_mind, text).as_ref().into()
}

/// The picture beside a slide's text, and which one it is: the file it names, or the person's
/// wallpaper when it names none or its file cannot be shown.
fn beside<'a>(m: &'a Model, slide: &Slide) -> (&'a str, Option<&'a Pixels>) {
    if slide.layout != PICTURE {
        return ("", None);
    }
    if let Some((path, slot)) = slide.picture.as_ref().and_then(|p| m.pictures.files.get_key_value(p)) {
        match slot {
            Slot::Ready(pixels) => return (path, Some(pixels)),
            Slot::Asked => return ("", None),
            Slot::Missing => {}
        }
    }
    match m.pictures.wallpaper.as_ref().and_then(Slot::ready) {
        Some(w) => ("wallpaper", Some(&w.beside)),
        None => ("", None),
    }
}

/// A slide as the list, the canvas and the presenter view draw it. In a window drawn for a Mind
/// its lines are the mask's.
fn row_of(m: &Model, slide: &Slide, (key, picture): (&str, Option<&Pixels>)) -> SlideData {
    let body = masked(m, &slide.body);
    let (lines, left) = if slide.layout == COLUMNS { columns(&body) } else { (points(&body), 0) };
    let lines: Vec<SlidePoint> =
        lines.into_iter().map(|p| SlidePoint { head: p.head.into(), text: p.text.into() }).collect();
    SlideData {
        title: masked(m, &slide.title),
        notes: masked(m, &slide.notes),
        layout: slide.layout,
        points: ModelRc::new(VecModel::from(lines)),
        split: left as i32,
        picture: picture.map(|p| slint::Image::from_rgb8(p.clone())).unwrap_or_default(),
        picture_key: key.into(),
        body,
    }
}

/// Whether the row shown is this slide already: a list of lines is a new one each time it is
/// made, so the text it was made of is what is compared.
fn shows(m: &Model, row: &SlideData, slide: &Slide, key: &str) -> bool {
    row.layout == slide.layout
        && row.picture_key == key
        && row.title == masked(m, &slide.title)
        && row.body == masked(m, &slide.body)
        && row.notes == masked(m, &slide.notes)
}

fn brush(rgb: (u8, u8, u8)) -> slint::Brush {
    slint::Brush::SolidColor(slint::Color::from_rgb_u8(rgb.0, rgb.1, rgb.2))
}

/// One of the deck's themes in the shape the screen draws it.
fn present_theme(index: usize, active: bool) -> PresentTheme {
    let t = theme_spec(index);
    PresentTheme {
        name: t.name.into(),
        is_active: active,
        bg_color: brush(t.page.ground),
        text_color: brush(t.page.words),
        second_color: brush(t.page.second),
        accent_color: brush(t.page.accent),
        head_color: brush(t.head),
        card_color: brush(t.card),
        line_color: t.line.map_or_else(slint::Brush::default, brush),
        cover_bg: brush(t.cover.ground),
        cover_text: brush(t.cover.words),
        cover_second: brush(t.cover.second),
        cover_accent: brush(t.cover.accent),
        mark: t.mark as i32,
        centred: t.centred,
        picture: t.picture,
    }
}

fn canvas(ui: &PresentationApp, m: &Model) {
    let slide = m.deck().current_slide();
    ui.set_current_title(masked(m, &slide.title));
    ui.set_current_body(masked(m, &slide.body));
    ui.set_current_notes(masked(m, &slide.notes));
    ui.set_current_layout(slide.layout);
}

/// The list's rows. Changed in place in the list the window holds, so moving the selection does
/// not scroll it back to the top, and neither does adding or removing a slide.
fn rail(ui: &PresentationApp, m: &Model) {
    let slides = m.deck().slides();
    let shown = ui.get_slides();
    let row = |s: &Slide| row_of(m, s, beside(m, s));
    match shown.as_any().downcast_ref::<VecModel<SlideData>>() {
        Some(list) if list.row_count() == slides.len() => {
            for (i, slide) in slides.iter().enumerate() {
                if !list.row_data(i).is_some_and(|r| shows(m, &r, slide, beside(m, slide).0)) {
                    list.set_row_data(i, row(slide));
                }
            }
        }
        Some(list) => list.set_vec(slides.iter().map(row).collect::<Vec<_>>()),
        None => ui.set_slides(ModelRc::new(VecModel::from(slides.iter().map(row).collect::<Vec<_>>()))),
    }
}

/// How many words the notes hold, said.
fn notes_words(notes: &str) -> String {
    match words(notes) {
        0 => String::new(),
        1 => "1 word".into(),
        n => format!("{n} words"),
    }
}

fn chrome(ui: &PresentationApp, m: &Model) {
    let deck = m.deck();
    let (count, at) = (deck.len(), deck.current());
    rail(ui, m);
    if ui.get_pictures_given() != m.pictures.arrived {
        ui.set_pictures_given(m.pictures.arrived);
        let under = m.pictures.wallpaper.as_ref().and_then(Slot::ready).map(|w| slint::Image::from_rgb8(w.under.clone()));
        ui.set_slide_ground(under.unwrap_or_default());
    }

    ui.set_slide_count(count as i32);
    ui.set_current_slide_index(at as i32);
    ui.set_slide_progress(format!("Slide {} of {}", at + 1, count).into());
    // A deck an agent is not shown has no name or path in a Mind's window either: the Mind reads
    // `(hidden)` for them through `describe`.
    let concealed = m.for_mind && m.doc.hidden;
    ui.set_presentation_title(if concealed { HIDDEN.into() } else { deck.title().into() });
    let file = m.path().map(|p| p.display().to_string()).unwrap_or_default();
    ui.set_file_path(if concealed && !file.is_empty() { HIDDEN.into() } else { file.into() });
    let modified = m.modified();
    ui.set_is_modified(modified);
    ui.set_save_status(
        match (m.path().is_some(), modified) {
            (false, _) => "Not saved yet",
            (true, true) => "Unsaved changes",
            (true, false) => "Saved",
        }
        .into(),
    );
    ui.set_to_save(modified || m.path().is_none());
    ui.set_can_undo(deck.can_undo());
    ui.set_can_redo(deck.can_redo());
    ui.set_notes_words(if m.for_mind { String::new() } else { notes_words(&deck.current_slide().notes) }.into());
    ui.set_notes_asked(m.asking.is_some());
    ui.set_timer_runs(m.clock.running);
    // The whole screen while presenting, and the window's own size and place again after. The
    // window a Mind is given stays in its frame.
    if ui.get_is_presenting() != m.presenting {
        ui.set_is_presenting(m.presenting);
        if !m.for_mind {
            fill_screen(ui.window(), m.presenting);
        }
    }

    // The presenter view's "Next Slide" card.
    match deck.slide(at + 1) {
        Some(next) => {
            ui.set_next_title(masked(m, &next.title));
            ui.set_next_body(masked(m, &next.body));
        }
        None => {
            ui.set_next_title("End of deck".into());
            ui.set_next_body("".into());
        }
    }

    // Every slide is drawn in `themes[0]`, the one that is chosen; the menu is given all of them.
    let chosen = deck.theme() % THEMES.len();
    ui.set_current_theme(chosen as i32);
    rows::set(ui.get_themes(), vec![present_theme(chosen, true)], |l| ui.set_themes(l));
    let swatches = (0..THEMES.len()).map(|i| present_theme(i, i == chosen)).collect();
    rows::set(ui.get_theme_swatches(), swatches, |l| ui.set_theme_swatches(l));

    if ui.get_layout_names().row_count() == 0 {
        let names: Vec<slint::SharedString> = LAYOUTS.iter().map(|l| l.label.into()).collect();
        ui.set_layout_names(ModelRc::new(VecModel::from(names)));
    }

    let (wanted, question) = m.path_wanted.as_ref().map_or((None, ""), |(w, q)| (Some(w), q));
    if ui.get_path_question() != question {
        ui.set_path_question(question.into());
        let offered = match wanted {
            Some(Wanted::SaveAs(path)) => path.display().to_string(),
            _ => String::new(),
        };
        ui.set_path_answer(offered.into());
    }

    ui.set_search_count(m.hits.len() as i32);
    // A Mind's window draws what an agent would read of the notice, not the person's sentence.
    ui.set_notice(if m.for_mind { m.notice.read(true) } else { m.notice.window() }.into());
}
