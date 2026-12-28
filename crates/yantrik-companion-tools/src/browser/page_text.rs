//! A page's text, for a mind to read in parts (#2049).
//!
//! The page is fetched once, through the checked fetch (20 s, 1 MiB), and its whole text stays in the
//! value; the next part of it is read from there, never from the site again.

use yantrik_invisible::shown_text;
use yantrik_public_fetch::Options;
use yantrik_web_search::render::FROM_THE_WEB;

use crate::network::{read_page, PAGE_CUT};

/// The most characters of a page one part holds.
const PART_CHARS: usize = 20_000;
/// The most characters of the page's address the first line says.
const ADDRESS_CHARS: usize = 300;
/// Fewer visible characters than this on a page that holds scripts: its text is made by them.
const NEARLY_NOTHING: usize = 40;
const NEEDS_A_BROWSER: &str = "This page needs a browser to show its text: use web_go.";

/// The text of one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageText {
    /// The address it really came from, after the redirects.
    pub address: String,
    pub text: String,
    /// The page goes on past what was read: past what was fetched, or past what was laid out.
    pub cut: bool,
}

impl PageText {
    /// The page at `address`, as text.
    pub fn fetch(address: &str) -> Result<PageText, String> {
        PageText::fetch_with(address, &Options::page(yantrik_public_fetch::PAGE_REDIRECTS))
    }

    /// [`PageText::fetch`], asking `wanted` before each request it sends, the first and every redirect's (the checked fetch reads it
    /// before each hop): when it says no, nothing more is sent and the answer is an error.
    pub fn fetch_while(address: &str, wanted: &dyn Fn() -> bool) -> Result<PageText, String> {
        PageText::fetch_with_while(address, &Options::page(yantrik_public_fetch::PAGE_REDIRECTS), wanted)
    }

    /// Why `address` can never be read as a page (not https, a private place, sign-in details in it, a hidden character), or `None`.
    /// Asked before a person is: a card is never put up for an address that no card could make readable.
    pub fn unreadable(address: &str) -> Option<String> {
        yantrik_public_fetch::unreadable(address, &Options::page(yantrik_public_fetch::PAGE_REDIRECTS))
    }

    fn fetch_with(address: &str, options: &Options) -> Result<PageText, String> {
        PageText::fetch_with_while(address, options, &|| true)
    }

    fn fetch_with_while(address: &str, options: &Options, wanted: &dyn Fn() -> bool) -> Result<PageText, String> {
        let page = yantrik_public_fetch::page_while(address, options, yantrik_public_fetch::PAGE_MOST_BYTES, wanted)?;
        let (laid_out, cut) = read_page(&page.text, page.cut);
        let text = shown_text(&laid_out);
        let visible = text.chars().filter(|c| !c.is_whitespace()).count();
        if visible < NEARLY_NOTHING && page.text.to_ascii_lowercase().contains("<script") {
            return Err(NEEDS_A_BROWSER.to_string());
        }
        Ok(PageText { address: page.address, text, cut })
    }

    /// At most 20,000 characters of the text from character `from`. Whatever is said of the part (where
    /// it goes on, that the page ends or is cut) is in the first line, with the line every text from the
    /// web starts with; everything below that line is the page, and only the page.
    pub fn part(&self, from: usize) -> String {
        let total = self.text.chars().count();
        let mut address: String = self.address.chars().take(ADDRESS_CHARS).collect();
        if self.address.chars().count() > ADDRESS_CHARS {
            address.pop();
            address.push('…');
        }
        let first = |note: &str| {
            let note = if note.is_empty() { String::new() } else { format!("; {note}") };
            format!("Text of {address} ({FROM_THE_WEB}){note}")
        };
        if from > 0 && from >= total {
            return format!("{}.", first(&format!("no text from {from}: the page ends at {total}")));
        }
        let end = from.saturating_add(PART_CHARS);
        let note = if end < total {
            format!("characters {from} to {end} of {total}; the page goes on: continue with from={end}")
        } else if self.cut {
            PAGE_CUT.to_string()
        } else if from > 0 {
            "the page ends here".to_string()
        } else {
            String::new()
        };
        let body: String = self.text.chars().skip(from).take(PART_CHARS).collect();
        format!("{}:\n\n{body}", first(&note))
    }
}

#[cfg(test)]
#[path = "page_text_tests.rs"]
mod tests;
