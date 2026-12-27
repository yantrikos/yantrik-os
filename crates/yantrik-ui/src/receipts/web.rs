//! The one line a turn's web searches and pages leave (#2049, web 2).
//!
//! Written **before** the request it is about leaves the machine, and again (the same turn, the last line wins)
//! before each later one. The person can open it and read the words and the addresses; what an agent can read
//! (`left_today`, `describe`) has counts only. Never a log line: no words and no addresses go to `tracing`.
//!
//! It is its own kind of line in the receipts file, so nothing that folds receipts reads it as one.

use super::*;

/// What one agent's turn did on the web, as far as it has gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Web {
    /// The turn's key: the agent, the chat's scope and the turn's number, as one id.
    pub turn: String,
    pub unix: u64,
    pub agent: String,
    /// What was searched for, and where it was said it goes, for each search.
    pub searches: Vec<(String, String)>,
    /// The addresses of the pages read.
    pub pages: Vec<String>,
    /// A card the person pressed Allow on stood behind the searches (false in full bypass, which asks nothing).
    pub allowed_searches: bool,
    /// How many of the pages had a card of their own and an Allow on it.
    pub allowed_pages: usize,
}

impl Web {
    /// "2 searches, to DuckDuckGo, and Google if that fails; 1 page read. You allowed the searches."
    pub fn sentence(&self) -> String {
        let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut places: Vec<&str> = Vec::new();
        for (_, place) in &self.searches {
            if !places.contains(&place.as_str()) {
                places.push(place);
            }
        }
        let mut said = Vec::new();
        if !self.searches.is_empty() {
            said.push(format!("{}, to {}", plural(self.searches.len(), "search", "searches"), places.join(" and ")));
        }
        if !self.pages.is_empty() {
            said.push(format!("{} read", plural(self.pages.len(), "page", "pages")));
        }
        let mut line = format!("{}.", said.join("; "));
        let asked = match (self.allowed_searches && !self.searches.is_empty(), self.allowed_pages) {
            (true, 0) => " You allowed the searches.".to_string(),
            (true, n) => format!(" You allowed the searches and {}.", plural(n, "page", "pages")),
            (false, 0) => " Nothing was asked: full bypass.".to_string(),
            (false, n) => format!(" You allowed {}.", plural(n, "page", "pages")),
        };
        // A page read of a search the person allowed needs no card of its own, and a turn that only read pages with no card says so.
        if self.searches.is_empty() && self.allowed_pages == 0 {
            return line;
        }
        line.push_str(&asked);
        line
    }

    /// What the person is shown: the sentence, the words and where they went, and the addresses.
    pub fn for_the_person(&self) -> Value {
        json!({
            "sentence": self.sentence(), "unix": self.unix, "agent": self.agent,
            "searches": self.searches.iter().map(|(words, place)| json!({ "words": words, "to": place })).collect::<Vec<_>>(),
            "pages": self.pages,
        })
    }

    /// What an agent is shown: counts only.
    pub fn counts(&self) -> (usize, usize) {
        (self.searches.len(), self.pages.len())
    }

    fn line(&self) -> Value {
        json!({
            "kind": "web", "turn": self.turn, "unix": self.unix, "at": crate::app_context::current_time_hhmm(), "agent": self.agent,
            "searches": self.searches.iter().map(|(w, p)| json!({ "words": w, "place": p })).collect::<Vec<_>>(),
            "pages": self.pages, "allowed_searches": self.allowed_searches, "allowed_pages": self.allowed_pages,
        })
    }

    fn of(v: &Value) -> Option<Web> {
        let text = |x: &Value| x.as_str().map(str::to_string);
        Some(Web {
            turn: text(&v["turn"])?,
            unix: v["unix"].as_u64()?,
            agent: text(&v["agent"]).unwrap_or_default(),
            searches: v["searches"].as_array()?.iter().filter_map(|s| Some((text(&s["words"])?, text(&s["place"])?))).collect(),
            pages: v["pages"].as_array()?.iter().filter_map(text).collect(),
            allowed_searches: v["allowed_searches"].as_bool().unwrap_or(false),
            allowed_pages: v["allowed_pages"].as_u64().unwrap_or(0) as usize,
        })
    }
}

/// Write (or rewrite, the last line of a turn winning) `web`'s line. `false` when it could not be kept: the caller then sends nothing.
pub fn web_written(web: &Web) -> bool {
    web_written_at(&path(), web)
}

fn web_written_at(file: &Path, web: &Web) -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    match append(file, &web.line()) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, "could not write a web receipt");
            false
        }
    }
}

/// The turns' lines from `since` on, oldest first, each turn once, as it last stood.
pub fn web_since(since: u64) -> Vec<Web> {
    web_since_at(&path(), since)
}

fn web_since_at(file: &Path, since: u64) -> Vec<Web> {
    let Some(body) = read_bounded(file) else { return Vec::new() };
    let mut all: Vec<Web> = Vec::new();
    for v in body.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["kind"] == "web") {
        let Some(web) = Web::of(&v).filter(|w| w.unix >= since) else { continue };
        match all.iter_mut().find(|w| w.turn == web.turn) {
            Some(known) => *known = web,
            None => all.push(web),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(searches: &[(&str, &str)], pages: &[&str], asked: (bool, usize)) -> Web {
        Web {
            turn: "pi:main/scope/7".into(),
            unix: 100,
            agent: "pi:main".into(),
            searches: searches.iter().map(|(w, p)| (w.to_string(), p.to_string())).collect(),
            pages: pages.iter().map(|p| p.to_string()).collect(),
            allowed_searches: asked.0,
            allowed_pages: asked.1,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-receipts-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("receipts.jsonl")
    }

    #[test]
    fn the_line_says_how_many_where_and_what_the_person_allowed() {
        let two = turn(&[("dal recipe", "DuckDuckGo"), ("spinach", "DuckDuckGo")], &["https://a.example/"], (true, 0));
        assert_eq!(two.sentence(), "2 searches, to DuckDuckGo; 1 page read. You allowed the searches.");
        assert_eq!(turn(&[("x", "your SearXNG")], &[], (true, 0)).sentence(), "1 search, to your SearXNG. You allowed the searches.");
        assert_eq!(turn(&[("x", "DuckDuckGo"), ("y", "your SearXNG")], &[], (true, 0)).sentence(), "2 searches, to DuckDuckGo and your SearXNG. You allowed the searches.");
        assert_eq!(turn(&[("x", "DuckDuckGo")], &["https://a.example/", "https://b.example/"], (true, 1)).sentence(), "1 search, to DuckDuckGo; 2 pages read. You allowed the searches and 1 page.");
        assert_eq!(turn(&[("x", "DuckDuckGo")], &[], (false, 0)).sentence(), "1 search, to DuckDuckGo. Nothing was asked: full bypass.");
        assert_eq!(turn(&[], &["https://a.example/"], (false, 1)).sentence(), "1 page read. You allowed 1 page.");
    }

    #[test]
    fn the_person_reads_the_words_and_the_addresses_and_an_agent_reads_counts() {
        let web = turn(&[("my secret words", "DuckDuckGo")], &["https://a.example/page"], (true, 0));
        let shown = web.for_the_person().to_string();
        assert!(shown.contains("my secret words") && shown.contains("https://a.example/page"), "{shown}");
        assert_eq!(web.counts(), (1, 1));
    }

    /// Each write is a line of its own and the last of a turn wins; another turn is another line; earlier days are not read.
    #[test]
    fn the_last_line_of_a_turn_wins_and_it_is_not_a_receipt() {
        let f = scratch("fold");
        let mut web = turn(&[("a", "DuckDuckGo")], &[], (true, 0));
        assert!(web_written_at(&f, &web));
        web.searches.push(("b".into(), "DuckDuckGo".into()));
        assert!(web_written_at(&f, &web));
        let other = Web { turn: "hermes:main/scope/2".into(), ..turn(&[("c", "your SearXNG")], &[], (true, 0)) };
        assert!(web_written_at(&f, &other));
        let seen = web_since_at(&f, 0);
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].searches.len(), 2, "the later line of the turn");
        assert!(web_since_at(&f, 101).is_empty(), "from `since` on");
        assert!(fold(&f).is_empty(), "no receipt is made of it: nothing that takes back or counts sends reads it");
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn nothing_here_goes_to_a_log() {
        let production = include_str!("web.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("tracing::info") && !production.contains("tracing::debug") && !production.contains("println!"));
        assert!(production.matches("tracing::").count() == 1, "the one warning says that a line could not be kept, with the error and nothing of the turn");
    }
}
