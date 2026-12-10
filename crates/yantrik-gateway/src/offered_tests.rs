//! A free tier whose catalogued limit cannot carry a conversation is not a way on when a day is
//! spent (#1588): OVHcloud's keyless tier is one request a year, so the card must not offer it.

use std::sync::Arc;

use serde_json::json;
use yantrik_ml::provider::pool::tiers;

use crate::fit::Room;
use crate::budget::Daily;
use crate::move_tests::rig_ovh;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{Accounts, ModelInfo};
use crate::tokens::Grant;

/// The rig's accounts, each standing for the real tier of its name, offered by the one rule.
struct Real(Arc<dyn Accounts>);

impl Accounts for Real {
    fn models(&self) -> Vec<ModelInfo> {
        self.0.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        self.0.target(account, model)
    }
    fn private_mode(&self) -> bool {
        self.0.private_mode()
    }
    fn room(&self, account: &str, model: &str) -> Room {
        self.0.room(account, model)
    }
    fn daily(&self, account: &str, model: &str) -> Daily {
        self.0.daily(account, model)
    }
    fn auto_switch(&self, harness: &str) -> bool {
        self.0.auto_switch(harness)
    }
    fn asks_the_person(&self) -> bool {
        self.0.asks_the_person()
    }
    fn offered(&self, account: &str) -> bool {
        let tier = match account {
            "typed" => "ovh",
            "elsewhere" => "kilo",
            _ => "groq",
        };
        tiers::tier(tier).is_some_and(|t| t.is_usable())
    }
}

#[test]
fn ovh_is_not_offered_on_the_spent_card_and_the_other_tiers_still_are() {
    let mut r = rig_ovh(Sharing::Share, true, true, Some(false));
    let grant = Grant { harness: "pi".into(), private_context: false };
    let from = r.g.accounts.target("cloud", "gpt-oss-120b").unwrap();
    let body = json!({"model": crate::move_tests::GROQ, "messages": [{"role": "user", "content": "hi"}]});
    let ids = |r: &crate::fall_tests::Rig| -> Vec<String> { r.g.spent_options(&grant, &from, 1, &body, None).into_iter().map(|o| o.id).collect() };
    assert!(ids(&r).contains(&"typed/ovh-m".to_string()), "a plain typed account is offered: {:?}", ids(&r));
    r.g.accounts = Arc::new(Real(r.g.accounts.clone()));
    let offered = ids(&r);
    assert!(!offered.contains(&"typed/ovh-m".to_string()), "OVHcloud is one request a year: {offered:?}");
    assert!(offered.contains(&crate::move_tests::KILO.to_string()), "{offered:?}");
}
