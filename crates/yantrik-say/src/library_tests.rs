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
    // A folder that is not there is an empty list (see the test of that); one that is a file is not a library.
    let f = dir("not-a-folder").join("a-file");
    fs::write(&f, "x").unwrap();
    assert!(library(&f).is_none());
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
    let mut r = row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false);
    r.recurrence = Some("FREQ=WEEKLY".into());
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    let mut r = row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false);
    r.attendees = 1;
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    let mut r = row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false);
    r.remote = true;
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
    // An empty rule is no rule, but is not trusted either way: it is read as repeating.
    let mut r = row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false);
    r.recurrence = Some(String::new());
    assert!(events_from(&[r], &local).unwrap()[0].shared_or_repeats);
}

#[test]
fn one_row_that_cannot_be_read_is_no_calendar() {
    let local = |_: &str| None;
    assert!(events_from(&[row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false), row("b", "soon", "2026-12-29T10:00:00", false)], &local).is_none());
    assert!(events_from(&[row("", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false)], &local).is_none(), "no id, no move");
    assert!(events_from(&[row("a", "2026-12-29T09:00:00", "2026-12-29T10:00:00", false), row("a", "2026-12-30T09:00:00", "2026-12-30T10:00:00", false)], &local).is_none(), "two of one id");
}

#[test]
fn a_time_with_an_offset_is_read_in_the_machines_own_zone() {
    let to_local = |s: &str| matches!(s, "2026-12-29T09:00:00Z" | "2026-12-29T10:00:00Z").then(|| NaiveDate::from_ymd_opt(2026, 12, 29).unwrap().and_hms_opt(14, 30, 0).unwrap());
    let e = events_from(&[row("a", "2026-12-29T09:00:00Z", "2026-12-29T10:00:00Z", false)], &to_local).unwrap();
    assert_eq!(e[0].time.unwrap().to_string(), "14:30:00");
    assert!(events_from(&[row("a", "2026-12-29T09:00:00+05:30", "2026-12-29T10:00:00+05:30", false)], &to_local).is_none(), "cannot be placed: not guessed");
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// The end is read, and an event is on every day it covers (#1987 round 2).
#[test]
fn an_event_has_its_end_and_its_last_day() {
    let local = |_: &str| None;
    let one = |start: &str, end: &str, all_day: bool| events_from(&[row("a", start, end, all_day)], &local).map(|mut e| e.remove(0));
    // Over midnight, over the end of a month, over the end of a year.
    let e = one("2026-12-28T22:00:00", "2026-12-29T07:00:00", false).unwrap();
    assert_eq!((e.date, e.until), (day("2026-12-28"), day("2026-12-29")));
    assert_eq!(e.end.unwrap().to_string(), "2026-12-29 07:00:00");
    let e = one("2027-01-31T22:00:00", "2027-02-01T07:00:00", false).unwrap();
    assert_eq!(e.until, day("2027-02-01"));
    let e = one("2026-12-31T15:00:00", "2027-01-02T11:00:00", false).unwrap();
    assert_eq!(e.until, day("2027-01-02"));
    assert!(e.is_on(day("2027-01-01")) && e.is_on(day("2026-12-31")) && !e.is_on(day("2027-01-03")) && !e.is_on(day("2026-12-30")));
    // Until midnight and no more: it is not on the next day.
    let e = one("2026-12-28T21:00:00", "2026-12-29T00:00:00", false).unwrap();
    assert_eq!(e.until, day("2026-12-28"));
    // One that fits in a day is on that day only.
    let e = one("2026-12-29T09:00:00", "2026-12-29T10:00:00", false).unwrap();
    assert_eq!(e.until, e.date);
    // All day: the last day is the end's own (as Calendar draws it, and as the sync stores it), and has no moment.
    let e = one("2026-12-30", "2027-01-02", true).unwrap();
    assert_eq!((e.until, e.end), (day("2027-01-02"), None));
    let e = one("2026-12-30T00:00:00", "2026-12-30T23:59:59", true).unwrap();
    assert_eq!(e.until, day("2026-12-30"));
    // A zero-length event is on its day.
    assert_eq!(one("2026-12-29T09:00:00", "2026-12-29T09:00:00", false).unwrap().until, day("2026-12-29"));
}

/// An end that cannot be read, or lies before the start, is no calendar: nothing is guessed of how long it lasts.
#[test]
fn an_end_that_cannot_be_read_is_no_calendar() {
    let local = |_: &str| None;
    for (start, end, all_day) in [
        ("2026-12-29T09:00:00", "x", false),
        ("2026-12-29T09:00:00", "", false),
        ("2026-12-29T09:00:00", "2026-12-29T08:00:00", false),
        ("2026-12-30", "2026-12-29", true),
        ("2026-12-30", "soon", true),
    ] {
        assert!(events_from(&[row("a", start, end, all_day)], &local).is_none(), "{start} to {end}");
    }
}

/// A folder that is not there is an empty list: on a new account there are no notes yet, and nothing is wrong. Any other trouble
/// reading it stays "not known".
#[test]
fn a_folder_that_does_not_exist_is_an_empty_list_and_other_trouble_is_not_known() {
    let d = dir("missing");
    assert_eq!(library(&d.join("never-made")).map(|v| v.len()), Some(0), "no notes folder yet");
    // A file where the folder should be, a folder that cannot be read, and one that goes bad inside are not "empty".
    fs::write(d.join("a-file"), "x").unwrap();
    assert!(library(&d.join("a-file")).is_none());
    // A folder that was in the library and is gone is gone, not unreadable.
    fs::create_dir_all(d.join("kept")).unwrap();
    fs::write(d.join("kept").join("a.md"), "# A\n").unwrap();
    assert_eq!(library(&d).map(|v| v.len()), Some(1));
}

/// The person's own top folders: a home that does not exist yet has none, and that is a list, not a failure.
#[test]
fn a_home_without_folders_has_an_empty_list_of_them() {
    let d = dir("home");
    assert_eq!(folders_in(&d.join("no-home")), Some(Vec::new()));
    assert_eq!(folders_in(&d), Some(Vec::new()));
    fs::create_dir_all(d.join("Documents")).unwrap();
    fs::create_dir_all(d.join(".ssh")).unwrap();
    fs::write(d.join("notes.txt"), "x").unwrap();
    assert_eq!(folders_in(&d), Some(vec!["Documents".to_string()]), "real folders, not hidden, not files");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&d, d.join("Loop")).unwrap();
        assert_eq!(folders_in(&d), Some(vec!["Documents".to_string()]), "not a link");
    }
    assert_eq!(folders_in(&d.join("notes.txt")), None, "not a folder is not an empty one");
}
