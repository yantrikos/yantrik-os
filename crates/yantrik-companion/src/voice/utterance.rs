//! Energy detection for a single push-to-talk press. Nothing survives the turn.
use super::{compute_rms, SimpleVAD, VADEvent};

// 100 ms frames. Look back for an immediate first word if the first quiet
// interval comes after it. Settle after at most a second, then track slowly.
const START_FRAMES: usize = 3;
const LOOKBACK: usize = 10;
// C920 room 0.020–0.029 RMS. At 0.025 this gives 0.0625, below even
// the 0.073 voiced frame near the end of the recorded Notes request.
const NOISE_MULTIPLE: f32 = 2.5;

pub struct Utterance {
    vad: SimpleVAD,
    minimum: f32,
    floor: f32,
    calibration: Option<Vec<(f32, Vec<f32>)>>,
    samples: Vec<f32>,
}

impl Utterance {
    pub fn new(threshold: f32, silence_ms: u64) -> Self {
        Self {
            vad: SimpleVAD::new(threshold, silence_ms, 100, 300),
            minimum: threshold,
            floor: 0.0,
            calibration: Some(Vec::with_capacity(LOOKBACK)),
            samples: Vec::new(),
        }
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

    fn classify(&mut self, rms: f32, chunk: &[f32]) -> VADEvent {
        let event = self.vad.process_rms(rms);
        if self.vad.is_in_speech() || event == VADEvent::EndOfSpeech {
            self.samples.extend_from_slice(chunk);
        }
        event
    }

    pub fn push(&mut self, chunk: &[f32]) -> VADEvent {
        let rms = compute_rms(chunk);
        // A stream can start with zero-filled buffers. Measuring those as
        // the room would put the threshold back below a steady fan.
        if rms == 0.0 && self.calibration.as_ref().is_some_and(Vec::is_empty) {
            return VADEvent::Silence;
        }
        let Some(mut pending) = self.calibration.take() else {
            let event = self.classify(rms, chunk);
            // Follow slow changes in the room, never learn the speaker's level.
            if event == VADEvent::Silence {
                self.set_floor(self.floor + (rms - self.floor) * 0.05);
            }
            return event;
        };

        self.set_floor(if pending.is_empty() {
            rms
        } else {
            self.floor.min(rms)
        });
        pending.push((rms, chunk.to_vec()));
        if pending.len() < START_FRAMES
            || (pending.len() < LOOKBACK
                && pending.iter().all(|(level, _)| *level <= self.threshold()))
        {
            self.calibration = Some(pending);
            return VADEvent::Silence;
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

    pub fn into_samples(self) -> Vec<f32> {
        self.samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
