//! The keeper of the natural voice's worker (#2111, 1b): loaded when the person presses to speak, used one sentence at a time, let go
//! when it has been idle, under pressure, or when the shell ends. Nothing is loaded at sign-in, and nothing here knows what is said.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::aloud_memory::Memory;
use crate::aloud_pick::{self, Retired};
use yantrik_speaking::{Error, Pcm};

/// One worker as the keeper uses it (the real one is `yantrik_speaking::Worker`).
pub trait Speaker: Send + 'static {
    /// `first`: the first sentence of an answer, which has the shorter limit.
    fn speak(&mut self, text: &str, valid: &dyn Fn() -> bool, first: bool) -> Result<Pcm, Error>;
    fn alive(&self) -> bool;
}

impl Speaker for yantrik_speaking::Worker {
    fn speak(&mut self, text: &str, valid: &dyn Fn() -> bool, first: bool) -> Result<Pcm, Error> {
        if first {
            yantrik_speaking::Worker::speak_first(self, text, valid)
        } else {
            yantrik_speaking::Worker::speak(self, text, valid)
        }
    }
    fn alive(&self) -> bool {
        self.is_alive()
    }
}

/// What the keeper asks of the outside: starting a worker (the ticket is asked while it loads), whether its files are there, memory.
pub struct Outside {
    pub start: Box<dyn Fn(&dyn Fn() -> bool) -> Result<Box<dyn Speaker>, Error> + Send + Sync>,
    pub files: Box<dyn Fn() -> bool + Send + Sync>,
    pub memory: Box<dyn Fn() -> Memory + Send + Sync>,
    /// False while the screen is locked or asked to lock, or in Private mode: a load or a sentence ends then.
    pub allowed: Box<dyn Fn() -> bool + Send + Sync>,
}

/// The times, as `aloud_pick` has them (a test gives shorter ones).
#[derive(Clone, Copy)]
pub struct Timing {
    pub retry_after: Duration,
    pub watch_every: Duration,
    /// How many times faster than the clock the worker's idleness counts (1; a test makes ten minutes pass in a moment).
    pub clock_speed: u32,
    /// The memory is read at most this often (once a second).
    pub memory_every: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { retry_after: aloud_pick::RETRY_AFTER, watch_every: Duration::from_millis(250), clock_speed: 1, memory_every: Duration::from_secs(1) }
    }
}

#[derive(Default)]
struct State {
    /// The worker, while it waits for a sentence.
    worker: Option<Box<dyn Speaker>>,
    /// A sentence is being made by a worker that is out.
    busy: bool,
    /// The number of the load that is under way.
    loading: Option<u64>,
    loads: u64,
    retired: Option<Retired>,
    /// The end of the last sound (the worker made one, or one of the answer stopped playing), or the load.
    last_sound: Option<Instant>,
    /// The last press: a turn is open for three minutes after it, whatever the answer does.
    pressed: Option<Instant>,
    /// How many sounds of the answer are playing now.
    playing: usize,
    /// A press came while a sentence was made: if the worker is gone when it is back, it is loaded again.
    want: bool,
    closing: bool,
    watching: bool,
}

pub struct Keeper {
    outside: Outside,
    timing: Timing,
    state: Mutex<State>,
    changed: Condvar,
    /// The memory as it was last looked at, and when: it is looked at once a second, not at every question.
    seen: Mutex<Option<(Instant, Memory)>>,
}

impl Keeper {
    pub fn new(outside: Outside, timing: Timing) -> Arc<Keeper> {
        Arc::new(Keeper { outside, timing, state: Mutex::new(State::default()), changed: Condvar::new(), seen: Mutex::new(None) })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The memory, looked at once in `memory_every` (a second) and not at every question and every tick of the watch.
    fn memory(&self) -> Memory {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, memory)) = *seen {
            if at.elapsed() < self.timing.memory_every {
                return memory;
            }
        }
        let memory = (self.outside.memory)();
        *seen = Some((Instant::now(), memory));
        memory
    }

    fn retired(&self, st: &State) -> bool {
        st.retired.as_ref().is_some_and(|r| r.at(Instant::now()))
    }

    /// Whether the worker could be loaded now: the files, the memory, and no failure in the last ten minutes.
    pub fn eligible(&self) -> bool {
        let st = self.lock();
        !st.closing && aloud_pick::may_load((self.outside.files)(), self.memory().available, self.retired(&st))
    }

    /// For the choice of a sentence: the files, the memory and the failure, the same as for loading.
    pub fn facts(&self, english: bool) -> aloud_pick::Facts {
        let st = self.lock();
        let held = st.worker.is_some() || st.busy || st.loading.is_some();
        aloud_pick::Facts { held, files: (self.outside.files)(), available: self.memory().available, english, retired: self.retired(&st) }
    }

    /// The person presses to speak (or asks to try the voice): load it now, beside the ears, on a thread of its own. Nothing happens
    /// where it is loaded or loading already, where it could not be loaded, or where the shell is ending.
    pub fn prepare(self: &Arc<Self>) {
        let mut st = self.lock();
        if st.closing || !(self.outside.allowed)() {
            return;
        }
        st.pressed = Some(Instant::now());
        if st.busy {
            // A sentence is made: the worker may be ended a moment later (the stop's grace). Remember the press.
            st.want = true;
            return;
        }
        if st.worker.is_some() || st.loading.is_some() {
            return;
        }
        if !aloud_pick::may_load((self.outside.files)(), self.memory().available, self.retired(&st)) {
            return;
        }
        self.start_loading(st);
    }

    fn start_loading(self: &Arc<Self>, mut st: MutexGuard<'_, State>) {
        st.loads += 1;
        let id = st.loads;
        st.loading = Some(id);
        drop(st);
        let keeper = self.clone();
        let spawned = std::thread::Builder::new().name("yos-aloud-load".into()).spawn(move || keeper.load(id));
        if spawned.is_err() {
            self.lock().loading = None;
        }
    }

    fn load(self: Arc<Self>, id: u64) {
        let ticket = || (self.outside.allowed)() && {
            let st = self.lock();
            !st.closing && st.loading == Some(id)
        };
        let started = (self.outside.start)(&ticket);
        let mut st = self.lock();
        if st.loading != Some(id) {
            return; // the shell ended meanwhile: whatever came is let go below
        }
        st.loading = None;
        match started {
            Ok(worker) if !st.closing => {
                st.worker = Some(worker);
                st.last_sound = Some(Instant::now());
                let watch = !std::mem::replace(&mut st.watching, true);
                drop(st);
                if watch {
                    self.clone().watch();
                }
            }
            Ok(_) => {}
            // A load that was stopped (the lock, the end) is no failure of the worker; any other is.
            Err(Error::Cancelled) => {}
            Err(_) => st.retired = Some(retired_now(self.timing)),
        }
        self.changed.notify_all();
    }

    fn watch(self: Arc<Self>) {
        let spawned = std::thread::Builder::new().name("yos-aloud-idle".into()).spawn({
            let keeper = self.clone();
            move || keeper.watch_loop()
        });
        if spawned.is_err() {
            self.lock().watching = false;
        }
    }

    fn watch_loop(&self) {
        loop {
            std::thread::sleep(self.timing.watch_every);
            let mut st = self.lock();
            if st.closing || (st.worker.is_none() && !st.busy && st.loading.is_none()) {
                st.watching = false;
                return;
            }
            let speed = self.timing.clock_speed;
            let since = |at: Option<Instant>| at.map_or(Duration::MAX, |t| t.elapsed().saturating_mul(speed));
            let (since_press, since_sound) = (since(st.pressed), since(st.last_sound));
            let memory = self.memory();
            if st.worker.is_some() && aloud_pick::let_go(memory.total, memory.available, st.playing > 0, since_press, since_sound) {
                let gone = st.worker.take();
                st.watching = false;
                drop(st);
                drop(gone); // its owner thread is joined here, never on the thread that draws
                self.changed.notify_all();
                return;
            }
        }
    }

    /// Whether a worker is there and waiting for a sentence.
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.lock().worker.is_some()
    }

    /// Wait for the worker, `limit` at most: true when it is ready. False at once where none is loading or out.
    pub fn wait_ready(&self, limit: Duration, live: &dyn Fn() -> bool) -> bool {
        let end = Instant::now() + limit;
        let mut st = self.lock();
        loop {
            if st.worker.is_some() {
                return true;
            }
            let now = Instant::now();
            // A worker that is out with a sentence is waited for as long as that sentence has (its own limit ends it); a load only so long.
            let out = st.busy && st.worker.is_none();
            if st.closing || (st.loading.is_none() && !st.busy) || (now >= end && !out) || !live() {
                return false;
            }
            st = self.changed.wait_timeout(st, (end - now).min(Duration::from_millis(20))).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// One sentence as sound. A failure retires the worker and keeps it from being tried for ten minutes (a stop that came from the
    /// lock or the end is no failure). `valid` is for the exchange: it does not end it when an answer is stopped, so that the worker lives on.
    pub fn speak(self: &Arc<Self>, text: &str, valid: &dyn Fn() -> bool, first: bool) -> Result<Pcm, Error> {
        let mut worker = {
            let mut st = self.lock();
            // The worker makes one sentence at a time: a sentence asked for while another is made waits for it (it is not refused).
            loop {
                if let Some(worker) = st.worker.take() {
                    st.busy = true;
                    break worker;
                }
                if st.closing || !st.busy {
                    return Err(Error::Unavailable);
                }
                if !(self.outside.allowed)() || !valid() {
                    return Err(Error::Cancelled);
                }
                st = self.changed.wait_timeout(st, Duration::from_millis(10)).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let ticket = || (self.outside.allowed)() && !self.lock().closing && valid();
        let result = worker.speak(text, &ticket, first);
        let mut st = self.lock();
        st.busy = false;
        if let Err(error) = &result {
            // A stop that came from the lock or the end is no failure of the worker, nor is a sentence that it could not make.
            if !matches!(error, Error::Cancelled | Error::Cannot) {
                st.retired = Some(retired_now(self.timing));
            }
        } else {
            st.last_sound = Some(Instant::now());
        }
        let well = matches!(result, Ok(_) | Err(Error::Cannot));
        let gone = if well && worker.alive() && !st.closing {
            st.worker = Some(worker);
            st.want = false;
            None
        } else {
            Some(worker)
        };
        // A press came while it was out and it is gone (ended for the stop): loaded again for the new turn.
        let again = gone.is_some() && std::mem::take(&mut st.want) && !st.closing && st.loading.is_none() && (self.outside.allowed)() && aloud_pick::may_load((self.outside.files)(), self.memory().available, self.retired(&st));
        if again {
            self.start_loading(st);
        } else {
            drop(st);
        }
        self.changed.notify_all();
        drop(gone); // joined here: the thread that makes the sound, never the one that draws
        result
    }

    /// The shell ends: the load is cancelled, the worker let go, and what is out is waited for, `limit` at most.
    pub fn end_all(&self, limit: Duration) {
        let end = Instant::now() + limit;
        let gone = {
            let mut st = self.lock();
            st.closing = true;
            st.loading = None;
            st.worker.take()
        };
        self.changed.notify_all();
        let (done, wait) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name("yos-aloud-end".into()).spawn(move || {
            drop(gone);
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(limit);
        let mut st = self.lock();
        while st.busy && Instant::now() < end {
            st = self.changed.wait_timeout(st, Duration::from_millis(10)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// A sound of the answer is playing: the worker is in use for as long as this lives, and is counted idle from the end of it.
pub struct Playing(Arc<Keeper>);

impl Keeper {
    pub fn playing(self: &Arc<Self>) -> Playing {
        self.lock().playing += 1;
        Playing(self.clone())
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let mut st = self.0.lock();
        st.playing = st.playing.saturating_sub(1);
        st.last_sound = Some(Instant::now());
    }
}

fn retired_now(timing: Timing) -> Retired {
    let mut retired = Retired::default();
    retired.from_for(Instant::now(), timing.retry_after);
    retired
}
