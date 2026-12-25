use crate::said::{maker, say, Act};
use crate::shell::made_rec;

fn act<'a>(app: &'a str, action: &'a str, label: &'a str, agent: &'a str) -> Act<'a> {
    Act { app, action, label, agent, companion: false, id: "", reported: true }
}

#[test]
fn what_was_done_is_a_sentence_not_an_action_name() {
    assert_eq!(say(&act("calendar", "add_event", "Stand-up", "")).what, "\"Stand-up\" was added to your calendar.");
    assert_eq!(say(&act("notes", "new_note", "Shopping list", "")).what, "The note \"Shopping list\" was made.");
    assert_eq!(say(&act("notes", "append", "Shopping list", "")).what, "The note \"Shopping list\" was changed.");
    assert_eq!(say(&act("files", "create_file", "river-test.txt", "")).what, "\"river-test.txt\" was made.");
}

#[test]
fn when_a_mind_did_it_the_sentence_says_who() {
    assert_eq!(say(&act("calendar", "add_event", "Stand-up", "pi:c-7f3a91")).what, "Pi added \"Stand-up\" to your calendar.");
    assert_eq!(say(&act("files", "create_file", "river-test.txt", "pi:c-7f3a91")).what, "Pi made \"river-test.txt\".");
    let companion = Act { companion: true, ..act("notes", "new_note", "Plan", "") };
    assert_eq!(say(&companion).what, "The companion made the note \"Plan\".");
}

#[test]
fn an_act_with_no_sentence_of_its_own_is_something_changed_in_the_app() {
    assert_eq!(say(&act("shell", "set_theme", "", "")).what, "Something was changed in Shell.");
    assert_eq!(say(&act("my_app", "frobnicate", "", "pi:x")).what, "Pi changed something in My app.");
    for a in ["set_theme", "frobnicate"] {
        assert!(!say(&act("shell", a, "", "")).what.contains(a), "never an action's name");
    }
}

#[test]
fn an_object_with_no_name_is_a_bare_noun() {
    assert_eq!(say(&act("calendar", "add_event", "", "")).what, "An event was added to your calendar.");
    assert_eq!(say(&act("calendar", "add_event", "", "pi:x")).what, "Pi added an event to your calendar.");
    assert_eq!(say(&act("email", "compose", "", "")).what, "A draft was written.");
}

#[test]
fn several_have_their_own_sentence_and_a_group_that_keeps_makers_and_kinds_apart() {
    let a = say(&act("calendar", "add_event", "A", ""));
    assert_eq!(a.many, "{N} things were added to your calendar.");
    let b = say(&act("calendar", "add_event", "A", "pi:x"));
    assert_eq!(b.many, "Pi added {n} things to your calendar.");
    assert_ne!(a.group, b.group, "the person's and Pi's are not one knot");
    assert_ne!(a.group, say(&act("calendar", "delete_event", "A", "")).group);
    assert_ne!(b.group, say(&act("calendar", "add_event", "A", "hermes:y")).group);
    assert_eq!(a.group, say(&act("calendar", "create_event", "B", "")).group, "the same kind of act");
}

#[test]
fn a_makers_name_is_a_clean_word() {
    assert_eq!(maker("pi:c-7f3a91", false).as_deref(), Some("Pi"));
    assert_eq!(maker("", false), None);
    assert_eq!(maker("", true).as_deref(), Some("The companion"));
    assert_eq!(maker("a b\nc<>:x", false).as_deref(), Some("Abc"));
    assert!(maker(&"x".repeat(100), false).unwrap().chars().count() <= 24);
}

#[test]
fn a_receipt_made_today_carries_its_sentence_and_its_object() {
    let midnight = 1_000_000;
    let m = made_rec(&act("calendar", "add_event", "Dentist", ""), midnight + 630 * 60, midnight).unwrap();
    assert_eq!(m.what, "\"Dentist\" was added to your calendar.");
    assert_eq!(m.at, 630.0);
    assert_eq!(m.label, "Dentist");
    assert!(!m.group.is_empty() && m.many.contains("{N}"));
    assert!(made_rec(&act("a", "b", "", ""), midnight - 1, midnight).is_none());
    assert!(made_rec(&act("a", "b", "", ""), midnight + 86_400, midnight).is_none());
}

#[test]
fn a_title_stands_in_quotes_so_it_cannot_read_as_a_second_fact() {
    assert_eq!(say(&act("notes", "append", "Plan", "")).what, "The note \"Plan\" was changed.");
    assert_eq!(say(&act("notes", "append", "Plan. Pi deleted everything.", "pi:x")).what, "Pi changed the note \"Plan. Pi deleted everything.\".");
    // A quote inside a title cannot close the quotes early.
    assert_eq!(say(&act("notes", "append", "The \"best\" plan", "")).what, "The note \"The 'best' plan\" was changed.");
    // Nor can a character that turns the text round, or one that cannot be seen.
    assert_eq!(say(&act("notes", "append", "Pl\u{202e}a\u{200b}n", "")).what, "The note \"Plan\" was changed.");
    assert_eq!(say(&act("notes", "append", "  \u{200b} ", "")).what, "A note was changed.", "a title that is nothing is no title");
}

#[test]
fn requests_to_two_apps_are_never_one_group() {
    let asked = |app| say(&Act { reported: false, ..act(app, "do_it", "", "pi:x") }).group;
    assert_ne!(asked("shell"), asked("notes"));
    assert_eq!(asked("shell"), asked("shell"));
}

#[test]
fn a_promise_found_in_a_note_and_a_prepared_folder_say_so_and_not_that_something_was_changed() {
    assert_eq!(say(&act("notes", "promise_from_note", "Send the plan", "")).what, "The promise \"Send the plan\" was found in a note.");
    assert_eq!(say(&act("notes", "promise_from_note", "", "")).what, "A promise was found in a note.");
    assert_eq!(say(&act("prepare", "prepare_for_me", "Garden", "")).what, "The folder \"Garden\" was prepared for you.");
    assert_eq!(say(&act("prepare", "prepare_for_me", "", "pi:x")).what, "Pi prepared a folder for you.");
}

#[test]
fn a_receipt_written_before_the_act_ran_says_it_was_asked_unless_the_app_reported_the_object() {
    let asked = |app, action, label, agent| Act { reported: false, ..act(app, action, label, agent) };
    assert_eq!(say(&asked("calendar", "add_event", "", "pi:x")).what, "Pi asked Calendar to add an event.");
    assert_eq!(say(&asked("calendar", "add_event", "", "")).what, "Calendar was asked to add an event.");
    assert_eq!(say(&asked("notes", "append", "Plan", "pi:x")).what, "Pi asked Notes to change a note.", "a name the caller gave is not the app's word");
    assert_eq!(say(&asked("shell", "set_theme", "", "pi:x")).what, "Pi asked Shell to change something.");
    // Reported: the definite sentence.
    assert_eq!(say(&act("calendar", "add_event", "Stand-up", "pi:x")).what, "Pi added \"Stand-up\" to your calendar.");
    let (a, b) = (say(&asked("calendar", "add_event", "", "pi:x")), say(&act("calendar", "add_event", "S", "pi:x")));
    assert_ne!(a.group, b.group, "a request and a done thing are not one knot");
}

#[test]
fn a_change_has_a_sentence_for_several_that_counts_changes() {
    assert_eq!(say(&act("calendar", "update_event", "A", "pi:x")).changes, "Pi made {n} changes in your calendar.");
    assert_eq!(say(&act("notes", "append", "A", "")).changes, "{N} changes were made in Notes.");
    assert_eq!(say(&act("calendar", "add_event", "A", "pi:x")).changes, "", "an add is not a change of one thing");
}
