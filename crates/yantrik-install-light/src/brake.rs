//! The brake (#1989, rounds 4 and 5): the light is never in the way of the install. After a picture it rests at least three times as
//! long as the picture took, the light's side and the screen's together (putting a picture on the screen costs the UI thread about
//! 54 ms, the light's own 14 to 20), so that it never takes more than a quarter of a core; and a machine that cannot draw a picture
//! in a quarter of a second gets the plain progress. A picture is measured by the thread's own processor time, not by the wall's:
//! on a busy machine at nice 19 one picture was 1.8 s of wall and 18 ms of work. Pure: the times are passed in, so that tests
//! have a clock of their own.

/// The thread draws at this nice: the install's work comes first, but the light is still run when every core is busy (at nice 10
/// it drew one picture in 1.5 s; at nice 5, four a second).
pub const NICE: i32 = 5;
/// The name is shaped at the normal priority: 0.1 s of work was 8 s on busy cores at nice 19, and no picture is on the screen
/// yet to be in anybody's way.
pub const SHAPING_NICE: i32 = 0;

/// The rest after a picture, as many times as the picture took.
pub const REST_TIMES: f32 = 3.0;
/// A picture that took longer than this is slow.
pub const SLOW: f32 = 0.25;
/// This many slow pictures in a row end the light.
pub const SLOW_IN_A_ROW: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    /// Seconds to rest before anything else is done for the light.
    pub rest: f32,
    /// Ten slow pictures in a row: no more pictures, for good.
    pub give_up: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Brake {
    slow: usize,
    gave_up: bool,
}

impl Brake {
    pub fn new() -> Brake {
        Brake::default()
    }

    /// A picture was begun at `started` and done at `ended`, seconds of the thread's own processor time.
    pub fn after(&mut self, started: f32, ended: f32) -> Verdict {
        self.after_with(started, ended, 0.0)
    }

    /// The same, and putting it on the screen took `paint` seconds of the UI thread: the rest is of both together. Only the
    /// light's own time says whether a picture was slow.
    pub fn after_with(&mut self, started: f32, ended: f32, paint: f32) -> Verdict {
        let paint = if paint.is_finite() && paint > 0.0 { paint } else { 0.0 };
        let took = ended - started;
        let took = if took.is_finite() && took > 0.0 { took } else { 0.0 };
        if took > SLOW {
            self.slow += 1;
        } else {
            self.slow = 0;
        }
        self.gave_up |= self.slow >= SLOW_IN_A_ROW;
        Verdict { rest: (took + paint) * REST_TIMES, give_up: self.gave_up }
    }
}

/// What a picture cost the light: its own thread's processor time and its helper's (the river draws half of each picture on a
/// thread of its own, which the first clock does not see), seconds. What makes no sense is no time.
pub fn worked(own: f32, helper: f32) -> f32 {
    let sane = |t: f32| if t.is_finite() && t > 0.0 { t } else { 0.0 };
    sane(own) + sane(helper)
}

/// How long to wait after a picture that took `took` seconds of the wall's time for the next, when they are `every` seconds
/// apart: the usual beat, or the `rest` of the verdict if that is longer.
pub fn beat(took: f32, every: f32, rest: f32) -> f32 {
    (every - took).max(rest).max(0.0)
}

/// [`beat`] for the light's side alone, as round 4 had it.
pub fn pause(took: f32, every: f32) -> f32 {
    beat(took, every, took * REST_TIMES)
}

#[cfg(test)]
mod tests;
