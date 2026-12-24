//! The mail sense's own clock (work-and-initiative design 4.4, 4.10).
//!
//! A thread named `yos-mail-sense`, started only while the mail sense's switch is `on` (at boot,
//! and by `allow_mail_sense`) and ended by a stop that wakes it. It sleeps on a condition variable
//! until the next sync is due, so it wakes for nothing in between; while Private mode or the lock
//! holds a due sync back it looks again every few seconds. Every five minutes, the first time 20 s after it starts, it calls
//! `mail_sense::sync_once()`: the mailbox is read by the mail service, in the background. It does
//! nothing in Private mode or while the session is locked, and it never touches the database.
//!
//! What a sync found is taken into the agenda by the companion worker, not here: the Think arm
//! calls [`on_think`] after the agenda's tick, which pumps if the wake flag is set. The flag is set
//! when the clock starts and after every sync that did not fail, whatever the counts were, and it is
//! taken *before* the pump runs, so a sync that ends during a pump is pumped at the next tick.
//!
//! No Slint timer and no post to the UI thread: the UI is not woken by any of this.

use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrik_companion::mail_sense::{self, PumpOutcome, SyncOutcome, Wake};

use crate::control_mail_sense::Switch;

/// How often the mailbox is read.
pub const EVERY: Duration = Duration::from_secs(5 * 60);
/// How long after the clock starts the first read is.
pub const FIRST: Duration = Duration::from_secs(20);
/// How often a sync held back by Private mode or the lock looks again.
pub const GATED_LOOK: Duration = Duration::from_secs(5);
/// The clock's thread name (at most 15 bytes, which is all Linux keeps).
pub const THREAD: &str = "yos-mail-sense";
/// How long a stop waits for a sync that is running: its call may take 60 s.
/// A sync is the service starting, a `describe`, a `sync` and a `describe` again (`mail_sense::SYNC_BOUND`),
/// and a stop waits for that and a little more.
pub const STOP_WAIT: Duration = Duration::from_secs(mail_sense::SYNC_BOUND.as_secs() + 5);

/// What the clock asks of the shell.
pub trait Ports: Send + Sync + 'static {
    /// Private mode or a locked session: nothing is synced.
    fn gated(&self) -> bool;
    /// Read the mailbox, as run `run` (what [`admit`](Self::admit) answered). `go` is asked between the calls:
    /// false, and nothing more is read.
    fn sync(&self, run: u64, go: &dyn Fn() -> bool) -> SyncOutcome;
    /// The door's run now. Called under the clock's lock, where the clock admits a call, so the call's run is
    /// fixed before any stop can end it.
    fn admit(&self) -> u64;
    /// The run ends: what a call admitted into it writes when it returns is dropped. Called under the
    /// clock's lock, in the same step that ends the clock's own run (one order for a stop: the epoch, and the
    /// door's run with it).
    fn end_run(&self);
    /// A sync said the index is off. `epoch` names the run that saw it.
    fn went_off(&self, epoch: u64);
    /// After a sync that read: read and judge the mails the worker listed (`mail_judge::work`), as run `run`.
    /// No database. A fake that does not judge leaves this as it is.
    fn judge(&self, _run: u64) {}
    fn first(&self) -> Duration {
        FIRST
    }
    fn every(&self) -> Duration {
        EVERY
    }
    fn gated_look(&self) -> Duration {
        GATED_LOOK
    }
}

#[derive(Default)]
struct St {
    /// The clock runs (a thread is, or is about to be, looking at the time).
    on: bool,
    /// Counts starts and stops: a result from an earlier run is not this run's.
    epoch: u64,
    /// The run (epoch) whose sync is in flight. A call clears only its own mark, so an old call that
    /// returns late cannot clear a newer run's.
    syncing: Option<u64>,
    pumping: Option<u64>,
    /// The worker listed new mails since the last read: the thread wakes for them once.
    listed: bool,
    ports: Option<Arc<dyn Ports>>,
}

pub struct Clock {
    st: Mutex<St>,
    cv: Condvar,
    pub(crate) wake: Wake,
}

fn lock(m: &Mutex<St>) -> std::sync::MutexGuard<'_, St> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Clock {
    pub fn new() -> Clock {
        Clock { st: Mutex::new(St::default()), cv: Condvar::new(), wake: Wake::new() }
    }

    pub fn running(&self) -> bool {
        lock(&self.st).on
    }

    pub fn epoch(&self) -> u64 {
        lock(&self.st).epoch
    }

    /// Start the thread, if it is not running. The wake flag is set: what the service holds is
    /// asked for at the first tick, whatever happened before.
    pub fn start(self: &Arc<Self>, ports: Arc<dyn Ports>) {
        let epoch = {
            let mut st = lock(&self.st);
            if st.on {
                return;
            }
            st.on = true;
            st.epoch += 1;
            st.listed = false;
            st.ports = Some(ports.clone());
            st.epoch
        };
        self.wake.raise();
        let me = self.clone();
        let spawned = std::thread::Builder::new().name(THREAD.into()).spawn(move || me.run(ports, epoch));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "could not start the mail sense clock");
            self.stop_if(epoch);
        }
    }

    /// Stop the clock, and wait for a sync or a pump that is running to end, or to be past its
    /// deadline (`limit`). What such a call returns after this changes nothing.
    pub fn stop_and_wait(&self, limit: Duration) {
        let mut st = lock(&self.st);
        if st.on {
            Self::end(&mut st);
        }
        self.cv.notify_all(); // the thread sleeping until the next sync wakes and ends
        let (mut st, _) = self.cv.wait_timeout_while(st, limit, |s| s.syncing.is_some() || s.pumping.is_some()).unwrap_or_else(|e| e.into_inner());
        // Past its deadline: a call still out is given up on. It clears only its own mark when it returns.
        st.syncing = None;
        st.pumping = None;
        drop(st);
        self.wake.take();
    }

    /// The one order for ending a run, under the lock: the clock's epoch, then the door's run.
    fn end(st: &mut St) {
        st.on = false;
        st.epoch += 1;
        if let Some(p) = st.ports.take() {
            p.end_run();
        }
    }

    /// Stop the clock if it is still the run `epoch`. True if this call stopped it.
    pub fn stop_if(&self, epoch: u64) -> bool {
        let mut st = lock(&self.st);
        if st.on && st.epoch == epoch {
            Self::end(&mut st);
            self.cv.notify_all();
            true
        } else {
            false
        }
    }

    fn current(&self, epoch: u64) -> bool {
        let st = lock(&self.st);
        st.on && st.epoch == epoch
    }

    /// The worker has listed mails nobody has tried to read (a pump's, or what waits after a start): they are read now, and not at the next sync five minutes on.
    pub fn listed(&self) {
        let mut st = lock(&self.st);
        if st.on {
            st.listed = true;
            self.cv.notify_all();
        }
    }

    /// Whether there is something to read since the last time this was asked, and the door's run to read it in.
    fn take_listed(&self, epoch: u64) -> Option<u64> {
        let mut st = lock(&self.st);
        let ours = st.on && st.epoch == epoch;
        (ours && std::mem::take(&mut st.listed)).then(|| st.ports.as_ref().map(|p| p.admit())).flatten()
    }

    /// The mails the worker listed are read now, in this thread, with no database. Each read runs under
    /// `mail_judge::guard`, whose panic hook keeps a panic's message off stderr (it can hold the text being
    /// read) and which counts it and goes on with the next mail. This catch is for what is outside a read,
    /// where the judge holds no text, and drops what it catches unread.
    fn judge(ports: &Arc<dyn Ports>, run: u64) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ports.judge(run)));
    }

    /// Sleep until `d` has passed, the worker has listed mails, or the run ends. False: the run ended.
    fn sleep(&self, epoch: u64, d: Duration) -> bool {
        let st = lock(&self.st);
        let (st, _) = self.cv.wait_timeout_while(st, d, |s| s.on && s.epoch == epoch && !s.listed).unwrap_or_else(|e| e.into_inner());
        st.on && st.epoch == epoch
    }

    fn run(&self, ports: Arc<dyn Ports>, epoch: u64) {
        let mut next = Instant::now() + ports.first();
        loop {
            // Taken also while gated, or the sleeps below would not sleep: the sync after the gate opens reads them.
            if let Some(run) = self.take_listed(epoch) {
                if !ports.gated() {
                    Self::judge(&ports, run);
                }
            }
            let now = Instant::now();
            if now < next {
                if !self.sleep(epoch, next - now) {
                    return;
                }
                continue;
            }
            if !self.current(epoch) {
                return;
            }
            if ports.gated() {
                // Held back by Private mode or the lock: look again in a few seconds, not at once.
                if !self.sleep(epoch, ports.gated_look()) {
                    return;
                }
                continue;
            }
            let admitted;
            // A failed sync is tried again at the next interval, not sooner.
            next = Instant::now() + ports.every();
            {
                let mut st = lock(&self.st);
                if !(st.on && st.epoch == epoch) {
                    return;
                }
                st.syncing = Some(epoch);
                admitted = ports.admit();
            }
            let go = || self.current(epoch) && !ports.gated();
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ports.sync(admitted, &go))).unwrap_or_else(|_| {
                tracing::warn!("mail sense: a sync panicked; the next interval tries again");
                SyncOutcome::Failed
            });
            let still_ours = {
                let mut st = lock(&self.st);
                if st.syncing == Some(epoch) {
                    st.syncing = None;
                }
                self.cv.notify_all();
                let ours = st.on && st.epoch == epoch;
                // Inside the check: an old sync's result cannot raise a newer run's flag or reset its count.
                if ours && !matches!(found, SyncOutcome::Off | SyncOutcome::Skipped) {
                    self.wake.after_sync(found);
                }
                ours
            };
            if !still_ours {
                // It began before a stop and ended after it: its result is dropped.
                return;
            }
            match found {
                SyncOutcome::Off => {
                    // The index was switched off behind the shell's back: the clock stops, the mirror says off.
                    ports.went_off(epoch);
                    return;
                }
                // Held back between its two calls: due again as soon as the gate opens.
                SyncOutcome::Skipped => next = Instant::now(),
                _ => {}
            }
            // What an earlier pass could not finish. What this sync found is listed by the worker's next turn.
            if matches!(found, SyncOutcome::Synced { .. }) && self.current(epoch) {
                Self::judge(&ports, admitted);
            }
        }
    }

    /// The Think arm's pump: if the clock runs and the wake flag is set (taken first), run `run`,
    /// and let the flag know how it went. Nothing is called when the clock is off.
    pub fn pump_if_running(&self, run: impl FnOnce(u64) -> PumpOutcome) -> Option<PumpOutcome> {
        let (epoch, admitted) = {
            let mut st = lock(&self.st);
            if !st.on || !self.wake.take() {
                return None;
            }
            let admitted = st.ports.as_ref()?.admit();
            st.pumping = Some(st.epoch);
            (st.epoch, admitted)
        };
        let outcome = run(admitted);
        let mut st = lock(&self.st);
        if st.pumping == Some(epoch) {
            st.pumping = None;
        }
        self.cv.notify_all();
        if st.on && st.epoch == epoch {
            self.wake.after_pump(&outcome);
        }
        Some(outcome)
    }
}

impl Default for Clock {
    fn default() -> Self {
        Clock::new()
    }
}

/// The shell's one clock.
pub fn clock() -> &'static Arc<Clock> {
    static CLOCK: OnceLock<Arc<Clock>> = OnceLock::new();
    CLOCK.get_or_init(|| Arc::new(Clock::new()))
}

/// The shell's own ports: Private mode and the lock, the door's `sync_once`, and the mirror.
pub struct Shell;

impl Ports for Shell {
    fn gated(&self) -> bool {
        // The clock asks the switch before each sync: only `on` with nothing owed reads mail, so a state that cannot
        // be read (or is not certain) means no sync.
        crate::private_mode::is_on() || crate::session_lock::is_locked() || crate::control_mail_sense::mirror() != Switch::On
    }
    fn sync(&self, run: u64, go: &dyn Fn() -> bool) -> SyncOutcome {
        mail_sense::sync_once(run, go)
    }
    fn admit(&self) -> u64 {
        mail_sense::current_run()
    }
    fn end_run(&self) {
        mail_sense::forget();
    }
    fn went_off(&self, epoch: u64) {
        crate::control_mail_sense::machine().behind_our_back(epoch);
    }
    fn judge(&self, run: u64) {
        crate::mail_judge_shell::work(run);
    }
}

/// Start the clock (idempotent).
pub fn start() {
    clock().start(Arc::new(Shell));
}

/// Stop it and wait for a call that is running. Ending the clock's run ends the door's with it, under the
/// clock's lock (`Clock::end`): what a call admitted before this writes when it returns is dropped.
pub fn stop() {
    clock().stop_and_wait(STOP_WAIT);
}

/// Whether the pump may be asked for at all: the switch is on and the session is not locked.
pub fn pump_allowed(mirror: Switch, locked: bool) -> bool {
    mirror == Switch::On && !locked
}

/// The Think arm's call, after the agenda's tick. With the switch off this is two reads and no call.
pub fn on_think(conn: &Connection) {
    // With the switch off, the cards of mail still showing are taken away (a cheap check of a marker file).
    crate::mail_judge_shell::off_turn();
    if !pump_allowed(crate::control_mail_sense::mirror(), crate::session_lock::is_locked()) {
        return;
    }
    let now = chrono::Local::now().timestamp() as f64;
    let switches = yantrik_companion::agenda::Switches { private: crate::private_mode::is_on(), enabled: crate::agenda_tick::brain_on() };
    clock().pump_if_running(|run| mail_sense::pump_once(run, conn, now, switches));
    // What the clock thread read is written, and a card is posted for what matters (`mail_judge::turn`).
    crate::mail_judge_shell::on_think(conn, now, switches.private, switches.enabled);
    if yantrik_companion::mail_judge::MEMORY.fresh() {
        clock().listed();
    }
}

/// The bridge's one call at start: nothing while the switch is off; otherwise the clock, and a
/// switch left half-changed is settled on what the service says (off the calling thread).
pub fn start_at_boot() {
    if crate::control_mail_sense::mirror() == Switch::Off && !crate::control_mail_sense::cleanup_due() {
        return;
    }
    let spawned = std::thread::Builder::new().name("yos-mail-boot".into()).spawn(|| crate::control_mail_sense::machine().settle_at_start());
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "could not settle the mail sense switch");
    }
}

/// The worker's turn for what the shell asked of it (a command on its queue, so an idle worker answers at
/// once; and the Think arm calls it too, so a request that was not answered is). A count asked for is made now;
/// a cleanup asked for is checked against the file under the change lock (off, `pending`, the same generation)
/// and then done; one left pending with the switch off is finished here. With nothing asked and nothing pending
/// it makes no call.
pub fn on_worker_turn(conn: &Connection) {
    mail_sense::serve_count(conn);
    let machine = crate::control_mail_sense::machine();
    if mail_sense::serve_cleanup(conn, |generation, run| machine.serve_cleanup(generation, run)) {
        return;
    }
    machine.serve_pending(|| mail_sense::remove_unseen(conn));
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
