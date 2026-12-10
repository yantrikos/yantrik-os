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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use slint::{Image, Model, ModelNotify, ModelRc, ModelTracker, Rgba8Pixel, SharedPixelBuffer, VecModel};
use yantrik_photos::rows::Row;

use slint::ComponentHandle as _;

use crate::{ImageViewerApp, PhotoLibrary, PhotoRow, PhotoTile};

/// The thumbnails held in memory.
pub const CACHE_BYTES: usize = 64 << 20;

struct Want {
    generation: u64,
    id: u64,
    path: PathBuf,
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
    worker: RefCell<Option<mpsc::Sender<Want>>>,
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
        worker: RefCell::new(None),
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
        {
            let mut d = self.data.borrow_mut();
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

    fn want(&self, wants: Vec<Want>) {
        if wants.is_empty() {
            return;
        }
        let mut worker = self.worker.borrow_mut();
        let tx = worker.get_or_insert_with(|| self.start_worker());
        for w in wants {
            let _ = tx.send(w);
        }
    }

    fn start_worker(&self) -> mpsc::Sender<Want> {
        let (tx, rx) = mpsc::channel::<Want>();
        let (cache, ui, live) = (self.cache.clone(), self.ui.clone(), self.generation.clone());
        let spawned = std::thread::Builder::new().name("photos-thumbs".into()).spawn(move || {
            while let Ok(w) = rx.recv() {
                // Rows were replaced since this was asked: nobody is waiting for it.
                if w.generation != live.load(Ordering::SeqCst) {
                    continue;
                }
                let made = yantrik_photos::thumbs::wall(&cache, &w.path);
                let pixels = match made {
                    Ok(t) => Some(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&t.rgba, t.width, t.height)),
                    Err(e) => {
                        tracing::debug!(file = %w.path.display(), error = %e, "No thumbnail for this picture");
                        None
                    }
                };
                let (id, generation) = (w.id, w.generation);
                let _ = ui.upgrade_in_event_loop(move |ui| {
                    with(&ui, |wall| wall.arrived(id, generation, pixels));
                });
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "The thumbnail worker could not start; tiles stay as their ground");
        }
        tx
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
                                wants.push(Want { generation, id: t.id, path: path.clone() });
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
