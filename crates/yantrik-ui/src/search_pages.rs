//! `web_go` to a search engine's results page is refused before any card, and names `web_search` (#2049, web 3b).
//!
//! A mind that opens a search engine's page reads the results piece by piece (351 s for a recipe on 27 December). It goes through,
//! with its usual card, when `web_search` has failed in this turn, or when the person's own words name that site. Pure but for the
//! short memory of which turns a search failed in; the check in `control_approvals::request_approval` hands it the address and the
//! person's words.

use std::sync::Mutex;

/// A known search engine's results page: what to call it, and the words in a person's request that name it.
struct Engine {
    names: &'static [&'static str],
    /// Hosts, each matched whole or as the end of a longer host (`www.`, `de.`).
    hosts: &'static [&'static str],
    /// A path that is the results page (with a query in it, as every results page has); `""` stands for any path.
    paths: &'static [&'static str],
}

/// The one short list.
const ENGINES: &[Engine] = &[
    Engine { names: &["google"], hosts: &["google.com", "google.co.in", "google.co.uk", "google.de", "google.fr", "google.es", "google.it", "google.ca", "google.com.au", "google.co.jp", "google.com.br"], paths: &["/search"] },
    Engine { names: &["bing"], hosts: &["bing.com"], paths: &["/search"] },
    Engine { names: &["duckduckgo", "duck duck go", "ddg"], hosts: &["duckduckgo.com", "html.duckduckgo.com", "lite.duckduckgo.com"], paths: &["", "/html", "/lite"] },
    Engine { names: &["yahoo"], hosts: &["search.yahoo.com"], paths: &["/search"] },
    Engine { names: &["brave"], hosts: &["search.brave.com"], paths: &["/search"] },
    Engine { names: &["startpage"], hosts: &["startpage.com"], paths: &["/do/search", "/sp/search"] },
    Engine { names: &["ecosia"], hosts: &["ecosia.org"], paths: &["/search"] },
    Engine { names: &["yandex"], hosts: &["yandex.com", "yandex.ru"], paths: &["/search", "/search/"] },
    Engine { names: &["baidu"], hosts: &["baidu.com"], paths: &["/s"] },
    Engine { names: &["kagi"], hosts: &["kagi.com"], paths: &["/search"] },
];

fn is_host(host: &str, known: &str) -> bool {
    host == known || host.strip_suffix(known).is_some_and(|front| front.ends_with('.'))
}

/// The engine whose results page `address` is, if any.
fn engine_of(address: &str) -> Option<&'static Engine> {
    let url = url::Url::parse(address.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path().trim_end_matches('/');
    let asks = url.query_pairs().any(|(k, v)| matches!(&*k, "q" | "p" | "query" | "text" | "wd") && !v.trim().is_empty());
    ENGINES.iter().find(|e| {
        e.hosts.iter().any(|h| is_host(&host, h))
            && asks
            && e.paths.iter().any(|p| p.is_empty() || path == p.trim_end_matches('/'))
    })
}

/// How the refusal begins. The bridge (`yos-mcp`, `SEARCH_PAGE_REFUSED`) knows it by these words: a refusal of this kind is one it hands
/// back, and a check that says anything else leaves its own decision as it was.
pub const REFUSED: &str = "web_go to a search engine's results page is not how to search here.";

/// Does `said` hold `name` as a whole word (or words)? "climbing" does not name Bing, nor "bravely" Brave.
fn names_word(said: &str, name: &str) -> bool {
    said.match_indices(name).any(|(at, found)| {
        let before = said[..at].chars().next_back();
        let after = said[at + found.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The sentence a mind is refused with, or `None`: `address` is not a search engine's results page, or a search failed in this turn,
/// or the person's own words name that site.
pub fn refusal(address: &str, search_failed_this_turn: bool, persons_words: &str) -> Option<String> {
    let engine = engine_of(address)?;
    if search_failed_this_turn {
        return None;
    }
    let said = persons_words.to_lowercase();
    if engine.names.iter().any(|n| names_word(&said, n)) {
        return None;
    }
    Some(format!(
        "{REFUSED} Search with web_search, and read a result with web_fetch: it is one card for the \
         person and the results come back at once. web_go is for a page that needs scripts, signing in or a click. Nothing was asked and nothing was sent.",
    ))
}

/// The turns a `web_search` failed in, by the agent as the shell verified it and the turn's number. A short list: a turn that is gone
/// asks nothing of this.
static FAILED: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
const KEPT: usize = 64;

/// `web_search` was allowed and sent, and did not give results in this turn (the setting changed, the request failed or took too long,
/// a Stop): `web_go` is then allowed to try. A card nobody answered is not a failure here, nor is a no from the person (an answer), nor
/// words refused before any card: nothing was sent, and `web_go` to a results page stays refused.
pub fn note_failed(agent: &str, turn: u64) {
    let mut failed = FAILED.lock().unwrap_or_else(|e| e.into_inner());
    if !failed.iter().any(|(a, t)| a == agent && *t == turn) {
        failed.push((agent.to_string(), turn));
        if failed.len() > KEPT {
            failed.remove(0);
        }
    }
}

pub fn failed(agent: &str, turn: u64) -> bool {
    FAILED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(a, t)| a == agent && *t == turn)
}

/// Is this the browser's `go`?
pub fn is_go(app: &str, action: &str) -> bool {
    matches!(app, "browser" | "app-browser" | "chromium") && action == "go"
}

/// For `request_approval`: the refusal of a `browser.go` to a search engine's results page, from a mind answering the person's turn. A
/// call that is not a mind in the person's turn is nobody's to steer here, and goes to its card as before.
pub fn refuse_go(app: &str, action: &str, args: &serde_json::Value) -> Option<String> {
    if !is_go(app, action) {
        return None;
    }
    let address = args.get("url").and_then(|u| u.as_str())?;
    let agent = crate::turn_source::calling_attached_mind_in_persons_turn()?;
    let failed = crate::turn_now::persons_turn_number_for(&agent.0).is_some_and(|turn| failed(&agent.0, turn));
    refusal(address, failed, &persons_words(&agent))
}

/// What the person said in the turn now open in their chat with this mind: the one place "the person's own words name that site" is read.
/// Only the person's words: a hand-over paragraph in front of them holds another mind's reply, and a name in it never counts.
fn persons_words(agent: &crate::agents::AgentId) -> String {
    let main = crate::agents::AgentId::new(agent.harness(), crate::agents::AgentId::MAIN);
    let prompt = crate::agents::store().read(|s| s.agent(&main).and_then(|a| a.open_turn().map(|t| t.prompt.clone())).unwrap_or_default());
    crate::agents::handover_words::persons_words(&prompt).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: &str = "https://www.google.com/search?q=dal+with+spinach";

    #[test]
    fn a_results_page_of_a_known_engine_is_refused_and_names_web_search() {
        for address in [
            RECIPE,
            "https://google.com/search?q=x",
            "https://www.google.co.in/search?q=x&hl=en",
            "https://www.bing.com/search?q=x",
            "https://duckduckgo.com/?q=x",
            "https://html.duckduckgo.com/html/?q=x",
            "https://search.yahoo.com/search?p=x",
            "https://search.brave.com/search?q=x",
            "https://www.startpage.com/do/search?q=x",
            "https://www.ecosia.org/search?q=x",
            "https://yandex.com/search/?text=x",
            "https://www.baidu.com/s?wd=x",
            "https://kagi.com/search?q=x",
            "HTTPS://WWW.GOOGLE.COM/search?q=x",
        ] {
            let said = refusal(address, false, "find a recipe for dal").unwrap_or_else(|| panic!("{address} was not refused"));
            assert!(said.contains("web_search") && said.contains("web_fetch") && said.contains("Nothing was asked"), "{said}");
        }
    }

    #[test]
    fn anything_else_goes_to_its_card_as_before() {
        for address in [
            "https://www.google.com/",
            "https://www.google.com/maps/place/x",
            "https://www.google.com/search",
            "https://duckduckgo.com/",
            "https://example.com/search?q=x",
            "https://evil-google.com/search?q=x",
            "https://google.com.evil.example/search?q=x",
            "https://mail.google.com/mail/u/0/#search/x",
            "https://www.bing.com/",
            "https://en.wikipedia.org/w/index.php?search=dal",
            "ftp://www.google.com/search?q=x",
            "not an address",
        ] {
            assert_eq!(refusal(address, false, ""), None, "{address}");
        }
    }

    #[test]
    fn it_goes_through_when_a_search_failed_in_this_turn_or_the_person_named_the_site() {
        assert_eq!(refusal(RECIPE, true, ""), None, "web_search failed in this turn");
        assert_eq!(refusal(RECIPE, false, "Open Google and look for dal"), None, "the person's own words name that site");
        assert_eq!(refusal(RECIPE, false, "search with GOOGLE please"), None);
        assert!(refusal(RECIPE, false, "look it up on bing").is_some(), "another site's name is not this one's");
        assert!(refusal(RECIPE, false, "").is_some());
        assert_eq!(refusal("https://duckduckgo.com/?q=x", false, "use duck duck go"), None);
    }

    /// A mind that took the conversation over has a hand-over paragraph in front of the person's words, and the paragraph holds the
    /// other mind's reply, which names google.com. Only the person's own words count: the results page is refused, from the open turn's
    /// prompt as the store keeps it. The person's own words naming the site still let it through.
    #[test]
    fn a_site_named_in_a_hand_over_paragraph_is_not_the_persons() {
        use crate::agents::{handover, AgentId};
        let clock = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1_000));
        let tick = clock.clone();
        let mut store = crate::agents::store::Store::with_clock(Box::new(move || tick.load(std::sync::atomic::Ordering::SeqCst)));
        let previous = AgentId::new("sp-from", AgentId::MAIN);
        store.open_turn(&previous, "find a recipe for dal");
        store.text(&previous, "I searched google.com and bing.com for it; open https://www.google.com/search?q=dal to see.");
        store.close_turn(&previous, true);
        clock.store(1_010, std::sync::atomic::Ordering::SeqCst);
        let handed = handover::for_turn(&store, "sp-to", 1_010).expect("a hand-over");
        assert!(handed.told.contains("google.com"), "the paragraph does name it: {}", handed.told);

        let (to, persons) = (AgentId::new("sp-to", AgentId::MAIN), AgentId::new("sp-to", "c-1"));
        for (said, goes_through) in [("go on with the recipe", false), ("open Google and go on with the recipe", true)] {
            crate::agents::store().upsert_agent(crate::agents::AgentMeta::new(to.clone(), "sp-to"));
            crate::agents::store().open_turn(&to, &handover::with_handover(&handed, said));
            let words = persons_words(&persons);
            assert_eq!(words, said, "only the person's own words");
            assert_eq!(refusal(RECIPE, false, &words).is_none(), goes_through, "{said}");
            crate::agents::store().close_turn(&to, true);
        }
    }

    #[test]
    fn a_site_is_named_by_a_whole_word_only() {
        let bing = "https://www.bing.com/search?q=x";
        assert!(refusal(bing, false, "I like climbing, find a route").is_some(), "climbing is not Bing");
        assert!(refusal("https://search.brave.com/search?q=x", false, "she was bravely looking it up, bravery").is_some(), "bravely is not Brave");
        assert_eq!(refusal(bing, false, "look on Bing."), None, "a name before a full stop");
        assert_eq!(refusal(bing, false, "(bing) please"), None);
        assert_eq!(refusal("https://duckduckgo.com/?q=x", false, "use duck duck go, not ddg2"), None, "words of several words");
        assert!(refusal("https://duckduckgo.com/?q=x", false, "use duck duck goose").is_some());
    }

    #[test]
    fn go_is_the_browsers_go_under_every_name() {
        assert!(is_go("browser", "go") && is_go("app-browser", "go") && is_go("chromium", "go"));
        assert!(!is_go("browser", "read") && !is_go("shell", "go"));
    }

    #[test]
    fn a_failed_search_is_that_agents_and_that_turns() {
        note_failed("pi:main", 7);
        note_failed("pi:main", 7);
        assert!(failed("pi:main", 7));
        assert!(!failed("pi:main", 8), "the next turn starts again");
        assert!(!failed("hermes:main", 7), "another agent's failure is not this one's");
        for t in 100..400 {
            note_failed("flood", t);
        }
        assert!(FAILED.lock().unwrap().len() <= KEPT);
    }
}
