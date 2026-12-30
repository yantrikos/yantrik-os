//! One queue, one voice at a time. The next sentence is made while the one before is said, and quiet is at once:
//! what was not said is dropped, never caught up.
//!
//! The voice is behind [`Voice`] (`make(sentence) -> sound`, `stop`), so that another voice (#2111 parts 1b, 1c) is only
//! another maker. The lock, Private mode and the setting are behind [`Gate`], asked before every sentence is made and
//! before every sound is played.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often the gate is asked while a sentence is said.
const GATE_EVERY: Duration = Duration::from_millis(50);

/// A sentence as sound: raw samples and their rate, as the voice that made it knows how to play them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    pub data: Vec<u8>,
    pub rate: u32,
}

pub trait Voice: Send + Sync + 'static {
    /// The sentence as sound. May take a while; runs on a thread of its own.
    /// `live()` turns false when a stop came: a voice that runs a program ends it then (a stop that came before the program began too).
    fn make(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String>;
    /// Play it, and return when it is over, or at once when `live()` turns false or `stop()` is called.
    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool);
    /// Silence now: whatever plays ends.
    fn stop(&self);
    /// Whether the first sentence of a turn is made in two parts, so that the first sound comes sooner (a voice that is ready says true).
    fn short_first(&self) -> bool {
        false
    }
    /// A sentence that waits less for its sound: the first sentence of a turn, and its rest. A voice with no shorter limit makes it as any.
    fn make_first(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        self.make(sentence, live)
    }
}

pub trait Gate: Send + Sync + 'static {
    /// False on a locked screen, in Private mode, with the setting off, or with no voice or sound output.
    fn may_speak(&self) -> bool;
    /// True while the microphone is open: a sentence that is ready waits (it is not dropped) and begins when this turns false, unless
    /// a new question came first.
    fn hold(&self) -> bool {
        false
    }
}

/// A sentence, or a part of the first one: whether it is a notice (about the answer, or a plain command's line) and not a part of the
/// answer, and whether it is the first sentence of the turn or its rest (which a voice may make with a shorter limit).
struct Item {
    text: String,
    notice: bool,
    first: bool,
}

#[derive(Default)]
struct State {
    epoch: u64,
    /// How many sentences came in for this epoch.
    came: usize,
    todo: VecDeque<Item>,
    ready: VecDeque<(Sound, bool)>,
    making: Option<u64>,
    making_notice: bool,
    playing_notice: bool,
    playing: Option<u64>,
    closed: bool,
}

struct Shared {
    voice: Arc<dyn Voice>,
    gate: Arc<dyn Gate>,
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn live(&self, epoch: u64) -> bool {
        let st = self.lock();
        !st.closed && st.epoch == epoch
    }

    fn silence(&self) -> u64 {
        let epoch = {
            let mut st = self.lock();
            st.epoch += 1;
            st.came = 0;
            st.todo.clear();
            st.ready.clear();
            st.epoch
        };
        self.voice.stop();
        self.wake.notify_all();
        epoch
    }

    fn maker(self: Arc<Self>) {
        loop {
            let (item, epoch) = {
                let mut st = self.lock();
                while !st.closed && (st.todo.is_empty() || !st.ready.is_empty()) {
                    st = self.wake.wait(st).unwrap_or_else(|e| e.into_inner());
                }
                if st.closed {
                    return;
                }
                let item = st.todo.pop_front().expect("todo is not empty");
                st.making = Some(st.epoch);
                st.making_notice = item.notice;
                (item, st.epoch)
            };
            if !self.gate.may_speak() {
                self.lock().making = None;
                self.silence();
                continue;
            }
            let live = || self.live(epoch);
            let made = if item.first { self.voice.make_first(&item.text, &live) } else { self.voice.make(&item.text, &live) };
            let mut st = self.lock();
            st.making = None;
            if st.epoch == epoch {
                // A sentence that could not be made is skipped; the next one may be.
                if let Ok(sound) = made {
                    st.ready.push_back((sound, item.notice));
                }
            }
            drop(st);
            self.wake.notify_all();
        }
    }

    fn player(self: Arc<Self>) {
        loop {
            let (sound, epoch) = {
                let mut st = self.lock();
                while !st.closed && st.ready.is_empty() {
                    st = self.wake.wait(st).unwrap_or_else(|e| e.into_inner());
                }
                if st.closed {
                    return;
                }
                let (sound, notice) = st.ready.pop_front().expect("ready is not empty");
                st.playing = Some(st.epoch);
                st.playing_notice = notice;
                self.wake.notify_all(); // the maker may make the next one now
                (sound, st.epoch)
            };
            // While the microphone is open nothing begins; it begins when the microphone closes, unless a new question came.
            while self.gate.hold() && self.live(epoch) {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !self.live(epoch) {
                // A new question came while it waited.
            } else if self.gate.may_speak() {
                // The gate is asked while it is said, at least every 50 ms: a lock asked for or up ends it at once.
                let (next, open) = (Cell::new(Instant::now()), Cell::new(true));
                self.voice.play(&sound, &|| {
                    if Instant::now() >= next.get() {
                        next.set(Instant::now() + GATE_EVERY);
                        open.set(self.gate.may_speak());
                    }
                    open.get() && self.live(epoch)
                });
                if !open.get() {
                    self.silence();
                }
            } else {
                self.silence();
            }
            self.lock().playing = None;
            self.wake.notify_all();
        }
    }
}

/// The desktop's one speaker. Clone it to hand it to another part of the shell.
#[derive(Clone)]
pub struct Aloud {
    shared: Arc<Shared>,
    _end: Arc<End>,
}

struct End(Arc<Shared>);
impl Drop for End {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.voice.stop();
        self.0.wake.notify_all();
    }
}

impl Aloud {
    pub fn new(voice: Arc<dyn Voice>, gate: Arc<dyn Gate>) -> Aloud {
        let shared = Arc::new(Shared { voice, gate, state: Mutex::new(State::default()), wake: Condvar::new() });
        for (name, run) in [("yos-aloud-make", Shared::maker as fn(Arc<Shared>)), ("yos-aloud-play", Shared::player)] {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name(name.into()).spawn(move || run(s));
        }
        Aloud { _end: Arc::new(End(shared.clone())), shared }
    }

    /// Quiet at once: what is said ends, what is queued is dropped, and every answer still arriving for the
    /// turns before this moment is dropped too.
    pub fn quiet(&self) {
        self.shared.silence();
    }

    /// A new turn begins: whatever was said or queued is over (a new message is a way to be quiet). Returns the turn's epoch.
    pub(crate) fn begin(&self) -> u64 {
        self.shared.silence()
    }

    pub(crate) fn live(&self, epoch: u64) -> bool {
        self.shared.live(epoch)
    }

    pub(crate) fn may_speak(&self) -> bool {
        self.shared.gate.may_speak()
    }

    /// Queue a sentence of the turn with this epoch. False when the turn is over, or the gate is shut.
    ///
    /// The one way in for everything that is said, so the one place that refuses what must never be spoken: a sentence that tells
    /// the person to press or say "Allow", or that speaks as the desktop ("The desktop asks"), is left out ([`crate::allow`]).
    pub(crate) fn enqueue(&self, epoch: u64, sentence: String) -> bool {
        self.enqueue_as(epoch, sentence, false)
    }

    /// The same for a notice about the answer ("There is something private in this chat"): it is said, and it is not the answer.
    pub(crate) fn enqueue_notice(&self, epoch: u64, sentence: String) -> bool {
        self.enqueue_as(epoch, sentence, true)
    }

    fn enqueue_as(&self, epoch: u64, sentence: String, notice: bool) -> bool {
        if crate::allow::refuses(&sentence) {
            return false;
        }
        if !self.may_speak() {
            if self.live(epoch) {
                self.quiet();
            }
            return false;
        }
        // Asked before the queue is locked: the voice has a lock of its own, and asks the queue whether a turn lives while it holds it.
        let short_first = self.shared.voice.short_first();
        let mut st = self.shared.lock();
        if st.closed || st.epoch != epoch {
            return false;
        }
        // The first sentence of a turn, when it is long and the voice asks for it, is two entries: judged whole above, cut here.
        let first = st.came == 0;
        st.came += 1;
        let parts = if first && short_first { crate::first::first_parts(&sentence) } else { vec![sentence] };
        for text in parts {
            st.todo.push_back(Item { text, notice, first });
        }
        drop(st);
        self.shared.wake.notify_all();
        true
    }

    /// A short line of a plain command ("Volume is at 40 percent."), in the same queue as an answer: after what is queued, never
    /// over it. It does not end what is said (it is not a new message), and it is refused where an answer's sentence is: with
    /// the word "Allow" in it, or as the desktop, on a locked screen, in Private mode, with the setting off. True when it was queued.
    pub fn line(&self, sentence: &str) -> bool {
        let sentence = sentence.trim();
        if sentence.is_empty() {
            return false;
        }
        let epoch = self.shared.lock().epoch;
        self.enqueue_notice(epoch, sentence.to_string())
    }

    /// Something is being made, waits, or is said now (for the speaker sign, and for the microphone, which does
    /// not listen while this is true). Work for a turn that has been made quiet does not count.
    pub fn speaking(&self) -> bool {
        let st = self.shared.lock();
        !st.todo.is_empty() || !st.ready.is_empty() || st.making == Some(st.epoch) || st.playing == Some(st.epoch)
    }

    /// A sentence of an answer is being made, waits, or is said now: the speaker sign stands beside the answer only while this is true.
    /// A notice about the answer and a plain command's line are not the answer.
    pub fn speaking_answer(&self) -> bool {
        let st = self.shared.lock();
        st.todo.iter().any(|item| !item.notice)
            || st.ready.iter().any(|(_, notice)| !notice)
            || (st.making == Some(st.epoch) && !st.making_notice)
            || (st.playing == Some(st.epoch) && !st.playing_notice)
    }

    /// Wait until nothing is said or queued, or until `limit` passes. For "Try it" and for tests.
    pub fn wait_until_still(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while self.speaking() {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}

#[cfg(test)]
impl Aloud {
    pub(crate) fn begin_for_test(&self) -> u64 {
        self.begin()
    }
}
