//! `choose_model`: an agent picks the model one harness answers with (#1519), as the panel's picker
//! does. Sensitive like `assign_provider`: it decides where a mind's words go, so the person answers
//! a card naming the harness and the model first. And `revert_provider`, moved here from control.rs.

use serde_json::Value;
use yantrik_app_runtime::control::{Action, Param};

/// Why `mind` cannot be given `model`, or `None` when it can. Pure: what is known is handed in.
/// `catalogued`: whether some account offers the model; `need`: the tokens of the mind's first
/// request; `room`: what the model's account takes in one.
pub(crate) fn refusal(mind: &str, name: &str, on_gateway: bool, catalogued: bool, need: u64, room: &yantrik_gateway::Room, model: &str) -> Option<String> {
    if !on_gateway {
        return Some(format!("{name} uses its own models, not Yantrik's: give it Yantrik models first (Settings → Minds), then choose a model for it."));
    }
    if !catalogued {
        return Some(format!("No account offers `{model}`. Models are `<account>/<model>`, as `GET /v1/models` and the model picker list them."));
    }
    if crate::harness_request::too_small(need, room) {
        return Some(crate::harness_request::too_small_words(name, need, room));
    }
    let _ = mind;
    None
}

fn plan(harness: &str, model: &str) -> Result<String, String> {
    let home = crate::wire::harness_provider::home_dir();
    let name = crate::provider_handoff::adapter_for(harness).map(|a| a.name().to_string()).ok_or_else(|| format!("`{harness}` is not a harness that can be given a model"))?;
    let catalogue = crate::ai_accounts::catalogue();
    let found = catalogue.find(model);
    let room = found
        .and_then(|m| crate::ai_accounts::accounts().into_iter().find(|a| a.id == m.account).map(|a| crate::gateway::accounts::room_for(&a, &m.model)))
        .unwrap_or_default();
    match refusal(harness, &name, crate::provider_handoff::uses_gateway(&home, harness), found.is_some(), crate::harness_request::request_need(harness), &room, model) {
        Some(why) => Err(why),
        None => Ok(name),
    }
}

pub(crate) fn choose_model() -> (Action, impl Fn(&Value) -> Result<Value, String> + 'static) {
    let action = Action::new("choose_model", "Choose the model one harness answers with, as the model picker does; it keeps the choice across restarts")
        .risk("sensitive")
        .explain(|args| {
            let (h, m) = (args["harness"].as_str().unwrap_or_default().trim(), args["model"].as_str().unwrap_or_default().trim());
            match plan(h, m) {
                Ok(name) => format!("Send {name}'s words to the model `{m}` from now on, until another is chosen for it."),
                Err(why) => format!("Would change a harness's model, but cannot now: {why}"),
            }
        })
        .arg(Param::text("harness").describe("Harness id, as `describe shell` lists under `harnesses`"))
        .arg(Param::text("model").describe("`<account>/<model>`, as the model picker lists it"));
    let handler = |args: &Value| {
        let (harness, model) = (args["harness"].as_str().unwrap_or_default().trim(), args["model"].as_str().unwrap_or_default().trim());
        if harness.is_empty() || model.is_empty() {
            return Err("`harness` and `model` are both needed".into());
        }
        let name = plan(harness, model)?;
        crate::picker::pick_for_mind(harness, model)?;
        Ok(serde_json::json!({ "chosen": harness, "model": model, "did": format!("{name} now answers with {model}.") }))
    };
    (action, handler)
}

pub(crate) fn revert_provider() -> (Action, impl Fn(&Value) -> Result<Value, String> + 'static) {
    // Sensitive for the same reason as assign_provider: it rewrites a harness's settings file (back to
    // the person's own) and restarts it.
    let action = Action::new("revert_provider", "Put back a harness's own settings, undoing assign_provider")
        .risk("sensitive")
        .explain(|args| crate::wire::harness_provider::explain_revert(args["harness"].as_str().unwrap_or_default().trim()))
        .arg(Param::text("harness").describe("Harness id with can_revert_provider"));
    let handler = |args: &Value| {
        let harness = args["harness"].as_str().unwrap_or_default().trim().to_string();
        let note = crate::wire::harness_provider::revert(&harness)?;
        Ok(serde_json::json!({ "reverted": harness, "note": note }))
    };
    (action, handler)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_gateway::Room;

    fn groq() -> Room {
        Room { per_minute: Some(8_000), context: Some(131_072), requests_per_minute: None }
    }

    #[test]
    fn a_model_too_small_for_the_harness_is_refused_with_the_pickers_words() {
        let said = refusal("hermes", "Hermes", true, true, 12_000, &groq(), "free-groq/openai/gpt-oss-20b").unwrap();
        assert!(said.starts_with("Too small for Hermes"), "{said}");
        assert_eq!(refusal("hermes", "Hermes", true, true, 12_000, &Room::default(), "aig/qwen3.8:27b"), None);
    }

    #[test]
    fn a_mind_with_its_own_models_or_an_unknown_model_is_refused_in_plain_words() {
        assert!(refusal("hermes", "Hermes", false, true, 0, &Room::default(), "x/y").unwrap().contains("Yantrik models first"));
        assert!(refusal("hermes", "Hermes", true, false, 0, &Room::default(), "x/y").unwrap().contains("No account offers"));
    }
}
