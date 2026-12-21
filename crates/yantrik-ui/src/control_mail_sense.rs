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

/// Where the mirror is kept.
pub trait Store: Send + Sync {
    fn read(&self) -> Switch;
    /// Err: the save failed (the live copy may still have changed).
    fn write(&self, s: Switch) -> Result<(), String>;
}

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
    /// One change at a time.
    change: Mutex<()>,
}

impl Machine {
    pub fn new(store: Box<dyn Store>, service: Box<dyn Service>, hand: Box<dyn Hand>, gate: Box<dyn Gate>) -> Machine {
        Machine { store, gate, service, hand, change: Mutex::new(()) }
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
                let _ = self.store.write(Switch::Off);
                self.service.forget();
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
        let _one = self.one_change();
        if self.store.read() == Switch::Off {
            // Off: nothing runs and the service is not called.
            return Ok(Switch::Off);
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

    fn finish_off(&self) -> Result<Switch, String> {
        let _ = self.store.write(Switch::Off);
        self.service.forget();
        Ok(Switch::Off)
    }

    /// At the shell's start: off means nothing; on means the clock; `turning_on` is settled on what the
    /// service says, with one `adapter_describe`; `turning_off` is completed (the service is told off
    /// again), never settled to on.
    pub fn settle_at_start(&self) {
        let _one = self.one_change();
        match self.store.read() {
            Switch::Off => {}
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
            let _ = self.store.write(Switch::Off);
            self.service.forget();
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
    MACHINE.get_or_init(|| Arc::new(Machine::new(Box::new(Settings), Box::new(Door), Box::new(Tick), Box::new(Desktop))))
}

/// The mirror, read from the settings.
pub fn mirror() -> Switch {
    Switch::parse(&crate::wire::settings::mail_sense())
}

/// What `describe shell` says under `settings.mail_sense`.
pub fn status() -> Value {
    status_for(mirror(), crate::mail_tick::clock().running(), &mail_sense::stats())
}

/// With the switch off: two fields, and nothing read from the service.
pub fn status_for(switch: Switch, running: bool, stats: &mail_sense::Stats) -> Value {
    if switch == Switch::Off {
        return json!({ "switch": "off", "running": false });
    }
    json!({
        "switch": switch.word(),
        "running": running,
        "accounts": stats.accounts,
        "last_sync": stats.last_sync,
        "trouble": stats.trouble,
        "vouching": stats.vouching,
        "last_pump": stats.last_pump.map(|p| json!({ "at": p.at, "taken": p.taken, "acked": p.acked, "unreadable": p.unreadable, "stop": p.stop })),
    })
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
        "Turn the mail sense off: the OS stops reading your mail headers, and the mail service deletes its index (the mail itself is not touched). It sends nothing and asks nothing",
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
            answer_later(|| answer(machine().stop()))
                .map(|()| json!({ "answering": "off the UI thread" }))
                .map_err(|_| "the shell has no worker free to answer this; ask again".to_string())
        })
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
