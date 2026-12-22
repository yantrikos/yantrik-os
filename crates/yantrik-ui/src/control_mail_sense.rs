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

    /// A word this code knows (empty is `off`: the shell has not been told otherwise); `None` for any other.
    /// Off is the right reading for what may be READ; for what may be DELETED an unknown word is unreadable.
    pub fn try_parse(word: &str) -> Option<Switch> {
        match word {
            "" | "off" => Some(Switch::Off),
            "turning_on" => Some(Switch::TurningOn),
            "on" => Some(Switch::On),
            "turning_off" => Some(Switch::TurningOff),
            _ => None,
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

    /// Lenient: an unknown word reads as `Pending` (it blocks On and deletes nothing: see `readable`).
    pub fn parse(word: Option<&str>) -> Cleanup {
        Cleanup::try_parse(word).unwrap_or(Cleanup::Pending)
    }

    /// `None` (absent: a file from before the cleanup existed) is `Unswept`; a word this code does not know
    /// is `None` here: the state cannot be read.
    pub fn try_parse(word: Option<&str>) -> Option<Cleanup> {
        match word {
            None => Some(Cleanup::Unswept),
            Some("pending") => Some(Cleanup::Pending),
            Some("done") => Some(Cleanup::Done),
            Some(_) => None,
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
    /// `off` and `pending` in ONE write: never one without the other.
    fn write_off_pending(&self) -> Result<(), String>;
    /// False when the settings could not be read, or hold a word this code does not know. Then nothing is
    /// read from mail and nothing is deleted.
    fn readable(&self) -> bool;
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
pub const UNREADABLE: &str = "The mail sense's setting could not be read, so nothing is read from your mail and nothing is removed. Restore or remove the settings file and start again.";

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
    /// One change at a time. Never held while waiting for the worker, the service's cleanup or a database.
    change: Mutex<()>,
}

/// What a change under the lock leaves to do outside it.
enum Next {
    Done(Stopped),
    /// The intent is `pending` on disk: ask the worker, with no lock held.
    Clean,
}

impl Machine {
    pub fn new(store: Box<dyn Store>, service: Box<dyn Service>, hand: Box<dyn Hand>, gate: Box<dyn Gate>, cleaner: Box<dyn Cleaner>) -> Machine {
        Machine { store, gate, service, hand, cleaner, change: Mutex::new(()) }
    }

    fn one_change(&self) -> std::sync::MutexGuard<'_, ()> {
        self.change.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mirror(&self) -> Switch {
        self.store.read()
    }

    /// The cleanup the last Off began has not committed.
    pub fn cleanup(&self) -> Cleanup {
        self.store.cleanup()
    }

    /// The settings can be read and say words this code knows.
    pub fn readable(&self) -> bool {
        self.store.readable()
    }

    /// On is held back: a removal is owed (`pending`), or the machine is off and was never swept.
    fn blocked(&self) -> bool {
        match self.store.cleanup() {
            Cleanup::Pending => true,
            Cleanup::Unswept => self.store.read() != Switch::On,
            Cleanup::Done => false,
        }
    }

    /// Under the change lock: the intent is `pending` on disk before anything is asked of the worker. If it
    /// cannot be kept, nothing is asked and nothing is deleted. Only a committed cleanup writes `done`.
    fn owe(&self) -> bool {
        self.store.cleanup() == Cleanup::Pending || self.store.set_cleanup(Cleanup::Pending).is_ok()
    }

    /// With NO lock held: ask the worker to remove, and wait for it (bounded). The worker checks the request
    /// against the state (off, `pending`) under the change lock and writes `done` itself when it commits; the
    /// same is repeated here (idempotent) for a worker that answered but whose write was lost.
    fn dispatch(&self) -> Option<usize> {
        match self.cleaner.run() {
            Ok(n) => {
                let _one = self.one_change();
                if self.store.read() == Switch::Off && self.store.cleanup() == Cleanup::Pending && self.store.set_cleanup(Cleanup::Done).is_err() {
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

    /// The worker's turn, on its own connection (`run` removes on it): only while the setting is readable, the
    /// switch is off and the intent is `pending`, under the change lock, so it completes in order with On and
    /// a stale or repeated request deletes nothing. A change in progress is waited for only briefly.
    pub fn serve_cleanup(&self, run: &dyn Fn() -> Result<usize, ()>) -> Result<usize, ()> {
        let mut tries = 0;
        let _one = loop {
            match self.change.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) if tries < 20 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => return Err(()),
            }
        };
        if !self.store.readable() || self.store.read() != Switch::Off || self.store.cleanup() != Cleanup::Pending {
            return Err(());
        }
        let n = run()?;
        if self.store.set_cleanup(Cleanup::Done).is_err() {
            tracing::warn!("mail sense: the cleanup is done but could not be recorded; it will be asked again");
        }
        Ok(n)
    }

    /// The Think arm's turn: a cleanup left pending is finished without a restart.
    pub fn serve_pending(&self, run: impl Fn() -> Result<usize, ()>) -> Option<usize> {
        self.serve_cleanup(&run).ok()
    }

    /// Whether a start has cleanup to do (or a setting to say could not be read) while the mirror says off.
    pub fn cleanup_due(&self) -> bool {
        self.store.readable() && self.store.read() == Switch::Off && self.store.cleanup() != Cleanup::Done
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
                // The reconciliation found the service off: the same end as a confirmed stop (the removal is
                // left to the worker's turn: nothing here waits for it).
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
        // Settings that cannot be read: nothing is read from mail, nothing is deleted, nothing is turned on.
        if !self.store.readable() {
            return Err(UNREADABLE.to_string());
        }
        // A removal owed (or never done) holds On: it must never delete a new run's rows.
        if self.blocked() {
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
        // Everything that changes state is under the lock; the wait for the worker is not.
        let next = {
            let _one = self.one_change();
            self.stop_locked()?
        };
        match next {
            Next::Done(s) => Ok(s),
            Next::Clean => Ok(Stopped { switch: Switch::Off, removed: self.dispatch() }),
        }
    }

    fn stop_locked(&self) -> Result<Next, String> {
        if !self.store.readable() {
            return Err(UNREADABLE.to_string());
        }
        if self.store.read() == Switch::Off {
            // Off: nothing runs and the service is not called. A cleanup left over is finished, if it can be
            // owed (written `pending`) first.
            return Ok(match self.store.cleanup() {
                Cleanup::Done => Next::Done(Stopped { switch: Switch::Off, removed: Some(0) }),
                _ if self.owe() => Next::Clean,
                _ => Next::Done(Stopped { switch: Switch::Off, removed: None }),
            });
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
            Ok(false) => self.finish_off().map(|()| Next::Clean),
            Ok(true) => Err(unconfirmed()),
            // No answer: ask once. Only an answer that says off ends it; anything else is not confirmed.
            Err(()) => match self.service.is_enabled() {
                Ok(false) => self.finish_off().map(|()| Next::Clean),
                _ => Err(unconfirmed()),
            },
        }
    }

    /// The service has confirmed Off. In this order: `off` and the cleanup's intent `pending` in ONE write (if
    /// it cannot be kept the mirror stays as it was and the next start completes this), then `forget()` (the run
    /// and the pumps' generation end, the commit lock is passed through: a commit that won is seen by the
    /// removal, one that lost rolled back). The caller removes, after it has let go of the change lock.
    fn finish_off(&self) -> Result<(), String> {
        self.store
            .write_off_pending()
            .map_err(|_| "The mail sense is off, but the setting that remembers to remove the notes from mail you had not seen could not be saved. Try again.".to_string())?;
        self.service.forget();
        Ok(())
    }

    /// At the shell's start. A `pending` cleanup wins over everything: the service already confirmed Off when it
    /// was written, so there is no clock, no sync, no pump and no call to the service, only the local retry,
    /// which ends at `off` + `done`. Otherwise: off means nothing (but a machine from before the cleanup existed
    /// is swept once, locally); on means the clock; `turning_on` is settled on what the service says, with one
    /// `adapter_describe`; `turning_off` is completed (the service is told off again), never settled to on.
    /// Settings that cannot be read: nothing is started, nothing is called, nothing is removed.
    pub fn settle_at_start(&self) {
        let clean = {
            let _one = self.one_change();
            if !self.store.readable() {
                return;
            }
            if self.store.cleanup() == Cleanup::Pending && self.store.read() != Switch::Off && self.store.write(Switch::Off).is_err() {
                return;
            }
            match self.store.read() {
                Switch::Off => {
                    if self.store.cleanup() == Cleanup::Unswept {
                        self.owe();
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
            self.store.read() == Switch::Off && self.store.cleanup() == Cleanup::Pending
        };
        if clean {
            self.dispatch();
        }
    }

    /// A sync said the index is off while the mirror said on: the clock is stopped (if it is still
    /// the run `epoch`) and the mirror is written off, with the intent.
    pub fn behind_our_back(&self, epoch: u64) {
        let clean = {
            let _one = self.one_change();
            if self.hand.stop_if(epoch) {
                let saved = self.finish_off().is_ok();
                tracing::warn!("the mail index was switched off behind the shell; the mail sense is off");
                saved
            } else {
                false
            }
        };
        if clean {
            self.dispatch();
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
        Cleanup::parse(crate::wire::settings::mail_sense_cleanup().as_deref())
    }
    fn set_cleanup(&self, c: Cleanup) -> Result<(), String> {
        crate::wire::settings::set_mail_sense_cleanup(c.word())
    }
    fn write_off_pending(&self) -> Result<(), String> {
        crate::wire::settings::set_mail_sense_off_pending()
    }
    fn readable(&self) -> bool {
        settings_readable()
    }
}

/// The settings were read, and the mail sense's two words are ones this code knows.
fn settings_readable() -> bool {
    !crate::wire::settings::unreadable()
        && Switch::try_parse(&crate::wire::settings::mail_sense()).is_some()
        && Cleanup::try_parse(crate::wire::settings::mail_sense_cleanup().as_deref()).is_some()
}

/// The companion worker, asked through the door; it answers at its next Think turn.
struct Worker;

/// How long a stop waits for the worker (a command on its queue, so an idle worker answers at once): longer
/// than that, it answers `cleanup: "pending"` and the Think arm finishes the removal by itself.
const CLEANUP_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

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

/// The mirror, read from the settings, as the clock and the pump's gate read it: **only `on` lets anything be
/// read from mail**. Settings that cannot be read, and a removal owed (`pending`, whatever the switch says: a
/// crash can leave `on` + `pending`), both read as off.
pub fn mirror() -> Switch {
    if !settings_readable() || cleanup() == Cleanup::Pending {
        return Switch::Off;
    }
    Switch::parse(&crate::wire::settings::mail_sense())
}

/// Where the cleanup of the last Off stands, from the settings.
pub fn cleanup() -> Cleanup {
    Cleanup::parse(crate::wire::settings::mail_sense_cleanup().as_deref())
}

/// A start has cleanup to do: the setting is readable, the switch is off and a removal is owed or never done;
/// or a removal is pending beside a switch that is not off (a crash): it wins at start.
pub fn cleanup_due() -> bool {
    settings_readable() && (cleanup() == Cleanup::Pending || (cleanup() == Cleanup::Unswept && Switch::parse(&crate::wire::settings::mail_sense()) == Switch::Off))
}

/// What `describe shell` says under `settings.mail_sense`. `cleanup: "pending"` sits beside `switch` while
/// the removal of what the person never saw has not committed; `setting: "unreadable"` when the settings could
/// not be read. `unseen` is counted by the worker now, only while the sense is on, and absent when unknown.
pub fn status() -> Value {
    if !settings_readable() {
        return with_unreadable(json!({ "switch": "off", "running": false }));
    }
    let mut stats = mail_sense::stats();
    stats.unseen = if mirror() == Switch::On { mail_sense::fresh_unseen(std::time::Duration::from_secs(1)) } else { None };
    with_cleanup(status_for(mirror(), crate::mail_tick::clock().running(), &stats), cleanup())
}

/// `setting: "unreadable"` beside `switch`.
pub fn with_unreadable(mut said: Value) -> Value {
    said["setting"] = json!("unreadable");
    said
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
