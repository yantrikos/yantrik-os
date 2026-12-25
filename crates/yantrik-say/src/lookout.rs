//! Looking at this machine's sound from a thread of its own (#1945, round 3).
//!
//! `pactl` can be slow or never answer. Asked on the listening thread it would close the microphone's buffer
//! (over a second) or, never answering, keep the speech model locked until the shell restarts. So the look runs
//! on a thread of its own, is waited for at most [`LOOK_LIMIT`], and only one runs at a time. No answer is
//! `None`, which is not silence: the utterance is not sure.
//!
//! **Only when the key was seen held.** A tap, or a key the shell cannot see, never looks: it is never sure
//! anyway, so it calls nothing it did not call before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one look may take.
pub const LOOK_LIMIT: Duration = Duration::from_millis(300);
/// How often a look is taken.
pub const LOOK_EVERY: Duration = Duration::from_millis(250);

/// Whether anything plays right now; `None` when it could not be asked.
pub type Look = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

pub struct Lookout {
    look: Look,
    enabled: bool,
    busy: Arc<AtomicBool>,
    pending: Option<(Receiver<Option<bool>>, Instant)>,
    next: Option<Instant>,
    looks: Vec<Option<bool>>,
}

impl Lookout {
    /// `busy` is shared by every press, so a look that never answers is the only one there is.
    pub fn new(look: Look, busy: Arc<AtomicBool>, enabled: bool) -> Self {
        Self { look, enabled, busy, pending: None, next: None, looks: Vec::new() }
    }

    fn start(&mut self, now: Instant) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let (tx, rx) = channel();
        let (look, busy) = (self.look.clone(), self.busy.clone());
        std::thread::spawn(move || {
            let answer = look();
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(answer);
        });
        self.pending = Some((rx, now));
    }

    /// Never waits: collects an answer that came, gives up on one that took over [`LOOK_LIMIT`] (it counts as
    /// no answer), and starts the next look when it is time and none is running.
    pub fn poll(&mut self, now: Instant) {
        if !self.enabled {
            return;
        }
        if let Some((rx, began)) = &self.pending {
            match rx.try_recv() {
                Ok(answer) => {
                    self.looks.push(answer);
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.looks.push(None);
                    self.pending = None;
                }
                Err(TryRecvError::Empty) if now.saturating_duration_since(*began) >= LOOK_LIMIT => {
                    self.looks.push(None);
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none() && self.next.map_or(true, |n| now >= n) {
            self.next = Some(now + LOOK_EVERY);
            self.start(now);
            if self.pending.is_none() {
                // A look from before is still running: that is no answer.
                self.looks.push(None);
            }
        }
    }

    /// The last look, waited for at most [`LOOK_LIMIT`] in all.
    pub fn finish(self) -> Vec<Option<bool>> {
        self.finish_within(LOOK_LIMIT)
    }

    pub fn finish_within(mut self, wait: Duration) -> Vec<Option<bool>> {
        if !self.enabled {
            return Vec::new();
        }
        if self.pending.is_none() {
            self.start(Instant::now());
            if self.pending.is_none() {
                self.looks.push(None);
            }
        }
        if let Some((rx, _)) = self.pending.take() {
            self.looks.push(rx.recv_timeout(wait.min(LOOK_LIMIT)).unwrap_or(None));
        }
        self.looks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn counted(answer: Option<bool>, takes: Duration) -> (Arc<AtomicUsize>, Look) {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        (calls, Arc::new(move || { c.fetch_add(1, Ordering::SeqCst); std::thread::sleep(takes); answer }))
    }

    /// A tap, or a key the shell cannot see held, calls nothing new.
    #[test]
    fn a_tap_calls_nothing() {
        let (calls, look) = counted(Some(false), Duration::ZERO);
        let mut l = Lookout::new(look, Default::default(), false);
        for _ in 0..5 {
            l.poll(Instant::now());
        }
        assert!(l.finish().is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_held_press_looks_and_hears_the_answer() {
        let (calls, look) = counted(Some(true), Duration::ZERO);
        let mut l = Lookout::new(look, Default::default(), true);
        let t = Instant::now();
        l.poll(t);
        std::thread::sleep(Duration::from_millis(50));
        l.poll(t + Duration::from_millis(50));
        let looks = l.finish();
        assert!(calls.load(Ordering::SeqCst) >= 1);
        assert!(looks.contains(&Some(true)));
    }

    /// A look that never answers: the listening thread is never held, no answer is not silence, and only one look runs.
    #[test]
    fn a_look_that_never_answers_gives_no_answer_and_is_not_repeated() {
        let (calls, look) = counted(Some(false), Duration::from_secs(5));
        let mut l = Lookout::new(look, Default::default(), true);
        let t = Instant::now();
        let began = Instant::now();
        l.poll(t);
        l.poll(t + Duration::from_millis(301));
        l.poll(t + Duration::from_millis(900));
        l.poll(t + Duration::from_millis(1800));
        assert!(began.elapsed() < Duration::from_millis(250), "poll never waits");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "one look at a time");
        let looks = l.finish_within(Duration::from_millis(50));
        assert!(!looks.is_empty() && looks.iter().all(|x| x.is_none()), "{looks:?}");
        assert_ne!(crate::heard::sound_of(looks), crate::heard::Sound::Silent);
    }

    /// A `pactl` that never answers, and then more presses: still one thread, and no press takes that for silence.
    #[test]
    fn a_stuck_look_is_the_only_one_over_many_presses() {
        let (calls, look) = counted(Some(false), Duration::from_secs(5));
        let busy = Arc::new(AtomicBool::new(false));
        for _ in 0..5 {
            let mut l = Lookout::new(look.clone(), busy.clone(), true);
            l.poll(Instant::now());
            let looks = l.finish_within(Duration::from_millis(20));
            assert!(!looks.is_empty() && looks.iter().all(|x| x.is_none()), "{looks:?}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_look_is_taken_at_most_every_250_ms() {
        let (calls, look) = counted(Some(false), Duration::ZERO);
        let mut l = Lookout::new(look, Default::default(), true);
        let t = Instant::now();
        l.poll(t);
        std::thread::sleep(Duration::from_millis(30));
        l.poll(t + Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(30));
        l.poll(t + Duration::from_millis(200));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
