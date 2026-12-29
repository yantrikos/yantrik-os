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
fn a_setting_changed_since_the_card_sends_nothing_anywhere() {
    for now in [Place::Browser, Place::Account("Other".into()), Place::Unusable("x".into())] {
        let r = run(groq(), now, &|| true, Ok(vec![offer("Moon", "https://moon.example/")]), engines_found());
        assert_eq!(r.out.unwrap_err(), "The search setting changed in between. Nothing was sent.");
        assert!(r.asked.borrow().is_empty() && !r.engines.get());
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
