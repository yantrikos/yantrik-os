//! Private mode, the shell's half.
//!
//! While it is on, no mind is listening — the Mind, the agents, the built-in companion — and what
//! the person does is not recorded. The rule agents meet at the door and in every surface's
//! dispatch lives in the transport (`yantrik_ipc_transport::privacy`), read from `private-mode/privacy.json` on
//! every call. This module is the switch, and everything the shell itself does about it
//! ([`enforce`]):
//!
//! - every turn to every mind is refused by the harness host, the built-in companion included, and
//!   the Lens offers to leave Private mode instead of sending;
//! - the agents that run as the person are frozen (`private_freeze`), their commands killed, and
//!   the approval cards waiting for them withdrawn;
//! - the built-in companion goes incognito and does nothing of its own accord (the worker drops
//!   its thinking, recipes and recording; its socket answers no one);
//! - the event log, the clipboard watcher, the activity feed and the screen watcher record
//!   nothing;
//! - `describe shell` says so, to the person (an agent cannot read it while private).
//!
//! Only a person turns it on or off: [`person_set_private`] is called from the mode menu's
//! callbacks and nowhere reachable from the control surface, which `control_approvals`' test
//! holds. It lasts until turned off, across restarts: [`load`] reads it back before anything in
//! the shell starts. And the file is the shell's word: [`watch`] puts it back if anything else
//! changes it, and says so.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use yantrik_ipc_transport::privacy;

use crate::bridge::CompanionBridge;

/// What the Lens link on the desktop's offer carries: pressing it leaves Private mode. A reserved
/// value of the message's `run`, which is otherwise a run id (`mind:main#n`) and never this; a
/// mind's own stream cannot set it (`streaming`).
pub const LEAVE_LINK: &str = "private:leave";

/// What a turn to any mind is refused with while private.
pub const PAUSED: &str = "Private mode is on: no mind is listening, and nothing was sent.";

/// This process's copy of the switch, for the watchers that ask many times a second. The file
/// stays the truth for everyone else.
static ON: AtomicBool = AtomicBool::new(false);

/// How many times the person has turned it on or off since the shell started: a line shown before a change and
/// looked at after it sees the number moved, even when the switch is back where it was (on and off in two seconds).
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// How many times the switch has been moved by the person.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::SeqCst)
}

/// Whether the person is in Private mode.
pub fn is_on() -> bool {
    ON.load(Ordering::SeqCst)
}

/// Read the switch back. Called first thing in `main`, before the companion, the clipboard
/// watcher or the harness socket start, so none of them begins while private thinking it is not.
/// A file that cannot be understood reads as on.
pub fn load() -> bool {
    // The file moved into a directory of its own (#1415): bring an old one across, and make sure
    // the directory exists, before anything reads or a sandboxed service is granted it.
    if let Err(e) = privacy::migrate_legacy(now()) {
        tracing::error!(error = %e, "Private mode's file could not be moved to its directory");
    }
    let on = privacy::is_private();
    ON.store(on, Ordering::SeqCst);
    on
}

/// The person turned Private mode on or off. The file first: an agent is refused from the moment
/// it is written, and if it cannot be written the switch does not claim to have moved.
pub fn person_set_private(on: bool) -> std::io::Result<()> {
    privacy::publish(on, now())?;
    ON.store(on, Ordering::SeqCst);
    CHANGES.fetch_add(1, Ordering::SeqCst);
    crate::resident_host::guard_changed();
    if on {
        crate::gateway::cancel_all();
        crate::voice::disarm();
    }
    // Gated now, not on the next tick: what a mind reads through `describe` follows the switch.
    crate::attention::refresh_gate();
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Make the desktop what the switch says: everything in this module's header, on or off. Called
/// when the person turns it, and at start with what `load` read. The slow parts (systemd) run on
/// a thread of their own.
pub fn enforce(on: bool, bridge: &Arc<CompanionBridge>) {
    // The door itself first: while private the mind account enters no socket in it, whatever
    // build the app serving there runs (an app opened before an update runs the old code).
    set_door(on);
    if on {
        crate::aloud_shell::quiet();
        // A "Prepare for me" job running or paused stops now; it does not resume into Private mode.
        crate::prepare_work::request_stop_if_running();
    }
    bridge.set_private(on);
    bridge.event_bus().set_recording(!on);
    if let Some(host) = crate::wire::harness::host() {
        host.pause(on.then(|| PAUSED.to_string()));
    }
    // The text reader remembers what the lines it has read said. It goes, and that with it:
    // when Private mode goes on, so nothing read before is held through it, and when it goes
    // off, so the Minds that come back find an empty memory, not what the person read alone.
    crate::capture::reader::forget();
    if on {
        // What was waiting for an answer from the person on an agent's behalf is withdrawn: an
        // Allow pressed during Private mode would be an agent acting in it.
        for card in crate::approvals::pending() {
            let _ = crate::approvals::deny(&card.id);
        }
        // The conversation's "allow commands" answer (#1521) does not outlast the switch.
        crate::conversation_allow::clear();
        // A chat turn still open is settled: nothing reads as at work in the bar or the workroom.
        crate::wire::agents_working::settle_for_private();
        // The agents' commands, which run as the person, stop.
        crate::control_agent_terminal::shutdown();
    }
    let _ = std::thread::Builder::new().name("private-mode".into()).spawn(move || {
        if on {
            match crate::private_freeze::freeze() {
                Ok(frozen) if !frozen.is_empty() => tracing::warn!(unit_count = frozen.len(), "Private mode: agents frozen"),
                Ok(_) => {}
                Err(why) => {
                    tracing::error!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "Private mode: an agent could not be frozen");
                    crate::wire::notifications::private_mode_notice(
                        "An agent is still running",
                        &format!("Private mode is on, but this could not be paused: {why}"),
                    );
                }
            }
        } else {
            crate::private_freeze::thaw();
            // While it was on nothing could be said of whether the default Mind can answer.
            crate::default_mind::settle();
        }
    });
}

/// Keep the file saying what the switch says. Something running as the person could remove it or
/// write `"private": false`, and every door would open again while the chip still read Private;
/// every few seconds the file is compared with the switch and, if they differ, put back — and the
/// person is told something changed it.
pub fn watch() {
    // Said once per failure streak; cleared when the file is put back.
    static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(2), || {
        crate::timer_census::tick(concat!(file!(), ":", line!()));
        let on = is_on();
        // While private, the door is kept closed: an old app restarted, or a socket bound by a
        // build that does not know Private mode, would otherwise be a way in. Never opened from
        // here — only leaving Private mode opens it (`enforce`).
        if on {
            set_door(true);
        }
        if privacy::is_private() == on {
            return;
        }
        tracing::error!(state = on, "private-mode/privacy.json was changed by something other than the shell; putting it back");
        match privacy::publish(on, now()) {
            Ok(()) => {
                FAILED.store(false, std::sync::atomic::Ordering::SeqCst);
                crate::wire::notifications::private_mode_notice(
                    "Something changed Private mode",
                    if on {
                        "A program tried to turn Private mode off without you. It is still on, and has been put back."
                    } else {
                        "A program changed Private mode's file without you. It has been put back as you left it."
                    },
                );
            }
            Err(e) => {
                // A switch that cannot be put back is never silent, but the notice is said once
                // per failure streak; the error log is every tick.
                tracing::error!(error = %e, "Private mode's file could not be put back");
                if !FAILED.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let body = if yantrik_ipc_transport::privacy::is_private() {
                        "Something changed Private mode's file and the shell could not restore it. \
                         Programs are being kept out while it is unreadable, but Private mode needs \
                         your attention: check ~/.config/yantrik/private-mode."
                    } else {
                        "Agents may be able to see this desktop. Check ~/.config/yantrik/private-mode."
                    };
                    crate::wire::notifications::private_mode_notice(
                        "Private mode's file could not be put back",
                        body,
                    );
                }
            }
        }
    });
    std::mem::forget(timer);
}

/// Close the mind door (private) or open it. A door that could not be closed is said to the person,
/// once per Private mode, as a failed freeze is: the chip would otherwise read Private with a way
/// in still open. Every door's own refusal still stands behind it.
fn set_door(closed: bool) {
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let dir = yantrik_ipc_transport::mind_door::dir();
    if !dir.exists() {
        return;
    }
    match yantrik_ipc_transport::mind_door::close_door(&dir, closed) {
        Ok(n) if n > 0 => tracing::info!(state = closed, socket_count = n, "mind door"),
        Ok(_) => {}
        Err(e) => {
            tracing::error!(state = closed, error = %e, "the mind door could not be set");
            if closed && !TOLD.swap(true, std::sync::atomic::Ordering::SeqCst) {
                crate::wire::notifications::private_mode_notice(
                    "The mind door is still open",
                    &format!("Private mode is on, and each app still refuses minds, but the door itself could not be closed: {e}"),
                );
            }
        }
    }
    if !closed {
        TOLD.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// What the desktop says in the Lens when the person writes to a mind while private.
pub fn lens_offer(mind: &str) -> String {
    format!(
        "Private mode is on, so {mind} is off: it cannot see or hear anything on this desktop, and \
         your words were not sent. Leave Private mode to talk to it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a mind reads through `describe` follows the switch at once: the flag is stored, and only then
    /// is the attention gate re-read (it reads the flag), and only after the file is published.
    #[test]
    fn person_set_private_stores_the_flag_before_it_regates_attention() {
        const SRC: &str = include_str!("private_mode.rs");
        let body = &SRC[SRC.find("pub fn person_set_private").unwrap()..SRC.find("fn now() -> u64").unwrap()];
        let file = body.find("privacy::publish(").expect("the file is written");
        let flag = body.find("ON.store(on").expect("the flag is stored");
        let gate = body.find("crate::attention::refresh_gate()").expect("the gate is re-read");
        assert!(file < flag && flag < gate, "file, then flag, then gate. As written:\n{body}");
    }

    #[test]
    fn the_lens_offer_says_nothing_was_sent() {
        let said = lens_offer("Hermes");
        assert!(said.contains("Hermes") && said.contains("not sent"), "{said}");
        assert!(!LEAVE_LINK.contains('#'), "never mistaken for a run id");
    }
}
