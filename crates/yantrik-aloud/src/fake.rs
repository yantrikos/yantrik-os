//! A stand-in for the voice and the gate, for the tests: it keeps what was made and what was said, and plays for a
//! time the test chooses, ending at once on `stop()`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::queue::{Aloud, Gate, Sound, Voice};

#[derive(Default)]
pub struct Fake {
    pub made: Mutex<Vec<String>>,
    /// What was played to its end.
    pub said: Mutex<Vec<String>>,
    /// What began to play.
    pub began: Mutex<Vec<String>>,
    pub stops: AtomicUsize,
    pub make_ms: AtomicUsize,
    pub play_ms: AtomicUsize,
    /// Held: playing does not end until released (or stopped).
    pub hold: AtomicBool,
    stopped: AtomicBool,
    pub playing_now: AtomicUsize,
    pub overlap: AtomicBool,
    /// The program that makes a sentence ends when `live()` says so.
    pub ends_with_live: AtomicBool,
    /// The voice says it makes the first sentence in two parts.
    pub short: AtomicBool,
    /// What was asked as the first sentence (or its rest).
    pub firsts: Mutex<Vec<String>>,
}

impl Voice for Fake {
    fn make(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        // Like a program that is killed when a stop comes: it ends as soon as `live()` turns false, never `stop()` alone.
        let end = Instant::now() + Duration::from_millis(self.make_ms.load(Ordering::SeqCst) as u64);
        while Instant::now() < end && (live() || !self.ends_with_live.load(Ordering::SeqCst)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if self.ends_with_live.load(Ordering::SeqCst) && !live() {
            return Err("stopped".into());
        }
        self.made.lock().unwrap().push(sentence.to_string());
        Ok(Sound { data: sentence.as_bytes().to_vec(), rate: 22_050 })
    }

    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        let text = String::from_utf8_lossy(&sound.data).to_string();
        if self.playing_now.fetch_add(1, Ordering::SeqCst) > 0 {
            self.overlap.store(true, Ordering::SeqCst);
        }
        self.began.lock().unwrap().push(text.clone());
        self.stopped.store(false, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_millis(self.play_ms.load(Ordering::SeqCst) as u64);
        let mut cut = false;
        while self.hold.load(Ordering::SeqCst) || Instant::now() < end {
            if self.stopped.load(Ordering::SeqCst) || !live() {
                cut = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let cut = cut || self.stopped.load(Ordering::SeqCst) || !live();
        self.playing_now.fetch_sub(1, Ordering::SeqCst);
        if !cut {
            self.said.lock().unwrap().push(text);
        }
    }

    fn short_first(&self) -> bool {
        self.short.load(Ordering::SeqCst)
    }

    fn make_first(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        self.firsts.lock().unwrap().push(sentence.to_string());
        self.make(sentence, live)
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.stopped.store(true, Ordering::SeqCst);
    }
}

pub struct Open {
    pub open: AtomicBool,
    /// The microphone is open.
    pub mic: AtomicBool,
}
impl Gate for Open {
    fn may_speak(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
    fn hold(&self) -> bool {
        self.mic.load(Ordering::SeqCst)
    }
}

pub fn desk() -> (Aloud, Arc<Fake>, Arc<Open>) {
    let voice = Arc::new(Fake::default());
    let gate = Arc::new(Open { open: AtomicBool::new(true), mic: AtomicBool::new(false) });
    (Aloud::new(voice.clone(), gate.clone()), voice, gate)
}

/// Wait up to two seconds for a condition.
pub fn until(mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    ok()
}
