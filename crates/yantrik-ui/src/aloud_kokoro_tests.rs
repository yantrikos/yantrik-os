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
    /// The worker answers that it cannot make the sentence (it is well).
    pub(crate) speak_cannot: AtomicBool,
    /// Whether each sentence that was asked was asked as the first of an answer, in order, with its text.
    pub(crate) asked: std::sync::Mutex<Vec<(String, bool)>>,
    pub(crate) memory_reads: AtomicUsize,
    /// What is available once a worker has been let go (0: nothing changes): the memory that it held is free again.
    pub(crate) frees: AtomicU64,
    /// The worker dies at this many sentences asked (0: never).
    pub(crate) die_at: AtomicUsize,
}

struct Fake(Arc<World>);
impl Speaker for Fake {
    fn speak(&mut self, text: &str, valid: &dyn Fn() -> bool, first: bool) -> Result<Vec<u8>, Error> {
        let asked = {
            let mut asked = self.0.asked.lock().unwrap();
            asked.push((text.to_string(), first));
            asked.len()
        };
        if asked == self.0.die_at.load(SeqCst) {
            return Err(Error::Stopped);
        }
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
        if self.0.speak_cannot.load(SeqCst) {
            return Err(Error::Cannot);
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
        if self.0.frees.load(SeqCst) != 0 {
            self.0.available.store(self.0.frees.load(SeqCst), SeqCst);
        }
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
        speak_cannot: false.into(),
        asked: Default::default(),
        memory_reads: 0.into(),
        frees: 0.into(),
        die_at: 0.into(),
    })
}

pub(crate) fn keeper(w: &Arc<World>, retry_ms: u64, speed: u32) -> Arc<Keeper> {
    keeper_reading(w, retry_ms, speed, Duration::ZERO)
}

/// As `keeper`, with the memory read at most once in `memory_every` (the others read it at every look, so that a test can change it).
pub(crate) fn keeper_reading(w: &Arc<World>, retry_ms: u64, speed: u32, memory_every: Duration) -> Arc<Keeper> {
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
            memory: Box::new(move || {
                c.memory_reads.fetch_add(1, SeqCst);
                Memory { total: c.total.load(SeqCst), available: c.available.load(SeqCst) }
            }),
            allowed: Box::new(move || d.allowed.load(SeqCst)),
        },
        Timing { retry_after: Duration::from_millis(retry_ms), watch_every: Duration::from_millis(5), clock_speed: speed, memory_every },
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
    w.available.store(GIB * 3 / 2 - 1, SeqCst);
    k.prepare();
    w.available.store(GIB * 3 / 2, SeqCst);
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
    assert_eq!(k.speak("Hello", &|| true, false).unwrap(), [1, 0, 5, 0]);
    assert!(k.ready(), "a worker that answered stays");
    w.speak_error.store(true, SeqCst);
    assert_eq!(k.speak("Hello", &|| true, false), Err(Error::Stopped));
    assert!(!k.ready());
    assert_eq!(w.dropped.load(SeqCst), 1, "retired, and joined where the sentence was made");
    assert_eq!(k.speak("Again", &|| true, false), Err(Error::Unavailable));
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
    assert!(k.speak("Hello", &|| true, false).is_ok() && k.ready());
    // The lock: the sentence ends at once, the worker is let go, and nobody is blamed.
    let w2 = w.clone();
    let lock = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        w2.allowed.store(false, SeqCst);
    });
    w.speak_takes.store(5000, SeqCst);
    let began = Instant::now();
    assert_eq!(k.speak("Hello", &|| true, false), Err(Error::Cancelled));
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
    assert!(k.speak("Hello", &|| true, false).is_ok());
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
    let sentence = std::thread::spawn(move || k2.speak("Hello", &|| true, false));
    std::thread::sleep(Duration::from_millis(30));
    let began = Instant::now();
    k.end_all(Duration::from_secs(1));
    assert!(began.elapsed() < Duration::from_millis(900), "the sentence is ended by the end itself: {:?}", began.elapsed());
    assert_eq!(sentence.join().unwrap(), Err(Error::Cancelled));
    assert_eq!(w.dropped.load(SeqCst), 1);
}

#[test]
fn it_stays_while_a_turn_is_open_so_an_answer_that_comes_late_still_finds_it() {
    // 8 GiB: kept 15 s. A press loaded it; the mind takes 40 s (a thousand times faster: 40 ms): it is there. With no answer at all it
    // goes after three minutes.
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    std::thread::sleep(Duration::from_millis(60));
    assert!(k.ready(), "40 s after the press, with no answer yet");
    wait_for("three minutes with no answer", || !k.ready());
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn a_press_again_keeps_it_for_another_turn() {
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(100)); // 100 s each: more than the three minutes in all
        k.prepare();
        assert!(k.ready());
    }
    assert_eq!(w.starts.load(SeqCst), 1, "one load for the five presses");
}

#[test]
fn a_sound_that_plays_is_use_and_the_time_is_counted_from_the_end_of_it() {
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    // A long sentence plays for 300 ms (300 s at a thousand times): the three minutes of the press and the 15 s are both past.
    let playing = k.playing();
    std::thread::sleep(Duration::from_millis(300));
    assert!(k.ready(), "let go in the middle of an answer");
    drop(playing);
    // 15 s are counted from the end of it, not from the load: 5 ms (5 s) after, it is still there.
    std::thread::sleep(Duration::from_millis(5));
    assert!(k.ready(), "counted from the load, not from the end of the sound");
    wait_for("then it goes", || !k.ready());
}

#[test]
fn a_press_while_a_sentence_is_made_is_remembered_and_the_worker_that_is_ended_for_the_stop_is_loaded_again() {
    let w = world();
    w.speak_takes.store(5000, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    let (k2, began) = (k.clone(), Instant::now());
    // The press stops the answer: the sentence that is out is ended a moment later (the grace), and the worker with it.
    let sentence = std::thread::spawn(move || k2.speak("Hello", &|| began.elapsed() < Duration::from_millis(60), false));
    std::thread::sleep(Duration::from_millis(20));
    k.prepare(); // the new press, while the sentence is made
    assert_eq!(sentence.join().unwrap(), Err(Error::Cancelled));
    wait_for("loaded again for the new turn", || k.ready());
    assert_eq!(w.starts.load(SeqCst), 2);
}

#[test]
fn a_press_while_a_sentence_is_made_and_the_worker_that_stays_loads_nothing_more() {
    let w = world();
    w.speak_takes.store(60, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    let k2 = k.clone();
    let sentence = std::thread::spawn(move || k2.speak("Hello", &|| true, false));
    std::thread::sleep(Duration::from_millis(20));
    k.prepare();
    assert!(sentence.join().unwrap().is_ok());
    std::thread::sleep(Duration::from_millis(40));
    assert!(k.ready());
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn a_sentence_that_cannot_be_made_is_an_answer_and_costs_that_sentence_only() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    w.speak_cannot.store(true, SeqCst);
    assert_eq!(k.speak("Hello", &|| true, false), Err(Error::Cannot));
    assert!(k.ready(), "the worker is well and stays");
    assert!(k.eligible(), "not ten minutes for one sentence");
    w.speak_cannot.store(false, SeqCst);
    assert!(k.speak("Hello", &|| true, false).is_ok());
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn the_first_sentence_is_asked_as_the_first_and_a_worker_in_use_counts_as_held() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    assert!(!k.facts(true).held);
    k.prepare();
    assert!(k.facts(true).held, "loading");
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    assert!(k.facts(true).held, "ready");
}

#[test]
fn the_memory_is_looked_at_once_a_second_not_at_every_question_and_every_tick() {
    let w = world();
    // A second is a quarter of a second here; the watch looks every 5 ms.
    let k = keeper_reading(&w, 600_000, 1, Duration::from_millis(250));
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    for _ in 0..20 {
        k.eligible();
        k.facts(true);
    }
    std::thread::sleep(Duration::from_millis(500));
    let reads = w.memory_reads.load(SeqCst);
    assert!(reads <= 6, "{reads} readings in about three quarters of a second");
    assert!(reads >= 1);
}

#[test]
fn the_three_minutes_of_a_press_count_only_until_a_sound_of_that_turn_has_ended() {
    // 8 GiB: kept 15 s after the last sound. The answer was said at once (a thousand times faster: 15 s are 15 ms); the three minutes of
    // the press (180 ms) are not waited for.
    let w = world();
    w.total.store(8 * GIB, SeqCst);
    let k = keeper(&w, 600_000, 1000);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    drop(k.playing());
    let began = Instant::now();
    wait_for("it goes 15 s after the sound", || !k.ready());
    assert!(began.elapsed() < Duration::from_millis(120), "it stayed {:?} (166 s of 180) after the last sound", began.elapsed());
}

#[test]
fn a_press_while_the_old_worker_is_ended_asks_for_the_memory_when_it_has_ended_not_before() {
    // The old worker holds the memory: 1 GiB is free until it is ended, 8 GiB after. The memory is looked at once in a moment.
    let w = world();
    w.speak_takes.store(5000, SeqCst);
    w.frees.store(8 * GIB, SeqCst);
    let k = keeper_reading(&w, 600_000, 1, Duration::from_millis(200));
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    w.available.store(GIB, SeqCst);
    std::thread::sleep(Duration::from_millis(250)); // the last look says 1 GiB
    let (k2, began) = (k.clone(), Instant::now());
    let sentence = std::thread::spawn(move || k2.speak("Hello", &|| began.elapsed() < Duration::from_millis(40), false));
    std::thread::sleep(Duration::from_millis(10));
    k.prepare();
    assert_eq!(sentence.join().unwrap(), Err(Error::Cancelled));
    wait_for("loaded again, with the memory that the old worker gave back", || k.ready());
    assert_eq!(w.starts.load(SeqCst), 2);
}

#[test]
fn a_worker_that_is_loaded_is_eligible_whatever_is_free_now() {
    let w = world();
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    w.available.store(GIB, SeqCst); // what it holds is no longer free; above the pressure that lets it go
    assert!(k.eligible(), "the row said Lessac while Heart spoke");
    w.files.store(false, SeqCst);
    assert!(!k.eligible(), "but not without its files");
}

#[test]
fn a_worker_that_is_out_is_not_waited_for_beyond_the_limit_and_the_wait_never_runs_hot() {
    let w = world();
    w.speak_takes.store(300, SeqCst);
    let k = keeper(&w, 600_000, 1);
    k.prepare();
    assert!(k.wait_ready(Duration::from_secs(2), &|| true));
    let k2 = k.clone();
    let out = std::thread::spawn(move || k2.speak("Hello", &|| true, false));
    std::thread::sleep(Duration::from_millis(20));
    let looks = AtomicUsize::new(0);
    let began = Instant::now();
    assert!(!k.wait_ready(Duration::from_millis(100), &|| {
        looks.fetch_add(1, SeqCst);
        true
    }));
    assert!(began.elapsed() < Duration::from_millis(200), "{:?}", began.elapsed());
    assert!(looks.load(SeqCst) <= 10, "{} looks in 100 ms: one in 20 ms at most", looks.load(SeqCst));
    assert!(out.join().unwrap().is_ok());
}
