use std::cell::{Cell, RefCell};

use super::*;
use crate::index::{read_file, Index};
use crate::scan::Found;
use crate::words::Places;

fn s(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
}

fn png(dir: &Path, name: &str, w: u32, h: u32, shade: u8) -> PathBuf {
    let path = dir.join(name);
    image::RgbImage::from_pixel(w, h, image::Rgb([shade, shade, shade])).save(&path).unwrap();
    path
}

fn found(path: &Path) -> Found {
    let meta = std::fs::metadata(path).unwrap();
    let mtime = meta.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64;
    Found { path: path.to_path_buf(), mtime_ns: mtime, size: meta.len() }
}

fn library(dir: &Path, files: &[&Path]) -> Index {
    let mut ix = Index::open_or_rebuild(&dir.join("library.db")).unwrap();
    let found: Vec<Found> = files.iter().map(|p| found(p)).collect();
    ix.sync(&found, &Places::default(), |p| read_file(p), || false).unwrap();
    ix
}

#[test]
fn the_words_are_one_line_each_in_the_order_given_and_cut_at_the_cap() {
    assert_eq!(gather(&s(&["Pump 3", "  ", " Total 41.20 "])), "Pump 3\nTotal 41.20");
    assert_eq!(gather(&[]), "");
    // 100 lines of 59 characters and a newline each: 6,000 characters offered, 4,000 kept.
    let line = "x".repeat(59);
    let many: Vec<String> = (0..100).map(|_| line.clone()).collect();
    let kept = gather(&many);
    assert_eq!(kept.chars().count(), MOST_CHARS);
    assert!(kept.starts_with(&line));
    // One very long line is cut, not dropped; and it is cut in characters, not in bytes.
    let long = gather(&["\u{e9}".repeat(10_000)]);
    assert_eq!(long.chars().count(), MOST_CHARS);
    assert_eq!(gather(&["a".repeat(MOST_CHARS), "more".to_string()]).chars().count(), MOST_CHARS);
}

#[test]
fn a_picture_is_read_once_and_one_with_no_words_is_not_read_twice() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let b = png(t.path(), "b.png", 40, 30, 20);
    let mut ix = library(t.path(), &[&a, &b]);
    assert_eq!(ix.unread_count().unwrap(), 2);
    let asked = RefCell::new(Vec::new());
    let read = |p: &Path| {
        asked.borrow_mut().push(p.to_path_buf());
        Ok(if p.ends_with("a.png") { s(&["Pump 3", "Total 41.20"]) } else { vec![] })
    };
    let scratch = t.path().join("scratch");
    let mut steps = Vec::new();
    loop {
        let step = step(&mut ix, &read, &scratch, 1_000, &Tries::default(), &|| false).unwrap();
        if step == Step::Done {
            break;
        }
        steps.push(step);
    }
    assert_eq!(steps.len(), 2);
    assert_eq!(asked.borrow().len(), 2, "each picture was read once");
    assert_eq!(ix.unread_count().unwrap(), 0, "the one with no words is read, and not again");
    let ida = ix.by_path(&a).unwrap().unwrap().id;
    let idb = ix.by_path(&b).unwrap().unwrap().id;
    assert_eq!(ix.words_of(ida).unwrap().as_deref(), Some("Pump 3\nTotal 41.20"));
    assert_eq!(ix.words_of(idb).unwrap().as_deref(), Some(""), "read, and none");
    // Opened again later: still read, nothing waits.
    drop(ix);
    let ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
    assert_eq!(ix.unread_count().unwrap(), 0);
}

#[test]
fn the_newest_picture_is_read_first() {
    let t = tempfile::tempdir().unwrap();
    let old = png(t.path(), "old.png", 8, 8, 1);
    let new = png(t.path(), "new.png", 8, 8, 2);
    let mut ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
    let f = |p: &Path, secs: i64| Found { path: p.to_path_buf(), mtime_ns: (1_700_000_000 + secs) * 1_000_000_000, size: 5 };
    ix.sync(&[f(&old, 0), f(&new, 500)], &Places::default(), |_| crate::index::Read { width: 8, height: 8, ..Default::default() }, || false).unwrap();
    let order = RefCell::new(Vec::new());
    let read = |p: &Path| {
        order.borrow_mut().push(p.file_name().unwrap().to_string_lossy().to_string());
        Ok(vec![])
    };
    while step(&mut ix, &read, t.path(), 0, &Tries::default(), &|| false).unwrap() != Step::Done {}
    assert_eq!(*order.borrow(), ["new.png", "old.png"]);
}

#[test]
fn a_picture_whose_file_changed_is_read_again_and_its_old_words_are_not_found() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let id = ix.by_path(&a).unwrap().unwrap().id;
    let n = Cell::new(0);
    let read = |_: &Path| {
        n.set(n.get() + 1);
        Ok(if n.get() == 1 { s(&["old words"]) } else { s(&["new words"]) })
    };
    assert_eq!(step(&mut ix, &read, t.path(), 5, &Tries::default(), &|| false).unwrap(), Step::Read { id, body: "old words".into() });
    assert_eq!(step(&mut ix, &read, t.path(), 5, &Tries::default(), &|| false).unwrap(), Step::Done);
    // The file is replaced by another of another size.
    png(t.path(), "a.png", 50, 30, 99);
    ix.sync(&[found(&a)], &Places::default(), |p| read_file(p), || false).unwrap();
    assert_eq!(ix.words_of(id).unwrap(), None, "its old words are gone with the old file");
    assert!(ix.word_hits(&["old".into()], &|| false).unwrap()[0].is_empty());
    assert_eq!(ix.unread_count().unwrap(), 1);
    assert_eq!(step(&mut ix, &read, t.path(), 6, &Tries::default(), &|| false).unwrap(), Step::Read { id, body: "new words".into() });
    assert_eq!(ix.words_of(id).unwrap().as_deref(), Some("new words"));
    assert_eq!(n.get(), 2);
}

#[test]
fn a_file_that_changes_while_it_is_read_is_not_kept_as_read() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let id = ix.by_path(&a).unwrap().unwrap().id;
    let p = ix.by_id(id).unwrap().unwrap();
    // A sync lands between the read and the keeping.
    ix.sync(&[Found { path: a.clone(), mtime_ns: p.mtime_ns + 1, size: p.size }], &Places::default(), |_| crate::index::Read::default(), || false).unwrap();
    assert!(!ix.store_words(id, p.mtime_ns, p.size, "stale", 1).unwrap());
    assert_eq!(ix.words_of(id).unwrap(), None);
}

#[test]
fn a_picture_that_is_gone_takes_its_words_with_it() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let read = |_: &Path| Ok(s(&["pump"]));
    step(&mut ix, &read, t.path(), 1, &Tries::default(), &|| false).unwrap();
    assert_eq!(ix.word_hits(&["pump".into()], &|| false).unwrap()[0].len(), 1);
    ix.sync(&[], &Places::default(), |p| read_file(p), || false).unwrap();
    assert!(ix.word_hits(&["pump".into()], &|| false).unwrap()[0].is_empty());
}

#[test]
fn a_reader_that_cannot_start_keeps_nothing_and_the_picture_waits() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let tries = Tries::default();
    for _ in 0..5 {
        let got = step(&mut ix, &|_| Err(ReadFailure::Unavailable("no reader".into())), t.path(), 1, &tries, &|| false).unwrap();
        assert_eq!(got, Step::Failed("no reader".into()));
    }
    assert_eq!(ix.unread_count().unwrap(), 1, "however often: it is not the picture's doing");
}

#[test]
fn a_picture_the_reader_says_it_cannot_read_is_kept_as_read_and_reading_goes_on() {
    let t = tempfile::tempdir().unwrap();
    let bad = png(t.path(), "bad.png", 40, 30, 1);
    let good = png(t.path(), "good.png", 40, 30, 2);
    let mut ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
    let f = |p: &Path, secs: i64| Found { path: p.to_path_buf(), mtime_ns: (1_700_000_000 + secs) * 1_000_000_000, size: 5 };
    // bad is the newest: it is asked for first.
    ix.sync(&[f(&bad, 9), f(&good, 0)], &Places::default(), |_| crate::index::Read { width: 40, height: 30, ..Default::default() }, || false).unwrap();
    let read = |p: &Path| {
        if p.ends_with("bad.png") {
            Err(ReadFailure::Unreadable("cannot decode".into()))
        } else {
            Ok(s(&["fine"]))
        }
    };
    let tries = Tries::default();
    let id = ix.by_path(&bad).unwrap().unwrap().id;
    assert_eq!(step(&mut ix, &read, t.path(), 1, &tries, &|| false).unwrap(), Step::Unreadable { id });
    assert!(matches!(step(&mut ix, &read, t.path(), 1, &tries, &|| false).unwrap(), Step::Read { .. }), "the next picture is read");
    assert_eq!(step(&mut ix, &read, t.path(), 1, &tries, &|| false).unwrap(), Step::Done);
    assert_eq!(ix.words_of(id).unwrap().as_deref(), Some(""));
}

#[test]
fn a_reader_that_cannot_read_anything_marks_no_picture_as_read() {
    let t = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..3).map(|i| png(t.path(), &format!("p{i}.png"), 10, 10, i as u8)).collect();
    let mut ix = library(t.path(), &files.iter().map(|p| p.as_path()).collect::<Vec<_>>());
    let tries = Tries::default();
    let asked = Cell::new(0);
    let dead = |_: &Path| {
        asked.set(asked.get() + 1);
        Err(ReadFailure::Crashed("the text reader stopped before it answered".into()))
    };
    for _ in 0..10 {
        let got = step(&mut ix, &dead, t.path(), 1, &tries, &|| false).unwrap();
        assert!(matches!(&got, Step::Failed(w) if w.contains("cannot read anything")), "{got:?}");
    }
    assert_eq!(ix.unread_count().unwrap(), 3, "nothing was stored, however often");
    assert_eq!(asked.get(), 20, "each failed read was followed by the probe");
    // The reader comes back: the pictures are read with their tries untouched.
    let ok = |_: &Path| Ok(s(&["back"]));
    assert!(matches!(step(&mut ix, &ok, t.path(), 1, &tries, &|| false).unwrap(), Step::Read { .. }));
}

#[test]
fn a_probe_that_is_answered_leaves_the_failure_with_the_picture() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 10, 10, 1);
    let b = png(t.path(), "b.png", 10, 10, 2);
    let mut ix = library(t.path(), &[&a, &b]);
    let tries = Tries::default();
    let read = |p: &Path| {
        if p.ends_with("b.png") {
            Err(ReadFailure::Crashed("stopped".into()))
        } else {
            Ok(s(&["fine"]))
        }
    };
    let ida = ix.by_path(&a).unwrap().unwrap().id;
    let idb = ix.by_path(&b).unwrap().unwrap().id;
    let mut seen = Vec::new();
    for _ in 0..6 {
        match step(&mut ix, &read, t.path(), 1, &tries, &|| false).unwrap() {
            Step::Done => break,
            other => seen.push(other),
        }
    }
    assert!(seen.contains(&Step::Unreadable { id: idb }), "b, twice: {seen:?}");
    assert!(seen.iter().any(|s| matches!(s, Step::Read { id, .. } if *id == ida)));
    assert_eq!(ix.words_of(ida).unwrap().as_deref(), Some("fine"));
    assert_eq!(ix.words_of(idb).unwrap().as_deref(), Some(""));
}

#[test]
fn a_probe_is_not_asked_after_the_job_was_stopped_and_leaves_no_copy() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 10, 10, 1);
    let mut ix = library(t.path(), &[&a]);
    let scratch = t.path().join("scratch");
    let stopped = Cell::new(false);
    let read = |_: &Path| {
        stopped.set(true);
        Err(ReadFailure::Crashed("stopped".into()))
    };
    // The first read ends the job: no probe is needed once it is cancelled.
    assert_eq!(step(&mut ix, &read, &scratch, 1, &Tries::default(), &|| stopped.get()).unwrap(), Step::Stopped);
    let left = std::fs::read_dir(&scratch).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left, 0, "no copy is left behind");
}

#[test]
fn an_error_that_is_not_the_pictures_is_a_failure_and_nothing_is_stored() {
    let t = tempfile::tempdir().unwrap();
    let big = png(t.path(), "big.png", 2500, 100, 5);
    let mut ix = library(t.path(), &[&big]);
    // The scratch path is a file: no copy can be made there.
    let scratch = t.path().join("scratch-is-a-file");
    std::fs::write(&scratch, b"x").unwrap();
    let asked = Cell::new(false);
    let read = |_: &Path| {
        asked.set(true);
        Ok(vec![])
    };
    let got = step(&mut ix, &read, &scratch, 1, &Tries::default(), &|| false).unwrap();
    assert!(matches!(&got, Step::Failed(w) if w.contains("copy")), "{got:?}");
    assert!(!asked.get());
    assert_eq!(ix.unread_count().unwrap(), 1, "not stored as read");
    // And a decode error is still the picture's.
    let bad = t.path().join("bad.png");
    std::fs::write(&bad, b"not a png").unwrap();
    assert!(matches!(prepare(&bad, 0, 0, &t.path().join("ok")), Err(NotReady::Unreadable(_))));
}

#[test]
fn a_picture_that_crashes_the_reader_twice_is_kept_as_unreadable() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let id = ix.by_path(&a).unwrap().unwrap().id;
    let tries = Tries::default();
    // The reader answers the probe (a file of the scratch folder) and stops only on the picture.
    let crash = |p: &Path| {
        if p.starts_with(t.path().join("probe-ok")) || p.to_string_lossy().contains("reading-") {
            Ok(vec![])
        } else {
            Err(ReadFailure::Crashed("the text reader stopped before it answered".into()))
        }
    };
    assert_eq!(step(&mut ix, &crash, t.path(), 1, &tries, &|| false).unwrap(), Step::Crashed { id });
    assert_eq!(ix.unread_count().unwrap(), 1, "once is not enough");
    assert_eq!(step(&mut ix, &crash, t.path(), 1, &tries, &|| false).unwrap(), Step::Unreadable { id });
    assert_eq!(ix.unread_count().unwrap(), 0);
}

#[test]
fn a_job_that_was_stopped_after_the_read_keeps_nothing() {
    let t = tempfile::tempdir().unwrap();
    let a = png(t.path(), "a.png", 40, 30, 10);
    let mut ix = library(t.path(), &[&a]);
    let stopped = Cell::new(false);
    let read = |_: &Path| {
        // A newer listing replaces this job while the reader has the picture.
        stopped.set(true);
        Ok(s(&["words of the wrong job"]))
    };
    assert_eq!(step(&mut ix, &read, t.path(), 1, &Tries::default(), &|| stopped.get()).unwrap(), Step::Stopped);
    assert_eq!(ix.unread_count().unwrap(), 1);
    assert!(ix.word_hits(&["wrong".into()], &|| false).unwrap()[0].is_empty());
}

#[test]
fn every_copy_has_a_name_of_its_own_mode_0600_and_is_removed_and_old_ones_are_swept() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let big = png(t.path(), "big.png", 2500, 100, 5);
    let scratch = t.path().join("scratch");
    let one = prepare(&big, 2500, 100, &scratch).unwrap();
    let two = prepare(&big, 2500, 100, &scratch).unwrap();
    assert_ne!(one.file(), two.file(), "two readings never share a copy");
    assert_eq!(std::fs::metadata(one.file()).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&scratch).unwrap().permissions().mode() & 0o777, 0o700);
    let (a, b) = (one.file().to_path_buf(), two.file().to_path_buf());
    drop(one);
    assert!(!a.exists() && b.exists(), "each is removed with its own read");
    // A process that was killed leaves its copy; opening the library sweeps it.
    std::mem::forget(two);
    std::fs::write(scratch.join("keep.txt"), "not ours").unwrap();
    sweep(&scratch);
    assert!(!b.exists());
    assert!(scratch.join("keep.txt").exists(), "only reading-* is removed");
}

#[test]
fn control_characters_and_bidi_overrides_are_not_kept() {
    let said = gather(&s(&["pa\u{202E}ss\u{0}word\u{7}", "line\u{2066}two\u{2069}\tend", "\u{1b}[31mred"]));
    assert_eq!(said, "password\nlinetwo\tend\n[31mred");
}

#[test]
fn indexes_moved_aside_by_an_earlier_open_are_removed_when_the_index_opens() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path().join("library.db");
    std::fs::write(t.path().join("library.db.corrupt-123"), b"words read from receipts").unwrap();
    std::fs::write(t.path().join("other.db.corrupt-1"), b"not ours").unwrap();
    let _ = Index::open_or_rebuild(&db).unwrap();
    assert!(!t.path().join("library.db.corrupt-123").exists());
    assert!(t.path().join("other.db.corrupt-1").exists(), "only this index's own");
}

#[test]
fn a_cancelled_lookup_stops_between_words() {
    let t = tempfile::tempdir().unwrap();
    let ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
    let asked = Cell::new(0);
    let cancelled = || {
        asked.set(asked.get() + 1);
        asked.get() > 2
    };
    let words: Vec<String> = (0..8).map(|i| format!("w{i}")).collect();
    let sets = ix.word_hits(&words, &cancelled).unwrap();
    assert_eq!(sets.len(), 8);
    assert_eq!(asked.get(), 8, "asked once per word, and no query after it said stop");
}

#[test]
fn a_file_that_is_not_a_picture_is_kept_as_read_with_no_words() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a.png");
    std::fs::write(&a, b"not a png at all").unwrap();
    let mut ix = library(t.path(), &[&a]);
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        Ok(vec![])
    };
    let id = ix.by_path(&a).unwrap().unwrap().id;
    // Its size is not known (no header): it is scaled down, which fails.
    assert_eq!(step(&mut ix, &read, t.path(), 1, &Tries::default(), &|| false).unwrap(), Step::Unreadable { id });
    assert_eq!(ix.unread_count().unwrap(), 0);
    assert_eq!(reads.get(), 0, "the reader was never asked about it");
}

#[test]
fn a_picture_larger_than_the_limit_is_scaled_down_first_and_the_copy_is_removed() {
    let t = tempfile::tempdir().unwrap();
    let big = png(t.path(), "big.png", 3000, 400, 5);
    let small = png(t.path(), "small.png", 2000, 300, 5);
    let mut ix = library(t.path(), &[&big, &small]);
    let seen = RefCell::new(Vec::new());
    let scratch = t.path().join("scratch");
    let read = |p: &Path| {
        let (w, h) = image::image_dimensions(p).unwrap();
        seen.borrow_mut().push((p.to_path_buf(), w, h));
        Ok(vec![])
    };
    while step(&mut ix, &read, &scratch, 0, &Tries::default(), &|| false).unwrap() != Step::Done {}
    let seen = seen.borrow();
    let of = |name: &str| seen.iter().find(|(p, ..)| p.to_string_lossy().contains(name) || (name == "big" && p.starts_with(&scratch))).cloned();
    let (copy, w, h) = of("big").expect("big was read");
    assert!(copy.starts_with(&scratch), "a copy, not the original");
    assert_eq!((w, h), (2000, 267));
    assert!(!copy.exists(), "the copy is removed once it was read");
    let (original, w, _) = of("small").expect("small was read");
    assert_eq!((original, w), (small, 2000), "2,000 px is within the limit: the file itself");
}

#[test]
fn full_text_search_by_prefix_and_every_word_is_asked_of_the_index() {
    let t = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..3).map(|i| png(t.path(), &format!("p{i}.png"), 10, 10, i as u8)).collect();
    let mut ix = library(t.path(), &files.iter().map(|p| p.as_path()).collect::<Vec<_>>());
    let ids: Vec<u64> = files.iter().map(|p| ix.by_path(p).unwrap().unwrap().id).collect();
    let said = [s(&["Pump 3 Diesel"]), s(&["pumpkin soup", "Invoice 7"]), s(&["Hello", "there"])];
    for (id, lines) in ids.iter().zip(&said) {
        let p = ix.by_id(*id).unwrap().unwrap();
        ix.store_words(*id, p.mtime_ns, p.size, &gather(lines), 1).unwrap();
    }
    let hits = ix.word_hits(&["pump".into(), "inv".into(), "DIESEL".into(), "dies".into(), "ump".into(), "".into(), "\"pump".into(), "pump OR hello".into()], &|| false).unwrap();
    let set = |i: &[usize]| i.iter().map(|k| ids[*k]).collect::<std::collections::HashSet<_>>();
    assert_eq!(hits[0], set(&[0, 1]), "a prefix finds pump and pumpkin");
    assert_eq!(hits[1], set(&[1]));
    assert_eq!(hits[2], set(&[0]), "no matter the case");
    assert_eq!(hits[3], set(&[0]));
    assert_eq!(hits[4], set(&[]), "a prefix, not a middle");
    assert_eq!(hits[5], set(&[]));
    assert_eq!(hits[6], set(&[0, 1]), "a quote typed is a quote, not an operator");
    assert_eq!(hits[7], set(&[]), "OR typed is two words of a phrase, not an operator");
}

#[test]
fn an_index_of_the_first_version_gains_the_words_and_keeps_its_pictures() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path().join("library.db");
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE pictures (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, mtime INTEGER NOT NULL, size INTEGER NOT NULL,
              width INTEGER NOT NULL, height INTEGER NOT NULL, taken INTEGER NOT NULL, source TEXT NOT NULL);
             INSERT INTO pictures VALUES (1, '/p/a.png', 5, 6, 10, 10, 7, 'From p');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let mut ix = Index::open_or_rebuild(&db).unwrap();
    assert_eq!(ix.count().unwrap(), 1, "the pictures are kept");
    assert_eq!(ix.unread_count().unwrap(), 1);
    assert!(ix.store_words(1, 5, 6, "pump", 1).unwrap());
    assert_eq!(ix.word_hits(&["pump".into()], &|| false).unwrap()[0].len(), 1);
    assert!(!std::fs::read_dir(t.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("corrupt")), "not moved aside");
}
