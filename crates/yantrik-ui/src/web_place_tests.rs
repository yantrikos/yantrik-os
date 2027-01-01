use super::*;

fn groq() -> Option<String> {
    Some("Groq".to_string())
}

#[test]
fn the_account_stands_before_the_engines_and_after_the_persons_own_searxng() {
    assert_eq!(choose(Place::Browser, groq), Place::Account("Groq".into()));
    assert_eq!(choose(Place::Browser, || None), Place::Browser, "no account, or a spent day, or Private mode: the engines as before");
    let own = Place::Unusable("not an address".into());
    assert_eq!(choose(own.clone(), groq), own, "the person's SearXNG, set and unusable, is never passed over");
    let asked = std::cell::Cell::new(false);
    choose(Place::Unusable("x".into()), || {
        asked.set(true);
        groq()
    });
    assert!(!asked.get(), "the account is not even looked at when the person chose a place");
}

#[test]
fn the_card_and_the_receipt_say_the_account_and_what_may_follow() {
    assert_eq!(Place::Account("Groq".into()).shown(), "Groq, or DuckDuckGo and Google if that fails");
}

#[test]
fn the_account_gets_time_for_itself_before_the_engines_and_the_others_get_what_they_had() {
    assert_eq!(limit_of(&Place::Browser), REQUEST_MOST);
    assert_eq!(limit_of(&Place::Account("Groq".into())), ACCOUNT_MOST + START_MOST + REQUEST_MOST);
    assert!(ACCOUNT_MOST > yantrik_gateway::account_search_http::WITHIN, "the gateway's own twenty seconds end first, and it says why");
}

/// The request of the account is the shell's, with the shell's gates: the only caller of the gateway's search is here.
#[test]
fn only_this_file_asks_the_gateway_for_a_search() {
    let here = include_str!("web_place.rs").split("#[cfg(test)]").next().unwrap();
    assert!(here.contains("crate::gateway::search::ask"));
    for other in ["control_web.rs", "web_send.rs", "web_turn.rs"] {
        let code = match other {
            "control_web.rs" => include_str!("control_web.rs"),
            "web_send.rs" => include_str!("web_send.rs"),
            _ => include_str!("web_turn.rs"),
        };
        assert!(!code.contains("gateway::search::ask"), "{other} does not ask the account itself");
    }
}

/// The drawing thread reads what was found; only a worker finds it again, and that is where the vault may be waited on.
#[test]
fn the_place_on_the_card_never_reads_the_vault_on_the_drawing_thread() {
    let code = include_str!("gateway/search.rs").split("#[cfg(test)]").next().unwrap();
    let source = code.split("pub(crate) fn source() ").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(source.contains(".peek(") && !source.contains("search_source(") && !source.contains("refresh("), "{source}");
    assert!(code.split("pub(crate) fn source_fresh() ").nth(1).unwrap().contains("search_source()"));
    let here = include_str!("web_place.rs").split("#[cfg(test)]").next().unwrap();
    assert!(here.contains("choose(Place::now(), crate::gateway::search::source)"));
    assert!(here.contains("choose(Place::now(), crate::gateway::search::source_fresh)"));
    assert!(here.contains("search_account_first(words, place, &now_fresh(),"), "what the card is compared with is read by the worker");
}

/// Only an account at Groq's own address gets the key, and the card names Groq, whatever the account is called.
#[test]
fn the_account_is_taken_only_at_groqs_own_address() {
    let code = include_str!("gateway/accounts.rs");
    assert!(code.contains("yantrik_gateway::account_search::as_groq(target)"));
}

/// The setting is compared again after the card with the card's own words: the engines are named on it, so no room is no change.
#[test]
fn the_setting_is_compared_by_what_the_card_named() {
    assert!(include_str!("control_web.rs").contains("!place.card_names(&crate::web_place::now_fresh())"));
}

/// The place is looked up once when the desktop starts and again when the accounts change, so the first card can say Groq: not left to the first
/// search, whose card would name the engines and whose Allow would then meet the account.
#[test]
fn the_account_is_looked_up_at_the_start_of_the_desktop_and_when_the_accounts_change() {
    let start = include_str!("gateway/mod.rs").split("#[cfg(test)]\nmod tests").next().unwrap();
    let on_change = start.split("crate::ai_accounts::on_change(").nth(1).unwrap().split("});").next().unwrap();
    assert!(on_change.contains("search::look_up()"), "{on_change}");
    let after_set = start.split("if GATEWAY.set(gateway.clone()).is_ok() {").nth(1).unwrap();
    assert!(after_set.contains("search::look_up()"), "the gateway is up, and the account is looked for");
    let code = include_str!("gateway/search.rs").split("#[cfg(test)]").next().unwrap();
    let look_up = code.split("pub(crate) fn look_up() ").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(look_up.contains("known().forget()") && look_up.contains("std::thread::spawn") && look_up.contains("source_fresh()"), "a worker, never the drawing thread: {look_up}");
}

#[test]
fn the_result_names_the_answering_engine_even_when_the_account_also_billed() {
    assert_eq!(super::outcome(Some("DuckDuckGo"), 1), " · Answered by DuckDuckGo · Claude search fee 1 cent");
    assert_eq!(super::outcome(Some("Groq"), 0), " · Answered by Groq");
    assert_eq!(super::outcome(None, 2), " · No usable results · Claude search fee 2 cents");
}
