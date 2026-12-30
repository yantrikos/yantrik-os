//! The voice of the shell (#2111, 1b): two makers behind one `yantrik_aloud::Voice`. The natural one (Kokoro, in its sealed worker) when its
//! files are there, the machine has the memory and the sentence is English; Piper otherwise, and whenever the natural one cannot
//! be ready, fails, or passes its deadline. The choice is made once per answer, so a voice never changes in the middle of one.
//! What is said was decided by `yantrik-aloud` before it got here.

use std::cell::Cell;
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

/// The second part of a first sentence that was made in two: said, made and played after the first part.
struct Pending {
    /// Which sound is the first part's (its length and a sum of its bytes).
    key: (usize, u64),
    generation: u64,
    text: String,
}

fn key_of(data: &[u8]) -> (usize, u64) {
    (data.len(), data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)))
}

pub struct NaturalVoice<P> {
    piper: Arc<P>,
    keeper: Arc<Keeper>,
    answers: Mutex<Answers>,
    /// The answer that "Try it" began: only its sentence waits for the worker as long as a person who asked for it does.
    trying: Mutex<Option<u64>>,
    pending: Mutex<Option<Pending>>,
    first_wait: Duration,
}

impl<P: Voice + Ending> NaturalVoice<P> {
    pub fn new(piper: Arc<P>, keeper: Arc<Keeper>) -> Self {
        Self::with_wait(piper, keeper, aloud_pick::FIRST_WAIT)
    }

    pub fn with_wait(piper: Arc<P>, keeper: Arc<Keeper>, first_wait: Duration) -> Self {
        NaturalVoice { piper, keeper, answers: Mutex::new(Answers::default()), trying: Mutex::new(None), pending: Mutex::new(None), first_wait }
    }

    pub fn keeper(&self) -> &Arc<Keeper> {
        &self.keeper
    }

    /// "Try it": a new answer begins (the voice is chosen again, so it is the one the row names), and its sentence is said by the worker,
    /// which is loaded and waited for. The mark is of this answer only: where nothing was said, the next real answer begins with a stop.
    pub fn trying(&self) {
        let generation = {
            let mut answers = self.answers();
            answers.next_answer();
            answers.generation()
        };
        *self.trying.lock().unwrap_or_else(|e| e.into_inner()) = Some(generation);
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

    /// `None`: Piper makes this sentence (and, unless it was only this sentence that the worker could not make, the rest of the answer).
    fn natural(&self, sentence: &str, generation: u64, first: bool, live: &dyn Fn() -> bool) -> Option<Result<Sound, String>> {
        let tried = self.trying.lock().unwrap_or_else(|e| e.into_inner()).take_if(|g| *g == generation).is_some();
        let patience = if tried { TRY_WAIT } else { self.first_wait };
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
        match self.keeper.speak(sentence, &valid, first) {
            // A stop came meanwhile: the sound is thrown away.
            Ok(_) if !live() => Some(Err("stopped".into())),
            Ok(pcm) if pcm.is_empty() => Some(Err("nothing to say".into())),
            Ok(pcm) => Some(Ok(Sound { data: pcm, rate: yantrik_speaking::RATE })),
            Err(_) if !live() => Some(Err("stopped".into())),
            // The worker is well and could not make this sentence: Piper reads it, and the rest of the answer goes on.
            Err(yantrik_speaking::Error::Cannot) => None,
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
        let (generation, first) = {
            let mut answers = self.answers();
            let generation = answers.generation();
            (generation, answers.is_first(generation))
        };
        let maker = {
            let mut answers = self.answers();
            answers.maker(generation, || aloud_pick::choose(&self.keeper.facts(yantrik_aloud::english(sentence))))
        };
        match maker {
            None => Err("stopped".into()),
            Some(Maker::Natural) => {
                // The first sentence of an answer, when it is long, is made in two parts so that the first sound comes sooner: the first
                // part is returned, and the second is made while it plays (`play`).
                let parts = if first { yantrik_speaking::first::first_parts(sentence) } else { vec![sentence.to_string()] };
                let head = parts.first().map_or(sentence, String::as_str);
                match self.natural(head, generation, first, live) {
                    Some(Ok(sound)) => {
                        if let Some(tail) = parts.get(1) {
                            *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending { key: key_of(&sound.data), generation, text: tail.clone() });
                        }
                        Ok(sound)
                    }
                    Some(done) => done,
                    // Piper makes the whole sentence, not a part of it.
                    None => self.piper.make(sentence, live),
                }
            }
            Some(Maker::Piper) => self.piper.make(sentence, live),
        }
    }

    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        let tail = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.take_if(|p| p.key == key_of(&sound.data))
        };
        let _in_use = self.keeper.playing();
        let Some(tail) = tail else {
            self.piper.play(sound, live); // `aplay`, at the rate the sound came with
            return;
        };
        // The second part is made while the first plays. The thread that makes it is told of a stop by the answer's own number (every stop
        // and every new answer changes it), since `live` belongs to this thread.
        let current = || self.answers().generation() == tail.generation;
        std::thread::scope(|scope| {
            let made = scope.spawn(|| match self.natural(&tail.text, tail.generation, false, &current) {
                Some(done) => done,
                None if current() => self.piper.make(&tail.text, &current),
                None => Err("stopped".into()),
            });
            self.piper.play(sound, live);
            if let Ok(Ok(second)) = made.join() {
                if live() && current() {
                    self.piper.play(&second, live);
                }
            }
        });
    }

    /// Every stop and every new answer: the next sentence chooses again. The worker is not ended (a sentence that is out is
    /// waited for a moment, `STOP_GRACE`, and its sound thrown away).
    fn stop(&self) {
        self.answers().next_answer();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.piper.stop();
    }
}
