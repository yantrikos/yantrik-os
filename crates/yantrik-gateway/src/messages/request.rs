//! The OpenAI-shaped body as a Messages API body. Only what the API takes is named: the rest of what a mind sent is not forwarded
//! (`stop`, `user`, `metadata` never from us; sampling as `body.rs` has already decided for this provider).

use serde_json::{json, Value};
use yantrik_ml::model_caps::Effort;

use super::{cache, content, effort, tools, Ctx};

pub(crate) struct Built {
    pub body: Value,
    pub stream: bool,
}

fn asked_effort(openai: &Value) -> Option<Effort> {
    ["effort", "reasoning_effort"].iter().find_map(|k| openai[*k].as_str().and_then(Effort::parse))
}

pub(crate) fn translate(openai: &Value, ctx: &Ctx) -> Built {
    let stream = openai["stream"].as_bool() == Some(true);
    let model = openai["model"].as_str().unwrap_or_default();
    let asked = asked_effort(openai);
    let (system, messages) = content::convert(openai["messages"].as_array().map(Vec::as_slice).unwrap_or_default(), ctx);
    let named = ["max_tokens", "max_completion_tokens"].iter().find_map(|k| openai[*k].as_u64()).filter(|n| *n > 0);

    let mut body = json!({ "model": model });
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
        if let Some(choice) = tools::choice(openai) {
            body["tool_choice"] = choice;
        }
    }
    let least = effort::apply(&mut body, model, asked);
    let max = named.unwrap_or_else(|| effort::default_max_tokens(asked));
    body["max_tokens"] = json!(max.max(least.unwrap_or(0)));
    for k in ["temperature", "top_p"] {
        if openai[k].is_number() {
            body[k] = openai[k].clone();
        }
    }
    cache::mark(&mut body);
    Built { body, stream }
}
