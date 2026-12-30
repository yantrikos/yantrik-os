use crate::aloud_kokoro::*;
use crate::aloud_memory::Memory;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yantrik_speaking::Error;

const GIB: u64 = 1 << 30;

/// A stand-in for the real worker and for everything outside the keeper.
pub(crate) struct World {
    pub(crate) starts: AtomicUsize,
    pub(crate) start_takes: AtomicU64, // ms
    pub(crate) start_fails: AtomicBool,
    pub(crate) start_hangs: AtomicBool, // until its ticket turns false
    pub(crate) files: AtomicBool,
    pub(crate) available: AtomicU64,
    pub(crate) total: AtomicU64,
    pub(crate) allowed: AtomicBool,
    pub(crate) speak_error: AtomicBool,
    pub(crate) speak_takes: AtomicU64, // ms
    pub(crate) dropped: AtomicUsize,
}

struct Fake(Arc<World>);
impl Speaker for Fake {
    fn speak(&mut self, text: &str, valid: &dyn Fn() -> bool) -> Result<Vec<u8>, Error> {
        let end = Instant::now() + Duration::from_millis(self.0.speak_takes.load(SeqCst));
        while Instant::now() < end {
            if !valid() {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if self.0.speak_error.load(SeqCst) {
            return Err(Error::Stopped);
        }
        Ok(vec![1, 0, text.len() as u8, 0])
    }
    fn alive(&self) -> bool {
        !self.0.speak_error.load(SeqCst)
    }
}
impl Drop for Fake {
    fn drop(&mut self) {
        self.0.dropped.fetch_add(1, SeqCst);
    }
}

pub(crate) fn world() -> Arc<World> {
    Arc::new(World {
        starts: 0.into(),
        start_takes: 0.into(),
        start_fails: false.into(),
        start_hangs: false.into(),
        files: true.into(),
        available: (8 * GIB).into(),
        total: (16 * GIB).into(),
        allowed: true.into(),
        speak_error: false.into(),
        speak_takes: 0.into(),
        dropped: 0.into(),
    })
}

pub(crate) fn keeper(w: &Arc<World>, retry_ms: u64, speed: u32) -> Arc<Keeper> {
    let (a, b, c, d, e) = (w.clone(), w.clone(), w.clone(), w.clone(), w.clone());
    Keeper::new(
        Outside {
            start: Box::new(move |ticket| {
                a.starts.fetch_add(1, SeqCst);
                let end = Instant::now() + Duration::from_millis(a.start_takes.load(SeqCst));
                while Instant::now() < end || a.start_hangs.load(SeqCst) {
                    if !ticket() {
                        return Err(Error::Cancelled);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                if a.start_fails.load(SeqCst) {
                    return Err(Error::Stopped);
                }
                Ok(Box::new(Fake(a.clone())))
            }),
            files: Box::new(move || b.files.load(SeqCst)),
            memory: Box::new(move || Memory { total: c.total.load(SeqCst), available: c.available.load(SeqCst) }),
            allowed: Box::new(move || d.allowed.load(SeqCst)),
        },
        Timing { retry_after: Duration::from_millis(retry_ms), watch_every: Duration::from_millis(5), clock_speed: speed },
    )
    .tap(|_| drop(e))
}
trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&Self)) -> Self {
        f(&self);
        self
    }
}
impl<T> Tap for T {}

pub(crate) fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn nothing_is_loaded_until_the_person_presses_to_speak() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(w.starts.load(SeqCst), 0, "nothing at sign-in");
    assert!(!k.ready());
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn a_press_while_it_loads_or_is_loaded_starts_no_second_one() {
    let w = world();
    w.start_takes.store(80, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    k.prepare();
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn a_worker_that_is_slow_is_waited_for_only_so_long_and_is_there_for_the_next_answer() {
    let w = world();
    w.start_takes.store(300, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    let began = Instant::now();
    assert!(!k.wait_ready(Duration::from_millis(60), &|| true), "this answer goes to Piper");
    assert!(began.elapsed() < Duration::from_millis(250), "{:?}", began.elapsed());
    assert!(k.wait_ready(Duration::from_secs(3), &|| true), "the next answer finds it");
}

#[test]
fn a_stop_ends_the_wait_and_a_wait_with_nothing_loading_is_no_wait() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    let began = Instant::now();
    assert!(!k.wait_ready(Duration::from_secs(5), &|| true), "nothing is loading");
    assert!(began.elapsed() < Duration::from_millis(200));
    w.start_hangs.store(true, SeqCst);
    k.prepare();
    let began = Instant::now();
    assert!(!k.wait_ready(Duration::from_secs(5), &|| began.elapsed() < Duration::from_millis(50)));
    assert!(began.elapsed() < Duration::from_secs(1));
    k.end_all(Duration::from_secs(2));
}

#[test]
fn without_its_files_the_memory_or_after_a_failure_nothing_is_loaded() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    w.files.store(false, SeqCst);
    k.prepare();
    w.files.store(true, SeqCst);
    w.available.store(2 * GIB - 1, SeqCst);
    k.prepare();
    w.available.store(2 * GIB, SeqCst);
    w.allowed.store(false, SeqCst);
    k.prepare();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(w.starts.load(SeqCst), 0);
    assert!(!k.ready());
    w.allowed.store(true, SeqCst);
    assert!(k.eligible());
}

#[test]
fn a_worker_that_fails_to_start_is_tried_again_after_the_wait_and_not_at_every_press() {
    let w = world();
    w.start_fails.store(true, SeqCst);
    let k = keeper(&w, 150, 1);
    k.prepare();
    wait_for("the failed start", || w.starts.load(SeqCst) == 1 && !k.eligible());
    k.prepare();
    k.prepare();
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(w.starts.load(SeqCst), 1, "not at every press");
    assert!(k.facts(true).retired);
    w.start_fails.store(false, SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    assert!(k.eligible());
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
}

#[test]
fn a_sentence_that_fails_retires_the_worker_and_the_rest_is_not_its_to_say() {
    let w = world();
    let k = keeper(&w, 200, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    assert_eq!(k.speak("Hello", &|| true).unwrap(), [1, 0, 5, 0]);
    assert!(k.ready(), "a worker that answered stays");
    w.speak_error.store(true, SeqCst);
    assert_eq!(k.speak("Hello", &|| true), Err(Error::Stopped));
    assert!(!k.ready());
    assert_eq!(w.dropped.load(SeqCst), 1, "retired, and joined where the sentence was made");
    assert_eq!(k.speak("Again", &|| true), Err(Error::Unavailable));
    assert!(!k.eligible(), "not tried for the wait");
    std::thread::sleep(Duration::from_millis(220));
    assert!(k.eligible());
}

#[test]
fn a_stop_while_a_sentence_is_made_is_no_failure_and_one_from_the_lock_ends_the_sentence_without_blame() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    // The answer was stopped: the exchange goes on, the sound comes, the worker is back.
    w.speak_takes.store(60, SeqCst);
    assert!(k.speak("Hello", &|| true).is_ok() && k.ready());
    // The lock: the sentence ends at once, the worker is let go, and nobody is blamed.
    let w2 = w.clone();
    let lock = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        w2.allowed.store(false, SeqCst);
    });
    w.speak_takes.store(5000, SeqCst);
    let began = Instant::now();
    assert_eq!(k.speak("Hello", &|| true), Err(Error::Cancelled));
    lock.join().unwrap();
    assert!(began.elapsed() < Duration::from_secs(2));
    w.allowed.store(true, SeqCst);
    assert!(k.eligible(), "no ten minutes for the lock");
}

#[test]
fn the_lock_during_a_load_cancels_it_and_blames_nobody() {
    let w = world();
    w.start_hangs.store(true, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    wait_for("the start", || w.starts.load(SeqCst) == 1);
    w.allowed.store(false, SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    w.allowed.store(true, SeqCst);
    assert!(!k.ready() && k.eligible());
}

#[test]
fn it_is_let_go_when_idle_under_pressure_and_never_while_a_sentence_is_out() {
    // Idle: 15 s with 8 GiB, seen a thousand times faster.
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    wait_for("idle release", || !k.ready());
    wait_for("dropped", || w.dropped.load(SeqCst) == 1);
    // With 16 GiB it is kept ten minutes: not let go after a quarter second at a thousand times.
    let w = world();
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    std::thread::sleep(Duration::from_millis(250));
    assert!(k.ready());
    // Pressure: at once.
    w.available.store(GIB / 2, SeqCst);
    wait_for("pressure release", || !k.ready());
    // A sentence that is out is not taken from under it.
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    w.speak_takes.store(200, SeqCst);
    let k = keeper(&w, 600_000, 100_000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    assert!(k.speak("Hello", &|| true).is_ok());
}

#[test]
fn the_end_of_the_shell_lets_go_cancels_a_load_waits_for_a_sentence_and_nothing_loads_after() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    k.end_all(Duration::from_secs(2));
    assert!(!k.ready());
    assert_eq!(w.dropped.load(SeqCst), 1);
    k.prepare();
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(w.starts.load(SeqCst), 1, "nothing after the end");
    // A load that is under way is cancelled, and a late worker is let go.
    let w = world();
    w.start_hangs.store(true, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    wait_for("the start", || w.starts.load(SeqCst) == 1);
    let began = Instant::now();
    k.end_all(Duration::from_secs(1));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert!(!k.ready());
}

#[test]
fn the_end_waits_for_a_sentence_that_is_out_for_the_limit_and_no_longer() {
    let w = world();
    w.speak_takes.store(5000, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    let k2 = k.clone();
    let sentence = std::thread::spawn(move || k2.speak("Hello", &|| true));
    std::thread::sleep(Duration::from_millis(30));
    let began = Instant::now();
    k.end_all(Duration::from_secs(1));
    assert!(began.elapsed() < Duration::from_millis(900), "the sentence is ended by the end itself: {:?}", began.elapsed());
    assert_eq!(sentence.join().unwrap(), Err(Error::Cancelled));
    assert_eq!(w.dropped.load(SeqCst), 1);
}
