//! What is searched for, and where it goes (#2049).
//!
//! The shell shows both on a card before anything is sent: [`Words`] are exactly what is sent, and
//! [`Place`] says where, read from the setting as it is now. `search` refuses to send when the
//! setting is not the same any more when the person allows.

use yantrik_public_fetch::is_hidden;
use yantrik_web_search::{SearxUrl, Target};

/// The most characters a search may have.
const MOST: usize = 300;

/// Words to search for: trimmed, one line, 1 to 300 characters, nothing hidden in them. They are sent
/// exactly as they stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words(String);

impl Words {
    /// `said` as words to search for, or the sentence that says why not.
    pub fn new(said: &str) -> Result<Words, String> {
        let said = said.trim();
        if said.is_empty() {
            return Err("The words to search for are empty.".to_string());
        }
        if said.chars().any(|c| matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')) {
            return Err("The words have a line break in them; they must be one line.".to_string());
        }
        if said.chars().any(is_hidden) {
            return Err("The words have a control character, a hidden one or a direction mark in them, which is not sent.".to_string());
        }
        if said.chars().count() > MOST {
            return Err(format!("The words are longer than {MOST} characters."));
        }
        Ok(Words(said.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a search goes, by the setting as saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The person's SearXNG, and nothing else.
    Searxng(SearxUrl),
    /// The OS's own browser on DuckDuckGo, then Google, then DuckDuckGo's plain page.
    Browser,
    /// SearXNG is on but its saved address (or the file) cannot be used: an error, not a detour.
    Unusable(String),
}

impl Place {
    /// Where a search goes by the setting as saved now.
    pub fn now() -> Place {
        Place::of(yantrik_web_search::load().target())
    }

    pub(super) fn of(target: Target) -> Place {
        match target {
            Target::Searxng(url) => Place::Searxng(url),
            Target::Browser => Place::Browser,
            Target::Invalid { why } => Place::Unusable(why),
        }
    }

    /// What the card says. Never the address of the person's SearXNG.
    pub fn shown(&self) -> String {
        match self {
            Place::Searxng(_) => "your SearXNG".to_string(),
            Place::Browser => "DuckDuckGo, and Google if that fails".to_string(),
            Place::Unusable(_) => "cannot be used, because the saved web search setting is not usable; Settings says why".to_string(),
        }
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
