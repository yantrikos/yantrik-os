//! Pi (harnesses/pi): its provider and model in ~/.config/yantrik/pi.json, which the harness turns
//! into `pi --provider --model`, and its custom providers in Pi's own ~/.pi/agent/models.json. Using
//! Yantrik models is one provider there, `yantrik`, at the gateway with Pi's own token and every
//! model of the catalogue; every other provider the person keeps there is left as it was.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{pi_room, Handoff, Offer, Plan, Write};
use crate::wire::settings::ProviderStoreEntry;

pub(crate) struct Pi;

const UNIT: &str = "yantrik-pi.service";
/// The provider's name in Pi's models.json.
pub(crate) const PROVIDER: &str = "yantrik";

fn models_json(home: &Path) -> PathBuf {
    home.join(".pi/agent/models.json")
}

fn pi_json(home: &Path) -> PathBuf {
    home.join(".config/yantrik/pi.json")
}

impl Handoff for Pi {
    fn harness(&self) -> &'static str {
        "pi"
    }

    fn name(&self) -> &'static str {
        "Pi"
    }

    fn files(&self, home: &Path) -> Vec<PathBuf> {
        vec![pi_json(home), models_json(home), pi_room::settings_json(home)]
    }

    fn unit(&self) -> Option<&'static str> {
        Some(UNIT)
    }

    fn plan(&self, _home: &Path, _provider: &ProviderStoreEntry) -> Result<Plan, String> {
        Err("Pi keeps its providers itself; give it Yantrik models instead, or set it up with its own `pi` login".into())
    }

    /// `model` in pi.json while `provider` is ours: what `--model` asks the gateway for.
    fn asks_gateway_for(&self, home: &Path) -> Option<String> {
        asked_in(super::read_json_object_cached(&pi_json(home)).ok()?)
    }

    fn asks_gateway_for_fresh(&self, home: &Path) -> Option<String> {
        asked_in(super::read_json_object(&pi_json(home)).ok()?)
    }

    fn plan_gateway(&self, home: &Path, offer: &Offer) -> Result<Plan, String> {
        let mut config = super::read_json_object(&pi_json(home))?;
        config.insert("provider".into(), Value::String(PROVIDER.into()));
        config.insert("model".into(), Value::String(yantrik_gateway::PICKED.into()));
        let pi = serde_json::to_string_pretty(&Value::Object(config)).map_err(|e| e.to_string())? + "\n";

        let mut models = super::read_json_object(&models_json(home))?;
        let providers = models.entry("providers").or_insert_with(|| json!({}));
        let Some(providers) = providers.as_object_mut() else {
            return Err(format!("{}: `providers` is not an object, so it is left alone", models_json(home).display()));
        };
        // `picked` first: the model the person picks in the ask bar, resolved by the gateway at
        // each call; then every model, for Pi's own /model.
        let told = |id: &str| pi_room::told(offer.room_of(id), offer.models.iter().find(|m| m.id == id).map_or(0, |m| m.caps.context));
        let picked_told = told(&offer.model);
        let picked = json!({
            "id": yantrik_gateway::PICKED,
            "name": "The model picked in the ask bar",
            "reasoning": true,
            "input": ["text", "image"],
            "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "contextWindow": picked_told.window,
            "maxTokens": picked_told.answer,
        });
        let list: Vec<Value> = std::iter::once(picked).chain(offer
            .models
            .iter()
            .map(|m| {
                let told = told(&m.id);
                json!({
                    "id": m.id,
                    "name": format!("{} · {}", m.name, m.account),
                    "reasoning": m.caps.thinks(),
                    "input": if m.caps.vision { json!(["text", "image"]) } else { json!(["text"]) },
                    "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
                    "contextWindow": told.window,
                    "maxTokens": told.answer,
                })
            }))
            .collect();
        providers.insert(
            PROVIDER.into(),
            json!({ "baseUrl": offer.base_url(), "api": "openai-completions", "apiKey": offer.token.0, "models": list }),
        );
        let models_text = serde_json::to_string_pretty(&Value::Object(models)).map_err(|e| e.to_string())? + "\n";
        let overridden: Vec<(String, Option<(u64, u64)>)> =
            std::iter::once((yantrik_gateway::PICKED.to_string(), picked_told.compaction)).chain(offer.models.iter().map(|m| (m.id.clone(), told(&m.id).compaction))).collect();
        let settings = pi_room::settings_text(super::read_config(&pi_room::settings_json(home))?.as_deref(), PROVIDER, &overridden)?;
        let mut writes = vec![
            Write { path: pi_json(home), content: pi, what: "which provider and model Pi uses".into() },
            Write { path: models_json(home), content: models_text, what: "Pi's own provider list, with Yantrik models and its gateway token added".into() },
        ];
        if let Some(content) = settings {
            writes.push(Write { path: pi_room::settings_json(home), content, what: "when Pi compacts a long chat, for the models with little room".into() });
        }
        Ok(super::gateway_plan(self, offer, writes))
    }
}

/// `model` in a read pi.json while `provider` is ours.
fn asked_in(config: serde_json::Map<String, serde_json::Value>) -> Option<String> {
    if super::text_of(&config, "provider")? != PROVIDER {
        return None;
    }
    let model = super::text_of(&config, "model")?;
    Some(model.strip_prefix(&format!("{PROVIDER}/")).map(str::to_string).unwrap_or(model))
}
