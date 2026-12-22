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

fn overflow(text: &str) -> Option<(Option<u64>, u64)> {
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
    if !overflow_code
        && ![
            "exceed",
            "too long",
            "too large",
            "maximum context",
            "max context",
            "context length limit",
            "reduce the length",
        ]
        .iter()
        .any(|s| message.contains(s))
    {
        return None;
    }
    let limit = field("n_ctx")
        .or_else(|| field("max_context_length"))
        .or_else(|| field("context_window"))
        .or_else(|| {
            after(
                &message,
                &[
                    "available context size",
                    "maximum context length is",
                    "maximum context length of",
                    "maximum context length",
                    "max context length is",
                    "context window of",
                    "context window is",
                    "context window",
                    "context limit of",
                    "context limit",
                    "context length limit",
                    "context size of",
                    "context size is",
                    "max model len",
                    "n_ctx",
                    "maximum number of tokens is",
                    "maximum prompt length is",
                    "maximum input length is",
                ],
            )
        })
        .or_else(|| number(message.split_once("tokens >")?.1))
        .or_else(|| overflow_code.then(|| field("context_length")).flatten())?;
    let count = field("n_prompt_tokens").or_else(|| field("requested_tokens")).or_else(|| {
        after(
            &message,
            &[
                "request (",
                "requested",
                "resulted in",
                "your messages contain",
                "input tokens",
                "n_prompt_tokens",
            ],
        )
    });
    (1024..=16_777_216).contains(&limit).then_some((count, limit))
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
        if let Some((count, limit)) = overflow(&String::from_utf8_lossy(&prefix)) {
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
        let complete = last["role"] == "assistant"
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
            ("maximum context length is 8,192 tokens, requested 9100", 8192),
            ("prompt is too long: 204813 tokens > 200000 maximum", 200000),
            (
                r#"{"error":{"type":"exceed_context_size_error","code":400,"n_ctx":32768,"n_prompt_tokens":33000}}"#,
                32768,
            ),
            ("Request exceeded the model's context window of 65,536 tokens", 65536),
        ] {
            assert_eq!(overflow(message).unwrap().1, expected);
        }
        for message in [
            "Request too large on tokens per minute (TPM): Limit 8000, Requested 9500",
            "429: retries exceeded, limit 10000",
            "context window is 32000",
            "maximum context length is unknown, code 500",
            "max_tokens exceeds 4096",
            "prompt too long",
        ] {
            assert_eq!(overflow(message), None);
        }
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
