//! Which models of an account at home pass what they are sent on, and whether the person was asked
//! about it (#1938). One place: the gateway's `Target` and `ModelInfo` are both filled from it, so
//! the picker, the gateway and the composer read the same fact.

use yantrik_gateway::Sharing;

use crate::ai_accounts::account::Account;
use crate::ai_accounts::forwarded::{self, Forwarded};

pub(super) struct Judged {
    /// What is sent goes on elsewhere though the server is at home.
    pub forwards: bool,
    /// Forwarding, and the person has not answered for this account at this address.
    pub unasked: bool,
    /// What the person answered; `None` for a model that does not forward (`ai-accounts.json` rules).
    pub sharing: Option<Sharing>,
}

/// `model` of `account`, judged from what `runs_on` knows (LiteLLM by port or type, Ollama's cloud
/// names), from the switch "This server passes requests on to other services", and from the answer
/// file. A model of an account that is not at home is never judged here: it is a cloud account.
pub(super) fn judge(account: &Account, model: &str, answers: &Forwarded) -> Judged {
    if !account.local {
        return Judged { forwards: false, unasked: false, sharing: None };
    }
    let provider = crate::runs_on::identity::from_url(&account.base_url);
    let forwards = answers.marked_passing_on(&account.id)
        || crate::runs_on::forwards_elsewhere(&provider, &account.provider_type, Some(model)).is_some();
    if !forwards {
        return Judged { forwards: false, unasked: false, sharing: None };
    }
    let (sharing, unasked) = forwarded::state(answers, &account.id, &account.base_url);
    Judged { forwards: true, unasked, sharing: Some(sharing) }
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
        let home = judge(&ollama, "qwen3:8b", &none);
        assert!(!home.forwards && !home.unasked && home.sharing.is_none(), "a model at home follows ai-accounts.json");
        let mut said = Forwarded::default();
        said.answers.push(crate::ai_accounts::forwarded::Answer { account: "ollama".into(), address: ollama.base_url.clone(), sharing: Sharing::Share });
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
