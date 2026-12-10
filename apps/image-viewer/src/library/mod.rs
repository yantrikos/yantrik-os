//! Library mode: the wall of every picture, its rows, its river and what a question matches.
//!
//! Everything here is plain data and arithmetic over `yantrik-photos`, so it is tested without a
//! window. The window's side is `wall.rs` (the rows as a model that reads on demand); the work on
//! disk is `work.rs` (jobs).

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Datelike, Local, TimeZone};
use yantrik_photos::ask::{self, Asked};
use yantrik_photos::river::{self, Bar};
use yantrik_photos::rows::{self, Pic, Row};
use yantrik_photos::{Picture, Roots};

use crate::picture::Pixels;

pub mod update;
pub mod wall;
pub mod work;

/// Where the library keeps its files, and which folders it reads.
#[derive(Debug, Clone)]
pub struct Places {
    /// `<data_dir>/library.db`.
    pub db: PathBuf,
    /// Thumbnails: `<cache_dir>/thumbs`.
    pub thumbs: PathBuf,
    pub roots: Roots,
}

/// The app's own folders and the person's: `<data>/library.db`, `<cache>/thumbs`, and the pictures'
/// folders. Under test no folder of the person's is read: a test names its own.
///
/// Under test there is no library unless the test names a folder (`test-pictures`), so a test of
/// the viewer started with no file is still the empty viewer it always was.
pub fn places(paths: &yantrik_app::Paths) -> Option<Places> {
    #[cfg(not(test))]
    let roots = Roots::for_user();
    #[cfg(test)]
    let roots = test_roots(paths.data_dir())?;
    Some(Places { db: paths.data_dir().join("library.db"), thumbs: paths.cache_dir().join("thumbs"), roots })
}

/// A test names the folder it wants read in `<data>/test-pictures`.
#[cfg(test)]
fn test_roots(data: &std::path::Path) -> Option<Roots> {
    let dir = std::fs::read_to_string(data.join("test-pictures")).ok()?;
    Some(Roots { pictures: Some(PathBuf::from(dir.trim())), ..Roots::default() })
}

/// An answer shown on the wall.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub text: String,
    pub asked: Asked,
    /// Positions in `Library::pics` that match, newest first, and why each does.
    pub hits: Vec<(usize, String)>,
}

#[derive(Debug, Default)]
pub struct Library {
    /// The wall is what the window shows (the viewer is hidden).
    pub on: bool,
    /// Listed at least once (the index read, or the folders listed).
    pub ready: bool,
    /// The folders are being listed.
    pub working: bool,
    pub capped: bool,
    pub places: Option<Places>,
    /// Every picture, newest first.
    pub pics: Arc<Vec<Picture>>,
    /// Which refresh's results are still wanted.
    pub run: u64,
    /// The wall's width and the density it was last asked to be laid out for.
    pub width: f32,
    pub density: i32,
    pub question: Option<Question>,
    /// Positions in `pics` that are on the wall now (all, or the answer's).
    pub shown: Vec<usize>,
    pub rows: Vec<Row>,
    pub river: Vec<Bar>,
    /// Keys of the months that hold answers.
    pub lit: Vec<String>,
    pub river_here: String,
    pub scroll_to: f32,
    pub scroll_flip: bool,
    pub selected: Option<u64>,
    /// The chosen picture's 640 px preview, when it has arrived.
    pub preview: Option<(u64, Pixels)>,
    /// Whether an agent may be shown the chosen picture (read off the UI thread).
    pub selected_ok: Option<(u64, Result<(), String>)>,
}

impl Library {
    pub fn pic(&self, id: u64) -> Option<&Picture> {
        self.pics.iter().find(|p| p.id == id)
    }

    pub fn by_path(&self, path: &std::path::Path) -> Option<&Picture> {
        self.pics.iter().find(|p| p.path == path)
    }

    /// "2,341 pictures", and what is not said when it is all there is.
    pub fn status(&self) -> String {
        let n = self.pics.len();
        let mut s = match n {
            0 => String::new(),
            1 => "1 picture".to_string(),
            n => format!("{} pictures", group(n)),
        };
        if self.capped {
            s.push_str(&format!(" (the first {} found)", group(yantrik_photos::scan::MAX_FILES)));
        }
        s
    }

    /// The pictures on the wall, in order, as the layout takes them.
    fn pics_shown(&self) -> Vec<Pic> {
        self.shown
            .iter()
            .map(|&i| {
                let p = &self.pics[i];
                Pic { id: p.id, aspect: p.aspect(), time: p.taken }
            })
            .collect()
    }

    /// Choose what is on the wall (all, or the answer) and lay it out again for the last width
    /// and density asked. A width of nothing yet is no rows.
    pub fn relayout(&mut self) {
        self.shown = match &self.question {
            Some(q) => q.hits.iter().map(|(i, _)| *i).collect(),
            None => (0..self.pics.len()).collect(),
        };
        let pics = self.pics_shown();
        let mut rows = rows::layout(&pics, self.width, rows::target_height(self.density), rows::GAP);
        rows::mark_days(&mut rows, &pics, &Local, Local::now().year());
        self.rows = rows;
        self.river = river::river(&self.pics.iter().map(|p| p.taken).collect::<Vec<_>>(), Local::now().timestamp(), &Local);
        self.lit = match &self.question {
            Some(q) => {
                let mut keys: Vec<String> = q.hits.iter().map(|(i, _)| month_key(self.pics[*i].taken)).collect();
                keys.sort();
                keys.dedup();
                keys
            }
            None => Vec::new(),
        };
    }

    /// The why of each tile, in the order of `shown`.
    pub fn whys(&self) -> Vec<String> {
        match &self.question {
            Some(q) => q.hits.iter().map(|(_, w)| w.clone()).collect(),
            None => Vec::new(),
        }
    }

    pub fn ask(&mut self, text: &str) {
        let asked = ask::parse(text);
        if asked.is_empty() {
            self.question = None;
            return;
        }
        let hits = self
            .pics
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let name = p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let folder = p.path.parent().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let date = rows::local_date(p.taken, &Local);
                ask::matches(&asked, &name, &folder, &p.source, date).map(|why| (i, ask::why_text(&why)))
            })
            .collect();
        self.question = Some(Question { text: text.trim().to_string(), asked, hits });
    }

    /// One sentence with the count, while a question is shown.
    pub fn answer(&self) -> String {
        self.question.as_ref().map(|q| ask::answer(q.hits.len(), &q.text)).unwrap_or_default()
    }

    /// The top of the row holding the first picture of the month `key` ("2026-12"), if the wall has one.
    pub fn scroll_for_month(&self, key: &str) -> Option<f32> {
        let (year, month) = river::parse_key(key)?;
        let pics = self.pics_shown();
        let row = rows::first_row_of_month(&self.rows, &pics, &Local, year, month)?;
        Some(self.top_of(row))
    }

    pub fn top_of(&self, row: usize) -> f32 {
        self.rows.iter().take(row).map(|r| r.height + rows::GAP).sum()
    }

    /// The month of the row at `y` from the top of the wall.
    pub fn month_at(&self, y: f32) -> String {
        let mut top = 0.0;
        let pics = self.pics_shown();
        for r in &self.rows {
            top += r.height + rows::GAP;
            if top > y {
                return r.tiles.first().map(|t| month_key(pics[t.index].time)).unwrap_or_default();
            }
        }
        self.rows.last().and_then(|r| r.tiles.first()).map(|t| month_key(pics[t.index].time)).unwrap_or_default()
    }
}

pub fn month_key(time: i64) -> String {
    let d = rows::local_date(time, &Local);
    river::month_key(d.year(), d.month())
}

/// 2341 as "2,341".
pub fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "Thursday 10 December 2026, 14:02", in the machine's time.
pub fn when(time: i64) -> String {
    let t: DateTime<Local> = Local.timestamp_opt(time, 0).single().unwrap_or_default();
    t.format("%A %-d %B %Y, %H:%M").to_string()
}

#[cfg(test)]
mod tests;
