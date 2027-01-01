use std::cell::{Cell, RefCell};

use super::*;

fn raw(title: &str, url: &str) -> Raw {
    Raw { title: title.into(), url: url.into(), snippet: "s".into() }
}

fn offer(title: &str, address: &str) -> Offer {
    Offer { title: title.into(), address: address.into(), extract: "s".into() }
}

fn words() -> Words {
    Words::new("next full moon").unwrap()
}

fn groq() -> Place {
    Place::Account("Groq".into())
}

fn engines_found() -> Result<Found, String> {
    Ok(Found::new("DuckDuckGo", vec![raw("Engine", "https://engine.example/")], None))
}

/// What each place was asked, and what the search came to.
struct Run {
    out: Result<Found, String>,
    asked: RefCell<Vec<String>>,
    engines: Cell<bool>,
}

fn run(place: Place, now: Place, wanted: &dyn Fn() -> bool, account: Result<Vec<Offer>, &str>, engines: Result<Found, String>) -> Run {
    let (asked, ran) = (RefCell::new(Vec::new()), Cell::new(false));
    let out = search_account_first(
        &words(),
        &place,
        &now,
        wanted,
        |q| {
            asked.borrow_mut().push(q.to_string());
            account.map_err(str::to_string)
        },
        || {
            ran.set(true);
            engines
        },
    );
    Run { out, asked, engines: ran }
}

#[test]
fn the_card_for_the_account_names_it_and_the_engines_that_may_follow() {
    assert_eq!(groq().shown(), "Groq, or DuckDuckGo and Google if that fails");
    assert_eq!(Place::Browser.shown(), "DuckDuckGo, and Google if that fails", "the engines' own card is as it was");
    assert_ne!(groq(), Place::Browser);
}

#[test]
fn the_account_answers_and_the_engines_are_not_asked() {
    let r = run(groq(), groq(), &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    let found = r.out.unwrap();
    assert_eq!((found.by, found.hits.len(), found.hits[0].title.as_str()), ("Groq", 1, "Moon"));
    assert_eq!(*r.asked.borrow(), ["next full moon"], "only the words");
    assert!(!r.engines.get());
}

#[test]
fn what_the_account_gives_goes_into_the_shape_of_the_engines_and_is_for_a_mind_as_ever() {
    let mut long = offer("Moon", "https://moon.example/");
    long.extract = "x".repeat(500);
    let r = run(groq(), groq(), &|| true, Ok(vec![long, offer("Router", "https://192.168.1.1/")]), engines_found());
    let found = r.out.unwrap();
    assert_eq!(found.hits.len(), 1, "the home network is dropped again here");
    assert_eq!(found.hits[0].snippet.chars().count(), 400);
    let (text, shown) = found.for_a_mind(&words());
    assert_eq!(shown, 1);
    assert!(text.contains("1. Moon") && text.contains("address: https://moon.example/"), "{text}");
}

#[test]
fn when_the_account_does_not_answer_the_engines_the_card_named_are_asked() {
    for failure in ["Groq's day is spent for search; it frees up in about 3 hours.", "Groq could not be reached for the search."] {
        let r = run(groq(), groq(), &|| true, Err(failure), engines_found());
        assert_eq!(r.out.unwrap().by, "DuckDuckGo", "{failure}");
        assert!(r.engines.get());
    }
    // No usable result is a failure too.
    let r = run(groq(), groq(), &|| true, Ok(vec![offer("Router", "https://192.168.1.1/")]), engines_found());
    assert!(r.engines.get() && r.out.is_ok());
}

#[test]
fn when_both_fail_it_is_one_honest_sentence_with_the_fixed_beginning() {
    let both = Err("The search could not run: DuckDuckGo asked for a bot check, and Google asked for a bot check. Nothing was found out.".to_string());
    let r = run(groq(), groq(), &|| true, Err("Groq's day is spent for search; it frees up in about 3 hours."), both);
    let said = r.out.unwrap_err();
    assert_eq!(
        said,
        "The search could not run: Groq's day is spent for search; it frees up in about 3 hours, and DuckDuckGo asked for a bot check, and Google asked for a bot check. Nothing was found out."
    );
    // A sentence of the engines that is not "could not run" (a stop) is passed on as it is.
    let r = run(groq(), groq(), &|| true, Err("x"), Err("the search was stopped".to_string()));
    assert_eq!(r.out.unwrap_err(), "the search was stopped");
}

#[test]
fn a_place_the_card_did_not_name_is_a_change_and_sends_nothing_anywhere() {
    for now in [Place::Account("Other".into()), Place::Unusable("x".into())] {
        let r = run(groq(), now, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
        assert_eq!(r.out.unwrap_err(), "The search setting changed in between. Nothing was sent.");
        assert!(r.asked.borrow().is_empty() && !r.engines.get());
    }
}

#[test]
fn an_account_that_has_no_room_when_the_card_is_answered_goes_straight_to_the_engines_the_card_named() {
    // The account's day or minute was spent while the card was up: the place is the engines now, and the card named them too.
    let r = run(groq(), Place::Browser, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert_eq!(r.out.unwrap().by, "DuckDuckGo");
    assert!(r.engines.get());
    assert!(r.asked.borrow().is_empty(), "the account is not asked: it has no room");
    // Still wanted, as everywhere.
    let r = run(groq(), Place::Browser, &|| false, Ok(vec![]), engines_found());
    assert!(r.out.unwrap_err().contains("was stopped") && !r.engines.get());
}

#[test]
fn the_card_names_the_account_and_the_engines_and_nothing_else() {
    assert!(groq().card_names(&Place::Browser) && groq().card_names(&groq()));
    assert!(!groq().card_names(&Place::Account("Other".into())) && !groq().card_names(&Place::Unusable("x".into())));
    assert!(Place::Browser.card_names(&Place::Browser));
    assert!(!Place::Unusable("x".into()).card_names(&Place::Browser));
}

fn searxng() -> Place {
    use yantrik_web_search::{Service, WebSearch};
    Place::of(WebSearch { service: Service::Searxng, searxng_url: "http://192.168.4.42:8888".into(), saved_at: String::new(), unreadable: None }.target())
}

/// The first search after each start: the cache is empty, the card names the engines, and by the time the person has pressed Allow the account has
/// been found. A card that named the engines goes to the engines when what is there now is the engines or the account: it is what the card said.
#[test]
fn a_card_that_named_the_engines_goes_to_the_engines_whatever_account_is_there_now() {
    for now in [Place::Browser, groq(), Place::Account("Other".into())] {
        assert!(Place::Browser.card_names(&now), "{now:?}");
    }
    // The pair as the shell makes it: the card from the cache that was empty (`choose` with no account), the setting asked again after the Allow.
    let (card, after_the_allow) = (Place::Browser, groq());
    assert!(card.card_names(&after_the_allow), "the setting did not change for the person: nothing was named that was not sent");
    // And the place the request goes to is the card's, not what was found since: the account is not asked.
    let r = run(card, Place::Browser, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert!(r.asked.borrow().is_empty());
}

/// The person has just said where searches go: a SearXNG set between the card and the search is never passed over, by a card of the engines or
/// of the account. The refusal is the card's own check (`setting_changed`), which the shell makes before the receipt is written.
#[test]
fn a_searxng_set_between_the_card_and_the_search_is_never_passed_over() {
    for card in [Place::Browser, groq()] {
        for now in [searxng(), Place::Unusable("x".into())] {
            assert!(!card.card_names(&now), "{card:?} against {now:?}");
            let r = run(card.clone(), now, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
            assert!(r.out.unwrap_err().contains("changed in between"));
            assert!(r.asked.borrow().is_empty() && !r.engines.get(), "nothing was sent");
        }
    }
}

#[test]
fn a_stop_before_either_place_sends_nothing_and_a_stop_after_the_account_spares_the_engines() {
    let r = run(groq(), groq(), &|| false, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert!(r.out.unwrap_err().contains("was stopped"));
    assert!(r.asked.borrow().is_empty() && !r.engines.get());
    // Yes for the account, no for the engines: Private mode came while the account was asked.
    let looks = Cell::new(0);
    let wanted = || {
        looks.set(looks.get() + 1);
        looks.get() < 2
    };
    let r = run(groq(), groq(), &wanted, Err("Groq could not be reached for the search."), engines_found());
    assert!(r.out.unwrap_err().contains("was stopped"));
    assert_eq!(r.asked.borrow().len(), 1);
    assert!(!r.engines.get(), "the engines are not asked after a stop");
}

#[test]
fn other_places_are_not_this_route() {
    for place in [Place::Browser, Place::Unusable("x".into())] {
        let r = run(place.clone(), place, &|| true, Ok(vec![]), engines_found());
        assert!(r.out.is_err());
        assert!(r.asked.borrow().is_empty() && !r.engines.get());
    }
}

#[test]
fn the_results_name_the_account_that_answered_not_the_one_that_was_there_before() {
    let claude = Place::Account("Claude".into());
    let r = run(claude.clone(), claude, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert_eq!(r.out.unwrap().by, "Claude");
    let r = run(groq(), groq(), &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert_eq!(r.out.unwrap().by, "Groq");
    // A name we do not know is said as it is not: never a name the person typed.
    let other = Place::Account("Anything the person typed".into());
    let r = run(other.clone(), other, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert_eq!(r.out.unwrap().by, "Your account");
}

#[test]
fn a_place_that_costs_money_says_so_beside_its_name_and_the_results_and_the_sentence_still_say_claude() {
    let costs = Place::Account("Claude (about 1 cent a search)".into());
    assert_eq!(costs.shown(), "Claude (about 1 cent a search), or DuckDuckGo and Google if that fails");
    let r = run(costs.clone(), costs.clone(), &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
    assert_eq!(r.out.unwrap().by, "Claude");
    let r = run(costs.clone(), costs, &|| true, Ok(vec![]), Err("The search could not run: DuckDuckGo asked for a bot check. Nothing was found out.".into()));
    assert_eq!(r.out.unwrap_err(), "The search could not run: Claude gave no usable results, and DuckDuckGo asked for a bot check. Nothing was found out.");
}
