//! One press opens one gate. The device callback and the worker hold the same
//! lock when accepting, taking or discarding audio. A closed gate never reopens.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_CAPTURE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct MicGate {
    deadline: Option<Instant>,
    keyword: bool,
    samples: VecDeque<f32>,
    capacity: usize,
}

impl MicGate {
    pub fn push_to_talk(now: Instant, rate: usize) -> Self {
        Self {
            deadline: Some(now + MAX_CAPTURE),
            keyword: false,
            samples: VecDeque::with_capacity(rate),
            capacity: rate,
        }
    }

    /// Only for the explicitly armed spotter. Fail closed on 250 ms of backlog.
    pub fn keyword(rate: usize) -> Self {
        Self {
            keyword: true,
            deadline: None,
            samples: VecDeque::with_capacity(rate / 4),
            capacity: rate / 4,
        }
    }

    /// The detector consumed exactly through the triggering frame. Any queued
    /// samples after it are the start of the request, including in one breath.
    pub fn triggered(&mut self, now: Instant, rate: usize) -> bool {
        if !self.keyword {
            return false;
        }
        self.keyword = false;
        self.deadline = Some(now + MAX_CAPTURE);
        self.capacity = rate;
        true
    }

    pub fn close(&mut self) {
        self.keyword = false;
        self.samples.make_contiguous().fill(0.);
        self.deadline = None;
        self.samples.clear();
    }

    pub fn open(&mut self, now: Instant) -> bool {
        if self.keyword || self.deadline.is_some_and(|until| now < until) {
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
            let chunk = self.samples.iter_mut().take(count).map(std::mem::take).collect();
            self.samples.drain(..count);
            Some(chunk)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_post_trigger_samples_reach_the_request_and_it_expires() {
        let now = Instant::now();
        let mut mic = MicGate::keyword(20);
        mic.accept(now, [1., 2., 3., 4.].into_iter());
        assert_eq!(mic.chunk(now, 2).unwrap(), [1., 2.]);
        let later = now + MAX_CAPTURE * 2;
        assert!(mic.open(later));
        assert!(mic.triggered(later, 20));
        assert!(!mic.triggered(later, 20));
        assert_eq!(mic.chunk(later, 2).unwrap(), [3., 4.]);
        assert!(!mic.open(later + MAX_CAPTURE));
    }

    #[test]
    fn a_stalled_or_disarmed_detector_cannot_promote_stale_audio() {
        let now = Instant::now();
        for n in [2, 6] {
            let mut mic = MicGate::keyword(20);
            mic.accept(now, std::iter::repeat_n(1., n));
            if n == 2 { mic.close(); }
            assert!(!mic.triggered(now, 20));
            assert!(mic.chunk(now, 1).is_none());
        }
    }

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
