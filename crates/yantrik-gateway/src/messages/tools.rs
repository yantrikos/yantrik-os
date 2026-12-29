//! Tools and the choice among them. Only our own functions are ever sent: a tool of Anthropic's own (`web_search_…`, `web_fetch_…`,
//! `code_execution_…`) is never forwarded for a mind (#2121: a mind never searches through an account by itself).

use serde_json::{json, Value};

/// The functions among `tools` as `name, description, input_schema`.
pub(crate) fn convert(tools: &Value) -> Vec<Value> {
    tools
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"].as_str() == Some("function"))
        .filter_map(|t| {
            let f = &t["function"];
            let name = f["name"].as_str().filter(|n| !n.is_empty())?;
            let mut tool = json!({ "name": name });
            if let Some(d) = f["description"].as_str().filter(|d| !d.is_empty()) {
                tool["description"] = json!(d);
            }
            tool["input_schema"] = if f["parameters"].is_object() { f["parameters"].clone() } else { json!({ "type": "object" }) };
            Some(tool)
        })
        .collect()
}

/// `tool_choice` and `parallel_tool_calls`, when there are tools.
pub(crate) fn choice(body: &Value) -> Option<Value> {
    let mut choice = match &body["tool_choice"] {
        Value::String(s) if s == "none" => json!({ "type": "none" }),
        Value::String(s) if s == "required" => json!({ "type": "any" }),
        Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("function") => match o.get("function").and_then(|f| f["name"].as_str()) {
            Some(name) => json!({ "type": "tool", "name": name }),
            None => json!({ "type": "auto" }),
        },
        Value::String(s) if s == "auto" => json!({ "type": "auto" }),
        _ if body["parallel_tool_calls"] == json!(false) => json!({ "type": "auto" }),
        _ => return None,
    };
    if body["parallel_tool_calls"] == json!(false) && choice["type"] != "none" {
        choice["disable_parallel_tool_use"] = json!(true);
    }
    Some(choice)
}
