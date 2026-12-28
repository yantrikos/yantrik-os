//! Who wrote a note: the sidecar's `author` and `written` lines, set when an agent wrote and never
//! when the person did, and the list row (`view::listing::Row`) that says "Y wrote this".

use serde_json::json;
use yantrik_testing::Call;

use super::{act, autosave, settle, started, vault};
use crate::command::{Command, WindowAction};
use crate::note::{Note, NoteText};
use crate::view::listing::{ink, list, Y_WROTE};

fn as_agent(app: &yantrik_testing::TestApp<crate::Notes>, name: &str, args: serde_json::Value) -> serde_json::Value {
    let pending = app.act_as(Call::new(name, args).as_agent("mind")).expect("the call starts");
    settle(app);
    pending.settle().expect("the call lands")
}

type App = yantrik_testing::TestApp<crate::Notes>;

fn path_of(answer: &serde_json::Value) -> String {
    answer["path"].as_str().expect("the answer names the file").to_string()
}

/// The one file in the vault whose name starts with `prefix`.
fn the_file(app: &App, prefix: &str) -> String {
    let mut found: Vec<_> = std::fs::read_dir(vault(app))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "md") && p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    assert_eq!(found.len(), 1, "one {prefix} file: {found:?}");
    found.pop().unwrap().display().to_string()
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
    assert!(ink(&ys, now).0);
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
    assert!(app.model(|m| m.pane.preview), "a filled note from the plain lane opens as a page");
    assert_eq!(sidecar(&path_of("By me")), "", "no author for the person's note");

    as_agent(&app, "new_note", json!({ "title": "By Y", "text": "drafted" }));
    assert!(app.model(|m| m.pane.preview), "a mind's note opens as a page");
    let meta = sidecar(&path_of("By Y"));
    assert!(meta.contains("author:y\n") && meta.contains("written:"), "{meta}");

    // An agent's append marks the person's note.
    as_agent(&app, "open_note", json!({ "title": "By me" }));
    as_agent(&app, "append", json!({ "text": "more" }));
    assert!(sidecar(&path_of("By me")).contains("author:y\n"), "an agent wrote to it");
}

#[test]
fn the_sidecar_lines_come_and_go_in_order() {
    let mut c = NoteText { text: String::new(), meta: "pinned:true\ntags:a\n".into() };
    c.mark_written_by_y(10);
    c.mark_edited_by_person(20);
    assert_eq!(c.edited_at(), Some(20));
    assert_eq!(c.written_at(), Some(10), "an edit does not move when Y wrote");
    assert!(c.written_by_y());
    // A new write of Y's is the latest hand: the edit is cleared.
    c.mark_written_by_y(30);
    assert_eq!((c.written_at(), c.edited_at()), (Some(30), None));
    // A note nobody marked as Y's is not marked edited.
    let mut plain = NoteText::default();
    plain.mark_edited_by_person(5);
    assert_eq!(plain.meta, "");
    // A person's copy drops the lines and keeps the rest; an agent's copy is Y's.
    let mut mine = c.clone();
    mine.owned_by_copier(false, 40);
    assert_eq!(mine.meta, "pinned:true\ntags:a\n");
    let mut ys = plain.clone();
    ys.owned_by_copier(true, 40);
    assert_eq!(ys.written_at(), Some(40));
}

#[test]
fn a_row_says_when_a_person_edited_a_note_of_ys() {
    let now = crate::note::now();
    let mut n = Note::blank_by_y("Pump", now);
    assert_eq!(ink(&n, now).1, Y_WROTE);
    n.content.mark_edited_by_person(now);
    assert_eq!(ink(&n, now).1, crate::view::listing::Y_WROTE_EDITED);
    assert_eq!(crate::view::listing::Y_WROTE_EDITED, "Y wrote this · you edited it");
}

#[test]
fn an_agent_import_is_ys_and_a_person_import_is_not() {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let file = home.join(format!("notes-author-probe-{}.md", std::process::id()));
    std::fs::write(&file, "# Probe\n\nfrom a file\n").unwrap();
    let app = started();
    let by_agent = path_of(&as_agent(&app, "import", json!({ "path": file.display().to_string() })));
    assert!(sidecar(&by_agent).contains("author:y\n"), "{}", sidecar(&by_agent));
    let by_person = path_of(&act(&app, "import", json!({ "path": file.display().to_string() })).unwrap());
    assert_eq!(sidecar(&by_person), "");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn an_agents_undo_and_redo_stamp_and_the_persons_do_not() {
    let app = started();
    let mine = path_of(&act(&app, "new_note", json!({ "title": "Undo", "text": "one" })).unwrap());
    act(&app, "append", json!({ "text": "two" })).unwrap();
    act(&app, "append", json!({ "text": "three" })).unwrap();
    assert_eq!(sidecar(&mine), "");
    // The person's own undo changes the text of their own note: still no author.
    act(&app, "undo", json!({})).unwrap();
    assert_eq!(sidecar(&mine), "");
    as_agent(&app, "undo", json!({}));
    assert!(sidecar(&mine).contains("author:y\n"), "an agent's undo, or the redo below, is Y's write");
    let first = sidecar(&mine);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    as_agent(&app, "redo", json!({}));
    assert!(sidecar(&mine).contains("author:y\n"));
    assert_ne!(sidecar(&mine), first, "a redo stamped again");
}

#[test]
fn an_edit_that_changes_nothing_or_is_refused_stamps_nothing() {
    let app = started();
    let mine = path_of(&act(&app, "new_note", json!({ "title": "Same", "text": "body" })).unwrap());
    let text = super::file(std::path::Path::new(&mine));
    // The same text, set by an agent: no change, no mark.
    as_agent(&app, "set_content", json!({ "text": text }));
    assert_eq!(sidecar(&mine), "", "nothing changed");
    // Text no note may hold (a NUL) is refused and stamps nothing.
    let pending = app.act_as(Call::new("set_content", json!({ "text": "bad\u{0}text" })).as_agent("mind"));
    settle(&app);
    let _ = pending.map(|p| p.settle());
    assert_eq!(sidecar(&mine), "", "refused, so no mark");
    // The same notebook, set by an agent: no change, no mark.
    as_agent(&app, "notebook", json!({ "text": "" }));
    assert!(!sidecar(&mine).contains("author:"), "no mark: {}", sidecar(&mine));
}

#[test]
fn a_persons_edit_of_ys_note_keeps_the_author_and_records_the_edit() {
    let app = started();
    let ys = path_of(&as_agent(&app, "new_note", json!({ "title": "Y's note", "text": "first" })));
    assert!(!sidecar(&ys).contains("edited:"));
    app.run(Command::Edit("# Y's note\n\nfirst, and mine".into()));
    autosave(&app);
    let meta = sidecar(&ys);
    assert!(meta.contains("author:y\n") && meta.contains("edited:"), "{meta}");
    // Y writes again: its hand is the latest, and the edit line goes.
    as_agent(&app, "append", json!({ "text": "again" }));
    let meta = sidecar(&ys);
    assert!(meta.contains("author:y\n") && !meta.contains("edited:"), "{meta}");
    // A person's edit of their own note records nothing.
    let mine = path_of(&act(&app, "new_note", json!({ "title": "Mine", "text": "x" })).unwrap());
    app.run(Command::Edit("# Mine\n\nx and more".into()));
    autosave(&app);
    assert_eq!(sidecar(&mine), "");
}

#[test]
fn the_copier_owns_the_copy() {
    let app = started();
    as_agent(&app, "new_note", json!({ "title": "Y's", "text": "text" }));
    // The person copies Y's note: the copy is theirs.
    app.run(Command::Window(WindowAction::Copy));
    settle(&app);
    autosave(&app);
    let copy = the_file(&app, "copy-");
    assert_eq!(sidecar(&copy), "", "a person's copy has no author");
    std::fs::remove_file(&copy).unwrap();
    std::fs::remove_file(std::path::Path::new(&copy).with_extension("meta")).ok();

    // An agent copies the person's note: the copy is Y's.
    let app = started();
    act(&app, "new_note", json!({ "title": "Mine", "text": "text" })).unwrap();
    as_agent(&app, "copy", json!({}));
    autosave(&app);
    let copy = the_file(&app, "copy-");
    assert!(sidecar(&copy).contains("author:y\n"), "{}", sidecar(&copy));
}
