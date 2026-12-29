//! The results of a web search as the shell and a mind need them (#2049): each address parsed and
//! kept as parsed, the engines' own pages and what is not the internet dropped, every line of text
//! one clean line.

use std::collections::HashSet;

use yantrik_invisible::shown_text;
use yantrik_public_fetch::Options;
use yantrik_web_search::client::Hit as Raw;
use yantrik_web_search::render;

use super::words::Words;

/// The most results kept.
const MOST_HITS: usize = 10;
const TITLE_CHARS: usize = 120;
const SNIPPET_CHARS: usize = 240;
/// An account's own search gives a longer extract.
const EXTRACT_CHARS: usize = 400;
/// The most characters of an address kept: one longer would take the room of every result after it.
const ADDRESS_CHARS: usize = 1000;
/// Hosts that are a search engine's own page, and every host below them: not results.
const ENGINE_HOSTS: [&str; 1] = ["duckduckgo.com"];
/// Google's own pages: only these, not `support.google.com` or `developers.google.com`.
const GOOGLE_PAGES: [&str; 3] = ["google.com", "www.google.com", "maps.google.com"];
/// What is an advertisement or a redirect whatever its path, and every host below it.
const AD_HOSTS: [&str; 2] = ["googleadservices.com", "doubleclick.net"];

/// One result: its address is parsed, `https`, and not on this machine or a private network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub address: url::Url,
    pub snippet: String,
}

/// What a search found, and who really answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub by: &'static str,
    pub hits: Vec<Hit>,
}

impl Found {
    /// The first ten usable results of `raw`. `own_host` is the person's SearXNG, if that answered:
    /// its own pages are not results either. A name that is only ever on a local network is dropped
    /// as an address on it is, with no lookup.
    pub fn new(by: &'static str, raw: Vec<Raw>, own_host: Option<&str>) -> Found {
        Found::build(by, raw, own_host, SNIPPET_CHARS)
    }

    /// The results of an account's own search (#2121), which the gateway already cut and cleaned: the same checks again, and an
    /// extract of up to 400 characters. `https` only here, as for every result: an `http` page is not one a mind may read.
    pub fn from_account(by: &'static str, raw: Vec<Raw>) -> Found {
        Found::build(by, raw, None, EXTRACT_CHARS)
    }

    fn build(by: &'static str, raw: Vec<Raw>, own_host: Option<&str>, snippet_chars: usize) -> Found {
        let options = Options::page(0);
        let mut seen = HashSet::new();
        let hits = raw
            .into_iter()
            .filter_map(|r| {
                let mut address = yantrik_public_fetch::parse(&r.url, &options).ok()?;
                if address.as_str().len() > ADDRESS_CHARS || yantrik_public_fetch::literal_refusal(address.as_str(), &options).is_some() || own(&address, own_host) {
                    return None;
                }
                address.set_fragment(None);
                let host = address.host_str().unwrap_or_default().to_string();
                let title = one_line(&r.title, TITLE_CHARS);
                let title = if title.is_empty() { host } else { title };
                seen.insert(address.as_str().to_string()).then(|| Hit { title, address, snippet: one_line(&r.snippet, snippet_chars) })
            })
            .take(MOST_HITS)
            .collect();
        Found { by, hits }
    }

    /// What a mind reads, and how many of the results are in it: only those may be fetched without
    /// another card. At most [`render::MOST_CHARS`] characters, whole results only.
    pub fn for_a_mind(&self, words: &Words) -> (String, usize) {
        if self.hits.is_empty() {
            return (format!("No web results found for: {}", words.as_str()), 0);
        }
        let mut said = format!("{}\n\n", render::header(words.as_str()));
        let mut shown = 0;
        for (n, hit) in self.hits.iter().enumerate() {
            let mut entry = format!("{}. {}\n   address: {}\n", n + 1, hit.title, hit.address);
            if !hit.snippet.is_empty() {
                entry.push_str(&format!("   text: {}\n", hit.snippet));
            }
            entry.push('\n');
            if said.chars().count() + entry.chars().count() > render::MOST_CHARS {
                break;
            }
            said.push_str(&entry);
            shown += 1;
        }
        (said, shown)
    }
}

/// Whether `address` is a page of a search engine, an advertisement or a redirect of one, or a page
/// of the person's own SearXNG. A dot at the end of a host is not part of its name.
fn own(address: &url::Url, own_host: Option<&str>) -> bool {
    let host = address.host_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    let below = |of: &str| host == of || host.ends_with(&format!(".{of}"));
    ENGINE_HOSTS.iter().chain(&AD_HOSTS).any(|of| below(of))
        || GOOGLE_PAGES.contains(&host.as_str())
        || (host == "www.bing.com" && address.path().starts_with("/aclick"))
        || (address.path() == "/url" && is_google(&host))
        || own_host.is_some_and(|own| host == own.trim_end_matches('.').to_ascii_lowercase())
}

/// Whether `host` is `google.<tld>` or below it, for a tld of one label (`de`) or two (`co.uk`).
fn is_google(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.iter().position(|l| *l == "google").is_some_and(|at| match labels.len() - at {
        2 => true,
        3 => matches!(labels[at + 1], "co" | "com"),
        _ => false,
    })
}

/// `text` as one line with single spaces, no hidden characters (a heart or a joined word keeps its
/// own), at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    let visible = shown_text(text);
    let line = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let mut cut: String = line.chars().take(most - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
#[path = "hits_tests.rs"]
mod tests;
