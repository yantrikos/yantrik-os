//! `set_harness_llm`: an agent picks the model one harness answers with (#1519), as the panel's picker
//! does. Sensitive like `assign_provider`: it decides where a mind's words go, so the person answers
//! a card naming the harness and the model first. And `revert_provider`, moved here from control.rs.

use serde_json::Value;
use yantrik_app_runtime::control::{Action, Param};

/// Why `mind` cannot be given `model`, or `None` when it can. Pure: what is known is handed in.
/// `held`: the picker's own rule for this mind and account (`picker::menu::why`), said in its words;
/// `catalogued`: whether some account offers the model; `need`: the tokens of the mind's first
/// request; `room`: what the model's account takes in one.
pub(crate) fn refusal(name: &str, held: Option<String>, catalogued: bool, need: u64, room: &yantrik_gateway::Room, model: &str) -> Option<String> {
    if !catalogued {
        return Some(format!("No account offers `{model}`. Models are `<account>/<model>`, as `GET /v1/models` and the model picker list them."));
    }
    if held.is_some() {
        return held;
    }
    crate::harness_request::too_small(need, room).then(|| crate::harness_request::too_small_words(name, need, room))
}

/// What the card says about where the words go.
fn where_words(provider: &str, local: bool) -> String {
    format!("{provider}, where they {}", if local { "stay on this computer" } else { "leave this computer" })
}

/// What the card says of a model that searches the web by itself (#2121): the person's Allow makes it their own pick, and then it may.
fn searches_words(address: &str, model: &str) -> &'static str {
    if yantrik_gateway::searches_alone_at(address, model) { " This model searches the web by itself, without asking." } else { "" }
}

/// The mind's name and the card's "where": checked with the picker's rule (private mode, Don't share,
/// its own models), so the action and the picker refuse the same models in the same words.
fn plan(harness: &str, model: &str) -> Result<(String, String, &'static str), String> {
    let name = crate::provider_handoff::adapter_for(harness).map(|a| a.name().to_string()).ok_or_else(|| format!("`{harness}` is not a harness that can be given a model"))?;
    let catalogue = crate::ai_accounts::catalogue();
    let found = catalogue.find(model);
    let account = found.and_then(|m| crate::ai_accounts::accounts().into_iter().find(|a| a.id == m.account));
    let room = account.as_ref().zip(found).map(|(a, m)| crate::gateway::accounts::room_for(a, &m.model)).unwrap_or_default();
    let held = crate::picker::mind_seen(harness).zip(account.as_ref()).and_then(|(mind, a)| {
        let consent = crate::ai_accounts::consent::load(&crate::ai_accounts::consent::path());
        let lane_set = crate::ai_accounts::consent::lane(&consent, &crate::ai_accounts::accounts()).is_some();
        let answers = crate::ai_accounts::forwarded::load(&crate::ai_accounts::forwarded::path());
        let judged = crate::gateway::forwards::listed(a, found?, &answers);
        crate::picker::menu::why(&mind, a, &consent, crate::private_mode::is_on(), &judged).map(|w| w.words(&mind, a, lane_set))
    });
    if let Some(why) = refusal(&name, held, found.is_some(), crate::harness_request::held_need_fresh(harness), &room, model) {
        return Err(why);
    }
    let a = account.ok_or_else(|| format!("No account offers `{model}`."))?;
    let model = &found.unwrap().model;
    Ok((name, where_words(&a.name, crate::gateway::forwards::at_home(&a, model)), searches_words(&a.base_url, model)))
}

pub(crate) fn choose_model() -> (Action, impl Fn(&Value) -> Result<Value, String> + 'static) {
    let action = Action::new("set_harness_llm", "Choose the model one harness answers with, as the model picker does; it keeps the choice across restarts")
        .risk("sensitive")
        .explain(|args| {
            let (h, m) = (args["harness"].as_str().unwrap_or_default().trim(), args["model"].as_str().unwrap_or_default().trim());
            match plan(h, m) {
                Ok((name, to, searches)) => format!("Send {name}'s words to the model `{m}` on {to}, from now on, until another is chosen for it.{searches}"),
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
        let (name, ..) = plan(harness, model)?;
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
        Room { per_minute: Some(8_000), context: Some(131_072), ..Room::default() }
    }

    #[test]
    fn a_model_too_small_for_the_harness_is_refused_with_the_pickers_words() {
        let said = refusal("Hermes", None, true, 12_000, &groq(), "free-groq/openai/gpt-oss-20b").unwrap();
        assert!(said.starts_with("Too small for Hermes"), "{said}");
        assert_eq!(refusal("Hermes", None, true, 12_000, &Room::default(), "aig/qwen3.8:27b"), None);
    }

    #[test]
    fn the_pickers_rule_refuses_with_its_own_words_and_an_unknown_model_in_plain_ones() {
        let held = Some("Set up a private lane, or allow sharing with Ollama Cloud in AI accounts.".to_string());
        assert_eq!(refusal("Hermes", held.clone(), true, 0, &Room::default(), "x/y"), held);
        assert!(refusal("Hermes", None, false, 0, &Room::default(), "x/y").unwrap().contains("No account offers"));
    }

    #[test]
    fn the_card_says_whether_the_words_leave_this_computer() {
        assert_eq!(where_words("Groq", false), "Groq, where they leave this computer");
        assert_eq!(where_words("Home server", true), "Home server, where they stay on this computer");
        assert!(searches_words("https://openrouter.ai/api/v1", "perplexity/sonar").contains("searches the web by itself"));
        assert_eq!(searches_words("https://openrouter.ai/api/v1", "openai/gpt-oss-120b"), "");
    }
}
