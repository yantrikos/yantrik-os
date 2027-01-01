//! A turn's token across the offer, the claim, a reconnect, a retry and a restart.
use super::*;
use yantrik_talk::Origin::{self, *};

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
fn a_leased_turn_is_claimed_under_its_own_token_and_the_late_one_stays_itself() {
    for (first, second) in [(Heard, Pressed), (Pressed, Heard)] {
        let desk = Desk::new();
        let h = desk.open();
        let s = join(&h, "pi", json!([]))["session"].clone();
        let agent = h.ensure_main("pi").unwrap();
        let one = next(&h, &s, &agent, "one", first);
        assert!(one.get("rekeyed").is_none());
        end(&h, &s, &one);
        let two = next(&h, &s, &agent, "two", second);
        assert_eq!(two["rekeyed"], true);
        assert_eq!((named(&h, &one), named(&h, &two)), (Some((first, true)), Some((second, false))));
        // The run is bound to the token it was given: another connection of the same process takes it back with it.
        let resume = json!([{"conversation":"main","turn_id":two["turn_id"],"agent_token":two["agent_token"],"lease":lease(&s, &two)}]);
        let back = join(&h, "pi", resume);
        assert_eq!(back["resumed"][0]["was"], two["turn_id"], "{back}");
        assert_eq!((named(&h, &one), named(&h, &two)), (Some((first, true)), Some((second, false))), "and the retired one came with it");
    }
}

#[test]
fn two_turns_saved_while_one_runs_each_get_their_own() {
    let desk = Desk::new();
    let h = desk.open();
    let s = join(&h, "pi", json!([]))["session"].clone();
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

#[test]
fn a_saved_turn_that_outlives_the_shell_counts_as_heard() {
    let desk = Desk::new();
    let h = desk.open();
    join(&h, "pi", json!([]));
    let agent = h.ensure_main("pi").unwrap();
    let _rx = h.send_to(&agent, Turn::new("typed").asked(Pressed)).unwrap();
    drop(h);
    let h = desk.open();
    let s = join(&h, "pi", json!([]))["session"].clone();
    assert_eq!(named(&h, &claimed(&h, &s)), Some((Heard, false)));
}

/// Try again is the same request: it keeps how that one was asked, and no token of the attempt that was given up.
#[test]
fn a_retry_is_asked_as_the_first_attempt_was() {
    for asked in [Pressed, Heard] {
        let desk = Desk::new();
        let h = desk.open();
        let s = join(&h, "pi", json!([]))["session"].clone();
        let agent = h.ensure_main("pi").unwrap();
        let first = next(&h, &s, &agent, "one", asked);
        guard(&h, &json!({"turn_id":first["turn_id"],"session":s,"lease":lease(&s, &first)}), "guard_ready");
        desk.tick(60_000);
        let key = h.retry_offers().pop().unwrap().key();
        h.press_retry(&key, RetryControl::Lens).unwrap();
        let s = join(&h, "pi", json!([]))["session"].clone();
        let again = claimed(&h, &s);
        assert_eq!(named(&h, &again), Some((asked, false)));
        assert_eq!(named(&h, &first), None);
    }
}
