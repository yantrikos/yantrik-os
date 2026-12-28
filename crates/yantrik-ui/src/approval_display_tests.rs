use super::*;
use crate::approvals::{Asked, Store, Verified};
use crate::control_approvals::row_for;
use serde_json::json;
use std::time::{Duration, Instant};

fn sample(action: &str, published: &str, args: serde_json::Value) -> Card {
    let mut store = Store::new();
    let now = Instant::now();
    let verified = Verified {
        pid: 1465,
        exe: "/usr/bin/yantrik".into(),
        attached_mind: "Yantrik Mind".into(),
        mind_by_pid: true,
        agent: "mind:main".into(),
        ..Default::default()
    };
    let asked = Asked {
        app: "shell",
        action,
        grade: "sensitive",
        purpose: "A caller-written title",
        published,
        target: "",
        explained: "",
    };
    store.raise("mind:main", verified, asked, args, now, "16:17").unwrap();
    store.pending(now).remove(0)
}

fn search(words: &str) -> Card {
    sample(
        SEARCH_QUESTION,
        SEARCH_QUESTION_PURPOSE,
        json!({
            "words": json!(words).to_string(),
            "goes_to": "\"DuckDuckGo, and Google if that fails\""
        }),
    )
}

#[test]
fn the_question_and_the_record_name_the_bound_search() {
    let row = row_for(search("debian stable release"));
    assert_eq!(row.question, "Search the web for “debian stable release”?");
    assert_eq!(
        row.question_context,
        "Yantrik Mind asks. The words go to DuckDuckGo, or to Google if that fails."
    );
    assert_eq!(row.action_label, "Search the web");
    assert!(row.compact_source && !row.show_source);
    assert!(row.exactly.contains("words: ") && row.exactly.contains("goes_to: "));
    assert!(!row.destructive && row.undo.is_empty() && row.warning.is_empty());
    assert_eq!(row.confirm_label, "Allow once");
    assert!(!row.can_session && !row.age_text.is_empty());
}

#[test]
fn a_private_search_names_only_its_own_destination() {
    let mut card = search("example");
    card.args[0] = r#"goes_to: "your SearXNG""#.into();
    let row = row_for(card.clone());
    assert!(row.compact_source);
    assert_eq!(row.question_context, "Yantrik Mind asks. The words go to your SearXNG.");
    card.args[0] = r#"goes_to: "your SearXNG and another site""#.into();
    let row = row_for(card);
    assert!(row.show_source && row.exactly.contains("another site"));
}

#[test]
fn the_last_word_and_visible_escapes_reach_the_title() {
    let words = format!("{}“quote”\n\\n\u{202e}last", "long ".repeat(36));
    let row = row_for(search(&words));
    assert!(row.question.ends_with(r"\u201cquote\u201d\n\\n<U+202E>last”?"));
    assert!(!row.question.contains('\n'));
    assert!(!row.question.contains("caller-written"));
}

#[test]
fn address_and_reason_stay_whole() {
    let address = "https://example.org/a/long/path/index.html?x=1&next=%2Fother#top";
    let row = row_for(sample(
        FETCH_QUESTION,
        FETCH_QUESTION_PURPOSE,
        json!({
            "address": json!(address).to_string(),
            "why_you_are_asked": "\"it is not one of the results shown for the last search\""
        }),
    ));
    assert_eq!(row.question, "Read this page?");
    assert!(row.question_context.contains(address));
    assert!(row.question_context.contains("not one of the results"));
    assert!(row.compact_source && !row.destructive);
    let unknown = row_for(sample(
        FETCH_QUESTION,
        FETCH_QUESTION_PURPOSE,
        json!({
            "address": json!(address).to_string(),
            "why_you_are_asked": "\"the caller chose a different reason\""
        }),
    ));
    assert!(unknown.show_source && unknown.question_context.is_empty());
    assert!(unknown.exactly.contains("different reason"));
}

#[test]
fn source_is_open_when_the_identity_does_not_hold() {
    let mut card = search("example");
    card.verified.pid = 0;
    assert!(row_for(card).show_source);
    let mut card = search("example");
    card.requester = "someone else".into();
    let row = row_for(card);
    assert!(row.show_source && !row.compact_source);
    assert!(!row.question_context.contains("someone else"));
    let mut card = search("example");
    card.verified.discrepancies.push("The caller gave a different grade".into());
    assert!(row_for(card).show_source);
}

#[test]
fn incomplete_extra_or_unrecognised_rows_never_get_the_short_card() {
    for change in ["missing", "extra", "malformed", "different app", "dangerous"] {
        let mut card = search("a search");
        match change {
            "missing" => {
                card.args.pop();
            }
            "extra" => card.args.push("more: something".into()),
            "malformed" => card.args[1] = "words: not quoted".into(),
            "different app" => card.app = "other".into(),
            _ => card.grade = "dangerous".into(),
        }
        let row = row_for(card);
        assert!(row.show_source && !row.compact_source && row.destructive, "{change}");
        assert!(!row.what.is_empty());
    }
}

#[test]
fn app_words_lead_and_deletion_keeps_its_warning() {
    let basic = row_for(sample("sync_now", "Refresh the calendar.", json!({})));
    assert_eq!(basic.question, "Refresh the calendar?");
    assert!(basic.compact_source);
    let mut event = sample(
        "delete_event",
        "Delete an event. It cannot be undone.",
        json!({"event": "Trip planning"}),
    );
    event.app = "calendar".into();
    let deletion = row_for(event);
    assert!(deletion.show_source && deletion.destructive);
    assert_eq!(deletion.confirm_label, "Delete event");
    assert_eq!(deletion.question_context, deletion.exactly);
    assert!(deletion.undo.contains("not possible") && deletion.exactly.contains("Trip planning"));
}

#[test]
fn history_keeps_current_decisions_and_pending_cards_in_reach() {
    let now = Instant::now();
    let mut rows = ["a", "b", "c", "live"].map(|id| crate::ApprovalRequest {
        id: id.into(),
        decision: if id == "live" { "" } else { "allowed" }.into(),
        ..Default::default()
    });
    group_earlier(&mut rows, Some(now), |id| {
        Some(if id == "c" { now } else { now - Duration::from_secs(1) })
    });
    assert_eq!(rows.each_ref().map(|r| r.earlier_count), [2, 2, 0, 0]);
    group_earlier(&mut rows, None, |_| None);
    assert_eq!(rows.each_ref().map(|r| r.earlier_count), [3, 3, 3, 0]);
}
