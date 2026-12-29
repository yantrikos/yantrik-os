//! One queue, one voice at a time. The next sentence is made while the one before is said, and quiet is at once:
//! what was not said is dropped, never caught up.
//!
//! The voice is behind [`Voice`] (`make(sentence) -> sound`, `stop`), so that another voice (#2111 parts 1b, 1c) is only
//! another maker. The lock, Private mode and the setting are behind [`Gate`], asked before every sentence is made and
//! before every sound is played.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A sentence as sound: raw samples and their rate, as the voice that made it knows how to play them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    pub data: Vec<u8>,
    pub rate: u32,
}

pub trait Voice: Send + Sync + 'static {
    /// The sentence as sound. May take a while; runs on a thread of its own.
    fn make(&self, sentence: &str) -> Result<Sound, String>;
    /// Play it, and return when it is over, or at once when `live()` turns false or `stop()` is called.
    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool);
    /// Silence now: whatever plays ends.
    fn stop(&self);
}

pub trait Gate: Send + Sync + 'static {
    /// False on a locked screen, in Private mode, with the setting off, or with no voice or sound output.
    fn may_speak(&self) -> bool;
}

/// Why it went quiet, for the record. All of them act the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quiet {
    VoiceKey,
    Esc,
    NewMessage,
    Stop,
    Speaker,
    NewChat,
    Lock,
    Private,
    ChatClosed,
    /// The gate said no in the middle of an answer.
    Gate,
}

#[derive(Default)]
struct State {
    epoch: u64,
    todo: VecDeque<String>,
    ready: VecDeque<(String, Sound)>,
    making: Option<u64>,
    /// The maker's result must go back to the front of `todo`: an instruction came first.
    redo: bool,
    playing: Option<u64>,
    closed: bool,
    last: Option<Quiet>,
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

    fn silence(&self, why: Option<Quiet>) -> u64 {
        let epoch = {
            let mut st = self.lock();
            st.epoch += 1;
            st.todo.clear();
            st.ready.clear();
            st.redo = false;
            if why.is_some() {
                st.last = why;
            }
            st.epoch
        };
        self.voice.stop();
        self.wake.notify_all();
        epoch
    }

    fn maker(self: Arc<Self>) {
        loop {
            let (text, epoch) = {
                let mut st = self.lock();
                while !st.closed && (st.todo.is_empty() || !st.ready.is_empty()) {
                    st = self.wake.wait(st).unwrap_or_else(|e| e.into_inner());
                }
                if st.closed {
                    return;
                }
                let text = st.todo.pop_front().unwrap_or_default();
                st.making = Some(st.epoch);
                (text, st.epoch)
            };
            if !self.gate.may_speak() {
                self.lock().making = None;
                self.silence(Some(Quiet::Gate));
                continue;
            }
            let made = self.voice.make(&text);
            let mut st = self.lock();
            st.making = None;
            if st.epoch == epoch {
                match made {
                    Ok(sound) if std::mem::take(&mut st.redo) => {
                        drop(sound);
                        st.todo.push_front(text);
                    }
                    Ok(sound) => st.ready.push_back((text, sound)),
                    // A sentence that could not be made is skipped; the next one may be.
                    Err(_) => st.redo = false,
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
                let (_, sound) = st.ready.pop_front().expect("ready is not empty");
                st.playing = Some(st.epoch);
                self.wake.notify_all(); // the maker may make the next one now
                (sound, st.epoch)
            };
            if self.gate.may_speak() {
                self.voice.play(&sound, &|| self.live(epoch));
            } else {
                self.silence(Some(Quiet::Gate));
            }
            self.lock().playing = None;
            self.wake.notify_all();
        }
    }
}

fn says_allow(sentence: &str) -> bool {
    sentence.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("allow"))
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
    pub fn quiet(&self, why: Quiet) {
        self.shared.silence(Some(why));
    }

    /// A new turn begins: whatever was said or queued is over (a new message is a way to be quiet). Returns the turn's epoch.
    pub(crate) fn begin(&self) -> u64 {
        self.shared.silence(Some(Quiet::NewMessage))
    }

    /// Drop what is queued and said for this turn and go on with it (a read that keeps the answer on the screen).
    pub(crate) fn restart(&self) -> u64 {
        self.shared.silence(None)
    }

    pub(crate) fn live(&self, epoch: u64) -> bool {
        self.shared.live(epoch)
    }

    pub(crate) fn may_speak(&self) -> bool {
        self.shared.gate.may_speak()
    }

    /// Queue a sentence of the turn with this epoch. False when the turn is over, or the gate is shut.
    pub(crate) fn enqueue(&self, epoch: u64, sentence: String) -> bool {
        if !self.may_speak() {
            if self.live(epoch) {
                self.quiet(Quiet::Gate);
            }
            return false;
        }
        let mut st = self.shared.lock();
        if st.closed || st.epoch != epoch {
            return false;
        }
        st.todo.push_back(sentence);
        drop(st);
        self.shared.wake.notify_all();
        true
    }

    /// A card's spoken instruction: before everything else queued, after the sentence being said. Never a
    /// button's name: a sentence with the word "Allow" in it is not spoken here, and the shell never queues one.
    pub fn instruction(&self, sentence: &str) -> bool {
        let sentence = sentence.trim();
        if sentence.is_empty() || says_allow(sentence) || !self.may_speak() {
            return false;
        }
        let mut st = self.shared.lock();
        if st.closed {
            return false;
        }
        while let Some((text, _)) = st.ready.pop_back() {
            st.todo.push_front(text);
        }
        if st.making.is_some() {
            st.redo = true;
        }
        st.todo.push_front(sentence.to_string());
        drop(st);
        self.shared.wake.notify_all();
        true
    }

    /// A short line of a plain command ("Volume is at 40 percent."), in the same queue as an answer: after what is queued, never
    /// over it. It does not end what is said (it is not a new message), and it is refused where an instruction is: with
    /// the word "Allow" in it, on a locked screen, in Private mode, with the setting off. True when it was queued.
    pub fn line(&self, sentence: &str) -> bool {
        let sentence = sentence.trim();
        if sentence.is_empty() || says_allow(sentence) || !self.may_speak() {
            return false;
        }
        let mut st = self.shared.lock();
        if st.closed {
            return false;
        }
        st.todo.push_back(sentence.to_string());
        drop(st);
        self.shared.wake.notify_all();
        true
    }

    /// Something is being made, waits, or is said now (for the speaker sign, and for the microphone, which does
    /// not listen while this is true). Work for a turn that has been made quiet does not count.
    pub fn speaking(&self) -> bool {
        let st = self.shared.lock();
        !st.todo.is_empty() || !st.ready.is_empty() || st.making == Some(st.epoch) || st.playing == Some(st.epoch)
    }

    /// Why it last went quiet.
    pub fn last_quiet(&self) -> Option<Quiet> {
        self.shared.lock().last
    }

    /// How many sentences wait to be made or said (not the one being said).
    pub fn waiting(&self) -> usize {
        let st = self.shared.lock();
        st.todo.len() + st.ready.len()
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
