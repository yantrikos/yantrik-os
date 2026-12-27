//! A model whose provider takes fewer tokens a request than the mind sends first is marked
//! "too small for <mind>" in the Model menu and cannot be picked (#1519).

use super::menu::{model_rows, MindSeen};
use super::tests::{fixture, mind};
use crate::ai_accounts::consent::Consent;

fn hermes(need: u64) -> MindSeen {
    MindSeen { name: "Hermes".into(), request_need: need, ..mind("hermes", true, false) }
}

#[test]
fn groqs_free_models_are_too_small_for_hermes_and_a_gateway_is_not() {
    let (catalogue, accounts) = fixture();
    let rows = model_rows(&hermes(12_000), &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    let groq: Vec<_> = rows.iter().filter(|r| r.kind == "model" && r.id.starts_with("free-groq/")).collect();
    assert!(!groq.is_empty());
    for r in &groq {
        assert!(r.disabled, "{} should be disabled", r.id);
        assert!(r.reason.starts_with("Too small for Hermes"), "{}", r.reason);
    }
    let home = rows.iter().find(|r| r.id == "home/qwen3:8b").unwrap();
    assert!(!home.disabled && home.reason.is_empty(), "a private model publishes no cap");
}

/// The Mind's engine works on accounts its plain front does not fit: marked, and still the person's to pick.
#[test]
fn a_model_too_small_for_the_mind_is_marked_and_can_be_picked() {
    let (catalogue, accounts) = fixture();
    let seen = MindSeen { name: "Yantrik Mind".into(), request_need: 9_000, ..mind("mind", true, false) };
    let rows = model_rows(&seen, &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    let groq: Vec<_> = rows.iter().filter(|r| r.kind == "model" && r.id.starts_with("free-groq/")).collect();
    assert!(!groq.is_empty() && groq.iter().all(|r| !r.disabled && r.reason.starts_with("Too small for Yantrik Mind")));
    // The menu draws the sentence on a row that can be picked, too: it was first kept for the disabled ones.
    assert!(include_str!("../../../yantrik-ui-kit/slint/model_picker.slint").contains(r#"reason: root.header-shown ? "" : m.reason;"#));
}

#[test]
fn a_mind_that_declares_no_need_is_offered_everything() {
    let (catalogue, accounts) = fixture();
    let rows = model_rows(&hermes(0), &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    assert!(rows.iter().all(|r| !r.disabled));
}
