//! Library mode: the wall of every picture, its rows, its river and what a question matches.
//!
//! Everything here is plain data and arithmetic over `yantrik-photos`, so it is tested without a
//! window. The window's side is `wall.rs` (the rows as a model that reads on demand); the work on
//! disk is `work.rs` (jobs).

use std::collections::{HashMap, HashSet};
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
    /// `<cache_dir>/reading`: where a scaled-down copy of a picture is made for the reader.
    pub scratch: PathBuf,
    /// A program to read the words with instead of `yantrik-ocr` (a test's stand-in).
    pub reader: Option<PathBuf>,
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
    // The folders list every picture the person has: theirs alone.
    yantrik_photos::private::dir(paths.data_dir());
    yantrik_photos::private::dir(paths.cache_dir());
    #[cfg(not(test))]
    let reader = None;
    #[cfg(test)]
    let reader = std::fs::read_to_string(paths.data_dir().join("test-reader")).ok().map(|p| PathBuf::from(p.trim()));
    Some(Places { db: paths.data_dir().join("library.db"), thumbs: paths.cache_dir().join("thumbs"), roots, scratch: paths.cache_dir().join("reading"), reader })
}

/// A test names the folder it wants read in `<data>/test-pictures`.
#[cfg(test)]
fn test_roots(data: &std::path::Path) -> Option<Roots> {
    let dir = std::fs::read_to_string(data.join("test-pictures")).ok()?;
    Some(Roots { pictures: Some(PathBuf::from(dir.trim())), ..Roots::default() })
}

/// What keeps the wall's place across a change of its rows.
#[derive(Debug, Clone)]
pub struct Anchor {
    pub id: u64,
    /// How far below the window's top the picture's row began.
    pub offset: f32,
    /// The pictures in the order they were shown, for a neighbour to take the place of one that
    /// has gone.
    pub before: Vec<u64>,
}

/// An answer shown on the wall.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub text: String,
    /// Asked by a mind or an agent: its hits are only pictures an agent may be shown, and only
    /// that caller is told the answer's words.
    pub by_agent: bool,
    pub asked: Asked,
    /// Positions in `Library::pics` that match, newest first, and why each does.
    pub hits: Vec<(usize, String)>,
    /// Every reason each hit has, in the order of `hits` (the answer's sentence counts them).
    pub reasons: Vec<Vec<ask::Why>>,
}

#[derive(Debug, Default)]
pub struct Library {
    /// The wall is what the window shows (the viewer is hidden).
    pub on: bool,
    /// Listed at least once (the index read, or the folders listed).
    pub ready: bool,
    /// The folders are being listed.
    pub working: bool,
    /// The words in pictures: pictures still waiting to be read, and whether a reading is going.
    pub unread: usize,
    pub reading: bool,
    /// Which reading's results are still wanted, and how many in a row the reader failed.
    pub read_run: u64,
    pub read_failures: u8,
    /// How often the reader failed on each picture (in memory only).
    pub tries: Arc<yantrik_photos::texts::Tries>,
    /// The words of the lookup in flight, so the same words are not looked up twice at once.
    pub looking: Option<Vec<String>>,
    /// Words asked for again while their lookup ran: one more lookup follows it.
    pub look_again: Option<Vec<String>>,
    /// The reading job in flight, so closing can stop it.
    pub read_job: Option<yantrik_app::jobs::JobId>,
    /// The window is closing: nothing more is read.
    pub closing: bool,
    /// The text reader, started when the first picture is read and stopped with the window.
    pub reader: Option<Arc<yantrik_ocr_client::Client>>,
    /// For the words of the question on the wall: the pictures that have each, as the index said.
    pub word_sets: Option<(Vec<String>, Vec<HashSet<u64>>)>,
    /// The words read in the chosen picture, for its back: `None` while not asked or not read.
    pub back_words: Option<(u64, Option<String>)>,
    pub capped: bool,
    pub places: Option<Places>,
    /// Every picture, newest first. Set with [`Library::set_pics`], which keeps the rest of the
    /// per-picture facts (below) in step.
    pub pics: Arc<Vec<Picture>>,
    /// What does not change between layouts, one per picture of `pics`: how it is laid out, the
    /// day it was taken (local), and which of `month_keys` it falls in.
    pic_data: Vec<Pic>,
    dates: Vec<chrono::NaiveDate>,
    month_idx: Vec<u32>,
    /// The months that hold a picture, each once ("2026-12").
    month_keys: Vec<String>,
    /// The wall's pictures in the order shown, and their dates.
    shown_pics: Vec<Pic>,
    shown_dates: Vec<chrono::NaiveDate>,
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
    /// The chosen picture's details are open beside (or over) the wall. Kept apart from
    /// `selected`: a picture can be chosen with its details closed.
    pub inspector_open: bool,
    /// How far down the wall is, as the wall last said, and how tall its window onto the rows is.
    pub scroll_y: f32,
    pub view_h: f32,
    /// The width and density the rows were last laid out for, and how many layouts that was.
    pub laid: Option<(f32, i32)>,
    pub layouts: u32,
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

    /// What the library is doing, said at the foot of the wall: the folders being listed, else the
    /// words being read, else nothing.
    pub fn working_text(&self) -> String {
        if self.working {
            "Looking at your folders".to_string()
        } else if self.unread > 0 && self.reading {
            let n = self.unread;
            format!("Reading the words in {} more picture{}", group(n), if n == 1 { "" } else { "s" })
        } else {
            String::new()
        }
    }

    /// Whether a question is on the wall that has words to look for in pictures.
    pub fn question_words(&self) -> Option<Vec<String>> {
        self.question.as_ref().map(|q| q.asked.words.clone()).filter(|w| !w.is_empty())
    }

    /// "2,341 pictures", and what is not said when it is all there is.
    pub fn status(&self) -> String {
        self.status_of(self.pics.len())
    }

    /// As [`Library::status`], for `n` pictures.
    pub fn status_of(&self, n: usize) -> String {
        self.status_for(n, true)
    }

    /// As [`Library::status_of`]; `say_cap` is false for a mind, which is not told how far the
    /// listing was cut (that number is about folders it may not be shown).
    pub fn status_for(&self, n: usize, say_cap: bool) -> String {
        let mut s = match n {
            0 => String::new(),
            1 => "1 picture".to_string(),
            n => format!("{} pictures", group(n)),
        };
        if self.capped && say_cap {
            s.push_str(&format!(" (the first {} found)", group(yantrik_photos::scan::MAX_FILES)));
        }
        s
    }

    /// Take a new list of pictures: what is asked of each (its date, its month, its shape) is
    /// worked out once here, not at each layout.
    pub fn set_pics(&mut self, pics: Vec<Picture>) {
        self.pic_data = pics.iter().map(|p| Pic { id: p.id, aspect: p.aspect(), time: p.taken }).collect();
        self.dates = pics.iter().map(|p| rows::local_date(p.taken, &Local)).collect();
        let mut keys: HashMap<(i32, u32), u32> = HashMap::new();
        self.month_keys.clear();
        self.month_idx = self
            .dates
            .iter()
            .map(|d| {
                *keys.entry((d.year(), d.month())).or_insert_with(|| {
                    self.month_keys.push(river::month_key(d.year(), d.month()));
                    self.month_keys.len() as u32 - 1
                })
            })
            .collect();
        self.river = river::river(&self.pic_data.iter().map(|p| p.time).collect::<Vec<_>>(), Local::now().timestamp(), &Local);
        self.pics = Arc::new(pics);
    }

    /// Choose what is on the wall (all, or the answer) and lay it out again for the last width
    /// and density asked. A width of nothing yet is no rows.
    pub fn relayout(&mut self) {
        self.shown = match &self.question {
            Some(q) => q.hits.iter().map(|(i, _)| *i).collect(),
            None => (0..self.pics.len()).collect(),
        };
        self.shown_pics = self.shown.iter().map(|&i| self.pic_data[i]).collect();
        self.shown_dates = self.shown.iter().map(|&i| self.dates[i]).collect();
        let mut rows = rows::layout(&self.shown_pics, self.width, rows::target_height(self.density), rows::GAP);
        rows::mark_days_dated(&mut rows, &self.shown_dates, Local::now().year());
        self.rows = rows;
        // Where the wall is, from the first look: the first row in view, before any scroll.
        if self.river_here.is_empty() {
            self.river_here = self.month_at(0.0).to_string();
        }
        self.lit = match &self.question {
            Some(q) => {
                let mut keys: Vec<String> = q.hits.iter().map(|(i, _)| self.month_keys[self.month_idx[*i] as usize].clone()).collect();
                keys.sort();
                keys.dedup();
                keys
            }
            None => Vec::new(),
        };
    }

    /// Lay out again for the width and density now asked and keep the wall's place: the picture
    /// at the top of the window (or the chosen one, when it is in view) stays where it was, to
    /// the pixel, unless the end of the wall is nearer. Returns where the wall should now be
    /// scrolled to, when there was a place to keep.
    pub fn reflow(&mut self) -> Option<f32> {
        let anchor = self.anchor();
        self.relayout();
        self.layouts += 1;
        self.laid = Some((self.width, self.density));
        self.keep_place(anchor?)
    }

    /// Where the wall should be scrolled to for `anchor` (taken before the rows changed) to stay
    /// where it was: its picture, or the nearest of its neighbours still on the wall.
    pub fn keep_place(&self, anchor: Anchor) -> Option<f32> {
        let Anchor { id, offset, before } = anchor;
        // The picture itself, or the nearest of its neighbours that is still on the wall.
        let mut row_of: HashMap<u64, usize> = HashMap::new();
        for (r, row) in self.rows.iter().enumerate() {
            for t in &row.tiles {
                row_of.insert(self.pic_data[self.shown[t.index]].id, r);
            }
        }
        let at = before.iter().position(|i| *i == id)?;
        let row = (0..before.len()).find_map(|d| {
            let earlier = at.checked_sub(d).and_then(|i| row_of.get(&before[i]));
            let later = before.get(at + d).and_then(|id| row_of.get(id));
            earlier.or(later).copied()
        })?;
        let total: f32 = self.rows.iter().map(|r| r.height + rows::GAP).sum::<f32>() - rows::GAP;
        let last = if self.view_h > 0.0 { (total - self.view_h).max(0.0) } else { f32::MAX };
        Some((self.top_of(row) - offset).clamp(0.0, last))
    }

    /// What keeps the wall's place across a layout: the chosen picture when its row is in the
    /// window, else the first row in it; its id, how far its row's top is below the window's top,
    /// and the pictures in the order shown (for a neighbour to take its place).
    pub fn anchor(&self) -> Option<Anchor> {
        let id_of = |index: usize| self.pic_data[self.shown[index]].id;
        let (top, bottom) = (self.scroll_y, self.scroll_y + self.view_h);
        let (mut y, mut first, mut chosen) = (0.0, None, None);
        for row in &self.rows {
            if y >= bottom.max(top + 1.0) {
                break;
            }
            if y + row.height > top {
                first = first.or(row.tiles.first().map(|t| (id_of(t.index), y - top)));
                if let Some(sel) = self.selected {
                    if row.tiles.iter().any(|t| id_of(t.index) == sel) {
                        chosen = chosen.or(Some((sel, y - top)));
                    }
                }
            }
            y += row.height + rows::GAP;
        }
        // Scrolled past the end: the last row is the place.
        let (id, offset) = chosen.or(first).or_else(|| {
            let row = self.rows.last()?;
            Some((id_of(row.tiles.first()?.index), self.top_of(self.rows.len() - 1) - top))
        })?;
        Some(Anchor { id, offset, before: self.shown.iter().map(|&i| self.pic_data[i].id).collect() })
    }

    /// The details close when the chosen picture is not on the wall (an answer left it out).
    /// The choice stays while the picture is in the library; showing everything again does not
    /// open the details again.
    pub fn settle_inspector(&mut self) -> bool {
        let on_wall = self.selected.is_some_and(|id| self.shown.iter().any(|&i| self.pic_data[i].id == id));
        if self.inspector_open && !on_wall {
            self.inspector_open = false;
            return true;
        }
        false
    }

    /// The why of each tile, in the order of `shown`.
    pub fn whys(&self) -> Vec<String> {
        match &self.question {
            Some(q) => q.hits.iter().map(|(_, w)| w.clone()).collect(),
            None => Vec::new(),
        }
    }

    /// Ask the library. For an agent only the pictures it may be shown are looked at, so the
    /// count (and the hits) say nothing of a file or folder it may not be told of.
    pub fn ask(&mut self, text: &str, by_agent: bool) {
        let asked = ask::parse(text);
        if asked.is_empty() {
            self.question = None;
            return;
        }
        // The words the index said each word is in, if it was asked of this very question's words.
        let sets = self.word_sets.as_ref().filter(|(terms, _)| *terms == asked.words).map(|(_, sets)| sets);
        let (mut hits, mut reasons) = (Vec::new(), Vec::new());
        // An agent's question looks only at the pictures an agent may be shown (the same rule as
        // the count it is told), so what is read in any other picture cannot answer it.
        for (i, p) in self.pics.iter().enumerate().filter(|(_, p)| !by_agent || p.agent_ok) {
            let name = p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let folder = p.path.parent().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let in_words: Vec<bool> = sets.map(|sets| sets.iter().map(|set| set.contains(&p.id)).collect()).unwrap_or_default();
            if let Some(why) = ask::matches_with_words(&asked, &name, &folder, &p.source, self.dates[i], &in_words) {
                hits.push((i, ask::why_text(&why, &asked)));
                reasons.push(why);
            }
        }
        self.question = Some(Question { text: text.trim().to_string(), by_agent, asked, hits, reasons });
    }

    /// One sentence with the count, while a question is shown (to the person).
    pub fn answer(&self) -> String {
        self.question.as_ref().map(|q| ask::answer_by(&q.text, &q.asked, &q.reasons)).unwrap_or_default()
    }

    /// The answer as `agent` may be told it: only for a question an agent asked itself. The words
    /// the person typed in the ask field are not for a mind.
    pub fn answer_for(&self, agent: bool) -> String {
        match &self.question {
            Some(q) if !agent || q.by_agent => self.answer(),
            _ => String::new(),
        }
    }

    /// How many pictures `agent` may be told the library has.
    pub fn count_for(&self, agent: bool) -> usize {
        if agent {
            self.pics.iter().filter(|p| p.agent_ok).count()
        } else {
            self.pics.len()
        }
    }

    /// The top of the row holding the first picture of the month `key` ("2026-12"), if the wall has one.
    pub fn scroll_for_month(&self, key: &str) -> Option<f32> {
        river::parse_key(key)?;
        let want = self.month_keys.iter().position(|k| k == key)? as u32;
        let row = self.rows.iter().position(|r| r.tiles.iter().any(|t| self.month_idx[self.shown[t.index]] == want))?;
        Some(self.top_of(row))
    }

    pub fn top_of(&self, row: usize) -> f32 {
        self.rows.iter().take(row).map(|r| r.height + rows::GAP).sum()
    }

    /// The month of the row at `y` from the top of the wall. Allocates nothing: it is asked up
    /// to ten times a second while the wall scrolls.
    pub fn month_at(&self, y: f32) -> &str {
        let month_of = |r: &Row| r.tiles.first().map_or("", |t| &self.month_keys[self.month_idx[self.shown[t.index]] as usize]);
        let mut top = 0.0;
        for r in &self.rows {
            top += r.height + rows::GAP;
            if top > y {
                return month_of(r);
            }
        }
        self.rows.last().map_or("", month_of)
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

/// What kind of file, how big and how heavy, in the words a person uses: "PNG, 1920 \u{d7} 1080,
/// 2.4 MB". The kind is the file's extension and the numbers are the index's, so the file is not
/// opened for it; what the index does not have is left out.
pub fn file_text(path: &std::path::Path, width: u32, height: u32, size: u64) -> String {
    let kind = path.extension().map(|e| e.to_string_lossy().to_uppercase()).map(|e| if e == "JPG" { "JPEG".to_string() } else { e });
    let mut parts: Vec<String> = kind.into_iter().collect();
    if width > 0 && height > 0 {
        parts.push(format!("{width} \u{d7} {height}"));
    }
    parts.push(yantrik_image_core::format_file_size(size));
    parts.join(", ")
}

/// A folder as the person knows it: from home ("Pictures/trips", "Home" for home itself); one
/// outside home keeps its full path.
pub fn folder_text(folder: &std::path::Path, home: Option<&std::path::Path>) -> String {
    match home.and_then(|h| folder.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "Home".to_string(),
        Some(rest) => rest.display().to_string(),
        None => folder.display().to_string(),
    }
}

/// "Thursday 10 December 2026, 14:02", in the machine's time.
pub fn when(time: i64) -> String {
    let t: DateTime<Local> = Local.timestamp_opt(time, 0).single().unwrap_or_default();
    t.format("%A %-d %B %Y, %H:%M").to_string()
}

#[cfg(test)]
mod tests;
