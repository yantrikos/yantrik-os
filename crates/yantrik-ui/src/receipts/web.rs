//! The one line a turn's web searches and pages leave (#2049, web 2).
//!
//! Written **before** the request it is about leaves the machine, and again (the same turn, the last line wins)
//! before each later one. The person can open it and read the words and the addresses; what an agent can read
//! (`left_today`, `describe`) has counts only. Never a log line: no words and no addresses go to `tracing`.
//!
//! It is its own kind of line in the receipts file, so nothing that folds receipts reads it as one.

use super::*;

/// One search of a turn: the words, where it was said they go, and whether a card the person pressed Allow on stood behind it
/// (false in full bypass, which asks nothing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub words: String,
    pub place: String,
    pub allowed: bool,
}

/// What one agent's turn did on the web, as far as it has gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Web {
    /// The turn's key ([`turn_key`]): the agent, the run of the shell and the turn's number, as one id.
    pub turn: String,
    pub unix: u64,
    pub agent: String,
    /// Each search, in order, with its own answer.
    pub searches: Vec<Search>,
    /// The addresses of the pages read.
    pub pages: Vec<String>,
    /// How many of the pages had a card of their own and an Allow on it.
    pub allowed_pages: usize,
}

/// The key of one agent's turn. The number of a turn begins again with the shell, so the key holds the run too (when it started):
/// the turns of two runs never overwrite each other's line.
pub fn turn_key(agent: &str, run: u64, number: u64) -> String {
    format!("{agent}/{run}/{number}")
}

impl Web {
    /// "2 searches, to DuckDuckGo, and Google if that fails; 1 page read. You allowed the searches."
    pub fn sentence(&self) -> String {
        let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut places: Vec<&str> = Vec::new();
        for search in &self.searches {
            if !places.contains(&search.place.as_str()) {
                places.push(&search.place);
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
        // A page read of a search the person allowed needs no card of its own, and a turn that only read pages with no card says so.
        if self.searches.is_empty() && self.allowed_pages == 0 {
            return line;
        }
        let (n, allowed) = (self.searches.len(), self.searches.iter().filter(|s| s.allowed).count());
        let mut allowed_things: Vec<String> = Vec::new();
        if n > 0 && allowed == n {
            allowed_things.push("the searches".to_string());
        } else if allowed > 0 {
            allowed_things.push(format!("{allowed} of the {n} searches"));
        }
        if self.allowed_pages > 0 {
            allowed_things.push(plural(self.allowed_pages, "page", "pages"));
        }
        let asked = if allowed_things.is_empty() { " Nothing was asked: full bypass.".to_string() } else { format!(" You allowed {}.", allowed_things.join(" and ")) };
        line.push_str(&asked);
        line
    }

    /// What the person is shown: the sentence, the words and where they went, and the addresses.
    pub fn for_the_person(&self) -> Value {
        json!({
            "sentence": self.sentence(), "unix": self.unix, "agent": self.agent,
            "searches": self.searches.iter().map(|s| json!({ "words": s.words, "to": s.place, "allowed": s.allowed })).collect::<Vec<_>>(),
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
            "searches": self.searches.iter().map(|s| json!({ "words": s.words, "place": s.place, "allowed": s.allowed })).collect::<Vec<_>>(),
            "pages": self.pages, "allowed_pages": self.allowed_pages,
        })
    }

    fn of(v: &Value) -> Option<Web> {
        let text = |x: &Value| x.as_str().map(str::to_string);
        Some(Web {
            turn: text(&v["turn"])?,
            unix: v["unix"].as_u64()?,
            agent: text(&v["agent"]).unwrap_or_default(),
            searches: v["searches"].as_array()?.iter().filter_map(|s| Some(Search { words: text(&s["words"])?, place: text(&s["place"])?, allowed: s["allowed"].as_bool().or_else(|| v["allowed_searches"].as_bool()).unwrap_or(false) })).collect(),
            pages: v["pages"].as_array()?.iter().filter_map(text).collect(),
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
    // The files renamed whole since `since` (oldest first, so that a later line of a turn wins), then the live one.
    let files: Vec<PathBuf> = renamed(file).into_iter().filter(|(at, _)| *at >= since).map(|(_, p)| p).chain(std::iter::once(file.to_path_buf())).collect();
    let mut all: Vec<Web> = Vec::new();
    for body in files.iter().filter_map(|f| read_bounded(f)) {
        fold_into(&mut all, &body, since);
    }
    all
}

fn fold_into(all: &mut Vec<Web>, body: &str, since: u64) {
    for v in body.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["kind"] == "web") {
        let Some(web) = Web::of(&v).filter(|w| w.unix >= since) else { continue };
        match all.iter_mut().find(|w| w.turn == web.turn) {
            Some(known) => *known = web,
            None => all.push(web),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(searches: &[(&str, &str)], pages: &[&str], asked: (bool, usize)) -> Web {
        Web {
            turn: "pi:main/1000/7".into(),
            unix: 100,
            agent: "pi:main".into(),
            searches: searches.iter().map(|(w, p)| Search { words: w.to_string(), place: p.to_string(), allowed: asked.0 }).collect(),
            pages: pages.iter().map(|p| p.to_string()).collect(),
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
        web.searches.push(Search { words: "b".into(), place: "DuckDuckGo".into(), allowed: true });
        assert!(web_written_at(&f, &web));
        let other = Web { turn: "hermes:main/1000/2".into(), ..turn(&[("c", "your SearXNG")], &[], (true, 0)) };
        assert!(web_written_at(&f, &other));
        let seen = web_since_at(&f, 0);
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].searches.len(), 2, "the later line of the turn");
        assert!(web_since_at(&f, 101).is_empty(), "from `since` on");
        assert!(fold(&f).is_empty(), "no receipt is made of it: nothing that takes back or counts sends reads it");
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    fn with_answers(answers: &[bool]) -> Web {
        let mut web = turn(&[], &[], (true, 0));
        web.searches = answers.iter().enumerate().map(|(i, a)| Search { words: format!("words {i}"), place: "DuckDuckGo".into(), allowed: *a }).collect();
        web
    }

    /// Every search keeps its own answer: "2 searches; you allowed one", not whatever the last one was.
    #[test]
    fn every_searchs_answer_is_kept_and_said() {
        assert_eq!(with_answers(&[true, false]).sentence(), "2 searches, to DuckDuckGo. You allowed 1 of the 2 searches.");
        assert_eq!(with_answers(&[false, true]).sentence(), "2 searches, to DuckDuckGo. You allowed 1 of the 2 searches.");
        assert_eq!(with_answers(&[true, true]).sentence(), "2 searches, to DuckDuckGo. You allowed the searches.");
        assert_eq!(with_answers(&[false, false]).sentence(), "2 searches, to DuckDuckGo. Nothing was asked: full bypass.");
        let mut with_a_page = with_answers(&[true, false]);
        with_a_page.pages = vec!["https://a.example/".into()];
        with_a_page.allowed_pages = 1;
        assert_eq!(with_a_page.sentence(), "2 searches, to DuckDuckGo; 1 page read. You allowed 1 of the 2 searches and 1 page.");
    }

    #[test]
    fn each_searchs_answer_survives_the_file() {
        let f = scratch("answers");
        for (n, answers) in [vec![true, false], vec![false, true], vec![true, true]].into_iter().enumerate() {
            let mut web = with_answers(&answers);
            web.turn = turn_key("pi:main", 1000, n as u64);
            assert!(web_written_at(&f, &web));
        }
        let seen = web_since_at(&f, 0);
        let answers: Vec<Vec<bool>> = seen.iter().map(|w| w.searches.iter().map(|s| s.allowed).collect()).collect();
        assert_eq!(answers, vec![vec![true, false], vec![false, true], vec![true, true]]);
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn a_line_from_before_each_search_had_its_own_answer_reads_as_the_old_one_said() {
        let old = json!({ "kind": "web", "turn": "pi:main/7", "unix": 100, "agent": "pi:main", "searches": [{ "words": "a", "place": "DuckDuckGo" }, { "words": "b", "place": "DuckDuckGo" }],
            "pages": [], "allowed_searches": true, "allowed_pages": 0 });
        let web = Web::of(&old).unwrap();
        assert!(web.searches.iter().all(|s| s.allowed));
    }

    /// The number of a turn begins again with the shell; the key says which run, so two runs' turns do not overwrite each other.
    #[test]
    fn the_turns_of_two_runs_of_the_shell_are_two_lines() {
        assert_ne!(turn_key("pi:main", 1000, 1), turn_key("pi:main", 2000, 1));
        assert_ne!(turn_key("pi:main", 1000, 1), turn_key("pi:main", 1000, 2));
        assert_ne!(turn_key("pi:main", 1000, 1), turn_key("hermes:main", 1000, 1));
        let f = scratch("runs");
        let mut first = turn(&[("a", "DuckDuckGo")], &[], (true, 0));
        first.turn = turn_key("pi:main", 1000, 1);
        let mut second = turn(&[("b", "DuckDuckGo"), ("c", "DuckDuckGo")], &[], (true, 0));
        second.turn = turn_key("pi:main", 2000, 1);
        assert!(web_written_at(&f, &first) && web_written_at(&f, &second));
        let seen = web_since_at(&f, 0);
        assert_eq!(seen.len(), 2, "the second run's first turn did not overwrite the first run's");
        assert_eq!(seen[0].searches.len(), 1);
        assert_eq!(seen[1].searches.len(), 2);
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    /// A full file is renamed whole beside the live one; a turn written before that is still today's.
    #[test]
    fn the_files_renamed_the_same_day_are_read_too_and_the_later_line_of_a_turn_wins() {
        let f = scratch("renamed");
        let mut early = turn(&[("a", "DuckDuckGo")], &[], (true, 0));
        early.turn = turn_key("pi:main", 1000, 1);
        let mut other = turn(&[("c", "DuckDuckGo")], &[], (true, 0));
        other.turn = turn_key("hermes:main", 1000, 1);
        assert!(web_written_at(&f, &early) && web_written_at(&f, &other));
        std::fs::rename(&f, renamed_name(&f, 150)).unwrap();
        // The turn goes on after the rename: its later line is in the new live file.
        early.searches.push(Search { words: "b".into(), place: "DuckDuckGo".into(), allowed: true });
        assert!(web_written_at(&f, &early));
        let seen = web_since_at(&f, 0);
        assert_eq!(seen.len(), 2, "the turn that was only in the renamed file is there");
        let pi = seen.iter().find(|w| w.agent == "pi:main").unwrap();
        assert_eq!(pi.searches.len(), 2, "the later line, from the live file, wins");
        assert!(web_since_at(&f, 151).iter().all(|w| w.unix >= 151), "from `since` on");
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn nothing_here_goes_to_a_log() {
        let production = include_str!("web.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("tracing::info") && !production.contains("tracing::debug") && !production.contains("println!"));
        assert!(production.matches("tracing::").count() == 1, "the one warning says that a line could not be kept, with the error and nothing of the turn");
    }
}
