//! 8. Nothing the ingestion makes is shown, told, raised or prepared yet.


use crate::agenda::store::{self, NewEntry};
use crate::agenda::{describe, prepare, told, Kind, NextStep, State};
use crate::agenda::salience::UrgencyFn;

use super::test_support::*;
use super::take;

fn own_task(c: &rusqlite::Connection) {
    // One of the person's own things, so `told` and `describe` have something to say.
    store::upsert(
        c,
        &NewEntry {
            source: "task_queue", source_id: "1".into(), kind: Kind::Task, title: "Water the plants".into(),
            title_public: true, state: State::Open, next_step: NextStep::Code, urgency: UrgencyFn::Constant { value: 0.9 },
            due_at: None, confidence: 1.0, hold_until: 0.0, created_at: Some(NOW - 10.0),
        },
        NOW,
    )
    .unwrap();
}

#[test]
fn ten_mails_are_not_told_not_shown_not_raised_and_not_prepared() {
    let c = mem();
    prepare::migrate(&c).unwrap();
    own_task(&c);
    let when = |_t: f64| "soon".to_string();
    let told_before = told(&c, NOW, ON, when).map(|t| t.text);
    assert!(told_before.is_some());
    let top_before = describe(&c, NOW).unwrap()["top"].clone();
    let moments_before = describe(&c, NOW).unwrap()["moments"].clone();

    let batch: Vec<_> = (0..10).map(|i| sig(&format!("m{i}"), &format!("g{i}"))).collect();
    assert_eq!(take(&c, NOW, ON, &batch).unwrap().len(), 10);
    // A reviewed one waits for the person, not a model, and is just as quiet.
    let mut review = sig("r", "g-r");
    review.needs_review = true;
    take(&c, NOW, ON, &[review]).unwrap();

    let d = describe(&c, NOW).unwrap();
    assert_eq!(d["by_kind"]["mail"], 11, "they are in the agenda");
    assert_eq!(told(&c, NOW, ON, when).map(|t| t.text), told_before);
    assert_eq!(d["top"], top_before);
    for e in d["top"].as_array().unwrap() {
        assert_ne!(e["kind"], "mail");
    }
    assert_eq!(d["moments"], moments_before);
    assert!(prepare::candidates(&c, NOW, ON, true).unwrap().is_empty());
    assert!(prepare::waiting(&c).unwrap().is_empty());
    assert!(crate::agenda::ranked(&c, NOW, 50).unwrap().iter().all(|(e, _)| e.kind != Kind::Mail));
    // The inert rule is the state: a mail entry the person has since opened is ranked like any other.
    let id = store::find(&c, "mail", &sid("g0")).unwrap().unwrap().id;
    store::open(&c, id, NOW + 1.0).unwrap();
    assert!(crate::agenda::ranked(&c, NOW + 2.0, 50).unwrap().iter().any(|(e, _)| e.kind == Kind::Mail));
}

/// Review 4: a whole tick (gather and the senses) leaves the mail rows as they were, column for column.
#[test]
fn a_whole_tick_leaves_mail_alone() {
    let c = mem();
    let batch: Vec<_> = (0..10).map(|i| sig(&format!("m{i}"), &format!("g{}", i % 4))).collect();
    take(&c, NOW, ON, &batch).unwrap();
    let before = snapshot(&c);
    let report = crate::agenda::tick(&c, NOW + 3600.0, ON, || Some(Vec::new()), None).unwrap();
    assert!(report.is_some(), "the tick ran");
    assert_eq!(snapshot(&c), before);
}
