//! A turn's token across the offer, the claim, a reconnect, a retry and a restart.
use super::*;
use yantrik_talk::Origin::{self, *};

/// The mind account is the one these tests attach from.
struct Shell;

impl Witness for Shell {
    fn mind_account(&self, uid: u32) -> bool {
        uid == 42
    }
    fn keep(&self, _: &AgentId, _: &[(String, Origin)]) -> Result<(), String> {
        Ok(())
    }
    fn kept(&self, _: &AgentId, _: &str) -> Origin {
        Program
    }
    fn ended(&self, _: &AgentId) {}
}

fn open(desk: &Desk) -> Host {
    desk.open().with_witness(Arc::new(Shell))
}

/// A harness that leases its turns and has no shell, so that it may take every kind of them.
fn attach(h: &Host, resume: Value) -> Value {
    let hello = json!({"id":"pi","name":"pi","turn_leases":1,"conversations":true,"no_shell_of_its_own":true,"resume":resume});
    rpc(h, protocol::ATTACH, hello).unwrap()
}

fn next(h: &Host, s: &Value, agent: &AgentId, text: &str, asked: Origin) -> Value {
    let _rx = h.send_to(agent, Turn::new(text).asked(asked)).unwrap();
    claimed(h, s)
}

fn claimed(h: &Host, s: &Value) -> Value {
    let job = claim(h, s, &ask(h, s)["offer"]);
    assert!(job["turn_id"].is_u64(), "{job}");
    job
}

fn lease(s: &Value, job: &Value) -> Value {
    json!({"generation":job["generation"],"proof":"a".repeat(64),"agent_token":job["agent_token"],"session":s})
}

fn end(h: &Host, s: &Value, job: &Value) {
    rpc(h, protocol::COMPLETE, json!({"session":s,"turn_id":job["turn_id"],"lease":lease(s, job)})).unwrap();
}

fn named(h: &Host, job: &Value) -> Option<(Origin, bool)> {
    h.bearer(job["agent_token"].as_str().unwrap()).map(|b| (b.origin, b.retired))
}

#[test]
fn a_leased_turn_is_claimed_under_its_own_token_and_the_old_one_comes_back_with_it() {
    for (first, second) in [(Heard, Pressed), (Pressed, Heard)] {
        let desk = Desk::new();
        let h = open(&desk);
        let s = attach(&h, json!([]))["session"].clone();
        let agent = h.ensure_main("pi").unwrap();
        let one = next(&h, &s, &agent, "one", first);
        assert!(one.get("rekeyed").is_none());
        end(&h, &s, &one);
        let two = next(&h, &s, &agent, "two", second);
        assert_eq!(two["rekeyed"], true);
        let both = (Some((Heard, true)), Some((second, false)));
        assert_eq!((named(&h, &one), named(&h, &two)), both);
        // The run is bound to the token it was given: another connection of the same process takes it back with it.
        let resume = json!([{"conversation":"main","turn_id":two["turn_id"],"agent_token":two["agent_token"],"lease":lease(&s, &two)}]);
        let back = attach(&h, resume);
        assert_eq!(back["resumed"][0]["was"], two["turn_id"], "{back}");
        assert_eq!((named(&h, &one), named(&h, &two)), both);
    }
}

#[test]
fn two_turns_saved_while_one_runs_each_get_their_own() {
    let desk = Desk::new();
    let h = open(&desk);
    let s = attach(&h, json!([]))["session"].clone();
    let agent = h.ensure_main("pi").unwrap();
    let one = next(&h, &s, &agent, "typed", Pressed);
    let _spoken = h.send_to(&agent, Turn::new("spoken").asked(Heard)).unwrap();
    let _typed = h.send_to(&agent, Turn::new("typed").asked(Pressed)).unwrap();
    end(&h, &s, &one);
    let two = claimed(&h, &s);
    assert_eq!((two["text"].as_str(), named(&h, &two)), (Some("spoken"), Some((Heard, false))));
    end(&h, &s, &two);
    let three = claimed(&h, &s);
    assert_eq!((three["text"].as_str(), named(&h, &three)), (Some("typed"), Some((Pressed, false))));
    end(&h, &s, &three);
    let same = next(&h, &s, &agent, "typed", Pressed);
    assert_eq!(same["agent_token"], three["agent_token"]);
}

/// The owner keeps how a message was asked with the message, so a restart changes neither.
#[test]
fn a_saved_turn_that_outlives_the_shell_is_asked_as_it_was() {
    for asked in [Pressed, Heard] {
        let desk = Desk::new();
        let h = open(&desk);
        attach(&h, json!([]));
        let agent = h.ensure_main("pi").unwrap();
        let _rx = h.send_to(&agent, Turn::new("saved").asked(asked)).unwrap();
        drop(h);
        let h = open(&desk);
        let s = attach(&h, json!([]))["session"].clone();
        assert_eq!(named(&h, &claimed(&h, &s)), Some((asked, false)));
    }
}

/// A heard message that waited for a mind that may take it is not given to one that may not.
#[test]
fn a_saved_heard_turn_is_refused_to_a_harness_that_came_back_otherwise() {
    let desk = Desk::new();
    let h = open(&desk);
    attach(&h, json!([]));
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("spoken").asked(Heard)).unwrap();
    drop(h);
    let h = open(&desk);
    let s = join(&h, "pi", json!([]))["session"].clone();
    assert!(ask(&h, &s)["offer"].is_null());
    assert_eq!(state(&h, 1), RunState::Failed);
}

/// Try again is the same request: it keeps how that one was asked, and no token of the attempt that was given up.
#[test]
fn a_retry_is_asked_as_the_first_attempt_was() {
    for asked in [Pressed, Heard] {
        let desk = Desk::new();
        let h = open(&desk);
        let s = attach(&h, json!([]))["session"].clone();
        let agent = h.ensure_main("pi").unwrap();
        let first = next(&h, &s, &agent, "one", asked);
        guard(&h, &json!({"turn_id":first["turn_id"],"session":s,"lease":lease(&s, &first)}), "guard_ready");
        desk.tick(60_000);
        let key = h.retry_offers().pop().unwrap().key();
        h.press_retry(&key, RetryControl::Lens).unwrap();
        let s = attach(&h, json!([]))["session"].clone();
        let again = claimed(&h, &s);
        assert_eq!(named(&h, &again), Some((asked, false)));
        assert_eq!(named(&h, &first), None);
    }
}
