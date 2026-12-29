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
