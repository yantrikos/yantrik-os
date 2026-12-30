//! One press opens one gate. The device callback and the worker hold the same
//! lock when accepting, taking or discarding audio. A closed gate never reopens.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_CAPTURE: Duration = Duration::from_secs(30);

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Listening(Instant),
    Expired,
    Overflow,
}

/// Only expiry permits the worker to finish speech already collected.
pub enum MicRead {
    Pending,
    Audio(Vec<f32>),
    Expired,
    Overflow,
    Closed,
}

#[derive(Default)]
pub struct MicGate {
    state: State,
    samples: VecDeque<f32>,
    capacity: usize,
    remaining: usize,
}

impl Drop for MicGate {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn turn_samples(rate: usize) -> usize {
    rate * MAX_CAPTURE.as_secs() as usize
}

impl MicGate {
    fn discard(&mut self) {
        use zeroize::Zeroize;
        let (a, b) = self.samples.as_mut_slices();
        a.zeroize();
        b.zeroize();
        self.samples.clear();
    }

    pub fn push_to_talk(now: Instant, rate: usize) -> Self {
        Self {
            state: State::Listening(now + MAX_CAPTURE),
            samples: VecDeque::with_capacity(rate),
            capacity: rate,
            remaining: turn_samples(rate),
        }
    }

    pub fn close(&mut self) {
        self.state = State::Closed;
        self.discard();
    }

    pub fn open(&mut self, now: Instant) -> bool {
        if let State::Listening(until) = self.state {
            if now < until {
                return true;
            }
            // Either the callback or the reader can observe the cap first.
            self.state = State::Expired;
            self.discard();
        }
        false
    }

    /// The iterator downmixes on demand. Never even convert samples when closed.
    pub fn accept(&mut self, now: Instant, mono: impl Iterator<Item = f32>) {
        if !self.open(now) {
            return;
        }
        // At most one second pending and one turn in total, even on a fast device.
        for sample in mono {
            if self.samples.len() >= self.capacity {
                self.state = State::Overflow;
                self.discard();
                break;
            }
            self.remaining -= 1;
            self.samples.push_back(sample);
            if self.remaining == 0 {
                // The device clock can get ahead of wall time. Drain the last
                // complete frames, then report the same cap as the timer.
                self.state = State::Expired;
                break;
            }
        }
    }

    pub fn chunk(&mut self, now: Instant, count: usize) -> Option<Vec<f32>> {
        if (self.open(now) || matches!(self.state, State::Expired)) && self.samples.len() >= count {
            let chunk = self.samples.iter().take(count).copied().collect();
            for sample in self.samples.iter_mut().take(count) {
                zeroize::Zeroize::zeroize(sample);
            }
            self.samples.drain(..count);
            Some(chunk)
        } else {
            None
        }
    }

    pub fn read(&mut self, now: Instant, count: usize) -> MicRead {
        if let Some(audio) = self.chunk(now, count) {
            return MicRead::Audio(audio);
        }
        match self.state {
            State::Listening(_) => MicRead::Pending,
            State::Expired => MicRead::Expired,
            State::Overflow => MicRead::Overflow,
            State::Closed => MicRead::Closed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_press_no_samples() {
        let mut mic = MicGate::default();
        mic.accept(Instant::now(), std::iter::once_with(|| panic!("idle conversion")));
        assert!(mic.samples.is_empty());
    }

    #[test]
    fn close_discards_pending_audio_and_rejects_late_callbacks() {
        let t = Instant::now();
        let mut mic = MicGate::push_to_talk(t, 8);
        mic.accept(t, [0.1, 0.2, 0.3].into_iter());
        assert_eq!(mic.chunk(t, 2).unwrap(), [0.1, 0.2]);
        mic.close();
        mic.accept(t, std::iter::once_with(|| panic!("converted after close")));
        assert!(mic.samples.is_empty());
        assert!(mic.chunk(t, 1).is_none());
    }

    #[test]
    fn expiry_is_enforced_even_if_the_worker_is_asleep() {
        let t = Instant::now();
        let mut mic = MicGate::push_to_talk(t, 8);
        mic.accept(t, [1.0].into_iter());
        mic.accept(t + MAX_CAPTURE, [1.0].into_iter());
        assert!(mic.samples.is_empty());
        assert!(!mic.open(t + MAX_CAPTURE));
        assert!(matches!(mic.read(t + MAX_CAPTURE, 1), MicRead::Expired));
        mic.close();
        assert!(matches!(mic.read(t + MAX_CAPTURE, 1), MicRead::Closed));
    }

    #[test]
    fn a_fast_producer_cannot_grow_the_reserved_turn() {
        let t = Instant::now();
        let mut mic = MicGate::push_to_talk(t, 8);
        for _ in 0..29 {
            mic.accept(t, [1.0; 8].into_iter());
            assert!(matches!(mic.read(t, 8), MicRead::Audio(_)));
        }
        let early = t + Duration::from_millis(29_980);
        mic.accept(early, [1.0; 9].into_iter());
        assert!(matches!(mic.read(early, 8), MicRead::Audio(chunk) if chunk == [1.0; 8]));
        mic.accept(early, [1.0].into_iter());
        assert!(matches!(mic.read(early, 1), MicRead::Expired));
    }

    #[test]
    fn a_stalled_consumer_cannot_accumulate_unbounded_samples() {
        let t = Instant::now();
        let mut mic = MicGate::push_to_talk(t, 8);
        mic.accept(t, [0.0; 9].into_iter());
        assert!(!mic.open(t));
        assert!(matches!(mic.read(t + MAX_CAPTURE, 1), MicRead::Overflow));
        assert!(mic.samples.is_empty());
    }
}
