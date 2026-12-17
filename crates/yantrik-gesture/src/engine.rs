//! Palm detection, then 21-point hand landmarks, on the machine, with `tract` (pure Rust ONNX).
//!
//! The two models are MediaPipe's hand detector (BlazePalm, 192x192) and hand landmark model
//! (224x224), from Google's `hand_landmarker.task` (Apache-2.0), converted from TFLite to ONNX
//! (see `models/README.md`). Nothing here touches a network: the files are read from a directory
//! that ships in the image.
//!
//! Frames come in as RGB bytes and are dropped when [`Tracker::track`] returns; the only thing
//! returned is a list of [`Hand`]s, which the classifier turns into gestures.

use crate::service::LandmarkSource;
use crate::types::Hand;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tract_onnx::prelude::*;

pub const DET: usize = 192;
pub const LM: usize = 224;

/// An RGB frame: `rgb.len() == w * h * 3`.
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

/// Where the models are: `YANTRIK_GESTURE_MODELS`, else `share/gesture` beside the binary's `bin`,
/// else the source tree's `models` (development).
pub fn model_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("YANTRIK_GESTURE_MODELS") {
        return d.into();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(root) = exe.parent().and_then(|b| b.parent()) {
            let d = root.join("share/gesture");
            if d.join("palm_detection.onnx").exists() {
                return d;
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("models")
}

type TractModel = RunnableModel<TypedFact, Box<dyn TypedOp>, TypedModel>;

/// Which runtime runs the two networks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    /// Pure Rust, nothing to ship but the models.
    Tract,
    /// ONNX Runtime from a shared library loaded at run time (feature `ort`; `ORT_DYLIB_PATH`
    /// names it, else `share/gesture/libonnxruntime.so` beside the binary).
    #[cfg(feature = "ort")]
    Ort,
}

#[allow(clippy::large_enum_variant)] // one of each per tracker, built once
enum Net {
    Tract {
        model: TractModel,
        pool: Option<tract_onnx::tract_core::internal::multithread::Executor>,
    },
    #[cfg(feature = "ort")]
    Ort { session: ort::session::Session },
}

impl Net {
    fn load(rt: Runtime, path: &Path, side: usize, threads: usize) -> Result<Net, String> {
        match rt {
            Runtime::Tract => {
                use tract_onnx::tract_core::internal::multithread::Executor;
                let model = tract_onnx::onnx()
                    .model_for_path(path)
                    .and_then(|m| m.with_input_fact(0, f32::fact([1, side, side, 3]).into()))
                    .and_then(|m| m.into_optimized())
                    .and_then(|m| m.into_runnable())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Net::Tract {
                    model,
                    pool: (threads > 1).then(|| Executor::multithread(threads)),
                })
            }
            #[cfg(feature = "ort")]
            Runtime::Ort => {
                let ort_err = |e: String| format!("{}: {e}", path.display());
                let mut b = ort::session::Session::builder().map_err(|e| ort_err(e.to_string()))?;
                b = b
                    .with_intra_threads(threads)
                    .map_err(|e| ort_err(e.to_string()))?;
                b = b
                    .with_inter_threads(1)
                    .map_err(|e| ort_err(e.to_string()))?;
                b = b
                    .with_intra_op_spinning(false)
                    .map_err(|e| ort_err(e.to_string()))?;
                let session = b
                    .commit_from_file(path)
                    .map_err(|e| ort_err(e.to_string()))?;
                Ok(Net::Ort { session })
            }
        }
    }

    /// One image in (NHWC, 0..1), every output tensor out, flattened, in the model's order.
    fn run(&mut self, input: &[f32], side: usize) -> Result<Vec<Vec<f32>>, String> {
        match self {
            Net::Tract { model, pool } => {
                let t =
                    Tensor::from_shape(&[1, side, side, 3], input).map_err(|e| e.to_string())?;
                let go = || model.run(tvec!(t.into()));
                let out = match pool {
                    Some(p) => {
                        tract_onnx::tract_core::internal::multithread::multithread_tract_scope(
                            p.clone(),
                            go,
                        )
                    }
                    None => go(),
                }
                .map_err(|e| e.to_string())?;
                out.iter()
                    .map(|o| {
                        o.to_array_view::<f32>()
                            .map(|a| a.iter().copied().collect())
                            .map_err(|e| e.to_string())
                    })
                    .collect()
            }
            #[cfg(feature = "ort")]
            Net::Ort { session } => {
                let t = ort::value::Tensor::from_array(([1usize, side, side, 3], input.to_vec()))
                    .map_err(|e| e.to_string())?;
                let out = session
                    .run(ort::inputs!["input_1" => t])
                    .map_err(|e| e.to_string())?;
                (0..out.len())
                    .map(|i| {
                        out[i]
                            .try_extract_tensor::<f32>()
                            .map(|(_, d)| d.to_vec())
                            .map_err(|e| e.to_string())
                    })
                    .collect()
            }
        }
    }
}

/// Points the ONNX Runtime loader at the library, once.
#[cfg(feature = "ort")]
fn init_ort(dir: &Path) -> Result<(), String> {
    use std::sync::OnceLock;
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        let lib = std::env::var_os("ORT_DYLIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("libonnxruntime.so"));
        ort::init_from(&lib)
            .map_err(|e| format!("{}: {e}", lib.display()))?
            .commit();
        Ok(())
    })
    .clone()
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Timings {
    pub detect: Duration,
    pub landmarks: Duration,
}

#[derive(Clone, Copy, Debug)]
struct Roi {
    cx: f32,
    cy: f32,
    size: f32,
    rot: f32,
}

pub struct Tracker {
    det: Net,
    lm: Net,
    anchors: Vec<(f32, f32)>,
    rois: Vec<Roi>,
    frame_no: u64,
    pub last: Timings,
    pub max_hands: usize,
    /// With fewer hands followed than `max_hands`, look for another every this many frames.
    pub search_every: u64,
    pub det_threshold: f32,
    pub presence_threshold: f32,
}

impl Tracker {
    /// `threads` caps the model's worker threads (1 = the calling thread only). Uses the best
    /// runtime this build has: ONNX Runtime if built in and its library is found, else tract.
    pub fn load(dir: &Path, threads: usize) -> Result<Tracker, String> {
        #[cfg(feature = "ort")]
        if init_ort(dir).is_ok() {
            return Tracker::load_with(Runtime::Ort, dir, threads);
        }
        Tracker::load_with(Runtime::Tract, dir, threads)
    }

    pub fn load_with(rt: Runtime, dir: &Path, threads: usize) -> Result<Tracker, String> {
        #[cfg(feature = "ort")]
        if rt == Runtime::Ort {
            init_ort(dir)?;
        }
        Ok(Tracker {
            det: Net::load(rt, &dir.join("palm_detection.onnx"), DET, threads)?,
            lm: Net::load(rt, &dir.join("hand_landmark.onnx"), LM, threads)?,
            anchors: anchors(),
            rois: Vec::new(),
            frame_no: 0,
            last: Timings::default(),
            max_hands: 2,
            search_every: 16,
            det_threshold: 0.5,
            presence_threshold: 0.5,
        })
    }

    /// Forget the hands being followed (a test moves to another picture).
    pub fn rois_clear_for_test(&mut self) {
        self.rois.clear();
    }

    /// Whether the last frame was tracked from the previous one (no palm detection run).
    pub fn tracking(&self) -> bool {
        !self.rois.is_empty()
    }

    pub fn track(&mut self, fr: &Frame) -> Result<Vec<Hand>, String> {
        self.last = Timings::default();
        self.frame_no += 1;
        // Palm detection only when no hand is being followed (or, with one followed, now and then
        // to find a second): following a hand from its last landmarks is what keeps this cheap.
        let want_detect = self.rois.is_empty()
            || (self.rois.len() < self.max_hands
                && self.frame_no.is_multiple_of(self.search_every));
        if want_detect {
            let t = Instant::now();
            let found = self.detect(fr)?;
            self.last.detect = t.elapsed();
            for r in found {
                let dup = self
                    .rois
                    .iter()
                    .any(|q| ((q.cx - r.cx).powi(2) + (q.cy - r.cy).powi(2)).sqrt() < q.size * 0.4);
                if !dup && self.rois.len() < self.max_hands {
                    self.rois.push(r);
                }
            }
        }
        let t = Instant::now();
        let mut hands = Vec::new();
        let mut next = Vec::new();
        for r in std::mem::take(&mut self.rois) {
            if let Some((hand, roi)) = self.landmarks(fr, r)? {
                next.push(roi);
                hands.push(hand);
            }
        }
        self.rois = next;
        self.last.landmarks = t.elapsed();
        Ok(hands)
    }

    fn detect(&mut self, fr: &Frame) -> Result<Vec<Roi>, String> {
        let s = fr.w.max(fr.h) as f32;
        let (padx, pady) = ((s - fr.w as f32) / 2.0, (s - fr.h as f32) / 2.0);
        // Letterboxed into a square, then to 192: sample the frame at each model pixel.
        let mut input = vec![0f32; DET * DET * 3];
        for y in 0..DET {
            for x in 0..DET {
                let (px, py) = (
                    (x as f32 + 0.5) / DET as f32 * s - padx,
                    (y as f32 + 0.5) / DET as f32 * s - pady,
                );
                if let Some(c) = bilinear(fr, px, py) {
                    input[(y * DET + x) * 3..][..3].copy_from_slice(&c);
                }
            }
        }
        let out = self.det.run(&input, DET)?;
        let (b, sc) = (&out[0], &out[1]);
        let mut cands: Vec<(f32, [f32; 18])> = Vec::new();
        for (i, a) in self.anchors.iter().enumerate() {
            let p = 1.0 / (1.0 + (-sc[i]).exp());
            if p < self.det_threshold {
                continue;
            }
            let r = &b[i * 18..i * 18 + 18];
            let mut v = [0f32; 18];
            v[0] = r[0] / DET as f32 + a.0;
            v[1] = r[1] / DET as f32 + a.1;
            v[2] = r[2] / DET as f32;
            v[3] = r[3] / DET as f32;
            for k in 0..7 {
                v[4 + 2 * k] = r[4 + 2 * k] / DET as f32 + a.0;
                v[5 + 2 * k] = r[5 + 2 * k] / DET as f32 + a.1;
            }
            cands.push((p, v));
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut kept: Vec<(f32, [f32; 18])> = Vec::new();
        for c in cands {
            if kept.iter().all(|k| iou(&k.1, &c.1) < 0.3) {
                kept.push(c);
            }
        }
        Ok(kept
            .into_iter()
            .take(self.max_hands)
            .map(|(_, v)| {
                // Wrist (keypoint 0) to middle-finger knuckle (keypoint 2) says which way is up.
                let (x0, y0, x2, y2) = (
                    v[4] * s - padx,
                    v[5] * s - pady,
                    v[8] * s - padx,
                    v[9] * s - pady,
                );
                let rot = normalize(std::f32::consts::FRAC_PI_2 - (-(y2 - y0)).atan2(x2 - x0));
                let (w, h) = (v[2] * s, v[3] * s);
                let (cx, cy) = (v[0] * s - padx, v[1] * s - pady);
                // Shift toward the fingers by half the box, then take a square 2.6 times the long side.
                let (sn, cs) = rot.sin_cos();
                Roi {
                    cx: cx + h * 0.5 * sn,
                    cy: cy - h * 0.5 * cs,
                    size: w.max(h) * 2.6,
                    rot,
                }
            })
            .collect())
    }

    fn landmarks(&mut self, fr: &Frame, r: Roi) -> Result<Option<(Hand, Roi)>, String> {
        let (sn, cs) = r.rot.sin_cos();
        let mut input = vec![0f32; LM * LM * 3];
        for y in 0..LM {
            for x in 0..LM {
                let (lx, ly) = (
                    (x as f32 + 0.5) / LM as f32 - 0.5,
                    (y as f32 + 0.5) / LM as f32 - 0.5,
                );
                let px = r.cx + (lx * cs - ly * sn) * r.size;
                let py = r.cy + (lx * sn + ly * cs) * r.size;
                if let Some(c) = bilinear(fr, px, py) {
                    input[(y * LM + x) * 3..][..3].copy_from_slice(&c);
                }
            }
        }
        let out = self.lm.run(&input, LM)?;
        let present = out[1].first().copied().unwrap_or(0.0);
        if present < self.presence_threshold {
            return Ok(None);
        }
        let p = &out[0];
        let mut hand = Hand {
            pts: [[0.0; 3]; 21],
            score: present,
        };
        let mut img = [(0f32, 0f32); 21];
        for i in 0..21 {
            let (lx, ly) = (p[i * 3] / LM as f32 - 0.5, p[i * 3 + 1] / LM as f32 - 0.5);
            let px = r.cx + (lx * cs - ly * sn) * r.size;
            let py = r.cy + (lx * sn + ly * cs) * r.size;
            img[i] = (px, py);
            hand.pts[i] = [px / fr.w as f32, py / fr.h as f32, p[i * 3 + 2] / LM as f32];
        }
        // The next frame's window: from these landmarks, as the detector would have framed them.
        let (x0, y0) = img[0];
        let (x2, y2) = img[9];
        let rot = normalize(std::f32::consts::FRAC_PI_2 - (-(y2 - y0)).atan2(x2 - x0));
        let (minx, maxx) = img
            .iter()
            .fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.0), a.1.max(q.0)));
        let (miny, maxy) = img
            .iter()
            .fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
        let (w, h) = (maxx - minx, maxy - miny);
        let (sn2, cs2) = rot.sin_cos();
        let (cx, cy) = ((minx + maxx) / 2.0, (miny + maxy) / 2.0);
        let roi = Roi {
            cx: cx + h * 0.1 * sn2,
            cy: cy - h * 0.1 * cs2,
            size: w.max(h) * 2.0,
            rot,
        };
        Ok(Some((hand, roi)))
    }
}

fn normalize(mut a: f32) -> f32 {
    use std::f32::consts::PI;
    while a > PI {
        a -= 2.0 * PI;
    }
    while a < -PI {
        a += 2.0 * PI;
    }
    a
}

fn bilinear(fr: &Frame, x: f32, y: f32) -> Option<[f32; 3]> {
    let (x, y) = (x - 0.5, y - 0.5);
    if x < -0.5 || y < -0.5 || x > fr.w as f32 - 0.5 || y > fr.h as f32 - 0.5 {
        return None;
    }
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |xi: f32, yi: f32| {
        let (xi, yi) = (
            (xi.max(0.0) as usize).min(fr.w - 1),
            (yi.max(0.0) as usize).min(fr.h - 1),
        );
        let o = (yi * fr.w + xi) * 3;
        [fr.rgb[o] as f32, fr.rgb[o + 1] as f32, fr.rgb[o + 2] as f32]
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1.0, y0),
        at(x0, y0 + 1.0),
        at(x0 + 1.0, y0 + 1.0),
    );
    let mut o = [0.0; 3];
    for k in 0..3 {
        o[k] = ((a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy)
            + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
            / 255.0;
    }
    Some(o)
}

fn iou(a: &[f32; 18], b: &[f32; 18]) -> f32 {
    let (ax0, ay0, ax1, ay1) = (
        a[0] - a[2] / 2.0,
        a[1] - a[3] / 2.0,
        a[0] + a[2] / 2.0,
        a[1] + a[3] / 2.0,
    );
    let (bx0, by0, bx1, by1) = (
        b[0] - b[2] / 2.0,
        b[1] - b[3] / 2.0,
        b[0] + b[2] / 2.0,
        b[1] + b[3] / 2.0,
    );
    let (iw, ih) = (
        (ax1.min(bx1) - ax0.max(bx0)).max(0.0),
        (ay1.min(by1) - ay0.max(by0)).max(0.0),
    );
    let inter = iw * ih;
    inter / (a[2] * a[3] + b[2] * b[3] - inter).max(1e-9)
}

/// BlazePalm's SSD anchors for a 192x192 input: strides 8, 16, 16, 16; two per cell on the first
/// layer, six on the merged ones: 24*24*2 + 12*12*6 = 2016.
pub fn anchors() -> Vec<(f32, f32)> {
    let mut v = Vec::with_capacity(2016);
    for (stride, per) in [(8usize, 2usize), (16, 6)] {
        let n = DET / stride;
        for y in 0..n {
            for x in 0..n {
                for _ in 0..per {
                    v.push(((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32));
                }
            }
        }
    }
    v
}

/// A camera and a tracker as one [`LandmarkSource`]. Frames live inside `next` and nowhere else.
#[cfg(feature = "camera")]
pub struct Live {
    cam: crate::capture::Camera,
    tracker: Tracker,
    t0: Instant,
}

#[cfg(feature = "camera")]
impl Live {
    pub fn new(cam: crate::capture::Camera, tracker: Tracker) -> Live {
        Live {
            cam,
            tracker,
            t0: Instant::now(),
        }
    }
}

#[cfg(feature = "camera")]
impl LandmarkSource for Live {
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
        let Some(frame) = self.cam.read(cancel)? else {
            return Ok(None);
        };
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let hands = self.tracker.track(&frame)?;
        Ok(Some((self.t0.elapsed().as_millis() as u64, hands)))
    }
}

/// Still images as a source, for tests and measurements on a machine without a camera.
pub struct Images {
    frames: std::vec::IntoIter<Frame>,
    tracker: Tracker,
    t: u64,
}

impl Images {
    pub fn new(frames: Vec<Frame>, tracker: Tracker) -> Images {
        Images {
            frames: frames.into_iter(),
            tracker,
            t: 0,
        }
    }
}

impl LandmarkSource for Images {
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let Some(f) = self.frames.next() else {
            return Ok(None);
        };
        let hands = self.tracker.track(&f)?;
        self.t += 33;
        Ok(Some((self.t, hands)))
    }
}

/// A picture of any size as a frame of the given size (fit, then centred on black).
pub fn load_frame(path: &Path, w: usize, h: usize) -> Result<Frame, String> {
    let img = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(fit(&img, w, h))
}

pub fn fit(img: &image::DynamicImage, w: usize, h: usize) -> Frame {
    let small = img
        .resize(w as u32, h as u32, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let mut rgb = vec![0u8; w * h * 3];
    let (ox, oy) = (
        (w - small.width() as usize) / 2,
        (h - small.height() as usize) / 2,
    );
    for (x, y, p) in small.enumerate_pixels() {
        let o = ((y as usize + oy) * w + x as usize + ox) * 3;
        rgb[o..o + 3].copy_from_slice(&p.0);
    }
    Frame { w, h, rgb }
}

pub mod bench {
    //! `yantrik-gesture bench --image F [--size 320x240] [--threads 1] [--iters 100]`
    use super::*;
    use crate::classify::{Classifier, Config};

    fn stats(mut v: Vec<f64>) -> (f64, f64, f64) {
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len();
        (
            v.iter().sum::<f64>() / n as f64,
            v[n / 2],
            v[(n * 95 / 100).min(n - 1)],
        )
    }

    pub fn run(args: &[String]) -> Result<(), String> {
        let arg = |k: &str| args.windows(2).find(|w| w[0] == k).map(|w| w[1].clone());
        let image = arg("--image").ok_or("--image FILE")?;
        let (w, h) = match arg("--size").unwrap_or("320x240".into()).split_once('x') {
            Some((a, b)) => (
                a.parse().map_err(|_| "size")?,
                b.parse().map_err(|_| "size")?,
            ),
            None => return Err("--size WxH".into()),
        };
        let threads: usize = arg("--threads")
            .map_or(Ok(1), |s| s.parse())
            .map_err(|_| "threads")?;
        let iters: usize = arg("--iters")
            .map_or(Ok(100), |s| s.parse())
            .map_err(|_| "iters")?;
        let dir = arg("--models").map(PathBuf::from).unwrap_or_else(model_dir);
        let runtime = arg("--runtime").unwrap_or_else(|| "best".into());

        // "Capture" on a machine with no camera: a webcam at these sizes sends MJPEG, so the stand-in
        // is decoding one JPEG of the frame size to RGB (what the capture stage does per frame).
        let src = image::open(&image).map_err(|e| format!("{image}: {e}"))?;
        let frame = fit(&src, w, h);
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(w as u32, h as u32, frame.rgb.clone()).unwrap(),
        )
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .map_err(|e| e.to_string())?;
        let mut cap = Vec::new();
        for _ in 0..iters {
            let t = Instant::now();
            let d = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                .map_err(|e| e.to_string())?
                .to_rgb8();
            std::hint::black_box(&d);
            cap.push(t.elapsed().as_secs_f64() * 1e3);
        }

        let mut tracker = match runtime.as_str() {
            "tract" => Tracker::load_with(Runtime::Tract, &dir, threads)?,
            #[cfg(feature = "ort")]
            "ort" => Tracker::load_with(Runtime::Ort, &dir, threads)?,
            _ => Tracker::load(&dir, threads)?,
        };
        let mut cl = Classifier::new(Config::default());
        let hands = tracker.track(&frame)?;
        println!(
            "hands found: {} (score {:.2})",
            hands.len(),
            hands.first().map_or(0.0, |h| h.score)
        );
        for h in &hands {
            println!("  {}", cl.describe(h));
        }

        // Cold: palm detection + landmarks on every frame (a hand just appeared).
        let (mut det, mut lmk, mut cls, mut cold) = (vec![], vec![], vec![], vec![]);
        for i in 0..iters {
            tracker.rois.clear();
            let t = Instant::now();
            let hs = tracker.track(&frame)?;
            let tt = t.elapsed();
            let t2 = Instant::now();
            cl.update(i as u64 * 33, &hs);
            cls.push(t2.elapsed().as_secs_f64() * 1e3);
            det.push(tracker.last.detect.as_secs_f64() * 1e3);
            lmk.push(tracker.last.landmarks.as_secs_f64() * 1e3);
            cold.push(tt.as_secs_f64() * 1e3);
        }
        // Warm: following the hand, no palm detection.
        let (mut wl, mut warm) = (vec![], vec![]);
        tracker.rois.clear();
        tracker.track(&frame)?;
        for i in 0..iters {
            let t = Instant::now();
            let hs = tracker.track(&frame)?;
            warm.push(t.elapsed().as_secs_f64() * 1e3);
            wl.push(tracker.last.landmarks.as_secs_f64() * 1e3);
            cl.update(10_000 + i as u64 * 33, &hs);
        }
        let row = |name: &str, v: Vec<f64>| {
            let (m, p50, p95) = stats(v);
            println!("| {name:<34} | {m:>8.2} | {p50:>8.2} | {p95:>8.2} |");
        };
        println!("size {w}x{h}, threads {threads}, iterations {iters}");
        println!("| stage (ms)                         |     mean |      p50 |      p95 |");
        println!("|------------------------------------|----------|----------|----------|");
        row("capture (MJPEG decode stand-in)", cap.clone());
        row("palm detection", det);
        row("landmarks (cold frame)", lmk);
        row("landmarks (tracked frame)", wl);
        row("classify", cls);
        let (cm, ..) = stats(cap.clone());
        let (a, _, p95a) = stats(cold.iter().map(|x| x + cm).collect());
        let (b, _, p95b) = stats(warm.iter().map(|x| x + cm).collect());
        row(
            "frame total, hand just found",
            cold.iter().map(|x| x + cm).collect(),
        );
        row(
            "frame total, hand followed",
            warm.iter().map(|x| x + cm).collect(),
        );
        println!(
            "fps: {:.1} (hand just found), {:.1} (hand followed); worst 5%: {:.1} / {:.1}",
            1e3 / a,
            1e3 / b,
            1e3 / p95a,
            1e3 / p95b
        );
        Ok(())
    }
}
