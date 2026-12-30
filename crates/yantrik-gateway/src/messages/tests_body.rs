//! What `body::rewrite` leaves for a native account: the person's pick as an effort, which [`super::effort`] puts in the model's own words.

use serde_json::json;
use yantrik_ml::model_caps::Reasoning;

use crate::body::rewrite;
use crate::policy::{Sharing, Target};

fn target(base_url: &str) -> Target {
    Target { way: crate::messages::Way::Messages,
        account: "claude".into(), model: "claude-sonnet-5-6".into(), base_url: base_url.into(), key: None, efforts: Reasoning::AnthropicBudget.efforts(), reasoning: Reasoning::AnthropicBudget,
        local: false, forwards: false, unasked: false, sharing: Sharing::Share, provider: "Claude".into(), tight: false,
    }
}

#[test]
fn an_account_at_anthropics_host_keeps_the_effort_and_gets_no_budget() {
    let mut b = json!({"model": "claude/claude-sonnet-5-6", "effort": "high", "messages": []});
    let applied = rewrite(&mut b, &target("https://api.anthropic.com/v1")).unwrap();
    assert_eq!(applied.map(|e| e.as_str()), Some("high"));
    assert_eq!(b["effort"], "high");
    assert!(b.get("thinking").is_none(), "{b}");
    assert!(b.get("max_tokens").is_none(), "no budget, so no raised answer length");
}

#[test]
fn an_account_at_another_address_is_rewritten_as_before() {
    let mut b = json!({"model": "claude/claude-sonnet-5-6", "effort": "high", "messages": []});
    rewrite(&mut b, &target("https://api.anthropic.example/v1")).unwrap();
    assert_eq!(b["thinking"], json!({"type": "enabled", "budget_tokens": 16384}));
    assert!(b.get("effort").is_none());
    assert_eq!(b["max_tokens"], 16384 + 4096);
}
