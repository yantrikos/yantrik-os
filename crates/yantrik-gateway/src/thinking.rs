//! A reply always has an answer (#1519).
//!
//! A thinking model given a small output budget can spend all of it on reasoning and stop with
//! `finish_reason: length` and no words. The harness then has nothing to show, and one told the
//! person to type `/reasoning low`. Two guards, both here, where the gateway sets the request:
//!
//! 1. **Reserve** ([`fit_effort`]): before the send, the effort is lowered to the highest level
//!    whose thinking leaves at least half of the call's `max_tokens` for the answer.
//! 2. **Retry** ([`Gateway::retry_empty_answer`]): a whole (not streamed) reply that is empty
//!    because the budget ran out is asked again, once, at the lowest effort. A streamed reply
//!    has begun going to the harness by then, so only the reserve guards it.

use std::io::{Cursor, Read};

use serde_json::Value;
use yantrik_ml::model_caps::{effort_params, Effort, Reasoning};

use crate::log::Call;
use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::upstream::Reply;

/// The most of a reply read to see whether it holds an answer.
const PEEK: u64 = 2 * 1024 * 1024;
/// Set on a call's `rid` to give the first try its own place in the ledgers beside the second.
const FIRST_TRY: u64 = 1 << 62;
/// What the second try is logged with.
pub(crate) const EMPTY_ANSWER: &str = "empty_answer";

/// The tokens a model may spend thinking at `effort` before it answers (a planning figure, not a
/// promise: providers differ).
fn thinking_tokens(effort: Effort) -> u64 {
    match effort {
        Effort::Easy => 1_024,
        Effort::Medium => 3_072,
        Effort::High => 6_144,
        Effort::XHigh => 12_288,
    }
}

/// The effort a call may think at: the highest one not above `asked` whose thinking leaves at least
/// half of `max_tokens` for the answer. `Easy` is always allowed; a call that names no budget is the
/// provider's to size, and keeps what it asked.
pub fn fit_effort(asked: Effort, max_tokens: Option<u64>) -> Effort {
    let Some(budget) = max_tokens else { return asked };
    Effort::ALL.iter().copied().filter(|e| *e <= asked).rev().find(|e| *e == Effort::Easy || thinking_tokens(*e) * 2 <= budget).unwrap_or(Effort::Easy)
}

/// The output budget a body asks for.
pub fn budget_of(body: &serde_json::Map<String, Value>) -> Option<u64> {
    ["max_tokens", "max_completion_tokens"].iter().find_map(|k| body.get(*k).and_then(Value::as_u64))
}

/// Whether a whole chat-completions reply holds no answer because the output budget ran out: no
/// text, no tool call, and it stopped for length.
pub fn is_empty_answer(reply: &Value) -> bool {
    let Some(choice) = reply["choices"].get(0) else { return false };
    let text = choice["message"]["content"].as_str().unwrap_or("").trim();
    let calls = choice["message"]["tool_calls"].as_array().is_some_and(|c| !c.is_empty());
    // A provider that ran tools upstream (Groq's compound models) did something before it stopped.
    let ran = choice["message"]["executed_tools"].as_array().is_some_and(|c| !c.is_empty());
    text.is_empty() && !calls && !ran && choice["finish_reason"] == "length"
}

/// Put `body`'s thinking at the lowest effort for `reasoning`, in the provider's own words. `false`
/// when there is no knob to turn (nothing changed).
pub fn lower_thinking(body: &mut Value, reasoning: Reasoning) -> bool {
    if reasoning == Reasoning::None {
        return false;
    }
    let Some(map) = body.as_object_mut() else { return false };
    let p = effort_params(reasoning, Effort::Easy);
    if p.set.is_empty() {
        return false;
    }
    for (k, v) in p.set {
        match (map.get_mut(&k), v) {
            (Some(Value::Object(theirs)), Value::Object(ours)) => theirs.extend(ours),
            (_, v) => {
                map.insert(k, v);
            }
        }
    }
    true
}

impl Gateway {
    /// A whole 200 reply with no answer because thinking took the budget is answered by sending the
    /// call again, once, at the lowest effort. Anything else (a stream, an error, a reply with an
    /// answer) is returned as it came, its bytes put back.
    pub(crate) fn retry_empty_answer(&self, grant: &crate::tokens::Grant, asked: &str, target: &Target, body: &Value, mut reply: Reply, call: &mut Call) -> Result<Reply, Refusal> {
        let whole = reply.status == 200 && !reply.content_type.contains("event-stream") && body.get("stream").and_then(Value::as_bool) != Some(true);
        if !whole || target.reasoning == Reasoning::None {
            return Ok(reply);
        }
        let mut raw = Vec::new();
        let _ = (&mut reply.body).take(PEEK).read_to_end(&mut raw);
        let rest = std::mem::replace(&mut reply.body, Box::new(std::io::empty()));
        reply.body = Box::new(Cursor::new(raw.clone()).chain(rest));
        if !serde_json::from_slice::<Value>(&raw).is_ok_and(|v| is_empty_answer(&v)) {
            return Ok(reply);
        }
        let mut again = body.clone();
        if !lower_thinking(&mut again, target.reasoning) || again == *body {
            return Ok(reply);
        }
        let fresh = self.resolve_again(grant, asked, target)?;
        let bytes = serde_json::to_vec(&again).map_err(|_| Refusal::new(400, "bad_request", "The request could not be re-encoded."))?;
        tracing::info!(account = %target.account, "thinking took the whole output budget and left no answer; sending the call once more at the lowest effort");
        let mut first = call.clone();
        first.outcome = EMPTY_ANSWER.into();
        // The first try was billed in full, a whole output budget of thinking among it: counted in the
        // minute's and the day's ledgers before the second is sent, as its own entry under this call.
        if let Some((prompt, completion)) = crate::server::usage(&raw) {
            first.prompt_tokens = prompt;
            first.completion_tokens = completion;
            let (key, spent) = (format!("{}/{}", target.account, target.model), prompt + completion);
            self.holds.spend(&key, call.rid | FIRST_TRY, spent);
            let daily = self.accounts.daily(&target.account, &target.model);
            if !daily.is_none() {
                let itself = crate::asked::by_itself(grant, call.asked.as_deref());
                self.holds.day.reserve(call.rid | FIRST_TRY, &daily.key(&target.account, &target.model), daily.end, spent, itself);
                self.holds.day.settle(call.rid | FIRST_TRY, Some(spent));
            }
        }
        self.log.record(first);
        call.resent_why = Some(EMPTY_ANSWER.into());
        call.effort = Some(Effort::Easy.as_str().into());
        self.upstream.chat(&fresh.base_url, fresh.key.as_deref(), &bytes).map_err(|u| Refusal::new(502, u.code, u.message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thinking_leaves_at_least_half_the_budget_for_the_answer() {
        assert_eq!(fit_effort(Effort::High, Some(16_000)), Effort::High);
        assert_eq!(fit_effort(Effort::High, Some(8_000)), Effort::Medium, "6,144 of 8,000 would leave the answer 1,856");
        assert_eq!(fit_effort(Effort::XHigh, Some(4_000)), Effort::Easy);
        assert_eq!(fit_effort(Effort::Easy, Some(100)), Effort::Easy, "easy is always allowed");
        assert_eq!(fit_effort(Effort::High, None), Effort::High, "no budget named: the provider's to size");
        assert_eq!(fit_effort(Effort::Medium, Some(1_000_000)), Effort::Medium, "never raised");
    }

    #[test]
    fn an_empty_answer_is_one_that_stopped_for_length_with_no_words_and_no_tool_call() {
        let empty = json!({"choices":[{"message":{"role":"assistant","content":"","reasoning":"..."},"finish_reason":"length"}]});
        assert!(is_empty_answer(&empty));
        let nulled = json!({"choices":[{"message":{"content":null},"finish_reason":"length"}]});
        assert!(is_empty_answer(&nulled));
        let said = json!({"choices":[{"message":{"content":"Hi"},"finish_reason":"length"}]});
        assert!(!is_empty_answer(&said), "a cut answer is an answer");
        let called = json!({"choices":[{"message":{"content":"","tool_calls":[{"id":"1"}]},"finish_reason":"length"}]});
        assert!(!is_empty_answer(&called));
        let stopped = json!({"choices":[{"message":{"content":""},"finish_reason":"stop"}]});
        assert!(!is_empty_answer(&stopped), "an empty stop is not the budget running out");
        assert!(!is_empty_answer(&json!({})));
        let ran = json!({"choices":[{"message":{"content":"","executed_tools":[{"type":"search"}]},"finish_reason":"length"}]});
        assert!(!is_empty_answer(&ran), "a tool ran upstream: not sent again");
    }

    #[test]
    fn the_retry_puts_thinking_at_the_lowest_level_in_the_providers_words() {
        let mut body = json!({"model":"m","reasoning_effort":"high","max_tokens":2000});
        assert!(lower_thinking(&mut body, Reasoning::OpenAiEffort));
        assert_eq!(body["reasoning_effort"], "low");
        assert!(!lower_thinking(&mut body, Reasoning::None), "no knob, nothing to lower");
    }
}

#[cfg(test)]
mod rewrite_tests {
    use crate::body::rewrite;
    use crate::policy::{Sharing, Target};
    use serde_json::json;
    use yantrik_ml::model_caps::{Effort, Reasoning};

    fn target(reasoning: Reasoning) -> Target {
        Target { way: Default::default(), account: "a".into(), model: "m".into(), base_url: "http://x".into(), key: None, reasoning, efforts: vec![], local: false, forwards: false, unasked: false, sharing: Sharing::Share, provider: "A".into(), tight: false }
    }

    #[test]
    fn a_small_budget_lowers_the_effort_sent_so_thinking_cannot_take_all_of_it() {
        let mut b = json!({"model": "a/m", "effort": "high", "max_tokens": 2000, "messages": []});
        let applied = rewrite(&mut b, &target(Reasoning::OpenAiEffort)).unwrap();
        assert_eq!(applied, Some(Effort::Easy));
        assert_eq!(b["reasoning_effort"], "low");
        let mut roomy = json!({"model": "a/m", "effort": "high", "max_tokens": 32000, "messages": []});
        assert_eq!(rewrite(&mut roomy, &target(Reasoning::OpenAiEffort)).unwrap(), Some(Effort::High));
    }
}
