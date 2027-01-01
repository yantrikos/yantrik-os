use std::time::Instant;

use yantrik_ipc_transport::gate::{self, Authority, Mode as GateMode};

use super::*;
use crate::mind_mode::{Decision, Mode};

/// The most one web action may take, card, the browser's start and request: `yos` waits longer (`WAITING_ACTIONS`), so an answer is
/// never given up on while the shell is still going to send. Ten seconds for the answer to travel.
const LONGEST: Duration = Duration::from_secs(WAIT.as_secs() + crate::web_place::ACCOUNT_MOST.as_secs() + START_MOST.as_secs() + REQUEST_MOST.as_secs() + 10);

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
        // The same once the request was out: never that nothing was sent, and read by the person as the same thing.
        assert!(late(said).contains("may already have been sent") && !late(said).contains("nothing was sent"), "{}", late(said));
        let read = |words: &str| crate::assistant_words::refusal_sentence(words, "use web search");
        assert_eq!(read(late(said)), read(said));
    }
    assert_eq!([late(PRIVATE), late(PLAN), late(LOCKED), late(STOPPED)], [PRIVATE_LATE, PLAN_LATE, LOCKED_LATE, STOPPED_LATE]);
}

/// An Allow, and then a Stop at once: both the send and the answer look again, in `web_send::send` (its order is tested there with
/// stand-ins: the checks, the setting, the receipt, the outside text, the request with its own time, the checks again). Here: that
/// both actions go through it, with the real checks, and remember only what came back out of it.
#[test]
fn an_allow_and_then_a_stop_sends_nothing() {
    let (send, read) = (body("send_search"), body("read_page"));
    let dispatch = "web_send::send(&gates, crate::web_place::limit_of(place), move |wanted| request(wanted, &worker))";
    assert!(send.contains(dispatch), "a search keeps the place's timeout and the Stop check inside the billed request");
    assert!(send.find(dispatch).unwrap() < send.find("bill.load(").unwrap(), "read the cost after the send returns");
    assert!(read.contains("web_send::send(&gates, REQUEST_MOST, request)"), "a page's is the engines' own");
    for (what, code) in [("send_search", send), ("read_page", read)] {
        assert!(code.contains("web_send::send(&gates, "), "{what}: the one way a request leaves");
        assert!(code.contains("may_go: &|| may_go_now(&c.agent, c.turn)"), "{what}: Private, Plan, a lock and a Stop are read as the gate's");
        assert!(code.contains("may_show: &|| may_show_now(&c.agent, c.turn)"), "{what}: and once more when the request has ended");
        assert!(code.contains("receipt: &||") && code.contains("mark_outside: &||"), "{what}");
    }
    assert!(send.find("web_send::send(").unwrap() < send.find(".searched(").unwrap(), "what is remembered comes out of the send");
    assert!(read.find("web_send::send(").unwrap() < read.find(".remember(").unwrap());
    assert!(production().contains("Nothing is shown") || include_str!("web_send.rs").contains("Nothing is shown"));
}

/// The setting changed while the card was up: the place the card showed is not the place now, so nothing is sent.
#[test]
fn a_setting_that_changed_while_the_card_was_up_sends_nothing() {
    let send = body("send_search");
    assert!(send.contains("!place.card_names(&crate::web_place::now_fresh())") && send.contains("SETTING_CHANGED"));
    assert_ne!(Place::Browser, Place::Unusable("x".into()));
    assert!(SETTING_CHANGED.contains("nothing was sent"));
    let asked = body("search_asked");
    assert!(asked.contains("send_search(&c, &words, &place,"), "the place on the card is the one handed on, not read again");
}

#[test]
fn the_words_are_judged_before_any_card_and_the_card_before_anything_is_sent() {
    let asked = body("search_asked");
    let order = ["Words::new(", "web_place::now()", "held_back(&c.agent", "DESK.mind()", "Asking::<WebAsk>::enter(", "raise(&c, SEARCH_QUESTION", "answered(&c, id", "send_search("];
    let at: Vec<usize> = order.iter().map(|n| asked.find(n).unwrap_or_else(|| panic!("{n}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    let fetch = body("fetch_asked");
    let order = ["caller()", "address_of(", "PageText::unreadable(", ".plan(", "Asking::<WebAsk>::enter(", ".claim(", "held_back(&c.agent", "raise(&c, FETCH_QUESTION", "answered(&c, id", "read_page("];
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
    assert!(fetch.contains(".claim(Some(&c.whose), &address, always)"), "the place is taken by the shell's own claim, under the lock, before the request");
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

/// A phone's turn is refused outright, and a role without the browser does not get the web through `shell`.
#[test]
fn a_phone_is_refused_and_a_role_without_the_browser_is_refused() {
    assert!(body("caller").contains("phone_refusal(crate::agents::reaches::is_held_remote(&agent))"));
    assert_eq!(phone_refusal(false), None);
    let said = phone_refusal(true).expect("a phone's turn is refused");
    assert!(said.contains("phone") && said.contains("nothing was sent"), "{said}");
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
    assert!(body("caller").contains("NotAsked::NotAnAgent => NOT_AN_AGENT.to_string()"));
    assert!(NOT_AN_AGENT.contains("Nothing was asked and nothing was sent"));
}

#[test]
fn every_word_for_a_mind_is_one_sentence_that_says_what_to_do_next() {
    for said in [NO, NOBODY, SPENT, SETTING_CHANGED, STOPPED, PRIVATE, PLAN, LOCKED, NO_TURN, NOT_AN_AGENT, PHONE] {
        assert!(said.ends_with('.') && said.to_lowercase().contains("nothing was"), "{said}");
        assert!(!said.contains('\n'));
    }
    assert!(NO.contains("do not ask again") && SETTING_CHANGED.contains("Ask again"));
    // Web 3b: what the others are told, in the words the spec gives, and after a no no other way is offered.
    assert!(PHONE.ends_with("You can ask for this at the computer."), "{PHONE}");
    assert!(NO_TURN.contains("Nothing was sent") || NO_TURN.contains("nothing was sent"));
    assert!(NO_TURN.ends_with("You cannot search the web from here; the person can ask for it in the chat."), "{NO_TURN}");
    assert!(!NO_TURN.contains("gave you this work"), "it names no agent the reader may not have: {NO_TURN}");
    for no in [NO.to_string(), outcome(Some(Status::Denied), "search").unwrap(), outcome(Some(Status::Denied), "page").unwrap()] {
        assert!(no.contains("not web_go, not a command"), "after a no, no other way is offered: {no}");
    }
    assert!(outcome(Some(Status::Denied), "page").unwrap().contains("said no to this page"));
    assert!(outcome(Some(Status::Granted), "page").is_none());
    for status in [Some(Status::Pending), Some(Status::Expired), None] {
        assert_eq!(outcome(status, "search").as_deref(), Some(NOBODY));
    }
    assert_eq!(outcome(Some(Status::Consumed), "search").as_deref(), Some(SPENT));
    for why in [Why::NoTurn, Why::NoSearch, Why::NotShown, Why::FourthPage, Why::OnlyApproved, Why::AskedBefore] {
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
    assert_eq!(LONGEST, Duration::from_secs(315), "the card 125, the account 25, the browser's start 75, the request 80, and ten to travel");
    let yos = include_str!("../../../deploy/yantrik-os/yos");
    assert!(yos.contains("\"web_search\": 320") && yos.contains("\"web_fetch\": 290"), "yos waits at least as long as the whole of one");
    assert!(yos.contains("WEB_ASKED = (\"web_search\", \"web_fetch\")"));
    assert!(LONGEST > WAIT, "the request has time after the card");
    assert!(WAIT + crate::web_place::ACCOUNT_MOST + START_MOST + REQUEST_MOST <= LONGEST, "a card's wait, the browser's start and the request's own time fit in what `yos` waits, so the mind hears the true end");
}

/// The browser's start has a time of its own, apart from the request's: warmed before the request's clock starts (#2049, round 6), by the
/// one name each, and the sums fit: the start, both engines and the plain page, then the card, in what the bridge waits.
#[test]
fn the_browsers_start_is_warmed_before_the_requests_clock_and_the_times_add_up() {
    assert_eq!(START_MOST, yantrik_companion::tools::browser::START_MOST);
    assert_eq!(REQUEST_MOST, yantrik_companion::tools::browser::REQUEST_MOST);
    assert!(START_MOST > Duration::from_secs(60), "the start is allowed more than the sixty seconds it was never given");
    assert!(REQUEST_MOST > Duration::from_secs(45), "two engines and the plain page do not fit in forty-five seconds");
    let asked = body("search_asked");
    let (warm, answered_at, send_at) = (asked.find("warm_first(").expect("warmed"), asked.find("answered(&c, id").unwrap(), asked.find("send_search(").unwrap());
    assert!(answered_at < warm && warm < send_at, "warmed after the Allow and before the request leaves, so its clock does not hold the start");
    assert!(body("warm_first").contains("web_send::warmed(START_MOST"), "with the start's own time");
    assert!(!body("send_search").contains("warm"), "the request's own clock never holds the start");
    let yos = include_str!("../../../deploy/yantrik-os/yos");
    let bridge: u64 = yos.split("\"web_search\": ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).expect("web_search's wait in yos");
    assert!(WAIT.as_secs() + crate::web_place::ACCOUNT_MOST.as_secs() + START_MOST.as_secs() + REQUEST_MOST.as_secs() <= bridge, "card + the account + start + engines + plain page fit in what `yos` waits");
    // And what the bridge (`yos-mcp`) waits for `yos` is more than `yos` waits, by `yos`'s own margin.
    let bridge_waits: u64 = include_str!("../../../deploy/yantrik-os/yos-mcp").split("WEB_ASKED_TIMEOUT = ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).expect("WEB_ASKED_TIMEOUT in yos-mcp");
    assert!(bridge_waits >= bridge + 20, "the bridge waits longer than `yos` does, with its margin: {bridge_waits}");
    assert!(bridge_waits >= WAIT.as_secs() + crate::web_place::ACCOUNT_MOST.as_secs() + START_MOST.as_secs() + REQUEST_MOST.as_secs() + 20);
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

/// A turn's end, and every lock, forget what was kept: `screen_up` is where Super+L, the menu, the idle lock, sleep and logind all end
/// up. And what is kept is not read out through a lock either.
#[test]
fn a_turns_end_and_every_lock_forget_what_was_kept_and_a_kept_text_is_not_read_through_a_lock() {
    assert!(include_str!("turn_now.rs").contains("crate::control_web::forget(agent)"));
    let lock = include_str!("session_lock.rs");
    let up = lock.split_once("pub fn screen_up()").unwrap().1.split_once("pub fn screen_down()").unwrap().0;
    assert!(up.contains("crate::control_web::forget_all()"), "where every lock passes");
    assert!(body("kept_answer").contains("may_go_now(&c.agent, c.turn)"), "the lock is looked at before an answer from a kept text");
    assert!(body("kept_answer").find("may_go_now(").unwrap() < body("kept_answer").find(".kept(").unwrap());
}

/// A card is waited for only while the agent's turn is there: a harness that is gone lets go of the desktop's one place and of
/// the agent's one card (the wait itself is tested in `web_send`, with stand-ins).
#[test]
fn the_wait_for_a_card_ends_with_the_agents_turn() {
    let wait = body("answered");
    assert!(wait.contains("web_send::wait_for(") && wait.contains("persons_turn_number_for(&agent) == Some(turn)"));
    assert!(wait.contains("Waited::Gone") && wait.contains("STOPPED"), "gone is not a no, and the agent is not left alone for it");
}

/// Round 7: a failed start is passed on (the request does not start the browser again), and a Stop in the start lets the place go.
#[test]
fn a_failed_start_is_said_once_and_a_stop_during_it_lets_the_place_go() {
    let asked = body("search_asked");
    let (warm, send_at) = (asked.find("warm_first(").expect("warmed"), asked.find("send_search(").unwrap());
    assert!(warm < send_at);
    assert!(asked.contains("Warm::Failed(said) => Some(said)") && asked.contains("Warm::Gone => return Err(STOPPED"), "both ends are answered, not dropped");
    // Round 8: a browser that did not start is no end of the search; the plain page is still asked, and the start is said if that fails too.
    assert!(asked.contains("search_unstarted(&asked, &at, wanted, said)"), "the failure goes into the search, which skips the browser and asks the plain page");
    assert!(!asked.contains("{why}. Nothing"), "the search is not ended in the shell");
    let warm = body("warm_first");
    assert!(warm.contains("web_send::warmed(START_MOST") && warm.contains("persons_turn_number_for(&agent) == Some(turn)"), "the wait ends with the turn");
    assert!(!warm.contains("let _ ="), "the result of the start is not thrown away");
}

/// The receipt's key holds the run, and what a search leaves is its own answer.
#[test]
fn the_receipt_is_keyed_by_the_run_and_each_search_keeps_its_own_answer() {
    assert!(body("turn_id").contains("receipts::turn_key(&c.agent, run(), c.turn)"));
    assert!(body("send_search").contains("receipts::Search { words: words.as_str().to_string(), place: place.shown(), allowed }"));
}

/// A page read after a card (by its address, or a fourth) is kept like the others; every request took its place before it left.
#[test]
fn a_page_that_was_free_took_its_place_before_the_request_and_the_proxys_mode_is_read() {
    assert!(body("only_approved_places").contains("egress_asks(crate::left_today::egress_status().as_ref())"));
    let fetch = body("fetch_asked");
    assert!(fetch.find(".claim(").unwrap() < fetch.find("read_page(").unwrap());
}

/// #2049 web 2c. The wiring (its behaviour is tested where it lives: `web_send`, `web_turn`, `asked_as`, `egress_line`, the search and the fetch).
#[test]
fn the_search_and_the_fetch_are_given_the_still_wanted_check_of_the_shell() {
    let (send, read) = (body("send_search"), body("read_page"));
    for code in [send, read] {
        assert!(code.contains("wanted: still_wanted(c)"), "the request's own thread reads the shell's look, by agent and turn");
    }
    assert!(body("search_asked").contains("search(&asked, &at, wanted)"), "read before each engine");
    assert!(body("fetch_asked").contains("PageText::fetch_while(&at, wanted)"), "read before each redirect");
    let looks = body("still_wanted");
    assert!(looks.contains("may_go_now(&agent, turn).is_none()"), "a Stop, Private mode, Plan mode, a lock and the end of the turn");
}

#[test]
fn a_card_is_the_card_of_the_agent_whose_turn_it_answers() {
    let raise = body("raise");
    assert!(raise.find("asked_as::answering(&c.agent)").unwrap() < raise.find("request_approval(").unwrap(), "set before the card is raised");
    assert!(include_str!("control_approvals.rs").contains("crate::asked_as::card_agent("), "and read where the card's agent is named");
}

#[test]
fn a_kept_text_is_looked_at_before_the_mode() {
    assert!(body("fetch_asked").contains("Plan::Kept = before"), "the plan is asked first, and a kept text answers without a card");
}

/// Web 3b: the bridge says how much it can carry (`carry`, bytes); a part fits it, counted in bytes, and the shell never gives more.
#[test]
fn the_bridge_says_how_much_it_can_carry_and_a_part_fits_it() {
    let said = slice_of(&serde_json::json!({ "from": 40, "carry": 6000 }));
    assert_eq!((said.from, said.most), (40, 6000));
    assert_eq!(slice_of(&serde_json::json!({ "from": "40", "carry": "6000" })).most, 6000, "a text of digits is a number");
    for none in [serde_json::json!({}), serde_json::json!({ "carry": "lots" }), serde_json::json!({ "carry": -5 })] {
        assert_eq!(slice_of(&none).most, usize::MAX, "{none}: no limit said, a part is what it always was");
    }
    let kept = Kept { address: "https://example.com/a".to_string(), text: "नमस्ते दुनिया ".repeat(5_000), cut: false };
    let part = part_of(&kept, Slice { from: 0, most: 6_000 });
    assert!(part.len() <= 6_000, "{} bytes", part.len());
    assert!(part.lines().next().unwrap().contains("continue with from="), "it goes on, from where this one ended");
}

/// The no of one turn is kept for that turn through the real recording (`answered` -> `remember_answer`) and the real check
/// (`search_asked`, `fetch_asked` -> `held_back`): a new turn of the person is put a card again, and says "a moment ago" only for
/// the turn the no was given in.
#[test]
fn a_no_is_kept_for_its_turn_and_a_later_turn_of_the_person_asks_afresh() {
    let (agent, now) = ("hermes:test-2049-web-turns", Instant::now());
    assert!(held_back(agent, 7, now).is_none());
    remember_answer(agent, 7, Some(Status::Denied));
    let said = held_back(agent, 7, Instant::now()).expect("held within its turn");
    assert!(said.contains("said no") && said.contains("a moment ago"), "{said}");
    assert!(held_back(agent, 8, Instant::now()).is_none(), "the next turn of the person asks again");
    let other = "hermes:test-2049-web-unanswered";
    remember_answer(other, 3, Some(Status::Expired));
    assert!(held_back(other, 3, Instant::now()).is_some() && held_back(other, 4, Instant::now()).is_none());
    remember_answer("hermes:test-2049-granted", 1, Some(Status::Granted));
    assert!(held_back("hermes:test-2049-granted", 1, Instant::now()).is_none(), "a yes leaves nothing behind");
    for name in ["search_asked", "fetch_asked"] {
        let code = body(name);
        assert!(code.contains("held_back(&c.agent, c.turn,"), "{name}: the turn of the call is what is asked");
    }
    assert!(body("answered").contains("remember_answer(&agent, turn,"), "the turn the card was asked in is what is kept");
}
