//! An Allow is for the request it was asked in (#2112): asked before a change of token and spent after
//! it, at both of the shell's doors, with a real host behind the tokens.
use serde_json::{json, Value};
use yantrik_app_runtime::control::{AgentTokenScope, CallingAgent};
use yantrik_talk::Origin::{Heard, Pressed};

use super::*;
use crate::talk_request::tests::Desk;

/// The card a call with `token` raises, as `request_approval` makes it, and the person's Allow.
fn allowed(token: &str, heard: bool, args: &Value) -> String {
    let _token = AgentTokenScope::enter(Some(token.to_string()));
    let raise = || {
        let asked = approvals::Asked { app: "notes", action: "create_note", grade: "standard", purpose: "", published: "Create a note", target: "", explained: "" };
        approvals::request_moving("test", who_is_asking("test"), asked, args.clone(), None, heard)
    };
    // The store is the shell's one, and shows three questions at most: those of tests beside this one are answered in a moment.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let id = loop {
        match raise() {
            Ok(card) => break card.id,
            Err(full) if full.contains("already waiting") && std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(why) => panic!("{why}"),
        }
    };
    approvals::grant(&id).unwrap();
    id
}

/// The spend as the shell's own dispatch makes it, and as `consume_approval` judges it for an app.
fn spend(id: &str, token: &str, args: &Value) -> Result<(), String> {
    let claim = CallingAgent { token: token.to_string(), pid: Some(std::process::id()) };
    let here = spend_in_process(id, "notes", "create_note", args, Some(&claim));
    let _token = AgentTokenScope::enter(Some(token.to_string()));
    let forwarded = grant_belongs(id, approvals::agent_of(id).as_deref().unwrap_or_default(), &spending_agent(&json!({})), "notes", "create_note")
        .and_then(|()| asked_with_this_token(id, yantrik_app_runtime::control::agent_token().as_deref()));
    assert_eq!(here.is_ok(), forwarded.is_ok(), "both doors: {here:?} {forwarded:?}");
    here
}

#[test]
fn an_allow_is_spent_by_the_request_it_was_given_in_and_by_no_other() {
    for (asked, later) in [(Pressed, Heard), (Heard, Pressed)] {
        let desk = Desk::new("grant-keys");
        let args = json!({ "text": format!("{asked:?} first") });
        let first = desk.turn(asked);
        let id = allowed(&first, asked == Heard, &args);
        let second = desk.turn(later);
        let err = spend(&id, &second, &args).unwrap_err();
        assert!(err.contains("another request"), "{err}");
        assert!(!err.contains(&first) && !err.contains(&second));
        spend(&id, &first, &args).expect("the late call of the request it was asked in");
        assert!(spend_in_process(&id, "notes", "create_note", &args, None).unwrap_err().contains("already used"));
    }
}

/// The same question in two requests is two cards: the answer to one is not the other's.
#[test]
fn the_same_words_asked_in_another_way_are_another_question() {
    let desk = Desk::new("grant-twice");
    let now = std::time::Instant::now();
    let mut store = approvals::Store::default();
    let mut raise = |token: &str, heard: bool| {
        let _token = AgentTokenScope::enter(Some(token.to_string()));
        let asked = approvals::Asked { app: "notes", action: "create_note", grade: "standard", purpose: "", published: "Create a note", target: "", explained: "" };
        let wording = approvals::Wording { once_only: heard, ..Default::default() };
        let verified = who_is_asking("test");
        let shown = verified.to_json().to_string();
        assert!(!shown.contains(token) && !shown.contains(&yantrik_ipc_transport::reach::token_digest(token)));
        store.raise_worded("test", verified, asked, json!({ "text": "twice" }), wording, now, "12:00").unwrap()
    };
    let (one, two) = (desk.turn(Heard), desk.turn(Pressed));
    let three = desk.turn(Heard);
    let first = raise(&one, true);
    assert!(raise(&two, false).fresh && raise(&three, true).fresh, "the second heard request asks for itself");
    let again = raise(&one, true);
    assert!(!again.fresh && again.id == first.id, "asked again in the same request: the same card");
}
