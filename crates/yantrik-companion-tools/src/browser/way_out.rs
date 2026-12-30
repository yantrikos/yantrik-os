//! A web search that no account can do, and that the engines refuse with a bot check, names a way out (#2121, step 2).
//!
//! No measure is taken to get around a bot check: the sentence says what the person can do instead, and the mind passes it on in its own
//! words, so that its answer is not only "blocked".

use super::hits::Found;
use super::words::Place;

/// The way out, as it is said to the person.
pub const WAY_OUT: &str = "Web search needs an account that can search: Groq has a free one. Add it in Settings, AI.";

/// `out` as the search came to it, with the way out added when no account was there to ask (`place` is the engines) and they asked for a
/// bot check. A place that was an account is left as it is: an account was there.
pub fn with_way_out(place: &Place, out: Result<Found, String>) -> Result<Found, String> {
    match out {
        Err(said) if matches!(place, Place::Browser) && said.contains("bot check") && !said.contains(WAY_OUT) => {
            Err(format!("{said} {WAY_OUT} Tell the person this in your own words, so that your answer is more than that the search was blocked."))
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "way_out_tests.rs"]
mod tests;
