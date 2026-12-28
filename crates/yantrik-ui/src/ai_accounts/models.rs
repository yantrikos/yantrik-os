//! Each account's models, with what each can do: from the provider's own list where it has one,
//! from a curated list where it does not (yantrik_ml::model_caps::curated, and the free tiers'
//! lists in the pool), and the saved model alone when neither answers. Pure: the listing is done
//! by the caller (`provider_models::list_models`) and handed in.

use serde::{Deserialize, Serialize};
use yantrik_ml::model_caps::{caps_for, curated, ModelCaps};
use yantrik_ml::provider::pool::tiers::FreeTier;

use super::account::{Account, Source};
use crate::wire::provider_models::{ListError, ListedModel};

/// One model of one account, as the picker and the gateway's `/v1/models` show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueModel {
    /// `<account>/<model>`: what a harness puts in a request's `model` for the gateway.
    pub id: String,
    pub account: String,
    /// What the provider calls it, sent upstream as `model`.
    pub model: String,
    pub name: String,
    pub caps: ModelCaps,
    // Only a native list can attest to an Ollama alias. Compatible lists leave this unset.
    #[serde(default)]
    pub remote: Option<bool>,
}

/// Where an account's list came from, and what went wrong when it did not come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "from", content = "why")]
pub enum Listing {
    /// The provider's own list.
    Provider,
    /// A hand-kept list: the provider has none, or it is a free tier's.
    Curated,
    /// The list could not be had; the saved model is shown alone. A sentence for the person.
    Failed(String),
    /// Not asked yet.
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountModels {
    // Bind native answers to their server without saving an address or credentials.
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub ollama: bool,
    /// Known aliases temporarily absent from the current offering. Do not advertise them.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub remembered: std::collections::BTreeMap<String, Option<bool>>,
    pub account: String,
    pub name: String,
    pub listing: Listing,
    /// Its service could not be reached at the last listing. The models are the ones it had then ([`AccountModels::keep`]).
    #[serde(default)]
    pub away: bool,
    pub models: Vec<CatalogueModel>,
}

/// The gateway's id for a model of an account.
pub fn gateway_id(account: &str, model: &str) -> String {
    format!("{account}/{model}")
}

fn model(account: &Account, id: &str, name: &str, context: Option<u32>, tools: Option<bool>) -> CatalogueModel {
    CatalogueModel {
        remote: None,
        id: gateway_id(&account.id, id),
        account: account.id.clone(),
        model: id.to_string(),
        name: name.to_string(),
        caps: caps_for(&account.provider_type, id, context, tools),
    }
}

/// Whether this account's models come from a hand-kept list rather than the network.
pub fn needs_no_listing(account: &Account, free: &[FreeTier]) -> bool {
    account.source == Source::Free && free.iter().any(|t| t.id == account.provider_type)
        || curated(&account.provider_type).is_some()
}

/// The account's models from what was found: `listed` is the provider's answer, `None` when it
/// was not asked (a free tier, or a provider with no list).
pub fn build(account: &Account, free: &[FreeTier], listed: Option<Result<Vec<ListedModel>, ListError>>) -> AccountModels {
    let mut out = AccountModels { endpoint: endpoint(account), ollama: false, remembered: Default::default(), account: account.id.clone(), name: account.name.clone(), listing: Listing::Pending, away: false, models: Vec::new() };
    if account.source == Source::Free {
        if let Some(t) = free.iter().find(|t| t.id == account.provider_type) {
            out.listing = Listing::Curated;
            out.models = t.models.iter().map(|m| model(account, m.id, m.id, Some(m.context), Some(m.tools))).collect();
            return out;
        }
    }
    if let Some(list) = curated(&account.provider_type) {
        out.listing = Listing::Curated;
        out.models = list.iter().map(|m| model(account, m.id, m.id, Some(m.context), None)).collect();
        return out;
    }
    match listed {
        Some(Ok(list)) => {
            out.listing = Listing::Provider;
            out.ollama = list.iter().any(|m| m.native);
            out.models = list.iter().map(|m| CatalogueModel {
                remote: (m.native || m.remote).then_some(m.remote), ..model(account, &m.id, &m.name, None, None)
            }).collect();
        }
        Some(Err(e)) => {
            out.away = matches!(e, ListError::Unreachable { .. } | ListError::TimedOut { .. } | ListError::Status(500..=599));
            out.listing = Listing::Failed(e.to_string());
        }
        None => {}
    }
    // The model the person chose in Settings is always there, listed or not.
    let saved = account.saved_model.trim();
    if !saved.is_empty() && !out.models.iter().any(|m| m.model == saved) {
        out.models.insert(0, model(account, saved, saved, None, None));
    }
    out
}

pub fn endpoint(account: &Account) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(account.base_url.trim_end_matches('/').as_bytes()))
}

/// Ollama supplies the latest tag when none was given, including for aliases.
pub fn ollama_name(name: &str) -> &str {
    name.strip_suffix(":latest").unwrap_or(name)
}

impl AccountModels {
    /// A service that is away, or whose key lies in a shut vault, has not taken its models back: the ones it had at the last listing
    /// stay, so that a choice stands (#2118). Only of the same address; what is sent there is still checked when it is sent.
    pub fn keep(&mut self, previous: &Self) {
        if self.endpoint != previous.endpoint { return; }
        for old in &previous.models {
            if !self.models.iter().any(|m| m.id == old.id) {
                self.models.push(old.clone());
            }
        }
    }

    /// Only a fresh native answer for the same name supersedes earlier evidence.
    pub fn carry_origins(&mut self, previous: &Self) {
        if self.endpoint != previous.endpoint { return; }
        self.ollama |= previous.ollama;
        let mut known = std::collections::BTreeMap::new();
        for (name, remote) in previous.remembered.iter().map(|(name, &r)| (name, r))
            .chain(previous.models.iter().map(|m| (&m.model, m.remote)))
            .chain(self.models.iter().map(|m| (&m.model, m.remote))) {
            if let Some(away) = remote {
                known.insert(ollama_name(name).to_owned(), Some(away));
            }
        }
        for model in &mut self.models {
            model.remote = known.get(ollama_name(&model.model)).copied().flatten();
        }
        for model in &self.models { known.remove(ollama_name(&model.model)); }
        self.remembered = known;
    }
}
