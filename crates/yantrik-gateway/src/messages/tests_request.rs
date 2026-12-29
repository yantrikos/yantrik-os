//! The OpenAI-shaped request as the Messages API wants it.

use serde_json::{json, Value};

use super::request::translate;
use super::stand_in::ctx;
use super::Kept;

fn native(body: Value) -> Value {
    translate(&body, &ctx(&Kept::default())).body
}

fn count_cache_points(v: &Value) -> usize {
    match v {
        Value::Object(m) => m.contains_key("cache_control") as usize + m.values().map(count_cache_points).sum::<usize>(),
        Value::Array(a) => a.iter().map(count_cache_points).sum(),
        _ => 0,
    }
}

#[test]
fn system_and_developer_texts_become_system_blocks_in_order_and_empty_ones_are_left_out() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [
        {"role": "system", "content": "one"}, {"role": "developer", "content": [{"type": "text", "text": "two"}, {"type": "text", "text": ""}]},
        {"role": "system", "content": ""}, {"role": "user", "content": "hi"}, {"role": "system", "content": "late"}]}));
    let texts: Vec<_> = n["system"].as_array().unwrap().iter().map(|b| (b["type"].as_str().unwrap(), b["text"].as_str().unwrap())).collect();
    assert_eq!(texts, vec![("text", "one"), ("text", "two")], "a text that comes later is not moved to the front (round 2)");
    assert_eq!(n["messages"].as_array().unwrap().len(), 1);
    assert!(n["messages"][0]["content"].to_string().contains("late"), "it stays in the chat, in the last message");
}

#[test]
fn several_tool_results_in_a_row_are_one_user_message_and_tool_calls_become_tool_use() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [
        {"role": "user", "content": "weather in two places"},
        {"role": "assistant", "content": "", "tool_calls": [
            {"id": "toolu_a", "type": "function", "function": {"name": "weather", "arguments": "{\"city\":\"Oslo\"}"}},
            {"id": "toolu_b", "type": "function", "function": {"name": "weather", "arguments": "{\"city\":\"Rome\"}"}}]},
        {"role": "tool", "tool_call_id": "toolu_a", "content": "cold"},
        {"role": "tool", "tool_call_id": "toolu_b", "content": "warm"}]}));
    let m = n["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3, "{m:?}");
    assert_eq!(m[1]["role"], "assistant");
    assert_eq!(m[1]["content"].as_array().unwrap().len(), 2, "an empty text is left out, the two calls stay");
    assert_eq!(m[1]["content"][0], json!({"type": "tool_use", "id": "toolu_a", "name": "weather", "input": {"city": "Oslo"}}));
    assert_eq!(m[2]["role"], "user");
    let results = m[2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!((results[0]["type"].as_str(), results[0]["tool_use_id"].as_str(), results[0]["content"].as_str()), (Some("tool_result"), Some("toolu_a"), Some("cold")));
    assert_eq!(results[1]["tool_use_id"], "toolu_b");
}

#[test]
fn arguments_that_cannot_be_read_are_an_empty_object_and_never_a_panic() {
    for bad in ["{\"city\":", "", "[1,2]", "null", "\"text\""] {
        let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"},
            {"role": "assistant", "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "f", "arguments": bad}}]},
            {"role": "tool", "tool_call_id": "t1", "content": "r"}]}));
        assert_eq!(n["messages"][1]["content"][0]["input"], json!({}), "{bad:?}");
    }
}

#[test]
fn a_conversation_that_does_not_begin_with_a_user_message_is_mended() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "assistant", "content": "I said first"}, {"role": "user", "content": "ok"}]}));
    assert_eq!(n["messages"][0]["role"], "user");
    assert_eq!(n["messages"][1]["role"], "assistant");
    assert_eq!(n["messages"][2]["role"], "user");
}

#[test]
fn consecutive_messages_of_one_role_are_one_message_and_empty_messages_are_dropped() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "a"}, {"role": "user", "content": ""}, {"role": "user", "content": "b"}, {"role": "assistant", "content": ""}]}));
    let m = n["messages"].as_array().unwrap();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0]["content"].as_array().unwrap().len(), 2);
}

#[test]
fn a_data_url_image_is_an_image_block_and_an_address_is_a_url_source() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": [
        {"type": "text", "text": "what is this"},
        {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw0KGgo="}},
        {"type": "image_url", "image_url": {"url": "https://example.org/a.jpg"}}]}]}));
    let c = n["messages"][0]["content"].as_array().unwrap();
    assert_eq!(c[1], json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}}));
    assert_eq!(c[2]["source"], json!({"type": "url", "url": "https://example.org/a.jpg"}));
    assert_eq!(c[2]["type"], "image");
}

#[test]
fn tools_become_name_description_input_schema_and_a_tool_of_anthropics_own_is_never_sent() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}], "tools": [
        {"type": "function", "function": {"name": "a", "description": "does a", "parameters": {"type": "object", "properties": {"q": {"type": "string"}}}}},
        {"type": "web_search_20250305", "name": "web_search", "max_uses": 5},
        {"type": "function", "function": {"name": "b"}},
        {"type": "web_fetch_20250910", "name": "web_fetch"}, {"type": "code_execution_20250522", "name": "code_execution"}],
        "web_search_options": {}}));
    let t = n["tools"].as_array().unwrap();
    assert_eq!(t.len(), 2, "{t:?}");
    assert_eq!((t[0]["name"].as_str(), t[0]["description"].as_str()), (Some("a"), Some("does a")));
    assert_eq!(t[0]["input_schema"]["properties"]["q"]["type"], "string");
    assert_eq!(t[1]["input_schema"], json!({"type": "object"}));
    let text = n.to_string();
    for word in ["web_search", "web_fetch", "code_execution", "max_uses"] {
        assert!(!text.contains(word), "{word} is never sent for a mind");
    }
}

#[test]
fn tool_choice_auto_none_required_and_one_function_and_no_parallel_calls() {
    let tool = json!([{"type": "function", "function": {"name": "a", "parameters": {"type": "object"}}}]);
    let with = |choice: Value, parallel: Option<bool>| {
        let mut b = json!({"model": "claude-haiku-4-5-20251001", "messages": [{"role": "user", "content": "x"}], "tools": tool, "tool_choice": choice});
        if let Some(p) = parallel {
            b["parallel_tool_calls"] = json!(p);
        }
        native(b)["tool_choice"].clone()
    };
    assert_eq!(with(json!("auto"), None), json!({"type": "auto"}));
    assert_eq!(with(json!("none"), None), json!({"type": "none"}));
    assert_eq!(with(json!("required"), None), json!({"type": "any"}));
    assert_eq!(with(json!({"type": "function", "function": {"name": "a"}}), None), json!({"type": "tool", "name": "a"}));
    assert_eq!(with(json!("auto"), Some(false)), json!({"type": "auto", "disable_parallel_tool_use": true}));
    assert_eq!(with(json!("required"), Some(false)), json!({"type": "any", "disable_parallel_tool_use": true}));
    // No choice named but parallel calls refused: still said.
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}], "tools": tool, "parallel_tool_calls": false}));
    assert_eq!(n["tool_choice"], json!({"type": "auto", "disable_parallel_tool_use": true}));
    // No tools: no choice.
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}], "tool_choice": "auto"}));
    assert!(n.get("tool_choice").is_none() && n.get("tools").is_none());
}

#[test]
fn max_tokens_is_ours_when_given_else_a_sensible_one_and_never_below_a_budget() {
    let m = |extra: Value| {
        let mut b = json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}]});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        native(b)["max_tokens"].as_u64().unwrap()
    };
    assert_eq!(m(json!({"max_tokens": 1777})), 1777);
    assert_eq!(m(json!({"max_completion_tokens": 1555})), 1555);
    assert!(m(json!({})) >= 8192);
    assert!(m(json!({"effort": "high"})) >= m(json!({})));
}

#[test]
fn what_we_never_send_is_not_sent_and_the_body_names_only_what_the_api_takes() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}], "stop": ["END"], "user": "someone@example.org", "metadata": {"user_id": "u1"},
        "stream_options": {"include_usage": true}, "n": 2, "frequency_penalty": 1, "seed": 4, "logit_bias": {}, "store": true}));
    let text = n.to_string();
    for word in ["stop", "user_id", "someone", "stream_options", "frequency", "seed", "logit_bias", "store", "\"n\""] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    assert!(n.get("metadata").is_none());
    assert!(n.get("stop_sequences").is_none());
}

#[test]
fn the_persons_pick_is_the_models_own_words_adaptive_effort_on_the_new_models_and_a_budget_on_the_old() {
    let on = |model: &str, effort: &str| native(json!({"model": model, "effort": effort, "messages": [{"role": "user", "content": "x"}]}));
    for (word, said) in [("easy", "low"), ("medium", "medium"), ("high", "high"), ("xhigh", "xhigh")] {
        for model in ["claude-sonnet-5-6", "claude-sonnet-5-5", "claude-opus-5-6", "claude-opus-5-5", "claude-haiku-5-5"] {
            let n = on(model, word);
            assert_eq!(n["output_config"]["effort"], said, "{model} {word}");
            assert_eq!(n["thinking"]["type"], "adaptive", "{model}: thinking is never switched off or given a budget there");
            assert!(n["thinking"].get("budget_tokens").is_none());
        }
    }
    // The models that do not take xhigh are given their highest.
    assert_eq!(on("claude-sonnet-4-6", "xhigh")["output_config"]["effort"], "max");
    // The budget models: easy is no thinking, the rest a budget below max_tokens.
    assert!(on("claude-haiku-4-5", "easy").get("thinking").is_none());
    let n = on("claude-haiku-4-5", "high");
    assert_eq!(n["thinking"], json!({"type": "enabled", "budget_tokens": 16384}));
    assert!(n["max_tokens"].as_u64().unwrap() > 16384);
    assert!(n.get("output_config").is_none());
    // Nothing asked: nothing set.
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}]}));
    assert!(n.get("output_config").is_none());
    assert_eq!(n["thinking"]["type"], "adaptive");
}

#[test]
fn cache_points_after_the_last_tool_the_last_system_block_and_the_newest_message_at_most_four() {
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [
        {"role": "system", "content": "s1"}, {"role": "system", "content": "s2"}, {"role": "user", "content": "q"},
        {"role": "assistant", "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "a", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "t1", "content": "r"}],
        "tools": [{"type": "function", "function": {"name": "a"}}, {"type": "function", "function": {"name": "b"}}]}));
    let ephemeral = json!({"type": "ephemeral"});
    let hour = json!({"type": "ephemeral", "ttl": "1h"});
    assert!(n["tools"][0].get("cache_control").is_none());
    assert_eq!(n["tools"][1]["cache_control"], hour);
    assert!(n["system"][0].get("cache_control").is_none());
    assert_eq!(n["system"][1]["cache_control"], hour);
    let last = n["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["content"].as_array().unwrap().last().unwrap()["cache_control"], ephemeral);
    assert_eq!(count_cache_points(&n), 3);
    // Without tools or system the others are not made up.
    let n = native(json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "q"}]}));
    assert_eq!(count_cache_points(&n), 1);
}

#[test]
fn a_cache_point_never_stands_on_a_thinking_block_or_an_empty_text() {
    let mut body = json!({"messages": [{"role": "user", "content": [{"type": "text", "text": "q"}]},
        {"role": "assistant", "content": [{"type": "thinking", "thinking": "hm", "signature": "sig"}, {"type": "text", "text": "  "}]}]});
    super::cache::mark(&mut body);
    let last = body["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap().clone();
    assert!(last.iter().all(|b| b.get("cache_control").is_none()), "{last:?}");
    assert_eq!(count_cache_points(&body), 0, "a message of nothing a point may stand on has none");
}

#[test]
fn the_stream_flag_is_kept_and_is_the_only_stream_field() {
    let b = translate(&json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [{"role": "user", "content": "x"}]}), &ctx(&Kept::default()));
    assert!(b.stream);
    assert_eq!(b.body["stream"], true);
    let b = translate(&json!({"model": "claude-sonnet-5-6", "messages": [{"role": "user", "content": "x"}]}), &ctx(&Kept::default()));
    assert!(!b.stream);
    assert!(b.body.get("stream").is_none());
}
