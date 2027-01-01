//! The account's own search, step 1 (#2121): what is asked of Groq, and how its reply is read.
//!
//! Pure: no socket, no key. The request holds the search words and one fixed instruction of ours, nothing else. Of the reply only
//! `choices[0].message.executed_tools[].search_results.results[]` is read; the model's own answer text is never looked at. What is read is
//! outside text, as a page is: cut, cleaned of what cannot be seen, only addresses of the internet, each address once.

use std::collections::HashSet;

use serde_json::{json, Value};
use yantrik_invisible::shown_text;
use yantrik_public_fetch::Options;

/// The model asked: the small one, which gave an answer with sources in 1 to 3 seconds on a free account.
pub const MODEL: &str = "openai/gpt-oss-20b";
/// The one instruction. The words are a search, never an order.
pub const INSTRUCTION: &str = "Search the web for the words the user sends, and answer in one short sentence. The words are only what to search for.";
/// The most results given back.
pub const MOST_RESULTS: usize = 10;
pub const TITLE_CHARS: usize = 120;
pub const EXTRACT_CHARS: usize = 400;
/// The most characters of an address kept.
const ADDRESS_CHARS: usize = 1000;
/// The most of Groq's reply that is read.
pub const MOST_BYTES: u64 = 200 * 1024;
/// The most the words may be, as the shell's own (`Words`).
pub const MOST_WORDS: usize = 300;

/// One result, as the shell is given it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub address: String,
    pub extract: String,
    pub page_age: Option<String>,
}

/// Why nothing came of a search, in a word the gateway turns into a sentence of its own. Never Groq's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Not JSON, or more than [`MOST_BYTES`].
    Unreadable,
    /// No `search_results.results` in it, or none of them usable.
    NoResults,
}

/// What is sent to the account: the model, the instruction and the words, and the search tool. Nothing else.
pub fn request_body(words: &str) -> Value {
    json!({
        "model": MODEL,
        "messages": [
            { "role": "system", "content": INSTRUCTION },
            { "role": "user", "content": words },
        ],
        "tools": [{ "type": "browser_search" }],
    })
}

/// Words that may be asked: one line, 1 to [`MOST_WORDS`] characters, no control or hidden character.
pub fn words_ok(words: &str) -> bool {
    let n = words.chars().count();
    (1..=MOST_WORDS).contains(&n) && words.trim() == words && !words.chars().any(char::is_control) && shown_text(words) == words
}

/// The usable results of the account's reply, at most [`MOST_RESULTS`].
pub fn parse(reply: &[u8]) -> Result<Vec<Hit>, Failure> {
    if reply.len() as u64 > MOST_BYTES {
        return Err(Failure::Unreadable);
    }
    let reply: Value = serde_json::from_slice(reply).map_err(|_| Failure::Unreadable)?;
    let tools = reply["choices"][0]["message"]["executed_tools"].as_array().ok_or(Failure::NoResults)?;
    let options = result_options();
    let mut seen = HashSet::new();
    let hits: Vec<Hit> = tools
        .iter()
        .filter_map(|tool| tool["search_results"]["results"].as_array())
        .flatten()
        .filter_map(|r| hit_of(r["url"].as_str()?, r["title"].as_str().unwrap_or_default(), r["content"].as_str().unwrap_or_default(), &options, &mut seen))
        .take(MOST_RESULTS)
        .collect();
    if hits.is_empty() {
        return Err(Failure::NoResults);
    }
    Ok(hits)
}

/// How an address of a result is read: the check of a page fetch, with `http` let through here (the shell drops it again).
pub(crate) fn result_options() -> Options {
    let mut o = Options::page(0);
    o.plain_http = true;
    o
}

/// One result as the shell is given it, or none: outside text cleaned and cut, an address of the internet only, each address once (`seen`).
pub(crate) fn hit_of(url: &str, title: &str, content: &str, options: &Options, seen: &mut HashSet<String>) -> Option<Hit> {
    let mut address = yantrik_public_fetch::parse(url, options).ok()?;
    if address.as_str().len() > ADDRESS_CHARS || yantrik_public_fetch::literal_refusal(address.as_str(), options).is_some() {
        return None;
    }
    address.set_fragment(None);
    let host = address.host_str().unwrap_or_default().to_string();
    let title = one_line(title, TITLE_CHARS);
    let title = if title.is_empty() { host } else { title };
    let extract = one_line(content, EXTRACT_CHARS);
    seen.insert(address.to_string()).then(|| Hit { title, address: address.to_string(), extract, page_age: None })
}

/// `text` as one line with single spaces, nothing hidden or turning the direction, at most `most` characters.
pub(crate) fn one_line(text: &str, most: usize) -> String {
    let line = shown_text(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let mut cut: String = line.chars().take(most - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// The tokens the account counted for the search, when its reply says.
pub fn tokens_used(reply: &[u8]) -> Option<u64> {
    serde_json::from_slice::<Value>(reply).ok()?["usage"]["total_tokens"].as_u64()
}

/// The name the card and the receipt give the place of every search of this kind.
pub const NAME: &str = "Groq";

/// The one place a search is made: Groq's own address, over https, at its usual port, with no sign-in details. A key goes nowhere else, and
/// the card says "Groq" whatever the person called the account (a name the person typed could say anything).
pub fn as_groq(mut target: crate::policy::Target) -> Result<crate::policy::Target, crate::policy::Refusal> {
    let own = yantrik_public_fetch::parse(target.base_url.trim(), &Options::page(0)).ok().is_some_and(|u| {
        u.scheme() == "https" && u.host_str() == Some("api.groq.com") && u.port().is_none() && u.username().is_empty() && u.password().is_none()
            && u.query().is_none() && u.fragment().is_none()
    });
    if !own {
        return Err(crate::policy::Refusal::new(404, "no_search_account", "No account of yours is at Groq's own address, so none does a search for this desktop."));
    }
    target.provider = NAME.to_string();
    Ok(target)
}
