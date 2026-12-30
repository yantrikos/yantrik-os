//! The account's own search as a place of a web search (#2121, step 1): asked first, the browser's engines only when the card said so.
//!
//! The shell asks the account through the gateway (the gateway holds the key, the day and the limits); here the order is kept. What comes
//! back goes into the shape the engines' results have (`Found`), so `for_a_mind`, the marks, the free page reads and the receipts stay as
//! they are. Nothing is sent to a place the card did not name: the card for [`Place::Account`] names the account, and DuckDuckGo and Google
//! if that fails.

use yantrik_web_search::client::Hit as Raw;

use super::hits::Found;
use super::words::{Place, Words};

/// What a search says when it is no longer wanted: nothing more was sent.
const STOPPED: &str = "the search was stopped (a Stop, Private mode, Plan mode, a lock, or the end of the turn), so nothing more was sent.";
/// One result as the gateway gives it: outside text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub title: String,
    pub address: String,
    pub extract: String,
}

/// The name the results and the receipt give an account's search: one of the places we know, never a name the person typed.
fn shown_name(name: &str) -> &'static str {
    match name {
        "Groq" => "Groq",
        // The card and the receipt of a search that costs money say so beside the name.
        n if n == "Claude" || n.starts_with("Claude (about ") => "Claude",
        _ => "Your account",
    }
}

const BEGINNING: &str = "The search could not run: ";

/// Search for `words` in an account's own search. `now` is the place as the setting is now: when it is not `place`, nothing is sent. `ask`
/// is the account's search (the gateway's answer, or a sentence of ours for why not); `engines` the browser's engines, run only when the
/// account gave nothing, and after `wanted` said yes again.
pub fn search_account_first(
    words: &Words,
    place: &Place,
    now: &Place,
    wanted: &dyn Fn() -> bool,
    ask: impl FnOnce(&str) -> Result<Vec<Offer>, String>,
    engines: impl FnOnce() -> Result<Found, String>,
) -> Result<Found, String> {
    // Only a place the card did not name is a change. The card for an account names the engines too, so an account whose day or minute
    // was spent while the card was up goes straight to them.
    if !place.card_names(now) {
        return Err("The search setting changed in between. Nothing was sent.".to_string());
    }
    let Place::Account(name) = place else {
        return Err("this is not the account's search. Nothing was sent.".to_string());
    };
    if !wanted() {
        return Err(STOPPED.to_string());
    }
    if now == &Place::Browser {
        tracing::info!("the account has no room now; the engines the card named are asked");
        return engines();
    }
    let trouble = match ask(words.as_str()) {
        Ok(raw) => {
            let raw = raw.into_iter().map(|o| Raw { title: o.title, url: o.address, snippet: o.extract }).collect();
            let found = Found::from_account(shown_name(name), raw);
            if !found.hits.is_empty() {
                return Ok(found);
            }
            format!("{} gave no usable results", shown_name(name))
        }
        Err(why) => why.trim().trim_end_matches('.').to_string(),
    };
    tracing::info!(account = %name, "the account's search gave nothing; the engines the card named are asked");
    if !wanted() {
        return Err(STOPPED.to_string());
    }
    engines().map_err(|why| match why.strip_prefix(BEGINNING) {
        Some(rest) => format!("{BEGINNING}{trouble}, and {rest}"),
        None => why,
    })
}

#[cfg(test)]
#[path = "account_route_tests.rs"]
mod tests;
