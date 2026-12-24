//! The clock over fake ports: no service, no network, no database.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use yantrik_companion::mail_sense::{PumpOutcome, PumpStop, SyncOutcome};

use super::*;

struct P {
    gated: AtomicBool,
    syncs: AtomicUsize,
    answer: Mutex<SyncOutcome>,
    off_seen: Mutex<Vec<u64>>,
    /// A sync that has begun says so here and waits for a release there.
    entered: Mutex<Option<Sender<()>>>,
    hold: Mutex<Option<Receiver<()>>>,
    every: Duration,
    runs: AtomicUsize,
    ended: AtomicUsize,
    /// The run each sync was given.
    given: Mutex<Vec<u64>>,
    /// The run each read of the listed mails was given.
    judged: Mutex<Vec<u64>>,
}

impl P {
    fn new(answer: SyncOutcome, every: Duration) -> Arc<P> {
        Arc::new(P {
            gated: AtomicBool::new(false),
            syncs: AtomicUsize::new(0),
            answer: Mutex::new(answer),
            off_seen: Mutex::new(Vec::new()),
            entered: Mutex::new(None),
            hold: Mutex::new(None),
            every,
            runs: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
            given: Mutex::new(Vec::new()),
            judged: Mutex::new(Vec::new()),
        })
    }
    fn n(&self) -> usize {
        self.syncs.load(Ordering::SeqCst)
    }
}

impl Ports for P {
    fn gated(&self) -> bool {
        self.gated.load(Ordering::SeqCst)
    }
    fn sync(&self, run: u64, _go: &dyn Fn() -> bool) -> SyncOutcome {
        self.given.lock().unwrap().push(run);
        self.syncs.fetch_add(1, Ordering::SeqCst);
        if let Some(tx) = self.entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        if let Some(rx) = self.hold.lock().unwrap().take() {
            let _ = rx.recv();
        }
        *self.answer.lock().unwrap()
    }
    fn admit(&self) -> u64 {
        self.runs.fetch_add(1, Ordering::SeqCst) as u64 + 1
    }
    fn end_run(&self) {
        self.ended.fetch_add(1, Ordering::SeqCst);
    }
    fn judge(&self, run: u64) {
        self.judged.lock().unwrap().push(run);
    }
    fn went_off(&self, epoch: u64) {
        self.off_seen.lock().unwrap().push(epoch);
    }
    fn first(&self) -> Duration {
        Duration::from_millis(50)
    }
    fn every(&self) -> Duration {
        self.every
    }
    fn gated_look(&self) -> Duration {
        Duration::from_millis(50)
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn outcome(stop: PumpStop) -> PumpOutcome {
    PumpOutcome { stop, batches: 0, taken: 0, acked: 0, unreadable: 0 }
}

/// The start sets the flag, the first sync is 20 s after it (here 50 ms), and a sync that did not
/// fail sets the flag, whatever the counts were.
#[test]
fn the_start_sets_the_flag_and_a_sync_that_did_not_fail_sets_it_again() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 0 }, Duration::from_secs(300));
    assert!(!clock.running() && !clock.wake.is_raised());
    clock.start(p.clone());
    assert!(clock.running() && clock.wake.is_raised(), "the start sets the flag");
    assert!(clock.wake.take());
    assert_eq!(p.n(), 0, "the first sync is not at once");
    until("the first sync", || p.n() == 1);
    until("the flag", || clock.wake.is_raised());
    clock.stop_and_wait(Duration::from_secs(2));
    assert!(!clock.running());
}

/// 10. In Private mode or while locked: no sync. It goes on when the gate opens.
#[test]
fn a_gated_clock_does_not_sync() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 0 }, Duration::from_secs(300));
    p.gated.store(true, Ordering::SeqCst);
    clock.start(p.clone());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(p.n(), 0, "gated: no sync");
    p.gated.store(false, Ordering::SeqCst);
    until("a sync once open", || p.n() == 1);
    clock.stop_and_wait(Duration::from_secs(2));
    assert!(pump_allowed(Switch::On, false));
    assert!(!pump_allowed(Switch::On, true), "locked: no pump");
    for s in [Switch::Off, Switch::TurningOn, Switch::TurningOff] {
        assert!(!pump_allowed(s, false), "{s:?}");
    }
}

/// 11. A sync that fails sets no flag and is tried again at the next interval, not sooner;
/// `Restarted` sets the flag and does not stop the clock.
#[test]
fn a_failed_sync_waits_for_the_next_interval_and_a_restart_does_not_stop_the_clock() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Failed, Duration::from_millis(500));
    clock.start(p.clone());
    let _ = clock.wake.take();
    until("the failed sync", || p.n() == 1);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(p.n(), 1, "not sooner than the interval");
    assert!(!clock.wake.is_raised(), "a failure sets no flag");
    until("the next interval", || p.n() == 2);
    *p.answer.lock().unwrap() = SyncOutcome::Restarted;
    until("the restarted sync", || p.n() == 3);
    until("its flag", || clock.wake.is_raised());
    assert!(clock.running(), "Restarted is not Off");
    clock.stop_and_wait(Duration::from_secs(2));
}

/// 12. The index switched off behind the shell's back: the clock stops, and the shell is told.
#[test]
fn a_sync_that_says_off_stops_the_clock_and_tells_the_shell() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Off, Duration::from_secs(300));
    clock.start(p.clone());
    let epoch = clock.epoch();
    until("went off", || !p.off_seen.lock().unwrap().is_empty());
    assert_eq!(*p.off_seen.lock().unwrap(), [epoch]);
    // The shell stops the clock for that run (`Machine::behind_our_back`); a later run is not touched.
    assert!(clock.stop_if(epoch) || !clock.running());
    assert!(!clock.running());
    assert!(!clock.stop_if(epoch), "a stopped run is stopped once");
}

/// 3. A stop waits for a sync that is running, and the result of one that began before the stop
/// changes nothing; after the stop a tick makes no call.
#[test]
fn a_stop_waits_for_a_running_sync_and_what_it_returns_changes_nothing() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 7 }, Duration::from_secs(300));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    *p.entered.lock().unwrap() = Some(entered_tx);
    *p.hold.lock().unwrap() = Some(release_rx);
    clock.start(p.clone());
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("the sync began");
    let _ = clock.wake.take();
    let stopped = Arc::new(AtomicBool::new(false));
    let (c, s) = (clock.clone(), stopped.clone());
    let stopper = std::thread::spawn(move || {
        c.stop_and_wait(Duration::from_secs(10));
        s.store(true, Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!stopped.load(Ordering::SeqCst), "the stop is waiting for the sync");
    release_tx.send(()).unwrap();
    stopper.join().unwrap();
    assert!(!clock.running());
    std::thread::sleep(Duration::from_millis(150));
    assert!(!clock.wake.is_raised(), "the sync that returned after the stop changed nothing");
    assert_eq!(p.n(), 1);
    // After the stop a tick makes no call.
    let mut called = false;
    let out = clock.pump_if_running(|_| {
        called = true;
        outcome(PumpStop::Empty)
    });
    assert!(out.is_none() && !called);
}

/// A stop that is not answered in time does not wait for ever.
#[test]
fn a_stop_gives_up_waiting_when_the_sync_is_past_its_deadline() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Failed, Duration::from_secs(300));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel::<()>();
    *p.entered.lock().unwrap() = Some(entered_tx);
    *p.hold.lock().unwrap() = Some(release_rx);
    clock.start(p.clone());
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let t = Instant::now();
    clock.stop_and_wait(Duration::from_millis(200));
    assert!(t.elapsed() < Duration::from_secs(2) && !clock.running());
    drop(release_tx);
}

/// 7, 11. The flag is taken before the pump runs: a sync that ends during it survives an `Empty`; a
/// budget, a deadline and a failure ask again; five failures in a row stop the asking.
#[test]
fn the_flag_is_taken_first_and_a_pump_asks_again_only_when_it_has_cause() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 0 }, Duration::from_secs(300));
    p.gated.store(true, Ordering::SeqCst); // the clock's own sync does not set the flag during this test
    clock.start(p);
    // No flag, no pump.
    let _ = clock.wake.take();
    assert!(clock.pump_if_running(|_| panic!("no flag: no pump")).is_none());
    clock.wake.raise();
    let seen = Mutex::new(None);
    let out = clock.pump_if_running(|_| {
        *seen.lock().unwrap() = Some(clock.wake.is_raised());
        clock.wake.raise(); // a sync ends while the pump runs
        outcome(PumpStop::Empty)
    });
    assert!(out.is_some());
    assert_eq!(*seen.lock().unwrap(), Some(false), "taken before the pump ran");
    assert!(clock.wake.is_raised(), "an Empty pump leaves the flag as it now is");
    for stop in [PumpStop::Budget, PumpStop::Deadline, PumpStop::Failed] {
        clock.wake.raise();
        clock.pump_if_running(|_| outcome(stop));
        assert!(clock.wake.is_raised(), "{stop:?} asks again");
    }
    // Four failures were not enough to stop; the fifth in a row is.
    clock.wake.raise();
    clock.pump_if_running(|_| outcome(PumpStop::Empty)); // resets the count
    for _ in 0..4 {
        clock.wake.raise();
        clock.pump_if_running(|_| outcome(PumpStop::Failed));
        assert!(clock.wake.is_raised());
    }
    clock.wake.raise();
    clock.pump_if_running(|_| outcome(PumpStop::Failed));
    assert!(!clock.wake.is_raised(), "five in a row: no more asking until the next sync");
    clock.stop_and_wait(Duration::from_secs(2));
}

/// 1. Off means nothing: the boot call returns before it reads or starts anything when the mirror
/// is off, and the Think arm's call is two reads.
#[test]
fn the_wiring_does_nothing_while_the_switch_is_off() {
    let src = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let boot = src.split("pub fn start_at_boot()").nth(1).unwrap();
    let head = boot.split('}').next().unwrap();
    assert!(head.contains("mirror() == Switch::Off"), "the boot call looks at the mirror first");
    let think = src.split("pub fn on_think").nth(1).unwrap().split("let now").next().unwrap();
    assert!(think.contains("pump_allowed("), "the Think arm asks the mirror before anything");
    let bridge = include_str!("../bridge.rs");
    assert_eq!(bridge.matches("crate::mail_tick::start_at_boot()").count(), 1, "the bridge starts it in one place");
    assert_eq!(bridge.matches("crate::mail_tick::on_think(").count(), 1, "and pumps in one place, in the Think arm");
    assert!(!clock().running(), "no thread is started by loading the shell");
}

/// 5 (round 2). A sync from an earlier run that returns after a stop and a new start changes nothing of the
/// new run: no flag, and it does not end the new run.
#[test]
fn a_sync_from_an_earlier_run_changes_nothing_of_the_new_run() {
    let clock = Arc::new(Clock::new());
    let old = P::new(SyncOutcome::Synced { more: false, new_signals: 9 }, Duration::from_secs(300));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    *old.entered.lock().unwrap() = Some(entered_tx);
    *old.hold.lock().unwrap() = Some(release_rx);
    clock.start(old.clone());
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    clock.stop_and_wait(Duration::from_millis(100)); // gives up on the old call
    assert!(!clock.running());
    let fresh = P::new(SyncOutcome::Synced { more: false, new_signals: 0 }, Duration::from_secs(300));
    fresh.gated.store(true, Ordering::SeqCst); // the new run syncs nothing in this test
    clock.start(fresh.clone());
    assert!(clock.wake.take(), "the new run's start set its flag");
    release_tx.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert!(clock.running(), "the old call did not end the new run");
    assert!(!clock.wake.is_raised(), "and set no flag for it");
    assert_eq!(fresh.n(), 0);
    clock.stop_and_wait(Duration::from_secs(2));
}

/// 7 (round 2). The thread sleeps on the condition variable, not in a 50 ms loop: a stop wakes it at once
/// even when the next sync is minutes away, and a gated one looks again at its own pace.
#[test]
fn the_clock_sleeps_until_the_next_sync_and_a_stop_wakes_it() {
    struct Slow(Arc<AtomicUsize>);
    impl Ports for Slow {
        fn gated(&self) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            true
        }
        fn sync(&self, _run: u64, _go: &dyn Fn() -> bool) -> SyncOutcome {
            SyncOutcome::Failed
        }
        fn admit(&self) -> u64 {
            0
        }
        fn end_run(&self) {}
        fn went_off(&self, _epoch: u64) {}
        fn first(&self) -> Duration {
            Duration::from_millis(10)
        }
        fn gated_look(&self) -> Duration {
            Duration::from_millis(400)
        }
    }
    let looks = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(Clock::new());
    clock.start(Arc::new(Slow(looks.clone())));
    std::thread::sleep(Duration::from_millis(900));
    let n = looks.load(Ordering::SeqCst);
    assert!((1..=4).contains(&n), "a gated clock looked {n} times in 0.9 s");
    let t = Instant::now();
    clock.stop_and_wait(Duration::from_secs(5));
    assert!(t.elapsed() < Duration::from_millis(300), "a stop does not wait for the next look");
    // Waiting for a far-off first sync is a sleep, and a stop ends it at once.
    struct Far;
    impl Ports for Far {
        fn gated(&self) -> bool {
            false
        }
        fn sync(&self, _run: u64, _go: &dyn Fn() -> bool) -> SyncOutcome {
            SyncOutcome::Failed
        }
        fn admit(&self) -> u64 {
            0
        }
        fn end_run(&self) {}
        fn went_off(&self, _epoch: u64) {}
    }
    clock.start(Arc::new(Far));
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    clock.stop_and_wait(Duration::from_secs(5));
    assert!(t.elapsed() < Duration::from_millis(300) && !clock.running());
}

/// Walk of 24 December 2026: a mail that was fetched waited five minutes for the next sync before it was read.
#[test]
fn mails_the_worker_listed_are_read_at_once_and_only_once() {
    let far = Duration::from_secs(600);
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 1 }, far);
    let clock = Arc::new(Clock::new());
    clock.listed(); // before a start it is nothing
    clock.start(p.clone());
    let reads = || p.judged.lock().unwrap().len();
    until("the read after the first sync", || reads() == 1);
    clock.listed();
    until("the read of what was listed", || reads() == 2);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((reads(), p.n()), (2, 1), "once, and no sync for it");
    // Private mode or the lock: nothing is read, and the thread sleeps as before.
    p.gated.store(true, Ordering::SeqCst);
    clock.listed();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(reads(), 2);
    clock.stop_and_wait(Duration::from_secs(5));
    clock.listed();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(reads(), 2, "nothing after a stop");
}

/// 5 (round 3). A call is admitted into the run that is current under the clock's lock, and a stop ends
/// the clock's run and the door's together, once; and the stop waits as long as a sync can take.
#[test]
fn a_stop_ends_the_clocks_run_and_the_doors_together_and_waits_long_enough() {
    let clock = Arc::new(Clock::new());
    let p = P::new(SyncOutcome::Synced { more: false, new_signals: 0 }, Duration::from_secs(300));
    clock.start(p.clone());
    until("the sync", || p.n() == 1);
    assert_eq!(*p.given.lock().unwrap(), [1], "the sync was given the run it was admitted into");
    assert_eq!(p.ended.load(Ordering::SeqCst), 0);
    clock.stop_and_wait(Duration::from_secs(2));
    assert_eq!(p.ended.load(Ordering::SeqCst), 1, "the door's run ended with the clock's");
    clock.stop_and_wait(Duration::from_secs(2));
    assert_eq!(p.ended.load(Ordering::SeqCst), 1, "a stop of a stopped clock ends nothing twice");
    assert!(STOP_WAIT >= mail_sense::SYNC_BOUND, "the stop waits for every call a sync can make");
    assert_eq!(mail_sense::SYNC_BOUND, mail_sense::SYNC_TIMEOUT * mail_sense::SYNC_CALLS + mail_sense::ENSURE_BOUND);
}
