//! Energy detection for a single push-to-talk press. Nothing survives the turn.
use std::collections::VecDeque;
use zeroize::Zeroizing;
use super::{compute_rms, SimpleVAD, VADEvent};
use yantrik_say::capture::{Capture, Judged, Keep};

// 100 ms frames. Look back for an immediate first word if the first quiet
// interval comes after it. Settle after at most a second, then track slowly.
const START_FRAMES: usize = 3;
const LOOKBACK: usize = 10;
// C920 room 0.020–0.029 RMS. At 0.025 this gives 0.0625, below even
// the 0.073 voiced frame near the end of the recorded Notes request.
const NOISE_MULTIPLE: f32 = 2.5;
// Between the C920 room maximum (0.029) and the quietest 100 ms of
// the Notes recording's first second of speech (0.0498).
const LOUD_START: f32 = 0.04;
const CAP_MARGIN: f32 = 1.5;
// Where the first frames are not steady the guess at the room is never above this (a threshold of 0.04, over every room measured). People begin to speak as the microphone
// opens, and then the quietest of the first frames is their voice: taken for the room, the rest of the sentence counted as silence. Of 50
// recordings that begin with the first word, at three loudnesses, 91 of 150 were cut off in a quiet room, and 16 with these four constants.
const MOST_AT_FIRST: f32 = LOUD_START / NOISE_MULTIPLE;
// Quieter than the floor: it follows at once, by no more than this a frame (one frame of a broken sound must not end it).
const DOWN: f32 = 0.7;
// Louder than the floor: followed slowly, and only what is near it. A soft word is not the room.
const NEAR: f32 = 1.5;
// The silence that ends a sentence is flat. With this many frames over the threshold of its own quietest ones it is soft speech.
const NOT_FLAT: usize = 3;

pub struct Utterance {
    vad: SimpleVAD,
    minimum: f32,
    floor: f32,
    quietest: f32,
    clear_peak: f32,
    calibration: Option<Vec<(f32, Zeroizing<Vec<f32>>)>>,
    // What reaches the engine, and the quiet before the first word (#1945, round 3). The detector only judges.
    capture: Capture,
    // The levels of as many frames as an ending silence holds.
    last: VecDeque<f32>,
    ending: usize,
}

impl Utterance {
    /// What was kept before round 3: only the frames in speech.
    pub fn new(threshold: f32, silence_ms: u64) -> Self {
        Self::keeping(threshold, silence_ms, Keep::SpeechOnly)
    }

    /// `Keep::All` for a held press (the engine hears everything from the microphone's opening); `Keep::Speech`
    /// for a tap (speech, with at least 300 ms before it).
    pub fn keeping(threshold: f32, silence_ms: u64, keep: Keep) -> Self {
        Self {
            vad: SimpleVAD::new(threshold, silence_ms, 100, 300),
            minimum: threshold,
            floor: 0.0,
            quietest: f32::INFINITY,
            clear_peak: 0.0,
            calibration: Some(Vec::with_capacity(LOOKBACK)),
            capture: Capture::new(keep),
            last: VecDeque::new(),
            ending: (silence_ms / 100).max(1) as usize,
        }
    }

    pub fn reserve_turn(&mut self, rate: u32) {
        self.capture.reserve_turn(super::mic_gate::turn_samples(rate as usize));
    }

    pub fn noise_floor(&self) -> f32 {
        self.floor
    }

    pub fn threshold(&self) -> f32 {
        self.vad.threshold
    }

    fn set_floor(&mut self, floor: f32) {
        self.floor = floor;
        self.vad.threshold = self.minimum.max(floor * NOISE_MULTIPLE);
    }

    /// Milliseconds of real quiet (not digital zeros) between the microphone's opening and the first word; `None`
    /// when no speech was heard.
    pub fn quiet_before_ms(&self) -> Option<u32> {
        self.capture.quiet_before_ms()
    }

    /// Speech in the last 200 ms: the sentence may still be going.
    pub fn speech_at_end(&self) -> bool {
        self.capture.speech_at_end()
    }

    fn classify(&mut self, rms: f32, chunk: &[f32]) -> VADEvent {
        let mut event = self.vad.process_rms(rms);
        if self.last.len() == self.ending {
            self.last.pop_front();
        }
        self.last.push_back(rms);
        if event == VADEvent::EndOfSpeech && self.spoke_softly() {
            event = VADEvent::Silence;
        }
        // Compare with the threshold used for this frame, including replay.
        if event == VADEvent::Speech && rms > CAP_MARGIN * self.threshold() {
            self.clear_peak = self.clear_peak.max(rms);
        }
        let in_speech = self.vad.is_in_speech() || event == VADEvent::EndOfSpeech;
        self.capture.judged(chunk, rms, Judged { speech: event == VADEvent::Speech, in_speech });
        event
    }

    /// The silence that would end the sentence goes up and down as speech does: then it is some, and the room is as its quietest frames (the
    /// second of them: one can be a broken sound).
    fn spoke_softly(&mut self) -> bool {
        let mut levels: Vec<f32> = self.last.iter().copied().filter(|level| *level > 0.0).collect();
        levels.sort_by(f32::total_cmp);
        let Some(room) = levels.get(1).copied() else { return false };
        let over = self.minimum.max(room * NOISE_MULTIPLE);
        if self.last.iter().filter(|level| **level > over).count() < NOT_FLAT {
            return false;
        }
        self.set_floor(room);
        self.vad.go_on(self.last.iter().rev().take_while(|level| **level <= over).count());
        true
    }

    pub fn push(&mut self, chunk: &[f32]) -> VADEvent {
        let rms = compute_rms(chunk);
        self.capture.heard(chunk);
        // Digital zeros give no information about the room. After onset
        // they still count towards elapsed silence, including during replay.
        if rms == 0.0 && self.calibration.as_ref().is_some_and(Vec::is_empty) {
            self.capture.zeros(chunk);
            return VADEvent::Silence;
        }
        if rms > 0.0 {
            self.quietest = self.quietest.min(rms);
        }
        let Some(mut pending) = self.calibration.take() else {
            let event = self.classify(rms, chunk);
            // Follow slow changes in the room, never learn the speaker's level.
            if rms > 0.0 && rms < self.floor {
                self.set_floor(rms.max(self.floor * DOWN));
            } else if event == VADEvent::Silence && rms > 0.0 && rms <= self.floor * NEAR {
                self.set_floor(self.floor + (rms - self.floor) * 0.05);
            }
            return event;
        };

        self.set_floor(self.quietest);
        pending.push((rms, Zeroizing::new(chunk.to_vec())));
        if pending.len() < START_FRAMES
            || (pending.len() < LOOKBACK
                && (self.quietest >= LOUD_START
                    || pending.iter().all(|(level, _)| *level <= self.threshold())))
        {
            self.calibration = Some(pending);
            return VADEvent::Silence;
        }

        // A steady first second is the room, as measured. Otherwise these frames can be entirely speech: use a
        // provisional threshold above the room until quiet frames can update it.
        if self.quietest >= LOUD_START || pending.iter().any(|(level, _)| *level > self.threshold()) {
            self.set_floor(self.quietest.min(MOST_AT_FIRST));
        }

        // Replay calibration through the same detector, including any speech
        // at the very start of the press. Count each frame exactly once.
        let mut event = VADEvent::Silence;
        for (level, frame) in pending {
            event = self.classify(level, &frame);
            if event == VADEvent::EndOfSpeech {
                break;
            }
        }
        event
    }

    /// Without a speech end, require both a clear frame and real contrast.
    /// A flat loud input can clear the provisional threshold for all 30 s.
    pub fn has_clear_speech(&self) -> bool {
        self.clear_peak > CAP_MARGIN * self.quietest
    }

    pub fn into_samples(self) -> Vec<f32> {
        self.capture.into_samples()
    }
}

#[cfg(test)]
mod tests {
    /// The level of each 100 ms of "Remember that my neighbour Nora has the spare key", measured in the file that was played to the test machine on
    /// 1 January as the microphone opened. At 0.65 of it, its loudness there, the sentence was cut off in the nineteenth frame.
    const AT_ONCE: [f32; 24] = [
        0.058, 0.17, 0.163, 0.095, 0.114, 0.072, 0.075, 0.078, 0.077, 0.084, 0.066, 0.083, 0.061, 0.04, 0.018, 0.001, 0.062, 0.062, 0.065, 0.049, 0.06, 0.018,
        0.03, 0.015,
    ];

    fn ends_at(levels: &[f32], room: f32) -> Option<usize> {
        let mut u = Utterance::keeping(0.01, 800, Keep::All);
        levels.iter().copied().chain(std::iter::repeat_n(room, 40)).position(|level| u.push(&[level; 8]) == VADEvent::EndOfSpeech)
    }

    #[test]
    fn a_sentence_begun_as_the_microphone_opens_is_heard_to_its_end() {
        for room in [0.0004, 0.003] {
            for loud in [0.5, 0.65, 1.0, 1.6] {
                let said: Vec<f32> = AT_ONCE.iter().map(|level| level * loud).collect();
                let end = ends_at(&said, room).expect("the silence after it ends it");
                assert!((28..=31).contains(&end), "room {room}, loudness {loud}: ended at frame {end} of 24 and the silence");
            }
        }
    }

    #[test]
    fn a_soft_half_is_not_the_silence_that_ends_a_sentence() {
        let mut said = vec![0.12; 6];
        said.extend([0.034, 0.012, 0.036, 0.011, 0.034, 0.038, 0.01, 0.036, 0.034, 0.012, 0.035, 0.03]);
        let end = ends_at(&said, 0.0005).expect("it ends");
        assert!(end >= said.len() + 6, "ended at {end}, in the middle of the soft half");
    }

    #[test]
    fn one_frame_of_a_broken_sound_does_not_keep_a_noisy_room_open() {
        let mut said = vec![0.022; 6];
        said.extend([0.15; 8]);
        said.extend([0.022, 0.0001, 0.022, 0.022, 0.024, 0.022]);
        assert!(ends_at(&said, 0.022).is_some_and(|end| end < said.len() + 12));
    }

    use super::*;

    /// How much quiet came before the first word is read from the detector's own frames, replay included.
    #[test]
    fn the_first_word_is_found_at_its_frame_whatever_the_calibration_did() {
        for quiet in [0usize, 1, 2, 3, 5, 9, 10, 12, 20] {
            let mut u = Utterance::new(0.01, 800);
            assert_eq!(u.quiet_before_ms(), None);
            for _ in 0..quiet {
                u.push(&[0.025; 8]);
            }
            assert_eq!(u.quiet_before_ms(), None, "{quiet}: quiet is not speech");
            for _ in 0..15 {
                u.push(&[0.12; 8]);
            }
            assert_eq!(u.quiet_before_ms(), Some(quiet as u32 * 100), "{quiet} frames of quiet, then speech");
        }
    }

    #[test]
    fn a_word_in_the_first_frame_is_in_the_first_frame_even_when_it_is_loud() {
        let mut u = Utterance::new(0.01, 800);
        for _ in 0..12 {
            u.push(&[0.12; 8]);
        }
        assert_eq!(u.quiet_before_ms(), Some(0));
    }

    #[test]
    fn digital_zeros_before_any_sound_are_not_quiet() {
        let mut u = Utterance::new(0.01, 800);
        for _ in 0..3 {
            u.push(&[0.0; 8]);
        }
        for _ in 0..2 {
            u.push(&[0.025; 8]);
        }
        for _ in 0..15 {
            u.push(&[0.12; 8]);
        }
        assert_eq!(u.quiet_before_ms(), Some(200), "two frames of room; the zeros say nothing about it");
    }

    #[test]
    fn a_press_with_no_speech_has_no_first_word() {
        let mut u = Utterance::new(0.01, 800);
        for _ in 0..100 {
            u.push(&[0.025; 8]);
        }
        assert_eq!(u.quiet_before_ms(), None);
    }

    #[test]
    fn a_dropout_at_any_calibration_position_does_not_make_the_room_speech() {
        for zero_at in 1..=10 {
            let mut u = Utterance::new(0.01, 800);
            for frame in 1..=300 {
                let level = if frame == zero_at { 0.0 } else { 0.025 };
                assert_eq!(u.push(&[level; 8]), VADEvent::Silence, "zero at {zero_at}");
            }
            assert!((u.noise_floor() - 0.025).abs() < 0.00001);
            assert!(u.into_samples().is_empty());
        }
    }

    #[test]
    fn continuous_speech_from_frame_zero_keeps_all_twelve_frames() {
        for room in [0.0, 0.025] {
            let mut u = Utterance::new(0.01, 800);
            for _ in 0..12 {
                u.push(&[0.12; 8]);
            }
            for _ in 0..7 {
                assert_eq!(u.push(&[room; 8]), VADEvent::Silence);
            }
            assert_eq!(u.push(&[room; 8]), VADEvent::EndOfSpeech);
            let samples = u.into_samples();
            assert_eq!(samples.len(), 20 * 8);
            assert_eq!(&samples[..12 * 8], &[0.12; 12 * 8]);
        }
    }

    #[test]
    fn a_loud_start_cannot_lower_the_configured_minimum() {
        let mut u = Utterance::new(0.15, 800);
        for _ in 0..12 {
            assert_eq!(u.push(&[0.12; 8]), VADEvent::Silence);
        }
        assert_eq!(u.threshold(), 0.15);
        assert!(!u.has_clear_speech());
    }

    #[test]
    fn a_quiet_interval_after_the_first_word_recovers_the_onset() {
        let mut u = Utterance::new(0.01, 800);
        for _ in 0..5 {
            u.push(&[0.12; 8]);
        }
        for _ in 0..7 {
            assert_ne!(u.push(&[0.025; 8]), VADEvent::EndOfSpeech);
        }
        assert_eq!(u.push(&[0.025; 8]), VADEvent::EndOfSpeech);
        let audio = u.into_samples();
        assert_eq!(audio.len(), 13 * 8);
        assert_eq!(&audio[..40], &[0.12; 40]);
    }

    #[test]
    fn room_drift_is_followed_but_the_speaker_does_not_raise_the_floor() {
        let mut u = Utterance::new(0.01, 800);
        for i in 0..200 {
            let level = 0.020 + 0.009 * i as f32 / 199.0;
            assert_eq!(u.push(&[level; 8]), VADEvent::Silence);
        }
        let floor = u.noise_floor();
        assert!((0.026..0.029).contains(&floor));
        for _ in 0..20 {
            assert_eq!(u.push(&[0.12; 8]), VADEvent::Speech);
        }
        assert_eq!(u.noise_floor(), floor);
    }

    #[test]
    fn every_press_starts_fresh_and_respects_the_configured_minimum() {
        for (room, minimum, expected) in [
            (0.025, 0.01, 0.0625),
            (0.001, 0.01, 0.01),
            (0.025, 0.09, 0.09),
        ] {
            let mut u = Utterance::new(minimum, 800);
            for _ in 0..3 {
                u.push(&[room; 8]);
            }
            assert!((u.threshold() - expected).abs() < 0.00001);
            assert!(u.into_samples().is_empty());
        }
    }

    #[test]
    fn silent_startup_buffers_are_not_a_measurement_of_the_room() {
        let mut u = Utterance::new(0.01, 800);
        for _ in 0..12 {
            u.push(&[0.0; 8]);
        }
        for _ in 0..30 {
            assert_eq!(u.push(&[0.025; 8]), VADEvent::Silence);
        }
        assert!((u.threshold() - 0.0625).abs() < 0.00001);
        assert!(u.into_samples().is_empty());
    }

    #[test]
    fn a_single_dropout_does_not_turn_the_room_into_speech() {
        let mut u = Utterance::new(0.01, 800);
        for i in 0..50 {
            let level = if i == 17 { 0.0 } else { 0.025 };
            assert_eq!(u.push(&[level; 8]), VADEvent::Silence);
        }
        assert!(u.into_samples().is_empty());
    }

    /// A held press: the detector cuts nothing. A soft "Don't" (0.055 in a room of 0.025, under the 0.0625 threshold)
    /// and a word said while the device still gives zeros reach the engine.
    #[test]
    fn a_held_press_keeps_a_soft_word_and_the_zeros_and_a_softer_pause() {
        let mut u = Utterance::keeping(0.01, 800, Keep::All);
        let mut frames = vec![0.0f32; 2];
        frames.extend([0.025; 4]);
        frames.extend([0.055; 2]); // soft "Don't"
        frames.extend([0.12; 5]); // "lock my computer"
        frames.extend([0.025; 12]); // a pause
        frames.extend([0.07; 3]); // softer "at five"
        for level in &frames {
            u.push(&[*level; 8]);
        }
        assert_eq!(u.quiet_before_ms(), Some(400), "the soft word is the first one; the zeros count for nothing");
        let samples = u.into_samples();
        assert_eq!(samples.len(), frames.len() * 8, "all of it");
        assert_eq!(&samples[6 * 8..8 * 8], &[0.055; 16]);
    }

    /// A tap keeps at least 300 ms before the first speech.
    #[test]
    fn a_tap_keeps_three_frames_before_the_first_word() {
        let mut u = Utterance::keeping(0.01, 800, Keep::Speech);
        for _ in 0..8 {
            u.push(&[0.025; 8]);
        }
        for _ in 0..5 {
            u.push(&[0.12; 8]);
        }
        for _ in 0..8 {
            u.push(&[0.025; 8]);
        }
        let samples = u.into_samples();
        assert_eq!(samples.len(), (3 + 5 + 8) * 8, "three before, the speech, and the quiet that ended it");
    }

    #[test]
    fn speech_at_the_end_is_seen_in_the_last_two_frames() {
        let mut u = Utterance::keeping(0.01, 800, Keep::All);
        for _ in 0..4 {
            u.push(&[0.025; 8]);
        }
        for _ in 0..4 {
            u.push(&[0.12; 8]);
        }
        for _ in 0..2 {
            assert!(u.speech_at_end());
            u.push(&[0.025; 8]);
        }
        assert!(!u.speech_at_end());
    }
}
