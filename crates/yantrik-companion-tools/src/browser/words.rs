//! What is searched for, and where it goes (#2049).
//!
//! The shell shows both on a card before anything is sent: [`Words`] are exactly what is sent, and
//! [`Place`] says where, read from the setting as it is now. `search` refuses to send when the
//! setting is not the same any more when the person allows.

use unicode_normalization::UnicodeNormalization;
use yantrik_invisible::{hides_in_text, unseen};
use yantrik_web_search::{SearxUrl, Target};

use super::lookalike;

/// The most characters a search may have.
const MOST: usize = 300;
/// The most characters in them that are not seen, though writing needs them (a joiner in a Persian word).
const MOST_UNSEEN: usize = 10;

/// Words to search for: trimmed, one line, 1 to 300 characters, nothing hidden in them (a heart, or
/// one joiner inside a word, is not hidden), and no bang. They are sent exactly as they stand: what can be
/// written in several ways that look the same is written in one first ([`in_one_way`]), so the card and the
/// search read the same.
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
        let said = in_one_way(said);
        if hides_in_text(&said) || unseen(&said) > MOST_UNSEEN {
            return Err("The words have a control character, a hidden one or a direction mark in them, which is not sent.".to_string());
        }
        if lookalike::may_deceive(&said) {
            return Err("A word has a letter or a symbol of another alphabet that can look like its own, so the card could not show what is sent. Write each word in one alphabet.".to_string());
        }
        if said.chars().count() > MOST {
            return Err(format!("The words are longer than {MOST} characters."));
        }
        if has_a_bang(&said) {
            return Err("The words start with ! or \\, or have a bang like !w in them: a search engine takes that as an order to send the search on to another site, so nothing was sent.".to_string());
        }
        Ok(Words(said))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `said` with one spelling for what is drawn the same: the form NFKC (an accent and its letter, a ligature, a full-width
/// letter, a Roman numeral), one kind of dash, quote, slash, colon and star, and one space for white space of any kind and
/// length. "1½" stays one and a half ("1 1/2"), and "10²" ten squared ("10^2").
fn in_one_way(said: &str) -> String {
    let mut apart = String::with_capacity(said.len());
    let mut after_a_digit = false;
    for c in said.chars() {
        match c {
            '\u{bc}'..='\u{be}' | '\u{2150}'..='\u{215e}' if after_a_digit => apart.push(' '),
            '\u{b2}' | '\u{b3}' | '\u{b9}' | '\u{2070}' | '\u{2074}'..='\u{207b}' if after_a_digit => apart.push('^'),
            _ => {}
        }
        apart.push(c);
        after_a_digit = c.is_ascii_digit();
    }
    let said: String = apart.nfkc().map(plain_mark).collect();
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn plain_mark(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2043}' | '\u{2212}' => '-',
        '\u{2018}' | '\u{2019}' | '\u{201b}' | '\u{2b9}' | '\u{2bb}'..='\u{2bd}' | '\u{2c8}' | '\u{2032}' | '\u{a78c}' => '\'',
        '\u{201a}' => ',',
        '\u{201c}'..='\u{201f}' => '"',
        '\u{2044}' | '\u{2215}' => '/',
        '\u{2d0}' | '\u{2236}' | '\u{a789}' => ':',
        '\u{2217}' => '*',
        '\u{1c0}' | '\u{2223}' => '|',
        '\u{1c3}' => '!',
        c => c,
    }
}

/// Whether a search engine would take `said` as an order to go to another site: DuckDuckGo's `!w` and
/// `\\`, SearXNG's `!!w`, also behind a quote or a bracket. A `!` that no letter follows ("Hello!", "5! = 120", "a != b") is
/// only a mark.
fn has_a_bang(said: &str) -> bool {
    const MARKS: [char; 2] = ['!', '\u{ff01}'];
    let first = said.trim_start_matches(|c: char| !c.is_alphanumeric() && !MARKS.contains(&c) && !matches!(c, '\\' | '\u{ff3c}'));
    first.starts_with(['!', '\u{ff01}', '\\', '\u{ff3c}'])
        || said.split(' ').any(|word| {
            let word = word.trim_start_matches(|c: char| !c.is_alphanumeric() && !MARKS.contains(&c));
            let rest = word.trim_start_matches(MARKS);
            rest.len() < word.len() && rest.chars().next().is_some_and(char::is_alphanumeric)
        })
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
    /// The search of an account the person shares with ("Groq"), asked by the shell through the gateway (#2121); the browser's engines
    /// when that fails, and the card says so. The shell makes it (`Place::now` never does: it knows no accounts).
    Account(String),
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

    /// Whether a search asked on a card that named `self` may go where the setting is `now`: only to a place the card named. The card of an
    /// account names the engines too. The card of the engines names the engines and the account's place, which the shell puts in front of them
    /// (the first card after a start is made before the account is known), and never the person's SearXNG: that is a place the person has just
    /// chosen, so it is a change, and it is refused before a receipt is written.
    pub fn card_names(&self, now: &Place) -> bool {
        match self {
            Place::Browser => matches!(now, Place::Browser | Place::Account(_)),
            _ => self == now || matches!((self, now), (Place::Account(_), Place::Browser)),
        }
    }

    /// What the card says. Never the address of the person's SearXNG.
    pub fn shown(&self) -> String {
        match self {
            Place::Searxng(_) => "your SearXNG".to_string(),
            Place::Browser => "DuckDuckGo, and Google if that fails".to_string(),
            Place::Account(name) => format!("{name}, or DuckDuckGo and Google if that fails"),
            Place::Unusable(_) => "cannot be used, because the saved web search setting is not usable; Settings says why".to_string(),
        }
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
