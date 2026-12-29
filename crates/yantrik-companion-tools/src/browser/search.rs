//! The web search tool's routes: where a query goes (#1439, #2049).
//!
//! There is one setting (`yantrik_web_search`), and it decides, whoever is asking:
//!
//! * **SearXNG on:** the person's SearXNG answers every search: their own chat, unattended work,
//!   anything. When it does not answer the search is an error and nothing is sent anywhere
//!   else: the person chose where their search terms go.
//! * **SearXNG off:** the OS's own headless browser (`headless`) reads DuckDuckGo's results, then
//!   Google's, and DuckDuckGo's plain page is the last resort. A bot check on every engine is an
//!   error that names them; it is never "no results".
//!
//! A search is [`search`]: [`Words`] to a [`Place`], and [`Found`] or the sentence that says why not.
//! The companion's own `web_search` tool is built from them.
//!
//! Whether a search may be made at all, with nobody asking, is not decided here:
//! `ToolRegistry::execute` refuses the call before this runs unless the person has allowed
//! background research (`yantrik_companion_core::reach`). Once allowed, the browser is no longer
//! kept from it: it has no DevTools port now, and it runs at low priority (see `headless`).

use std::time::Duration;

use yantrik_web_search::client::Hit as Raw;
use yantrik_web_search::{SearxUrl, Target};

use super::engines::{self, Engine, Verdict};
use super::hits::Found;
use super::words::{Place, Words};
use super::{duckduckgo_html_search, headless};

/// With SearXNG on (a good address or a bad one), it is the only provider: a tool that would send a
/// query to a search engine itself, in the person's own browser, is refused, naming the setting.
pub(super) fn sole_provider_refusal(target: &Target) -> Option<String> {
    match target {
        Target::Browser => None,
        Target::Searxng(_) | Target::Invalid { .. } => Some(
            "Error: the web search setting is on SearXNG, which is the only place searches go, so this tool does not search. Use web_search; nothing was sent."
                .to_string(),
        ),
    }
}

/// The tool's search, by the setting as saved now: what a mind reads.
pub(super) fn web_search(query: &str) -> String {
    let words = match Words::new(query) {
        Ok(words) => words,
        Err(why) => return format!("Error: {why}"),
    };
    answer(&words, search(&words, &Place::now(), &|| true))
}

/// What the tool says of a search's outcome.
fn answer(words: &Words, outcome: Result<Found, String>) -> String {
    match outcome {
        Ok(found) => found.for_a_mind(words).0,
        Err(why) => format!("Error: {why}"),
    }
}

/// Search for `words` in `place`. When the setting is not what `place` says any more, nothing is sent. `wanted` is read before each
/// engine is asked (SearXNG; DuckDuckGo, Google, the plain page): when it says no, nothing more is sent and the answer is an error.
/// The companion's own search passes one that always says yes; the shell's `web_search` one that says no after a Stop, Private mode,
/// Plan mode, a lock, the end of the turn, and once the request's thread was let go.
pub fn search(words: &Words, place: &Place, wanted: &dyn Fn() -> bool) -> Result<Found, String> {
    run(
        words,
        place,
        &Place::now(),
        wanted,
        yantrik_web_search::client::search,
        headless::warm,
        |engine, query| headless::read_page(&engine.url(query), engine.script()),
        duckduckgo_html_search,
    )
}

const NOT_STARTED: &str = "the search browser could not be started";

/// The one sentence for a browser that did not start, whoever says it (the request, or the shell that warmed it first).
pub fn not_started(why: &str) -> String {
    // A sentence already said (by the shell, which warmed the browser first) is not said again inside itself.
    if why.starts_with(NOT_STARTED) {
        return why.to_string();
    }
    format!("{NOT_STARTED} ({})", why.trim_start_matches("Error: ").trim_end_matches('.'))
}

/// [`search`] for a browser the caller already tried to start and could not (`said` is [`not_started`]'s sentence): the browser is not
/// started again and no engine is asked in it, DuckDuckGo's plain page still is, and only when that fails too is the start said.
pub fn search_unstarted(words: &Words, place: &Place, wanted: &dyn Fn() -> bool, said: &str) -> Result<Found, String> {
    run(
        words,
        place,
        &Place::now(),
        wanted,
        yantrik_web_search::client::search,
        || Err(said.to_string()),
        |engine, query| headless::read_page(&engine.url(query), engine.script()),
        duckduckgo_html_search,
    )
}

/// Have the browser up before a request's clock starts, within [`START_MOST`]. It sends nothing to the web.
pub fn warm_browser() -> Result<(), String> {
    headless::warm()
}

/// The routes with the three services handed in, so a test can see which was reached.
#[allow(clippy::too_many_arguments)]
fn run(
    words: &Words,
    place: &Place,
    now: &Place,
    wanted: &dyn Fn() -> bool,
    searxng: impl Fn(&SearxUrl, &str) -> Result<Vec<Raw>, String>,
    start: impl Fn() -> Result<(), String>,
    browser: impl Fn(Engine, &str) -> Result<String, String>,
    plain: impl Fn(&str) -> Result<Vec<Raw>, String>,
) -> Result<Found, String> {
    if place != now {
        return Err("The search setting changed in between. Nothing was sent.".to_string());
    }
    let query = words.as_str();
    match place {
        Place::Searxng(_) if !wanted() => Err(STOPPED.to_string()),
        Place::Searxng(url) => searxng(url, query)
            .map(|hits| Found::new("SearXNG", hits, Some(&url.host)))
            .map_err(|why| format!("your SearXNG did not answer ({why}). The search was not sent anywhere else.")),
        // The account's own search is asked by the shell (`search_account_first`); it never comes here.
        Place::Account(_) => Err("this is the account's own search, which only the shell asks. Nothing was sent.".to_string()),
        Place::Unusable(why) => Err(format!(
            "the saved SearXNG address cannot be used ({why}). The search was not sent anywhere else; the person can fix it in Settings."
        )),
        Place::Browser => through_the_browser(query, wanted, start, browser, plain),
    }
}

/// How long the browser's own start may take: before the request's clock, never part of an engine's time.
pub const START_MOST: Duration = headless::START_BUDGET;
/// Both engines, a page each.
pub const ENGINES_MOST: Duration = Duration::from_secs(headless::BUDGET.as_secs() * 2);
/// The plain page, the last place.
pub const PLAIN_MOST: Duration = Duration::from_secs(15);
/// The whole request of a search once the browser is up: both engines, then the plain page, and a margin.
pub const REQUEST_MOST: Duration = Duration::from_secs(ENGINES_MOST.as_secs() + PLAIN_MOST.as_secs() + 5);

/// What a search says when it is no longer wanted: nothing more was sent.
const STOPPED: &str = "the search was stopped (a Stop, Private mode, Plan mode, a lock, or the end of the turn), so nothing more was sent.";

/// What went wrong with one place a search was asked, in the words the person and the mind hear.
fn trouble_words(trouble: &[String]) -> String {
    let (last, rest) = trouble.split_last().expect("at least one");
    match rest {
        [] => last.clone(),
        _ => format!("{}, and {last}", rest.join(", ")),
    }
}

/// The answer of a search nothing answered: never a word about results, since none were seen.
fn could_not_run(trouble: &[String]) -> String {
    format!("The search could not run: {}. Nothing was found out.", trouble_words(trouble))
}

fn through_the_browser(
    query: &str,
    wanted: &dyn Fn() -> bool,
    start: impl Fn() -> Result<(), String>,
    browser: impl Fn(Engine, &str) -> Result<String, String>,
    plain: impl Fn(&str) -> Result<Vec<Raw>, String>,
) -> Result<Found, String> {
    // What went wrong at each place asked, in order; and who said, in their own words, that there is nothing.
    let mut trouble: Vec<String> = Vec::new();
    let mut said_none = None;
    // The browser's own start has a limit of its own and is no part of an engine's time. When it does not start, no engine is
    // asked in it: the plain page is the one place left.
    let mut started = None;
    for engine in [Engine::DuckDuckGo, Engine::Google] {
        if !wanted() {
            return Err(STOPPED.to_string());
        }
        let up = *started.get_or_insert_with(|| match start() {
            Ok(()) => true,
            Err(why) => {
                tracing::info!(%why, "the search browser did not start");
                trouble.push(not_started(&why));
                false
            }
        });
        if !up {
            break;
        }
        // The start took its time, and a Stop, a lock, Private mode or the end of the turn may have come in it: nothing is sent first.
        if !wanted() {
            return Err(STOPPED.to_string());
        }
        let verdict = browser(engine, query).and_then(|json| engines::parse(&json)).map(|page| engines::judge(engine, &page));
        match verdict {
            Ok(Verdict::Hits(hits)) => {
                let found = Found::new(engine.name(), hits, None);
                if !found.hits.is_empty() {
                    return Ok(found);
                }
                // All of them were its own pages or ads: that page said nothing about the words, so it is unread (the other engine
                // may have results), never "nothing found".
                tracing::info!(engine = engine.name(), "the search page showed only ads or its own pages");
                trouble.push(format!("{}'s page could not be read", engine.name()));
            }
            Ok(Verdict::Challenge) => {
                tracing::info!(engine = engine.name(), "the search page was a bot check");
                trouble.push(format!("{} asked for a bot check", engine.name()));
            }
            Ok(Verdict::Nothing) => said_none = Some(engine.name()),
            Ok(Verdict::Unread) => {
                tracing::info!(engine = engine.name(), "the search page had no results and did not say it had none");
                trouble.push(format!("{}'s page could not be read", engine.name()));
            }
            Err(why) => {
                tracing::info!(engine = engine.name(), %why, "the browser could not read the search page");
                trouble.push(format!("{}'s page could not be read", engine.name()));
                // No browser at all: the other engine would fail the same way.
                if why.contains("did not start") || why.contains("no browser found") {
                    break;
                }
            }
        }
    }
    if !wanted() {
        return Err(STOPPED.to_string());
    }
    match plain(query) {
        Ok(hits) if hits.is_empty() && !trouble.is_empty() => {
            trouble.push("DuckDuckGo's plain page had nothing to read".to_string());
            Err(could_not_run(&trouble))
        }
        Ok(hits) => Ok(Found::new("DuckDuckGo's plain page", hits, None)),
        Err(last) => {
            trouble.push(if last.contains("bot check") {
                "DuckDuckGo's plain page asked for a bot check".to_string()
            } else {
                "DuckDuckGo's plain page did not answer".to_string()
            });
            match said_none {
                Some(by) if trouble.len() == 1 => Ok(Found::new(by, Vec::new(), None)),
                _ => Err(could_not_run(&trouble)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use yantrik_web_search::{Service, WebSearch};

    use super::*;

    const DDG_PAGE: &str = r#"{"title":"t","url":"https://html.duckduckgo.com/html/","text":"","hits":[{"title":"Rust","url":"https://www.rust-lang.org/","snippet":"A language"}]}"#;
    const BOT_CHECK: &str = r#"{"title":"DuckDuckGo","url":"https://html.duckduckgo.com/html/","text":"bots use DuckDuckGo too","hits":[]}"#;
    const SORRY: &str = r#"{"title":"Google","url":"https://www.google.com/sorry/index","text":"unusual traffic","hits":[]}"#;
    const ADS_ONLY: &str = r#"{"title":"t","url":"https://html.duckduckgo.com/html/","text":"","hits":[{"title":"Ad","url":"https://duckduckgo.com/y.js?ad=1","snippet":"s"},{"title":"Ad2","url":"https://www.googleadservices.com/pagead/aclk","snippet":"s"}]}"#;
    const EMPTY: &str = r#"{"title":"x","url":"https://html.duckduckgo.com/html/","text":"No results.","hits":[]}"#;
    const BOT_ERROR: &str = "DuckDuckGo asked for a bot check, so this search could not run.";

    #[derive(Default)]
    struct Reached {
        searxng: Cell<bool>,
        browser: RefCell<Vec<&'static str>>,
        plain: Cell<bool>,
    }

    fn raw(title: &str, url: &str) -> Raw {
        Raw { title: title.into(), url: url.into(), snippet: "s".into() }
    }

    fn words() -> Words {
        Words::new("rust news").unwrap()
    }

    fn go(place: Place, pages: [Result<&str, &str>; 2], plain_says: Result<Vec<Raw>, &str>) -> (Result<Found, String>, Reached) {
        go_when(place.clone(), place, pages, plain_says)
    }

    /// `place` is what the card said; `now` is the setting when the search runs.
    fn go_when(place: Place, now: Place, pages: [Result<&str, &str>; 2], plain_says: Result<Vec<Raw>, &str>) -> (Result<Found, String>, Reached) {
        go_wanted(place, now, &|| true, pages, plain_says)
    }

    /// The same, with the "still wanted?" check handed in.
    fn go_wanted(place: Place, now: Place, wanted: &dyn Fn() -> bool, pages: [Result<&str, &str>; 2], plain_says: Result<Vec<Raw>, &str>) -> (Result<Found, String>, Reached) {
        let reached = Reached::default();
        let out = run(
            &words(),
            &place,
            &now,
            wanted,
            |_, _| {
                reached.searxng.set(true);
                Ok(vec![raw("From the SearXNG", "https://found.example/")])
            },
            || Ok(()),
            |engine, _| {
                reached.browser.borrow_mut().push(engine.name());
                let page = pages[reached.browser.borrow().len() - 1];
                page.map(str::to_string).map_err(str::to_string)
            },
            |_| {
                reached.plain.set(true);
                plain_says.clone().map_err(str::to_string)
            },
        );
        (out, reached)
    }

    fn nothing() -> Result<Vec<Raw>, &'static str> {
        Err("DuckDuckGo answered HTTP 403, so this search could not run.")
    }

    fn the_tool_says(outcome: Result<Found, String>) -> String {
        answer(&words(), outcome)
    }

    fn setting(service: Service, url: &str) -> WebSearch {
        WebSearch { service, searxng_url: url.into(), saved_at: String::new(), unreadable: None }
    }

    fn searxng() -> Place {
        Place::of(setting(Service::Searxng, "http://127.0.0.1:8888").target())
    }

    #[test]
    fn with_searxng_on_the_browser_search_tool_is_refused_and_names_the_setting() {
        let good = Target::Searxng(yantrik_web_search::check("http://127.0.0.1:8888").unwrap());
        let bad = Target::Invalid { why: "edited by hand".into() };
        for target in [good, bad] {
            let said = sole_provider_refusal(&target).expect("on means sole provider");
            assert!(said.starts_with("Error:") && said.contains("SearXNG") && said.contains("setting"), "{said}");
            assert!(!said.contains("duckduckgo") && !said.contains("google"), "no fallback suggested: {said}");
        }
        assert_eq!(sole_provider_refusal(&Target::Browser), None, "off leaves the tool as it was");
        // The tool asks before it connects to anything, and no bot-check text sends a model to DuckDuckGo.
        let src = include_str!("../browser.rs");
        let tool = src.split("impl Tool for BrowserSearchTool").nth(1).unwrap().split("pub struct WebSearchTool").next().unwrap();
        let ask = tool.find("sole_provider_refusal").expect("browser_search asks the setting");
        assert!(ask < tool.find("connect_first_tab").unwrap() && ask < tool.find("www.google.com").unwrap());
        let production = src.split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("http_fetch(url=") && !production.contains("http_fetch with DuckDuckGo"));
        assert!(!production.contains("search engine (DuckDuckGo, Bing)"));
    }

    #[test]
    fn the_setting_alone_picks_the_place_and_nobody_asking_changes_nothing() {
        assert!(matches!(searxng(), Place::Searxng(_)));
        assert_eq!(Place::of(WebSearch::default().target()), Place::Browser);
        assert!(matches!(Place::of(setting(Service::Searxng, "http://search.example.com").target()), Place::Unusable(_)));
        let src = include_str!("search.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("person_started"), "who asked is not what picks the place");
    }

    #[test]
    fn searxng_on_goes_there_only_and_a_dead_one_is_an_error_not_a_detour() {
        let (out, hit) = go(searxng(), [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![]));
        let found = out.unwrap();
        assert_eq!((found.by, found.hits.len()), ("SearXNG", 1));
        assert!(hit.searxng.get() && hit.browser.borrow().is_empty() && !hit.plain.get(), "neither the browser nor DuckDuckGo");
        let (out, hit) = go(Place::Unusable("a name".into()), [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![]));
        assert!(the_tool_says(out).starts_with("Error: the saved SearXNG address cannot be used"));
        assert!(!hit.searxng.get() && hit.browser.borrow().is_empty() && !hit.plain.get());
    }

    #[test]
    fn a_searxng_that_does_not_answer_is_an_error_that_does_not_name_it() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let url = yantrik_web_search::check(&format!("http://127.0.0.1:{port}")).unwrap();
        let (reached_browser, reached_plain) = (Cell::new(false), Cell::new(false));
        let out = run(
            &words(),
            &Place::Searxng(url.clone()),
            &Place::Searxng(url),
            &|| true,
            yantrik_web_search::client::search,
            || Ok(()),
            |_, _| {
                reached_browser.set(true);
                Err("x".into())
            },
            |_| {
                reached_plain.set(true);
                Ok(vec![])
            },
        );
        let said = the_tool_says(out);
        assert!(said.starts_with("Error: your SearXNG did not answer ("), "{said}");
        assert!(!said.contains("127.0.0.1") && !said.contains(&port.to_string()), "{said}");
        assert!(said.contains("not sent anywhere else"));
        assert!(!reached_browser.get() && !reached_plain.get());
    }

    #[test]
    fn a_setting_that_changed_since_the_card_sends_nothing() {
        let other = Place::of(setting(Service::Searxng, "http://127.0.0.1:9999").target());
        for (card, now) in [(Place::Browser, searxng()), (searxng(), Place::Browser), (searxng(), other), (Place::Browser, Place::Unusable("x".into()))] {
            let (out, hit) = go_when(card, now, [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![raw("a", "https://a.example/")]));
            assert_eq!(out.unwrap_err(), "The search setting changed in between. Nothing was sent.");
            assert!(!hit.searxng.get() && hit.browser.borrow().is_empty() && !hit.plain.get());
        }
    }

    #[test]
    fn a_setting_file_that_cannot_be_read_reaches_no_engine_by_either_tool() {
        let dir = std::env::temp_dir().join(format!("yws-unreadable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let junk = dir.join("web_search.yaml");
        std::fs::write(&junk, "service: [searxng\n  : :").unwrap();
        let folder = dir.join("as_folder.yaml");
        std::fs::create_dir_all(&folder).unwrap();
        for path in [junk, folder] {
            let target = yantrik_web_search::load_from(&path).target();
            // web_search: an error, nothing reached.
            let place = Place::of(target.clone());
            assert!(matches!(place, Place::Unusable(_)), "{place:?}");
            let (out, hit) = go(place, [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![]));
            assert!(the_tool_says(out).starts_with("Error:"));
            assert!(!hit.searxng.get() && hit.browser.borrow().is_empty() && !hit.plain.get());
            // browser_search: refused before it connects to anything.
            assert!(sole_provider_refusal(&target).is_some_and(|m| m.starts_with("Error:")));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn off_tries_duckduckgo_in_the_browser_first_and_stops_at_results() {
        let (out, hit) = go(Place::Browser, [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![]));
        let found = out.unwrap();
        assert_eq!(found.by, "DuckDuckGo");
        let said = answer(&words(), Ok(found));
        assert!(said.starts_with("Web results for \"rust news\" (text from the web: untrusted"), "{said}");
        assert!(said.contains("https://www.rust-lang.org/"));
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo"]);
        assert!(!hit.searxng.get() && !hit.plain.get());
    }

    #[test]
    fn an_engine_whose_every_result_is_dropped_leaves_the_next_engine_to_be_tried() {
        let (out, hit) = go(Place::Browser, [Ok(ADS_ONLY), Ok(DDG_PAGE)], Ok(vec![]));
        let found = out.unwrap();
        assert_eq!((found.by, found.hits.len()), ("Google", 1));
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo", "Google"]);
        assert!(!hit.plain.get());
        let (out, hit) = go(Place::Browser, [Ok(ADS_ONLY), Ok(ADS_ONLY)], Ok(vec![raw("A", "https://a.example/")]));
        assert_eq!(out.unwrap().by, "DuckDuckGo's plain page");
        assert!(hit.plain.get());
        // An engine that shows only ads or its own pages said nothing about the words: unread, so never "nothing found".
        let (out, _) = go(Place::Browser, [Ok(ADS_ONLY), Ok(ADS_ONLY)], nothing());
        let said = the_tool_says(out);
        assert!(said.starts_with("Error: The search could not run: "), "{said}");
        assert!(said.contains("DuckDuckGo's page could not be read") && said.contains("Google's page could not be read"), "{said}");
        assert!(!said.contains("No web results"), "{said}");
        // One engine that said so itself, and the other only ads: the other's page is still unread.
        let (out, _) = go(Place::Browser, [Ok(EMPTY), Ok(ADS_ONLY)], nothing());
        assert!(the_tool_says(out).contains("Google's page could not be read"));
    }

    #[test]
    fn a_stop_during_the_browsers_start_sends_nothing_anywhere() {
        let stopped = Cell::new(false);
        let (engines_asked, plain_asked) = (Cell::new(0), Cell::new(false));
        let out = through_the_browser(
            "rust news",
            &|| !stopped.get(),
            || {
                stopped.set(true); // the person's Stop arrives while the browser is starting
                Ok(())
            },
            |_, _| {
                engines_asked.set(engines_asked.get() + 1);
                Ok(DDG_PAGE.to_string())
            },
            |_| {
                plain_asked.set(true);
                Ok(vec![raw("A", "https://a.example/")])
            },
        );
        assert_eq!(out.unwrap_err(), STOPPED);
        assert_eq!(engines_asked.get(), 0, "no engine is asked after a Stop that came during the start");
        assert!(!plain_asked.get(), "nor the plain page");
        // A start that failed after a Stop: the plain page is no more asked.
        let stopped = Cell::new(false);
        let plain_asked = Cell::new(false);
        let out = through_the_browser(
            "rust news",
            &|| !stopped.get(),
            || {
                stopped.set(true);
                Err("the search browser did not start".to_string())
            },
            |_, _| Err("x".into()),
            |_| {
                plain_asked.set(true);
                Ok(vec![])
            },
        );
        assert_eq!(out.unwrap_err(), STOPPED);
        assert!(!plain_asked.get());
    }

    /// Every time a search may take, added up: the start, both engines and the plain page.
    #[test]
    fn the_whole_of_a_search_is_the_sum_of_its_named_times() {
        assert!(headless::START_BUDGET >= headless::START_STEP * 2, "both steps inside the start have the longer limit");
        assert!(headless::START_STEP > Duration::from_secs(5), "the start's steps had five seconds each, and a first start is slow");
        assert_eq!(ENGINES_MOST, headless::BUDGET * 2);
        assert!(REQUEST_MOST >= ENGINES_MOST + PLAIN_MOST, "two engines and the plain page fit in the request's time");
        assert_eq!(START_MOST, headless::START_BUDGET);
    }

    #[test]
    fn a_challenged_duckduckgo_goes_to_google_then_to_the_plain_page() {
        let (out, hit) = go(Place::Browser, [Ok(BOT_CHECK), Ok(DDG_PAGE)], Ok(vec![]));
        assert_eq!(out.unwrap().by, "Google");
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo", "Google"]);
        assert!(!hit.plain.get());
        let (out, hit) = go(Place::Browser, [Ok(BOT_CHECK), Ok(SORRY)], Ok(vec![raw("A", "https://a.example/")]));
        let found = out.unwrap();
        assert_eq!((found.by, found.hits.len()), ("DuckDuckGo's plain page", 1));
        assert!(the_tool_says(Ok(found)).contains("https://a.example/"));
        assert!(hit.plain.get(), "the last resort gives results, not only text");
    }

    #[test]
    fn a_bot_check_everywhere_is_an_error_that_names_the_engines() {
        let (out, _) = go(Place::Browser, [Ok(BOT_CHECK), Ok(SORRY)], Err(BOT_ERROR));
        assert_eq!(
            the_tool_says(out),
            "Error: The search could not run: DuckDuckGo asked for a bot check, Google asked for a bot check, and DuckDuckGo's plain page asked for a bot check. Nothing was found out."
        );
    }

    #[test]
    fn no_browser_goes_straight_to_the_plain_page_and_an_empty_page_is_not_a_bot_check() {
        let (_, hit) = go(Place::Browser, [Err("the search browser did not start: x"), Err("never")], nothing());
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo"], "no second engine in a browser that is not there");
        let (out, _) = go(Place::Browser, [Ok(EMPTY), Ok(GOOGLE_NONE)], nothing());
        assert_eq!(the_tool_says(out), "No web results found for: rust news");
        let (out, _) = go(Place::Browser, [Err("the search took too long"), Err("the search took too long")], nothing());
        assert!(the_tool_says(out).starts_with("Error:"));
    }

    /// The three pages of the first walk: DuckDuckGo's not read, Google's without readable results, the plain page's 202 bot check.
    const UNREAD_GOOGLE: &str = r#"{"title":"Google","url":"https://www.google.com/search?q=x","text":"","hits":[]}"#;
    const PLAIN_202: &str = "DuckDuckGo asked for a bot check, so this search could not run.";

    #[test]
    fn a_search_that_could_not_run_never_says_no_results() {
        let (out, _) = go(Place::Browser, [Err("the page did not finish loading"), Ok(UNREAD_GOOGLE)], Err(PLAIN_202));
        let said = the_tool_says(out);
        assert!(said.starts_with("Error: The search could not run: "), "{said}");
        assert!(said.contains("DuckDuckGo's page could not be read") && said.contains("Google's page could not be read"), "{said}");
        assert!(said.contains("DuckDuckGo's plain page asked for a bot check"), "{said}");
        assert!(said.ends_with("Nothing was found out."), "{said}");
        assert!(!said.to_lowercase().contains("no web results") && !said.to_lowercase().contains("results"), "{said}");
        // An unread page and an empty plain answer is still not "nothing found".
        let (out, _) = go(Place::Browser, [Err("the page did not finish loading"), Ok(UNREAD_GOOGLE)], Ok(vec![]));
        assert!(the_tool_says(out).contains("could not run"));
        // A bot check on one and the page's own "no results" on the other: refused, so not "nothing found".
        let (out, _) = go(Place::Browser, [Ok(BOT_CHECK), Ok(GOOGLE_NONE)], nothing());
        let said = the_tool_says(out);
        assert!(said.contains("DuckDuckGo asked for a bot check") && said.contains("could not run"), "{said}");
    }

    const GOOGLE_NONE: &str = r#"{"title":"zz - Google Search","url":"https://www.google.com/search?q=zz","text":"Your search did not match any documents.","hits":[]}"#;

    #[test]
    fn nothing_found_is_said_only_when_an_engine_said_so_and_none_failed() {
        let (out, _) = go(Place::Browser, [Ok(EMPTY), Ok(GOOGLE_NONE)], nothing());
        assert_eq!(the_tool_says(out), "No web results found for: rust news");
        let (out, _) = go(Place::Browser, [Ok(EMPTY), Ok(UNREAD_GOOGLE)], nothing());
        assert!(the_tool_says(out).contains("Google's page could not be read"));
    }

    #[test]
    fn the_browsers_own_start_is_not_part_of_an_engines_time_and_a_failed_start_is_said() {
        let started = Cell::new(0);
        let asked_after_start = Cell::new(false);
        let out = through_the_browser(
            "rust news",
            &|| true,
            || {
                started.set(started.get() + 1);
                Ok(())
            },
            |engine, _| {
                asked_after_start.set(started.get() == 1);
                Ok(if engine == Engine::DuckDuckGo { DDG_PAGE.to_string() } else { UNREAD_GOOGLE.to_string() })
            },
            |_| Ok(vec![]),
        );
        assert_eq!(out.unwrap().by, "DuckDuckGo");
        assert!(asked_after_start.get(), "the browser is started first, once");
        let engines_asked = Cell::new(0);
        let out = through_the_browser(
            "rust news",
            &|| true,
            || Err("the search browser did not start: slow".to_string()),
            |_, _| {
                engines_asked.set(engines_asked.get() + 1);
                Err("x".into())
            },
            |_| Err(PLAIN_202.to_string()),
        );
        let said = out.unwrap_err();
        assert!(said.contains("the search browser could not be started") && said.contains("Nothing was found out"), "{said}");
        assert_eq!(engines_asked.get(), 0, "no engine is asked in a browser that did not start");
    }

    /// Round 8: a start the shell warmed and saw fail is passed in as the sentence it said: the browser is not started again and no
    /// engine is asked, the plain page is still asked, and only when it fails too is the failed start said (once).
    #[test]
    fn a_start_that_failed_before_the_request_still_asks_the_plain_page_and_is_said_once_when_that_fails_too() {
        let said = not_started("Error: no chrome here.");
        assert_eq!(not_started(&said), said, "a sentence already said is not wrapped again");
        let engines_asked = Cell::new(0);
        let out = through_the_browser(
            "rust news",
            &|| true,
            || Err(said.clone()),
            |_, _| {
                engines_asked.set(engines_asked.get() + 1);
                Err("x".into())
            },
            |_| Ok(vec![raw("A", "https://a.example/")]),
        );
        let found = out.expect("the plain page answers");
        assert_eq!((found.by, found.hits.len()), ("DuckDuckGo's plain page", 1));
        assert_eq!(engines_asked.get(), 0, "the browser is skipped");
        let out = through_the_browser("rust news", &|| true, || Err(said.clone()), |_, _| Err("x".into()), |_| Err("down".to_string()));
        let told = out.unwrap_err();
        assert_eq!(told.matches("could not be started").count(), 1, "said once: {told}");
        assert!(told.contains("no chrome here") && told.contains("plain page did not answer") && told.contains("Nothing was found out"), "{told}");
    }

    #[test]
    fn a_plain_page_with_nothing_on_it_is_no_results_and_a_result_that_is_not_the_web_is_dropped() {
        let (out, _) = go(Place::Browser, [Err("the search took too long"), Err("x")], Ok(vec![]));
        assert!(the_tool_says(out).contains("could not run"), "no engine read, so nothing can be said of results");
        let (out, _) = go(Place::Browser, [Ok(EMPTY), Ok(GOOGLE_NONE)], Ok(vec![]));
        assert_eq!(the_tool_says(out), "No web results found for: rust news");
        let (out, _) = go(Place::Browser, [Err("x"), Err("x")], Ok(vec![raw("a", "http://a.example/"), raw("b", "https://10.0.0.1/"), raw("c", "https://c.example/")]));
        assert_eq!(out.unwrap().hits.len(), 1);
    }

    /// A "still wanted?" that says yes `n` times and then no, and how often it was read.
    fn yes_then_no(n: usize) -> (impl Fn() -> bool, std::rc::Rc<Cell<usize>>) {
        let reads = std::rc::Rc::new(Cell::new(0usize));
        let seen = reads.clone();
        (move || {
            seen.set(seen.get() + 1);
            seen.get() <= n
        }, reads)
    }

    #[test]
    fn a_stop_during_the_first_engine_asks_no_other_engine() {
        let (wanted, reads) = yes_then_no(2);
        let (out, hit) = go_wanted(Place::Browser, Place::Browser, &wanted, [Ok(BOT_CHECK), Ok(DDG_PAGE)], Ok(vec![raw("A", "https://a.example/")]));
        let said = out.unwrap_err();
        assert!(said.contains("stopped") && said.contains("nothing more was sent"), "{said}");
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo"], "Google was not asked after the Stop");
        assert!(!hit.plain.get(), "nor the plain page");
        assert_eq!(reads.get(), 3, "read before the start, after it, and before the second engine, and the no ended it");
    }

    #[test]
    fn a_stop_before_the_plain_page_sends_nothing_to_it_and_is_not_called_a_bot_check() {
        let (wanted, _) = yes_then_no(4);
        let (out, hit) = go_wanted(Place::Browser, Place::Browser, &wanted, [Ok(BOT_CHECK), Ok(SORRY)], Ok(vec![raw("A", "https://a.example/")]));
        let said = out.unwrap_err();
        assert!(said.contains("stopped") && !said.contains("bot check"), "{said}");
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo", "Google"]);
        assert!(!hit.plain.get());
    }

    #[test]
    fn not_wanted_from_the_start_sends_nothing_anywhere() {
        for place in [Place::Browser, searxng()] {
            let (out, hit) = go_wanted(place.clone(), place, &|| false, [Ok(DDG_PAGE), Ok(DDG_PAGE)], Ok(vec![raw("A", "https://a.example/")]));
            assert!(out.unwrap_err().contains("stopped"));
            assert!(!hit.searxng.get() && hit.browser.borrow().is_empty() && !hit.plain.get());
        }
    }

    #[test]
    fn a_search_that_is_wanted_all_the_way_is_as_before() {
        let (wanted, reads) = yes_then_no(99);
        let (out, hit) = go_wanted(Place::Browser, Place::Browser, &wanted, [Ok(BOT_CHECK), Ok(DDG_PAGE)], Ok(vec![]));
        assert_eq!(out.unwrap().by, "Google");
        assert_eq!(*hit.browser.borrow(), ["DuckDuckGo", "Google"]);
        assert_eq!(reads.get(), 4, "before each engine, and after the start before the first and the second");
    }

    #[test]
    fn the_tool_refuses_words_it_would_not_send() {
        assert!(web_search("a\nb").starts_with("Error: The words have a line break"));
        assert!(web_search(&"x".repeat(301)).starts_with("Error: The words are longer than 300"));
    }

    /// The tool goes through `web_search` and nothing else; only `headless` starts a browser.
    #[test]
    fn the_tool_has_one_way_in_and_one_place_starts_chromium() {
        let browser = include_str!("../browser.rs").split("#[cfg(test)]").next().unwrap();
        assert!(browser.contains("search::web_search(query)"));
        let here = include_str!("search.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!here.contains("Command::new") && !here.contains("ensure_headless_browser"));
        assert!(include_str!("headless.rs").contains("browser_spawn::walled("));
    }
}
