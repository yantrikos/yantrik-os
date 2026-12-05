//! "Let my helpers use it": what a provider the person adds starts as (#1530).
//!
//! An address on this machine or the person's own network is their own computer, and adding it is
//! the consent: it starts as shared with their helpers, and nothing leaves it
//! (`Consent::sharing_for` already treats it so; it is written down here so the card shows it). A
//! cloud provider keeps the default for accounts with no choice of their own, unless the person
//! turned the choice the other way before Save. The dialog shows the choice before it is made
//! ([`initial`], [`note`]); the dialog and `add_provider` both record it ([`record`]).

use std::collections::BTreeSet;
use std::path::Path;

use super::account::{accounts, Account};
use super::consent::{self, Consent, Sharing};
use crate::wire::settings::ProviderStoreEntry;

/// Whether the address is the person's own: this machine or their network.
pub fn is_private(base_url: &str) -> bool {
    crate::runs_on::identity::is_local(base_url)
}

/// The choice an address starts as, and whether it is fixed: `(share, fixed)`. Nothing is shown
/// for an address not given yet.
pub fn initial(base_url: &str, consent: &Consent) -> (bool, bool) {
    if is_private(base_url) {
        (true, true)
    } else {
        (consent.default == Some(Sharing::Share), false)
    }
}

/// What the choice means for this address, said under it. Empty while no address is given.
pub fn note(base_url: &str) -> String {
    if base_url.trim().is_empty() {
        String::new()
    } else if is_private(base_url) {
        "This is on your own network, so nothing you send it leaves it. Your helpers can use it.".into()
    } else {
        "Words sent to it leave this computer. On: your helpers may send it what they know about you. \
         Off: they will not use it for anything that involves that."
            .into()
    }
}

/// The account made from saved entry `entry_id`, as the list will name it.
fn account_of(saved: &[ProviderStoreEntry], entry_id: &str) -> Option<Account> {
    accounts(saved, &[], &BTreeSet::new(), &BTreeSet::new()).into_iter().find(|a| a.entry.as_deref() == Some(entry_id))
}

/// Write the choice for the account made from `entry_id`. A private address is always written as
/// shared. A cloud provider is written only when the choice is not what it would be without one.
pub fn record(path: &Path, saved: &[ProviderStoreEntry], entry_id: &str, share: bool) -> Result<(), String> {
    let account = account_of(saved, entry_id).ok_or("The provider was not found to record who may use it.")?;
    if account.local {
        return consent::set(path, &account.id, Sharing::Share);
    }
    let current = consent::load(path);
    if share == (current.default == Some(Sharing::Share)) && !current.sharing.contains_key(&account.id) {
        return Ok(());
    }
    consent::set(path, &account.id, if share { Sharing::Share } else { Sharing::Off })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, url: &str) -> ProviderStoreEntry {
        ProviderStoreEntry {
            id: id.into(),
            name: name.into(),
            provider_type: "custom".into(),
            base_url: url.into(),
            api_key: None,
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "none".into(),
            is_primary: false,
            is_fallback: false,
            model: String::new(),
        }
    }

    fn file(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-added-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("ai-accounts.json")
    }

    #[test]
    fn a_private_address_starts_shared_and_fixed_and_a_cloud_one_follows_the_default() {
        let none = Consent::default();
        assert_eq!(initial("http://192.168.1.20:8080/v1", &none), (true, true));
        assert_eq!(initial("http://localhost:11434/v1", &none), (true, true));
        assert_eq!(initial("https://api.openai.com/v1", &none), (false, false));
        let agreed = Consent { default: Some(Sharing::Share), ..Default::default() };
        assert_eq!(initial("https://api.openai.com/v1", &agreed), (true, false));
        assert_eq!(initial("https://10.example.com/v1", &none), (false, false), "10.example.com is somebody else's host");
        assert_eq!(note(""), "");
        assert!(note("http://10.0.0.5/v1").contains("your own network"));
        assert!(note("https://api.openai.com/v1").contains("leave this computer"));
    }

    #[test]
    fn adding_a_lan_provider_records_share_and_a_cloud_one_records_only_a_change() {
        let path = file("record");
        let saved = vec![entry("custom-1", "My gateway", "http://192.168.1.20:8080/v1"), entry("custom-2", "Cloud", "https://api.example.com/v1")];
        record(&path, &saved, "custom-1", true).unwrap();
        assert_eq!(consent::load(&path).sharing.get("my-gateway"), Some(&Sharing::Share));
        // Cloud, left at the default (Off): nothing written for it.
        record(&path, &saved, "custom-2", false).unwrap();
        assert!(!consent::load(&path).sharing.contains_key("cloud"));
        // Cloud, turned on: written.
        record(&path, &saved, "custom-2", true).unwrap();
        assert_eq!(consent::load(&path).sharing.get("cloud"), Some(&Sharing::Share));
        assert!(record(&path, &saved, "missing", true).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }
}
