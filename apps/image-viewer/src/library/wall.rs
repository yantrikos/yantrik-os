//! The wall's rows as a model that reads on demand.
//!
//! The list asks for a row only when it is on screen (`row_data`), and only then is a thumbnail
//! wanted for the row's tiles. A want goes to one worker thread, which blocks on its channel (no
//! timer, no polling), cuts or reads the thumbnail from the cache, and hands the pixels back to
//! the event loop. The UI thread never decodes: a tile shows its ground until its picture comes.
//! Thumbnails are kept in memory up to [`CACHE_BYTES`], the least recently drawn going first.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use slint::{Image, Model, ModelNotify, ModelRc, ModelTracker, Rgba8Pixel, SharedPixelBuffer, VecModel};
use yantrik_photos::rows::Row;

use slint::ComponentHandle as _;

use crate::{ImageViewerApp, PhotoLibrary, PhotoRow, PhotoTile};

/// The thumbnails held in memory.
pub const CACHE_BYTES: usize = 64 << 20;

/// The most the Photos thumbnail cache (`<cache_dir>/thumbs`: the wall's pictures and the back's
/// previews together) may hold. It is the app's own folder, so the desktop's 96 MB trim never
/// sees it: Photos trims it itself when its worker starts, oldest pictures first. At about 30 KB
/// a wall picture that is some 17,000 of them, and a library of 200,000 keeps the newest.
pub const THUMBS_LIMIT: u64 = 512 << 20;

/// How far above the top of the window and below its bottom (in pixels) a row may be and still
/// be worth a picture. The window is never taller than this, so a row on screen is never dropped.
const BEHIND: f32 = 800.0;
const AHEAD: f32 = 4000.0;

struct Want {
    generation: u64,
    id: u64,
    path: PathBuf,
    /// Where the row is on the wall, from its top.
    top: f32,
    height: f32,
}

/// The requests waiting for the worker: newest first (a stack), so after a fast scroll the rows
/// now on screen are made before the ones the list read on the way.
#[derive(Default)]
struct Queue {
    wants: Mutex<Vec<Want>>,
    ready: Condvar,
    closed: AtomicBool,
}

impl Queue {
    /// The newest request, waiting for one; `None` once the wall is gone.
    fn next(&self) -> Option<Want> {
        let mut wants = self.wants.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(w) = wants.pop() {
                return Some(w);
            }
            wants = self.ready.wait(wants).unwrap_or_else(|e| e.into_inner());
        }
    }
}

struct Held {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    bytes: usize,
    drawn: u64,
}

#[derive(Default)]
struct Data {
    rows: Vec<Row>,
    /// Where each tile's picture is, in the order the rows index them.
    paths: Vec<(u64, PathBuf)>,
    /// The top of each row, from the top of the wall.
    tops: Vec<f32>,
    whys: Vec<String>,
    row_of: HashMap<u64, usize>,
    held: HashMap<u64, Held>,
    bytes: usize,
    clock: u64,
    asked: HashSet<u64>,
    /// Pictures that cannot be made into a thumbnail: not asked again.
    failed: HashSet<u64>,
}

pub struct WallModel {
    data: RefCell<Data>,
    notify: ModelNotify,
    cache: PathBuf,
    ui: slint::Weak<ImageViewerApp>,
    generation: Arc<AtomicU64>,
    queue: Arc<Queue>,
    started: Cell<bool>,
    limit: Cell<usize>,
}

/// The window's wall, made for the window.
pub fn install(cache: PathBuf, ui: slint::Weak<ImageViewerApp>) -> Rc<WallModel> {
    let wall = Rc::new(WallModel {
        data: RefCell::new(Data::default()),
        notify: ModelNotify::default(),
        cache,
        ui,
        generation: Arc::new(AtomicU64::new(0)),
        queue: Arc::new(Queue::default()),
        started: Cell::new(false),
        limit: Cell::new(CACHE_BYTES),
    });
    wall
}

/// Run `f` on the wall the window holds. The window's own `rows` property is where it lives, so
/// two windows (or two tests on one thread) never share one.
pub fn with<R>(ui: &ImageViewerApp, f: impl FnOnce(&WallModel) -> R) -> Option<R> {
    let rows = ui.global::<PhotoLibrary>().get_rows();
    let wall = rows.as_any().downcast_ref::<WallModel>()?;
    Some(f(wall))
}

impl WallModel {
    pub fn as_model(self: &Rc<Self>) -> ModelRc<PhotoRow> {
        ModelRc::from(self.clone() as Rc<dyn Model<Data = PhotoRow>>)
    }

    /// New rows: what was asked for before is forgotten (a request still queued is dropped by its
    /// generation), and the list reads the rows again.
    pub fn set_rows(&self, rows: Vec<Row>, paths: Vec<(u64, PathBuf)>, whys: Vec<String>) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.queue.wants.lock().unwrap_or_else(|e| e.into_inner()).clear();
        {
            let mut d = self.data.borrow_mut();
            d.tops = rows.iter().scan(0.0, |top, r| { let at = *top; *top += r.height + yantrik_photos::rows::GAP; Some(at) }).collect();
            d.row_of = rows.iter().enumerate().flat_map(|(r, row)| row.tiles.iter().map(move |t| (t.id, r))).collect();
            d.rows = rows;
            d.paths = paths;
            d.whys = whys;
            d.asked.clear();
        }
        self.notify.reset();
    }

    /// The thumbnail of a picture, when it is held.
    pub fn held(&self, id: u64) -> Option<Image> {
        self.data.borrow().held.get(&id).map(|h| Image::from_rgba8(h.pixels.clone()))
    }

    #[cfg(test)]
    pub fn asked_count(&self) -> usize {
        self.data.borrow().asked.len()
    }

    /// A thumbnail came back (`None`: it cannot be made).
    pub fn arrived(&self, id: u64, generation: u64, pixels: Option<SharedPixelBuffer<Rgba8Pixel>>) {
        let row = {
            let mut d = self.data.borrow_mut();
            d.asked.remove(&id);
            match pixels {
                Some(p) => {
                    let bytes = p.width() as usize * p.height() as usize * 4;
                    d.clock += 1;
                    let drawn = d.clock;
                    if let Some(old) = d.held.insert(id, Held { pixels: p, bytes, drawn }) {
                        d.bytes -= old.bytes;
                    }
                    d.bytes += bytes;
                    // The least recently drawn go first, never the one that just came.
                    while d.bytes > self.limit.get() && d.held.len() > 1 {
                        let Some(oldest) = d.held.iter().filter(|(k, _)| **k != id).min_by_key(|(_, h)| h.drawn).map(|(k, _)| *k) else { break };
                        if let Some(h) = d.held.remove(&oldest) {
                            d.bytes -= h.bytes;
                        }
                    }
                }
                None => {
                    d.failed.insert(id);
                }
            }
            // A thumbnail made for rows that have since been replaced is still kept, but there is
            // nothing to tell the list unless the picture is on the wall now.
            let _ = generation;
            d.row_of.get(&id).copied()
        };
        if let Some(row) = row {
            self.notify.row_changed(row);
        }
    }

    /// The wall scrolled to `y` pixels from its top: a request for a row that is now far from
    /// the window is dropped, and forgotten, so it is asked again if the row comes back.
    pub fn scrolled(&self, y: f32) {
        let mut wants = self.queue.wants.lock().unwrap_or_else(|e| e.into_inner());
        let mut d = self.data.borrow_mut();
        wants.retain(|w| {
            let near = w.top + w.height >= y - BEHIND && w.top <= y + AHEAD;
            if !near {
                d.asked.remove(&w.id);
            }
            near
        });
    }

    fn want(&self, mut wants: Vec<Want>) {
        if wants.is_empty() {
            return;
        }
        if !self.started.replace(true) {
            self.start_worker();
        }
        // Left to right on the stack: the last pushed is made first, so the row's first tile is.
        wants.reverse();
        self.queue.wants.lock().unwrap_or_else(|e| e.into_inner()).extend(wants);
        self.queue.ready.notify_one();
    }

    fn start_worker(&self) {
        let (cache, ui, live, queue) = (self.cache.clone(), self.ui.clone(), self.generation.clone(), self.queue.clone());
        let spawned = std::thread::Builder::new().name("photos-thumbs".into()).spawn(move || {
            // The folder is the app's own and nothing else trims it.
            if let Err(e) = yantrik_photos::thumbs::trim(&cache, THUMBS_LIMIT) {
                tracing::debug!(error = %e, "The thumbnail cache was not trimmed");
            }
            while let Some(w) = queue.next() {
                // Rows were replaced since this was asked: nobody is waiting for it.
                if w.generation != live.load(Ordering::SeqCst) {
                    continue;
                }
                // A decoder that panics on a bad file answers "no picture"; the worker lives on.
                let pixels = guarded(&w.path, || match yantrik_photos::thumbs::wall(&cache, &w.path) {
                    Ok(t) => Some(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&t.rgba, t.width, t.height)),
                    Err(e) => {
                        tracing::debug!(file = %w.path.display(), error = %e, "No thumbnail for this picture");
                        None
                    }
                });
                let (id, generation) = (w.id, w.generation);
                let _ = ui.upgrade_in_event_loop(move |ui| {
                    with(&ui, |wall| wall.arrived(id, generation, pixels));
                });
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "The thumbnail worker could not start; tiles stay as their ground");
        }
    }
}

/// Run a decode; one that panics on a bad file answers "no picture" and the worker lives on.
fn guarded<T>(file: &std::path::Path, decode: impl FnOnce() -> Option<T>) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode)) {
        Ok(made) => made,
        Err(_) => {
            tracing::warn!(file = %file.display(), "A decoder panicked on this picture: it has no thumbnail");
            None
        }
    }
}

impl Drop for WallModel {
    fn drop(&mut self) {
        // The worker waits on the queue: tell it the wall is gone.
        self.queue.closed.store(true, Ordering::SeqCst);
        self.queue.ready.notify_all();
    }
}

impl Model for WallModel {
    type Data = PhotoRow;

    fn row_count(&self) -> usize {
        self.data.borrow().rows.len()
    }

    fn row_data(&self, row: usize) -> Option<PhotoRow> {
        let mut wants = Vec::new();
        let out = {
            let mut d = self.data.borrow_mut();
            let generation = self.generation.load(Ordering::SeqCst);
            let source = d.rows.get(row)?.clone();
            let mut tiles = Vec::with_capacity(source.tiles.len());
            for t in &source.tiles {
                d.clock += 1;
                let clock = d.clock;
                let thumb = match d.held.get_mut(&t.id) {
                    Some(h) => {
                        h.drawn = clock;
                        Image::from_rgba8(h.pixels.clone())
                    }
                    None => {
                        if !d.asked.contains(&t.id) && !d.failed.contains(&t.id) {
                            if let Some((_, path)) = d.paths.get(t.index) {
                                wants.push(Want { generation, id: t.id, path: path.clone(), top: d.tops.get(row).copied().unwrap_or(0.0), height: source.height });
                                d.asked.insert(t.id);
                            }
                        }
                        Image::default()
                    }
                };
                tiles.push(PhotoTile {
                    id: t.id.to_string().into(),
                    thumb,
                    width: t.width,
                    day: t.day.as_str().into(),
                    why: d.whys.get(t.index).map(|w| w.as_str().into()).unwrap_or_default(),
                });
            }
            PhotoRow { height: source.height, tiles: ModelRc::new(VecModel::from(tiles)) }
        };
        self.want(wants);
        Some(out)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(id: u64, top: f32) -> Want {
        Want { generation: 0, id, path: PathBuf::from(format!("/p/{id}.png")), top, height: 150.0 }
    }

    #[test]
    fn the_newest_request_is_made_first() {
        let q = Queue::default();
        q.wants.lock().unwrap().extend([want(1, 0.0), want(2, 150.0), want(3, 300.0)]);
        assert_eq!(q.next().unwrap().id, 3);
        assert_eq!(q.next().unwrap().id, 2);
        q.closed.store(true, Ordering::SeqCst);
        assert!(q.next().is_none(), "a closed wall ends the worker");
    }

    #[test]
    fn a_request_for_a_row_that_has_scrolled_away_is_dropped_and_asked_again_later() {
        let wall = WallModel {
            data: RefCell::new(Data::default()),
            notify: ModelNotify::default(),
            cache: PathBuf::new(),
            ui: slint::Weak::default(),
            generation: Arc::new(AtomicU64::new(0)),
            queue: Arc::new(Queue::default()),
            started: Cell::new(true),
            limit: Cell::new(CACHE_BYTES),
        };
        wall.data.borrow_mut().asked.extend([1, 2]);
        wall.queue.wants.lock().unwrap().extend([want(1, 0.0), want(2, 90_000.0)]);
        wall.scrolled(90_000.0);
        let left: Vec<u64> = wall.queue.wants.lock().unwrap().iter().map(|w| w.id).collect();
        assert_eq!(left, [2]);
        assert!(!wall.data.borrow().asked.contains(&1), "forgotten, so the row asks again when it comes back");
        assert!(wall.data.borrow().asked.contains(&2));
    }

    #[test]
    fn a_decoder_that_panics_is_no_picture_and_the_next_one_still_runs() {
        let file = std::path::Path::new("/p/bad.gif");
        assert_eq!(guarded::<u8>(file, || panic!("the decoder broke")), None);
        assert_eq!(guarded(file, || Some(7)), Some(7));
    }
}
