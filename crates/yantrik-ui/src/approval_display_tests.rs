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
    assert_eq!(row.question.as_str(), deletion(&card, true, chrono::Local::now().date_naive()).unwrap());
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
    assert_eq!(deletion(&card, true, today).unwrap(), "Delete “Trip planning” on Tuesday, 12 January 2027?");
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
    let today = chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    assert_eq!(deletion(&card, false, today).unwrap(), "Delete “Dentist” on Tuesday, 12 January at 16:00?");
    assert_eq!(row.question.as_str(), deletion(&card, false, chrono::Local::now().date_naive()).unwrap());
    assert!(row.exactly.contains("ev-1") && row.compact_source);
    assert_eq!(row.can_session, card.can_session);
    // As the real card comes: with Calendar's own name for the id (seen on a test machine, where the question was not plain).
    let plain = row.question.clone();
    card.target = "id ev-1 is “Dentist, Tue 12 Jan 16:00”".into();
    assert_eq!(row_for(card.clone()).question, plain);
    assert!(row_for(card.clone()).compact_source);
    // The id is another event than the one that the call names: the person sees everything.
    for other in ["id ev-1 is “Lunch with Asha, Tue 12 Jan 12:00”", "title Dentist is “Dentist”", "Dentist"] {
        card.target = other.into();
        assert!(deletion(&card, false, today).is_none(), "{other}");
    }
    card.target = String::new();
    for invalid in ["time: 25:00", "time: 9:00", "time: 00:00 tomorrow", "more: secret"] {
        card.args[2] = invalid.into();
        assert!(row_for(card.clone()).show_source);
    }
}

#[test]
fn the_command_card_and_its_record_describe_a_command() {
    let mut card = of("shell", "agent_run", json!({"command": "date"}));
    card.open_ended = true;
    let row = row_for(card);
    assert_eq!(row.question, "Run this command?");
    assert!(!row.compact_source);
    assert_eq!(crate::assistant_words::unanswered_line("shell", "agent_run", ""), "You didn’t answer: run a command");
    assert!(row.command.contains("date"));
    println!("{} — {}", row.question, row.command);
}

#[test]
fn showing_an_address_names_the_persons_browser_and_keeps_the_whole_address() {
    let url = "https://en.wikipedia.org/wiki/Saturn";
    let row = row_for(of("shell", "show_web_page", json!({"url": url})));
    assert_eq!(row.question, "Open en.wikipedia.org/wiki/Saturn in your browser?");
    assert!(row.question_context.contains(url));
    println!("{}", row.question);
    let own = row_for(of("browser", "go", json!({"url": url})));
    assert!(own.question.contains("its own browser"));
}

fn of(app: &str, action: &str, args: serde_json::Value) -> Card {
    let mut card = sample(action, "Whatever the app says first. And more.", args);
    card.app = app.into();
    card
}

#[test]
fn the_same_page_by_whole_name_or_folder_has_the_same_question() {
    for args in [json!({"name": "~/site/index.html"}), json!({"parent": "~/site", "name": "index.html"})] {
        let row = row_for(of("shell", "files_open", args));
        assert_eq!(row.question, "Open “index.html” in your browser?");
        assert!(row.question_context.contains("~/site/index.html"));
        println!("{}", row.question);
    }
}

#[test]
fn showing_a_page_asks_in_plain_words_and_keeps_the_binding_in_view() {
    let row = row_for(of("shell", "files_open", json!({"path": "~/lisbon.html"})));
    assert_eq!(row.question, "Open “lisbon.html” in your browser?");
    assert_eq!(row.question_context, format!("Yantrik Mind asks.\n~/lisbon.html\n{}", yantrik_shell_core::show_file::PAGE_CARD_LINE));
    assert!(row.compact_source && row.exactly.contains("~/lisbon.html"));
    assert_eq!(row.confirm_label, "Allow once");
    assert!(!row.destructive && !row.question.contains("Whatever"));
    let row = row_for(of("shell", "files_open", json!({"path": "~/photo.jpg"})));
    assert_eq!(row.question, "Open “photo.jpg”?");
    assert_eq!(row.question_context, "Yantrik Mind asks.\n~/photo.jpg");
}

#[test]
fn a_caller_that_could_not_be_confirmed_gets_the_facts_and_no_name() {
    let mut card = of("shell", "files_open", json!({"path": "~/lisbon.html"}));
    card.verified.mind_by_pid = false;
    let row = row_for(card);
    assert_eq!(row.question, "Open “lisbon.html” in your browser?");
    assert!(row.question_context.starts_with("~/lisbon.html\n"), "{}", row.question_context);
    assert!(!row.question_context.contains("asks"));
    assert!(!row.compact_source, "the long form stays under it");
}

#[test]
fn a_call_not_understood_whole_keeps_the_card_it_had() {
    for args in [json!({"name": "lisbon.html"}), json!({"path": "~/lisbon.html", "parent": "~/x"}), json!({"path": "lisbon.html"})] {
        let row = row_for(of("shell", "files_open", args.clone()));
        assert!(!row.question.starts_with("Open “"), "{args}: {}", row.question);
    }
}

#[test]
fn the_minds_own_browser_asks_for_a_file_and_for_an_address() {
    let row = row_for(of("browser", "go", json!({"url": "~/lisbon.html"})));
    assert_eq!(row.question, "Let it look at “lisbon.html” in its own browser?");
    assert_eq!(row.question_context, "Yantrik Mind asks.\n~/lisbon.html");
    let row = row_for(of("browser", "go", json!({"url": "https://example.org/a"})));
    assert_eq!(row.question, "Let it open a page of example.org in its own browser?");
    assert_eq!(row.question_context, "Yantrik Mind asks.\nhttps://example.org/a");
    assert!(row.exactly.contains("https://example.org/a"));
    // Another app's `go` is not the browser's.
    let row = row_for(of("third_party", "go", json!({"url": "https://example.org/a"})));
    assert!(!row.question.starts_with("Let it open a page of"), "{}", row.question);
}

#[test]
fn an_address_with_a_user_part_keeps_the_old_card_and_a_host_is_named_by_the_one_rule() {
    let row = row_for(of("browser", "go", json!({"url": "https://bank.example@evil.example/login"})));
    assert!(!row.question.starts_with("Let it open a page of"), "{}", row.question);
    assert!(row.exactly.contains("bank.example@evil.example"), "the old card shows the address whole: {}", row.exactly);
    let row = row_for(of("browser", "go", json!({"url": "https://bank.example/login"})));
    assert_eq!(row.question, "Let it open a page of bank.example in its own browser?");
}

#[test]
fn a_page_the_person_opens_in_another_app_is_not_said_to_open_in_a_browser() {
    CHOSEN_OTHER.with(|c| c.set(true));
    let row = row_for(of("shell", "files_open", json!({"path": "~/lisbon.html"})));
    CHOSEN_OTHER.with(|c| c.set(false));
    assert_eq!(row.question, "Open “lisbon.html”?");
    assert!(!row.question_context.contains("browser"), "{}", row.question_context);
    let row = row_for(of("shell", "files_open", json!({"path": "~/drawing.svg"})));
    assert_eq!(row.question, "Open “drawing.svg” in your browser?", "an SVG opens in the browser, and the card says so");
    let row = row_for(of("shell", "files_open", json!({"path": "~/x.xhtml"})));
    assert_eq!(row.question, "Open “x.xhtml”?", "an XHTML opens in the Editor");
}

fn event(title: &str) -> crate::plain_move::Was {
    let start = chrono::NaiveDate::from_ymd_opt(2030, 12, 30).unwrap().and_hms_opt(12, 0, 0).unwrap();
    crate::plain_move::Was { title: title.into(), start, end: start + chrono::Duration::hours(1), all_day: false, repeats: false }
}

/// A card for a move, born with what the calendar said of the event (or nothing): the card is plain or old from the start.
fn move_card(args: serde_json::Value, was: Option<crate::plain_move::Was>) -> Card {
    let mut card = of("calendar", "update_event", args);
    card.was = was;
    card
}

#[test]
fn moving_an_event_names_it_by_what_the_calendar_said_and_the_card_holds() {
    let args = json!({"id": "e1", "date": "2030-12-31", "time": "13:00", "title": "Caller's own words"});
    let row = row_for(move_card(args, Some(event("Lunch with Asha"))));
    assert!(row.question.starts_with("Move “Lunch with Asha” to 13:00 on "), "{}", row.question);
    assert!(row.question.ends_with("31 December 2030?") || row.question.ends_with("31 December?"), "{}", row.question);
    assert!(row.question_context.contains("It is moved from 12:00 on "), "{}", row.question_context);
    assert!(row.question_context.contains("its title to “Caller's own words”"), "{}", row.question_context);
    assert!(!row.question.contains("Caller"), "the caller's title is not the event's");
}

#[test]
fn a_move_the_calendar_did_not_answer_for_keeps_the_card_it_had() {
    let row = row_for(move_card(json!({"id": "nobody", "date": "2030-12-31"}), None));
    assert!(!row.question.starts_with("Move “"), "{}", row.question);
}

#[test]
fn a_move_that_the_calendar_does_more_with_keeps_the_card_it_had() {
    for (what, was) in [("repeats", { let mut e = event("Lunch"); e.repeats = true; e }), ("runs over days", { let mut e = event("Lunch"); e.end += chrono::Duration::days(1); e })] {
        assert!(!row_for(move_card(json!({"id": "e1", "date": "2030-12-31"}), Some(was))).question.starts_with("Move “"), "{what}");
    }
}

#[test]
fn the_line_about_a_page_stands_once_on_the_card() {
    let mut card = of("shell", "files_open", json!({"path": "~/lisbon.html"}));
    card.explained = yantrik_shell_core::show_file::PAGE_CARD_LINE.into();
    let row = row_for(card);
    assert_eq!(row.question_context.matches(yantrik_shell_core::show_file::PAGE_CARD_LINE).count(), 1, "{}", row.question_context);
    assert_eq!(row.explained.as_str(), "", "not again as what the app says about this call");
    // Another sentence of the app's about the call is not the question's and stays where it was.
    let mut card = of("shell", "files_open", json!({"path": "~/lisbon.html"}));
    card.explained = "Something else the app says.".into();
    assert_eq!(row_for(card).explained.as_str(), "Something else the app says.");
    // Nor can the caller take a sentence of the app away by writing it into its own arguments.
    let mut card = of("shell", "files_open", json!({"path": "~/It cannot be undone..html"}));
    card.explained = "It cannot be undone.".into();
    let row = row_for(card);
    assert!(row.question_context.contains("It cannot be undone."), "{}", row.question_context);
    assert_eq!(row.explained.as_str(), "It cannot be undone.");
}

#[test]
fn nothing_keeps_the_calendars_answer_but_the_card_and_nothing_compares_at_the_press() {
    let raising = include_str!("control_approvals.rs");
    let raising = &raising[..raising.find("#[cfg(test)]").unwrap_or(raising.len())];
    let body = &raising[raising.find("fn decide_request(").unwrap()..];
    let asked = body.find("crate::plain_calendar::known").expect("the calendar is asked while the request is decided");
    let card = body.find("approvals::request_moving(").unwrap();
    assert!(asked < card, "what it said goes into the request that becomes the card");
    let between = &body[asked..card];
    assert!(!between.contains("return ") && !between.contains("resolve_in("), "nothing is refused or let through after it: only a call that gets a card waits for the calendar");
    assert!(asked > body.find("let decision = crate::taint_ask::resolve_in(").unwrap() && asked > body.find("request_refusal(").unwrap());
    assert!(!raising.contains("plain_press") && !raising.contains("allowed_once"), "the press on a card is the press on any card");
    let draw = include_str!("approval_display.rs");
    let draw = &draw[..draw.find("#[cfg(test)]").unwrap()];
    assert!(!draw.contains("plain_calendar::") && !draw.contains("plain_event"), "nothing that draws asks the calendar or keeps its answer");
    for gone in ["plain_press.rs", "plain_event.rs", "plain_event_tests.rs"] {
        assert!(!std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(gone).exists(), "{gone}");
    }
}

#[test]
fn a_timed_cancellation_needs_no_opaque_id_for_a_plain_question() {
    for (action, grade, purpose) in [
        ("delete_event", "sensitive", "Take an event off the calendar. It is not recoverable"),
        ("delete_own_event", "standard", "Take an event this caller created itself off the calendar"),
    ] {
        let today = chrono::Local::now().date_naive();
        let mut card = sample_grade(action, purpose,
            json!({"date":today.to_string(),"time":"16:00","title":"Dentist appointment"}), grade);
        card.app = "calendar".into();
        card.requester = "Yantrik Mind 1.0".into();
        let row = row_for(card.clone());
        let question = format!("Delete “Dentist appointment” on {} at 16:00?", today.format("%A, %-d %B"));
        assert_eq!(row.question.as_str(), question);
        assert!(row.compact_source && !row.show_source);
        assert_eq!(row.destructive, action == "delete_event");
        assert!(row.exactly.contains("16:00"));
        card.args[1] = "time: 24:00".into();
        assert!(row_for(card).show_source);
    }
}

#[test]
fn deletion_names_the_day_and_time_across_new_year() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
    let mut card = sample("delete_event", "Take an event off the calendar. It is not recoverable",
        json!({"date":"2026-12-31","time":"16:00","title":"Dentist appointment"}));
    card.app = "calendar".into();
    assert_eq!(deletion(&card, true, today).unwrap(), "Delete “Dentist appointment” on Thursday, 31 December at 16:00?");
    card.args = vec!["date: 2027-01-02".into(), "id: abc".into(), "title: Trip".into()];
    assert_eq!(deletion(&card, true, today).unwrap(), "Delete “Trip” all day on Saturday, 2 January?");
}
