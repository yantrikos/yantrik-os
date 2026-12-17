//! One press opens one gate. The device callback and the worker hold the same
//! lock when accepting, taking or discarding audio. A closed gate never reopens.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_CAPTURE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct MicGate {
    deadline: Option<Instant>,
    samples: VecDeque<f32>,
    capacity: usize,
}

impl MicGate {
    pub fn push_to_talk(now: Instant, rate: usize) -> Self {
        Self {
            deadline: Some(now + MAX_CAPTURE),
            samples: VecDeque::with_capacity(rate),
            capacity: rate,
        }
    }

    pub fn close(&mut self) {
        self.deadline = None;
        self.samples.clear();
    }

    pub fn open(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|until| now < until) {
            return true;
        }
        self.close();
        false
    }

    /// The iterator downmixes on demand. Never even convert samples when closed.
    pub fn accept(&mut self, now: Instant, mono: impl Iterator<Item = f32>) {
        if !self.open(now) {
            return;
        }
        // At most one second pending. Fail closed if the consumer stalls.
        for sample in mono {
            if self.samples.len() >= self.capacity {
                self.close();
                break;
            }
            self.samples.push_back(sample);
        }
    }

    pub fn chunk(&mut self, now: Instant, count: usize) -> Option<Vec<f32>> {
        if self.open(now) && self.samples.len() >= count {
            Some(self.samples.drain(..count).collect())
        } else {
            None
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
    }

    #[test]
    fn a_stalled_consumer_cannot_accumulate_unbounded_samples() {
        let t = Instant::now();
        let mut mic = MicGate::push_to_talk(t, 8);
        mic.accept(t, [0.0; 9].into_iter());
        assert!(!mic.open(t));
        assert!(mic.samples.is_empty());
    }
}
