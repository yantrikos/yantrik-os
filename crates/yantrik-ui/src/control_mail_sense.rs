//! The mail sense's switch (work-and-initiative design 4.4, "It is off until the person turns it
//! on"; #1828).
//!
//! The truth is the mail service's: `email.adapter_set_enabled`. The shell keeps a mirror of it in
//! its settings (`wire::settings::mail_sense`) with four values, `off`, `turning_on`, `on` and
//! `turning_off`. **With the mirror at `off` the shell makes no call to the mail service at all**,
//! not at start and not at rest, and does not start it.
//!
//! A change writes the intent first (`turning_on` / `turning_off`), then calls the service, then
//! writes the result. If the reply is lost or the save fails, the next start finds an intent, asks
//! the service once (`adapter_describe`) and settles the mirror on what it says, so a mirror at
//! `off` never sits beside a live index. One lock serialises the changes.
//!
//! Two actions, built like `control_research`: `allow_mail_sense` is `sensitive` and on
//! `ALWAYS_ASKED`, so every mode but full bypass raises a card; **in full bypass, which asks
//! nothing, it is refused**: the switch is the person's, in Settings. `stop_mail_sense` is
//! `standard` and needs no card: it lets less out. Stopping stops the clock (`mail_tick`) first,
//! waits for a sync or pump that is running, then switches the service off, which clears its index.
//!
//! **Off removes what the person never saw** (#1863). Once the service has confirmed Off (the explicit stop,
//! the reconciliation at start, an Off found behind the shell's back) every mail entry the person was never
//! shown and never acted on is removed from the companion's database, with its evidence and receipts, by the
//! companion worker on its own connection (`mail_sense::request_cleanup`). `forget()` never deletes: it also
//! runs when the clock fails to start. The order is the one the commit lock built: the run and the pumps'
//! generation end (`forget()`), the commit lock is passed through, and only then is the cleanup asked for.
//! Before the mirror is written `off` the cleanup's intent (`mail_sense_cleanup = pending`) is on disk, and
//! it stays until the transaction has committed; a start that finds it retries (idempotent). **On is
//! refused while it is pending**, and a stop holds the change lock until the cleanup has answered or given
//! up, so the cleanup of an old run can never delete a new run's rows. A machine that was already off when
//! this landed has its rows swept once, at its first start, without calling the service.
//!
//! `describe shell` shows where it stands under `settings.mail_sense`: counts, a time, one bool and
//! allow-listed words. No account id, address, subject or error text.

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface};
use yantrik_companion::mail_sense;

pub const ALLOW: &str = "allow_mail_sense";
pub const STOP: &str = "stop_mail_sense";

/// Said when a call arrives with no card the person pressed (full bypass).
pub const REFUSED: &str = "Turn this on in Settings: it is yours to turn on.";

/// The mirror's four values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Off,
    TurningOn,
    On,
    TurningOff,
}

impl Switch {
    pub fn word(self) -> &'static str {
        match self {
            Switch::Off => "off",
            Switch::TurningOn => "turning_on",
            Switch::On => "on",
            Switch::TurningOff => "turning_off",
        }
    }

    /// An empty or unknown word is `off`: the shell has not been told otherwise.
    pub fn parse(word: &str) -> Switch {
        match word {
            "turning_on" => Switch::TurningOn,
            "on" => Switch::On,
            "turning_off" => Switch::TurningOff,
            _ => Switch::Off,
        }
    }
}

/// Where the cleanup of what the person never saw stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    /// Never swept: a machine from before the cleanup existed (or a fresh one).
    Unswept,
    /// Off is confirmed and the removal has not committed: kept until it has.
    Pending,
    Done,
}

impl Cleanup {
    pub fn word(self) -> &'static str {
        match self {
            Cleanup::Unswept => "",
            Cleanup::Pending => "pending",
            Cleanup::Done => "done",
        }
    }

    pub fn parse(word: &str) -> Cleanup {
        match word {
            "pending" => Cleanup::Pending,
            "done" => Cleanup::Done,
            _ => Cleanup::Unswept,
        }
    }
}

/// Where the mirror is kept.
pub trait Store: Send + Sync {
    fn read(&self) -> Switch;
    /// Err: the save failed (the live copy may still have changed).
    fn write(&self, s: Switch) -> Result<(), String>;
    fn cleanup(&self) -> Cleanup;
    /// Err: the save failed.
    fn set_cleanup(&self, c: Cleanup) -> Result<(), String>;
}

/// The companion worker's removal of what the person never saw.
pub trait Cleaner: Send + Sync {
    /// Ask the worker to remove it and wait (bounded) for its answer: the number of entries removed. Err:
    /// the worker did not answer in time or the transaction failed; nothing was removed or it is not known.
    /// Never called with the commit lock held.
    fn run(&self) -> Result<usize, ()>;
}

/// What a stop did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped {
    pub switch: Switch,
    /// How many entries the cleanup removed; `None` when it could not finish (it stays pending).
    pub removed: Option<usize>,
}

/// Said when On is asked for while the cleanup of the last Off has not finished.
pub const CLEANING: &str = "The last time the mail sense was turned off, removing the notes from mail you had not seen has not finished yet. It finishes by itself; try again in a moment.";

/// The mail service's switch.
pub trait Service: Send + Sync {
    /// One `adapter_describe`.
    fn is_enabled(&self) -> Result<bool, ()>;
    /// `adapter_set_enabled`: what the service now holds.
    fn set_enabled(&self, on: bool) -> Result<bool, ()>;
    /// The cached stats are no longer true.
    fn forget(&self) {}
}

/// The clock.
pub trait Hand: Send + Sync {
    fn start(&self);
    /// Stop it, and wait for a sync or pump that is running to end or to be past its deadline.
    fn stop_and_wait(&self);
    /// Stop it if it is still run `epoch`: true if this call did.
    fn stop_if(&self, epoch: u64) -> bool;
}

/// The mode, asked at the change.
pub trait Gate: Send + Sync {
    fn full_bypass(&self) -> bool;
}

pub struct Machine {
    store: Box<dyn Store>,
    gate: Box<dyn Gate>,
    service: Box<dyn Service>,
    hand: Box<dyn Hand>,
    cleaner: Box<dyn Cleaner>,
    /// One change at a time.
    change: Mutex<()>,
}

impl Machine {
    pub fn new(store: Box<dyn Store>, service: Box<dyn Service>, hand: Box<dyn Hand>, gate: Box<dyn Gate>, cleaner: Box<dyn Cleaner>) -> Machine {
        Machine { store, gate, service, hand, cleaner, change: Mutex::new(()) }
    }

    /// The cleanup the last Off began has not committed.
    pub fn cleanup(&self) -> Cleanup {
        self.store.cleanup()
    }

    /// Run the removal now (the change lock is held by the caller, and the service is confirmed off and
    /// `forget()` has run): the number removed, with the intent cleared; or `None`, with the intent kept.
    fn clean(&self) -> Option<usize> {
        match self.cleaner.run() {
            Ok(n) => {
                if self.store.set_cleanup(Cleanup::Done).is_err() {
                    tracing::warn!("mail sense: the cleanup is done but could not be recorded; it will be asked again");
                }
                tracing::info!(removed = n, "mail sense: notes from unseen mail removed");
                Some(n)
            }
            Err(()) => {
                tracing::warn!("mail sense: the notes from unseen mail were not removed; the cleanup stays pending");
                None
            }
        }
    }

    /// The Think arm's turn, on the companion worker with its connection (`run` removes on it): a cleanup
    /// that is pending while the mirror says off is finished here, without waiting for a restart. Skipped
    /// while a change is in progress (it owns the change lock, and is itself waiting for this worker).
    pub fn serve_pending(&self, run: impl FnOnce() -> Result<usize, ()>) -> Option<usize> {
        let _one = match self.change.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        if self.store.read() != Switch::Off || self.store.cleanup() != Cleanup::Pending {
            return None;
        }
        let n = run().ok()?;
        let _ = self.store.set_cleanup(Cleanup::Done);
        Some(n)
    }

    /// Whether a start has cleanup to do while the mirror says off.
    pub fn cleanup_due(&self) -> bool {
        self.store.read() == Switch::Off && self.store.cleanup() != Cleanup::Done
    }

    fn one_change(&self) -> std::sync::MutexGuard<'_, ()> {
        self.change.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mirror(&self) -> Switch {
        self.store.read()
    }

    /// Settle on what the service says, after a change whose result is not known.
    fn settle(&self) -> Option<Switch> {
        match self.service.is_enabled() {
            Ok(true) => {
                let _ = self.store.write(Switch::On);
                self.hand.start();
                Some(Switch::On)
            }
            Ok(false) => {
                // The reconciliation found the service off: the same end as a confirmed stop.
                let _ = self.finish_off();
                Some(Switch::Off)
            }
            Err(()) => None,
        }
    }

    /// Turn it on: the intent, the service, the result, the clock.
    pub fn allow(&self) -> Result<Switch, String> {
        let _one = self.one_change();
        // The mode is asked here, inside the lock, before anything is written: a stop in progress may have
        // held this change for a long time, and the mode can have moved to full bypass meanwhile.
        if self.gate.full_bypass() {
            return Err(REFUSED.to_string());
        }
        // The cleanup of the last Off holds On until it has committed: it must never delete a new run's rows.
        if self.store.cleanup() == Cleanup::Pending {
            return Err(CLEANING.to_string());
        }
        if self.store.read() == Switch::On {
            self.hand.start();
            return Ok(Switch::On);
        }
        // Nothing has been done yet: if the intent cannot be kept, nothing is.
        self.store.write(Switch::TurningOn).map_err(|_| "The setting could not be saved, so the mail sense was not turned on.".to_string())?;
        match self.service.set_enabled(true) {
            Ok(true) => {
                let _ = self.store.write(Switch::On);
                self.hand.start();
                Ok(Switch::On)
            }
            // The service answered that it is off: it refused, and nothing is running.
            Ok(false) => {
                let _ = self.store.write(Switch::Off);
                self.service.forget();
                Err("The mail service did not turn the mail sense on.".into())
            }
            // No answer: the service may or may not have taken it. Ask once; if it cannot be asked
            // the intent stays, and the next start settles it.
            Err(()) => match self.settle() {
                Some(Switch::On) => Ok(Switch::On),
                Some(_) => Err("The mail service did not turn the mail sense on.".into()),
                None => Err("The mail service did not answer; the mail sense will settle at the next start.".into()),
            },
        }
    }

    /// Turn it off: the intent, the clock (and what it is doing), the service, the result.
    ///
    /// Off wins. The clock is stopped before anything is asked of the service and is never started again
    /// here: a stop the service did not confirm leaves the mirror at `turning_off`, nothing more is read
    /// from this side, and the person is told the index is still there until the service answers. The next
    /// start completes it ([`Machine::settle_at_start`]).
    pub fn stop(&self) -> Result<Switch, String> {
        self.stop_counted().map(|s| s.switch)
    }

    /// [`Machine::stop`], saying how many notes the cleanup removed.
    pub fn stop_counted(&self) -> Result<Stopped, String> {
        let _one = self.one_change();
        if self.store.read() == Switch::Off {
            // Off: nothing runs and the service is not called. A cleanup left over is finished.
            let removed = if self.store.cleanup() == Cleanup::Done { Some(0) } else { self.clean() };
            return Ok(Stopped { switch: Switch::Off, removed });
        }
        // A lost intent does not keep the person from stopping it. The mirror then still says `on` while the
        // clock is stopped; if the service is switched off the result is written `off` below, and if it is
        // not, the next start runs the clock again and its first sync answers `Off` or finds the index on,
        // and the person is told the stop was not confirmed.
        let _ = self.store.write(Switch::TurningOff);
        self.hand.stop_and_wait();
        let unconfirmed = || {
            "Nothing more is read from here, but the mail service has not confirmed that its index is gone: it is still there until the service answers. Try again."
                .to_string()
        };
        match self.service.set_enabled(false) {
            Ok(false) => self.finish_off(),
            Ok(true) => Err(unconfirmed()),
            // No answer: ask once. Only an answer that says off ends it; anything else is not confirmed.
            Err(()) => match self.service.is_enabled() {
                Ok(false) => self.finish_off(),
                _ => Err(unconfirmed()),
            },
        }
    }

    /// The service has confirmed Off. In this order: the cleanup's intent on disk (if it cannot be kept the
    /// mirror stays at `turning_off` and the next start completes this), the mirror, `forget()` (the run and
    /// the pumps' generation end, the commit lock is passed through: a commit that won is seen by the removal,
    /// one that lost rolled back), then the removal, with no lock held that a writer or the worker waits on.
    fn finish_off(&self) -> Result<Stopped, String> {
        if self.store.cleanup() != Cleanup::Pending {
            self.store
                .set_cleanup(Cleanup::Pending)
                .map_err(|_| "The mail sense is off, but the setting that remembers to remove the notes from mail you had not seen could not be saved. Try again.".to_string())?;
        }
        let _ = self.store.write(Switch::Off);
        self.service.forget();
        Ok(Stopped { switch: Switch::Off, removed: self.clean() })
    }

    /// At the shell's start: off means nothing; on means the clock; `turning_on` is settled on what the
    /// service says, with one `adapter_describe`; `turning_off` is completed (the service is told off
    /// again), never settled to on.
    pub fn settle_at_start(&self) {
        let _one = self.one_change();
        match self.store.read() {
            // Off: the service is not called. A cleanup left pending (a crash, a worker that was not there) is
            // retried; a machine from before it existed is swept once. Both are local.
            Switch::Off => {
                if self.store.cleanup() != Cleanup::Done {
                    self.clean();
                }
            }
            Switch::On => self.hand.start(),
            Switch::TurningOn => {
                self.settle();
            }
            Switch::TurningOff => {
                if self.service.set_enabled(false) == Ok(false) {
                    let _ = self.finish_off();
                }
            }
        }
    }

    /// A sync said the index is off while the mirror said on: the clock is stopped (if it is still
    /// the run `epoch`) and the mirror is written off.
    pub fn behind_our_back(&self, epoch: u64) {
        let _one = self.one_change();
        if self.hand.stop_if(epoch) {
            let _ = self.finish_off();
            tracing::warn!("the mail index was switched off behind the shell; the mail sense is off");
        }
    }
}

// ---- the shell's own parts ---------------------------------------------------------------------

struct Settings;

impl Store for Settings {
    fn read(&self) -> Switch {
        Switch::parse(&crate::wire::settings::mail_sense())
    }
    fn write(&self, s: Switch) -> Result<(), String> {
        crate::wire::settings::set_mail_sense(s.word())
    }
    fn cleanup(&self) -> Cleanup {
        Cleanup::parse(&crate::wire::settings::mail_sense_cleanup())
    }
    fn set_cleanup(&self, c: Cleanup) -> Result<(), String> {
        crate::wire::settings::set_mail_sense_cleanup(c.word())
    }
}

/// The companion worker, asked through the door; it answers at its next Think turn.
struct Worker;

/// How long a stop waits for the worker's turn (the Think arm runs every minute): longer than that, and the
/// cleanup stays pending and the Think arm finishes it by itself.
const CLEANUP_WAIT: std::time::Duration = std::time::Duration::from_secs(75);

impl Cleaner for Worker {
    fn run(&self) -> Result<usize, ()> {
        mail_sense::request_cleanup(CLEANUP_WAIT)
    }
}

struct Desktop;

impl Gate for Desktop {
    fn full_bypass(&self) -> bool {
        full_bypass()
    }
}

struct Door;

impl Service for Door {
    fn is_enabled(&self) -> Result<bool, ()> {
        mail_sense::is_enabled()
    }
    fn set_enabled(&self, on: bool) -> Result<bool, ()> {
        mail_sense::set_enabled(on)
    }
    fn forget(&self) {
        mail_sense::forget();
    }
}

struct Tick;

impl Hand for Tick {
    fn start(&self) {
        crate::mail_tick::start();
    }
    fn stop_and_wait(&self) {
        crate::mail_tick::stop();
    }
    fn stop_if(&self, epoch: u64) -> bool {
        crate::mail_tick::clock().stop_if(epoch)
    }
}

pub fn machine() -> &'static Arc<Machine> {
    static MACHINE: OnceLock<Arc<Machine>> = OnceLock::new();
    MACHINE.get_or_init(|| Arc::new(Machine::new(Box::new(Settings), Box::new(Door), Box::new(Tick), Box::new(Desktop), Box::new(Worker))))
}

/// The mirror, read from the settings.
pub fn mirror() -> Switch {
    Switch::parse(&crate::wire::settings::mail_sense())
}

/// Where the cleanup of the last Off stands, from the settings.
pub fn cleanup() -> Cleanup {
    Cleanup::parse(&crate::wire::settings::mail_sense_cleanup())
}

/// Off with a cleanup still to do (pending, or never swept): the shell's start must look at it.
pub fn cleanup_due() -> bool {
    mirror() == Switch::Off && cleanup() != Cleanup::Done
}

/// What `describe shell` says under `settings.mail_sense`. `cleanup: "pending"` sits beside `switch` while
/// the removal of what the person never saw has not committed.
pub fn status() -> Value {
    with_cleanup(status_for(mirror(), crate::mail_tick::clock().running(), &mail_sense::stats()), cleanup())
}

/// `cleanup: "pending"` beside `switch`, only while the removal has not committed.
pub fn with_cleanup(mut said: Value, c: Cleanup) -> Value {
    if c == Cleanup::Pending {
        said["cleanup"] = json!("pending");
    }
    said
}

/// With the switch off: two fields, and nothing read from the service.
pub fn status_for(switch: Switch, running: bool, stats: &mail_sense::Stats) -> Value {
    if switch == Switch::Off {
        return json!({ "switch": "off", "running": false });
    }
    let mut said = json!({
        "switch": switch.word(),
        "running": running,
        "accounts": stats.accounts,
        "last_sync": stats.last_sync,
        "trouble": stats.trouble,
        "vouching": stats.vouching,
        "last_pump": stats.last_pump.map(|p| json!({ "at": p.at, "taken": p.taken, "acked": p.acked, "unreadable": p.unreadable, "stop": p.stop })),
    });
    // How many notes an Off would remove now: a count, and absent when it could not be read, never a guess.
    if let (Some(n), Some(o)) = (stats.unseen, said.as_object_mut()) {
        o.insert("unseen".into(), json!(n));
    }
    said
}

fn allow_spec() -> Action {
    Action::new(
        ALLOW,
        "Turn the mail sense on. In the background, every five minutes, the OS reads the headers of the mail in your accounts (who wrote, the subject, when; not the message) through the mail service, keeps an index of them on this machine, and notes new mail in its agenda. It shows you nothing, answers nothing, sends nothing and calls no model on its own. It is off until you turn it on. Stop mail sense turns it off again and deletes the index. It is yours to turn on, in Settings: it asks every time, and it is refused where nothing can be asked",
    )
    .risk("sensitive")
    // The person allows it on a card in every mode but full bypass, and no rule covers it.
    .always_asks()
}

fn stop_spec() -> Action {
    Action::new(
        STOP,
        "Stops mail checks, clears the mail index and removes the notes from mail you have not seen or acted on. The mail itself is not touched. It sends nothing and asks nothing",
    )
    .risk("standard")
}

/// Only a call that spent a card the person pressed may turn it on, and never in full bypass: a card
/// allowed in Ask and spent after the mode moved to full bypass is refused too.
pub fn pressed(card: Option<&str>, full_bypass: bool) -> Result<(), String> {
    match card {
        Some(c) if !c.is_empty() && !full_bypass => Ok(()),
        _ => Err(REFUSED.to_string()),
    }
}

/// The mode now.
fn full_bypass() -> bool {
    crate::mind_mode::current() == crate::mind_mode::Mode::Bypass
}

fn answer(done: Result<Switch, String>) -> Result<Value, String> {
    done.map(|s| json!({ "switch": s.word(), "mail_sense": status() }))
}

/// A stop's answer: the number of notes removed, or `cleanup: "pending"` when it could not finish.
fn answer_stop(done: Result<Stopped, String>) -> Result<Value, String> {
    done.map(|s| {
        let mut said = json!({ "switch": s.switch.word(), "mail_sense": status() });
        match s.removed {
            Some(n) => said["removed"] = json!(n),
            None => said["cleanup"] = json!("pending"),
        }
        said
    })
}

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface
        .action(allow_spec(), |_| {
            // Read here, on the dispatch's thread: the answer is made on a worker that has no dispatch.
            let card = yantrik_app_runtime::grant_id::granted_request_id();
            pressed(card.as_deref(), full_bypass())?;
            // And again where it is done: the mode may have moved while the answer waited for a worker.
            answer_later(move || {
                pressed(card.as_deref(), full_bypass())?;
                answer(machine().allow())
            })
                .map(|()| json!({ "answering": "off the UI thread" }))
                .map_err(|_| "the shell has no worker free to answer this; ask again".to_string())
        })
        .action(stop_spec(), |_| {
            answer_later(|| answer_stop(machine().stop_counted()))
                .map(|()| json!({ "answering": "off the UI thread" }))
                .map_err(|_| "the shell has no worker free to answer this; ask again".to_string())
        })
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
