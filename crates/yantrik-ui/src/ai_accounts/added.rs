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

/// Whether the address reads as a private one: this machine, or a private-network literal or
/// `.local` name. Read from the address as it is drawn, never resolved: a name that resolves to a
/// private address counts as public, which is the safe way round. It says nothing about who owns
/// the machine at that address.
pub fn is_private(base_url: &str) -> bool {
    crate::runs_on::identity::is_local(base_url)
}

/// An address that starts shared by itself: this machine or a private-network literal. A `.local`
/// name (a unicast DNS zone can answer it with any address) and 169.254/16 (cloud metadata) are
/// private for the key rule but are not trusted to start shared.
pub fn starts_shared(base_url: &str) -> bool {
    let h = yantrik_app_runtime::place::shown_host(base_url).to_ascii_lowercase();
    let bare = h.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(h.as_str(), |(n, _)| n);
    is_private(base_url) && !bare.ends_with(".local") && !bare.starts_with("169.254.")
}

/// An address the dialog and `add_provider` both accept: http or https, and nothing that hides
/// where it goes (sign-in details, a `\`, a host that does not read cleanly).
pub fn check_address(base_url: &str) -> Result<(), &'static str> {
    let url = base_url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("The address must start with http:// or https://.");
    }
    if url.contains(['{', '?', '#']) {
        return Err("The address must be the address alone, with no braces, query or fragment.");
    }
    let authority = url.split_once("://").map_or("", |(_, r)| r.split(['/', '\\', '?', '#']).next().unwrap_or(""));
    if authority.contains('@') || yantrik_app_runtime::place::address_of(url).is_empty() {
        return Err("That address holds sign-in details or marks that hide where it goes. Give the address alone, and the key in the key field.");
    }
    Ok(())
}

/// The choice an address starts as.
pub fn initial(base_url: &str, consent: &Consent) -> bool {
    starts_shared(base_url) || (!base_url.trim().is_empty() && consent.default == Some(Sharing::Share))
}

/// Where the address is, in words that claim no more than the address says.
pub fn place_words(base_url: &str) -> &'static str {
    if crate::runs_on::identity::is_loopback(base_url) {
        "on this computer, so what is sent to it stays here"
    } else if is_private(base_url) {
        "at an address on a private network (192.168..., 10..., or .local), not on the internet; check it is a machine you own"
    } else {
        "a service on the internet, so what is sent to it leaves this computer"
    }
}

/// What the choice means, in one sentence.
pub fn sharing_words(share: bool) -> &'static str {
    if share {
        "Your helpers may send it what they know about you."
    } else {
        "Your helpers will not send it what they know about you."
    }
}

/// What the dialog says under the choice. Empty while no address is given.
pub fn note(base_url: &str) -> String {
    if base_url.trim().is_empty() {
        String::new()
    } else {
        format!("It is {}. On: your helpers may send it what they know about you. Off: they will not.", place_words(base_url))
    }
}

/// The account made from saved entry `entry_id`, as the list will name it.
pub(crate) fn account_of(saved: &[ProviderStoreEntry], entry_id: &str) -> Option<Account> {
    accounts(saved, &[], &BTreeSet::new(), &BTreeSet::new()).into_iter().find(|a| a.entry.as_deref() == Some(entry_id))
}

/// Write the choice for the account made from `entry_id`. A private address is always written as
/// shared. A cloud provider is written only when the choice is not what it would be without one.
pub fn record(path: &Path, saved: &[ProviderStoreEntry], entry_id: &str, share: bool) -> Result<(), String> {
    let account = account_of(saved, entry_id).ok_or("The provider was not found to record who may use it.")?;
    // A private address records the choice either way: it is the person's to decline.
    if account.local {
        return consent::set(path, &account.id, if share { Sharing::Share } else { Sharing::Off });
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
    fn only_this_machine_or_a_private_literal_starts_shared() {
        let none = Consent::default();
        for shared in ["http://192.168.1.20:8080/v1", "http://localhost:11434/v1", "http://10.0.0.5/v1", "http://[::1]:8080/v1"] {
            assert!(initial(shared, &none), "{shared}");
        }
        for not in ["https://api.openai.com/v1", "https://10.example.com/v1", "http://nas.local/v1", "http://169.254.169.254/v1", ""] {
            assert!(!initial(not, &none), "{not}");
        }
        assert!(initial("http://nas.local/v1", &Consent { default: Some(Sharing::Share), ..Default::default() }), "the person's own default");
        assert!(is_private("http://nas.local/v1"), "still private for the key rule");
    }

    #[test]
    fn the_words_claim_no_more_than_the_address_says() {
        assert!(place_words("http://localhost:1/v1").contains("on this computer"));
        let lan = place_words("http://10.0.0.7/v1");
        assert!(lan.contains("private network") && !lan.contains("stays"), "{lan}");
        assert!(place_words("https://api.openai.com/v1").contains("leaves this computer"));
        assert_ne!(sharing_words(true), sharing_words(false));
        assert_eq!(note(""), "");
        assert!(note("http://10.0.0.7/v1").contains("private network"));
    }

    #[test]
    fn one_check_refuses_an_address_that_hides_where_it_goes() {
        assert!(check_address("http://192.168.1.5:8080/v1").is_ok());
        for bad in ["http://evil.example\\@192.168.1.5/v1", "https://u:k@a.example/v1", "ftp://a/v1", "192.168.1.5", "http://", "http://10.0.0.5/v1?x=1", "http://10.0.0.5/v1#a", "http://10.0.0.5/{v1}"] {
            assert!(check_address(bad).is_err(), "{bad}");
        }
        assert!(!is_private("http://evil.example\\@192.168.1.5/v1"), "not private either");
    }

    #[test]
    fn adding_a_lan_provider_records_share_and_a_cloud_one_records_only_a_change() {
        let path = file("record");
        let saved = vec![entry("custom-1", "My gateway", "http://192.168.1.20:8080/v1"), entry("custom-2", "Cloud", "https://api.example.com/v1")];
        record(&path, &saved, "custom-1", true).unwrap();
        assert_eq!(consent::load(&path).sharing.get("my-gateway"), Some(&Sharing::Share));
        record(&path, &saved, "custom-1", false).unwrap();
        assert_eq!(consent::load(&path).sharing.get("my-gateway"), Some(&Sharing::Off), "the person may decline a private one");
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
