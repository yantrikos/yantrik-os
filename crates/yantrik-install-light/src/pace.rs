//! The pace of the install's light and the words under it: pure functions of the installer's own numbers (#1989).

/// The most the writing goes on in a second, as a part of the whole: a jump of the percentage becomes writing, not a leap.
pub const MOST_A_SECOND: f32 = 0.04;
/// The time left is not told before this much is done: before it is a guess.
pub const TELL_AFTER: f32 = 15.0;
/// When the estimate says there is more to wait than the countdown had, the shown time grows by at most this much for each
/// second that goes by: the countdown slows, and does not jump.
pub const MOST_GROWTH: f32 = 0.25;

/// When the install says it is done, whatever is left of the writing is brought to the end within this many seconds: the
/// person who is waiting to restart is not kept by the picture ("nobody's restart is held longer than 8 s": this, and the swell).
pub const FINISH_BY: f32 = 5.0;

pub const TITLE: &str = "Making this computer yours";
pub const WELCOME: &str = "Welcome. Your computer is ready.";

/// The share that is written, eased towards the installer's own at most [`MOST_A_SECOND`] (more only once the install is done,
/// to be at the end in [`FINISH_BY`]), and never ahead of it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pace {
    shown: f32,
    /// Seconds the installer has said it is done.
    full_for: f32,
}

impl Pace {
    pub fn new() -> Pace {
        Pace { shown: 0.0, full_for: 0.0 }
    }

    /// `target` is the installer's percentage as 0 to 1. A smaller one than the share shown is not followed backwards.
    pub fn step(&mut self, dt: f32, target: f32) -> f32 {
        let target = if target.is_finite() { target.clamp(0.0, 1.0) } else { 0.0 };
        let dt = dt.max(0.0);
        let mut rate = MOST_A_SECOND;
        if target >= 1.0 {
            // The install is done: the rest is written in what is left of [`FINISH_BY`], and never slower than usual.
            self.full_for += dt;
            rate = rate.max((1.0 - self.shown) / (FINISH_BY - self.full_for).max(dt).max(1e-3));
        }
        if target > self.shown {
            self.shown = (self.shown + rate * dt).min(target);
        }
        self.shown
    }

    pub fn shown(&self) -> f32 {
        self.shown
    }
}

/// What is happening, in plain words, from the installer's own percentage: the bands `wire/installer.rs` reports in.
pub fn phase(percent: i32) -> &'static str {
    match percent {
        i32::MIN..=17 => "preparing the disk",
        18..=54 => "copying the system",
        55..=72 => "setting up your account",
        73..=89 => "installing the bootloader",
        99 => "writing everything to the disk",
        _ => "finishing",
    }
}

/// A time left in words: nothing is promised closer than it can be told.
pub fn words_left(secs: f32) -> String {
    let s = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
    if s <= 15.0 {
        "a few seconds left".into()
    } else if s <= 45.0 {
        "about half a minute left".into()
    } else if s <= 90.0 {
        "about 1 minute left".into()
    } else {
        format!("about {} minutes left", (s / 60.0).round() as u32)
    }
}

/// The one line under the light: "38% · copying the system · about 1 minute left".
pub fn line(percent: i32, left: Option<f32>) -> String {
    format!("{}% · {}", percent.clamp(0, 100), tail(percent, left))
}

/// From here on no time is told: the steps after the copy take as long as they take, whatever the rate was, and "a few seconds
/// left" stood there for 40 s (26 Dec), and at 99 for as long as a slow disk writes.
const TELL_UNTIL: i32 = 55;

/// What follows the percentage in [`line`]: "copying the system · about 1 minute left".
pub fn tail(percent: i32, left: Option<f32>) -> String {
    let p = percent.clamp(0, 100);
    match left.filter(|_| p < TELL_UNTIL) {
        Some(s) => format!("{} · {}", phase(p), words_left(s)),
        None => phase(p).to_string(),
    }
}

/// The time left, told only after [`TELL_AFTER`] percent, by the rate so far, and never growing by more than it must.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Left {
    shown: Option<f32>,
}

impl Left {
    pub fn new() -> Left {
        Left { shown: None }
    }

    /// `dt` seconds have gone by since the last call; the install is at `percent` after `elapsed` seconds in all.
    pub fn update(&mut self, dt: f32, percent: f32, elapsed: f32) -> Option<f32> {
        if !(percent.is_finite() && elapsed.is_finite()) || percent < TELL_AFTER || elapsed <= 0.0 {
            return self.shown;
        }
        let estimate = elapsed * (100.0 - percent.min(100.0)) / percent;
        let counted = self.shown.map(|p| (p - dt.max(0.0)).max(0.0));
        self.shown = Some(match counted {
            None => estimate,
            Some(c) if estimate <= c => estimate,
            Some(c) => c + (estimate - c).min(MOST_GROWTH * dt.max(0.0)),
        });
        self.shown
    }

    pub fn shown(&self) -> Option<f32> {
        self.shown
    }
}

/// What a screen reader is told, and only each tenth of the way: the same text until the next tenth.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spoken {
    tenth: Option<i32>,
    text: String,
}

impl Spoken {
    pub fn new() -> Spoken {
        Spoken::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text for `percent`; it changes only when a new tenth is reached (and at the end).
    pub fn at(&mut self, percent: i32, done: bool) -> &str {
        let p = percent.clamp(0, 100);
        if done {
            if self.tenth != Some(11) {
                self.tenth = Some(11);
                self.text = WELCOME.to_string();
            }
        } else if self.tenth != Some(p / 10) && self.tenth != Some(11) {
            self.tenth = Some(p / 10);
            self.text = format!("{TITLE}. {}% done, {}", p / 10 * 10, phase(p));
        }
        &self.text
    }
}

#[cfg(test)]
mod tests;
