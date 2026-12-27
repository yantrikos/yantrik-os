//! A page's text, for a mind to read in parts (#2049).
//!
//! The page is fetched once, through the checked fetch (20 s, 1 MiB), and its whole text stays in the
//! value; the next part of it is read from there, never from the site again.

use yantrik_public_fetch::{is_hidden, Options};
use yantrik_web_search::render::FROM_THE_WEB;

use crate::network::PAGE_CUT;

/// The most characters of a page one part holds.
const PART_CHARS: usize = 20_000;
/// The width the text is laid out at, as the page reader elsewhere does.
const WIDTH: usize = 100;
/// Fewer visible characters than this on a page that holds scripts: its text is made by them.
const NEARLY_NOTHING: usize = 40;
const NEEDS_A_BROWSER: &str = "This page needs a browser to show its text: use web_go.";

/// The text of one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageText {
    /// The address it really came from, after the redirects.
    pub address: String,
    pub text: String,
    /// The page goes on past what was read.
    pub cut: bool,
}

impl PageText {
    /// The page at `address`, as text.
    pub fn fetch(address: &str) -> Result<PageText, String> {
        PageText::fetch_with(address, &Options::page(yantrik_public_fetch::PAGE_REDIRECTS))
    }

    fn fetch_with(address: &str, options: &Options) -> Result<PageText, String> {
        let page = yantrik_public_fetch::page_with(address, options, yantrik_public_fetch::PAGE_MOST_BYTES)?;
        let text: String = yantrik_email_text::page_text(&page.text, WIDTH).chars().filter(|c| c.is_whitespace() || !is_hidden(*c)).collect();
        let visible = text.chars().filter(|c| !c.is_whitespace()).count();
        if visible < NEARLY_NOTHING && page.text.to_ascii_lowercase().contains("<script") {
            return Err(NEEDS_A_BROWSER.to_string());
        }
        Ok(PageText { address: page.address, text, cut: page.cut })
    }

    /// At most 20,000 characters of the text from character `from`, under the line every text from the
    /// web starts with, and where to go on when there is more.
    pub fn part(&self, from: usize) -> String {
        let total = self.text.chars().count();
        let mut said = format!("Text of {} ({FROM_THE_WEB}):\n\n", self.address);
        if from >= total && total > 0 {
            said.push_str(&format!("(no text from {from}: the page ends at {total})"));
            return said;
        }
        said.extend(self.text.chars().skip(from).take(PART_CHARS));
        let end = from + PART_CHARS;
        if end < total {
            said.push_str(&format!("\n\n[the page goes on: continue with from={end}]"));
        } else if self.cut {
            said.push_str(&format!("\n\n[{PAGE_CUT}]"));
        } else if from > 0 {
            said.push_str("\n\n[the page ends here]");
        }
        said
    }
}

#[cfg(test)]
#[path = "page_text_tests.rs"]
mod tests;
