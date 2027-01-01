//! Where a web search goes now, for the shell (#2121): the person's own SearXNG when it is set; else the account's own search when there
//! is one; else the browser's engines. `Place::now` (the browser crate) knows no accounts, so the shell puts the account in front of the
//! engines here, and nowhere else.
//!
//! Private mode is not decided here: with it on, the gateway has no source, and every place is refused where a request leaves
//! (`control_web::may_go`).

use std::time::Duration;

use yantrik_companion::tools::browser::{search, search_account_first, Found, Offer, Place, Words, REQUEST_MOST, START_MOST};

/// What the gateway has for the search, from the setting: the account answers instead of the engines only when SearXNG is not set.
pub fn choose(setting: Place, source: impl FnOnce() -> Option<String>) -> Place {
    match setting {
        Place::Browser => source().map_or(Place::Browser, |name| Place::Account(yantrik_gateway::account_search_price::place_label(&name))),
        other => other,
    }
}

/// The place as it stands now, for the drawing thread: the account as last found, never read from the vault here.
pub fn now() -> Place {
    choose(Place::now(), crate::gateway::search::source)
}

/// The place found again, for a worker (it may wait on the vault): what the card is compared with once the person has answered.
pub fn now_fresh() -> Place {
    choose(Place::now(), crate::gateway::search::source_fresh)
}

/// The account's search, then the engines the card named if it gave nothing, with a time of their own after it.
pub const ACCOUNT_MOST: Duration = yantrik_gateway::account_search_client::WITHIN;

/// The most a request to `place` takes: the account's time and the browser's start before the engines, which follow when it fails.
pub fn limit_of(place: &Place) -> Duration {
    match place {
        Place::Account(_) => ACCOUNT_MOST + START_MOST + REQUEST_MOST,
        _ => REQUEST_MOST,
    }
}

/// The search in the account's place: [`search_account_first`], the engines being the shell's browser's own.
pub fn search_in_account(words: &Words, place: &Place, paid: Option<&yantrik_gateway::account_search_price::Press>, bill: &std::sync::atomic::AtomicU32, wanted: &dyn Fn() -> bool) -> Result<Found, String> {
    let ask = |q: &str| crate::gateway::search::ask(q, paid, bill, wanted).map(|hits| hits.into_iter().map(|h| {
        // The date is outside text, kept inside the same bounded result as its title.
        let title = match h.page_age { Some(date) => format!("{} ({date})", h.title), None => h.title };
        Offer { title, address: h.address, extract: h.extract }
    }).collect());
    search_account_first(words, place, &now_fresh(), wanted, ask, || search(words, &Place::Browser, wanted))
}

pub fn outcome(by: Option<&str>, cents: u32) -> String {
    let mut words = by.map_or_else(|| " · No usable results".into(), |source| format!(" · Answered by {source}"));
    if cents > 0 {
        words.push_str(&format!(" · Claude search fee {cents} cent{}", if cents == 1 { "" } else { "s" }));
    }
    words
}

#[cfg(test)]
#[path = "web_place_tests.rs"]
mod tests;
