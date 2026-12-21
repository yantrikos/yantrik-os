//! The mail sense's own clock (work-and-initiative design 4.4, 4.10).
//!
//! A thread named `yos-mail-sense`, started only while the mail sense's switch is `on` (at boot,
//! and by `allow_mail_sense`) and ended by a stop flag, looked at every 50 ms like the brief's
//! clock (`brief_tick`). Every five minutes, the first time 20 s after it starts, it calls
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
/// How finely the loop looks at its stop flag.
const LOOK: Duration = Duration::from_millis(50);
/// The clock's thread name (at most 15 bytes, which is all Linux keeps).
pub const THREAD: &str = "yos-mail-sense";
/// How long a stop waits for a sync that is running: its call may take 60 s.
pub const STOP_WAIT: Duration = Duration::from_secs(65);

/// What the clock asks of the shell.
pub trait Ports: Send + Sync + 'static {
    /// Private mode or a locked session: nothing is synced.
    fn gated(&self) -> bool;
    fn sync(&self) -> SyncOutcome;
    /// A sync said the index is off. `epoch` names the run that saw it.
    fn went_off(&self, epoch: u64);
    fn first(&self) -> Duration {
        FIRST
    }
    fn every(&self) -> Duration {
        EVERY
    }
}

#[derive(Default)]
struct St {
    /// The clock runs (a thread is, or is about to be, looking at the time).
    on: bool,
    /// Counts starts and stops: a result from an earlier run is not this run's.
    epoch: u64,
    syncing: bool,
    pumping: bool,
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
            st.on = false;
            st.epoch += 1;
        }
        let (mut st, _) = self.cv.wait_timeout_while(st, limit, |s| s.syncing || s.pumping).unwrap_or_else(|e| e.into_inner());
        st.syncing = false;
        st.pumping = false;
        drop(st);
        self.wake.take();
    }

    /// Stop the clock if it is still the run `epoch`. True if this call stopped it.
    pub fn stop_if(&self, epoch: u64) -> bool {
        let mut st = lock(&self.st);
        if st.on && st.epoch == epoch {
            st.on = false;
            st.epoch += 1;
            true
        } else {
            false
        }
    }

    fn current(&self, epoch: u64) -> bool {
        let st = lock(&self.st);
        st.on && st.epoch == epoch
    }

    fn run(&self, ports: Arc<dyn Ports>, epoch: u64) {
        let mut next = Instant::now() + ports.first();
        loop {
            std::thread::sleep(LOOK);
            if !self.current(epoch) {
                return;
            }
            if Instant::now() < next || ports.gated() {
                continue;
            }
            // A failed sync is tried again at the next interval, not sooner.
            next = Instant::now() + ports.every();
            {
                let mut st = lock(&self.st);
                if !(st.on && st.epoch == epoch) {
                    return;
                }
                st.syncing = true;
            }
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ports.sync())).unwrap_or_else(|_| {
                tracing::warn!("mail sense: a sync panicked; the next interval tries again");
                SyncOutcome::Failed
            });
            let still_ours = {
                let mut st = lock(&self.st);
                st.syncing = false;
                self.cv.notify_all();
                st.on && st.epoch == epoch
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
                other => self.wake.after_sync(other),
            }
        }
    }

    /// The Think arm's pump: if the clock runs and the wake flag is set (taken first), run `run`,
    /// and let the flag know how it went. Nothing is called when the clock is off.
    pub fn pump_if_running(&self, run: impl FnOnce() -> PumpOutcome) -> Option<PumpOutcome> {
        let epoch = {
            let mut st = lock(&self.st);
            if !st.on || !self.wake.take() {
                return None;
            }
            st.pumping = true;
            st.epoch
        };
        let outcome = run();
        let mut st = lock(&self.st);
        st.pumping = false;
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
        crate::private_mode::is_on() || crate::session_lock::is_locked()
    }
    fn sync(&self) -> SyncOutcome {
        mail_sense::sync_once()
    }
    fn went_off(&self, epoch: u64) {
        crate::control_mail_sense::machine().behind_our_back(epoch);
    }
}

/// Start the clock (idempotent).
pub fn start() {
    clock().start(Arc::new(Shell));
}

/// Stop it and wait for a call that is running.
pub fn stop() {
    clock().stop_and_wait(STOP_WAIT);
}

/// Whether the pump may be asked for at all: the switch is on and the session is not locked.
pub fn pump_allowed(mirror: Switch, locked: bool) -> bool {
    mirror == Switch::On && !locked
}

/// The Think arm's call, after the agenda's tick. With the switch off this is two reads and no call.
pub fn on_think(conn: &Connection) {
    if !pump_allowed(crate::control_mail_sense::mirror(), crate::session_lock::is_locked()) {
        return;
    }
    let now = chrono::Local::now().timestamp() as f64;
    let switches = yantrik_companion::agenda::Switches { private: crate::private_mode::is_on(), enabled: crate::agenda_tick::brain_on() };
    clock().pump_if_running(|| mail_sense::pump_once(conn, now, switches));
}

/// The bridge's one call at start: nothing while the switch is off; otherwise the clock, and a
/// switch left half-changed is settled on what the service says (off the calling thread).
pub fn start_at_boot() {
    if crate::control_mail_sense::mirror() == Switch::Off {
        return;
    }
    let spawned = std::thread::Builder::new().name("yos-mail-boot".into()).spawn(|| crate::control_mail_sense::machine().settle_at_start());
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "could not settle the mail sense switch");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
