//! A page's text, for a mind to read in parts (#2049).
//!
//! The page is fetched once, through the checked fetch (20 s, 1 MiB), and its whole text stays in the
//! value; the next part of it is read from there, never from the site again.

use yantrik_invisible::shown_text;
use yantrik_public_fetch::Options;

use super::page_part::{self, Page};
use crate::network::{read_page, PAGE_CUT};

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

    /// At most 20,000 characters of the text from character `from` (`page_part`).
    pub fn part(&self, from: usize) -> String {
        self.part_within(from, usize::MAX)
    }

    /// [`PageText::part`], in at most `most_bytes` bytes in all: what the way to the mind can carry. The `from` it names to go on is where
    /// the text it gives ended.
    pub fn part_within(&self, from: usize, most_bytes: usize) -> String {
        let page = Page { address: &self.address, text: &self.text, cut_note: self.cut.then_some(PAGE_CUT) };
        page_part::part(&page, from, most_bytes)
    }
}

#[cfg(test)]
#[path = "page_text_tests.rs"]
mod tests;
