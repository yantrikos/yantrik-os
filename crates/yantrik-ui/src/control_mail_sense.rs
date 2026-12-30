//! The mail sense's switch (work-and-initiative design 4.4, "It is off until the person turns it
//! on"; #1828).
//!
//! The truth is the mail service's: `email.adapter_set_enabled`. The shell keeps a mirror of it in
//! its own state file (`state`, #1863: not the settings) with four values, `off`, `turning_on`, `on` and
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
//! companion worker on its own connection (a command on its queue: `mail_sense::request_cleanup`). `forget()`
//! never deletes: it also runs when the clock fails to start. The order is the one the commit lock built: the
//! run and the pumps' generation end (`forget()`), the commit lock is passed through, and only then is the
//! cleanup asked for.
//!
//! **The state is a file of its own** (`state`): the switch, the cleanup (`pending` / `done`) and a generation
//! that goes up with every Off. The file is the truth: every change is read, written whole to a temporary file,
//! renamed over it and flushed, under the change lock, and only then acted on; a write that fails changes
//! nothing. `off` and `pending` are one write. A cleanup request carries the generation of its Off, and the
//! worker's commit is the only thing that writes `done`, only if the file still says `pending` for that same
//! generation: a late success for an older Off writes nothing. **On is refused while `pending`**, and a
//! `pending` marker wins at start and at the pump's gate (no clock, no read, no call to the service, only the
//! local retry). A state that cannot be read, or holds a word this code does not know, reads nothing and
//! deletes nothing. No lock is held while waiting for the worker.
//!
//! **The Settings row** (#1864, `wire/mail_sense_row.rs`) is the third way in, and the only one that is the person's
//! own: [`Machine::allow_pressed`] is `allow` under the same lock minus the full-bypass refusal, because the sheet the
//! person pressed is the consent. It is reached only from a `pointer-only` button; no action calls it.
//!
//! `describe shell` shows where it stands under `settings.mail_sense`: counts, a time, one bool and
//! allow-listed words. No account id, address, subject or error text.

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface};
use yantrik_companion::mail_sense;
pub use yantrik_shell_core::mail_sense_row::Refusal;

pub const ALLOW: &str = "allow_mail_sense";
pub const STOP: &str = "stop_mail_sense";
pub const COUNT: &str = "count_mail_sense_unseen";

/// How long a count asked for may take: the worker's turn, and no longer.
const COUNT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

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
    /// Off is confirmed and the removal has not committed: kept until it has.
    Pending,
    Done,
}

mod state;
pub use state::State;

/// What the state file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loaded {
    Valid(State),
    /// Cannot be read, or holds a word this code does not know.
    Unreadable,
    /// The last write is in place but its directory could not be flushed: not certain until a flush succeeds.
    Unsure,
}

/// Where the state is kept: a file, which is the truth.
pub trait Store: Send + Sync {
    /// A pure read: nothing is written. No file is off, nothing owed, generation 0.
    fn load(&self) -> Loaded;
    /// Write it whole. Err: nothing changed, neither on disk nor as `load` sees it.
    fn save(&self, s: &State) -> Result<(), String>;
}

/// The companion worker's removal of what the person never saw.
pub trait Cleaner: Send + Sync {
    /// Ask the worker to remove it for the Off of `generation` and wait (bounded) for its answer: the number of
    /// entries removed. The worker's own commit (`Machine::serve_cleanup`, which `machine` is) is what writes
    /// `done`. Err: no answer in time, the check refused it, or the transaction failed. Never called with the
    /// change lock or the commit lock held.
    fn run(&self, generation: u64, machine: &Machine) -> Result<usize, ()>;
}

/// What a stop did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped {
    pub switch: Switch,
    /// How many entries the cleanup removed; `None` when it could not finish (it stays pending).
    pub removed: Option<usize>,
}

/// Said when On is asked for while the cleanup of the last Off has not finished.
pub const UNREADABLE: &str = "The mail sense's setting could not be read, so nothing is read from your mail and nothing is removed. Press Off to stop it and start clean.";

pub const UNSURE: &str = "The mail sense's last change was written but could not be flushed to disk, so nothing is read from your mail and nothing is removed until it can be. Press Off to stop it and start clean.";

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
    /// The Off of this generation is `pending` on disk: ask the worker, with no lock held.
    Clean(u64),
}

impl Machine {
    pub fn new(store: Box<dyn Store>, service: Box<dyn Service>, hand: Box<dyn Hand>, gate: Box<dyn Gate>, cleaner: Box<dyn Cleaner>) -> Machine {
        Machine { store, gate, service, hand, cleaner, change: Mutex::new(()) }
    }

    fn one_change(&self) -> std::sync::MutexGuard<'_, ()> {
        self.change.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The state as the file says it, or `None` when it cannot be read.
    pub fn state(&self) -> Option<State> {
        match self.store.load() {
            Loaded::Valid(s) => Some(s),
            Loaded::Unreadable | Loaded::Unsure => None,
        }
    }

    /// `unsure` or `unreadable`: what `describe` says when the state cannot be used.
    pub fn unusable_word(&self) -> &'static str {
        if matches!(self.store.load(), Loaded::Unsure) { "unsure" } else { "unreadable" }
    }

    /// The plain sentence for a state that cannot be used: unreadable, or written but not certain.
    fn refusal(&self) -> String {
        match self.store.load() {
            Loaded::Unsure => UNSURE.to_string(),
            _ => UNREADABLE.to_string(),
        }
    }

    /// The switch as a clock or pump may read it: **only `on` with nothing owed lets anything be read from
    /// mail**. A state that cannot be read, and a removal owed (whatever the switch says), read as off.
    pub fn mirror(&self) -> Switch {
        match self.state() {
            Some(s) if s.cleanup == Cleanup::Done => s.switch,
            _ => Switch::Off,
        }
    }

    /// The settings can be read and say words this code knows.
    pub fn readable(&self) -> bool {
        self.state().is_some()
    }

    /// A removal is owed, as the file says it.
    pub fn pending(&self) -> bool {
        self.state().is_some_and(|s| s.cleanup == Cleanup::Pending)
    }

    /// A start has something to finish: a removal owed.
    pub fn cleanup_due(&self) -> bool {
        self.pending()
    }

    fn save(&self, s: State) -> Result<State, ()> {
        self.store.save(&s).map(|()| s).map_err(|_| ())
    }

    /// With NO lock held: ask the worker to remove for the Off of `generation`, and wait for it (bounded). The
    /// worker's own commit writes `done`, only for that generation; nothing here does.
    fn dispatch(&self, generation: u64) -> Option<usize> {
        match self.cleaner.run(generation, self) {
            Ok(n) => {
                tracing::info!(removed_count = n, "mail sense: notes from unseen mail removed");
                Some(n)
            }
            Err(()) => {
                tracing::warn!("mail sense: the notes from unseen mail were not removed; the cleanup stays pending");
                None
            }
        }
    }

    /// The worker's commit, on its own connection (`run` removes on it), for the request of `generation`: under
    /// the change lock (waited for only briefly), only while the state is readable, the switch is off and the
    /// file says `pending` **for that same generation**. A stale or repeated request deletes nothing and writes
    /// nothing. `done` is written here and nowhere else, and only if the file still says the same.
    pub fn serve_cleanup(&self, generation: u64, run: &dyn Fn() -> Result<usize, ()>) -> Result<usize, ()> {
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
        let Some(st) = self.state() else { return Err(()) };
        if st.switch != Switch::Off || st.cleanup != Cleanup::Pending || st.generation != generation {
            return Err(());
        }
        let n = run()?;
        if self.save(State { cleanup: Cleanup::Done, ..st }).is_err() {
            tracing::warn!("mail sense: the cleanup is done but could not be recorded; it will be asked again");
        }
        Ok(n)
    }

    /// The Think arm's turn: a cleanup left pending is finished without a restart, for the generation the file
    /// says.
    pub fn serve_pending(&self, run: impl Fn() -> Result<usize, ()>) -> Option<usize> {
        let generation = self.state().filter(|s| s.switch == Switch::Off && s.cleanup == Cleanup::Pending)?.generation;
        self.serve_cleanup(generation, &run).ok()
    }

    /// Settle on what the service says, after a change whose result is not known.
    fn settle(&self) -> Option<Switch> {
        match self.service.is_enabled() {
            Ok(true) => {
                let st = self.state()?;
                // The clock starts only if `on` could be recorded: what is not on the record is not read.
                self.save(State { switch: Switch::On, ..st }).ok()?;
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
        self.allow_locked(false)
    }

    /// Whether a change is being made right now (the change lock is held). The row's switch is locked only then.
    pub fn change_in_flight(&self) -> bool {
        matches!(self.change.try_lock(), Err(std::sync::TryLockError::WouldBlock))
    }

    /// The person's own press in Settings (#1864): the same path as [`Machine::allow`], under the same lock,
    /// minus the one thing that is the card's: the refusal in full bypass. The sheet the person pressed *is* the
    /// consent, in every mode. Never reached from a control action (`actions` only calls `allow`). Refused, in
    /// the row's own terms, when no account is known, when a removal is owed, and while a change is in flight
    /// (the lock is tried, never waited for: the press is not queued behind a stop).
    pub fn allow_pressed(&self, accounts_on_file: Option<usize>) -> Result<Switch, Refusal> {
        let _one = match self.change.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(Refusal::Busy),
        };
        if accounts_on_file == Some(0) {
            return Err(Refusal::NoAccount);
        }
        if self.state().is_some_and(|s| s.cleanup == Cleanup::Pending) {
            return Err(Refusal::Cleaning);
        }
        self.allow_locked(true).map_err(Refusal::Other)
    }

    /// The change lock is held. `by_person`: the press of the Settings row, which is not asked the mode.
    fn allow_locked(&self, by_person: bool) -> Result<Switch, String> {
        // The mode is asked here, inside the lock, before anything is written: a stop in progress may have
        // held this change for a long time, and the mode can have moved to full bypass meanwhile.
        if !by_person && self.gate.full_bypass() {
            return Err(REFUSED.to_string());
        }
        // A state that cannot be read: nothing is read from mail, nothing is deleted, nothing is turned on.
        let Some(st) = self.state() else { return Err(self.refusal()) };
        // A removal owed holds On: it must never delete a new run's rows.
        if st.cleanup == Cleanup::Pending {
            return Err(CLEANING.to_string());
        }
        if st.switch == Switch::On {
            self.hand.start();
            return Ok(Switch::On);
        }
        // Nothing has been done yet: if the intent cannot be kept, nothing is.
        self.save(State { switch: Switch::TurningOn, ..st }).map_err(|()| "The setting could not be saved, so the mail sense was not turned on.".to_string())?;
        match self.service.set_enabled(true) {
            Ok(true) => {
                // The clock starts only if `on` could be recorded: what is not on the record is not read. The
                // intent (`turning_on`) is there, and the next start settles it.
                if self.save(State { switch: Switch::On, ..st }).is_err() {
                    return Err("The mail service turned the mail sense on, but that could not be recorded, so nothing is read from your mail yet. It settles at the next start.".into());
                }
                self.hand.start();
                Ok(Switch::On)
            }
            // The service answered that it is off: it refused, and nothing is running. If an Off had not been
            // confirmed before this (the state was not `off`), the service now confirms it: that Off still
            // owes its removal, so it ends as every confirmed Off does.
            Ok(false) => {
                if st.switch == Switch::Off {
                    let _ = self.save(State { switch: Switch::Off, ..st });
                    self.service.forget();
                } else {
                    let _ = self.finish_off();
                }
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
            Next::Clean(generation) => Ok(Stopped { switch: Switch::Off, removed: self.dispatch(generation) }),
        }
    }

    fn stop_locked(&self) -> Result<Next, String> {
        let st = self.state();
        if let Some(st) = st {
            if st.switch == Switch::Off {
                // Off and the state says so: nothing runs and the service is not called. A removal still owed
                // is asked for again.
                return Ok(match st.cleanup {
                    Cleanup::Done => Next::Done(Stopped { switch: Switch::Off, removed: Some(0) }),
                    Cleanup::Pending => Next::Clean(st.generation),
                });
            }
            // A lost intent does not keep the person from stopping it. The mirror then still says `on` while the
            // clock is stopped; if the service is switched off the result is written `off` below, and if it is
            // not, the next start runs the clock again and its first sync answers `Off` or finds the index on,
            // and the person is told the stop was not confirmed.
            let _ = self.save(State { switch: Switch::TurningOff, ..st });
        }
        // **Off always stops the reading, whatever the state file says** (it may be unreadable or not certain):
        // the clock first, then the service. Only the record of it can fail, and the person is told so.
        self.hand.stop_and_wait();
        let unconfirmed = || {
            "Nothing more is read from here, but the mail service has not confirmed that its index is gone: it is still there until the service answers. Try again."
                .to_string()
        };
        match self.service.set_enabled(false) {
            Ok(false) => self.finish_off().map(Next::Clean),
            Ok(true) => Err(unconfirmed()),
            // No answer: ask once. Only an answer that says off ends it; anything else is not confirmed.
            Err(()) => match self.service.is_enabled() {
                Ok(false) => self.finish_off().map(Next::Clean),
                _ => Err(unconfirmed()),
            },
        }
    }

    /// The service has confirmed Off. In this order: `off`, `pending` and the next generation in ONE write (if it
    /// cannot be kept nothing changes and the next start completes this), then `forget()` (the run and the pumps'
    /// generation end, the commit lock is passed through: a commit that won is seen by the removal, one that
    /// lost rolled back). The caller removes, for the generation returned, after it has let go of the lock.
    fn finish_off(&self) -> Result<u64, String> {
        let cannot = || "Nothing is read from your mail any more and the mail service's index is cleared, but that could not be recorded, so the notes from mail you had not seen are not removed yet. Press Off again.".to_string();
        // A state that cannot be used is written over, whole: `off` + `pending`, so the removal is still owed.
        // Its old generation is unknown, so the new one is the time (no request in flight can carry it).
        let generation = match self.state() {
            Some(st) => st.generation + 1,
            None => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs()).max(1),
        };
        let next = self.save(State { switch: Switch::Off, cleanup: Cleanup::Pending, generation }).map_err(|()| cannot())?;
        self.service.forget();
        Ok(next.generation)
    }

    /// At the shell's start. A `pending` cleanup wins over everything: the service already confirmed Off when it
    /// was written, so there is no clock, no sync, no pump and no call to the service, only the local retry for
    /// its generation, which ends at `off` + `done`. Otherwise: off means nothing; on means the clock;
    /// `turning_on` is settled on what the service says, with one `adapter_describe`; `turning_off` is completed
    /// (the service is told off again), never settled to on. A state that cannot be read: nothing is started,
    /// nothing is called, nothing is removed. A machine from before the file existed is migrated once (see
    /// `state`), and a legacy off owes one sweep: it is `pending` like any other.
    pub fn settle_at_start(&self) {
        let clean = {
            let _one = self.one_change();
            let Some(st) = self.state() else { return };
            if st.cleanup == Cleanup::Pending && st.switch != Switch::Off && self.save(State { switch: Switch::Off, ..st }).is_err() {
                return;
            }
            match self.state().map(|s| s.switch) {
                Some(Switch::On) => {
                    if self.state().is_some_and(|s| s.cleanup == Cleanup::Done) {
                        self.hand.start();
                    }
                }
                Some(Switch::TurningOn) => {
                    self.settle();
                }
                Some(Switch::TurningOff) => {
                    if self.service.set_enabled(false) == Ok(false) {
                        let _ = self.finish_off();
                    }
                }
                _ => {}
            }
            self.state().filter(|s| s.switch == Switch::Off && s.cleanup == Cleanup::Pending).map(|s| s.generation)
        };
        if let Some(generation) = clean {
            self.dispatch(generation);
        }
    }

    /// A sync said the index is off while the mirror said on: the clock is stopped (if it is still
    /// the run `epoch`) and the state is written off, with the intent.
    pub fn behind_our_back(&self, epoch: u64) {
        let clean = {
            let _one = self.one_change();
            if self.hand.stop_if(epoch) {
                let saved = self.finish_off().ok();
                tracing::warn!("the mail index was switched off behind the shell; the mail sense is off");
                saved
            } else {
                None
            }
        };
        if let Some(generation) = clean {
            self.dispatch(generation);
        }
    }
}

// ---- the shell's own parts ---------------------------------------------------------------------

/// The state file, beside the settings.
fn disk() -> &'static state::File {
    static FILE: OnceLock<state::File> = OnceLock::new();
    FILE.get_or_init(|| state::File::new(crate::wire::settings::mail_sense_state_path()))
}

struct Disk;

impl Store for Disk {
    fn load(&self) -> Loaded {
        disk().load()
    }
    fn save(&self, s: &State) -> Result<(), String> {
        disk().save(s)
    }
}

/// The companion worker, asked through a command on its queue; an idle worker answers at once.
struct Worker;

/// How long a stop waits for the worker, and no longer (the request is withdrawn at the deadline): then it
/// answers `cleanup: "pending"` and the Think arm finishes the removal by itself.
const CLEANUP_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

impl Cleaner for Worker {
    fn run(&self, generation: u64, _machine: &Machine) -> Result<usize, ()> {
        mail_sense::request_cleanup(generation, CLEANUP_WAIT)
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
        // The cards of mail already showing go with the unseen notes: the empty set is owed until the service
        // confirms it (`mail_judge_shell::off_turn`, at the Think arm).
        crate::mail_judge_shell::forgot();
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
    MACHINE.get_or_init(|| Arc::new(Machine::new(Box::new(Disk), Box::new(Door), Box::new(Tick), Box::new(Desktop), Box::new(Worker))))
}

/// The switch as the clock and the pump's gate read it: **only `on` with nothing owed lets anything be read from
/// mail**. A state that cannot be read, and a removal owed (whatever the switch says), read as off.
pub fn mirror() -> Switch {
    machine().mirror()
}

/// A start has cleanup to finish: a removal is owed.
pub fn cleanup_due() -> bool {
    machine().cleanup_due()
}

/// How recent a completed count must be for `describe` to show it.
const COUNT_FRESH: std::time::Duration = std::time::Duration::from_secs(10);

/// What `describe shell` says under `settings.mail_sense`. `cleanup: "pending"` sits beside `switch` while
/// the removal of what the person never saw has not committed; `setting: "unreadable"` when the state could not
/// be read. `unseen` is shown only from a count the worker completed for the live run in the last few seconds,
/// only while the switch is `on`, and absent otherwise: **`describe` never starts a count and never waits**.
pub fn status() -> Value {
    let Some(st) = machine().state() else {
        return with_unreadable(json!({ "switch": "off", "running": crate::mail_tick::clock().running() }), machine().unusable_word());
    };
    let mut stats = mail_sense::stats();
    stats.unseen = if st.switch == Switch::On && st.cleanup == Cleanup::Done { mail_sense::recent_unseen(COUNT_FRESH) } else { None };
    with_cleanup(status_for(st.switch, crate::mail_tick::clock().running(), &stats), st.cleanup)
}

/// What the Settings row (#1864) is made from, read the way `status()` reads it: the one `Machine`'s state file,
/// the clock's cached stats and a count the worker completed a few seconds ago. **No second copy of the state**:
/// nothing is kept here, and nothing is asked of the mail service. The row's own visit state (the sheet, what
/// the last Off removed, a refusal) is filled in by the caller. The account file's count is the last one a worker read, and only while the
/// switch is not `on`, so a row that is On never touches it, and nothing is read from it unless Settings shows
/// the row.
pub fn row_status(now: i64) -> yantrik_shell_core::mail_sense_row::Status {
    use yantrik_shell_core::mail_sense_row as row;
    let mut s = row::Status { now, ..row::Status::off() };
    s.private_mode = crate::private_mode::is_on();
    s.locked = crate::session_lock::is_locked();
    s.cards_unwritable = crate::mail_judge_shell::cards_unwritable();
    let Some(st) = machine().state() else {
        s.readable = false;
        return s;
    };
    s.switch = match st.switch {
        Switch::Off => row::Switch::Off,
        Switch::TurningOn => row::Switch::TurningOn,
        Switch::On => row::Switch::On,
        Switch::TurningOff => row::Switch::TurningOff,
    };
    s.cleanup_pending = st.cleanup == Cleanup::Pending;
    s.in_flight = machine().change_in_flight();
    s.running = crate::mail_tick::clock().running();
    if st.switch == Switch::On {
        let stats = mail_sense::stats();
        s.last_check = stats.last_sync;
        // `accounts` is the service's answer only once a check has finished: before that it is its default.
        s.accounts = stats.last_sync.map(|_| stats.accounts);
        s.trouble = stats.trouble;
        s.unseen = if st.cleanup == Cleanup::Done { mail_sense::recent_unseen(COUNT_FRESH) } else { None };
    } else {
        // The last count that was read, off this thread: the file is never opened here (a redraw is on the UI thread).
        s.accounts_on_file = yantrik_ipc_contracts::mail_accounts_on_file::cached();
    }
    s
}

/// The count the Off sheet shows, made now by the worker (at most a second), and `None` when it cannot be made or
/// the switch is not `on`. Off the UI thread. The same count as the `count_mail_sense_unseen` action.
pub fn unseen_now() -> Option<usize> {
    if mirror() == Switch::On { mail_sense::count_unseen_now(COUNT_WAIT).filter(|_| mirror() == Switch::On) } else { None }
}

/// `setting: "unreadable"` (or `"unsure"`: written but not certain) beside `switch`.
pub fn with_unreadable(mut said: Value, word: &str) -> Value {
    said["setting"] = json!(word);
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
        // `running` is the clock's own, never assumed.
        return json!({ "switch": "off", "running": running });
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
    // The sheet's own words (`yantrik_shell_core::mail_sense_row::ON_SHEET`), so the action and the Settings row
    // say the same thing.
    Action::new(
        ALLOW,
        &format!(
            "Turn the mail sense on. {} It is off until you turn it on. Stop mail sense turns it off again and deletes the index. It is yours to turn on, in Settings: it asks every time, and it is refused where nothing can be asked",
            yantrik_shell_core::mail_sense_row::ON_SHEET
        ),
    )
    .risk("sensitive")
    // The person allows it on a card in every mode but full bypass, and no rule covers it.
    .always_asks()
}

fn stop_spec() -> Action {
    Action::new(
        STOP,
        "Stops mail checks, clears the mail index and removes the notes from mail you have not seen or acted on. Your emails and notes you've seen or acted on stay. It sends nothing and asks nothing",
    )
    .risk("standard")
}

fn count_spec() -> Action {
    Action::new(
        COUNT,
        "Counts now how many notes from mail you have not seen or acted on would be removed if the mail sense were turned off. It answers within a second: a number, or not known (the count could not be made, or the mail sense is not on). It changes nothing",
    )
    .risk("safe")
}

/// The count, made now by the worker for the live run, or "not known". Off the UI thread, by whoever needs it;
/// never `describe`. The number is published only if the switch is still `on` when it arrives.
fn counted() -> Value {
    let n = if mirror() == Switch::On { mail_sense::count_unseen_now(COUNT_WAIT) } else { None };
    match n.filter(|_| mirror() == Switch::On) {
        Some(n) => json!({ "unseen": n }),
        None => json!({ "unseen": null, "known": false }),
    }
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
        .action(count_spec(), |_| {
            answer_later(|| Ok(counted()))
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
