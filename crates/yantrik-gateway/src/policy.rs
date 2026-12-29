//! Where a request goes: the person's private-context preference for the account it names, and
//! Private mode. Pure, and decided before any key is read.
//!
//! Private context (what a mind knows about the person: its memory, the desktop's context, a
//! handover) is a preference, not a lock (design/onboarding-one-model-one-memory-2026-10-10.md,
//! "Private context is a preference"). Per account the person chose one of three ([`Sharing`]):
//!
//! - **Share:** a call carrying it goes to the account unchanged.
//! - **Private lane:** a call carrying it goes to the private lane, a model on this machine or
//!   network, instead ([`Decision::Lane`]); a call without it still goes to the account.
//! - **Off:** only then is a call carrying it refused, and the refusal names the fix.
//!
//! Private mode pauses every model call, including calls to a local account.

use yantrik_ml::model_caps::{Effort, Reasoning};

use crate::tokens::Grant;

/// What the person chose for an account and private context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sharing {
    /// "Share what your minds know about you with <provider>".
    Share,
    /// "Keep personal things on this computer": calls carrying it go to the private lane.
    Lane,
    /// "Don't share": a call carrying it is refused, with the fix named.
    #[default]
    Off,
}

impl Sharing {
    pub fn as_str(self) -> &'static str {
        match self {
            Sharing::Share => "share",
            Sharing::Lane => "lane",
            Sharing::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Sharing> {
        match s.trim() {
            "share" => Some(Sharing::Share),
            "lane" => Some(Sharing::Lane),
            "off" => Some(Sharing::Off),
            _ => None,
        }
    }
}

/// The account a request goes to, as the OS resolved it at the moment of the call. Holds the key,
/// so it never prints one.
#[derive(Clone, PartialEq)]
pub struct Target {
    pub account: String,
    /// The upstream model, as the provider names it.
    pub model: String,
    /// The OpenAI-compatible base URL (`…/v1`), filled in.
    pub base_url: String,
    pub key: Option<String>,
    pub reasoning: Reasoning,
    /// The levels this model is offered at; empty when unknown or none.
    pub efforts: Vec<Effort>,
    /// On this machine or the local network.
    pub local: bool,
    /// What is sent to this model goes on elsewhere (a model on Ollama's cloud, a proxy that passes
    /// requests on) though the server is at home. `local` keeps its meaning, the server; see
    /// [`Target::at_home`].
    pub forwards: bool,
    /// What the person chose for this account, model and address, and private context. A model at
    /// home is always [`Sharing::Share`]: nothing leaves.
    pub sharing: Sharing,
    /// A forwarding model the person was never asked about: the shell's state of the answer file.
    /// Never a word in a file. A call with private context to it is not sent ([`decide`]).
    pub unasked: bool,
    /// The account's name as the person reads it ("OpenAI"), for a refusal's fix.
    pub provider: String,
    /// The account allows few requests (`yantrik_ml::provider::pool::tiers::FreeTier::tight_limit`):
    /// the built-in companion's own calls are kept from it ([`crate::asked`]).
    pub tight: bool,
    /// How the account is spoken to when it is Claude's own (#2110): its own Messages API, or the old `chat/completions`. A value of
    /// the account's entry; the default is the new way.
    pub way: crate::messages::Way,
}

impl Target {
    /// What is sent stays at home: the server is, and it passes nothing on.
    pub fn at_home(&self) -> bool {
        self.local && !self.forwards
    }
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("account", &self.account)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .field("reasoning", &self.reasoning)
            .field("local", &self.local)
            .field("sharing", &self.sharing)
            .finish()
    }
}

/// Why a request was refused, with its HTTP status and a sentence for the harness to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    /// What a harness may read beside the words: the options a spent day offered ([`crate::spent::detail`]).
    pub detail: Option<serde_json::Value>,
}

impl Refusal {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Refusal {
        Refusal { status, code, message: message.into(), detail: None }
    }

    /// The reply body: the gateway's error, with `detail` beside it when there is some.
    pub fn body(&self) -> serde_json::Value {
        let mut body = crate::http::error_body(self.code, &self.message);
        if let (Some(extra), Some(error)) = (&self.detail, body["error"].as_object_mut()) {
            error.insert("yantrik".into(), extra.clone());
        }
        body
    }

    /// This refusal with the options a spent day offered, when there were any.
    pub fn with_options(mut self, options: &[crate::spent::SpentOption], need: u64, resets_in_secs: u64) -> Refusal {
        if !options.is_empty() {
            self.detail = Some(crate::spent::detail(options, need, resets_in_secs));
        }
        self
    }
}

/// Where a permitted request goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// To the account it names.
    Send,
    /// To the private lane instead: it carries private context and the person keeps that on this
    /// computer for this account.
    Lane,
}

/// The refusal for a private-context call to an account set to Off (or to Private lane with no
/// lane set up): it names the fix, never fails silently.
pub fn not_shared(provider: &str) -> Refusal {
    Refusal::new(
        403,
        "private_context_not_shared",
        format!("Set up a private lane, or allow sharing with {provider} in AI accounts (Settings → AI & Intelligence → AI accounts)."),
    )
}

/// The refusal for a call with private context to a model that passes requests on, when the person has not been
/// asked yet and there is no private model at home. The composer asks before a message is sent; this is what
/// everything else (a program, a phone, a helper) is told.
pub fn not_asked_yet(provider: &str, model: &str) -> Refusal {
    Refusal::new(
        403,
        NOT_ASKED_YET,
        format!("{model} runs somewhere other than at home ({provider}). Send your mind a message here and Yantrik asks you once whether it may, or choose in Settings → AI accounts."),
    )
}

/// The code of [`not_asked_yet`].
pub const NOT_ASKED_YET: &str = "not_asked_yet";

pub(crate) fn paused() -> Refusal {
    Refusal::new(403, "private_mode", "Private mode is on. Model calls are paused, including local models.")
}

/// Where `grant`'s harness's request to `target` goes, or why it is refused. `private_mode`: the
/// desktop is in Private mode, when all model calls are paused.
pub fn decide(grant: &Grant, target: &Target, private_mode: bool) -> Result<Decision, Refusal> {
    if private_mode {
        return Err(paused());
    }
    if !grant.private_context || target.at_home() {
        return Ok(Decision::Send);
    }
    // A model that passes requests on, and the person was not asked about: answered as for Lane, to the
    // private model at home if there is one, else refused with its own words. Nothing is held here.
    if target.unasked {
        return Ok(Decision::Lane);
    }
    match target.sharing {
        Sharing::Share => Ok(Decision::Send),
        Sharing::Lane => Ok(Decision::Lane),
        Sharing::Off => Err(not_shared(&target.provider)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(local: bool, sharing: Sharing) -> Target {
        Target { way: Default::default(),
            account: "ollama-cloud".into(),
            model: "m".into(),
            base_url: "https://ollama.com/v1".into(),
            key: Some("sk-secret".into()),
            reasoning: Reasoning::None,
            efforts: vec![],
            local,
            forwards: false,
            unasked: false,
            sharing,
            provider: "Ollama Cloud".into(),
            tight: false,
        }
    }

    fn grant(private_context: bool) -> Grant {
        Grant { harness: "mind".into(), private_context }
    }

    #[test]
    fn a_call_with_private_context_follows_the_persons_choice_for_the_account() {
        use Sharing::*;
        assert_eq!(decide(&grant(true), &target(false, Share), false), Ok(Decision::Send), "shared: unchanged");
        assert_eq!(decide(&grant(true), &target(false, Lane), false), Ok(Decision::Lane), "kept on this computer");
        let refused = decide(&grant(true), &target(false, Off), false).unwrap_err();
        assert_eq!((refused.status, refused.code), (403, "private_context_not_shared"));
        assert_eq!(
            refused.message,
            "Set up a private lane, or allow sharing with Ollama Cloud in AI accounts (Settings → AI & Intelligence → AI accounts)."
        );
        for s in [Share, Lane, Off] {
            assert_eq!(decide(&grant(true), &target(true, s), false), Ok(Decision::Send), "a local account: nothing leaves");
            assert_eq!(decide(&grant(false), &target(false, s), false), Ok(Decision::Send), "nothing private is sent");
        }
    }

    #[test]
    fn private_mode_pauses_local_and_remote_models() {
        for g in [grant(true), grant(false)] {
            for s in [Sharing::Share, Sharing::Lane, Sharing::Off] {
                assert_eq!(decide(&g, &target(false, s), true).unwrap_err().code, "private_mode");
                assert_eq!(decide(&g, &target(true, s), true).unwrap_err().code, "private_mode");
            }
        }
    }

    #[test]
    fn sharing_reads_back_what_it_writes() {
        for s in [Sharing::Share, Sharing::Lane, Sharing::Off] {
            assert_eq!(Sharing::parse(s.as_str()), Some(s));
        }
        assert_eq!(Sharing::parse("allow"), None);
    }

    #[test]
    fn a_target_never_prints_its_key() {
        assert!(!format!("{:?}", target(false, Sharing::Off)).contains("sk-secret"));
    }
}
