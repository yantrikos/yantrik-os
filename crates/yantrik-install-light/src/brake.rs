//! The brake (#1989, round 4): the light is never in the way of the install. After a picture it rests at least three times as long
//! as the picture took, so it never takes more than a quarter of a core; and a machine that cannot draw a picture in a quarter of
//! a second gets the plain progress. Pure: the times are passed in, so that tests have a clock of their own.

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

    /// A picture was begun at `started` and done at `ended`, seconds.
    pub fn after(&mut self, started: f32, ended: f32) -> Verdict {
        let took = ended - started;
        let took = if took.is_finite() && took > 0.0 { took } else { 0.0 };
        if took > SLOW {
            self.slow += 1;
        } else {
            self.slow = 0;
        }
        self.gave_up |= self.slow >= SLOW_IN_A_ROW;
        Verdict { rest: took * REST_TIMES, give_up: self.gave_up }
    }
}

/// How long to wait after a picture that took `took` for the next, when they are `every` seconds apart: the usual beat, or the
/// rest if that is longer.
pub fn pause(took: f32, every: f32) -> f32 {
    (every - took).max(took * REST_TIMES).max(0.0)
}

#[cfg(test)]
mod tests;
