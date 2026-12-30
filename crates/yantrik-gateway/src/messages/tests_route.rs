//! Which accounts are spoken to natively, and where the key stands.

use serde_json::json;

use super::stand_in::*;
use super::{chat, native_at, Ctx, Kept};

fn ok_answer() -> Say {
    Say::Json(200, vec![], json!({"id":"m","type":"message","role":"assistant","model":"claude-sonnet-5-6","content":[{"type":"text","text":"hi"}],"stop_reason":"end_turn","usage":{"input_tokens":3,"output_tokens":1}}))
}

fn body() -> serde_json::Value {
    json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "hello"}]})
}

#[test]
fn an_account_at_anthropics_host_is_spoken_to_natively_in_any_spelling_of_it() {
    for a in ["https://api.anthropic.com/v1", "HTTPS://API.ANTHROPIC.COM/v1/", "https://api.anthropic.com./v1", "https://api.anthropic.com:443/v1", "https://u@api.anthropic.com/v1"] {
        assert!(native_at(a, false), "{a}");
    }
}

#[test]
fn an_account_at_any_other_address_is_untouched_and_never_sent_to() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![]);
    for a in [
        "https://api.openai.com/v1", "https://api.groq.com/openai/v1", "https://openrouter.ai/api/v1", "https://api.anthropic.com.evil.example/v1",
        "https://evil.example/api.anthropic.com/v1", "https://anthropic.com/v1", "http://127.0.0.1:11434/v1", "not an address", "ftp://api.anthropic.com/v1",
    ] {
        assert!(!native_at(a, false), "{a}");
        assert!(chat(&stand, &ctx(&kept), a, Some(KEY), body().to_string().as_bytes()).is_none(), "{a}");
    }
    assert!(stand.sent().is_empty(), "nothing is sent for an account that is not Anthropic's");
}

#[test]
fn the_switch_sends_the_account_the_old_way_and_nothing_natively() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![]);
    assert!(!native_at(BASE, true));
    let ctx = Ctx { old_way: true, kept: &kept, grant: "pi", refused: super::binding::shared_refused_for_tests(), drops: Default::default(), beat: super::stream::BEAT_GAP };
    assert!(chat(&stand, &ctx, BASE, Some(KEY), body().to_string().as_bytes()).is_none());
    assert!(stand.sent().is_empty());
}

#[test]
fn the_key_stands_in_the_header_only_and_the_address_is_the_hosts_messages_path() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![ok_answer()]);
    let reply = call(&stand, &kept, body());
    let sent = stand.sent();
    assert_eq!(sent[0].url, "https://api.anthropic.com/v1/messages");
    assert_eq!(sent[0].header("x-api-key"), Some(KEY));
    assert_eq!(sent[0].header("anthropic-version"), Some("2023-06-01"));
    assert!(sent[0].header("authorization").is_none(), "no bearer: Anthropic's own key goes in x-api-key");
    assert!(!sent[0].text.contains(KEY), "the key is not in the body");
    drop(sent);
    assert!(!text_of(reply).contains(KEY), "nor in what the mind reads");
}

#[test]
fn an_account_with_a_path_or_sign_in_details_is_sent_to_the_host_only_never_a_redirect_target() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![ok_answer()]);
    let reply = chat(&stand, &ctx(&kept), "https://user:pw@api.anthropic.com/v1?x=1#f", Some(KEY), body().to_string().as_bytes()).unwrap().unwrap();
    drop(reply);
    let sent = stand.sent();
    assert_eq!(sent[0].url, "https://api.anthropic.com/v1/messages");
    assert!(!sent[0].url.contains("pw") && !sent[0].url.contains("user"));
}

#[test]
fn a_body_that_is_not_json_is_a_bad_request_and_nothing_is_sent() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![]);
    let r = chat(&stand, &ctx(&kept), BASE, Some(KEY), b"{nope").expect("ours").expect("answered");
    assert_eq!(r.status, 400);
    assert!(stand.sent().is_empty());
}
