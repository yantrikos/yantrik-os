//! Connect may check the recommendation's limits. Only a press can save an account and pick.
use crate::ai_accounts::{
    account::Account,
    models::{CatalogueModel, Listing},
};
use crate::harness_request::{request_need, too_small};
use yantrik_ml::provider::pool::tiers::tier;

#[derive(Debug)]
pub(crate) struct ModelChoice {
    pub id: String,
    pub name: String,
    pub remote: bool,
    pub known: bool,
    pub small: bool,
}

pub(super) fn readable(id: &str, name: &str) -> String {
    if !name.trim().is_empty() && name != id && !name.contains('/') {
        return name.to_string();
    }
    let part = id.rsplit('/').next().unwrap_or(id);
    let mut words = Vec::new();
    for word in part.split(['-', '_']).filter(|w| !w.is_empty()) {
        let lower = word.to_ascii_lowercase();
        words.push(match lower.as_str() {
            "gpt" | "oss" | "glm" | "ai" | "vl" => lower.to_ascii_uppercase(),
            "deepseek" => "DeepSeek".into(),
            _ if lower.ends_with('b') && lower[..lower.len() - 1].parse::<f32>().is_ok() => lower.to_ascii_uppercase(),
            _ => {
                let mut chars = word.chars();
                chars.next().unwrap().to_uppercase().chain(chars).collect()
            }
        });
    }
    if words.is_empty() {
        id.to_string()
    } else {
        words.join(" ").replace("GPT OSS", "GPT-OSS")
    }
}

pub(crate) fn choices(account: &Account, models: Vec<CatalogueModel>, listing: Listing) -> Vec<ModelChoice> {
    let need = request_need("mind");
    let preferred = super::super::harness_provider::starting_model_shown("mind").ok();
    rank(
        &account.provider_type,
        models,
        listing,
        need,
        preferred.as_ref().map(|p| p.model()),
        // A preview's slug can belong to a different saved key.
        |_| yantrik_gateway::Room::default(),
    )
}

pub(super) fn check_room(account: &Account, choice: &mut ModelChoice, ask: impl FnOnce(&str) -> Option<u64>) {
    if account.local || choice.small {
        return;
    }
    let mut room = yantrik_gateway::Room::default();
    let need = request_need("mind");
    if need > 0 {
        room.per_minute = ask(&choice.id).filter(|n| *n >= crate::gateway::accounts::LEAST_MINUTE);
        choice.small = too_small(need, &room);
    }
}

fn limit_message(already_answered: bool) -> &'static str {
    if already_answered {
        "This model may not have enough room for your mind. Choose a model with more room."
    } else {
        "Yantrik Companion will answer within this account’s limits."
    }
}

pub(super) fn room_note() -> &'static str {
    use crate::default_mind::{home, load_record, record_path};
    limit_message(load_record(&record_path(&home())).answered || !crate::wire::settings::chosen_mind().is_empty())
}

// Check the actual pick, including a row from Show all or a manually typed model.
pub(super) fn picked_note(account: &str, provider: &str, model: &str) -> &'static str {
    let mut room = crate::gateway::accounts::room_of(account, model);
    let context = yantrik_ml::model_caps::caps_for(provider, model, None, None).context;
    if room.context.is_none() && context > 0 {
        room.context = Some(context as u64);
    }
    if too_small(request_need("mind"), &room) {
        room_note()
    } else {
        ""
    }
}

fn rank(
    provider: &str,
    models: Vec<CatalogueModel>,
    listing: Listing,
    need: u64,
    preferred: Option<&str>,
    room: impl Fn(&str) -> yantrik_gateway::Room,
) -> Vec<ModelChoice> {
    let tier = tier(provider);
    let mut ranked = Vec::new();
    for m in models {
        let listed = tier.and_then(|t| t.models.iter().find(|entry| entry.id == m.model));
        if !m.caps.tools || listed.is_some_and(|entry| !entry.tools) {
            continue;
        }
        // Unrecognised ids optimistically allow tools in the gateway. Do not recommend on that
        // alone. An explicit list, a known family context or a reasoning knob is evidence.
        let known = listing == Listing::Curated || listed.is_some() || m.caps.context > 0 || m.caps.thinks();
        let mut capacity = room(&m.model);
        if capacity.context.is_none() && m.caps.context > 0 {
            capacity.context = Some(m.caps.context as u64);
        }
        let small = too_small(need, &capacity);
        let score = (
            known,
            !small,
            Some(m.id.as_str()) == preferred,
            listed.map_or(0, |e| e.coding),
            m.caps.thinks(),
            m.caps.context,
        );
        let name = readable(&m.model, &m.name);
        ranked.push((
            score,
            ModelChoice {
                remote: m.remote == Some(true),
                id: m.model,
                name,
                known,
                small,
            },
        ));
    }
    // Equal evidence keeps provider order. Distinguish the same family served by two vendors.
    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let mut counts = std::collections::HashMap::new();
    for (_, m) in &ranked {
        *counts.entry(m.name.clone()).or_insert(0) += 1;
    }
    ranked
        .into_iter()
        .map(|(_, mut m)| {
            if counts[&m.name] > 1 {
                m.name = format!("{} ({})", m.name, m.id.split_once('/').map_or(m.id.as_str(), |p| p.0));
            }
            m
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_previous_answerer_stays_when_the_new_pick_is_small() {
        assert!(limit_message(false).contains("Companion"));
        assert!(!limit_message(true).contains("Companion"));
    }

    fn model(id: &str) -> CatalogueModel {
        CatalogueModel {
            remote: Some(false),
            id: format!("account/{id}"),
            model: id.into(),
            name: id.into(),
            account: "account".into(),
            caps: yantrik_ml::model_caps::caps_for("groq", id, None, None),
        }
    }
    fn room(limit: u64) -> yantrik_gateway::Room {
        yantrik_gateway::Room {
            per_minute: Some(limit),
            ..Default::default()
        }
    }

    #[test]
    fn voices_guards_and_known_non_tool_models_are_never_offered() {
        let mut models = [
            "allam-2-7b",
            "whisper-large-v3",
            "canopylabs/orpheus-v1-english",
            "meta-llama/llama-prompt-guard-2-22m",
            "openai/gpt-oss-20b",
            "openai/gpt-oss-120b",
            "llama-3.3-70b-versatile",
        ]
        .map(model);
        models[6].caps.tools = false;
        let rows = rank("groq", models.into(), Listing::Provider, 9000, None, |_| room(8000));
        assert_eq!(
            rows.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["GPT-OSS 120B", "GPT-OSS 20B", "Allam 2 7B"]
        );
        assert!(rows[0].known && rows[0].small && !rows[2].known);
        assert_eq!(rows[0].id, "openai/gpt-oss-120b");
    }

    #[test]
    fn fit_before_strength_and_remembered_choice_only_when_available() {
        let models = ["openai/gpt-oss-120b", "openai/gpt-oss-20b"].map(model);
        let rows = rank(
            "groq",
            models.clone().into(),
            Listing::Provider,
            9000,
            Some("account/openai/gpt-oss-120b"),
            |id| room(if id.ends_with("-120b") { 8000 } else { 9000 }),
        );
        assert_eq!(rows[0].name, "GPT-OSS 20B");
        assert!(!rows[0].small && rows[1].small);
        let rows = rank(
            "groq",
            models.into(),
            Listing::Provider,
            9000,
            Some("account/openai/gpt-oss-20b"),
            |_| room(10000),
        );
        assert_eq!(rows[0].name, "GPT-OSS 20B");
    }

    #[test]
    fn keep_display_names_and_distinguish_duplicate_labels() {
        assert_eq!(readable("claude-3-7", "Claude 3.7"), "Claude 3.7");
        let rows = rank(
            "custom",
            ["a/gpt-oss-20b", "b/gpt-oss-20b"].map(model).into(),
            Listing::Provider,
            0,
            None,
            |_| room(8000),
        );
        assert_ne!(rows[0].name, rows[1].name);
    }
}
