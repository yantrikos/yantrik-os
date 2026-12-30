//! The voice of the shell (#2111, 1b): two makers behind one `yantrik_aloud::Voice`. The natural one (Kokoro, in its sealed worker) when its
//! files are there, the machine has the memory and the sentence is English; Piper otherwise, and whenever the natural one cannot
//! be ready, fails, or passes its deadline. The choice is made once per answer, so a voice never changes in the middle of one.
//! What is said was decided by `yantrik-aloud` before it got here.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::aloud_kokoro::Keeper;
use crate::aloud_pick::{self, Answers, Maker};
use yantrik_aloud::{Sound, Voice};

/// A stop that came while the worker makes a sentence does not end it (the worker lives on, the sound is thrown away when it comes),
/// but only for this long: the next answer is not kept waiting behind it.
pub const STOP_GRACE: Duration = Duration::from_millis(1000);
/// "Try it" is something the person waits for: the worker is given this long to load.
const TRY_WAIT: Duration = Duration::from_secs(20);

/// The programs of the maker that is not the natural one end with the shell, together with the worker.
pub trait Ending {
    fn end_all(&self, limit: Duration);
}

pub struct NaturalVoice<P> {
    piper: Arc<P>,
    keeper: Arc<Keeper>,
    answers: Mutex<Answers>,
    trying: AtomicBool,
    first_wait: Duration,
}

impl<P: Voice + Ending> NaturalVoice<P> {
    pub fn new(piper: Arc<P>, keeper: Arc<Keeper>) -> Self {
        Self::with_wait(piper, keeper, aloud_pick::FIRST_WAIT)
    }

    pub fn with_wait(piper: Arc<P>, keeper: Arc<Keeper>, first_wait: Duration) -> Self {
        NaturalVoice { piper, keeper, answers: Mutex::new(Answers::default()), trying: AtomicBool::new(false), first_wait }
    }

    pub fn keeper(&self) -> &Arc<Keeper> {
        &self.keeper
    }

    /// The next sentence is "Try it": the worker is loaded and waited for, not just used when it is there.
    pub fn trying(&self) {
        self.trying.store(true, Ordering::SeqCst);
        self.keeper.prepare();
    }

    fn answers(&self) -> std::sync::MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The shell ends: both voices and both workers, together, `limit` at most.
    pub fn end_all(&self, limit: Duration) {
        let keeper = self.keeper.clone();
        let worker = std::thread::Builder::new().name("yos-aloud-end-natural".into()).spawn(move || keeper.end_all(limit));
        self.piper.end_all(limit);
        if let Ok(worker) = worker {
            let _ = worker.join();
        }
    }

    fn natural(&self, sentence: &str, generation: u64, live: &dyn Fn() -> bool) -> Option<Result<Sound, String>> {
        let patience = if self.trying.swap(false, Ordering::SeqCst) { TRY_WAIT } else { self.first_wait };
        if !self.keeper.wait_ready(patience, live) {
            // Not ready when it is due: this answer is read by Piper (the worker goes on loading for the next).
            self.answers().fall_back(generation);
            return None;
        }
        let stopped = Cell::new(None::<Instant>);
        let valid = || {
            if live() {
                return true;
            }
            let since = stopped.get().unwrap_or_else(|| {
                let now = Instant::now();
                stopped.set(Some(now));
                now
            });
            since.elapsed() < STOP_GRACE
        };
        match self.keeper.speak(sentence, &valid, false) {
            // A stop came meanwhile: the sound is thrown away.
            Ok(_) if !live() => Some(Err("stopped".into())),
            Ok(pcm) if pcm.is_empty() => Some(Err("nothing to say".into())),
            Ok(pcm) => Some(Ok(Sound { data: pcm, rate: yantrik_speaking::RATE })),
            Err(_) if !live() => Some(Err("stopped".into())),
            // That sentence and the rest of this answer: Piper. The worker is retired and not tried for ten minutes.
            Err(_) => {
                self.answers().fall_back(generation);
                None
            }
        }
    }
}

impl<P: Voice + Ending> Voice for NaturalVoice<P> {
    fn make(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        if !live() {
            return Err("stopped".into());
        }
        let generation = self.answers().generation();
        let maker = {
            let mut answers = self.answers();
            answers.maker(generation, || aloud_pick::choose(&self.keeper.facts(yantrik_aloud::english(sentence))))
        };
        match maker {
            None => Err("stopped".into()),
            Some(Maker::Natural) => match self.natural(sentence, generation, live) {
                Some(done) => done,
                None => self.piper.make(sentence, live),
            },
            Some(Maker::Piper) => self.piper.make(sentence, live),
        }
    }

    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        self.piper.play(sound, live) // `aplay`, at the rate the sound came with
    }

    /// Every stop and every new answer: the next sentence chooses again. The worker is not ended (a sentence that is out is
    /// waited for a moment, `STOP_GRACE`, and its sound thrown away).
    fn stop(&self) {
        self.answers().next_answer();
        self.piper.stop();
    }
}
