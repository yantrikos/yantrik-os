//! The OpenAI-shaped body as a Messages API body. Only what the API takes is named: the rest of what a mind sent is not forwarded
//! (`stop`, `user`, `metadata` never from us; sampling as `body.rs` has already decided for this provider).

use serde_json::{json, Value};
use yantrik_ml::model_caps::Effort;

use super::{binding, cache, content, effort, tools, Ctx};

pub(crate) struct Built {
    pub body: Value,
    pub stream: bool,
    /// The thinking-binding controls (field, beta header, kept blocks) are in this request.
    pub bound: bool,
}

/// What a send is allowed: the controls, or the call without them and without the kept blocks (an account that refused them).
#[derive(Clone, Copy)]
pub(crate) struct Plan {
    pub bind: bool,
}

#[cfg(test)]
pub(crate) fn translate(openai: &Value, ctx: &Ctx) -> Built {
    translate_with(openai, ctx, Plan { bind: true })
}

fn asked_effort(openai: &Value) -> Option<Effort> {
    ["effort", "reasoning_effort"].iter().find_map(|k| openai[*k].as_str().and_then(Effort::parse))
}

pub(crate) fn translate_with(openai: &Value, ctx: &Ctx, plan: Plan) -> Built {
    let stream = openai["stream"].as_bool() == Some(true);
    let model = openai["model"].as_str().unwrap_or_default();
    let asked = asked_effort(openai);
    let named = ["max_tokens", "max_completion_tokens"].iter().find_map(|k| openai[*k].as_u64()).filter(|n| *n > 0);

    let mut body = json!({ "model": model });
    // What thinking the call gets is decided first: what is sent for the rest (kept blocks, a forced tool) follows from it.
    let least = effort::apply(&mut body, model, asked, named);
    let thinks = matches!(body["thinking"]["type"].as_str(), Some("adaptive" | "enabled"));
    let (system, messages) = content::convert(openai["messages"].as_array().map(Vec::as_slice).unwrap_or_default(), ctx, plan.bind && thinks);
    if stream {
        body["stream"] = json!(true);
    }
    if !system.is_empty() {
        body["system"] = json!(system);
    }
    body["messages"] = json!(messages);
    let tools = tools::convert(&openai["tools"]);
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        if let Some(choice) = tools::choice(openai, model, body["thinking"]["type"] == "enabled") {
            body["tool_choice"] = choice;
        }
    }
    let max = named.unwrap_or_else(|| effort::default_max_tokens(asked));
    body["max_tokens"] = json!(max.max(least.unwrap_or(0)));
    // No sampling field is ever sent: the newest models answer a 400 to `temperature`, `top_p` and `top_k` with thinking on.
    let bound = plan.bind && body["thinking"]["type"] == "adaptive";
    if bound {
        binding::ask(&mut body);
    }
    cache::mark(&mut body);
    Built { body, stream, bound }
}
