//! Who wrote a note: the sidecar's `author` and `written` lines, set when an agent wrote and never
//! when the person did, and the list row (`view::listing::Row`) that says "Y wrote this".

use serde_json::json;
use yantrik_testing::Call;

use super::{act, settle, started, vault};
use crate::note::{Note, NoteText};
use crate::view::listing::{ink, list, Y_WROTE};

fn as_agent(app: &yantrik_testing::TestApp<crate::Notes>, name: &str, args: serde_json::Value) {
    let pending = app.act_as(Call::new(name, args).as_agent("mind")).expect("the call starts");
    settle(app);
    pending.settle().expect("the call lands");
}

/// The sidecar beside a note's file, or empty when it has none.
fn sidecar(path: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(path).with_extension("meta")).unwrap_or_default()
}

#[test]
fn the_sidecar_says_agent_and_time() {
    let mut c = NoteText { text: "# A\n".into(), meta: "pinned:true\n".into() };
    assert!(!c.written_by_y());
    assert_eq!(c.written_at(), None);
    c.mark_written_by_y(1_700_000_000);
    assert!(c.written_by_y());
    assert_eq!(c.written_at(), Some(1_700_000_000));
    assert_eq!(c.field("author"), "y");
    assert!(c.pinned(), "the other lines are kept");
    // A second write replaces the time, and does not repeat the lines.
    c.mark_written_by_y(1_700_000_500);
    assert_eq!(c.written_at(), Some(1_700_000_500));
    assert_eq!(c.meta.matches("author:").count(), 1);
    assert_eq!(c.meta.matches("written:").count(), 1);
}

#[test]
fn a_time_that_does_not_read_is_none_and_a_person_has_no_author() {
    let c = NoteText { text: String::new(), meta: "author:y\nwritten:soon\n".into() };
    assert!(c.written_by_y());
    assert_eq!(c.written_at(), None);
    // Another author value is not Y's, and its time is not read.
    let other = NoteText { text: String::new(), meta: "author:me\nwritten:5\n".into() };
    assert!(!other.written_by_y());
    assert_eq!(other.written_at(), None);
}

#[test]
fn a_blank_note_by_y_is_marked_and_a_blank_note_is_not() {
    assert!(Note::blank_by_y("Plan", 42).content.written_by_y());
    assert!(!Note::blank("Plan").content.written_by_y());
    assert!(Note::blank_by_y("Plan", 42).content.text.starts_with("# Plan"));
}

#[test]
fn the_row_of_a_note_of_ys_says_so_with_its_time() {
    let now = crate::note::now();
    let mut mine = Note::blank("Mine");
    mine.modified = now;
    let mut ys = Note::blank_by_y("Y's", now);
    ys.modified = now;
    let mut older = Note::blank_by_y("Older", now - 3 * 86400);
    older.modified = now - 3 * 86400;
    let rows = list(&[mine.clone(), ys.clone(), older.clone()], None, "all", "", false, now).rows;
    let row = |t: &str| rows.iter().find(|r| r.title == t).unwrap().clone();

    let m = row("Mine");
    assert!(!m.by_y && m.y_says.is_empty() && m.y_when.is_empty() && !m.y_today);
    let y = row("Y's");
    assert!(y.by_y && y.y_today);
    assert_eq!(y.y_says, Y_WROTE);
    assert!(y.y_when.contains(':'), "a time of day: {}", y.y_when);
    let o = row("Older");
    assert!(o.by_y && !o.y_today, "an older note of Y's is not today's");
    assert!(!o.y_when.contains(':'), "a date, not a time: {}", o.y_when);
    // `ink` alone agrees with the row.
    assert_eq!(ink(&ys, now).0, true);
    assert_eq!(ink(&mine, now), (false, "", String::new(), false));
}

#[test]
fn a_note_marked_without_a_time_still_says_y_wrote_it() {
    let mut n = Note::blank("No time");
    n.content.set_field("author", "y");
    assert_eq!(ink(&n, 1_000_000), (true, Y_WROTE, String::new(), false));
}

#[test]
fn an_agents_write_marks_the_sidecar_and_the_persons_does_not() {
    let app = started();
    let path_of = |t: &str| -> String {
        super::state(&app); // settle point for the read
        std::fs::read_dir(vault(&app))
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|x| x == "md") && std::fs::read_to_string(p).is_ok_and(|s| s.starts_with(&format!("# {t}"))))
            .unwrap_or_else(|| panic!("no file for {t}"))
            .display()
            .to_string()
    };

    // The person at the surface (`yos`), not an agent.
    act(&app, "new_note", json!({ "title": "By me", "text": "hello" })).unwrap();
    assert_eq!(sidecar(&path_of("By me")), "", "no author for the person's note");

    as_agent(&app, "new_note", json!({ "title": "By Y", "text": "drafted" }));
    let meta = sidecar(&path_of("By Y"));
    assert!(meta.contains("author:y\n") && meta.contains("written:"), "{meta}");

    // An agent's append marks the person's note.
    as_agent(&app, "open_note", json!({ "title": "By me" }));
    as_agent(&app, "append", json!({ "text": "more" }));
    assert!(sidecar(&path_of("By me")).contains("author:y\n"), "an agent wrote to it");
}
