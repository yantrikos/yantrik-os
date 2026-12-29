//! Learn explicit *context* limits before generic 400/429 handling. Neither a
//! rate limit nor the text of a successful (possibly streaming) reply is evidence.
use crate::fit::estimate;
use crate::upstream::Reply;
use crate::{Gateway, Target};
use serde_json::Value;
use std::io::{Cursor, Read};

pub const SUMMARISED: &str = "history_summarised";

fn number(s: &str) -> Option<u64> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_whitespace() || ":=(\"".contains(c));
    s.chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect::<String>()
        .parse()
        .ok()
}

fn after(s: &str, markers: &[&str]) -> Option<u64> {
    markers.iter().find_map(|m| number(s.split_once(m)?.1))
}

/// The smallest window worth learning. A size under this is never taken from a reply.
pub(crate) const FLOOR: u64 = 4096;
const CEILING: u64 = 16_777_216;

/// One whole sentence of a provider that says its context limit, anchored at the start of the
/// error's message (after an `error:` lead). A part quoted inside another message ("Invalid value:
/// 'exceeds context window of 1024'") is never one, and neither is a sentence that names no limit.
/// `(tokens counted, limit)`.
fn sentence(message: &str) -> Option<(Option<u64>, u64)> {
    let m = message.trim().trim_start_matches("error:").trim_start();
    // llama.cpp: "request (32953 tokens) exceeds the available context size (32768 tokens), try increasing it."
    if let Some(rest) = m.strip_prefix("request (") {
        let (counted, rest) = rest.split_once(" tokens) exceeds the available context size (")?;
        return Some((counted.replace(',', "").trim().parse().ok(), number(rest)?));
    }
    // OpenAI and vLLM: "This model's maximum context length is 8192 tokens. However, ..."
    if let Some(rest) = m.strip_prefix("this model's maximum context length is").or_else(|| m.strip_prefix("maximum context length is")) {
        return Some((after(m, &["resulted in", "you requested", "requested"]), number(rest)?));
    }
    // Anthropic: "prompt is too long: 204813 tokens > 200000 maximum"
    if let Some(rest) = m.strip_prefix("prompt is too long:") {
        let (counted, limit) = rest.split_once('>')?;
        return limit.contains("maximum").then_some((number(counted), number(limit)?));
    }
    // Anthropic: "input length and `max_tokens` exceed context limit: 188240 + 21333 > 200000, ..."
    if let Some(rest) = m.strip_prefix("input length and `max_tokens` exceed context limit:") {
        let (counted, limit) = rest.split_once('>')?;
        return Some((number(counted), number(limit)?));
    }
    // "Request exceeded the model's context window of 65,536 tokens"
    let rest = m.strip_prefix("request exceeded the model's context window of")?;
    Some((None, number(rest)?))
}

/// What a 400-class reply says of the window: `(tokens counted, limit)`. Only the provider's own
/// overflow code (`context_length_exceeded`, `exceed_context_size_error`) or a whole known sentence
/// counts; a size outside 4,096 to 16,777,216 is no size.
#[cfg(test)]
pub(crate) fn overflow(text: &str) -> Option<(Option<u64>, u64)> {
    overflow_said(text).map(|(count, limit, _)| (count, limit))
}

/// [`overflow`], and whether the size came with the provider's overflow code. That is a field of the
/// error, which text quoted back from a request cannot write; a sentence is weaker evidence.
fn overflow_said(text: &str) -> Option<(Option<u64>, u64, bool)> {
    let doc = serde_json::from_str::<Value>(text).ok();
    let error = doc.as_ref().map(|d| d.get("error").unwrap_or(d));
    let message = error
        .and_then(|e| e.get("message").unwrap_or(e).as_str())
        .unwrap_or(text)
        .to_ascii_lowercase();
    let field = |name: &str| error?.get(name)?.as_u64();
    let overflow_code = error.is_some_and(|e| {
        ["code", "type"]
            .iter()
            .any(|k| matches!(e[*k].as_str(), Some("context_length_exceeded" | "exceed_context_size_error")))
    });
    let said = sentence(&message);
    let limit = if overflow_code {
        field("n_ctx")
            .or_else(|| field("max_context_length"))
            .or_else(|| field("context_window"))
            .or_else(|| said.map(|(_, l)| l))
            .or_else(|| field("context_length"))?
    } else {
        said?.1
    };
    let count = field("n_prompt_tokens").or_else(|| field("requested_tokens")).or_else(|| said.and_then(|(c, _)| c));
    (FLOOR..=CEILING).contains(&limit).then_some((count, limit, overflow_code))
}

impl Gateway {
    /// Normalize once, before sampling retries. Restore the entire stream
    /// (including any unread suffix) for errors that belong to another path.
    pub(crate) fn check_context(&self, target: &Target, reply: &mut Reply) {
        if reply.status < 400 {
            return;
        }
        let mut prefix = Vec::new();
        let _ = (&mut reply.body).take(16 * 1024).read_to_end(&mut prefix);
        let said = overflow_said(&String::from_utf8_lossy(&prefix))
            // From a sentence alone, a size far under what the catalogue states is not believed: no
            // mind may teach a small window for everybody. With the overflow code it is: a local
            // server often runs a 128K model at 8K, and has to be learned.
            .filter(|(_, limit, coded)| *coded || self.accounts.stated_context(&target.account, &target.model).is_none_or(|stated| limit.saturating_mul(4) >= stated));
        if let Some((count, limit, _)) = said {
            self.accounts.learn_context(&target.account, &target.model, limit);
            reply.status = 413;
            // Only the two counts reach the existing 413 path.
            let counted = count.map(|n| format!("Requested {n}")).unwrap_or_default();
            reply.body = Box::new(Cursor::new(format!("Limit {limit} {counted}").into_bytes()));
        } else {
            let rest = std::mem::replace(&mut reply.body, Box::new(std::io::empty()));
            reply.body = Box::new(Cursor::new(prefix).chain(rest));
        }
    }
}

/// Make an extractive summary in the original roles. Keep the first
/// request (facts from early in the chat), the current turn including its
/// tools, and all instructions. No text is promoted to a higher role.
/// Reduce only complete earlier exchanges, newest last. A tool chain
/// either stays intact or leaves together with its whole old exchange.
pub(crate) fn shorten(body: &mut Value, goal: u64) -> bool {
    let before = estimate(body);
    if before <= goal {
        return false;
    }
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return false;
    };
    let users: Vec<_> = messages
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m["role"] == "user").then_some(i))
        .collect();
    if users.len() < 2 {
        return false;
    }
    // A harness may add a user-role "Continue ..." after an answer cut for length. The request the
    // person really wrote is then the one before it, and stays whole like the current one.
    let kept = match users.as_slice() {
        [.., real, _] if text_of(&messages[users[users.len() - 1]]).is_some_and(continuation) => Some(*real),
        _ => None,
    };
    let mut needed = before - goal;
    let mut older = Vec::new();
    let mut end = users[0];
    for pair in users.windows(2) {
        let exchange = &messages[pair[0]..pair[1]];
        end = pair[1];
        let last = &exchange[exchange.len() - 1];
        let first = pair[0] == users[0];
        let mut digest = Vec::new();
        // Unrecognised roles, instructions, incomplete exchanges and
        // multimodal requests stay intact.
        let complete = Some(pair[0]) != kept
            && last["role"] == "assistant"
            && last["tool_calls"].is_null()
            && last["function_call"].is_null()
            && exchange[1..]
                .iter()
                .all(|m| matches!(m["role"].as_str(), Some("assistant" | "tool")));
        if let (true, Some(request), Some(reply)) = (complete, excerpt(&exchange[0]), excerpt(last)) {
            if first || older.len() < 12 {
                digest.push(if first { exchange[0].clone() } else { request });
                digest.push(reply);
            }
            let old = exchange.iter().map(estimate).sum::<u64>();
            let new = digest.iter().map(estimate).sum::<u64>();
            if old > new {
                older.extend(digest);
                needed = needed.saturating_sub(old - new);
                if needed == 0 {
                    break;
                }
                continue;
            }
        }
        older.extend_from_slice(exchange);
    }
    if needed == before - goal {
        return false;
    }
    let messages = body["messages"].as_array_mut().unwrap();
    messages.splice(users[0]..end, older);
    true
}

fn text_of(m: &Value) -> Option<&str> {
    let content = &m["content"];
    content.as_str().or_else(|| match content.as_array()?.as_slice() {
        [part] if part["type"] == "text" => part["text"].as_str(),
        _ => None,
    })
}

/// A short request to carry on, which no one writes as a new question.
fn continuation(text: &str) -> bool {
    text.len() <= 200 && text.trim_start().to_ascii_lowercase().starts_with("continue")
}

fn excerpt(m: &Value) -> Option<Value> {
    let content = &m["content"];
    let text = match content.as_str() {
        Some(s) => s,
        None => {
            let parts = content.as_array()?;
            if parts.len() != 1 || parts[0]["type"] != "text" {
                return None;
            }
            parts[0]["text"].as_str()?
        }
    };
    let mut short: String = text.chars().take(160).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    Some(serde_json::json!({"role":m["role"],"content":short}))
}

/// Reserve space for the answer, with extra margin when the provider
/// counted more tokens than our byte estimate (e.g. tool schemas).
pub(crate) fn goal(body: &Value, limit: u64, counted: Option<u64>) -> u64 {
    let size = estimate(body);
    let room = limit.saturating_mul(3) / 4;
    room.saturating_mul(size) / counted.unwrap_or(size).max(size).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explicit_context_windows_only() {
        for (message, expected) in [
            ("maximum context length is 8,192 tokens, requested 9100", (Some(9100), 8192)),
            // llama.cpp
            (
                r#"{"error":{"message":"request (32953 tokens) exceeds the available context size (32768 tokens), try increasing it.","type":"exceed_context_size_error","code":400}}"#,
                (Some(32953), 32768),
            ),
            (
                r#"{"error":{"type":"exceed_context_size_error","code":400,"n_ctx":32768,"n_prompt_tokens":33000}}"#,
                (Some(33000), 32768),
            ),
            // vLLM
            (
                r#"{"error":{"message":"This model's maximum context length is 8192 tokens. However, you requested 9000 tokens (8000 in the messages, 1000 in the completion). Please reduce the length of the messages or completion.","type":"BadRequestError","code":400}}"#,
                (Some(9000), 8192),
            ),
            // OpenAI
            (
                r#"{"error":{"message":"This model's maximum context length is 128000 tokens. However, your messages resulted in 130500 tokens. Please reduce the length of the messages.","type":"invalid_request_error","code":"context_length_exceeded"}}"#,
                (Some(130500), 128000),
            ),
            // Anthropic, both
            ("prompt is too long: 204813 tokens > 200000 maximum", (Some(204813), 200000)),
            (
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"input length and `max_tokens` exceed context limit: 188240 + 21333 > 200000, decrease input length or `max_tokens` and try again"}}"#,
                (Some(188240), 200000),
            ),
            ("Request exceeded the model's context window of 65,536 tokens", (None, 65536)),
        ] {
            assert_eq!(overflow(message), Some(expected), "{message}");
        }
        for message in [
            // Ollama states no limit
            r#"{"error":"prompt too long; exceeded max context length by 1234 tokens"}"#,
            "Request too large on tokens per minute (TPM): Limit 8000, Requested 9500",
            "429: retries exceeded, limit 10000",
            "context window is 32000",
            "maximum context length is unknown, code 500",
            "max_tokens exceeds 4096",
            "prompt too long",
            // a size too small to be one
            "maximum context length is 1,024 tokens, requested 2000",
        ] {
            assert_eq!(overflow(message), None, "{message}");
        }
    }

    #[test]
    fn a_size_with_the_overflow_code_is_told_from_one_in_a_sentence() {
        let coded = r#"{"error":{"message":"request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it","type":"exceed_context_size_error","code":400,"n_ctx":8192}}"#;
        assert_eq!(overflow_said(coded), Some((Some(9000), 8192, true)));
        let plain = r#"{"error":{"message":"This model's maximum context length is 8192 tokens.","type":"invalid_request_error"}}"#;
        assert_eq!(overflow_said(plain), Some((None, 8192, false)));
    }

    #[test]
    fn text_a_mind_can_plant_teaches_nothing() {
        for message in [
            r#"{"error":{"message":"Invalid value: 'exceeds context window of 1024'","type":"invalid_request_error"}}"#,
            r#"{"error":{"message":"Invalid value: 'exceeds context window of 8192'","type":"invalid_request_error"}}"#,
            r#"{"error":{"message":"Bad request: your text 'This model's maximum context length is 8192 tokens' is not allowed"}}"#,
            r#"{"error":{"message":"unknown parameter: 'request exceeded the model's context window of 8192 tokens'"}}"#,
            "Invalid value: 'prompt is too long: 9000 tokens > 8192 maximum'",
        ] {
            assert_eq!(overflow(message), None, "{message}");
        }
    }

    #[test]
    fn the_last_thing_the_person_wrote_stays_whole_after_a_continue() {
        let ask = format!("Please review all of this: {}", "detail ".repeat(200));
        let mut body = json!({"messages":[
            {"role":"user","content":"first fact"},
            {"role":"assistant","content":"x".repeat(4000)},
            {"role":"user","content":ask.clone()},
            {"role":"assistant","content":"y".repeat(4000)},
            {"role":"user","content":"Continue exactly where you left off"}
        ]});
        assert!(shorten(&mut body, 1));
        let kept = body["messages"].as_array().unwrap();
        assert_eq!(kept[kept.len() - 3]["content"], ask.as_str(), "the person's request is whole");
        assert_eq!(kept[kept.len() - 2]["content"], "y".repeat(4000), "so is the answer it is the request for");
        assert_eq!(kept.last().unwrap()["content"], "Continue exactly where you left off");
        assert!(kept[1]["content"].as_str().unwrap().len() < 400, "an older exchange is still shortened");
    }

    #[test]
    fn preserve_boundaries_and_whole_tool_exchanges() {
        let mut body = json!({"messages":[
            {"role":"system","content":"system"},
            {"role":"user","content":"first fact"},
            {"role":"assistant","content":"長い".repeat(2000)},
            {"role":"developer","content":"keep this"},
            {"role":"user","content":"old"},
            {"role":"assistant","tool_calls":[{"id":"old-id"}]},
            {"role":"tool","tool_call_id":"old-id","content":"long".repeat(2000)},
            {"role":"assistant","content":"done"},
            {"role":"user","content":"now"}
        ]});
        let original = body.clone();
        assert!(shorten(&mut body, 1));
        let kept = body["messages"].as_array().unwrap();
        assert!(kept.starts_with(&original["messages"].as_array().unwrap()[..4]));
        assert_eq!(kept.last().unwrap()["content"], "now");
        assert!(!body.to_string().contains("old-id"));
        let mut no_history = json!({"messages":[{"role":"user","content":"unchanged".repeat(500)}]});
        assert!(!shorten(&mut no_history, 1));
    }
}
