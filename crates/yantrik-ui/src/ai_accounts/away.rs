//! A service that could not be reached when its models were listed is looked at again (#2118): a home server that starts after the desktop,
//! Wi-Fi that takes its time. A few times by itself, further and further apart, and then when the person opens the chat or the model menu;
//! never for ever.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bridge::CompanionBridge;

/// How long after a listing that found a service away the next one runs, in seconds.
const AFTER: [u64; 4] = [15, 45, 120, 300];
/// An opened menu looks again at most this often.
const OPENED: Duration = Duration::from_secs(10);

static TRIES: AtomicUsize = AtomicUsize::new(0);
/// One wait at a time, whoever asked for the listing before it.
static WAITS: AtomicBool = AtomicBool::new(false);
static LISTED: Mutex<Option<Instant>> = Mutex::new(None);

fn any() -> bool {
    super::catalogue().accounts.iter().any(|a| a.away)
}

/// The wait before the next listing, when a service is away and there were `tries` of them already.
fn wait(away: bool, tries: usize) -> Option<Duration> {
    AFTER.get(tries).filter(|_| away).map(|s| Duration::from_secs(*s))
}

/// Whether opening the chat or the menu looks again.
fn on_opening(away: bool, since: Option<Duration>) -> bool {
    away && since.is_none_or(|s| s >= OPENED)
}

/// A listing ended, on its own thread.
pub(super) fn after_a_listing(bridge: &Arc<CompanionBridge>) {
    *LISTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let away = any();
    if !away {
        TRIES.store(0, Ordering::SeqCst);
        return;
    }
    let Some(pause) = wait(away, TRIES.load(Ordering::SeqCst)) else { return };
    if WAITS.swap(true, Ordering::SeqCst) {
        return;
    }
    TRIES.fetch_add(1, Ordering::SeqCst);
    let bridge = bridge.clone();
    let started = std::thread::Builder::new().name("ai-accounts-away".into()).spawn(move || {
        std::thread::sleep(pause);
        WAITS.store(false, Ordering::SeqCst);
        if any() {
            super::refresh(bridge);
        }
    });
    if started.is_err() {
        WAITS.store(false, Ordering::SeqCst);
    }
}

/// The person opened the chat or the model menu.
pub(crate) fn look_again(bridge: &Arc<CompanionBridge>) {
    let since = LISTED.lock().unwrap_or_else(|e| e.into_inner()).map(|at| at.elapsed());
    if super::read() && on_opening(any(), since) {
        super::refresh(bridge.clone());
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
            now.keep(&had);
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
        // Back again: its own list, and what it no longer has goes.
        let mut back = build(&a, &[], Some(parse_models(r#"{"data":[{"id":"two"}]}"#)));
        back.keep(&twice);
        assert_eq!((names(&back), back.away), (vec!["two"], false));
    }

    #[test]
    fn it_is_looked_at_again_a_few_times_and_not_for_ever() {
        let waits: Vec<_> = (0..6).map(|n| wait(true, n).map(|d| d.as_secs())).collect();
        assert_eq!(waits, [Some(15), Some(45), Some(120), Some(300), None, None]);
        assert_eq!(wait(false, 0), None);
        assert!(on_opening(true, None) && on_opening(true, Some(OPENED)));
        assert!(!on_opening(true, Some(Duration::from_secs(9))) && !on_opening(false, None));
        // Where it is asked for: at the end of a listing, and when the chat or the menu opens.
        assert!(include_str!("mod.rs").contains("away::after_a_listing(&bridge);"));
        assert!(include_str!("../forward_question.rs").contains("away::look_again(bridge)"));
        assert!(include_str!("../picker/mod.rs").contains("away::look_again(&b)"));
    }
}
