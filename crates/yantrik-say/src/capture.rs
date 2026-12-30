//! What reaches the speech engine from one listening (#1945, round 3): the sound itself, and what is known of the
//! quiet before the first word. The shell's detector (`Utterance`) only *judges* frames; this decides what is kept.
//!
//! **A held press gives the engine everything** from the microphone's opening to the end: the detector cuts
//! nothing, so a soft "Don't" below its threshold, or a word said while the device still gives zeros, is heard by
//! the engine and not lost with `whole` true. A tap keeps what it always kept, with at least [`PREROLL_FRAMES`]
//! frames of the sound before the first speech.
//!
//! Digital zeros are not quiet: they say nothing about the room, so they never count towards the quiet before
//! the first word.

use crate::heard::FRAME_MS;
use zeroize::{Zeroizing, Zeroize};

/// A tap keeps at least this many frames (300 ms) of the sound before the first speech.
pub const PREROLL_FRAMES: usize = 3;

/// A sentence is over when this many frames (200 ms) at the end were quiet.
pub const END_QUIET_FRAMES: usize = 2;

/// What is kept of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Every frame from the microphone's opening: a held press.
    All,
    /// Frames in speech, with [`PREROLL_FRAMES`] before it: a tap.
    Speech,
    /// Only frames in speech, nothing before it (how it was before round 3; for tests of the detector).
    SpeechOnly,
}

/// What the detector made of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged {
    /// The frame is speech.
    pub speech: bool,
    /// The detector is inside speech (or the frame ended it): a tap keeps the frame.
    pub in_speech: bool,
}

#[derive(Debug)]
pub struct Capture {
    keep: Keep,
    samples: Vec<f32>,
    preroll: std::collections::VecDeque<Zeroizing<Vec<f32>>>,
    kept_last: bool,
    quiet: usize,
    first_speech: Option<usize>,
    /// Judged frames since the last one with speech; `None` before any speech.
    since_speech: Option<usize>,
}

impl Capture {
    pub fn new(keep: Keep) -> Self {
        Self { keep, samples: Vec::new(), preroll: Default::default(), kept_last: false, quiet: 0, first_speech: None, since_speech: None }
    }

    /// Reserve before the first frame so growing the buffer never frees old speech.
    pub fn reserve_turn(&mut self, samples: usize) {
        self.samples.reserve_exact(samples);
    }

    /// A frame as the microphone gave it, once, whatever the detector does with it (calibration, replay, zeros).
    pub fn heard(&mut self, chunk: &[f32]) {
        if self.keep == Keep::All {
            self.samples.extend_from_slice(chunk);
        }
    }

    /// A frame of digital zeros the detector did not judge: it tells nothing about the room.
    pub fn zeros(&mut self, chunk: &[f32]) {
        self.remember(chunk);
    }

    /// A frame the detector judged (each exactly once, a replayed one included). `rms` is the frame's level.
    pub fn judged(&mut self, chunk: &[f32], rms: f32, j: Judged) {
        if self.first_speech.is_none() {
            if j.speech {
                self.first_speech = Some(self.quiet);
            } else if rms > 0.0 {
                self.quiet += 1;
            }
        }
        self.since_speech = if j.speech { Some(0) } else { self.since_speech.map(|n| n + 1) };
        if self.keep == Keep::All {
            return;
        }
        if j.in_speech {
            if !self.kept_last {
                for before in self.preroll.drain(..) {
                    self.samples.extend_from_slice(&before);
                }
            }
            self.samples.extend_from_slice(chunk);
            self.kept_last = true;
        } else {
            self.kept_last = false;
            self.remember(chunk);
        }
    }

    fn remember(&mut self, chunk: &[f32]) {
        let n = if self.keep == Keep::Speech { PREROLL_FRAMES } else { 0 };
        if n > 0 {
            self.preroll.push_back(Zeroizing::new(chunk.to_vec()));
            while self.preroll.len() > n {
                self.preroll.pop_front();
            }
        }
    }

    /// Frames of real quiet (not zeros) before the first speech; `None` when there has been no speech.
    pub fn quiet_frames_before_speech(&self) -> Option<usize> {
        self.first_speech
    }

    /// Milliseconds of that quiet.
    pub fn quiet_before_ms(&self) -> Option<u32> {
        self.first_speech.map(|f| (f as u32).saturating_mul(FRAME_MS))
    }

    /// Speech in the last [`END_QUIET_FRAMES`] judged: the sentence may still be going when the listening stops. One
    /// frame is not enough, it can fall between two words.
    pub fn speech_at_end(&self) -> bool {
        self.since_speech.is_some_and(|n| n < END_QUIET_FRAMES)
    }

    pub fn into_samples(mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.samples.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_turn_keeps_the_same_allocation() {
        for keep in [Keep::All, Keep::Speech] {
            let mut c = Capture::new(keep);
            c.reserve_turn(30 * 16_000);
            let capacity = c.samples.capacity();
            let address = c.samples.as_ptr();
            assert!(capacity >= 480_000);
            for _ in 0..300 {
                let frame = [0.12; 1600];
                c.heard(&frame);
                c.judged(&frame, 0.12, SPEECH);
                assert_eq!((c.samples.as_ptr(), c.samples.capacity()), (address, capacity));
            }
            assert_eq!(c.samples.len(), 480_000);
        }
    }

    const SPEECH: Judged = Judged { speech: true, in_speech: true };
    const QUIET: Judged = Judged { speech: false, in_speech: false };
    const PAUSE: Judged = Judged { speech: false, in_speech: true };

    fn feed(c: &mut Capture, level: f32, j: Judged) {
        let chunk = [level; 4];
        c.heard(&chunk);
        if level == 0.0 && !j.speech {
            c.zeros(&chunk);
        } else {
            c.judged(&chunk, level, j);
        }
    }

    /// The detector cuts nothing from a held press: a soft "Don't" it takes for quiet, a pause, softer words.
    #[test]
    fn a_held_press_gives_the_engine_every_frame() {
        let mut c = Capture::new(Keep::All);
        let plan = [(0.0, QUIET), (0.025, QUIET), (0.055, QUIET), (0.12, SPEECH), (0.025, PAUSE), (0.05, QUIET), (0.12, SPEECH), (0.0, QUIET)];
        for (level, j) in plan {
            feed(&mut c, level, j);
        }
        let samples = c.into_samples();
        assert_eq!(samples.len(), plan.len() * 4, "all of it, the zeros and the soft word too");
        assert_eq!(&samples[8..12], &[0.055; 4], "the soft word the detector took for quiet");
    }

    #[test]
    fn a_tap_keeps_speech_and_at_least_300_ms_before_it() {
        let mut c = Capture::new(Keep::Speech);
        for _ in 0..5 {
            feed(&mut c, 0.025, QUIET);
        }
        feed(&mut c, 0.12, SPEECH);
        assert_eq!(c.into_samples().len(), (PREROLL_FRAMES + 1) * 4);
    }

    #[test]
    fn a_tap_with_less_quiet_than_that_keeps_what_there_is_and_zeros_come_first() {
        let mut c = Capture::new(Keep::Speech);
        feed(&mut c, 0.0, QUIET);
        feed(&mut c, 0.025, QUIET);
        feed(&mut c, 0.12, SPEECH);
        assert_eq!(c.into_samples().len(), 3 * 4);
    }

    #[test]
    fn a_tap_keeps_a_pause_inside_speech_but_not_quiet_after_it_ends() {
        let mut c = Capture::new(Keep::Speech);
        feed(&mut c, 0.12, SPEECH);
        feed(&mut c, 0.025, PAUSE);
        feed(&mut c, 0.12, SPEECH);
        feed(&mut c, 0.025, QUIET);
        assert_eq!(c.into_samples().len(), 3 * 4 + 4 /* the preroll of the last quiet frame is not kept */ - 4);
    }

    #[test]
    fn digital_zeros_are_not_quiet() {
        for keep in [Keep::All, Keep::Speech] {
            let mut c = Capture::new(keep);
            for _ in 0..5 {
                feed(&mut c, 0.0, QUIET);
            }
            feed(&mut c, 0.025, QUIET);
            feed(&mut c, 0.12, SPEECH);
            assert_eq!(c.quiet_before_ms(), Some(100), "one frame of room, five of zeros");
        }
    }

    #[test]
    fn a_dropout_inside_the_quiet_is_not_quiet_either() {
        let mut c = Capture::new(Keep::All);
        for level in [0.025, 0.0, 0.025, 0.0] {
            feed(&mut c, level, QUIET);
        }
        feed(&mut c, 0.12, SPEECH);
        assert_eq!(c.quiet_before_ms(), Some(200));
    }

    #[test]
    fn no_speech_has_no_quiet_before_it() {
        let mut c = Capture::new(Keep::All);
        for _ in 0..30 {
            feed(&mut c, 0.025, QUIET);
        }
        assert_eq!(c.quiet_before_ms(), None);
        assert!(!c.speech_at_end());
    }

    #[test]
    fn speech_at_the_end_is_speech_in_the_last_200_ms() {
        let mut c = Capture::new(Keep::All);
        feed(&mut c, 0.12, SPEECH);
        feed(&mut c, 0.025, PAUSE);
        assert!(c.speech_at_end(), "one quiet frame can be the gap between two words");
        feed(&mut c, 0.025, PAUSE);
        assert!(!c.speech_at_end());
        feed(&mut c, 0.12, SPEECH);
        assert!(c.speech_at_end());
    }

    #[test]
    fn a_replayed_frame_is_kept_once() {
        let mut c = Capture::new(Keep::All);
        let chunk = [0.1; 4];
        c.heard(&chunk);
        c.judged(&chunk, 0.1, SPEECH);
        assert_eq!(c.into_samples().len(), 4);
    }
}
