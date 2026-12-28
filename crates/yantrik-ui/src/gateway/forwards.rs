//! Which models of an account at home pass what they are sent on, and whether the person was asked
//! about it (#1938). One place: the gateway's `Target` and `ModelInfo` are both filled from it, so
//! the picker, the gateway and the composer read the same fact.

use yantrik_gateway::Sharing;

use crate::ai_accounts::account::Account;
use crate::ai_accounts::forwarded::{self, Forwarded};

pub(crate) struct Judged {
    /// Unknown is held for permission, but is not proof for moving an existing assignment.
    pub unknown: bool,
    /// What is sent goes on elsewhere though the server is at home.
    pub forwards: bool,
    /// Forwarding, and the person has not answered for this account at this address.
    pub unasked: bool,
    /// What the person answered; `None` for a model that does not forward (`ai-accounts.json` rules).
    pub sharing: Option<Sharing>,
}

pub(crate) fn judge(account: &Account, model: &str, answers: &Forwarded) -> Judged {
    classify(account, model, answers, None)
}

pub(crate) fn listed(account: &Account, model: &crate::ai_accounts::models::CatalogueModel, answers: &Forwarded) -> Judged {
    // A stale picker row may belong to a previous address. A local result
    // must be confirmed by the current catalogue for this exact endpoint.
    classify(account, &model.model, answers, model.remote.filter(|away| *away))
}

/// The only origin decision. A compatible model list cannot vouch for an
/// Ollama alias. A server without any Ollama signal needs no such proof.
pub(crate) fn classify(a: &Account, model: &str, answers: &Forwarded, native: Option<bool>) -> Judged {
    let home = Judged { forwards: false, unknown: false, unasked: false, sharing: None };
    if !a.local {
        return home;
    }
    let provider = crate::runs_on::identity::from_url(&a.base_url);
    let (seen_ollama, cached) = crate::ai_accounts::origin(a, model);
    let remote = native.or(cached);
    let known = answers.marked_passing_on(&a.id)
        || remote == Some(true)
        || crate::runs_on::forwards_elsewhere(&provider, &a.provider_type, Some(model)).is_some();
    let ollama =
        seen_ollama || a.provider_type.trim().eq_ignore_ascii_case("ollama") || crate::runs_on::identity::host(&a.base_url).ends_with(":11434");
    let unknown = !known && (answers.unreadable || answers.review.contains(&a.id) || (!model.is_empty() && ollama && remote.is_none()));
    if !known && !unknown {
        return home;
    }
    let (sharing, unasked) = forwarded::state(answers, &a.id, &a.base_url);
    Judged { forwards: true, unknown, unasked, sharing: Some(sharing) }
}

pub(crate) fn at_home(a: &Account, model: &str) -> bool {
    a.local && !judge(a, model, &forwarded::load(&forwarded::path())).forwards
}

pub(crate) fn lane_ok(id: &str, accounts: &[Account]) -> bool {
    id.split_once('/').is_some_and(|(id, model)| !model.is_empty() && accounts.iter().any(|a| a.id == id && at_home(a, model)))
}

/// Use the same id allocation as the catalogue, including duplicate display names.
pub(crate) fn saved(
    entry: &crate::wire::settings::ProviderStoreEntry,
    entries: &[crate::wire::settings::ProviderStoreEntry],
) -> Option<Account> {
    crate::ai_accounts::account::accounts(entries, &[], &Default::default(), &Default::default())
        .into_iter()
        .find(|a| a.entry.as_deref() == Some(&entry.id))
}

pub(crate) fn entry_forwards(entry: &crate::wire::settings::ProviderStoreEntry, entries: &[crate::wire::settings::ProviderStoreEntry]) -> bool {
    saved(entry, entries).is_some_and(|a| !at_home(&a, &entry.model) && a.local)
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Destination {
    pub id: String,
    pub address: String,
    pub model: String,
    pub line: String,
}

fn label(s: &str) -> String {
    yantrik_invisible::shown_text(s)
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(56)
        .collect()
}

impl Destination {
    pub fn new(a: &Account, model: &str) -> Option<Self> {
        Self::with_origin(a, model, None)
    }

    pub fn with_origin(a: &Account, model: &str, native: Option<bool>) -> Option<Self> {
        let answers = forwarded::load(&forwarded::path());
        let verdict = classify(a, model, &answers, native);
        if !verdict.forwards {
            return None;
        }
        let line = if answers.unreadable {
            forwarded::UNREADABLE.to_owned()
        } else if verdict.unknown {
            format!("Yantrik cannot verify where {} runs. It may be outside your home.", label(model))
        } else if judge(a, "", &answers).forwards {
            format!("Requests to {} are passed on and may leave your home.", label(&a.name))
        } else {
            format!("{} runs on Ollama's computers, not on yours.", label(model))
        };
        Some(Self { id: a.id.clone(), address: a.base_url.clone(), model: model.to_owned(), line })
    }

    pub fn answer(&self) -> Option<Sharing> {
        forwarded::load(&forwarded::path()).answer(&self.id, &self.address)
    }

    pub fn remember(&self, sharing: Sharing) -> Result<(), String> {
        forwarded::set_answer(&forwarded::path(), &self.id, &self.address, sharing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_accounts::account::{KeyRef, Source};

    fn account(id: &str, kind: &str, url: &str, local: bool) -> Account {
        Account {
            id: id.into(),
            name: id.into(),
            provider_type: kind.into(),
            base_url: url.into(),
            key: KeyRef::None,
            entry: None,
            local,
            source: Source::Saved,
            trains_on_prompts: false,
            saved_model: String::new(),
        }
    }

    #[test]
    fn a_cloud_model_behind_ollama_at_home_asks_once_and_a_real_one_does_not() {
        let ollama = account("ollama", "ollama", "http://127.0.0.1:11434/v1", true);
        let none = Forwarded::default();
        let asked = judge(&ollama, "gpt-oss:120b-cloud", &none);
        assert!(asked.forwards && asked.unasked, "no answer yet");
        assert!(judge(&ollama, "qwen3:8b", &none).unknown);
        let home = classify(&ollama, "qwen3:8b", &none, Some(false));
        assert!(!home.forwards && !home.unasked && home.sharing.is_none(), "a model at home follows ai-accounts.json");
        let mut said = Forwarded::default();
        said.answers.push(crate::ai_accounts::forwarded::Answer {
            account: "ollama".into(),
            address: ollama.base_url.clone(),
            sharing: Sharing::Share,
        });
        let shared = judge(&ollama, "gpt-oss:120b-cloud", &said);
        assert!(shared.forwards && !shared.unasked && shared.sharing == Some(Sharing::Share));
        let moved = account("ollama", "ollama", "http://192.168.1.9:11434/v1", true);
        assert!(judge(&moved, "gpt-oss:120b-cloud", &said).unasked, "a new address under the old name asks again");
    }

    #[test]
    fn a_server_the_person_marked_passes_everything_on() {
        let custom = account("box", "custom", "http://192.168.1.30:9000/v1", true);
        assert!(!judge(&custom, "llama", &Forwarded::default()).forwards, "nobody marked it: it cannot be recognised");
        let marked = Forwarded { passes_on: vec!["box".into()], ..Forwarded::default() };
        let j = judge(&custom, "llama", &marked);
        assert!(j.forwards && j.unasked);
    }

    #[test]
    fn a_cloud_account_is_not_judged_here() {
        let cloud = account("openai", "openai", "https://api.openai.com/v1", false);
        let j = judge(&cloud, "gpt-5:cloud", &Forwarded::default());
        assert!(!j.forwards && !j.unasked && j.sharing.is_none());
    }
}

#[test]
fn ask_once_even_a_named_cloud_model_cannot_be_a_lane() {
    use crate::ai_accounts::{account::*, consent::*};
    let a = Account {
        id: "desk".into(),
        name: "Desktop".into(),
        provider_type: "ollama".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        entry: None,
        key: KeyRef::None,
        local: true,
        source: Source::Saved,
        trains_on_prompts: false,
        saved_model: String::new(),
    };
    let c = Consent { lane: Some("desk/test-cloud".into()), ..Default::default() };
    assert_eq!(lane(&c, &[a]), None);
}

#[test]
fn ask_again_shown_name_drops_invisible_letters() {
    assert_eq!(label("a\u{200b}b"), "ab");
}
