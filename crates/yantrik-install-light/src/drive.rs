//! The light's thread, as a loop that decides everything (#1989, round 5): what to draw, what to send, how long to rest, when
//! to stop. The shell owns only what is not a decision: the clocks, the sleep, the screen and the flags, which it gives as an
//! [`Env`]; the tests give it clocks of their own, so that a busy machine can be played in a moment.
//!
//! One picture: it is drawn, sent (with the picture only when it is not the same as the last, with Reduce motion a name that
//! stands still sends none), the screen is waited for until it says it has painted it and how long that took, and then the
//! thread rests three times as long as the light's own processor time (its helper's too) and the screen's together
//! ([`crate::brake`]). A picture is handed over only when the last one has been taken, however long that is (#2010).

use crate::brake::{beat, worked, Brake};
use crate::{Light, FRAMES_A_SECOND};

/// What the shell lends the loop. Times are seconds.
pub trait Env {
    /// The wall's clock, from the light's beginning; never goes back.
    fn wall(&self) -> f32;
    /// The processor time of this thread (`CLOCK_THREAD_CPUTIME_ID`).
    fn cpu(&self) -> f32;
    fn sleep(&mut self, secs: f32);
    /// The light is over for this install, or an older light than the newest.
    fn stop(&self) -> bool;
    fn percent(&self) -> i32;
    fn failed(&self) -> bool;
    /// A picture was sent and the screen has not painted it yet.
    fn pending(&mut self) -> bool;
    /// Hand a picture to the screen; `false` when there is no screen to take it any more.
    fn show(&mut self, shot: &Shot) -> bool;
    /// How long the UI thread took to put the last picture on the screen, once: `None` when it cannot be told.
    fn paint(&mut self) -> Option<f32>;
    /// The thread rests until `until` (wall): a rest is not a dead light.
    fn resting(&mut self, until: f32);
}

/// What the screen says besides the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub tail: String,
    pub spoken: String,
    pub whole: bool,
    pub done: bool,
    pub opacity: f32,
}

pub struct Shot<'a> {
    /// RGBA, `None` when it is the picture the screen has.
    pub pixels: Option<&'a [u8]>,
    pub words: Words,
    pub failed: bool,
    /// The last one: the name is whole, or the light is back to dust.
    pub finished: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The light was told to stop.
    Told,
    /// The name is whole: its last picture stands.
    Whole,
    /// There is no screen to take a picture.
    Gone,
    /// Ten slow pictures in a row.
    GaveUp,
    /// No name could be written, not even the first word: the plain progress, with no light at all.
    NoName,
}

/// Draws and sends pictures until something ends the light.
pub fn drive(light: &mut Light, env: &mut impl Env) -> End {
    if !light.has_name() {
        return End::NoName;
    }
    let every = 1.0 / FRAMES_A_SECOND;
    let (mut brake, mut sent, mut last) = (Brake::new(), None::<Words>, env.wall());
    loop {
        if env.stop() {
            return End::Told;
        }
        if env.pending() {
            env.sleep(0.02);
            continue;
        }
        let (began, cpu) = (env.wall(), env.cpu());
        let dt = (began - last).max(0.0);
        last = began;
        let failed = env.failed();
        let pixels = light.frame(dt, env.percent(), failed).len();
        debug_assert!(pixels > 0);
        // The river's helper thread drew half of it: its processor time is none of this thread's clock, and a part of the cost.
        let helper = light.helper_cpu();
        let same = light.same_as_before() && sent.is_some();
        let words = Words { tail: light.tail(), spoken: light.spoken().to_string(), whole: light.whole(), done: light.done(), opacity: light.title_opacity() };
        // The name is whole (the Installed screen waits for that) or the light is back to dust.
        let finished = light.whole() || light.dust();
        let send = !(same && sent.as_ref() == Some(&words) && !finished);
        let mut paint = 0.0;
        if send {
            let shot = Shot { pixels: (!same).then(|| light.picture()), words: words.clone(), failed, finished };
            if !env.show(&shot) {
                return End::Gone;
            }
            sent = Some(words);
            if finished {
                return End::Whole;
            }
        }
        let worked = worked(env.cpu() - cpu, helper);
        if send {
            // The screen's side of the cost is known when it has painted: until then the light is alive, not slow.
            while env.pending() {
                if env.stop() {
                    return End::Told;
                }
                env.sleep(0.005);
            }
            paint = env.paint().unwrap_or(0.0);
        }
        let verdict = brake.after_with(0.0, worked, paint);
        if verdict.give_up {
            return End::GaveUp;
        }
        let rest = beat(env.wall() - began, every, verdict.rest);
        env.resting(env.wall() + rest);
        env.sleep(rest);
    }
}

#[cfg(test)]
mod tests;
