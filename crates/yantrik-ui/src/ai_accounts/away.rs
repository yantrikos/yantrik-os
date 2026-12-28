//! A service that could not be reached when its models were listed is looked at again (#2118): a home server that starts after the desktop,
//! Wi-Fi that takes its time. A few times by itself, further and further apart, and then when the person opens the chat or the model menu;
//! never for ever.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bridge::CompanionBridge;

/// How long after a listing that found a service away it is asked again, in seconds; each service has these four.
const AFTER: [u64; 4] = [15, 45, 120, 300];
/// An opened menu looks again at most this often.
const OPENED: Duration = Duration::from_secs(10);

/// How often each account that is away was asked again already.
static TRIES: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
/// One wait at a time, whoever asked for the listing before it.
static WAITS: AtomicBool = AtomicBool::new(false);
static LISTED: Mutex<Option<Instant>> = Mutex::new(None);

fn away() -> Vec<String> {
    super::catalogue().accounts.into_iter().filter(|a| a.away).map(|a| a.account).collect()
}

/// The wait before those that are `away` are asked again, counted for each; `None` when all of them had their tries. One that is back
/// begins anew the next time.
fn next(tries: &mut BTreeMap<String, usize>, away: &[String]) -> Option<Duration> {
    tries.retain(|id, _| away.contains(id));
    let pause = away.iter().filter_map(|id| AFTER.get(tries.get(id).copied().unwrap_or(0))).min()?;
    for id in away {
        *tries.entry(id.clone()).or_default() += 1;
    }
    Some(Duration::from_secs(*pause))
}

/// Whether opening the chat or the menu looks again.
fn on_opening(away: bool, since: Option<Duration>) -> bool {
    away && since.is_none_or(|s| s >= OPENED)
}

/// A listing ended, on its own thread.
pub(super) fn after_a_listing(bridge: &Arc<CompanionBridge>) {
    *LISTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    if WAITS.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(pause) = next(&mut TRIES.lock().unwrap_or_else(|e| e.into_inner()), &away()) else {
        WAITS.store(false, Ordering::SeqCst);
        return;
    };
    let bridge = bridge.clone();
    let started = std::thread::Builder::new().name("ai-accounts-away".into()).spawn(move || {
        std::thread::sleep(pause);
        WAITS.store(false, Ordering::SeqCst);
        // With the vault shut the keys cannot be read, and its opening lists every account anyway.
        if !away().is_empty() && !super::WAITING_FOR_THE_VAULT.load(Ordering::SeqCst) {
            super::refresh_some(bridge, true);
        }
    });
    if started.is_err() {
        WAITS.store(false, Ordering::SeqCst);
    }
}

/// The person opened the chat or the model menu.
pub(crate) fn look_again(bridge: &Arc<CompanionBridge>) {
    let since = LISTED.lock().unwrap_or_else(|e| e.into_inner()).map(|at| at.elapsed());
    if super::read() && on_opening(!away().is_empty(), since) {
        super::refresh_some(bridge.clone(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{account::{Account, Source}, models::{build, AccountModels}};
    use super::*;
    use crate::wire::provider_models::{parse_models, ListError};

    fn home() -> Account {
        let entry: crate::wire::settings::ProviderStoreEntry = serde_json::from_value(serde_json::json!({
            "id": "home", "name": "Home", "model": "", "base_url": "http://127.0.0.1:9/v1", "provider_type": "custom", "auth_type": "none",
            "is_primary": true, "is_fallback": false
        }))
        .unwrap();
        let list = super::super::account::accounts(&[entry], &[], &Default::default(), &Default::default());
        list.into_iter().find(|a| a.source != Source::Free).unwrap()
    }

    fn names(a: &AccountModels) -> Vec<&str> {
        a.models.iter().map(|m| m.model.as_str()).collect()
    }

    #[test]
    fn a_service_that_is_away_keeps_the_models_it_had_and_one_that_refuses_does_not() {
        let a = home();
        let had = build(&a, &[], Some(parse_models(r#"{"data":[{"id":"one"},{"id":"two"}]}"#)));
        assert!(!had.away);
        let gone = |e| {
            let mut now = build(&a, &[], Some(Err(e)));
            if now.away {
                now.keep(&had);
            }
            now
        };
        let host = || "home".to_string();
        for e in [ListError::Unreachable { host: host() }, ListError::TimedOut { host: host() }, ListError::Status(503)] {
            let now = gone(e.clone());
            assert!(now.away && matches!(now.listing, super::super::models::Listing::Failed(_)), "{e:?}");
            assert_eq!(names(&now), ["one", "two"], "{e:?}");
        }
        for e in [ListError::KeyRefused, ListError::NoModelList, ListError::Status(400), ListError::NotAList, ListError::BadUrl] {
            let now = gone(e.clone());
            assert!(!now.away && now.models.is_empty(), "{e:?}");
        }
        // Away twice: still the same, once each. Another address: nothing is carried over.
        let mut twice = build(&a, &[], Some(Err(ListError::Unreachable { host: host() })));
        twice.keep(&gone(ListError::Unreachable { host: host() }));
        assert_eq!(names(&twice), ["one", "two"]);
        let mut moved = build(&Account { base_url: "http://127.0.0.1:10/v1".into(), ..a.clone() }, &[], Some(Err(ListError::Unreachable { host: host() })));
        moved.keep(&had);
        assert!(moved.models.is_empty());
    }

    /// An encrypted machine lists first with its vault shut, and Wi-Fi can come later than the password.
    #[test]
    fn a_shut_vault_and_then_a_service_that_is_away_leave_the_models() {
        use super::super::{list_one, set_listing_for_test, store::Catalogue};
        let _h = crate::test_home::Home::new("away_vault");
        let entry: crate::wire::settings::ProviderStoreEntry = serde_json::from_value(serde_json::json!({
            "id": "claude", "name": "Claude", "model": "", "base_url": "http://127.0.0.1:9/v1", "provider_type": "custom", "auth_type": "bearer",
            "is_primary": true, "is_fallback": false, "api_key_ref": "vault:saved:claude"
        }))
        .unwrap();
        let saved = vec![entry];
        let a = super::super::account::accounts(&saved, &[], &Default::default(), &Default::default()).remove(0);
        let mut last = build(&a, &[], Some(parse_models(r#"{"data":[{"id":"one"}]}"#)));
        for key in [None, Some("k".to_string())] {
            set_listing_for_test(vec![a.clone()], Catalogue { accounts: vec![last], at: 1 });
            let (now, waits) = list_one(&a, &saved, &|_| key.clone());
            assert_eq!((names(&now), waits, now.away), (vec!["one"], key.is_none(), key.is_some()), "{:?}", now.listing);
            last = now;
        }
        set_listing_for_test(vec![], Default::default());
    }

    #[test]
    fn it_is_looked_at_again_a_few_times_and_not_for_ever() {
        let mut tries = BTreeMap::new();
        let mut ask = |away: &[&str]| next(&mut tries, &away.iter().map(|s| s.to_string()).collect::<Vec<_>>()).map(|d| d.as_secs());
        let waits: Vec<_> = (0..6).map(|_| ask(&["off"])).collect();
        assert_eq!(waits, [Some(15), Some(45), Some(120), Some(300), None, None]);
        assert_eq!(ask(&["off", "home"]), Some(15), "one that is off for good takes no tries from another");
        assert_eq!(ask(&["off", "home"]), Some(45));
        assert_eq!(ask(&["off"]), None);
        assert_eq!(ask(&["home"]), Some(15), "one that was back begins anew");
        assert_eq!(ask(&[]), None);
        assert!(on_opening(true, None) && on_opening(true, Some(OPENED)));
        assert!(!on_opening(true, Some(Duration::from_secs(9))) && !on_opening(false, None));
        // Where it is asked for: at the end of a listing, and when the chat or the menu opens.
        assert!(include_str!("mod.rs").contains("away::after_a_listing(&bridge);"));
        assert!(include_str!("../forward_question.rs").contains("away::look_again(bridge)"));
        assert!(include_str!("../picker/mod.rs").contains("away::look_again(&b)"));
    }
}
