use super::*;
use std::fs;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-say-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_title_is_the_first_heading_as_notes_lists_it() {
    assert_eq!(title_of("# Shopping list\n\n- bread"), "Shopping list");
    assert_eq!(title_of("intro\n# Trip \nferry"), "Trip");
    assert_eq!(title_of("no heading here"), "Untitled");
    assert_eq!(title_of("# \nbody"), "Untitled");
    assert_eq!(title_of(&format!("# {}", "x".repeat(300))).chars().count(), 160);
}

#[test]
fn the_library_is_whole_or_none() {
    let d = dir("whole");
    fs::write(d.join("a.md"), "# Alpha\n").unwrap();
    fs::write(d.join("b.md"), "# Beta\n").unwrap();
    fs::create_dir_all(d.join("sub")).unwrap();
    fs::write(d.join("sub").join("c.md"), "no title").unwrap();
    // Trash and recovery are dot folders; other files are not notes.
    fs::create_dir_all(d.join(".trash-v2")).unwrap();
    fs::write(d.join(".trash-v2").join("old.json"), "{}").unwrap();
    fs::create_dir_all(d.join(".recovery-v2")).unwrap();
    fs::write(d.join(".hidden.md"), "# Hidden\n").unwrap();
    fs::write(d.join("pic.png"), "x").unwrap();
    let mut got: Vec<String> = library(&d).unwrap().into_iter().map(|n| n.title).collect();
    got.sort();
    assert_eq!(got, ["Alpha", "Beta", "Untitled"]);
    // Past a hundred, which is where `describe notes` stops, the list is still whole.
    for i in 0..150 {
        fs::write(d.join(format!("n{i}.md")), format!("# Note {i}\n")).unwrap();
    }
    assert_eq!(library(&d).unwrap().len(), 153);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_library_that_cannot_be_read_whole_is_none() {
    assert!(library(std::path::Path::new("/nonexistent/yantrik-say/notes")).is_none());
    // A file that is not text: one note unread, and the list is not the library.
    let d = dir("unreadable");
    fs::write(d.join("a.md"), "# Alpha\n").unwrap();
    fs::write(d.join("bad.md"), [0xff, 0xfe, 0x00, 0xc3]).unwrap();
    assert!(library(&d).is_none());
    let _ = fs::remove_dir_all(&d);
    // Too many to read in an instant: not whole.
    let d = dir("many");
    for i in 0..=MAX_NOTES {
        fs::write(d.join(format!("n{i}.md")), "# x\n").unwrap();
    }
    assert!(library(&d).is_none());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_link_is_not_followed() {
    let d = dir("link");
    fs::write(d.join("a.md"), "# Alpha\n").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", d.join("etc")).unwrap();
        std::os::unix::fs::symlink(d.join("a.md"), d.join("again.md")).unwrap();
    }
    assert_eq!(library(&d).unwrap().len(), 1);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn the_text_of_a_note_is_its_own_file() {
    let d = dir("text");
    fs::write(d.join("a.md"), "# Alpha\n- x\n").unwrap();
    let n = library(&d).unwrap().remove(0);
    assert_eq!(n.text().as_deref(), Some("# Alpha\n- x\n"));
    let _ = fs::remove_dir_all(&d);
}

fn row(id: &str, start: &str, end: &str, all_day: bool) -> Row {
    Row { id: id.into(), title: format!("T{id}"), start: start.into(), end: end.into(), all_day, recurrence: None, attendees: 0, remote: false }
}

#[test]
fn calendar_rows_become_events() {
    let local = |_: &str| None;
    let e = events_from(&[row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false), row("d", "2026-12-30", "2026-12-31", true)], &local).unwrap();
    assert_eq!(e[0].date.to_string(), "2026-12-29");
    assert_eq!(e[0].time.unwrap().to_string(), "09:00:00");
    assert!(e[1].time.is_none());
    assert!(!e[0].shared_or_repeats);
}

#[test]
fn any_recurrence_attendee_or_remote_calendar_makes_a_move_more_than_a_move() {
    let local = |_: &str| None;
    let mut r = row("a", "2026-12-29T09:00:00", "x", false);
    r.recurrence = Some("FREQ=WEEKLY".into());
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    let mut r = row("a", "2026-12-29T09:00:00", "x", false);
    r.attendees = 1;
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    let mut r = row("a", "2026-12-29T09:00:00", "x", false);
    r.remote = true;
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    // An empty rule is no rule, but is not trusted either way: it is read as repeating.
    let mut r = row("a", "2026-12-29T09:00:00", "x", false);
    r.recurrence = Some(String::new());
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
}

#[test]
fn one_row_that_cannot_be_read_is_no_calendar() {
    let local = |_: &str| None;
    assert!(events_from(&[row("a", "2026-12-29T09:00:00", "x", false), row("b", "soon", "x", false)], &local).is_none());
    assert!(events_from(&[row("", "2026-12-29T09:00:00", "x", false)], &local).is_none(), "no id, no move");
    assert!(events_from(&[row("a", "2026-12-29T09:00:00", "x", false), row("a", "2026-12-30T09:00:00", "x", false)], &local).is_none(), "two of one id");
}

#[test]
fn a_time_with_an_offset_is_read_in_the_machines_own_zone() {
    let to_local = |s: &str| (s == "2026-12-29T09:00:00Z").then(|| NaiveDate::from_ymd_opt(2026, 12, 29).unwrap().and_hms_opt(14, 30, 0).unwrap());
    let e = events_from(&[row("a", "2026-12-29T09:00:00Z", "x", false)], &to_local).unwrap();
    assert_eq!(e[0].time.unwrap().to_string(), "14:30:00");
    assert!(events_from(&[row("a", "2026-12-29T09:00:00+05:30", "x", false)], &to_local).is_none(), "cannot be placed: not guessed");
}
