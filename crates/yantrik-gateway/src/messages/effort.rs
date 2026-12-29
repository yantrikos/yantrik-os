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
/// the budget and room for the answer, as the old way, `body.rs`, has it).
///
/// The models since 4.6 are always sent `thinking: adaptive`: Opus 4.6 to 4.8 and Sonnet 4.6 do not think without the field, and
/// on the others it is the same as leaving it out. `display: summarized` brings the thinking, and Claude's short notes between tool
/// calls, as the other accounts show them (the 5.x models' default is `omitted`).
pub(crate) fn apply(body: &mut Value, model: &str, effort: Option<Effort>) -> Option<u64> {
    if adaptive(model) {
        body["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
        let effort = effort?;
        body["output_config"] = json!({ "effort": word(model, effort) });
        return (effort != Effort::Easy).then(|| anthropic_budget(effort) as u64 + 4096);
    }
    let effort = effort.filter(|e| *e != Effort::Easy)?;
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
