//! The shell's way to the account's own search (#2121): the one token it asks with, and the one request.
//!
//! The gateway answers `POST /v1/search` only to the token of the harness [`yantrik_gateway::SHELL`]. That token is minted here, kept in this
//! process's memory (the gateway keeps its hash), and given to nobody: no mind's configuration, no file, no argument of an action. A mind's
//! own token names its own harness and is refused there.

use std::sync::Mutex;

use yantrik_gateway::account_search::Hit;
use yantrik_gateway::{Grant, SHELL};

/// The name of the account whose search is used now, if there is one: shared, Groq, its key within reach, room left today, and Private
/// mode off. `None` when the gateway is not running.
pub(crate) fn source() -> Option<String> {
    super::GATEWAY.get()?.search_source()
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

/// Ask the account's search for `words`. `Err` is a sentence of ours or the gateway's, never the account's text.
pub(crate) fn ask(words: &str, wanted: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    if super::GATEWAY.get().is_none() {
        return Err("the desktop's own gateway is not running".to_string());
    }
    yantrik_gateway::account_search_client::ask(&token()?, words, &|| !wanted())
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
