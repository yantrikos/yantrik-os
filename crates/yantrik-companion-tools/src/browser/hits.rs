//! The results of a web search as the shell and a mind need them (#2049): each address parsed and
//! kept as parsed, the engines' own pages and what is not the internet dropped, every line of text
//! one clean line.

use std::collections::HashSet;

use yantrik_public_fetch::{is_hidden, Options};
use yantrik_web_search::client::Hit as Raw;
use yantrik_web_search::render;

use super::words::Words;

/// The most results kept.
const MOST_HITS: usize = 10;
const TITLE_CHARS: usize = 120;
const SNIPPET_CHARS: usize = 240;
/// Hosts of the search engines themselves, and every host below them: their own pages, redirect
/// links and ads are not results.
const ENGINE_HOSTS: [&str; 2] = ["duckduckgo.com", "google.com"];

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
    /// its own pages are not results either.
    pub fn new(by: &'static str, raw: Vec<Raw>, own_host: Option<&str>) -> Found {
        let options = Options::page(0);
        let mut seen = HashSet::new();
        let hits = raw
            .into_iter()
            .filter_map(|r| {
                let mut address = yantrik_public_fetch::parse(&r.url, &options).ok()?;
                if yantrik_public_fetch::literal_refusal(address.as_str(), &options).is_some() || own(&address, own_host) {
                    return None;
                }
                address.set_fragment(None);
                let host = address.host_str().unwrap_or_default().to_string();
                let title = one_line(&r.title, TITLE_CHARS);
                let title = if title.is_empty() { host } else { title };
                seen.insert(address.as_str().to_string()).then(|| Hit { title, address, snippet: one_line(&r.snippet, SNIPPET_CHARS) })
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
            let mut entry = format!("{}. {}\n   {}\n", n + 1, hit.title, hit.address);
            if !hit.snippet.is_empty() {
                entry.push_str(&format!("   {}\n", hit.snippet));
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

/// Whether `address` is a page of a search engine, or of the person's own SearXNG.
fn own(address: &url::Url, own_host: Option<&str>) -> bool {
    let host = address.host_str().unwrap_or_default().to_ascii_lowercase();
    ENGINE_HOSTS.iter().any(|engine| host == *engine || host.ends_with(&format!(".{engine}")))
        || own_host.is_some_and(|own| host == own.to_ascii_lowercase())
}

/// `text` as one line with single spaces, no hidden characters, at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    let visible: String = text.chars().filter_map(|c| if c.is_whitespace() { Some(' ') } else { (!is_hidden(c)).then_some(c) }).collect();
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
