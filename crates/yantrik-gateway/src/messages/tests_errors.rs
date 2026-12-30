//! What the provider's errors become: what `carry_on`, `fall`, `wait` and `health` already know.

use std::time::Duration;

use serde_json::{json, Value};

use super::stand_in::*;
use super::{fail, Kept};

fn user() -> Value {
    json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "hello"}]})
}

fn refused(status: u16, headers: Vec<(&'static str, &'static str)>, kind: &str, message: &str) -> (StandIn, crate::upstream::Reply) {
    let stand = StandIn::saying(vec![Say::Json(status, headers, json!({"type": "error", "error": {"type": kind, "message": message}, "request_id": "req_1"}))]);
    let reply = call(&stand, &Kept::default(), user());
    (stand, reply)
}

#[test]
fn a_429_with_retry_after_keeps_its_status_its_wait_and_reads_as_an_openai_error() {
    let (_, reply) = refused(429, vec![("retry-after", "7")], "rate_limit_error", "Number of request tokens has exceeded your per-minute rate limit");
    assert_eq!(reply.status, 429);
    assert_eq!(reply.retry_after, Some(Duration::from_secs(7)));
    assert!(reply.content_type.contains("json"));
    let v: Value = serde_json::from_str(&text_of(reply)).unwrap();
    assert_eq!(v["error"]["type"], "rate_limit_error");
    assert!(v["error"]["message"].as_str().unwrap().contains("per-minute rate limit"));
}

#[test]
fn an_overloaded_529_is_an_outage_with_its_wait() {
    let (_, reply) = refused(529, vec![("retry-after", "3")], "overloaded_error", "Overloaded");
    assert_eq!(reply.status, 529);
    assert!(crate::fall::outage(reply.status));
    assert_eq!(reply.retry_after, Some(Duration::from_secs(3)));
}

#[test]
fn a_401_and_a_403_and_a_400_keep_their_status_and_their_words_and_the_key_is_nowhere() {
    for (status, kind, said) in [(401, "authentication_error", "invalid x-api-key"), (403, "permission_error", "Your API key does not have permission"), (400, "invalid_request_error", "prompt is too long: 204813 tokens > 200000 maximum")] {
        let (_, reply) = refused(status, vec![], kind, said);
        assert_eq!(reply.status, status);
        assert_eq!(reply.retry_after, None);
        let text = text_of(reply);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["error"]["message"], said, "{status}");
        assert!(!text.contains(KEY));
    }
}

#[test]
fn the_context_window_word_of_a_400_is_still_read_by_the_gateways_own_reader() {
    let (_, reply) = refused(400, vec![], "invalid_request_error", "prompt is too long: 204813 tokens > 200000 maximum");
    let text = text_of(reply);
    assert_eq!(crate::context::overflow(&text), Some((Some(204813), 200000)));
}

#[test]
fn an_error_body_that_is_not_json_still_gives_a_sentence() {
    let v = fail::error_body(502, b"<html>bad gateway</html>");
    assert_eq!(v["error"]["type"], "api_error");
    assert!(!v["error"]["message"].as_str().unwrap().is_empty());
    assert!(!v.to_string().contains("<html>"), "the page is not echoed");
}

#[test]
fn stop_reasons_are_said_in_plain_words() {
    assert_eq!(fail::finish("end_turn").0, "stop");
    assert_eq!(fail::finish("stop_sequence").0, "stop");
    assert_eq!(fail::finish("tool_use").0, "tool_calls");
    assert_eq!(fail::finish("max_tokens").0, "length");
    assert_eq!(fail::finish("model_context_window_exceeded").0, "length");
    let (reason, said) = fail::finish("refusal");
    assert_eq!(reason, "content_filter");
    assert!(said.unwrap().to_lowercase().contains("declin"));
    let (reason, said) = fail::finish("pause_turn");
    assert_eq!(reason, "stop");
    assert!(said.is_some());
    let (reason, said) = fail::finish("something_new");
    assert_eq!(reason, "stop");
    assert!(said.unwrap().contains("something_new"));
    // A word from the provider is shown only as a word.
    assert!(!fail::finish("x\"}<script>").1.unwrap().contains('<'));
}
