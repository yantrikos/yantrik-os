//! The Model menu's header when every model is held back for one reason (#1042).

use super::menu::{model_rows, ModelRow};
use super::tests::{fixture, mind};
use crate::ai_accounts::account::Account;
use crate::ai_accounts::consent::{off_for_every_account, Consent, Sharing};
use crate::ai_accounts::store::Catalogue;

/// The fixture without its account on the local network: cloud accounts only.
fn cloud_only(keep: &[&str]) -> (Catalogue, Vec<Account>) {
    let (mut catalogue, accounts) = fixture();
    catalogue.accounts.retain(|g| keep.is_empty() && g.account != "home" || keep.contains(&g.account.as_str()));
    (catalogue, accounts)
}

fn rows_for(catalogue: &Catalogue, accounts: &[Account], consent: &Consent, private_mode: bool) -> Vec<ModelRow> {
    model_rows(&mind("mind", true, true), catalogue, accounts, consent, private_mode, "", &[], "")
}

#[test]
fn only_private_mode_keeps_a_banner_and_sharing_never_sends_people_to_settings() {
    let (catalogue, accounts) = cloud_only(&["openai"]);
    for consent in [Consent::default(), Consent { lane: Some("home/qwen3:8b".into()), ..Consent::default() }] {
        let rows = rows_for(&catalogue, &accounts, &consent, false);
        assert!(rows.iter().all(|r| !r.disabled && r.kind != "banner"));
        assert_eq!(rows.iter().filter(|r| r.kind == "action").map(|r| r.fix).collect::<Vec<_>>(), ["add-account"]);
        let private = rows_for(&catalogue, &accounts, &consent, true);
        assert!(private[0].name.starts_with("Private mode is on"));
        assert!(private.iter().filter(|r| r.kind == "model").all(|r| r.disabled && r.fix.is_empty()));
    }
}

#[test]
fn the_lens_cause_is_sharing_off_for_every_account_that_lists_a_model() {
    let (cloud, accounts) = cloud_only(&[]);
    assert!(off_for_every_account(&cloud, &accounts, &Consent::default(), false));
    let shared = Consent { sharing: [("openai".to_string(), Sharing::Share)].into_iter().collect(), ..Consent::default() };
    assert!(!off_for_every_account(&cloud, &accounts, &shared, false));
    let (all, accounts) = fixture();
    assert!(!off_for_every_account(&all, &accounts, &Consent::default(), false), "a model on the local network is usable");
    assert!(!off_for_every_account(&Catalogue::default(), &accounts, &Consent::default(), false), "no models is not a consent matter");
}

#[test]
fn the_lens_does_not_blame_sharing_when_a_lane_is_kept_or_private_mode_is_the_cause() {
    let (cloud, accounts) = cloud_only(&[]);
    let lane = Consent { lane: Some("home/qwen3:8b".into()), ..Consent::default() };
    assert!(!off_for_every_account(&cloud, &accounts, &lane, false), "a private lane is a way through");
    assert!(!off_for_every_account(&cloud, &accounts, &Consent::default(), true), "Private mode explains it, not sharing");
    // A lane naming no local account is not a lane.
    let stray = Consent { lane: Some("nowhere/x".into()), ..Consent::default() };
    assert!(off_for_every_account(&cloud, &accounts, &stray, false));
}
