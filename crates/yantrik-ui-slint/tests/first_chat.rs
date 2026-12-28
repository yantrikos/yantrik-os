//! Boundaries between the provider, sharing, checks and the first chat (#2059).
#[test]
fn sharing_can_open_while_the_proven_pick_is_being_saved() {
    let wire = include_str!("../../yantrik-ui/src/wire/onboarding.rs");
    let save = wire.split_once("impl Saving {").unwrap().1.split_once("impl Drop").unwrap().0;
    assert!(save.contains("ui.set_fr_step(3)"), "sharing still waits for the catalogue");
    assert!(save.contains("ATTEMPTS.current(attempt)") && save.contains("this-computer"));
    let page = include_str!("../ui/onboarding_first_run.slint");
    let sharing = page.split_once("if root.step == 3 : VerticalLayout").unwrap().1
        .split_once("if root.step == 4 : VerticalLayout").unwrap().0;
    assert!(sharing.contains("enabled: root.connect-status == \"connected\""),
        "checks and installer handover must wait for the real pick");
    let changed = page.split_once("changed connect-status =>").unwrap().1.split_once("\n    }").unwrap().0;
    assert!(changed.contains("pick-failed") && changed.contains("attention") && changed.contains("root.step = 2"),
        "return to the error and retry on failure");
}

#[test]
fn starter_buttons_belong_only_to_the_empty_chat() {
    let lens = include_str!("../ui/components/intent_lens.slint");
    assert!(lens.contains("root.messages.length == 0 && !root.deciding : ChatEmpty"));
    assert!(!lens.contains("root.first-run-offers"), "tasks still occupy the conversation after Send");
    assert!(lens.contains("root.first-run-retry()") && lens.contains("root.first-run-done()"));
}
