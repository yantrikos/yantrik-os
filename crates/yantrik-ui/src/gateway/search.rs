//! The shell's way to the account's own search (#2121): the one token it asks with, and the one request.
//!
//! The gateway answers `POST /v1/search` only to the token of the harness [`yantrik_gateway::SHELL`]. That token is minted here, kept in this
//! process's memory (the gateway keeps its hash), and given to nobody: no mind's configuration, no file, no argument of an action. A mind's
//! own token names its own harness and is refused there.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use yantrik_gateway::account_search::Hit;
use yantrik_gateway::account_search_source::Known;
use yantrik_gateway::{Grant, SHELL};

/// What was last found of the account whose search is used: never read on the drawing thread, which must not wait on the vault.
fn known() -> &'static Known {
    static KNOWN: OnceLock<Known> = OnceLock::new();
    KNOWN.get_or_init(Known::default)
}

/// The account whose question of money is to be put before the next search, as last found: read with the name, by the same worker.
fn asking() -> &'static Mutex<Option<String>> {
    static ASKING: Mutex<Option<String>> = Mutex::new(None);
    &ASKING
}

/// The account whose question ("Search with your Claude account? …") is due before the next search, as last found. For the drawing thread:
/// it reads nothing.
pub(crate) fn question() -> Option<String> {
    asking().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The name of the account whose search is used now, as last found (shared, Groq's own address, its key within reach, room left today, and
/// Private mode off): for the drawing thread. It reads nothing; when what it knows is old, a worker finds it again. `None` before that, and
/// when the gateway is not running.
pub(crate) fn source() -> Option<String> {
    let (name, stale) = known().peek(Instant::now());
    if stale {
        std::thread::spawn(|| {
            source_fresh();
        });
    }
    name
}

/// [`source`] found again now, which reads the vault: for a worker, never the drawing thread.
pub(crate) fn source_fresh() -> Option<String> {
    match known().refresh(|| {
        let gateway = super::GATEWAY.get()?;
        *asking().lock().unwrap_or_else(|e| e.into_inner()) = gateway.search_question();
        gateway.search_source()
    }) {
        Some(name) => name,
        None => known().peek(Instant::now()).0,
    }
}

/// Find the account again, on a worker: when the desktop starts and when the accounts change, so that the first card says where the words go.
/// What was found before is forgotten at once: a changed account makes it wrong.
pub(crate) fn look_up() {
    known().forget();
    *asking().lock().unwrap_or_else(|e| e.into_inner()) = None;
    std::thread::spawn(|| {
        source_fresh();
    });
}

/// The shell's token, minted on first use and again when the gateway no longer knows it.
fn token() -> Result<String, String> {
    static TOKEN: Mutex<Option<String>> = Mutex::new(None);
    let mut held = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let tokens = super::tokens();
    let grant = Grant { harness: SHELL.into(), private_context: true };
    if let Some(token) = held.as_ref().filter(|t| tokens.verify(t).as_ref() == Some(&grant)) {
        return Ok(token.clone());
    }
    let token = yantrik_gateway::tokens::mint()?;
    tokens.register(&token, grant)?;
    *held = Some(token.clone());
    Ok(token)
}

/// Ask the account's search for `words`; `paid`: the person answered "Only this time" to the question of a search that costs money.
/// `Err` is a sentence of ours or the gateway's, never the account's text.
pub(crate) fn ask(words: &str, paid: Option<&yantrik_gateway::account_search_price::Press>, bill: &std::sync::atomic::AtomicU32, wanted: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    if super::GATEWAY.get().is_none() {
        return Err("the desktop's own gateway is not running".to_string());
    }
    // A search that did not answer leaves the account unknown until a worker has looked again: the next one does not wait for it.
    yantrik_gateway::account_search_client::ask_paid(&token()?, words, paid, bill, &|| !wanted()).inspect_err(|_| known().forget())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shell's token is the shell's harness's and no mind's: what a mind's token is refused by in the gateway.
    #[test]
    fn the_token_is_the_shells_own_a_second_ask_keeps_it_and_a_forgotten_one_is_made_again() {
        let first = token().unwrap();
        assert_eq!(super::super::tokens().verify(&first).map(|g| g.harness), Some(SHELL.to_string()));
        assert_eq!(token().unwrap(), first, "one token while the gateway knows it");
        assert!(!["companion", "mind", "pi", "hermes"].contains(&SHELL));
        super::super::tokens().revoke(SHELL).unwrap();
        let second = token().unwrap();
        assert_ne!(first, second);
        assert!(super::super::tokens().verify(&first).is_none() && super::super::tokens().verify(&second).is_some());
    }
}
