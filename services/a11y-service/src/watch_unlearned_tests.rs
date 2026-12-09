//! A window signal the service has received and not yet acted on keeps the model from being
//! shown whole (#1257 round 10, P3).

use super::*;

/// What the reader does for each signal it queues.
fn queued(sight: &Sight, raw: &Raw) {
    if raw.is_window() {
        sight.tally().unlearned.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn complete(sight: &Sight) -> bool {
    sight.now()["complete"] == true
}

#[test]
fn complete_is_never_true_while_a_queued_dialog_is_not_in_the_model() {
    let fake = Fake::default();
    fake.apps.borrow_mut().push(":1.9".into());
    fake.silent.borrow_mut().push(":1.50".into());
    with(&fake, never_private, |watcher, sight| {
        follow(watcher, Vec::new());
        shown(watcher);
        assert!(complete(sight), "whole before the flood");
        // A flood of focus signals from objects that never answer, then the dialog's create
        // behind them, all already read from the bus.
        let dialog = key(":1.9", 7);
        fake.knows_window(dialog.clone(), info(7, "Confirm"));
        let mut raws: Vec<Raw> = (0..400).map(|n| Raw::Focused(key(":1.50", n))).collect();
        raws.push(Raw::Created(dialog.clone()));
        for raw in &raws {
            queued(sight, raw);
        }
        for (taken, raw) in raws.into_iter().enumerate() {
            assert!(!complete(sight), "not whole after {taken} signals while the dialog is still queued");
            let last = matches!(raw, Raw::Created(_));
            watcher.take(raw);
            watcher.flush();
            shown(watcher);
            if last {
                break;
            }
        }
        assert!(sight.screen().knows(&dialog), "the dialog is learned");
        assert!(complete(sight), "whole again once nothing is queued");
    });
}
