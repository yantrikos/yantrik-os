//! A person's question while their keys are locked: held, not sent, until the vault is open (#2065).
//!
//! After a start with the disk's password the vault is shut, and every key a mind needs is in it.
//! The question went out, failed, and was answered with "No mind can think yet. Choose who does the
//! thinking", which was untrue. Now it is looked at before anything is sent: the desktop says that
//! the keys are locked and shows its vault card, and the question goes out once the card has opened
//! the vault. Nothing was sent before, so nothing can be sent twice.
//!
//! One question is held at a time, and only a person's own: mail, a schedule or a mind's own call
//! never comes through here and never raises the card. "Not now", a screen lock or another question
//! ends the hold.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// What the chat says under the person's words.
pub const LOCKED_LINE: &str = "Your keys are locked, so no mind can answer yet. Type your password in the card and this goes out by itself.";
/// Why the card is up, on the card.
pub const CARD_REASON: &str = "The keys your minds need are locked. Type the password you sign in with. If you gave the vault one of its own, type that.";
/// What the chat says when the person pressed "Not now".
pub const NOT_SENT: &str = "Not sent: your keys are still locked.";

/// How long the accounts are given to be read again after the vault opened.
const READY_WITHIN: Duration = Duration::from_secs(10);

/// What is known about the mind that would answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// Its calls go to an account whose key is in the vault.
    VaultKey,
    /// A model at home, a program with models of its own, or nothing set up at all: the vault has no part in it.
    Nothing,
}

/// Whether a question is held back. `known`: the vault has been read since the shell started; until then it is not said to be
/// locked. An unprotected vault never is.
pub fn holds(needs: Needs, known: bool, protected: bool, unlocked: bool) -> bool {
    needs == Needs::VaultKey && known && protected && !unlocked
}

/// [`holds`], for the mind `active` as things are now.
pub fn must_wait(active: &str) -> bool {
    let (known, vault) = (crate::vault_unlock::protection_known(), crate::vault_unlock::cached_status());
    // Files are read only while the vault is shut: the mind's status asks this once a second.
    holds(Needs::VaultKey, known, vault.protected, vault.unlocked) && holds(needs(active), known, vault.protected, vault.unlocked)
}

fn needs(active: &str) -> Needs {
    let home = crate::wire::harness_provider::home_dir();
    let on_gateway = if active == crate::wire::harness::BUILTIN_ID {
        crate::provider_handoff::companion::companion_on_gateway(&home)
    } else {
        crate::provider_handoff::uses_gateway(&home, active)
    };
    if on_gateway {
        // An account at home needs no key; one on the internet has it in the vault, whether typed in or a free tier's.
        return match crate::gateway::route_for(active, yantrik_gateway::PICKED) {
            Ok(routed) if !routed.target.local => Needs::VaultKey,
            _ => Needs::Nothing,
        };
    }
    let own_key = active == crate::wire::harness::BUILTIN_ID
        && crate::wire::settings::ProviderStore::load().primary().is_some_and(|p| p.vault_key_id().is_some());
    if own_key { Needs::VaultKey } else { Needs::Nothing }
}

/// The number of the question held now, 0 for none. Any thread may end the hold; only the UI thread sends.
static HELD: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

type Send = Box<dyn FnOnce()>;
thread_local! {
    /// How the held question goes out, on the UI thread, where the chat is.
    static SEND: RefCell<Option<(u64, Send)>> = const { RefCell::new(None) };
}

/// Hold a question: `send` sends it, once, when the vault has opened. Called on the UI thread. A question held before it is let go.
pub fn hold(send: impl FnOnce() + 'static) {
    let number = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    SEND.with(|s| *s.borrow_mut() = Some((number, Box::new(send))));
    HELD.store(number, Ordering::SeqCst);
    crate::provider_vault::after_open(move || {
        // On a thread of its own: what else waited for the opening, the companion's model among it, is not held up.
        let spawned = std::thread::Builder::new().name("held-question".into()).spawn(move || {
            let until = std::time::Instant::now() + READY_WITHIN;
            while crate::ai_accounts::reading_after_unlock() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(150));
            }
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || release(number));
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no thread to send the question that waited for the vault");
        }
    });
}

/// Send question `number` if it is still the one held.
fn release(number: u64) {
    if HELD.compare_exchange(number, 0, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    let send = SEND.with(|s| s.borrow_mut().take());
    if let Some((n, send)) = send {
        if n == number {
            send();
        }
    }
}

/// End the hold: nothing goes out. Whether a question was held.
pub fn let_go() -> bool {
    HELD.swap(0, Ordering::SeqCst) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn only_a_shut_vault_that_holds_the_key_holds_a_question() {
        for (needs, known, protected, unlocked, want, why) in [
            (Needs::VaultKey, true, true, false, true, "locked"),
            (Needs::VaultKey, true, true, true, false, "open"),
            (Needs::VaultKey, true, false, false, false, "an unprotected vault is never locked"),
            (Needs::VaultKey, false, true, false, false, "not read yet: nothing is said of it"),
            (Needs::Nothing, true, true, false, false, "a model at home, or nothing set up"),
        ] {
            assert_eq!(holds(needs, known, protected, unlocked), want, "{why}");
        }
    }

    /// The first question of an empty chat makes the chat's box, which takes the cursor a tick later: the password went into the
    /// next field that had it, to be read by anybody (VM 543, 27 December).
    #[test]
    fn the_chats_box_never_takes_the_cursor_from_the_card_that_asks_for_a_password() {
        let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
        // The box takes it by itself in two places; the third is a person's press on "type instead".
        let by_itself: Vec<&str> = lens.lines().filter(|l| l.contains("composer.focus-input();") && l.contains("if (")).collect();
        assert_eq!(by_itself.len(), 2, "{by_itself:?}");
        for line in by_itself {
            assert!(line.contains("!root.password-asked"), "{line}");
        }
        assert!(include_str!("../../yantrik-ui-slint/ui/app.slint").contains("password-asked: root.vault-unlock.reason != \"\" && root.vault-unlock.person-asked;"));
        assert!(include_str!("../../yantrik-ui-slint/ui/desktop.slint").contains("password-asked: root.password-asked;"));
    }

    /// The number held, as [`hold`] leaves it, without the vault's queue (process-wide) in the test.
    fn put(sent: &Rc<Cell<u32>>, as_: u32) -> u64 {
        let number = LAST.fetch_add(1, Ordering::SeqCst) + 1;
        let sent = sent.clone();
        SEND.with(|s| *s.borrow_mut() = Some((number, Box::new(move || sent.set(sent.get() * 10 + as_)))));
        HELD.store(number, Ordering::SeqCst);
        number
    }

    #[test]
    fn a_question_goes_out_once_and_never_after_it_was_let_go() {
        let _serial = crate::vault_unlock::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let sent = Rc::new(Cell::new(0));
        let first = put(&sent, 1);
        release(first);
        release(first);
        assert_eq!(sent.get(), 1, "once, however often the vault opens");

        let second = put(&sent, 2);
        assert!(let_go(), "Not now");
        release(second);
        assert!(!let_go(), "nothing is held any more");
        assert_eq!(sent.get(), 1);

        let third = put(&sent, 3);
        let fourth = put(&sent, 4);
        release(third);
        release(fourth);
        assert_eq!(sent.get(), 14, "the newer question is the one that goes out");

        let fifth = put(&sent, 5);
        crate::vault_unlock::on_screen_lock();
        crate::vault_unlock::on_screen_unlock();
        release(fifth);
        assert_eq!(sent.get(), 14, "a screen lock ends it: somebody else may unlock");
    }
}
