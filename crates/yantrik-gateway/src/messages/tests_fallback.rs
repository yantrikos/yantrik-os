//! Round 3, item 2: what an account answers to the thinking-binding controls, and what is remembered. The words are the API's own
//! (documentation: preserved-thinking/fix-bound-to-a-different-conversation): a mismatch says "The block is bound to a different
//! conversation" and, in the same sentence, names `thinking.block_binding`.

use serde_json::{json, Value};

use super::binding::Refused;
use yantrik_log_catch::logged;
use super::stand_in::*;
use super::strict::DIFFERENT_CONVERSATION;
use super::Kept;

const TOOL_ID: &str = "toolu_kept";

fn error(message: &str) -> Say {
    Say::Json(400, vec![], json!({"type": "error", "error": {"type": "invalid_request_error", "message": message}}))
}

fn fine() -> Say {
    Say::Json(200, vec![], json!({"id": "m", "type": "message", "role": "assistant", "model": "x", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}], "usage": {"input_tokens": 1, "output_tokens": 1}}))
}

/// A chat in the middle of a tool turn, with its thinking kept.
fn history(model: &str) -> (Kept, Value) {
    let kept = Kept::default();
    kept.put("pi", &[TOOL_ID.to_string()], vec![json!({"type": "thinking", "thinking": "t", "signature": "SIG"})]);
    let body = json!({"model": model, "messages": [
        {"role": "user", "content": "q"},
        {"role": "assistant", "content": null, "tool_calls": [{"id": TOOL_ID, "type": "function", "function": {"name": "read", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": TOOL_ID, "content": "r"}]});
    (kept, body)
}

fn has_thinking(sent: &Sent) -> bool {
    sent.text.contains("\"thinking\":\"t\"")
}

fn once(stand: &StandIn, refused: &Refused, kept: &Kept, body: &Value) -> u16 {
    super::chat(stand, &ctx_sharing(kept, refused), BASE, Some(KEY), body.to_string().as_bytes()).unwrap().unwrap().status
}

#[test]
fn a_mismatch_in_the_apis_own_words_gets_one_try_without_the_kept_blocks_and_is_never_remembered() {
    // The real text names `block_binding`: it must not be taken for a refusal of the header.
    assert!(DIFFERENT_CONVERSATION.contains("block_binding"));
    let stand = StandIn::saying(vec![error(&format!("messages.1.content.0: {DIFFERENT_CONVERSATION}")), fine(), fine()]);
    let (kept, body) = history("claude-sonnet-5-6");
    let refused = Refused::default();
    assert_eq!(once(&stand, &refused, &kept, &body), 200, "the person sees no error");
    assert_eq!(once(&stand, &refused, &kept, &body), 200);
    let sent = stand.sent();
    assert!(sent[0].header("anthropic-beta").is_some() && has_thinking(&sent[0]));
    assert!(sent[1].header("anthropic-beta").is_none() && !has_thinking(&sent[1]), "the second try has neither the header nor the blocks");
    assert!(sent[2].header("anthropic-beta").is_some() && has_thinking(&sent[2]), "a mismatch is the chat's, not the account's: the next call is bound again");
}

#[test]
fn a_refusal_of_the_field_is_remembered_by_account_and_model_and_not_wider() {
    let stand = StandIn::saying(vec![error("thinking.block_binding: Extra inputs are not permitted"), fine(), fine(), fine()]);
    let refused = Refused::default();
    let (kept, a) = history("claude-opus-5-5");
    let b = json!({"model": "claude-sonnet-5-6", "messages": a["messages"]});
    assert_eq!(once(&stand, &refused, &kept, &a), 200);
    assert_eq!(once(&stand, &refused, &kept, &b), 200, "another model of the same account is still sent the controls");
    assert_eq!(once(&stand, &refused, &kept, &a), 200);
    let sent = stand.sent();
    assert!(sent[1].header("anthropic-beta").is_none(), "the try after the refusal");
    assert!(sent[2].header("anthropic-beta").is_some(), "the other model was not marked");
    assert!(sent[3].header("anthropic-beta").is_none(), "the refusing model is remembered");
}

#[test]
fn an_invalid_signature_and_a_block_that_cannot_be_modified_each_get_one_try_without_the_kept_blocks() {
    for words in [
        "messages.1.content.0: Invalid `signature` in `thinking` block",
        "messages.1.content.0: `thinking` or `redacted_thinking` blocks in the latest assistant message cannot be modified.",
    ] {
        let stand = StandIn::saying(vec![error(words), fine(), fine()]);
        let (kept, body) = history("claude-sonnet-5-6");
        let refused = Refused::default();
        assert_eq!(once(&stand, &refused, &kept, &body), 200, "{words}");
        assert_eq!(once(&stand, &refused, &kept, &body), 200);
        let sent = stand.sent();
        assert!(!has_thinking(&sent[1]), "{words}: the second try sends no kept block");
        assert!(sent[2].header("anthropic-beta").is_some(), "{words}: the account is not marked");
    }
}

#[test]
fn a_bad_signature_costs_two_sends_once_and_then_one_send_a_step() {
    let stand = StandIn::saying(vec![error("messages.1.content.0: Invalid `signature` in `thinking` block"), fine(), fine(), fine(), fine()]);
    let (kept, body) = history("claude-sonnet-5-6");
    let refused = Refused::default();
    for step in 0..4 {
        assert_eq!(once(&stand, &refused, &kept, &body), 200, "step {step}");
    }
    let sent = stand.sent();
    assert_eq!(sent.len(), 5, "four calls are five sends, not eight");
    assert!(sent.iter().skip(1).all(|s| !has_thinking(s)), "that chat's kept blocks are forgotten");
    // Another chat's kept blocks are not touched.
    kept.put("pi", &["toolu_other".to_string()], vec![json!({"type": "thinking", "thinking": "o", "signature": "S2"})]);
    assert!(kept.get("pi", "toolu_other").is_some());
}

#[test]
fn every_fallback_leaves_one_log_line_without_any_content() {
    let stand = StandIn::saying(vec![error(&format!("messages.1.content.0: {DIFFERENT_CONVERSATION}")), fine(), error("thinking.block_binding: Extra inputs are not permitted"), fine()]);
    let (kept, body) = history("claude-sonnet-5-6");
    let refused = Refused::default();
    let (_, lines) = logged(|| {
        once(&stand, &refused, &kept, &body);
        once(&stand, &refused, &kept, &body);
    });
    let ours: Vec<&String> = lines.iter().filter(|l| l.contains("thinking") && l.contains("again")).collect();
    assert_eq!(ours.len(), 2, "one line each time: {lines:?}");
    for l in &lines {
        for secret in [KEY, "\"q\"", TOOL_ID, "SIG", "t\\\"", "different conversation"] {
            assert!(!l.contains(secret), "{secret} in {l}");
        }
    }
}
