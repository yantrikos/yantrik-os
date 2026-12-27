//! What the installer's wait is (#1989): the person's name in light, written as far as the install is, and one line under it.
//!
//! [`Light`] is everything the installer needs that is not a window: it shapes the name, eases the share, draws the
//! picture with the river's own light and says the line under it. The installer only owns a thread that calls
//! [`Light::frame`] twelve times a second and hands the bytes and the line to the screen. Nothing here reads a clock.

pub mod arrange;
pub mod brake;
pub mod drive;
pub mod gate;
pub mod glide;
pub mod ink;
pub mod pace;
pub mod screen;

use pace::{Left, Pace, Spoken};
use yantrik_river::written::{Cover, Written, Writing, DUST};
use yantrik_river::{Day, Eye, River, Scene, Stage};

/// Pictures a second while the copy runs.
pub const FRAMES_A_SECOND: f32 = 12.0;
/// One grain to a point of the word, as in the sketch.
const GRAINS: usize = 20_000;

/// The most the picture is drawn at, and the least: the window's own size between them, so that the load stays the same on a big
/// screen and the picture is not tiny on a small one. The screen scales it to cover the window.
pub const MOST: (u32, u32) = (1280, 800);
pub const LEAST: (u32, u32) = (640, 400);

/// The size of the picture for a window `w` by `h` pixels: the window's own, at most 1280 by 800 (a bigger window is the same
/// picture, in the window's shape, scaled by the screen), at least 640 by 400, and 1280 by 800 when the window has no size yet.
pub fn size_for(w: u32, h: u32) -> (usize, usize) {
    if w == 0 || h == 0 {
        return (MOST.0 as usize, MOST.1 as usize);
    }
    let down = (MOST.0 as f32 / w as f32).min(MOST.1 as f32 / h as f32).min(1.0);
    let (sw, sh) = if down < 1.0 { ((w as f32 * down).round() as u32, (h as f32 * down).round() as u32) } else { (w, h) };
    (sw.max(LEAST.0) as usize, sh.max(LEAST.1) as usize)
}

/// A fast hash of a picture (FNV over eight bytes at a time): the same picture is the same hash; two that differ in one pixel
/// differ here too, but for a chance of 2^-64.
fn hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut words = bytes.chunks_exact(8);
    for c in &mut words {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23);
    }
    for &b in words.remainder() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h ^ bytes.len() as u64
}

pub struct Light {
    river: River,
    writing: Option<Writing>,
    pace: Pace,
    left: Left,
    spoken: Spoken,
    day: Day,
    eye: Eye,
    t: f32,
    elapsed: f32,
    failed_for: Option<f32>,
    /// Reduce motion and no name to write: the river stands still too.
    still: bool,
    percent: i32,
    out: Vec<u8>,
    /// A hash of the picture before the last, and of the last.
    seen: (u64, u64),
}

impl Light {
    /// The light for a picture `w` by `h`, for the name as typed. When the name cannot be written (a letter no font has)
    /// there is no word and only the river, the band of dust.
    pub fn new(typed: &str, w: usize, h: usize, reduce_motion: bool) -> Light {
        let word = yantrik_written::Shaper::new()
            .cover(typed, w, h)
            .and_then(|c| Written::new_in(&Cover { w: c.w, h: c.h, data: &c.data, per_width: c.per_width }, 11, c.rtl));
        let mut writing = word.map(Writing::new);
        if let Some(wr) = &mut writing {
            wr.set_reduce_motion(reduce_motion);
        }
        let still = reduce_motion && writing.is_none();
        let river = River::new(w, h, GRAINS);
        let (w, h) = river.size();
        Light {
            river,
            writing,
            pace: Pace::new(),
            left: Left::new(),
            spoken: Spoken::new(),
            day: Day { now: 900.0, flow: [0.3; 96], moments: vec![] },
            eye: Eye::on(900.0),
            t: 3.0,
            elapsed: 0.0,
            failed_for: None,
            still,
            percent: 0,
            out: vec![0; w * h * 4],
            seen: (0, 0),
        }
    }

    pub fn has_name(&self) -> bool {
        self.writing.is_some()
    }

    pub fn size(&self) -> (usize, usize) {
        self.river.size()
    }

    /// Time has gone by `dt` seconds; the installer is at `percent`, or has failed. The picture, RGBA, four bytes a pixel.
    pub fn frame(&mut self, dt: f32, percent: i32, failed: bool) -> &[u8] {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if !self.still {
            self.t += dt;
        }
        self.elapsed += dt;
        if failed {
            let gone = self.failed_for.unwrap_or(0.0) + dt;
            self.failed_for = Some(gone);
            if let Some(w) = &mut self.writing {
                w.fail();
                w.advance(dt);
            }
        } else {
            self.percent = self.percent.max(percent.clamp(0, 100));
            let shown = self.pace.step(dt, self.percent as f32 / 100.0);
            if let Some(w) = &mut self.writing {
                w.set_share(shown);
                w.advance(dt);
            }
            self.left.update(dt, self.percent as f32, self.elapsed);
            let done = self.done();
            self.spoken.at(self.percent, done);
        }
        let scene = match &self.writing {
            Some(w) => Scene::written(w.written().clone()),
            None => Scene::river(),
        };
        self.river.draw_scene(&Stage::new(scene), &self.day, self.eye, self.t, &mut self.out);
        self.seen = (self.seen.1, hash(&self.out));
        &self.out
    }

    /// The processor time the river's helper thread used for the pictures drawn since this was last asked, seconds: the half of
    /// a picture's cost that the light's own thread clock does not see (#2010).
    pub fn helper_cpu(&self) -> f32 {
        self.river.helper_cpu()
    }

    /// The picture of the last frame, RGBA.
    pub fn picture(&self) -> &[u8] {
        &self.out
    }

    /// The last picture is the same as the one before it, to the pixel: with Reduce motion, a name that stands still. There is
    /// no need to send it to the screen again.
    pub fn same_as_before(&self) -> bool {
        self.seen.0 == self.seen.1
    }

    /// The share that is written now, 0 to 1.
    pub fn written(&self) -> f32 {
        self.pace.shown()
    }

    /// The name stands whole and the water is still: nothing moves any more.
    pub fn done(&self) -> bool {
        self.failed_for.is_none() && self.percent >= 100 && self.pace.shown() >= 1.0
    }

    /// The name is whole and nothing moves: the last grain is in its place, the swell is over and the dust has sunk. With no
    /// name to write, when the pace has got to the end. The Installed screen waits for this.
    pub fn whole(&self) -> bool {
        match &self.writing {
            Some(w) => w.whole(),
            None => self.done(),
        }
    }

    /// How much of "Welcome. Your computer is ready." is shown, 0 to 1: it comes in with the swell.
    pub fn welcome(&self) -> f32 {
        match &self.writing {
            Some(w) => w.settled(),
            None => self.done() as i32 as f32,
        }
    }

    /// How much of the first line is shown: 1, except that "Welcome." comes in with the swell.
    pub fn title_opacity(&self) -> f32 {
        if self.done() {
            self.welcome()
        } else {
            1.0
        }
    }

    /// The error's way back to dust is over.
    pub fn dust(&self) -> bool {
        self.failed_for.is_some_and(|s| s >= DUST)
    }

    /// The first line under the light.
    pub fn title(&self) -> &'static str {
        if self.done() {
            pace::WELCOME
        } else {
            pace::TITLE
        }
    }

    /// The second: the percentage, what is happening and the time left; empty at the end.
    /// What follows the percentage in [`Light::line`]: what is happening and the time left; empty at the end. The screen puts it
    /// after the installer's own number.
    pub fn tail(&self) -> String {
        if self.done() {
            String::new()
        } else {
            pace::tail(self.percent, self.left.shown())
        }
    }

    pub fn line(&self) -> String {
        if self.done() {
            String::new()
        } else {
            pace::line(self.percent, self.left.shown())
        }
    }

    /// What a screen reader is told: the same text for a tenth of the way.
    pub fn spoken(&self) -> &str {
        self.spoken.text()
    }
}

#[cfg(test)]
mod tests;
