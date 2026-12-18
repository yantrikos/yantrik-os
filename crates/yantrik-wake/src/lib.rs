//! One fixed word, evaluated locally every 20 ms. No ASR, files or device APIs.
//! The rolling context consists of 48 log-mel frames and one 32 ms PCM frame.
//! Reproduction, licence and calibration in tools/voice-wake/.
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::sync::Arc;

const WEIGHTS: &[u8; 34404] = include_bytes!("yantrik.f32");
const BINS: [usize; 22] = [
    3, 5, 9, 12, 16, 21, 26, 32, 38, 45, 53, 62, 72, 83, 95, 109, 125, 142, 161, 183, 207, 234,
];
pub const RATE: u32 = 16000;
pub const HOP: usize = 320;
const FRAME: usize = 512;
const BANDS: usize = 20;
const STEPS: usize = 48;

/// Minimum score in three consecutive frames, in log odds. See calibration results.
pub const THRESHOLD: f32 = 6.0;

pub struct Detector {
    weights: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    window: [f32; FRAME],
    pcm: [f32; FRAME],
    pos: usize,
    history: [[f32; BANDS]; STEPS],
    energy: [f32; STEPS],
    previous: [f32; 2],
    source: u32,
    phase: u32,
    sum: f32,
    count: u32,
}

impl Detector {
    pub fn new(source: u32) -> Option<Self> {
        if !(RATE..=192000).contains(&source) {
            return None;
        }
        let fft = FftPlanner::new().plan_fft_forward(FRAME);
        Some(Self {
            weights: WEIGHTS
                .chunks_exact(4)
                .map(|w| f32::from_le_bytes(w.try_into().unwrap()))
                .collect(),
            scratch: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            fft,
            window: std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (FRAME - 1) as f32).cos()
            }),
            pcm: [0.; FRAME],
            pos: 0,
            history: [[-27.631; BANDS]; STEPS],
            energy: [0.; STEPS],
            previous: [f32::NEG_INFINITY; 2],
            source,
            phase: 0,
            sum: 0.,
            count: 0,
        })
    }

    /// Average the microphone samples in each 16 kHz interval. Retain fractional
    /// phase across device callbacks, including at 44.1 kHz.
    pub fn sample(&mut self, x: f32) -> Option<f32> {
        self.sum += if x.is_finite() { x.clamp(-1., 1.) } else { 0. };
        self.count += 1;
        self.phase += RATE;
        if self.phase < self.source {
            return None;
        }
        self.phase -= self.source;
        self.pcm[self.pos] = self.sum / self.count as f32;
        self.sum = 0.;
        self.count = 0;
        self.pos += 1;
        if self.pos < FRAME {
            return None;
        }
        let score = self.frame();
        // A request starts after a gap. Reject isolated high logits in the
        // middle of uninterrupted speech. Look for 140 ms at least 18 dB
        // below the loudest 20 ms of the word, before the last 300 ms.
        self.energy.rotate_left(1);
        self.energy[STEPS - 1] = self.pcm[FRAME - HOP..].iter().map(|s| s * s).sum();
        let loud = self.energy.iter().copied().fold(0., f32::max);
        let gap = self.energy[..STEPS - 15]
            .windows(7)
            .any(|g| g.iter().all(|p| *p < loud * 0.016));
        let score = if gap { score } else { f32::NEG_INFINITY };
        self.pcm.copy_within(HOP.., 0);
        self.pos -= HOP;
        let confirmed = self.previous[0].min(self.previous[1]).min(score);
        self.previous = [self.previous[1], score];
        Some(confirmed)
    }

    fn frame(&mut self) -> f32 {
        let mut spectrum: [Complex32; FRAME] = std::array::from_fn(|i| {
            let prev = if i == 0 { 0. } else { self.pcm[i - 1] };
            Complex32::new(self.window[i] * (self.pcm[i] - 0.96 * prev), 0.)
        });
        self.fft.process_with_scratch(&mut spectrum, &mut self.scratch);
        self.history.rotate_left(1);
        let mut peak = 0f32;
        for (i, bins) in BINS.windows(3).enumerate() {
            let (lo, mid, hi) = (bins[0], bins[1], bins[2]);
            let mut power = 0.;
            for (index, value) in spectrum[lo..mid].iter().enumerate() {
                power += value.norm_sqr() * index as f32 / (mid - lo) as f32;
            }
            for (index, value) in spectrum[mid..hi].iter().enumerate() {
                power += value.norm_sqr() * (hi - mid - index) as f32 / (hi - mid) as f32;
            }
            peak = peak.max(power);
            self.history[STEPS - 1][i] = power.max(1e-12).ln();
        }
        if peak < 0.0001 {
            return f32::NEG_INFINITY;
        }
        let max = self
            .history
            .iter()
            .flatten()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let input: [[f32; STEPS]; BANDS] =
            std::array::from_fn(|i| std::array::from_fn(|t| (self.history[t][i] - max).max(-14.) / 7. + 1.));
        let mut w = self.weights.as_slice();
        let first = conv::<20, 48, 16, 22, 5>(&input, &mut w);
        let second = conv::<16, 22, 24, 10, 3>(&first, &mut w);
        let hidden = dense::<24>(second.as_flattened(), &mut w).map(|x| x.max(0.));
        let logit = dense::<1>(&hidden, &mut w)[0];
        debug_assert!(w.is_empty());
        logit
    }
}

fn dense<const N: usize>(input: &[f32], w: &mut &[f32]) -> [f32; N] {
    let (weights, rest) = w.split_at(N * input.len());
    let (bias, rest) = rest.split_at(N);
    *w = rest;
    std::array::from_fn(|i| {
        let row = &weights[i * input.len()..(i + 1) * input.len()];
        input.iter().zip(row).fold(bias[i], |y, (x, b)| y + x * b)
    })
}

/// Channel-major valid convolution, stride two, followed by ReLU.
fn conv<const IN: usize, const T: usize, const OUT: usize, const M: usize, const K: usize>(
    input: &[[f32; T]; IN],
    w: &mut &[f32],
) -> [[f32; M]; OUT] {
    let (weights, rest) = w.split_at(OUT * IN * K);
    let (bias, rest) = rest.split_at(OUT);
    *w = rest;
    let mut out = [[0.; M]; OUT];
    for (i, row) in out.iter_mut().enumerate() {
        row.fill(bias[i]);
        for (j, channel) in input.iter().enumerate() {
            let base = (i * IN + j) * K;
            for (t, y) in row.iter_mut().enumerate() {
                for k in 0..K {
                    *y += channel[2 * t + k] * weights[base + k];
                }
            }
        }
        for y in row {
            *y = y.max(0.);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Flite 2.2 slt voice, "Yan trick". Rebuild with tools/voice-wake/synth.py.
    const WORD: &[u8] = include_bytes!("yan-trick.pcm");

    #[test]
    fn a_wake_fires_before_the_following_words_at_device_rates() {
        for rate in [16000, 44100, 48000] {
            let mut detector = Detector::new(rate).unwrap();
            let mut first = None;
            for t in 0..rate * 2 {
                let sample = t * RATE / rate;
                let j = sample.saturating_sub(RATE) as usize * 2;
                let x = if sample >= RATE && j + 1 < WORD.len() {
                    i16::from_le_bytes([WORD[j], WORD[j + 1]]) as f32 / 32768.
                } else {
                    0.
                };
                if detector.sample(x).is_some_and(|score| score >= THRESHOLD) {
                    first = Some(sample);
                    break;
                }
            }
            let at = first.unwrap_or_else(|| panic!("no detection at {rate}"));
            assert!(
                (RATE + 6400..RATE + WORD.len() as u32 / 2).contains(&at),
                "rate {rate}, fired at {at}"
            );
        }
    }

    #[test]
    fn silence_clicks_and_nonfinite_samples_do_not_trigger() {
        let mut detector = Detector::new(48000).unwrap();
        for i in 0..144000 {
            let sample = match i % 6240 {
                20 => 0.8,
                21 => -0.7,
                41 => f32::NAN,
                _ => 0.,
            };
            assert!(!detector.sample(sample).is_some_and(|s| s >= THRESHOLD));
        }
    }

    #[test]
    fn dropping_an_interval_discards_its_history() {
        let mut detector = Detector::new(RATE).unwrap();
        for pair in WORD.chunks_exact(2).take(6000) {
            detector.sample(i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.);
        }
        drop(detector);
        let mut detector = Detector::new(RATE).unwrap();
        for pair in WORD.chunks_exact(2).skip(6000) {
            let score = detector.sample(i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.);
            assert!(!score.is_some_and(|s| s >= THRESHOLD));
        }
    }

    #[test]
    fn unsupported_rates_cannot_arm() {
        assert!(Detector::new(8000).is_none());
        assert!(Detector::new(0).is_none());
        assert!(Detector::new(u32::MAX).is_none());
    }
}
