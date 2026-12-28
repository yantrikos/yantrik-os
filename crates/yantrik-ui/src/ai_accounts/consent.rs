//! Where the person's private context goes, per account: Share, Private lane or Off
//! (design/onboarding-one-model-one-memory-2026-10-10.md, "Private context is a preference").
//!
//! Every mind keeps YantrikDB memory, so every mind's calls carry what it knows about the person.
//! The gateway follows the person's choice for the account a call names (crates/yantrik-gateway,
//! `policy`): Share sends it unchanged, Private lane sends it to the local model kept as the lane
//! ([`Consent::lane`]) instead, Off refuses it with the fix named. An account on this machine or
//! the local network is always Share: nothing leaves. An account with no choice of its own takes
//! [`Consent::default`]: Share once the person agreed to sharing at onboarding, else Off, so adding
//! an account never sends anything private anywhere by itself.
//!
//! `~/.config/yantrik/ai-accounts.json`, beside the other preference files. No key in it. The
//! file's earlier shape (an Allow list, `private_context`) is read and kept as written: an account
//! on it is Share, any other was Stop and is Off.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub use yantrik_gateway::Sharing;

use super::account::Account;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Consent {
    /// The earlier Allow list, by account id. Never written to any more and never deleted:
    /// [`load`] reads each as Share.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub private_context: BTreeSet<String>,
    /// The person's choice, by account id.
    pub sharing: BTreeMap<String, Sharing>,
    /// For an account with no choice of its own; `None` is Off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Sharing>,
    /// The private lane, `<account>/<model>` on a local account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
}

impl Consent {
    /// What the person chose for `account`, as the gateway applies it. A local account is Share. A
    /// free tier that may train on what it is sent is never Share (the free card promises nothing
    /// of the person's goes there): it keeps personal things on this computer instead.
    pub fn sharing_for(&self, account: &Account) -> Sharing {
        // On this machine or a private-network address: what the person said for it, else Share when
        // the address starts shared (`added::starts_shared`: not `.local`, not 169.254/16), else Off.
        if account.local {
            let starts = if super::added::starts_shared(&account.base_url) { Sharing::Share } else { Sharing::Off };
            return self.sharing.get(&account.id).copied().unwrap_or(starts);
        }
        let chosen = self.sharing.get(&account.id).copied().or(self.default).unwrap_or(Sharing::Off);
        if account.trains_on_prompts && chosen == Sharing::Share {
            return Sharing::Lane;
        }
        chosen
    }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/ai-accounts.json")
}

/// The file, with the earlier Allow list read as Share (where no newer choice was made).
pub fn load(path: &Path) -> Consent {
    let mut c: Consent = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for id in &c.private_context {
        c.sharing.entry(id.clone()).or_insert(Sharing::Share);
    }
    c
}

/// [`load`] for what is shown: kept, and read again only when the file's modification time or
/// length changes (#1615). A decision or a read-modify-write uses [`load`], which reads the file.
pub fn load_shown(path: &Path) -> Consent {
    let mut c: Consent = crate::file_cache::read(path).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for id in &c.private_context {
        c.sharing.entry(id.clone()).or_insert(Sharing::Share);
    }
    c
}

pub fn save(path: &Path, consent: &Consent) -> Result<(), String> {
    let text = serde_json::to_string_pretty(consent).map_err(|e| e.to_string())?;
    crate::private_file::write(path, format!("{text}\n").as_bytes(), crate::private_file::Publish::Replace, || Ok(()))
}

fn change(path: &Path, f: impl FnOnce(&mut Consent)) -> Result<(), String> {
    let mut c = load(path);
    f(&mut c);
    save(path, &c)
}

/// Settings → AI accounts: the person's choice for one account.
pub fn set(path: &Path, account: &str, sharing: Sharing) -> Result<(), String> {
    change(path, |c| {
        c.sharing.insert(account.to_string(), sharing);
    })?;
    tracing::info!(account, sharing = sharing.as_str(), "private context for an account");
    Ok(())
}

/// Onboarding's "Your minds will send what they remember about you … to <provider>": checked,
/// every account with no choice of its own is Share; unchecked, Off. Choices already made stay.
pub fn agree_at_onboarding(path: &Path, share: bool) -> Result<(), String> {
    change(path, |c| c.default = Some(if share { Sharing::Share } else { Sharing::Off }))
}

/// Whether the person was asked about sharing at all: the first run writes `default`, Settings a choice for an account. Before
/// that sharing counts as off, but nobody has said so.
pub fn was_asked(consent: &Consent) -> bool {
    consent.default.is_some() || !consent.sharing.is_empty() || !consent.private_context.is_empty()
}

/// Keep `model` (`<account>/<model>`, a local account's) as the private lane, or none.
pub fn set_lane(path: &Path, model: Option<&str>) -> Result<(), String> {
    if model.is_some_and(|id| !id.trim().is_empty() && !crate::gateway::forwards::lane_ok(id, &super::accounts())) {
        return Err("Choose a private model that stays on this computer or your network.".into());
    }
    change(path, |c| c.lane = model.map(str::to_string).filter(|m| !m.trim().is_empty()))
}

/// The private lane, when the model it names is on an account that is local.
pub fn lane(consent: &Consent, accounts: &[Account]) -> Option<String> {
    let lane = consent.lane.as_deref()?;
    crate::gateway::forwards::lane_ok(lane, accounts).then(|| lane.to_string())
}

/// Whether sharing is off for every account that lists a model, none of them local: the case
/// where a Mind on Yantrik models has nothing it may use and nothing picked (#1042). Said by the
/// Lens's destination line, which must be true in every state: not when a private lane is kept
/// (the person has a way through that this sentence would deny), not in Private mode (which is the
/// cause then), and not for an empty catalogue.
pub fn off_for_every_account(catalogue: &super::store::Catalogue, accounts: &[Account], consent: &Consent, private_mode: bool) -> bool {
    if private_mode || lane(consent, accounts).is_some() {
        return false;
    }
    let mut any = false;
    let answers = super::forwarded::load(&super::forwarded::path());
    for group in catalogue.accounts.iter().filter(|g| !g.models.is_empty()) {
        let Some(a) = accounts.iter().find(|a| a.id == group.account) else { return false };
        if group.models.iter().any(|m| {
            let j = crate::gateway::forwards::listed(a, m, &answers);
            j.unasked || j.sharing.unwrap_or_else(|| consent.sharing_for(a)) != Sharing::Off
        }) {
            return false;
        }
        any = true;
    }
    any
}
