//! A spent day, asked of the person (#1532): the options in their order, the privacy rule, the held
//! call going on with the same request, and what is chosen by itself.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::cards::Choice;
use crate::fall_tests::Rig;
use crate::move_tests::{ask, last, rig_asking, spend, GROQ, KILO};
use crate::policy::Sharing;
use crate::spent::{auto_allowed, first_auto, quiet_line, rank, Kind, SpentOption};

fn option(id: &str, kind: Kind, local: bool, room: Option<u64>, order: usize) -> SpentOption {
    SpentOption { id: id.into(), provider: id.into(), kind, local, room, order }
}

/// A gateway whose person is asked first, holding a call for `hold`.
fn asking(hold: Duration) -> Arc<Rig> {
    Arc::new(rig_asking(Sharing::Share, true, true, Some(false), false, hold))
}

/// Answers the first card that opens with `choose`, from another thread, as the shell would.
fn answer_when_asked(r: &Arc<Rig>, choose: impl FnOnce(&crate::cards::Card) -> Choice + Send + 'static) -> std::thread::JoinHandle<Result<(), &'static str>> {
    let r = r.clone();
    std::thread::spawn(move || {
        for _ in 0..500 {
            if let Some(card) = r.g.holds.cards.pending().pop() {
                return r.g.holds.cards.choose(card.id, choose(&card));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("no card opened")
    })
}

#[test]
fn the_options_are_ranked_own_first_then_free_with_the_most_room_then_paid() {
    let ranked = rank(vec![
        option("paid/m", Kind::Paid, false, None, 0),
        option("small/m", Kind::Free, false, Some(5_000), 1),
        option("big/m", Kind::Free, false, Some(90_000), 2),
        option("home/m", Kind::Own, true, None, 3),
    ]);
    let ids: Vec<&str> = ranked.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["home/m", "big/m", "small/m", "paid/m"]);
}

#[test]
fn a_switch_is_automatic_only_between_accounts_off_this_computer() {
    assert!(auto_allowed(false, false));
    assert!(!auto_allowed(true, false), "never from a local model to a cloud one");
    assert!(!auto_allowed(false, true), "onto this computer is the person's choice each time");
    let options = [option("home/m", Kind::Own, true, None, 0), option("cloud/m", Kind::Free, false, Some(1), 1)];
    assert_eq!(first_auto(false, &options).map(|o| o.id.as_str()), Some("cloud/m"));
    assert_eq!(first_auto(true, &options), None);
}

#[test]
fn the_words_name_no_key_and_say_where_the_answer_goes() {
    let free = option("typed/ovh-m", Kind::Free, false, Some(90_000), 0);
    let words = free.words(9_000);
    assert_eq!(words, "typed/ovh-m · leaves this computer · room for about 10 more like this");
    assert!(option("home/m", Kind::Own, true, None, 0).words(9_000).contains("stays on this computer or network"));
    assert!(option("p/m", Kind::Paid, false, None, 0).words(1).ends_with("uses your paid account"));
}

#[test]
fn the_chip_says_nothing_until_four_fifths_of_the_day_is_used() {
    assert_eq!(quiet_line("Groq (free)", Some((150_000, 200_000)), None, 0), None);
    assert_eq!(quiet_line("Groq (free)", Some((170_000, 200_000)), Some((40, 1_000)), 40), Some("Groq (free): about 7 questions left today".into()));
    assert_eq!(quiet_line("Groq (free)", Some((200_000, 200_000)), None, 10), None, "spent is the card's business");
}

#[test]
fn a_spent_day_holds_the_call_and_the_choice_sends_the_same_request_on() {
    let r = asking(Duration::from_secs(5));
    spend(&r, 1, "cloud", 200_000);
    let chosen = answer_when_asked(&r, |card| {
        assert_eq!(card.provider, "Groq (free)");
        Choice::Switch { model: KILO.into(), auto: false }
    });
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(chosen.join().unwrap(), Ok(()));
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.header("x-yantrik-answered-by").as_deref(), Some(KILO));
    assert_eq!((r.up.count("cloud"), r.up.count("elsewhere")), (0, 1), "Groq was never sent to");
    let sent = r.up.bodies.lock().unwrap()[0].1.clone();
    assert_eq!(sent["messages"][0]["content"], "hi", "the same request, in full");
    let row = last(&r);
    assert_eq!((row.moved_why.as_deref(), row.moved_from.as_deref()), (Some("chosen"), Some(GROQ)));
}

#[test]
fn the_card_offers_what_can_take_the_call_and_not_what_cannot() {
    // Kilo is set to Don't share and the call carries private context: it is not offered. A model
    // without tools is not offered to a call with tools.
    let r = Arc::new(rig_asking(Sharing::Off, true, true, None, false, Duration::from_millis(200)));
    spend(&r, 1, "cloud", 200_000);
    let a = ask(&r, &r.mind, json!({}), false);
    assert_eq!(a.status, 429, "{}", a.body);
    assert!(!a.body.contains(KILO), "an account set to Don't share is not offered a private conversation: {}", a.body);
    let r = Arc::new(rig_asking(Sharing::Share, false, true, None, false, Duration::from_millis(200)));
    spend(&r, 1, "cloud", 200_000);
    let tools = json!({"tools": [{"type": "function", "function": {"name": "f", "parameters": {}}}]});
    let a = ask(&r, &r.pi, tools, false);
    assert_eq!(a.status, 429);
    assert!(!a.body.contains(KILO), "a model with no tools is not offered: {}", a.body);
}

#[test]
fn waiting_or_no_answer_lets_the_call_go_with_the_options_in_the_refusal() {
    let r = asking(Duration::from_millis(150));
    spend(&r, 1, "cloud", 200_000);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(a.status, 429, "{}", a.body);
    let body: serde_json::Value = serde_json::from_str(&a.body).unwrap();
    let options = body["error"]["yantrik"]["quota_spent"]["options"].as_array().unwrap();
    assert!(options.iter().any(|o| o["model"] == KILO && o["leaves_computer"] == true), "{body}");
    assert!(!a.body.contains("sk-") && !a.body.contains("https://"), "no key or address in what a harness reads: {}", a.body);
    assert_eq!(r.up.count("elsewhere"), 0, "nothing was sent on without an answer");
    assert!(r.g.holds.cards.pending().is_empty(), "a card let go is not left open");
    // Waiting is an answer too.
    let r = asking(Duration::from_secs(5));
    spend(&r, 1, "cloud", 200_000);
    let waiting = answer_when_asked(&r, |_| Choice::Wait);
    assert_eq!(ask(&r, &r.pi, json!({}), false).status, 429);
    assert_eq!(waiting.join().unwrap(), Ok(()));
}

#[test]
fn only_a_model_the_card_offered_can_be_chosen_and_never_an_automatic_cross_privacy_switch() {
    let r = asking(Duration::from_secs(5));
    spend(&r, 1, "cloud", 200_000);
    let answered = answer_when_asked(&r, |card| {
        // Their own model is on the card, first, and it leaves nothing.
        assert_eq!(card.options[0].id, "home/qwen3:8b");
        assert!(card.options[0].local);
        Choice::Switch { model: KILO.into(), auto: true }
    });
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(answered.join().unwrap(), Ok(()), "a cloud to cloud switch may be automatic");
    assert_eq!(a.status, 200, "{}", a.body);
    // The card refuses what it did not offer, and an automatic switch onto or off this computer.
    let cards = crate::cards::Cards::holding(Duration::from_millis(300));
    let card = crate::cards::Card { id: 0, harness: "pi".into(), provider: "Groq".into(), from_local: false, resets_in: Duration::ZERO, why: Default::default(), named: true, need: 1, options: vec![option("home/m", Kind::Own, true, None, 0), option("c/m", Kind::Free, false, Some(9), 1)] };
    std::thread::scope(|s| {
        s.spawn(|| assert_eq!(cards.ask(card.clone()), Some(Choice::Switch { model: "c/m".into(), auto: false })));
        let id = loop {
            if let Some(c) = cards.pending().pop() {
                break c.id;
            }
        };
        assert!(cards.choose(id, Choice::Switch { model: "nowhere/m".into(), auto: false }).is_err());
        assert!(cards.choose(id, Choice::Switch { model: "home/m".into(), auto: true }).is_err(), "onto this computer is asked each time");
        assert_eq!(cards.choose(id, Choice::Switch { model: "c/m".into(), auto: false }), Ok(()));
        assert!(cards.choose(id, Choice::Wait).is_err(), "a card is answered once");
    });
}

#[test]
fn what_the_person_asked_to_be_automatic_switches_without_a_card_between_cloud_accounts() {
    let r = Arc::new(rig_asking(Sharing::Share, true, true, None, true, Duration::from_millis(100)));
    spend(&r, 1, "cloud", 200_000);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.header("x-yantrik-answered-by").as_deref(), Some(KILO));
    assert_eq!(last(&r).moved_why.as_deref(), Some("auto"));
    assert!(r.g.holds.cards.pending().is_empty(), "no card for an automatic switch");
}

#[test]
fn the_companions_own_calls_never_ask_and_never_move() {
    let r = asking(Duration::from_millis(100));
    spend(&r, 1, "cloud", 200_000);
    let a = ask(&r, &r.companion, json!({}), true);
    assert_eq!(a.status, 429);
    assert!(r.g.holds.cards.pending().is_empty());
    assert_eq!(r.up.count("elsewhere"), 0);
}

use crate::fall_tests::Out;

const SPENT_429: &str = "Rate limit reached for model `m` on tokens per day (TPD): Limit 200000, Used 199500, Requested 4193.";

#[test]
fn an_upstream_429_before_any_text_holds_the_call_and_the_choice_resends_it() {
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Said(429, SPENT_429)]);
    let chosen = answer_when_asked(&r, |_| Choice::Switch { model: KILO.into(), auto: false });
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(chosen.join().unwrap(), Ok(()));
    assert_eq!(a.status, 200, "{}", a.body);
    assert!(a.body.contains("from elsewhere"), "{}", a.body);
    assert_eq!((r.up.count("cloud"), r.up.count("elsewhere")), (1, 1));
    let sent = r.up.bodies.lock().unwrap().iter().find(|(h, _)| *h == "elsewhere").unwrap().1.clone();
    assert_eq!(sent["messages"][0]["content"], "hi", "the same request");
    assert_eq!(sent["messages"].as_array().unwrap().len(), 1, "nothing was streamed, so nothing is added");
    assert_eq!(last(&r).moved_why.as_deref(), Some("chosen"));
    // Without an answer in time the 429 goes to the harness as it always did.
    let r = asking(Duration::from_millis(100));
    r.up.set("cloud", &[Out::Said(429, SPENT_429)]);
    assert_eq!(ask(&r, &r.pi, json!({}), false).status, 429);
    assert_eq!(r.up.count("elsewhere"), 0);
}

const TEXT: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"par\"}}]}

";
const TOOL: &str = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"a\\\":\"}}]}}]}

";
const DAY_EVENT: &str = "data: {\"error\":{\"message\":\"Rate limit reached on tokens per day (TPD)\",\"type\":\"rate_limit_error\",\"code\":\"rate_limit_exceeded\"}}

";
const MINUTE_EVENT: &str = "data: {\"error\":{\"message\":\"Rate limit reached on tokens per minute (TPM)\",\"type\":\"rate_limit_error\"}}

";
const BOTH: [&str; 2] = [TEXT, DAY_EVENT];

fn stream(parts: &[&str]) -> &'static str {
    Box::leak(parts.concat().into_boxed_str())
}

#[test]
fn a_stream_that_says_the_day_is_spent_after_some_text_is_carried_on_with_that_text_as_context() {
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Events(stream(&BOTH))]);
    let chosen = answer_when_asked(&r, |_| Choice::Switch { model: KILO.into(), auto: false });
    let a = ask(&r, &r.pi, json!({"stream": true}), false);
    assert_eq!(chosen.join().unwrap(), Ok(()));
    assert_eq!(a.status, 200, "{}", a.body);
    let (first, second) = (a.body.find("\"par\"").expect("the text already streamed is kept"), a.body.find("from elsewhere").expect("and the answer goes on"));
    assert!(first < second, "one continuous answer: {}", a.body);
    assert!(!a.body.contains("rate_limit") && !a.body.contains("stream_cut"), "the refusal is not shown: {}", a.body);
    let sent = r.up.bodies.lock().unwrap().iter().find(|(h, _)| *h == "elsewhere").unwrap().1.clone();
    let messages = sent["messages"].as_array().unwrap();
    assert_eq!((messages[0]["content"].as_str(), messages[1]["role"].as_str(), messages[1]["content"].as_str()), (Some("hi"), Some("assistant"), Some("par")));
    assert_eq!(last(&r).moved_why.as_deref(), Some("chosen"));
    // What account A really spent on the part it gave is in its day, not given back as nothing.
    assert!(r.g.holds.day.today("cloud", crate::budget::DayEnd::UtcMidnight).tokens > 0);
}

#[test]
fn only_a_day_that_is_spent_opens_the_card_never_a_cut_a_server_error_or_a_minutes_limit() {
    // A connection cut after some text ends as it always did, with its one sentence, and nobody is asked.
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Cut]);
    let a = ask(&r, &r.pi, json!({"stream": true}), false);
    assert!(a.body.contains("stream_cut") && a.body.contains("\"par\""), "{}", a.body);
    assert_eq!(r.up.count("elsewhere"), 0);
    assert!(r.g.holds.cards.pending().is_empty());
    // A rate-limit event that names a minute: shown as it came, no card.
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Events(stream(&[TEXT, MINUTE_EVENT]))]);
    let a = ask(&r, &r.pi, json!({"stream": true}), false);
    assert!(a.body.contains("per minute"), "{}", a.body);
    assert_eq!(r.up.count("elsewhere"), 0);
    // A 429 that names a short wait is waited out, then told plainly, with no card and no move.
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Busy(429, 30)]);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(a.status, 429, "{}", a.body);
    assert!(a.body.contains("Try again in about 30 seconds."), "{}", a.body);
    assert!(!a.body.contains("quota_spent") && !a.body.contains("for today"), "{}", a.body);
    assert_eq!(r.up.count("elsewhere"), 0);
    assert!(r.g.holds.cards.pending().is_empty());
    // A server error is an outage, not a spent day: nobody is asked about today's free use.
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Status(503)]);
    let _ = ask(&r, &r.pi, json!({}), false);
    assert!(r.g.holds.cards.pending().is_empty());
}

#[test]
fn a_stream_with_a_tool_call_begun_is_never_carried_on() {
    let r = asking(Duration::from_millis(200));
    r.up.set("cloud", &[Out::Events(stream(&[TEXT, TOOL, DAY_EVENT]))]);
    let a = ask(&r, &r.pi, json!({"stream": true}), false);
    assert!(a.body.contains("tool_calls") && a.body.contains("rate_limit"), "passed through as it was: {}", a.body);
    assert_eq!(r.up.count("elsewhere"), 0);
    assert!(r.g.holds.cards.pending().is_empty(), "no card for what cannot be carried on");
}

#[test]
fn an_automatic_switch_never_picks_a_paid_account_or_one_with_no_known_day() {
    use crate::move_tests::rig_ovh;
    // Groq spent; OVH (no daily limit, so paid) comes first in the person's list, Kilo (free) after.
    let r = rig_ovh(Sharing::Share, true, true, Some(false));
    spend(&r, 1, "cloud", 200_000);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!((r.up.count("typed"), r.up.count("elsewhere")), (0, 1), "the free account, not the paid one");
    assert_eq!(last(&r).moved_why.as_deref(), Some("auto"));
    // With only the paid one left, nothing is switched by itself.
    let r = rig_ovh(Sharing::Share, true, false, Some(false));
    spend(&r, 1, "cloud", 200_000);
    assert_eq!(ask(&r, &r.pi, json!({}), false).status, 429);
    assert_eq!(r.up.count("typed"), 0);
    // The card's own button is a free account with a known day, and a paid choice is never automatic.
    let paid = option("typed/ovh-m", Kind::Paid, false, None, 0);
    assert!(!crate::spent::auto_option(false, &paid));
    assert_eq!(first_auto(false, &[paid.clone()]), None);
}

#[test]
fn the_partial_answer_is_added_as_context_and_nothing_when_none_was_streamed() {
    use crate::carry_on::continued;
    let body = json!({"messages": [{"role": "user", "content": "hi"}]});
    assert_eq!(continued(&body, "")["messages"].as_array().unwrap().len(), 1);
    assert_eq!(continued(&body, "abc")["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn after_a_chosen_or_automatic_switch_a_refusal_from_the_new_account_never_moves_the_call_to_a_paid_one() {
    use crate::move_tests::rig_ovh;
    // Asked: Kilo chosen on the card, then Kilo answers 429; OVH (no known day, so paid) is listed first.
    let r = Arc::new(rig_asking(Sharing::Share, true, true, Some(false), false, Duration::from_secs(5)));
    spend(&r, 1, "cloud", 200_000);
    r.up.set("elsewhere", &[Out::Said(429, SPENT_429)]);
    let chosen = answer_when_asked(&r, |_| Choice::Switch { model: KILO.into(), auto: false });
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(chosen.join().unwrap(), Ok(()));
    assert_ne!(a.status, 200, "{}", a.body);
    assert_eq!((r.up.count("typed"), r.up.count("elsewhere")), (0, 1), "the paid account was never tried");
    // Automatic: the same.
    let r = rig_ovh(Sharing::Share, true, true, Some(false));
    spend(&r, 1, "cloud", 200_000);
    r.up.set("elsewhere", &[Out::Said(429, SPENT_429)]);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_ne!(a.status, 200, "{}", a.body);
    assert_eq!((r.up.count("typed"), r.up.count("elsewhere")), (0, 1));
}

#[test]
fn an_outage_moves_to_a_free_account_with_room_and_never_to_a_paid_one() {
    use crate::move_tests::rig_ovh;
    // Groq answers 503; OVH (paid, listed first) and Kilo (free, with room): Kilo.
    let r = rig_ovh(Sharing::Share, true, true, Some(false));
    r.up.set("cloud", &[Out::Status(503)]);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!((r.up.count("typed"), r.up.count("elsewhere")), (0, 1));
    // Only the paid one left: no move, and the person is told plainly.
    let r = rig_ovh(Sharing::Share, true, false, Some(false));
    r.up.set("cloud", &[Out::Status(503)]);
    let a = ask(&r, &r.pi, json!({}), false);
    assert_ne!(a.status, 200, "{}", a.body);
    assert_eq!(r.up.count("typed"), 0, "a paid account is only ever the person's choice");
}

#[test]
fn a_refusal_that_names_a_minute_is_not_a_spent_day_and_one_that_names_the_day_is() {
    let r = asking(Duration::from_millis(50));
    let t = r.g.accounts.target("cloud", "gpt-oss-120b").unwrap();
    let gemini = "You exceeded your current quota, please check your plan. Quota exceeded for metric: generate_content_free_tier_requests, limit: 15 per minute";
    let openrouter = "Rate limit exceeded: free-models-per-day. Add 10 credits to unlock 1000 free model requests per day";
    assert!(!r.g.day_is_spent(&t, None, gemini), "a per-minute quota is a minute");
    assert!(!r.g.day_is_spent(&t, None, "Rate limit reached on requests per minute (RPM)"));
    assert!(r.g.day_is_spent(&t, None, openrouter));
    assert!(r.g.day_is_spent(&t, None, "Quota exceeded: per-day limit"));
}

#[test]
fn the_partial_spend_is_credited_to_the_account_that_ran_out_even_when_the_carry_on_fails() {
    let r = asking(Duration::from_secs(5));
    r.up.set("cloud", &[Out::Events(stream(&BOTH))]);
    r.up.set("elsewhere", &[Out::Status(503)]);
    let chosen = answer_when_asked(&r, |_| Choice::Switch { model: KILO.into(), auto: false });
    let _ = ask(&r, &r.pi, json!({"stream": true}), false);
    assert_eq!(chosen.join().unwrap(), Ok(()));
    assert!(r.g.holds.day.today("cloud", crate::budget::DayEnd::UtcMidnight).tokens > 0, "what it spent is counted");
}
