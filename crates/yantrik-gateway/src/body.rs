//! The request as the account receives it: the upstream model in place of `<account>/<model>`,
//! the effort in the provider's own words, and usage asked for so the log can count tokens.

use serde_json::{json, Map, Value};
use yantrik_ml::model_caps::{effort_params, Effort, Reasoning};

use crate::policy::{Refusal, Target};

/// The effort a request asked for: the gateway's own `effort`, or OpenAI's `reasoning_effort` in
/// any of its words. Both are taken out: the provider is sent its own knob, or nothing.
pub fn take_effort(body: &mut Map<String, Value>) -> Option<Effort> {
    let ours = body.remove("effort");
    let openai = body.remove("reasoning_effort");
    ours.or(openai).and_then(|v| v.as_str().and_then(Effort::parse))
}

/// The highest level the model is offered at that is not above `asked`, when its levels are known.
pub fn clamp(asked: Effort, offered: &[Effort]) -> Effort {
    if offered.is_empty() || offered.contains(&asked) {
        return asked;
    }
    offered.iter().copied().filter(|e| *e <= asked).max().or_else(|| offered.iter().copied().min()).unwrap_or(asked)
}

/// Apply caller limits to the resolved protocol. Both the original route
/// and a fallback enter here with the original request, before effort is set.
fn caller_limits(map: &mut Map<String, Value>, target: &Target) -> (bool, Option<u64>) {
    let llama = target.local && target.provider_type == "llamacpp";
    let template = target.reasoning == Reasoning::ChatTemplateThinking;
    let budget = map.remove("thinking_budget_tokens").and_then(|v| v.as_u64());
    let switch = map.get("chat_template_kwargs").and_then(|kw| kw.get("enable_thinking")).and_then(Value::as_bool);
    let off = switch == Some(false) || (target.reasoning == Reasoning::AnthropicBudget && budget.is_some_and(|n| n < 1024));
    if !template || !target.local {
        remove_switch(map);
        if let (Reasoning::OllamaThink { levels: false }, Some(enable)) = (target.reasoning, switch) {
            map.insert("think".into(), json!(enable));
        }
    }
    if llama && !off {
        if let Some(tokens) = budget {
            map.insert("thinking_budget_tokens".into(), json!(tokens));
        }
    }
    if !llama && target.provider_type != "deepseek" {
        if let Some(Value::Array(messages)) = map.get_mut("messages") {
            for message in messages.iter_mut().filter_map(Value::as_object_mut) {
                message.remove("reasoning_content");
            }
        }
    }
    (off, budget)
}

/// Rewrite a chat-completions body for `target`. Returns the effort applied, for the log.
pub fn rewrite(body: &mut Value, target: &Target) -> Result<Option<Effort>, Refusal> {
    let map = body.as_object_mut().ok_or_else(|| Refusal::new(400, "bad_request", "The request body must be a JSON object."))?;
    map.insert("model".into(), Value::String(target.model.clone()));
    let (off, limit) = caller_limits(map, target);
    let asked = take_effort(map).map(|e| match target.reasoning {
        Reasoning::OllamaThink { .. } | Reasoning::ChatTemplateThinking | Reasoning::AnthropicBudget if off => Effort::Easy,
        _ => e,
    });
    // Thinking never takes the whole output budget: some of it is kept for the answer (#1519).
    let budget = crate::thinking::budget_of(map);
    // A provider whose mapping raises `max_tokens` to hold the thinking (Anthropic's budget) already
    // keeps the answer's room; only the others have effort lowered to what the budget can hold.
    let applied = asked.map(|e| {
        let e = if off && e == Effort::Easy { e } else { clamp(e, &target.efforts) };
        let fitted = if effort_params(target.reasoning, e).min_max_tokens.is_some() { e } else { crate::thinking::fit_effort(e, budget) };
        if fitted != e {
            tracing::info!(account = %target.account, asked = e.as_str(), now = fitted.as_str(), max_tokens = ?budget, "thinking lowered so the answer keeps half of the output budget");
        }
        fitted
    });
    if let Some(effort) = applied {
        let mut p = effort_params(target.reasoning, effort);
        // A cap may reduce an enabled Anthropic budget. It must never
        // turn thinking on, raise the chosen effort or crowd out the answer.
        if target.reasoning == Reasoning::AnthropicBudget {
            if let (Some(cap), Some(thinking)) = (limit, p.set.get_mut("thinking")) {
                if thinking["budget_tokens"].as_u64().is_some_and(|n| n > cap) {
                    thinking["budget_tokens"] = json!(cap);
                    p.min_max_tokens = Some(cap as u32 + 4096);
                }
            }
        }
        if off && !target.local && target.reasoning == Reasoning::ChatTemplateThinking {
            p.set.remove("chat_template_kwargs");
        }
        for (k, v) in p.set {
            // A caller's own chat_template_kwargs keeps its other keys: only the switch is set.
            match (map.get_mut(&k), v) {
                (Some(Value::Object(theirs)), Value::Object(ours)) => theirs.extend(ours),
                (_, v) => {
                    map.insert(k, v);
                }
            }
        }
        if let Some(least) = p.min_max_tokens {
            for field in ["max_tokens", "max_completion_tokens"] {
                if let Some(n) = map.get(field).and_then(Value::as_u64) {
                    if n < least as u64 {
                        map.insert(field.into(), json!(least));
                    }
                }
            }
            if !map.contains_key("max_tokens") && !map.contains_key("max_completion_tokens") {
                map.insert("max_tokens".into(), json!(least));
            }
        }
    }
    if map.get("stream").and_then(Value::as_bool) == Some(true) && !map.contains_key("stream_options") {
        map.insert("stream_options".into(), json!({ "include_usage": true }));
    }
    // A model with no knob was sent none, and the log says so.
    Ok(if target.reasoning == yantrik_ml::model_caps::Reasoning::None { None } else { applied })
}

/// Anthropic's rule while extended thinking is on: `temperature` only at 1, `top_p` only at 0.95
/// or above, and no `top_k`. The gateway is what turns thinking on (the effort mapping above), so it
/// is the gateway that makes the rest of the body fit: a caller that never asked for thinking cannot
/// know its sampling has become invalid. On 542 every Mind turn on Claude Sonnet 5.5 was refused with
/// "`top_p` must be greater than or equal to 0.95 or unset when thinking is enabled or in adaptive
/// mode" (16 Oct 2026). That is a range error, which `refused_params` rightly does not act on, so
/// it is fixed here, from the rule, before the first send. Nothing changes when thinking is off.
pub fn fit_sampling_to_thinking(map: &mut Map<String, Value>) -> Vec<&'static str> {
    let on = match map.get("thinking") {
        Some(Value::Object(t)) => !matches!(t.get("type").and_then(Value::as_str), Some("disabled")),
        _ => false,
    };
    let mut dropped = Vec::new();
    if !on {
        return dropped;
    }
    if map.get("temperature").is_some_and(|v| v.as_f64() != Some(1.0)) {
        map.remove("temperature");
        dropped.push("temperature");
    }
    if map.get("top_p").is_some_and(|v| v.as_f64().is_none_or(|p| p < 0.95)) {
        map.remove("top_p");
        dropped.push("top_p");
    }
    if map.remove("top_k").is_some() {
        dropped.push("top_k");
    }
    dropped
}

/// Take the gateway's own template switch back out of a body, leaving the rest of a caller's
/// `chat_template_kwargs` as it was: for a server that answered 400 to it.
pub fn drop_template_switch(body: &mut Value) {
    let Some(map) = body.as_object_mut() else { return };
    remove_switch(map);
}

fn remove_switch(map: &mut Map<String, Value>) {
    let empty = match map.get_mut("chat_template_kwargs") {
        Some(Value::Object(kw)) => {
            kw.remove("enable_thinking");
            kw.is_empty()
        }
        _ => false,
    };
    if empty {
        map.remove("chat_template_kwargs");
    }
}

/// Sampling parameters a provider may refuse outright for a model ("`temperature` is deprecated for
/// this model"). Every harness sends them, so the gateway takes them out rather than each harness
/// learning which model refuses which. Which ones may go is decided in one place, for the gateway
/// and the companion's own clients alike: [`yantrik_ml::refusal::SAMPLING_PARAMETERS`].
pub use yantrik_ml::refusal::SAMPLING_PARAMETERS as DROPPABLE;

/// The parameters of [`DROPPABLE`] that `sent` carries and an upstream's 400 body says the model
/// refuses: the one matcher, shared with the companion's clients (sentence by sentence, deprecated
/// or unsupported only, never a range error or a pair conflict, and not when the message may echo
/// another key of the caller's).
pub use yantrik_ml::refusal::refused_params;

/// The parameters the gateway knows the target refuses before anything is sent: on an Anthropic
/// account, all of them. Current Claude models refuse a non-default `temperature`, `top_p` and
/// `top_k`, and from API version 2026-10-21 every model does, so the model's own defaults are the
/// only behaviour there. [`Reasoning::AnthropicBudget`] is the knob only an `anthropic` account is
/// given (`model_caps::reasoning_for`), so it names that provider type; the same model through a
/// router keeps whatever the router accepts, and any other model is left to the 400,
/// [`refused_params`] and what the gateway has learned and kept for it.
pub fn known_refused(target: &Target) -> &'static [&'static str] {
    if target.reasoning == yantrik_ml::model_caps::Reasoning::AnthropicBudget {
        &DROPPABLE
    } else {
        &[]
    }
}

/// Take these parameters out of a body. Returns the ones that were there.
pub fn drop_params(body: &mut Value, params: &[&'static str]) -> Vec<&'static str> {
    let Some(map) = body.as_object_mut() else { return Vec::new() };
    params.iter().copied().filter(|p| map.remove(*p).is_some()).collect()
}

#[cfg(test)]
mod thinking_sampling_tests {
    use super::fit_sampling_to_thinking;
    use serde_json::{json, Value};

    fn fit(v: Value) -> (Value, Vec<&'static str>) {
        let mut v = v;
        let d = fit_sampling_to_thinking(v.as_object_mut().unwrap());
        (v, d)
    }

    #[test]
    fn with_thinking_on_a_low_top_p_a_temperature_and_top_k_are_taken_out() {
        let (b, d) = fit(json!({"model": "m", "thinking": {"type": "enabled", "budget_tokens": 1024},
                                 "temperature": 0.7, "top_p": 0.9, "top_k": 40}));
        assert_eq!(d, vec!["temperature", "top_p", "top_k"]);
        assert!(b.get("temperature").is_none() && b.get("top_p").is_none() && b.get("top_k").is_none());
        assert_eq!(b["thinking"]["budget_tokens"], 1024, "the thinking itself is untouched");
    }

    #[test]
    fn values_the_rule_allows_stay() {
        let (b, d) = fit(json!({"thinking": {"type": "adaptive"}, "temperature": 1.0, "top_p": 0.95}));
        assert!(d.is_empty());
        assert_eq!((b["temperature"].as_f64(), b["top_p"].as_f64()), (Some(1.0), Some(0.95)));
    }

    #[test]
    fn with_thinking_off_or_absent_nothing_changes() {
        for body in [json!({"temperature": 0.2, "top_p": 0.5, "top_k": 3}),
                     json!({"thinking": {"type": "disabled"}, "temperature": 0.2, "top_p": 0.5, "top_k": 3})] {
            let (b, d) = fit(body.clone());
            assert!(d.is_empty());
            assert_eq!(b, body);
        }
    }

    #[test]
    fn a_top_p_that_is_not_a_number_is_taken_out_under_thinking() {
        let (_, d) = fit(json!({"thinking": {"type": "enabled"}, "top_p": "0.9"}));
        assert_eq!(d, vec!["top_p"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ml::model_caps::Reasoning;

    fn target(reasoning: Reasoning) -> Target {
        Target {
            account: "a".into(),
            model: "up-model".into(),
            base_url: "https://x/v1".into(),
            key: None,
            efforts: reasoning.efforts(),
            reasoning,
            local: false,
            sharing: crate::policy::Sharing::Off,
            provider_type: "custom".into(),
            provider: "A".into(),
            tight: false,
        }
    }

    #[test]
    fn caller_hints_follow_the_resolved_target() {
        let input = json!({"thinking_budget_tokens": 1500, "chat_template_kwargs": {"enable_thinking": false},
            "messages": [{"role":"assistant","reasoning_content":"private","content":"answer"}], "effort":"high"});
        for (kind, reasoning) in [
            ("openai", Reasoning::OpenAiEffort),
            ("anthropic", Reasoning::AnthropicBudget),
            ("deepseek", Reasoning::None),
            ("ollama", Reasoning::OllamaThink { levels: false }),
            ("ollama", Reasoning::OllamaThink { levels: true }),
            ("custom", Reasoning::None),
        ] {
            let mut b = input.clone();
            let dest = Target { provider_type: kind.into(), ..target(reasoning) };
            rewrite(&mut b, &dest).unwrap();
            assert!(b.get("thinking_budget_tokens").is_none() && b.get("chat_template_kwargs").is_none(), "{kind}");
            assert_eq!(b["messages"][0].get("reasoning_content").is_some(), kind == "deepseek");
            assert_eq!(b["messages"][0]["content"], "answer");
            assert!(b.get("thinking").is_none());
            if let Reasoning::OllamaThink { levels } = reasoning {
                assert_eq!(b["think"], if levels { json!("low") } else { json!(false) });
            }
        }
    }

    #[test]
    fn llama_budget_stays_home_and_explicit_off_wins_over_effort() {
        let dest = Target { provider_type: "llamacpp".into(), local: true, ..target(Reasoning::ChatTemplateThinking) };
        let mut b = json!({"thinking_budget_tokens":3000, "messages":[{"reasoning_content":"kept"}]});
        let mut away = b.clone();
        rewrite(&mut b, &dest).unwrap();
        assert_eq!(b["thinking_budget_tokens"], 3000);
        assert_eq!(b["messages"][0]["reasoning_content"], "kept");
        b["effort"] = json!("high");
        b["chat_template_kwargs"] = json!({"enable_thinking":false,"keep":1});
        rewrite(&mut b, &dest).unwrap();
        assert_eq!(b["chat_template_kwargs"], json!({"enable_thinking":false,"keep":1}));
        assert!(b.get("thinking_budget_tokens").is_none());
        rewrite(&mut away, &Target { local:false, ..dest }).unwrap();
        assert!(away.get("thinking_budget_tokens").is_none());
        assert!(away["messages"][0].get("reasoning_content").is_none());
    }

    #[test]
    fn a_cap_can_only_reduce_an_anthropic_budget() {
        let dest = target(Reasoning::AnthropicBudget);
        for (cap, expected) in [(1500, Some(1500)), (500, None), (100000, Some(16384))] {
            let mut b = json!({"effort":"high", "thinking_budget_tokens":cap});
            rewrite(&mut b, &dest).unwrap();
            let applied = b["thinking"]["budget_tokens"].as_u64();
            assert_eq!(applied, expected);
            if let Some(n) = applied {
                assert_eq!(b["max_tokens"], n + 4096);
            }
            assert!(b.get("thinking_budget_tokens").is_none());
        }
    }

    #[test]
    fn the_template_switch_joins_a_callers_own_kwargs_and_comes_back_out_alone() {
        let target = Target {
            account: "home".into(),
            model: "qwen3.5:27b".into(),
            base_url: "https://aig.example/v1".into(),
            key: None,
            efforts: Reasoning::ChatTemplateThinking.efforts(),
            reasoning: Reasoning::ChatTemplateThinking,
            local: false,
            sharing: crate::policy::Sharing::Share,
            provider_type: "custom".into(),
            provider: "Custom".into(),
            tight: false,
        };
        let mut b = json!({"model": "home/qwen3.5:27b", "effort": "easy", "chat_template_kwargs": {"keep": 1}, "messages": []});
        rewrite(&mut b, &target).unwrap();
        assert_eq!(b["chat_template_kwargs"], json!({"keep": 1, "enable_thinking": false}), "merged, not replaced");
        drop_template_switch(&mut b);
        assert_eq!(b["chat_template_kwargs"], json!({"keep": 1}), "only the switch comes out");
        let mut alone = json!({"model": "home/qwen3.5:27b", "effort": "easy", "messages": []});
        rewrite(&mut alone, &target).unwrap();
        drop_template_switch(&mut alone);
        assert!(alone.get("chat_template_kwargs").is_none(), "an object that held only the switch goes: {alone}");
    }

    #[test]
    fn the_upstream_model_replaces_the_gateway_id_and_effort_becomes_the_providers_knob() {
        let mut b = json!({"model": "a/up-model", "effort": "high", "messages": []});
        let applied = rewrite(&mut b, &target(Reasoning::OpenAiEffort)).unwrap();
        assert_eq!(b["model"], "up-model");
        assert_eq!(b["reasoning_effort"], "high");
        assert!(b.get("effort").is_none(), "our own field never goes upstream");
        assert_eq!(applied, Some(Effort::High));
    }

    #[test]
    fn each_provider_gets_its_own_parameter() {
        let mut ollama = json!({"model": "x", "effort": "medium"});
        rewrite(&mut ollama, &target(Reasoning::OllamaThink { levels: true })).unwrap();
        assert_eq!(ollama["think"], "medium");
        assert!(ollama.get("reasoning_effort").is_none());

        let mut claude = json!({"model": "x", "reasoning_effort": "xhigh", "max_tokens": 1000});
        rewrite(&mut claude, &target(Reasoning::AnthropicBudget)).unwrap();
        assert_eq!(claude["thinking"]["budget_tokens"], 32_768);
        assert!(claude["max_tokens"].as_u64().unwrap() > 32_768, "the budget fits under max_tokens");

        let mut none = json!({"model": "x", "effort": "high", "reasoning_effort": "low"});
        let applied = rewrite(&mut none, &target(Reasoning::None)).unwrap();
        assert!(none.get("reasoning_effort").is_none() && none.get("think").is_none() && none.get("thinking").is_none());
        assert_eq!(applied, None, "a model with no knob is sent none and logged with none");
    }

    #[test]
    fn a_level_the_model_does_not_have_becomes_the_nearest_below() {
        assert_eq!(clamp(Effort::XHigh, &[Effort::Easy, Effort::Medium, Effort::High]), Effort::High);
        assert_eq!(clamp(Effort::High, &[Effort::Easy, Effort::Medium]), Effort::Medium);
        assert_eq!(clamp(Effort::Easy, &[Effort::Medium]), Effort::Medium);
        assert_eq!(clamp(Effort::High, &[]), Effort::High);
    }

    #[test]
    fn a_stream_asks_for_usage_so_tokens_can_be_counted() {
        let mut b = json!({"model": "x", "stream": true});
        rewrite(&mut b, &target(Reasoning::None)).unwrap();
        assert_eq!(b["stream_options"]["include_usage"], true);
        let mut kept = json!({"model": "x", "stream": true, "stream_options": {"include_usage": false}});
        rewrite(&mut kept, &target(Reasoning::None)).unwrap();
        assert_eq!(kept["stream_options"]["include_usage"], false, "the harness's own choice stands");
        assert!(rewrite(&mut json!([1]), &target(Reasoning::None)).is_err());
    }

    /// What Anthropic's OpenAI-compatible endpoint answered for claude-sonnet-5-5 (VM 542, 16 Oct 2026).
    const ANTHROPIC_400: &str = r#"{"error":{"code":"invalid_request_error","message":"`temperature` is deprecated for this model."}}"#;

    #[test]
    fn the_providers_refusal_names_the_parameter_to_drop() {
        let cases: &[(&str, &[&str])] = &[
            (ANTHROPIC_400, &["temperature"]),
            (r#"{"error":{"message":"`top_p` is deprecated for this model."}}"#, &["top_p"]),
            (r#"{"error":{"message":"Unsupported parameter: 'temperature' is not supported with this model."}}"#, &["temperature"]),
            (r#"{"error":{"message":"Unsupported value: 'temperature' does not support 0.2 with this model. Only the default (1) value is supported."}}"#, &["temperature"]),
            (r#"{"error":"Unrecognized request argument supplied: top_p"}"#, &["top_p"]),
            (r#"{"message":"temperature and top_p are not supported for this model"}"#, &["temperature", "top_p"]),
            // Allowed, but the value or the pair is wrong: the caller is shown it.
            (r#"{"error":{"message":"temperature: range error, must be at most 1.0"}}"#, &[]),
            (r#"{"error":{"message":"`temperature` and `top_p` cannot both be specified for this model."}}"#, &[]),
            (r#"{"error":{"message":"`temperature` and `top_p` cannot both be specified. `top_p` is deprecated."}}"#, &["top_p"]),
            // Another parameter, or no parameter of ours.
            (r#"{"error":{"message":"`top_k` is deprecated for this model."}}"#, &[]),
            (r#"{"error":{"message":"`temperatures` is not supported"}}"#, &[]),
            (r#"{"error":{"message":"Unrecognized request argument supplied: chat_template_kwargs"}}"#, &[]),
            (r#"{"error":{"message":"context length exceeded"}}"#, &[]),
            ("temperature is deprecated", &[]),
            ("", &[]),
        ];
        let sent = json!({"model": "x", "messages": [], "temperature": 0.7, "top_p": 0.9});
        for (body, want) in cases {
            assert_eq!(refused_params(body.as_bytes(), &sent), *want, "{body}");
        }
    }

    /// The security review's 16 inputs (PR #827), shared with `yantrik_ml::refusal`'s own test:
    /// the gateway and the companion's clients answer each the same.
    #[test]
    fn the_gateway_answers_the_review_table_as_the_companion_does() {
        let table: Vec<(String, Vec<String>)> = serde_json::from_str(include_str!("../../yantrik-ml/src/llm/testdata/refusal_table.json")).unwrap();
        assert_eq!(table.len(), 16);
        let sent = json!({"model": "m", "messages": [], "temperature": 0.7, "top_p": 0.9, "top_k": 40, "frequency_penalty": 0.1});
        for (message, want) in table {
            let body = json!({"error": {"message": message}}).to_string();
            assert_eq!(refused_params(body.as_bytes(), &sent), want, "{message}");
        }
    }

    #[test]
    fn a_refusal_that_may_echo_the_callers_own_key_or_names_what_was_not_sent_drops_nothing() {
        let echoed = |key: &str| json!({"error": {"message": format!("Unrecognized request argument supplied: {key}")}}).to_string();
        for key in ["x temperature", "x. temperature is not supported", "my_temperature"] {
            let sent = json!({"model": "x", "temperature": 0.7, key: 1});
            assert!(refused_params(echoed(key).as_bytes(), &sent).is_empty(), "{key}");
        }
        let without = json!({"model": "x", "messages": []});
        assert!(refused_params(ANTHROPIC_400.as_bytes(), &without).is_empty(), "nothing to drop");
    }

    #[test]
    fn an_anthropic_account_is_sent_no_sampling_whatever_the_model() {
        let on = |reasoning, model: &str| known_refused(&Target { model: model.into(), ..target(reasoning) });
        for model in ["claude-sonnet-5-5", "claude-opus-5-5", "claude-fable-5-1", "claude-opus-4-1", "claude-3-7-sonnet-latest"] {
            assert_eq!(on(Reasoning::AnthropicBudget, model), &DROPPABLE, "{model}");
        }
        // The same model through a router, or an endpoint the person typed, is left to the 400.
        assert!(on(Reasoning::OpenRouter, "anthropic/claude-sonnet-5-5").is_empty());
        assert!(on(Reasoning::None, "claude-sonnet-5-5").is_empty());
    }

    #[test]
    fn dropping_takes_out_only_what_is_there() {
        let mut b = json!({"model": "x", "temperature": 0.7, "messages": []});
        assert_eq!(drop_params(&mut b, &["temperature", "top_p"]), vec!["temperature"]);
        assert_eq!(b, json!({"model": "x", "messages": []}));
        assert!(drop_params(&mut b, &["temperature"]).is_empty());
    }
}
