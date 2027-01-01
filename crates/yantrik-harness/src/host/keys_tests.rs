use serde_json::{json, Value};
use yantrik_talk::Origin::{self, *};

use super::*;
use crate::{protocol, Turn};

fn host() -> Host {
    Host::new(vec![])
}

fn attach(host: &Host, more: Value) -> String {
    let mut hello = json!({ "id": "pi", "name": "Pi", "conversations": true });
    hello.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    host.handle(protocol::ATTACH, &hello).unwrap()["session"].as_str().unwrap().to_string()
}

/// One turn, asked so, taken by the harness and answered: what the harness was handed.
fn turn(host: &Host, session: &str, agent: &AgentId, text: &str, asked: Origin) -> Value {
    let handed = take(host, session, agent, text, asked);
    done(host, session, &handed);
    handed
}

fn take(host: &Host, session: &str, agent: &AgentId, text: &str, asked: Origin) -> Value {
    let _answer = host.send_to(agent, Turn::new(text).asked(asked)).unwrap();
    host.handle(protocol::POLL, &json!({ "session": session })).unwrap()
}

fn done(host: &Host, session: &str, handed: &Value) {
    host.handle(protocol::COMPLETE, &json!({ "session": session, "turn_id": handed["turn_id"] })).unwrap();
}

fn token(handed: &Value) -> String {
    handed["agent_token"].as_str().unwrap().to_string()
}

fn named(host: &Host, token: &str) -> Option<(Origin, bool)> {
    host.bearer(token).map(|b| (b.origin, b.retired))
}

fn main_of(host: &Host) -> AgentId {
    host.ensure_main("pi").unwrap()
}

#[test]
fn a_person_who_only_types_keeps_one_token_for_a_hundred_turns() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let first = turn(&host, &session, &agent, "hello", Pressed);
    for n in 0..100 {
        // The commands the harness answers itself come between, whoever sent them.
        if n % 10 == 0 {
            let command = turn(&host, &session, &agent, "/new", Heard);
            assert_eq!(token(&command), token(&first));
        }
        let next = turn(&host, &session, &agent, "and more", Pressed);
        assert_eq!(token(&next), token(&first));
        assert!(next.get("rekeyed").is_none(), "the wire is as it was");
    }
    assert_eq!(named(&host, &token(&first)), Some((Pressed, false)));
    assert_eq!(host.lock().attached["pi"].agents["main"].keys.all().count(), 1);
}

/// The late call of the first turn is its own request's, in both directions, after the second began.
#[test]
fn a_late_call_is_judged_by_the_request_it_was_made_for() {
    for (first, second) in [(Heard, Pressed), (Pressed, Heard), (Program, Phone), (Phone, Program)] {
        let host = host();
        let session = attach(&host, json!({}));
        let agent = main_of(&host);
        let one = turn(&host, &session, &agent, "first", first);
        let two = take(&host, &session, &agent, "second", second);
        assert_ne!(token(&one), token(&two));
        assert_eq!(two["rekeyed"], true);
        assert_eq!(named(&host, &token(&one)), Some((first, true)), "late, and still itself");
        assert_eq!(named(&host, &token(&two)), Some((second, false)));
        assert_eq!(host.bearer(&token(&one)).unwrap().agent, agent);
        let digest = |t: &str| format!("digest of {t}");
        let asked = host.bearer_by_digest(&digest(&token(&one)), digest).unwrap();
        assert_eq!((asked.origin, asked.retired), (first, true), "a door outside the shell hears the same");
        // The second turn ends, and nothing of this changes.
        done(&host, &session, &two);
        assert_eq!(named(&host, &token(&one)), Some((first, true)));
    }
}

/// A turn that waits behind another one is keyed when it is handed over, not when it was asked.
#[test]
fn a_queued_turn_is_given_its_own_token_when_it_begins() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let one = take(&host, &session, &agent, "typed", Pressed);
    let poll = || host.handle(protocol::POLL, &json!({ "session": session })).unwrap();
    for asked in [Heard, Pressed, Pressed] {
        host.send_to(&agent, Turn::new("queued").asked(asked)).unwrap();
    }
    assert!(poll().get("turn_id").is_none(), "one at a time");
    assert_eq!(named(&host, &token(&one)), Some((Pressed, false)), "waiting changes nothing");
    done(&host, &session, &one);
    let two = poll();
    assert_eq!(named(&host, &token(&two)), Some((Heard, false)));
    done(&host, &session, &two);
    let three = poll();
    assert_eq!(named(&host, &token(&three)), Some((Pressed, false)));
    assert_ne!(token(&three), token(&one), "a retired token is never used again");
    done(&host, &session, &three);
    assert_eq!(token(&poll()), token(&three));
}

#[test]
fn after_thirty_two_more_a_retired_token_names_nobody() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let first = token(&turn(&host, &session, &agent, "first", Heard));
    for n in 0..RETIRED_MOST {
        turn(&host, &session, &agent, "next", if n % 2 == 0 { Pressed } else { Heard });
        assert_eq!(named(&host, &first), Some((Heard, true)), "{n}");
    }
    turn(&host, &session, &agent, "one more", Pressed);
    assert_eq!(host.bearer(&first), None, "as one this desktop never made");
}

/// The harness lost the connection and shows the token of an earlier request.
#[test]
fn a_harness_that_comes_back_with_a_retired_token_makes_nothing_of_it_current() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let typed = token(&turn(&host, &session, &agent, "typed", Pressed));
    let heard = token(&turn(&host, &session, &agent, "spoken", Heard));
    let session = attach(&host, json!({ "resume": [{ "conversation": "main", "agent_token": typed }] }));
    assert_eq!(named(&host, &typed), Some((Pressed, true)));
    assert_eq!(named(&host, &heard), Some((Heard, false)));
    let next = turn(&host, &session, &agent, "spoken again", Heard);
    assert_eq!((token(&next), &next["rekeyed"]), (heard, &json!(true)), "and it is told to take the current one");
    // And shown by another conversation it is nobody's to take.
    let reply = host
        .handle(protocol::ATTACH, &json!({ "id": "hermes", "name": "Hermes", "resume": [{ "conversation": "main", "agent_token": typed }] }))
        .unwrap();
    assert_eq!(reply["refused"][0]["why"], "that token is held by another agent");
}

/// A desktop that started again witnessed nothing: what comes back counts as heard, even for a
/// harness that says more, and the next typed turn has a token of its own.
#[test]
fn a_restart_of_the_shell_confers_no_press() {
    let old = host();
    let session = attach(&old, json!({}));
    let typed = token(&turn(&old, &session, &main_of(&old), "typed", Pressed));
    let host = host();
    let session = attach(
        &host,
        json!({ "resume": [{ "conversation": "main", "agent_token": typed, "turn_id": 3, "prompt": "go on", "asked": "pressed", "origin": "pressed" }] }),
    );
    assert_eq!(named(&host, &typed), Some((Heard, false)));
    host.handle(protocol::COMPLETE, &json!({ "session": session, "turn_id": 1 })).unwrap();
    let next = turn(&host, &session, &main_of(&host), "typed", Pressed);
    assert_eq!(next["rekeyed"], true);
    assert_eq!(named(&host, &token(&next)), Some((Pressed, false)));
    assert_eq!(named(&host, &typed), Some((Heard, true)));
}

/// An agent that was stopped and made again is another one: the old tokens, all of them, are gone.
#[test]
fn a_stop_ends_the_retired_tokens_too() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let typed = token(&turn(&host, &session, &agent, "typed", Pressed));
    let heard = token(&turn(&host, &session, &agent, "spoken", Heard));
    assert!(host.stop_agent(&agent));
    let again = turn(&host, &session, &main_of(&host), "typed", Pressed);
    assert!(host.bearer(&typed).is_none() && host.bearer(&heard).is_none());
    assert!(again.get("rekeyed").is_none(), "a new agent, not a new token of the old one");
}

/// What the shell holds an agent to is on the new token before the harness has it.
#[test]
fn the_shell_hears_of_a_new_token_first_and_may_keep_the_turn_back() {
    use std::sync::{Arc, Mutex};
    let told = Arc::new(Mutex::new(Vec::<(String, Vec<String>)>::new()));
    let refuse = Arc::new(Mutex::new(false));
    let host = host().with_rekeyed({
        let (told, refuse) = (told.clone(), refuse.clone());
        move |agent, tokens| {
            told.lock().unwrap().push((agent.to_string(), tokens.to_vec()));
            if *refuse.lock().unwrap() { Err("it could not be held".into()) } else { Ok(()) }
        }
    });
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let typed = token(&turn(&host, &session, &agent, "typed", Pressed));
    assert!(told.lock().unwrap().is_empty(), "the first turn needs no new token");
    let heard = token(&turn(&host, &session, &agent, "spoken", Heard));
    assert_eq!(*told.lock().unwrap(), [("pi:main".to_string(), vec![heard.clone(), typed])]);
    *refuse.lock().unwrap() = true;
    let answer = host.send_to(&agent, Turn::new("typed").asked(Pressed)).unwrap();
    let poll = host.handle(protocol::POLL, &json!({ "session": session })).unwrap();
    assert!(poll.get("turn_id").is_none());
    assert!(matches!(answer.recv(), Ok(crate::Chunk::Failed(why)) if why.contains("could not be held")));
    assert_eq!(named(&host, &heard), Some((Heard, false)), "nothing changed");
}

/// One token for all of a harness's work can only get stricter, and a phone is not offered it.
#[test]
fn a_gateways_token_keeps_the_strictest_origin_it_has_had() {
    let host = host();
    let hello = json!({ "id": "hermes", "name": "Hermes", "conversations": true, "gateway": true });
    let attached = host.handle(protocol::ATTACH, &hello).unwrap();
    let (session, shared) = (attached["session"].as_str().unwrap().to_string(), attached["gateway_token"].as_str().unwrap().to_string());
    assert_eq!(named(&host, &shared), Some((Program, false)));
    let agent = host.ensure_main("hermes").unwrap();
    turn(&host, &session, &agent, "typed", Pressed);
    assert_eq!(named(&host, &shared), Some((Program, false)), "a person who types changes nothing");
    turn(&host, &session, &agent, "spoken", Heard);
    turn(&host, &session, &agent, "typed", Pressed);
    assert_eq!(named(&host, &shared), Some((Heard, false)), "the bridge may still be at the spoken one");
    let why = host.send_to(&agent, Turn::new("from away").asked(Phone)).unwrap_err();
    assert!(why.contains("phone"), "{why}");
    let again = host.handle(protocol::ATTACH, &hello).unwrap();
    assert_eq!(named(&host, again["gateway_token"].as_str().unwrap()), Some((Program, false)));
}

#[test]
fn a_token_that_is_out_never_gets_looser() {
    let mut keys = Keys::fresh("a".into());
    keys.begin(Heard, None);
    keys.begin(Pressed, None);
    assert_eq!((keys.now(), keys.origin()), ("a", Heard));
    keys.begin(Heard, Some("b".into()));
    assert_eq!((keys.now(), keys.all().count()), ("a", 1), "nothing is retired for a turn of the same origin");
    keys.begin(Pressed, Some("b".into()));
    assert_eq!((keys.now(), keys.origin(), keys.find(|t| t == "a")), ("b", Pressed, Some((Heard, true))));
}

#[test]
fn a_turn_from_a_phone_is_a_phones_whatever_else_is_said() {
    let host = host();
    let session = attach(&host, json!({}));
    let agent = main_of(&host);
    let away = protocol::Origin { remote: true, channel: "telegram".into(), ..protocol::Origin::desk() };
    let _answer = host.send_to(&agent, Turn::new("hello").with_origin(away).asked(Pressed)).unwrap();
    let handed = host.handle(protocol::POLL, &json!({ "session": session })).unwrap();
    assert_eq!(named(&host, &token(&handed)), Some((Phone, false)));
    assert_eq!(Turn::new("no word of it").witness(), Heard);
}
