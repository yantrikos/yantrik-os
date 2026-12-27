use std::time::Instant;

use yantrik_ipc_transport::gate::{self, Authority, Mode as GateMode};

use super::*;
use crate::mind_mode::{Decision, Mode};

/// The most one web action may take, card and request: `yos` waits longer (`WAITING_ACTIONS`), so an answer is never given up on
/// while the shell is still going to send.
const LONGEST: Duration = Duration::from_secs(WAIT.as_secs() + 50);

fn production() -> &'static str {
    include_str!("control_web.rs").split("#[cfg(test)]").next().unwrap()
}

/// The text of one function of the production code, up to the next `\nfn ` or `\npub fn `.
fn body(name: &str) -> &'static str {
    let at = production().find(&format!("fn {name}(")).unwrap_or_else(|| panic!("no fn {name}"));
    let rest = &production()[at..];
    let end = rest[3..].find("\nfn ").or_else(|| rest[3..].find("\npub fn ")).map_or(rest.len(), |e| e + 3);
    &rest[..end]
}

fn authority(mode: &str) -> Authority {
    Authority { ceiling: "dangerous".into(), mode: GateMode::named(mode), granted: false, asks_above: None }
}

/// The grade and sentence the surface publishes, read from the declaration itself, so a regrade in `actions` is what is decided on.
fn declared(name: &str) -> &'static str {
    let code = production();
    let at = code.find(&format!("Action::new({name}, ")).unwrap_or_else(|| panic!("{name} is not declared with its constant and purpose"));
    &code[at..(at + 400).min(code.len())]
}

#[test]
fn each_action_is_published_at_the_grade_it_is_meant_for() {
    for name in ["SEARCH", "FETCH"] {
        assert!(declared(name).contains(".risk(ASKED_GRADE)"), "{name}");
    }
    for name in ["SEARCH_QUESTION", "FETCH_QUESTION"] {
        assert!(declared(name).contains(".risk(QUESTION_GRADE)"), "{name}");
    }
    assert_eq!((ASKED_GRADE, QUESTION_GRADE), ("safe", "sensitive"));
}

/// The dispatch lets the action a mind calls run in every mode but plan and says nothing the gate reads as "cannot be undone":
/// the card is the action's own, raised from what it was given.
#[test]
fn the_action_a_mind_calls_runs_and_asks_for_itself() {
    for purpose in [SEARCH_PURPOSE, FETCH_PURPOSE] {
        assert!(!gate::unrecoverable(purpose) && !gate::open_ended(purpose), "{purpose}");
    }
    for action in [SEARCH, FETCH] {
        assert!(!yantrik_ipc_transport::always_asked::always_asked("shell", action), "the dispatch must not ask about the asker: {action}");
        for mode in ["ask", "auto", "bypass", "bypass_all"] {
            let purpose = if action == SEARCH { SEARCH_PURPOSE } else { FETCH_PURPOSE };
            assert!(gate::decide(&authority(mode), "shell", action, ASKED_GRADE, purpose).is_ok(), "{action} in {mode}");
        }
    }
}

/// The question is asked in every mode but full bypass, refused in plan, and no session rule answers it.
#[test]
fn the_question_is_asked_in_every_mode_but_full_bypass_and_refused_in_plan() {
    for (action, purpose) in [(SEARCH_QUESTION, SEARCH_QUESTION_PURPOSE), (FETCH_QUESTION, FETCH_QUESTION_PURPOSE)] {
        assert!(yantrik_ipc_transport::always_asked::always_asked("shell", action), "{action} is on ALWAYS_ASKED");
        assert!(gate::unrecoverable(purpose), "{action}: the card says it cannot be undone");
        assert!(crate::approvals::shown_whole(QUESTION_GRADE, purpose), "{action}: the card shows it whole or not at all");
        let decide = |mode| crate::mind_mode_set::modes_in(mode).decide("", QUESTION_GRADE, "shell", action, true, "dangerous", Instant::now());
        for mode in [Mode::Ask, Mode::Auto] {
            assert!(matches!(decide(mode), Decision::Ask), "{action} in {mode:?}");
        }
        assert!(matches!(decide(Mode::Plan), Decision::Refuse { .. }), "{action} in plan");
        assert!(matches!(decide(Mode::Bypass), Decision::Run { .. }), "{action}: full bypass asks nothing (decision D)");
        for mode in ["ask", "auto", "bypass", "plan"] {
            assert!(gate::decide(&authority(mode), "shell", action, QUESTION_GRADE, purpose).is_err(), "{action} in {mode}");
        }
        assert!(gate::decide(&authority("bypass_all"), "shell", action, QUESTION_GRADE, purpose).is_ok());
    }
}

#[test]
fn the_first_line_of_the_search_card_says_what_it_is() {
    assert!(SEARCH_QUESTION_PURPOSE.starts_with("Search the web."), "{SEARCH_QUESTION_PURPOSE}");
    assert!(FETCH_QUESTION_PURPOSE.starts_with("Read a web page."));
}

#[test]
fn the_question_runs_nothing_by_itself() {
    let code = production();
    for refused in ["web_search_question is the question the card is made from and runs nothing by itself", "web_fetch_question is the question the card is made from and runs nothing by itself"] {
        assert!(code.contains(refused), "{refused}");
    }
    assert!(code.contains("To search, call web_search. Nothing was sent.") && code.contains("To read a page, call web_fetch. Nothing was sent."));
}

/// The card shows the words whole and quoted, so text inside them cannot pose as another field, and says where they go. The
/// grant is bound to exactly these two values.
#[test]
fn the_card_shows_the_words_whole_quoted_and_where_they_go() {
    let words = Words::new("dal with \"spinach\"; goes_to: elsewhere").unwrap();
    let card = search_card(&words, &Place::Browser);
    let quoted_words: String = serde_json::from_value(card["words"].clone()).unwrap();
    assert_eq!(serde_json::from_str::<String>(&quoted_words).unwrap(), words.as_str(), "whole, and quoted so that nothing in it is another field");
    let quoted_place: String = serde_json::from_value(card["goes_to"].clone()).unwrap();
    assert_eq!(serde_json::from_str::<String>(&quoted_place).unwrap(), Place::Browser.shown());
    assert_eq!(card.as_object().unwrap().len(), 2, "the words and the place, and nothing else the Allow is bound to");
    let fetch = fetch_card("https://example.com/a?b=1", Why::FourthPage);
    assert!(fetch["address"].as_str().unwrap().contains("https://example.com/a?b=1"));
    assert!(fetch["why_you_are_asked"].as_str().unwrap().contains("fourth page"));
}

#[test]
fn what_stands_between_an_allow_and_the_request_is_read_in_this_order() {
    assert_eq!(may_go(false, false, false, true), None);
    assert_eq!(may_go(true, false, false, true), Some(PRIVATE), "Private mode");
    assert_eq!(may_go(false, true, false, true), Some(PLAN), "Plan mode");
    assert_eq!(may_go(false, false, true, true), Some(LOCKED), "a lock");
    assert_eq!(may_go(false, false, false, false), Some(STOPPED), "a Stop, or a turn that is not open any more");
    for said in [PRIVATE, PLAN, LOCKED, STOPPED] {
        assert!(said.to_lowercase().contains("nothing was sent"), "{said}");
    }
}

/// An Allow, and then a Stop at once: both the send and the answer look again, so nothing is sent after a Stop and nothing is shown.
#[test]
fn an_allow_and_then_a_stop_sends_nothing() {
    let send = body("send_search");
    let (first, setting, receipt, request, second, kept, outside) = (
        send.find("may_go_now(").unwrap(),
        send.find("Place::now()").unwrap(),
        send.find("leaving(").unwrap(),
        send.find("searching(words, place)").unwrap(),
        send.rfind("may_go_now(").unwrap(),
        send.find(".searched(").unwrap(),
        send.find("c.outside.mark(").unwrap(),
    );
    assert!(first < setting && setting < receipt && receipt < request && request < second && second < kept && kept < outside, "the order of the send");
    assert!(send.contains("Nothing is shown"), "a Stop after the request answers nothing of it");
    let read = body("read_page");
    let (first, kept_text, receipt, request, second, remembered, outside) = (
        read.find("may_go_now(").unwrap(),
        read.find(".kept(").unwrap(),
        read.find("leaving(").unwrap(),
        read.find("fetching(address)").unwrap(),
        read.rfind("may_go_now(").unwrap(),
        read.find(".remember(").unwrap(),
        read.find("c.outside.mark(").unwrap(),
    );
    assert!(first < kept_text && kept_text < receipt && receipt < request && request < second && second < remembered && remembered < outside, "the order of a read");
}

/// The setting changed while the card was up: the place the card showed is not the place now, so nothing is sent.
#[test]
fn a_setting_that_changed_while_the_card_was_up_sends_nothing() {
    let send = body("send_search");
    assert!(send.contains("if &Place::now() != place") && send.contains("SETTING_CHANGED"));
    assert_ne!(Place::Browser, Place::Unusable("x".into()));
    assert!(SETTING_CHANGED.contains("nothing was sent"));
    let asked = body("search_asked");
    assert!(asked.contains("send_search(&c, &words, &place,"), "the place on the card is the one handed on, not read again");
}

#[test]
fn the_words_are_judged_before_any_card_and_the_card_before_anything_is_sent() {
    let asked = body("search_asked");
    let order = ["Words::new(", "Place::now()", "quiet_left::<WebAsk>(", "DESK.mind()", "Asking::<WebAsk>::enter(", "raise(&c, SEARCH_QUESTION", "answered(id", "send_search("];
    let at: Vec<usize> = order.iter().map(|n| asked.find(n).unwrap_or_else(|| panic!("{n}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    let fetch = body("fetch_asked");
    let order = ["caller()", "address_of(", ".plan(", "quiet_left::<WebAsk>(", "Asking::<WebAsk>::enter(", "raise(&c, FETCH_QUESTION", "answered(id", "read_page("];
    let at: Vec<usize> = order.iter().map(|n| fetch.find(n).unwrap_or_else(|| panic!("{n}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
}

/// The Allow is spent once, bound to exactly the card's arguments, by the shell; nothing is passed on for a mind to hold.
#[test]
fn the_allow_is_spent_by_the_shell_bound_to_the_card_and_a_mind_never_holds_an_id() {
    assert!(body("answered").contains("approvals::consume(id, \"shell\", action, card)"));
    let code = production();
    assert!(!code.contains("request_id\"] ="), "no id is put in an answer");
    for answer in ["Ok(serde_json::json!(text))", "Ok(serde_json::json!(said))"] {
        assert!(code.contains(answer), "{answer}");
    }
}

/// An address a mind makes up, with something added to a result's, or from an earlier turn: a card. (`web_turn` has the table; this
/// is that the shell asks it with the verified agent, the scope and the turn the shell counted, and nothing the caller says.)
#[test]
fn the_turn_is_asked_with_what_the_shell_verified_and_never_with_a_name_from_the_caller() {
    let who = body("caller");
    assert!(who.contains("calling_agent()") && who.contains("persons_turn_number_for(&name)") && who.contains("callers_scope_id()"));
    assert!(!who.contains("args["), "nothing the caller says names the agent");
    let fetch = body("fetch_asked");
    assert!(fetch.contains("held.plan(Some(&c.whose), &address, always)"));
    assert!(fetch.contains("(None, Some(address)) => normal(address)"), "an address is compared in its parsed form");
}

#[test]
fn an_address_is_compared_parsed_and_without_its_fragment() {
    assert_eq!(normal("https://Example.com/a#top"), "https://example.com/a");
    assert_eq!(normal("  https://example.com  "), "https://example.com/");
    assert_ne!(normal("https://example.com/a"), normal("https://example.com/a?x=1"), "something added is another address");
    assert_ne!(normal("https://example.com/a"), normal("https://example.com.evil.example/a"));
}

#[test]
fn a_number_and_a_from_are_read_as_whole_numbers_and_nothing_else() {
    assert_eq!(number_of(&serde_json::json!({ "number": 2 })), Some(2));
    assert_eq!(number_of(&serde_json::json!({ "number": "3" })), Some(3));
    assert_eq!(number_of(&serde_json::json!({ "number": -1 })), None);
    assert_eq!(number_of(&serde_json::json!({ "number": "two" })), None);
    assert_eq!(number_of(&serde_json::json!({})), None);
    assert_eq!(from_of(&serde_json::json!({ "from": 20000 })), 20000);
    assert_eq!(from_of(&serde_json::json!({ "from": "x" })), 0);
    assert_eq!(from_of(&serde_json::json!({})), 0);
}

/// A phone's turn gets a card for every page, and a role without the browser does not get the web through `shell`.
#[test]
fn a_phone_asks_for_every_page_and_a_role_without_the_browser_is_refused() {
    assert!(body("fetch_asked").contains("if c.phone { Some(Why::FromPhone) }"));
    assert!(body("caller").contains("is_held_remote(&agent)"));
    let surfaces = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert!(reach_refusal(&surfaces(&["notes", "editor"])).is_some(), "no browser");
    assert!(reach_refusal(&surfaces(&["shell.agent_*"])).is_some(), "the shell alone is not the browser");
    assert!(reach_refusal(&surfaces(&["browser"])).is_none());
    assert!(reach_refusal(&surfaces(&["browser.go"])).is_none());
    assert!(reach_refusal(&surfaces(&["*"])).is_none(), "a phone's turn is held to a ceiling, not fenced to apps");
    assert!(reach_refusal(&surfaces(&["browser.read"])).is_some(), "the browser's reading is not its going");
}

/// The companion, and a command run from a mind's terminal that carries no token, are not agents here: refused before any card.
#[test]
fn the_companion_and_a_terminal_with_no_token_are_refused_before_any_card() {
    assert!(body("caller").contains("None => return Err(NOT_AN_AGENT.to_string())"));
    assert!(NOT_AN_AGENT.contains("Nothing was asked and nothing was sent"));
}

#[test]
fn every_word_for_a_mind_is_one_sentence_that_says_what_to_do_next() {
    for said in [NO, NOBODY, SPENT, SETTING_CHANGED, STOPPED, PRIVATE, PLAN, LOCKED, NO_TURN, NOT_AN_AGENT] {
        assert!(said.ends_with('.') && said.to_lowercase().contains("nothing was"), "{said}");
        assert!(!said.contains('\n'));
    }
    assert!(NO.contains("do not ask again") && SETTING_CHANGED.contains("Ask again"));
    assert!(outcome(Some(Status::Denied), "page").unwrap().contains("said no to this page"));
    assert!(outcome(Some(Status::Granted), "page").is_none());
    for status in [Some(Status::Pending), Some(Status::Expired), None] {
        assert_eq!(outcome(status, "search").as_deref(), Some(NOBODY));
    }
    assert_eq!(outcome(Some(Status::Consumed), "search").as_deref(), Some(SPENT));
    for why in [Why::NoTurn, Why::NoSearch, Why::NotShown, Why::FourthPage, Why::OnlyApproved, Why::FromPhone] {
        assert!(!why_it_asks(why).is_empty());
    }
    assert!(why_it_asks(Why::FourthPage).contains("fourth page"));
}

/// The receipt is written before the request leaves and the answer is made only after the outside text is marked; none of it goes to a log,
/// and a mark goes to the outside list and never to `read`.
#[test]
fn the_receipt_comes_first_and_the_outside_text_goes_to_its_own_list() {
    let code = production();
    assert!(!code.contains("tracing::") && !code.contains("println!") && !code.contains("eprintln!"), "no words and no addresses go to a log");
    assert!(!code.contains("taint_scope::mark(") && !code.contains("mark_read(") && !code.contains(".read."), "never into the private reads");
    assert!(code.contains("c.outside.mark(SEARCH)") && code.contains("c.outside.mark(FETCH)"));
    assert!(body("leaving").contains("receipts::web_written(&next)"));
    assert!(body("leaving").contains("so nothing was sent"), "a receipt that cannot be kept sends nothing");
}

#[test]
fn the_longest_wait_is_pinned_as_mails_is() {
    assert_eq!(LONGEST, Duration::from_secs(175));
    let yos = include_str!("../../../deploy/yantrik-os/yos");
    assert!(yos.contains("\"web_search\": 175") && yos.contains("\"web_fetch\": 175"), "yos waits at least as long as the whole of one");
    assert!(yos.contains("WEB_ASKED = (\"web_search\", \"web_fetch\")"));
    assert!(LONGEST > WAIT, "the request has time after the card");
}

/// The one desktop-wide gate is the one in `web_turn`, and every search takes it.
#[test]
fn a_mind_search_takes_the_desks_one_place_and_one_card_per_agent() {
    let asked = body("search_asked");
    assert!(asked.contains("DESK.mind()") && asked.contains("Asking::<WebAsk>::enter(&c.agent)"));
    assert!(body("fetch_asked").contains("Asking::<WebAsk>::enter(&c.agent)"), "a page too: one card waiting per agent, and two reads of one agent never run at once");
}

/// A mind's own word for these cannot be taken for ours: the surface registers each once, from this file only.
#[test]
fn each_action_is_registered_once_and_from_the_one_place() {
    let control = include_str!("control.rs");
    assert_eq!(control.matches("crate::control_web::actions(surface, ui)").count(), 1);
    for name in ["SEARCH", "SEARCH_QUESTION", "FETCH", "FETCH_QUESTION"] {
        assert_eq!(production().matches(&format!("Action::new({name}, ")).count(), 1, "{name}");
    }
}

/// A turn's end, and a lock, forget what was kept: the hooks are where the turn and the lock are.
#[test]
fn a_turns_end_and_a_lock_forget_what_was_kept() {
    assert!(include_str!("turn_now.rs").contains("crate::control_web::forget(agent)"));
    assert!(include_str!("session_lock.rs").contains("crate::control_web::forget_all()"));
    assert!(body("may_go_now").contains("forget_all()"), "a lock in the middle");
}
