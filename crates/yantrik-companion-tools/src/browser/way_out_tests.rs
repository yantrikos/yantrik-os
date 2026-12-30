use super::*;

const BOT: &str = "The search could not run: DuckDuckGo asked for a bot check, Google asked for a bot check, and DuckDuckGo's plain page asked for a bot check. Nothing was found out.";

#[test]
fn the_way_out_is_said_in_one_sentence_naming_groq_and_where_to_add_it() {
    assert_eq!(WAY_OUT, "Web search needs an account that can search: Groq has a free one. Add it in Settings, AI.");
}

#[test]
fn a_bot_check_with_no_account_to_ask_names_the_way_out_and_asks_the_mind_to_say_it() {
    let said = with_way_out(&Place::Browser, Err(BOT.to_string())).unwrap_err();
    assert!(said.starts_with(BOT), "what the engines said stays first: {said}");
    assert!(said.contains(WAY_OUT), "{said}");
    assert!(said.contains("Tell the person"), "the mind is asked to pass it on in its own words: {said}");
    assert_eq!(said.matches(WAY_OUT).count(), 1);
    // Said again, it is not added twice.
    assert_eq!(with_way_out(&Place::Browser, Err(said.clone())).unwrap_err(), said);
}

#[test]
fn nothing_else_is_changed() {
    // Another trouble of the engines, a stop, or a search that worked.
    for other in ["The search could not run: DuckDuckGo's page could not be read. Nothing was found out.", "the search was stopped", "The search setting changed in between. Nothing was sent."] {
        assert_eq!(with_way_out(&Place::Browser, Err(other.to_string())).unwrap_err(), other);
    }
    // An account was there, and failed: the way out would be wrong ("needs an account").
    assert_eq!(with_way_out(&Place::Account("Groq".into()), Err(BOT.to_string())).unwrap_err(), BOT);
    assert_eq!(with_way_out(&Place::Account("Claude".into()), Err(BOT.to_string())).unwrap_err(), BOT);
    let ok = Found::new("DuckDuckGo", Vec::new(), None);
    assert!(with_way_out(&Place::Browser, Ok(ok)).is_ok());
}
