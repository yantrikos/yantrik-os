//! The pictures the deck in front needs, asked for when it needs them and let go when it does
//! not: the wallpaper, and the files of the picture slides near the one selected. After every
//! command, so no change of theme, layout, slide or deck has to remember to ask.

use std::collections::BTreeMap;
use std::path::PathBuf;

use yantrik_app::effects::Effects;

use crate::command::Command;
use crate::deck::{theme_spec, PICTURE, THEMES};
use crate::files::pictures::{self, Pixels, Wallpaper};
use crate::model::Model;
use crate::YPresent;

/// How far from the selected slide a picture is held: what the list shows, and then some.
const NEAR: usize = 12;

/// One picture, as far as it is known.
#[derive(Clone)]
pub enum Slot<T> {
    Asked,
    Ready(T),
    /// It could not be read; said once.
    Missing,
}

impl<T> Slot<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Slot::Ready(t) => Some(t),
            _ => None,
        }
    }
}

/// The pictures held for the deck in front.
#[derive(Default)]
pub struct Pictures {
    pub wallpaper: Option<Slot<Wallpaper>>,
    pub files: BTreeMap<String, Slot<Pixels>>,
    /// Goes up with every picture that arrives, so the window is given each once.
    pub arrived: i32,
}

/// What was read, and whether it could be.
#[derive(Clone)]
pub enum Read {
    Wallpaper(Result<Wallpaper, String>),
    File(String, Result<Pixels, String>),
}

/// Asks for what is needed and is not held, and lets go of what is no longer needed. A window
/// drawn for a Mind is given none: a picture is the person's, like the words.
pub fn sync(m: &mut Model, fx: &mut Effects<YPresent>) {
    if m.for_mind {
        return;
    }
    let (deck, at) = (m.deck(), m.deck().current());
    let beside = |s: &&crate::deck::Slide| s.layout == PICTURE;
    let near = deck.slides().iter().skip(at.saturating_sub(NEAR)).take(2 * NEAR + 1);
    let files: Vec<String> = near.filter(beside).filter_map(|s| s.picture.clone()).collect();
    let wallpaper = theme_spec(deck.theme()).picture || deck.slides().iter().any(|s| beside(&s));
    m.pictures.files.retain(|path, _| files.contains(path));
    for path in files {
        if m.pictures.files.contains_key(&path) {
            continue;
        }
        m.pictures.files.insert(path.clone(), Slot::Asked);
        let lost = Command::PictureRead(Read::File(path.clone(), Err("it was not read".into())));
        fx.spawn_or(lost, move |_| {
            let read = pictures::beside(&PathBuf::from(&path));
            Command::PictureRead(Read::File(path, read))
        });
    }
    if wallpaper && m.pictures.wallpaper.is_none() {
        m.pictures.wallpaper = Some(Slot::Asked);
        let words = THEMES.iter().find(|t| t.picture).unwrap_or(&THEMES[0]).cover.second;
        let named = m.wallpaper.clone();
        let lost = Command::PictureRead(Read::Wallpaper(Err("it was not read".into())));
        fx.spawn_or(lost, move |_| {
            let name = named.unwrap_or_else(pictures::chosen_wallpaper);
            Command::PictureRead(Read::Wallpaper(pictures::wallpaper(&name, words)))
        });
    }
}

/// A picture arrived, or could not be read. A file that is gone is said, without its name to an
/// agent; its slide draws the wallpaper meanwhile. No wallpaper is no fault: the theme's own plain
/// ground is drawn.
pub fn read(m: &mut Model, read: Read) {
    m.pictures.arrived += 1;
    match read {
        Read::Wallpaper(result) => {
            m.pictures.wallpaper = Some(result.map_or(Slot::Missing, Slot::Ready));
        }
        Read::File(path, result) => {
            let Some(slot) = m.pictures.files.get_mut(&path) else { return };
            match result {
                Ok(pixels) => *slot = Slot::Ready(pixels),
                Err(why) => {
                    *slot = Slot::Missing;
                    let said = format!("The picture {path} is not shown: {why}. The slide shows your wallpaper instead.");
                    m.notice.set_about(true, said, || "A slide's picture could not be shown.".into());
                }
            }
        }
    }
}
