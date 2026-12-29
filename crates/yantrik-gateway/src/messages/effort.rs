//! The person's pick (easy, medium, hard …) in the model's own words. Documentation: build-with-claude/effort, thinking/adaptive,
//! extended-thinking (platform.claude.com/docs, read 29 Dec 2026).
//!
//! The models since Claude 4.6 think adaptively and take `output_config.effort`; `thinking` is then left out (on the newest, `disabled`
//! is a 400 and thinking is on by default). The earlier ones (Haiku 4.5, Opus 4.5 …) take a token budget, and nothing for easy.

use serde_json::{json, Value};
use yantrik_ml::model_caps::effort::anthropic_budget;
use yantrik_ml::model_caps::Effort;

/// Whether the model takes `output_config.effort` with adaptive thinking.
pub(crate) fn adaptive(model: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    let Some(rest) = m.strip_prefix("claude-") else { return false };
    // `claude-sonnet-5-6`, `claude-opus-4-8-20260101`, `claude-haiku-4-5-20251001`.
    let mut parts = rest.split('-');
    let (Some(family), Some(major)) = (parts.next(), parts.next().and_then(|p| p.parse::<u32>().ok())) else { return false };
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok()).filter(|n| *n < 100).unwrap_or(0);
    match (family, major) {
        ("fable" | "mythos", _) => true,
        (_, major) if major >= 5 => true,
        ("opus" | "sonnet", 4) => minor >= 6,
        _ => false,
    }
}

/// How a model is told not to think, when it may be: by leaving the field out (it is off unless asked), by `disabled` (it thinks unless
/// told), or not at all (the newest models always think; `disabled` is a 400). Documentation: thinking/reference/configuration, "Thinking
/// types by model".
enum Off {
    Absent,
    Disabled,
    Never,
}

fn off(model: &str) -> Off {
    let m = model.trim().to_ascii_lowercase();
    let rest = m.strip_prefix("claude-").unwrap_or(&m);
    let mut parts = rest.split('-');
    let family = parts.next().unwrap_or_default();
    let major = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok()).filter(|n| *n < 100).unwrap_or(0);
    match (family, major, minor) {
        _ if !adaptive(model) => Off::Absent,
        (_, 4, _) => Off::Absent,
        ("haiku", 5, 5) | ("opus" | "sonnet", 5, 0) => Off::Disabled,
        _ => Off::Never,
    }
}

/// The least room (`max_tokens`) a call must leave for the model to think at all (a budget is at least 1,024).
const THINKING_ROOM: u64 = 1024;

/// `xhigh` is not offered on the 4.6 models: their highest is `max`.
fn word(model: &str, effort: Effort) -> &'static str {
    match effort {
        Effort::Easy => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::XHigh if model.to_ascii_lowercase().contains("-4-6") => "max",
        Effort::XHigh => "xhigh",
    }
}

/// What to put in the body for `effort`: the fields to set, and the least `max_tokens` they need (thinking counts in `max_tokens`:
/// the budget and room for the answer, as the old way, `body.rs`, has it). `named` is the room the caller left.
///
/// Opus 4.6 to 4.8 and Sonnet 4.6 are sent no thinking (round 3: they do not think unasked, and their kept blocks cannot be bound). A
/// call that leaves less than 1,024 tokens (the companion's, 16 to 512) is not given thinking by a model that may be off: the field
/// is left out where that means off, and is `disabled` where the model thinks unless told. The models since 5.5 that cannot be off
/// are always sent `thinking: adaptive`, `display: summarized`, which brings the thinking, and Claude's short notes between tool calls,
/// as the other accounts show them (their default is `omitted`).
pub(crate) fn apply(body: &mut Value, model: &str, effort: Option<Effort>, named: Option<u64>) -> Option<u64> {
    let tight = named.is_some_and(|n| n < THINKING_ROOM);
    if adaptive(model) {
        match off(model) {
            Off::Absent => {
                if let Some(e) = effort {
                    body["output_config"] = json!({ "effort": word(model, e) });
                }
                return None;
            }
            Off::Disabled if tight => {
                body["thinking"] = json!({ "type": "disabled" });
                return None;
            }
            _ => {}
        }
        body["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
        let effort = effort?;
        body["output_config"] = json!({ "effort": word(model, effort) });
        return (effort != Effort::Easy).then(|| anthropic_budget(effort) as u64 + 4096);
    }
    let effort = effort.filter(|e| *e != Effort::Easy).filter(|_| !tight)?;
    let budget = anthropic_budget(effort);
    body["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
    Some(budget as u64 + 4096)
}

/// The answer's room when the caller named none: more where the model is asked to think hard.
pub(crate) fn default_max_tokens(effort: Option<Effort>) -> u64 {
    match effort {
        Some(Effort::High | Effort::XHigh) => 32_000,
        _ => 16_384,
    }
}
