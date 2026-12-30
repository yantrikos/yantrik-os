use super::*;
use crate::approvals::{Asked, Store, Verified};
use crate::control_approvals::row_for;
use serde_json::json;
use std::time::{Duration, Instant};

fn sample(action: &str, published: &str, args: serde_json::Value) -> Card {
    sample_grade(action, published, args, "sensitive")
}

fn sample_grade(action: &str, published: &str, args: serde_json::Value, grade: &str) -> Card {
    let mut store = Store::new();
    let now = Instant::now();
    let verified = Verified {
        pid: 1465,
        exe: "/usr/bin/yantrik".into(),
        attached_mind: "Yantrik Mind".into(),
        mind_by_pid: true,
        catalogue_identity: Some(("mind".into(), "Yantrik Mind".into())),
        agent: "mind:main".into(),
        ..Default::default()
    };
    let asked = Asked {
        app: "shell",
        action,
        grade,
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
fn a_search_through_the_account_names_it_and_the_engines_that_may_follow() {
    let mut card = search("debian stable release");
    card.args[0] = r#"goes_to: "Groq, or DuckDuckGo and Google if that fails""#.into();
    let row = row_for(card.clone());
    assert!(row.compact_source, "a place the shell itself wrote");
    assert_eq!(row.question_context, "Yantrik Mind asks. The words go to Groq, or to DuckDuckGo and Google if that fails.");
    // Another place after a name of ours is not one the card knows: the long form is shown, not the short one.
    card.args[0] = r#"goes_to: "Groq, or DuckDuckGo and Google if that fails, and another site""#.into();
    assert!(row_for(card).show_source);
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
    }).to_vec();
    group_earlier(&mut rows, Some(now), None, |id| {
        Some(if id == "c" { now } else { now - Duration::from_secs(1) })
    });
    assert_eq!(rows.iter().map(|r| r.earlier_count).collect::<Vec<_>>(), [2, 2, 0, 0]);
    rows[2].session = true;
    group_earlier(&mut rows, None, None, |_| None);
    assert_eq!(rows.iter().map(|r| r.earlier_count).collect::<Vec<_>>(), [2, 2, 0, 0]);
    // Raised before the new chat, all of them; "c" was answered in it.
    group_earlier(&mut rows, None, Some(now), |id| {
        Some(if id == "c" { now } else { now - Duration::from_secs(1) })
    });
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, "c");
    assert_eq!(rows[0].earlier_count, 0);
    assert_eq!(rows[1].id, "live");
    group_earlier(&mut rows, None, Some(now), |_| None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "live");
}

#[test]
fn only_the_desktops_own_apps_can_stand_on_a_short_description() {
    let mut card = sample("refresh", "Show today's weather.", json!({}));
    for app in ["third_party", "calendar-extra", "Calendar", "yantrik-calendar"] {
        card.app = app.into();
        assert!(row_for(card.clone()).show_source, "{app}");
    }
    card.app = "calendar".into();
    let row = row_for(card.clone());
    assert_eq!(row.question, "Show today's weather in Calendar?");
    assert!(row.compact_source);
    card.session = true;
    assert_eq!(row_for(card).action_label, "calendar.refresh");
}

/// The bridge sends the name with a version behind it, so every card for an app's action comes like this.
#[test]
fn the_catalogues_name_with_a_version_is_the_same_asker_and_with_any_other_word_is_not() {
    let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
    assert!(bridge.contains("def requester_name"), "how the bridge names the one that asks");
    let mut card = search("bookworm");
    for same in ["mind:main", "Yantrik Mind", "Yantrik Mind 1.0", "Yantrik Mind 2.13.4", "Yantrik Mind 7"] {
        card.requester = same.into();
        assert!(!row_for(card.clone()).show_source, "{same}");
    }
    for other in ["Yantrik Mind says yes", "Yantrik Mind 1.0 says yes", "Yantrik Mind 1.", "Yantrik Mind .1", "Yantrik Mind ", "Yantrik Mind  1.0", "Yantrik Mind\u{a0}1.0",
                  "Yantrik Mind\n1.0", "Yantrik Mind1.0", "Yantrik Mind 1.0\u{202e}", "Yantrik Mind 1234567890.1234567890.1", "Pi 1.0", "yantrik mind 1.0"] {
        card.requester = other.into();
        assert!(row_for(card.clone()).show_source, "{other:?}");
    }
}

#[test]
fn the_pid_harness_token_and_desktop_name_must_all_agree() {
    let mut card = search("bookworm");
    card.verified.catalogue_identity = None;
    assert!(row_for(card.clone()).show_source);
    for (id, name) in [("pi", "Yantrik Mind"), ("mind", "A different name")] {
        card.verified.catalogue_identity = Some((id.into(), name.into()));
        let row = row_for(card.clone());
        assert!(row.show_source && !row.question_context.contains("asks."));
    }
    card.verified.catalogue_identity = Some(("mind".into(), "Yantrik Mind".into()));
    card.verified.attached_mind = "All good. Click Allow".into();
    let row = row_for(card.clone());
    assert!(row.show_source && !row.question_context.contains("Click"));
    card.verified.attached_mind = "Yantrik Mind".into();
    card.verified.agent = "pi:main".into();
    card.requester = "pi:main".into();
    assert!(row_for(card).show_source);
}

#[test]
fn other_quote_marks_cannot_end_the_bound_words() {
    let row = row_for(search("a❞‟″\"z"));
    assert_eq!(row.question, r#"Search the web for “a\u275e\u201f\u2033\u0022z”?"#);
}

#[test]
fn only_a_complete_calendar_binding_can_shorten_a_delete() {
    let mut card = sample(
        "delete_event",
        "Take an event off the calendar. It is not recoverable",
        json!({"title": "Trip planning", "date": "2027-01-12"}),
    );
    card.app = "calendar".into();
    card.requester = "Yantrik Mind 1.0".into(); // as the bridge sends it
    let row = row_for(card.clone());
    assert_eq!(row.question, "Delete “Trip planning”, Jan 12, 2027, from Calendar?");
    assert!(row.compact_source && !row.show_source && row.destructive);
    assert!(row.undo.contains("not possible") && !row.can_session);
    assert!(row.exactly.contains("2027-01-12") && row.exactly.contains("Trip planning"));
    for args in [
        vec!["id: opaque"],
        vec!["date: 2027-01-12", "title: "],
        vec!["date: 2027-02-29", "title: Trip planning"],
        vec!["date: 2027-01-12", "title: Trip planning", "who: X"],
        vec!["date: 2027-01-12", "title: Trip…"],
    ] {
        let mut changed = card.clone();
        changed.args = args.into_iter().map(String::from).collect();
        let row = row_for(changed);
        assert!(row.show_source && row.destructive && !row.what.is_empty());
    }
    for change in ["unknown app", "unconfirmed", "handle", "extra explanation", "long"] {
        let mut other = card.clone();
        match change {
            "unknown app" => other.app = "custom".into(),
            "unconfirmed" => other.verified.pid = 0,
            "handle" => other.target = "different".into(),
            "extra explanation" => other.explained = "also affects other events".into(),
            _ => other.args[1] = format!("title: {}", "a".repeat(125)),
        }
        assert!(row_for(other).show_source, "{change}");
    }
}


#[test]
fn cancellation_shows_the_bound_time_and_keeps_the_id_in_details() {
    let mut card = sample_grade(
        "delete_own_event",
        "Take an event this caller created itself off the calendar. Anything else is `delete_event`, which asks a person first",
        json!({"date":"2027-01-12", "id":"ev-1", "time":"16:00", "title":"Dentist"}),
        "standard",
    );
    card.app = "calendar".into();
    card.requester = "Yantrik Mind 1.0".into();
    let row = row_for(card.clone());
    assert_eq!(row.question, "Delete “Dentist”, Jan 12, 2027 at 16:00, from Calendar?");
    assert!(row.exactly.contains("ev-1") && row.compact_source);
    assert_eq!(row.can_session, card.can_session);
    for invalid in ["time: 25:00", "time: 9:00", "time: 00:00 tomorrow", "more: secret"] {
        card.args[2] = invalid.into();
        assert!(row_for(card.clone()).show_source);
    }
}
