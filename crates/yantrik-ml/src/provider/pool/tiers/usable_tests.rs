use super::*;
use crate::provider::pool::tiers::usable::{start_free_tier, usable_tiers};

/// A tier with only these limits (leaked: a test's few limits live for the process, as the real
/// table's do).
fn with(limits: &[Limit]) -> FreeTier {
    FreeTier { limits: Box::leak(limits.to_vec().into_boxed_slice()), ..*tier("groq").unwrap() }
}

#[test]
fn the_floor_is_ten_requests_an_hour_and_the_edge_is_in() {
    assert_eq!(MIN_REQUESTS_PER_HOUR, 10);
    assert!(with(&[rph(10, PerAccount)]).is_usable());
    assert!(!with(&[rph(9, PerAccount)]).is_usable());
    // A window under an hour is scaled up to it: 1 a minute is 60 an hour; 10 in 30 minutes is 20.
    assert!(with(&[rpm(1, PerAccount)]).is_usable());
    assert_eq!(with(&[rpm(2, PerModel)]).requests_per_hour(), Some(120));
    let half_hour = Limit { reset: Reset::Rolling(1800), ..rph(5, PerAccount) };
    assert_eq!(with(&[half_hour]).requests_per_hour(), Some(10));
}

#[test]
fn a_longer_window_counts_whole_because_it_can_be_spent_inside_an_hour() {
    assert!(with(&[rpd(10, PerAccount)]).is_usable());
    assert!(!with(&[rpd(9, PerAccount)]).is_usable());
    assert!(!with(&[rpy(1, PerAccount)]).is_usable());
    assert!(with(&[rpy(10, PerAccount)]).is_usable());
}

#[test]
fn the_smallest_request_limit_rules_and_tokens_and_unpublished_do_not() {
    assert!(!with(&[rpm(30, PerAccount), rpd(5, PerAccount)]).is_usable(), "a spent day rules out a roomy minute");
    assert!(with(&[tpm(1, PerAccount), tpd(1, PerAccount)]).is_usable(), "token limits are not request limits");
    assert!(with(&[]).is_usable(), "an unpublished limit is learned from refusals, not guessed");
    assert_eq!(with(&[]).requests_per_hour(), None);
}

#[test]
fn ovh_says_its_live_limit_and_is_not_usable() {
    let ovh = tier("ovh").unwrap();
    assert_eq!(ovh.requests_per_hour(), Some(1));
    assert!(!ovh.is_usable());
    assert_eq!(ovh.limits.first().and_then(allows_words).as_deref(), Some("1 request a year"));
    assert!(ovh.note.contains("1 request a year"), "{}", ovh.note);
    assert!(!ovh.is_tight(), "it is not offered at all, so it is not a tight account either");
}

#[test]
fn every_other_tier_stays_usable_and_ovh_is_the_only_one_out() {
    let out: Vec<&str> = FREE_TIERS.iter().filter(|t| !t.is_usable()).map(|t| t.id).collect();
    assert_eq!(out, ["ovh"]);
    assert_eq!(usable_tiers().count(), FREE_TIERS.len() - 1);
}

#[test]
fn no_keyless_tier_that_does_not_train_qualifies_for_start_free_today() {
    assert!(start_free_tier().is_none(), "{:?}", start_free_tier().map(|t| t.id));
    // Before the change it was OVH alone: keyless, non-training. That is what the rule removed.
    let keyless_private: Vec<&str> = FREE_TIERS.iter().filter(|t| !t.needs_key && !t.trains_on_prompts).map(|t| t.id).collect();
    assert_eq!(keyless_private, ["ovh"]);
}
