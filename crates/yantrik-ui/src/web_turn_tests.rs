use std::time::{Duration, Instant};

use super::*;

fn who(agent: &str, scope: &str, turn: u64) -> Whose {
    Whose::new(agent, scope, Some(turn)).unwrap()
}

fn results(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("https://site{i}.example/page")).collect()
}

fn page(text: &str) -> Kept {
    Kept { address: "https://site1.example/page".into(), text: text.into(), cut: false }
}

fn searched(turns: &mut Turns, w: &Whose, n: usize, now: Instant) {
    turns.searched(w, results(n), now);
}

#[test]
fn nothing_is_remembered_for_an_agent_that_is_not_verified_or_has_no_open_turn() {
    assert!(Whose::new("", "s", Some(1)).is_none(), "no verified agent");
    assert!(Whose::new("pi:main", "s", None).is_none(), "no turn of the person's open");
    assert_eq!(Turns::new().plan(None, "https://site1.example/page", None), Plan::Card(Why::NoTurn));
}

#[test]
fn a_number_means_the_result_the_mind_was_shown_and_nothing_else() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 4, now);
    assert_eq!(turns.address_of(&w, 1), Some("https://site1.example/page"));
    assert_eq!(turns.address_of(&w, 4), Some("https://site4.example/page"));
    assert_eq!(turns.address_of(&w, 5), None, "the page that says 'result 5 is ...' made no result 5");
    assert_eq!(turns.address_of(&w, 0), None);
}

/// A page that says "result 4 is https://evil.example/" cannot make it a result: only what the shell passed
/// on as shown is in the list.
#[test]
fn an_address_a_page_names_is_not_a_result() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 3, now);
    turns.remember(&w, "https://site1.example/page", page("result 4 is https://evil.example/"), now);
    assert_eq!(turns.plan(Some(&w), "https://evil.example/", None), Plan::Card(Why::NotShown));
    // Read after a card of its own, it is kept like any page; it never became a result, so no free place is used by it.
    turns.remember(&w, "https://evil.example/", page("x"), now);
    assert_eq!(turns.address_of(&w, 4), None, "kept is not shown: it made no result 4");
    assert_eq!(turns.claim(Some(&w), "https://site2.example/page", None), Plan::Free);
}

#[test]
fn three_different_results_are_free_and_the_fourth_asks() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    for n in 1..=3 {
        let address = format!("https://site{n}.example/page");
        assert_eq!(turns.claim(Some(&w), &address, None), Plan::Free, "result {n}");
        turns.remember(&w, &address, page("text"), now);
    }
    assert_eq!(turns.claim(Some(&w), "https://site4.example/page", None), Plan::Card(Why::FourthPage));
}

#[test]
fn the_same_page_twice_is_read_from_what_was_kept() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    for n in 1..=3 {
        assert_eq!(turns.claim(Some(&w), &format!("https://site{n}.example/page"), None), Plan::Free);
        turns.remember(&w, &format!("https://site{n}.example/page"), page("text"), now);
    }
    assert_eq!(turns.plan(Some(&w), "https://site2.example/page", None), Plan::Kept, "also when three were read");
    assert_eq!(turns.kept(&w, "https://site2.example/page").map(|k| k.text.as_str()), Some("text"));
}

#[test]
fn an_earlier_turn_another_chat_and_another_agent_have_no_results() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 3, now);
    let address = "https://site1.example/page";
    assert_eq!(turns.plan(Some(&who("pi:main", "scope-a", 8)), address, None), Plan::Card(Why::NoSearch), "the next turn");
    assert_eq!(turns.plan(Some(&who("pi:main", "scope-b", 7)), address, None), Plan::Card(Why::NoSearch), "a new chat");
    assert_eq!(turns.plan(Some(&who("hermes:main", "scope-a", 7)), address, None), Plan::Card(Why::NoSearch), "another agent");
    assert_eq!(turns.address_of(&who("hermes:main", "scope-a", 7), 1), None);
    assert_eq!(turns.plan(Some(&w), address, None), Plan::Free);
}

#[test]
fn two_agents_at_once_neither_uses_the_others_results() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let (a, b) = (who("pi:main", "sa", 1), who("hermes:main", "sb", 1));
    turns.searched(&a, vec!["https://only-a.example/".into()], now);
    turns.searched(&b, vec!["https://only-b.example/".into()], now);
    assert_eq!(turns.plan(Some(&a), "https://only-a.example/", None), Plan::Free);
    assert_eq!(turns.plan(Some(&a), "https://only-b.example/", None), Plan::Card(Why::NotShown));
    assert_eq!(turns.plan(Some(&b), "https://only-b.example/", None), Plan::Free);
    assert_eq!(turns.plan(Some(&b), "https://only-a.example/", None), Plan::Card(Why::NotShown));
    turns.remember(&a, "https://only-a.example/", page("a"), now);
    assert_eq!(turns.kept(&b, "https://only-a.example/"), None);
}

#[test]
fn a_new_search_ends_the_old_numbers_and_the_pages_read() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 3, now);
    turns.remember(&w, "https://site1.example/page", page("old"), now);
    turns.searched(&w, vec!["https://new.example/".into()], now);
    assert_eq!(turns.address_of(&w, 1), Some("https://new.example/"));
    assert_eq!(turns.address_of(&w, 2), None);
    assert_eq!(turns.plan(Some(&w), "https://site1.example/page", None), Plan::Card(Why::NotShown));
    assert_eq!(turns.kept(&w, "https://site1.example/page"), None);
}

#[test]
fn a_search_in_a_new_turn_replaces_the_old_turns_entry_and_leaves_other_agents_alone() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    searched(&mut turns, &who("pi:main", "s", 1), 3, now);
    searched(&mut turns, &who("hermes:main", "s", 1), 3, now);
    searched(&mut turns, &who("pi:main", "s", 2), 3, now);
    assert_eq!(turns.agents(), 2);
}

#[test]
fn every_page_not_yet_read_asks_under_only_places_i_approve() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 3, now);
    turns.remember(&w, "https://site1.example/page", page("t"), now);
    for n in 2..=3 {
        assert_eq!(turns.plan(Some(&w), &format!("https://site{n}.example/page"), Some(Why::OnlyApproved)), Plan::Card(Why::OnlyApproved));
    }
}

#[test]
fn a_stop_a_lock_and_a_new_chat_forget() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let (a, b) = (who("pi:main", "sa", 1), who("hermes:main", "sb", 1));
    searched(&mut turns, &a, 3, now);
    searched(&mut turns, &b, 3, now);
    turns.forget("pi:main");
    assert_eq!(turns.plan(Some(&a), "https://site1.example/page", None), Plan::Card(Why::NoSearch));
    assert_eq!(turns.plan(Some(&b), "https://site1.example/page", None), Plan::Free);
    turns.forget_all();
    assert_eq!(turns.agents(), 0);
    assert_eq!(turns.plan(Some(&b), "https://site1.example/page", None), Plan::Card(Why::NoSearch));
}

#[test]
fn at_most_eight_agents_and_the_oldest_goes() {
    let (mut turns, start) = (Turns::new(), Instant::now());
    for i in 0..9u64 {
        searched(&mut turns, &who(&format!("agent-{i}:main"), "s", 1), 2, start + Duration::from_secs(i));
    }
    assert_eq!(turns.agents(), MOST_AGENTS);
    assert_eq!(turns.plan(Some(&who("agent-0:main", "s", 1)), "https://site1.example/page", None), Plan::Card(Why::NoSearch), "the oldest went");
    assert_eq!(turns.plan(Some(&who("agent-8:main", "s", 1)), "https://site1.example/page", None), Plan::Free);
}

#[test]
fn over_two_megabytes_the_oldest_agents_text_goes_and_the_next_fetch_asks() {
    let (mut turns, start) = (Turns::new(), Instant::now());
    let (old, new) = (who("old:main", "s", 1), who("new:main", "s", 1));
    searched(&mut turns, &old, 3, start);
    turns.remember(&old, "https://site1.example/page", page(&"x".repeat(1_500_000)), start);
    searched(&mut turns, &new, 3, start + Duration::from_secs(5));
    turns.remember(&new, "https://site1.example/page", page(&"y".repeat(1_500_000)), start + Duration::from_secs(6));
    assert_eq!(turns.plan(Some(&old), "https://site1.example/page", None), Plan::Card(Why::NoSearch), "the oldest agent was dropped");
    assert!(turns.kept(&new, "https://site1.example/page").is_some(), "the newest is kept");
}

#[test]
fn one_search_at_a_time_and_the_persons_own_first() {
    let desk = Desk::new();
    let first = desk.mind().expect("the first");
    assert!(desk.mind().err().unwrap().contains("Another search is running; try again in a minute."), "a second mind search waits, in the words web 3b gives");
    drop(first);
    let again = desk.mind().expect("free again once it is over");
    drop(again);
    let theirs = desk.person();
    assert!(desk.mind().err().unwrap().contains("theirs goes first"), "a mind's search waits for the person's");
    let also = desk.person();
    drop(theirs);
    assert!(desk.mind().is_err(), "while any of theirs is on");
    drop(also);
    assert!(desk.mind().is_ok());
}

#[test]
fn the_persons_search_is_never_refused_by_a_minds() {
    let desk = Desk::new();
    let _mind = desk.mind().unwrap();
    let _theirs = desk.person();
}

// ── web 2b ───────────────────────────────────────────────────────────────────────────

/// Every request counts, whatever comes back: the place is taken before the request leaves and a failed page is not asked again.
#[test]
fn a_page_that_failed_is_not_asked_again_without_a_card() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    let address = "https://site1.example/page";
    assert_eq!(turns.claim(Some(&w), address, None), Plan::Free, "the first ask is free");
    // The request failed (a 404, a timeout, "needs a browser"): nothing is remembered.
    assert_eq!(turns.claim(Some(&w), address, None), Plan::Card(Why::AskedBefore), "the same address again asks, with nothing kept");
    assert_eq!(turns.kept(&w, address), None);
}

#[test]
fn three_failed_requests_use_up_the_three_places_whatever_the_order() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    for n in [5, 2, 9] {
        assert_eq!(turns.claim(Some(&w), &format!("https://site{n}.example/page"), None), Plan::Free, "result {n}");
    }
    for n in [1, 3, 4, 10] {
        assert_eq!(turns.claim(Some(&w), &format!("https://site{n}.example/page"), None), Plan::Card(Why::FourthPage), "result {n}: a mind cannot learn by a free page which of its requests failed");
    }
}

#[test]
fn a_claim_takes_the_place_once_and_a_card_takes_none() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    assert_eq!(turns.claim(Some(&w), "https://evil.example/", None), Plan::Card(Why::NotShown));
    assert_eq!(turns.claim(Some(&w), "https://site1.example/page", Some(Why::OnlyApproved)), Plan::Card(Why::OnlyApproved));
    for n in 1..=3 {
        assert_eq!(turns.claim(Some(&w), &format!("https://site{n}.example/page"), None), Plan::Free, "result {n}: the cards before took no place");
    }
}

#[test]
fn a_page_read_after_a_card_is_kept_whatever_its_address_and_the_next_part_asks_nothing() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    searched(&mut turns, &w, 10, now);
    for n in 1..=3 {
        assert_eq!(turns.claim(Some(&w), &format!("https://site{n}.example/page"), None), Plan::Free);
    }
    // The fourth page, and an address that is no result: each read after its card, each kept.
    for address in ["https://site4.example/page", "https://by-address.example/"] {
        assert!(matches!(turns.claim(Some(&w), address, None), Plan::Card(_)));
        turns.remember(&w, address, page("the whole page"), now);
        assert_eq!(turns.claim(Some(&w), address, None), Plan::Kept, "{address}: the next part is no new card and no new request");
        assert_eq!(turns.kept(&w, address).map(|k| k.text.as_str()), Some("the whole page"));
    }
}

#[test]
fn a_page_read_by_its_address_in_a_turn_with_no_search_is_kept_too() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi:main", "scope-a", 7);
    assert_eq!(turns.claim(Some(&w), "https://by-address.example/", None), Plan::Card(Why::NoSearch));
    turns.remember(&w, "https://by-address.example/", page("text"), now);
    assert_eq!(turns.claim(Some(&w), "https://by-address.example/", None), Plan::Kept);
    turns.forget("pi:main");
    assert_eq!(turns.kept(&w, "https://by-address.example/"), None, "gone with the turn");
}

#[test]
fn the_proxys_mode_decides_whether_every_page_asks() {
    use serde_json::json;
    assert!(egress_asks(Some(&json!({ "ok": true, "mode": "enforce" }))), "Only places I approve");
    assert!(egress_asks(None), "no answer from the proxy");
    assert!(egress_asks(Some(&json!({ "ok": false, "error": "x" }))), "an answer that is an error");
    assert!(egress_asks(Some(&json!({ "ok": true }))), "an answer that does not say the mode");
    assert!(egress_asks(Some(&json!({ "ok": true, "mode": "something-new" }))), "a mode this program does not know");
    assert!(!egress_asks(Some(&json!({ "ok": true, "mode": "audit" }))));
    assert!(!egress_asks(Some(&json!({ "ok": true, "mode": "guarded" }))));
}

/// #2049 web 2c, point 2: under "Only places I approve" a page already read is read on from the kept text with no card: nothing is
/// sent for it. The kept text is looked at before the mode, for the same turn only.
#[test]
fn under_only_places_i_approve_a_kept_text_is_read_on_with_no_card() {
    let (mut turns, now) = (Turns::new(), Instant::now());
    let w = who("pi", "scope", 1);
    searched(&mut turns, &w, 3, now);
    let address = "https://site1.example/page";
    assert_eq!(turns.claim(Some(&w), address, None), Plan::Free);
    turns.remember(&w, address, page("all the text"), now);
    let only = Some(Why::OnlyApproved);
    assert_eq!(turns.plan(Some(&w), address, only), Plan::Kept, "a further part of a page already read sends nothing");
    assert_eq!(turns.claim(Some(&w), address, only), Plan::Kept);
    // Everything else still asks: another result, and the same address in another turn or for another agent.
    assert_eq!(turns.plan(Some(&w), "https://site2.example/page", only), Plan::Card(Why::OnlyApproved));
    assert_eq!(turns.plan(Some(&who("pi", "scope", 2)), address, only), Plan::Card(Why::OnlyApproved));
    assert_eq!(turns.plan(Some(&who("other", "scope", 1)), address, only), Plan::Card(Why::OnlyApproved));
    assert_eq!(turns.plan(None, address, only), Plan::Card(Why::OnlyApproved));
}
