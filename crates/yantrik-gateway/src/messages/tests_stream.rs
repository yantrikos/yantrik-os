//! The event stream as OpenAI chunks, whole, cut in the middle of a chunk and of a UTF-8 sign, and broken.

use std::io::Read;

use serde_json::{json, Value};

use super::stand_in::*;
use super::Kept;

fn ask() -> Value {
    json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [{"role": "user", "content": "q"}]})
}

fn whole(parts: Vec<Vec<Vec<u8>>>) -> Vec<u8> {
    parts.into_iter().flatten().flatten().collect()
}

/// The same bytes in pieces of `size`, so that some pieces end inside an event and inside a sign.
fn in_pieces(bytes: &[u8], size: usize) -> Vec<Vec<u8>> {
    bytes.chunks(size).map(<[u8]>::to_vec).collect()
}

fn stream_of(parts: Vec<Vec<Vec<u8>>>) -> Vec<Vec<u8>> {
    let mut all = start(100, 800, 50);
    all.extend(whole(parts));
    vec![all]
}

fn delta_text(cs: &[Value]) -> String {
    cs.iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect()
}

#[test]
fn text_reasoning_and_usage_arrive_as_chunks_and_the_stream_ends_with_done() {
    let stand = StandIn::saying(vec![Say::Events(stream_of(vec![thinking_block(0, "thinking it over", "SIG"), text_block(1, "Hello"), end("end_turn", 12)]))]);
    let reply = call(&stand, &Kept::default(), ask());
    assert_eq!(reply.status, 200);
    assert!(reply.content_type.contains("event-stream"));
    let text = text_of(reply);
    let cs = chunks(&text);
    assert_eq!(delta_text(&cs), "Hello");
    let thought: String = cs.iter().filter_map(|c| c["choices"][0]["delta"]["reasoning_content"].as_str()).collect();
    assert_eq!(thought, "thinking it over");
    let finish: Vec<_> = cs.iter().filter_map(|c| c["choices"][0]["finish_reason"].as_str()).collect();
    assert_eq!(finish, vec!["stop"]);
    assert_eq!(cs.last().unwrap(), &json!("[DONE]"));
    assert_eq!(crate::usage::usage(text.as_bytes()), Some((950, 12)), "prompt = input + cache read + cache write");
    assert_eq!(crate::usage::cached(text.as_bytes()), 800);
    // The request asked the provider for a stream, and only that.
    assert_eq!(stand.sent()[0].body["stream"], true);
}

#[test]
fn two_tool_calls_in_one_answer_have_their_index_their_id_and_their_argument_pieces() {
    let stand = StandIn::saying(vec![Say::Events(stream_of(vec![
        text_block(0, "Checking."), tool_block(1, "toolu_a", "weather", &["", "{\"ci", "ty\":\"Oslo\"}"]), tool_block(2, "toolu_b", "weather", &["{\"city\":\"Rome\"}"]), end("tool_use", 30)]))]);
    let cs = chunks(&text_of(call(&stand, &Kept::default(), ask())));
    let calls: Vec<&Value> = cs.iter().flat_map(|c| c["choices"][0]["delta"]["tool_calls"].as_array().into_iter().flatten()).collect();
    assert_eq!((calls[0]["index"].as_u64(), calls[0]["id"].as_str(), calls[0]["function"]["name"].as_str()), (Some(0), Some("toolu_a"), Some("weather")));
    let args = |i: u64| -> String { calls.iter().filter(|c| c["index"] == i).filter_map(|c| c["function"]["arguments"].as_str()).collect() };
    assert_eq!(serde_json::from_str::<Value>(&args(0)).unwrap(), json!({"city": "Oslo"}));
    assert_eq!(serde_json::from_str::<Value>(&args(1)).unwrap(), json!({"city": "Rome"}));
    let second = calls.iter().find(|c| c["index"] == 1 && c["id"].is_string()).expect("the second call starts with its id");
    assert_eq!(second["id"], "toolu_b");
    assert_eq!(cs.iter().filter_map(|c| c["choices"][0]["finish_reason"].as_str()).collect::<Vec<_>>(), vec!["tool_calls"]);
}

#[test]
fn an_answer_cut_in_the_middle_of_a_chunk_and_of_a_utf8_sign_reads_the_same_as_whole() {
    let text = "Grüße, 世界 🌍 — naïve café";
    let bytes = whole(vec![text_block(0, text), end("end_turn", 5)]);
    let mut all = start(10, 0, 0);
    all.extend(bytes);
    let reference = delta_text(&chunks(&text_of(call(&StandIn::saying(vec![Say::Events(vec![all.clone()])]), &Kept::default(), ask()))));
    assert_eq!(reference, text);
    for size in [1, 2, 3, 5, 7, 11, 64] {
        let stand = StandIn::saying(vec![Say::Events(in_pieces(&all, size))]);
        let out = text_of(call(&stand, &Kept::default(), ask()));
        let cs = chunks(&out);
        assert_eq!(delta_text(&cs), text, "pieces of {size}");
        assert_eq!(cs.last().unwrap(), &json!("[DONE]"), "pieces of {size}");
    }
}

#[test]
fn pings_and_events_it_does_not_know_are_passed_over() {
    let mut parts = vec![vec![event("ping", json!({"type": "ping"}))]];
    parts.push(text_block(0, "a"));
    parts.push(vec![event("something_new", json!({"type": "something_new", "x": 1}))]);
    parts.push(end("end_turn", 1));
    let cs = chunks(&text_of(call(&StandIn::saying(vec![Say::Events(stream_of(parts))]), &Kept::default(), ask())));
    assert_eq!(delta_text(&cs), "a");
}

#[test]
fn an_error_event_after_some_text_keeps_the_text_says_the_error_and_ends_the_stream_broken() {
    let mut parts = vec![text_block(0, "Part of an")];
    parts.pop();
    let mut pieces = start(10, 0, 0);
    pieces.extend(event("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
    pieces.extend(event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Part of an"}})));
    pieces.extend(event("error", json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})));
    let stand = StandIn::saying(vec![Say::Events(vec![pieces])]);
    let mut reply = call(&stand, &Kept::default(), ask());
    let mut got = Vec::new();
    let end = reply.body.read_to_end(&mut got);
    assert!(end.is_err(), "the stream is not ended as if it were whole");
    let out = String::from_utf8_lossy(&got).into_owned();
    let cs = chunks(&out);
    assert_eq!(delta_text(&cs), "Part of an");
    let e = cs.iter().find(|c| c.get("error").is_some()).expect("the error is said in the stream");
    assert_eq!(e["error"]["type"], "overloaded_error");
    assert_eq!(e["error"]["message"], "Overloaded");
    assert!(!out.contains("[DONE]"));
    assert!(cs.iter().all(|c| c["choices"][0]["finish_reason"].is_null()), "no finish: it did not finish");
    drop(parts);
}

#[test]
fn a_connection_that_breaks_gives_what_arrived_and_then_the_break() {
    let mut p = start(10, 0, 0);
    p.extend(whole(vec![text_block(0, "Half")]).into_iter().take(0));
    let mut first = start(10, 0, 0);
    first.extend(event("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
    first.extend(event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Half"}})));
    first.extend(b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_del");
    let stand = StandIn::saying(vec![Say::Cut(vec![first])]);
    let mut reply = call(&stand, &Kept::default(), ask());
    let mut got = Vec::new();
    assert!(reply.body.read_to_end(&mut got).is_err());
    assert_eq!(delta_text(&chunks(&String::from_utf8_lossy(&got))), "Half");
}

#[test]
fn a_stream_that_closes_before_its_end_is_a_break_and_not_a_whole_answer() {
    let mut p = start(10, 0, 0);
    p.extend(whole(vec![text_block(0, "no end")]));
    let mut reply = call(&StandIn::saying(vec![Say::Events(vec![p])]), &Kept::default(), ask());
    let mut got = Vec::new();
    assert!(reply.body.read_to_end(&mut got).is_err());
    assert!(!String::from_utf8_lossy(&got).contains("[DONE]"));
}

#[test]
fn a_refusal_says_so_in_words_and_finishes_as_a_filter() {
    let stand = StandIn::saying(vec![Say::Events(stream_of(vec![end("refusal", 0)]))]);
    let cs = chunks(&text_of(call(&stand, &Kept::default(), ask())));
    assert!(!delta_text(&cs).is_empty());
    assert_eq!(cs.iter().filter_map(|c| c["choices"][0]["finish_reason"].as_str()).collect::<Vec<_>>(), vec!["content_filter"]);
}

#[test]
fn a_cut_by_the_token_limit_finishes_as_length() {
    let stand = StandIn::saying(vec![Say::Events(stream_of(vec![text_block(0, "long"), end("max_tokens", 9)]))]);
    let cs = chunks(&text_of(call(&stand, &Kept::default(), ask())));
    assert_eq!(cs.iter().filter_map(|c| c["choices"][0]["finish_reason"].as_str()).collect::<Vec<_>>(), vec!["length"]);
}

#[test]
fn the_thinking_of_a_streamed_tool_turn_is_kept_with_its_signature_whole() {
    let kept = Kept::default();
    let stand = StandIn::saying(vec![Say::Events(stream_of(vec![thinking_block(0, "plan", "SIGNATURE=="), tool_block(1, "toolu_s", "f", &["{}"]), end("tool_use", 4)]))]);
    let _ = text_of(call(&stand, &kept, ask()));
    assert_eq!(kept.get("pi", "toolu_s").unwrap(), vec![json!({"type": "thinking", "thinking": "plan", "signature": "SIGNATURE=="})]);
}
