//! A person's question while their keys are locked: held, not sent, until the vault is open (#2065).
//!
//! After a start with the disk's password the vault is shut, and every key a mind needs is in it.
//! The question went out, failed, and was answered with "No mind can think yet. Choose who does the
//! thinking", which was untrue. Now it is looked at before anything is sent: the desktop says that
//! the keys are locked and shows its vault card, and the question goes out once the card has opened
//! the vault. Nothing was sent before, so nothing can be sent twice.
//!
//! One question is held at a time, and only a person's own: mail, a schedule, a mind's own call or a
//! program's `send_message` never holds one and never raises the card. "Not now", a screen lock, a
//! new chat, another question or another mind chosen meanwhile ends the hold, and the chat says that
//! it was not sent.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// What the chat says under the person's words.
pub const LOCKED_LINE: &str = "Your keys are locked, so no mind can answer yet. Type your password in the card and this goes out by itself.";
/// The answer to words a program sent: no card, and nothing is held.
pub const LOCKED_FOR_A_PROGRAM: &str = "Your keys are locked, so no mind can answer. They open when the person at this computer types their password.";
/// Why the card is up, on the card.
pub const CARD_REASON: &str = "The keys your minds need are locked. Type the password you sign in with. If you gave the vault one of its own, type that.";
/// What the chat says when a hold ends without the question having gone out.
pub const NOT_SENT: &str = "Not sent: your keys were still locked.";
pub const EARLIER_NOT_SENT: &str = "Your earlier question was not sent: this one takes its place.";
pub const OTHER_MIND: &str = "Not sent: you chose another mind meanwhile. Ask again and it goes to that one.";

/// How long the accounts are given to be read again after the vault opened.
const READY_WITHIN: Duration = Duration::from_secs(10);

/// What is known about the mind that would answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// Its calls go to an account whose key is in the vault.
    VaultKey,
    /// An account without a key, a program with models of its own, or nothing set up at all: the vault has no part in it.
    Nothing,
}

/// Whether a question is held back. `known`: the vault has been read since the shell started; until then it is not said to be
/// locked. An unprotected vault never is.
pub fn holds(needs: Needs, known: bool, protected: bool, unlocked: bool) -> bool {
    needs == Needs::VaultKey && known && protected && !unlocked
}

/// Whether the vault is shut, as far as it is known.
fn vault_is_shut() -> bool {
    let vault = crate::vault_unlock::cached_status();
    holds(Needs::VaultKey, crate::vault_unlock::protection_known(), vault.protected, vault.unlocked)
}

/// Whether the mind `active` cannot be asked now because its key is locked. Files are read only while the vault is shut: the
/// mind's status asks this once a second.
pub fn must_wait(active: &str) -> bool {
    vault_is_shut() && needs(active) == Needs::VaultKey
}

/// By where the key is, never by where the model runs: some free accounts need none, and a server at home may need one.
fn needs_of(key: &crate::ai_accounts::account::KeyRef, saved_in_vault: impl Fn(&str) -> bool) -> Needs {
    use crate::ai_accounts::account::KeyRef;
    let in_vault = match key {
        KeyRef::None => false,
        KeyRef::Vault { .. } => true,
        KeyRef::Saved { entry } => saved_in_vault(entry),
    };
    if in_vault { Needs::VaultKey } else { Needs::Nothing }
}

fn needs(active: &str) -> Needs {
    let home = crate::wire::harness_provider::home_dir();
    let builtin = active == crate::wire::harness::BUILTIN_ID;
    let store = crate::wire::settings::ProviderStore::load();
    let on_gateway = if builtin {
        crate::direct::uses_gateway(&home)
    } else {
        crate::provider_handoff::uses_gateway(&home, active)
    };
    if !on_gateway {
        let own_key = builtin && store.primary().is_some_and(|p| p.vault_key_id().is_some());
        return if own_key { Needs::VaultKey } else { Needs::Nothing };
    }
    let vault = |id: &str| store.entries.iter().any(|e| e.id == id && e.vault_key_id().is_some());
    if let Some((a, _)) = crate::gateway::requested(active) {
        if matches!(needs_of(&a.key, vault), Needs::VaultKey) { return Needs::VaultKey; }
    }
    let asked = crate::answering::asked_for_fresh(&home, active);
    let Ok(routed) = crate::gateway::route_for(active, &asked) else { return Needs::Nothing };
    match crate::ai_accounts::accounts().iter().find(|a| a.id == routed.target.account) {
        Some(account) => needs_of(&account.key, |id| store.entries.iter().any(|e| e.id == id && e.vault_key_id().is_some())),
        None => Needs::Nothing,
    }
}

/// The question held now.
struct Held {
    number: u64,
    press: bool,
    text: String,
    /// The mind the person had chosen when they asked ("" for the default, which may change hands at the very opening).
    chosen: String,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);
static LAST: AtomicU64 = AtomicU64::new(0);
/// A hold ended where nobody could say so (a screen lock): the shell's next look says it.
static UNSAID: AtomicBool = AtomicBool::new(false);
static CANCELLED_FORWARD: AtomicBool = AtomicBool::new(false);

fn held() -> std::sync::MutexGuard<'static, Option<Held>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// What becomes of a held question once the vault is open: `None` sends it, a sentence is said in its place.
type Goes = Box<dyn FnOnce(Option<&'static str>)>;
thread_local! {
    /// How the held question goes out, on the UI thread, where the chat is.
    static GOES: RefCell<Option<(u64, Goes)>> = const { RefCell::new(None) };
}

/// Hold `text`: `goes` is called once, on the UI thread, when the vault has opened. Called on the UI thread.
pub fn hold(text: &str, chosen: &str, goes: impl FnOnce(Option<&'static str>) + 'static) {
    let number = put(text, chosen, goes);
    crate::provider_vault::after_open(move || when_ready(number));
    // It may have opened between the look and this: then nobody would come for it.
    if !vault_is_shut() {
        when_ready(number);
    }
}

fn put(text: &str, chosen: &str, goes: impl FnOnce(Option<&'static str>) + 'static) -> u64 {
    put_for(text, chosen, false, goes)
}

pub(crate) fn put_for(text: &str, chosen: &str, press: bool, goes: impl FnOnce(Option<&'static str>) + 'static) -> u64 {
    let number = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    GOES.with(|g| *g.borrow_mut() = Some((number, Box::new(goes))));
    *held() = Some(Held { number, press, text: text.to_string(), chosen: chosen.to_string() });
    number
}

/// On a thread of its own: what else waited for the opening, the companion's model among it, is not held up.
fn when_ready(number: u64) {
    let spawned = std::thread::Builder::new().name("held-question".into()).spawn(move || {
        let until = std::time::Instant::now() + READY_WITHIN;
        while crate::ai_accounts::reading_after_unlock() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            release(number, &crate::wire::settings::chosen_mind());
        });
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "no thread to send the question that waited for the vault");
    }
}

/// Question `number` goes out if it is still the one held, and not if the person chose another mind since.
fn release(number: u64, chosen_now: &str) {
    finish(number, chosen_now, || None);
}

pub(crate) fn waiting(number: u64) -> bool {
    held().as_ref().is_some_and(|h| h.number == number)
}

/// Take the ticket before doing anything. A stale press cannot write an answer
/// or take a newer question's continuation.
pub(crate) fn finish(number: u64, chosen_now: &str, decide: impl FnOnce() -> Option<&'static str>) {
    let Some(question) = held().take_if(|h| h.number == number) else { return };
    let goes = GOES.with(|g| g.borrow_mut().take_if(|(n, _)| *n == number));
    if let Some((_, goes)) = goes {
        goes(if question.chosen != chosen_now { Some(OTHER_MIND) } else { decide() });
    }
}

/// End the hold: nothing goes out. Whether a question was held.
pub fn let_go() -> bool {
    let Some(h) = held().take() else { return false };
    discard(h.number);
    true
}

pub(crate) fn discard(number: u64) {
    GOES.with(|g| g.borrow_mut().take_if(|(n, _)| *n == number));
}

/// [`let_go`] from a place that cannot write in the chat: said by [`take_unsaid`].
pub fn let_go_unsaid() {
    if let Some(h) = held().take() {
        discard(h.number);
        if h.press {
            CANCELLED_FORWARD.store(true, Ordering::SeqCst);
        } else {
            UNSAID.store(true, Ordering::SeqCst);
        }
    }
}

/// The sentence owed for a hold that ended behind the screen lock, once.
pub fn take_unsaid() -> Option<&'static str> {
    if CANCELLED_FORWARD.swap(false, Ordering::SeqCst) {
        return Some("Your message was not sent. The screen locked before you answered.");
    }
    UNSAID.swap(false, Ordering::SeqCst).then_some(NOT_SENT)
}

/// The vault was opened with `secret`: were the held words that very secret, typed in the wrong place, they go nowhere.
pub fn never_the_password(secret: &str) {
    let mut held = held();
    if held.as_ref().is_some_and(|h| h.text.trim() == secret.trim()) {
        *held = None;
    }
}

#[cfg(test)]
#[path = "held_question_tests.rs"]
mod tests;
