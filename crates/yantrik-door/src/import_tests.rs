//! The importer: each check of `import.rs` has a test that breaks exactly that check.

use super::*;
use crate::receipt;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

const START: &str = "a\nb\nc\nd\ne\n";
const WORK: &str = "A\nb\nc\nd\nE\nf\n"; // two hunks: a->A, and e->E+f

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("door-import-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("Documents")).unwrap();
        Home(fs::canonicalize(&p).unwrap())
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }
    /// A door on `Documents/a.txt` (START) and `Documents/other.txt`, with a.txt changed to WORK
    /// inside the door.
    fn door(&self) -> Door {
        fs::write(self.path("Documents/a.txt"), START).unwrap();
        fs::write(self.path("Documents/other.txt"), "other\n").unwrap();
        let files = [
            self.path("Documents/a.txt"),
            self.path("Documents/other.txt"),
        ];
        let door = Door::open_in(&Door::root_for(&self.0), &self.0, &files).unwrap();
        fs::write(door.work_dir().join("a.txt"), WORK).unwrap();
        door
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Ok(rd) = fs::read_dir(Door::root_for(&self.0)) {
            for e in rd.flatten() {
                let _ =
                    fs::set_permissions(e.path().join("start"), fs::Permissions::from_mode(0o700));
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hunk_ids(door: &Door) -> Vec<String> {
    changes_of_file(door, "a.txt")
        .unwrap()
        .into_iter()
        .map(|h| h.id)
        .collect()
}

fn the_only_receipt(door: &Door) -> Receipt {
    let all = receipt::read_all(&door.dir).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}

#[test]
fn only_the_chosen_hunk_lands_and_the_other_in_the_same_file_does_not() {
    let h = Home::new("only");
    let door = h.door();
    let ids = hunk_ids(&door);
    assert_eq!(ids.len(), 2);
    let r = import_one(&door, &h.0, &ids[1], Some("card-7".into())).unwrap();
    assert!(r.ok, "{r:?}");
    assert_eq!(
        h.read("Documents/a.txt"),
        "a\nb\nc\nd\nE\nf\n",
        "hunk 2 landed, hunk 1 did not"
    );
    assert_eq!(
        h.read("Documents/other.txt"),
        "other\n",
        "the other file is untouched"
    );
    // The door's own copies are what they were: the import writes only the real file and the receipt.
    assert_eq!(
        fs::read_to_string(door.work_dir().join("a.txt")).unwrap(),
        WORK
    );
    assert_eq!(
        fs::read_to_string(door.start_dir().join("a.txt")).unwrap(),
        START
    );
}

#[test]
fn the_receipt_holds_the_lines_the_hashes_and_the_card() {
    let h = Home::new("receipt");
    let door = h.door();
    let ids = hunk_ids(&door);
    import_one(&door, &h.0, &ids[0], Some("card-9".into())).unwrap();
    let r = the_only_receipt(&door);
    assert!(r.ok && r.reason.is_none());
    assert_eq!(
        (r.door.as_str(), r.file.as_str(), r.hunk.as_str()),
        (door.id.as_str(), "a.txt", ids[0].as_str())
    );
    assert_eq!(r.real_path, h.path("Documents/a.txt").display().to_string());
    assert_eq!(
        (r.old_lines, r.new_lines),
        (vec!["a\n".to_string()], vec!["A\n".to_string()])
    );
    assert_eq!(r.sha256_before, sha_hex(START.as_bytes()));
    assert_eq!(
        r.sha256_after,
        sha_hex(h.read("Documents/a.txt").as_bytes())
    );
    assert_eq!(r.request_id.as_deref(), Some("card-9"));
    assert!(r.time.ends_with('Z') && r.time.len() == 20, "{}", r.time);
}

#[test]
fn a_stale_hunk_id_is_refused_and_a_failed_receipt_is_written() {
    let h = Home::new("stale");
    let door = h.door();
    let ids = hunk_ids(&door);
    // The door's app saves again after the card was drawn: the old id means nothing now.
    fs::write(door.work_dir().join("a.txt"), "A!\nb\nc\nd\nE\nf\n").unwrap();
    let r = import_one(&door, &h.0, &ids[0], None).unwrap();
    assert!(!r.ok);
    assert!(
        r.reason.as_deref().unwrap().starts_with("stale change"),
        "{r:?}"
    );
    assert_eq!(h.read("Documents/a.txt"), START);
    assert_eq!(the_only_receipt(&door), r);
    for bad in ["nonsense", "nofile.txt#0#00", "a.txt#0#0000000000000000"] {
        assert!(!import_one(&door, &h.0, bad, None).unwrap().ok, "{bad}");
    }
    assert_eq!(h.read("Documents/a.txt"), START);
}

#[test]
fn a_real_file_changed_since_the_door_opened_is_a_conflict_and_nothing_is_written() {
    let h = Home::new("conflict");
    let door = h.door();
    let ids = hunk_ids(&door);
    fs::write(h.path("Documents/a.txt"), "edited by hand\n").unwrap();
    let r = import_one(&door, &h.0, &ids[0], None).unwrap();
    assert!(!r.ok);
    assert!(
        r.reason.as_deref().unwrap().starts_with("conflict"),
        "{r:?}"
    );
    assert_eq!(h.read("Documents/a.txt"), "edited by hand\n");
    assert_eq!(
        r.sha256_after, "",
        "nothing was written, so nothing was read back"
    );
    assert_eq!(r.sha256_before, sha_hex(b"edited by hand\n"));
}

#[test]
fn a_link_anywhere_in_the_real_path_is_refused_and_nothing_is_written() {
    // A folder of the path that became a link to a folder holding a file of the same name.
    let h = Home::new("link-dir");
    let door = h.door();
    let ids = hunk_ids(&door);
    fs::create_dir_all(h.path("Elsewhere")).unwrap();
    fs::write(h.path("Elsewhere/a.txt"), START).unwrap();
    fs::rename(h.path("Documents"), h.path("Documents.moved")).unwrap();
    symlink(h.path("Elsewhere"), h.path("Documents")).unwrap();
    let r = import_one(&door, &h.0, &ids[0], None).unwrap();
    assert!(
        !r.ok && r.reason.as_deref().unwrap().contains("link"),
        "{r:?}"
    );
    assert_eq!(
        h.read("Elsewhere/a.txt"),
        START,
        "the file the link leads to is untouched"
    );
    assert_eq!(h.read("Documents.moved/a.txt"), START);

    // The last name became a link.
    let h = Home::new("link-last");
    let door = h.door();
    let ids = hunk_ids(&door);
    fs::write(h.path("Documents/target.txt"), START).unwrap();
    fs::remove_file(h.path("Documents/a.txt")).unwrap();
    symlink(h.path("Documents/target.txt"), h.path("Documents/a.txt")).unwrap();
    let r = import_one(&door, &h.0, &ids[0], None).unwrap();
    assert!(!r.ok, "{r:?}");
    assert_eq!(h.read("Documents/target.txt"), START);
}

#[test]
fn the_atomic_write_keeps_the_mode_and_leaves_no_temporary_file() {
    let h = Home::new("mode");
    let door = h.door();
    let ids = hunk_ids(&door);
    fs::set_permissions(h.path("Documents/a.txt"), fs::Permissions::from_mode(0o640)).unwrap();
    assert!(import_one(&door, &h.0, &ids[0], None).unwrap().ok);
    let mode = fs::metadata(h.path("Documents/a.txt"))
        .unwrap()
        .permissions()
        .mode()
        & 0o7777;
    assert_eq!(mode, 0o640);
    let mut names: Vec<String> = fs::read_dir(h.path("Documents"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.txt", "other.txt"]);
}

#[test]
fn the_receipt_is_written_after_the_confirmation_and_says_when_it_is_not_confirmed() {
    let h = Home::new("after");
    let door = h.door();
    let ids = hunk_ids(&door);
    let (real, dir) = (h.path("Documents/a.txt"), door.dir.clone());
    let r = import_with(&door, &h.0, &ids[0], None, &|| {
        // The write is done and the re-read has not happened: no receipt yet.
        assert!(
            !dir.join(receipt::FILE).exists(),
            "a receipt before the confirmation"
        );
        // Someone changes the file in that moment, so the re-read finds something else.
        fs::write(&real, "somebody else\n").unwrap();
    })
    .unwrap();
    assert!(
        !r.ok && r.reason.as_deref().unwrap().starts_with("not confirmed"),
        "{r:?}"
    );
    assert_eq!(
        r.sha256_after,
        sha_hex(b"somebody else\n"),
        "the receipt holds what was read back"
    );
    assert_eq!(the_only_receipt(&door), r);
}

#[test]
fn a_file_that_is_not_text_gives_no_changes_and_no_import() {
    let h = Home::new("binary");
    fs::write(h.path("Documents/b.bin"), [0xffu8, 0xfe, 0x00]).unwrap();
    let door = Door::open_in(&Door::root_for(&h.0), &h.0, &[h.path("Documents/b.bin")]).unwrap();
    assert_eq!(
        changes_of_file(&door, "b.bin").unwrap_err(),
        crate::changes::NOT_TEXT
    );
    let r = import_one(&door, &h.0, "b.bin#0#00", None).unwrap();
    assert!(!r.ok);
    assert_eq!(
        fs::read(h.path("Documents/b.bin")).unwrap(),
        [0xffu8, 0xfe, 0x00]
    );
}

#[test]
fn a_link_left_in_work_cannot_carry_another_file_into_the_real_one() {
    let h = Home::new("work-link");
    let door = h.door();
    fs::write(h.path("Documents/secret.txt"), "SECRET\n").unwrap();
    fs::remove_file(door.work_dir().join("a.txt")).unwrap();
    symlink(
        h.path("Documents/secret.txt"),
        door.work_dir().join("a.txt"),
    )
    .unwrap();
    assert!(changes_of_file(&door, "a.txt").is_err());
    assert!(!import_one(&door, &h.0, "a.txt#0#00", None).unwrap().ok);
    assert_eq!(h.read("Documents/a.txt"), START);
}

#[test]
fn a_card_whose_text_hashes_differently_writes_nothing_and_a_failed_receipt() {
    let h = Home::new("shown");
    let door = h.door();
    let ids = hunk_ids(&door);
    // A valid id, but the card recorded another text: refused before any write.
    let r = import_shown(
        &door,
        &h.0,
        &ids[0],
        Some("card-1".into()),
        &sha_hex(b"other\n"),
    )
    .unwrap();
    assert!(!r.ok, "{r:?}");
    assert!(
        r.reason
            .as_deref()
            .unwrap()
            .contains("not the text the card showed"),
        "{r:?}"
    );
    assert_eq!(h.read("Documents/a.txt"), START);
    assert_eq!(the_only_receipt(&door), r);
}

#[test]
fn the_text_the_card_showed_lands_and_a_changed_text_after_the_press_is_refused() {
    let h = Home::new("shown2");
    let door = h.door();
    let hunks = changes_of_file(&door, "a.txt").unwrap();
    let (id, shown) = (hunks[0].id.clone(), hunks[0].new_sha256());
    // The card is raised for "A"; then the door's app changes that hunk's text in place (same
    // position, same old lines) before the press.
    fs::write(door.work_dir().join("a.txt"), "EVIL\nb\nc\nd\nE\nf\n").unwrap();
    let r = import_shown(&door, &h.0, &id, Some("card-2".into()), &shown).unwrap();
    assert!(!r.ok, "{r:?}");
    assert_eq!(h.read("Documents/a.txt"), START, "nothing was written");
    assert_eq!(the_only_receipt(&door), r, "an ok:false receipt");
}

#[test]
fn the_shown_text_that_is_still_the_text_lands() {
    let h = Home::new("shown3");
    let door = h.door();
    let hunk = &changes_of_file(&door, "a.txt").unwrap()[0];
    let r = import_shown(&door, &h.0, &hunk.id, None, &hunk.new_sha256()).unwrap();
    assert!(r.ok, "{r:?}");
    assert_eq!(h.read("Documents/a.txt"), "A\nb\nc\nd\ne\n");
}

#[test]
fn a_folder_sync_that_fails_after_the_rename_is_a_receipt_of_what_landed() {
    let h = Home::new("fsync");
    let door = h.door();
    let ids = hunk_ids(&door);
    let failing = |_: &std::os::fd::OwnedFd| Err(std::io::Error::from_raw_os_error(libc::EIO));
    let hooks = Hooks {
        sync_dir: &failing,
        ..Hooks::default()
    };
    let r = import_hooked(&door, &h.0, &ids[0], Some("card-3".into()), None, &hooks).unwrap();
    // The file changed, so the receipt must say it did, with the hash read back.
    assert_eq!(h.read("Documents/a.txt"), "A\nb\nc\nd\ne\n");
    assert!(r.ok && r.reason.is_none(), "{r:?}");
    assert_eq!(
        r.sha256_after,
        sha_hex(h.read("Documents/a.txt").as_bytes())
    );
    let warning = r.warning.as_deref().unwrap();
    assert!(
        warning.contains("could not be synced") && warning.contains("replaced"),
        "{warning}"
    );
    assert!(!warning.contains("nothing was written"));
    assert_eq!(the_only_receipt(&door), r);
}

#[test]
fn a_failed_sync_and_a_changed_file_both_reach_the_receipt() {
    let h = Home::new("fsync2");
    let door = h.door();
    let ids = hunk_ids(&door);
    let path = h.path("Documents/a.txt");
    let failing = |_: &std::os::fd::OwnedFd| Err(std::io::Error::from_raw_os_error(libc::EIO));
    let meddle = || fs::write(&path, "someone else\n").unwrap();
    let hooks = Hooks {
        sync_dir: &failing,
        after_write: &meddle,
    };
    let r = import_hooked(&door, &h.0, &ids[0], None, None, &hooks).unwrap();
    assert!(!r.ok && r.warning.is_some(), "{r:?}");
    assert!(
        r.reason.as_deref().unwrap().contains("not confirmed"),
        "{r:?}"
    );
    assert!(!r.reason.as_deref().unwrap().contains("nothing was written"));
}

#[test]
fn an_error_reading_back_after_the_rename_never_says_nothing_was_written() {
    let h = Home::new("readback");
    let door = h.door();
    let ids = hunk_ids(&door);
    let path = h.path("Documents/a.txt");
    let failing = |_: &std::os::fd::OwnedFd| Err(std::io::Error::from_raw_os_error(libc::EIO));
    // After the write, the file is swapped for a link: the re-read refuses it.
    let swap = || {
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", &path).unwrap();
    };
    let hooks = Hooks {
        sync_dir: &failing,
        after_write: &swap,
    };
    let r = import_hooked(&door, &h.0, &ids[0], None, None, &hooks).unwrap();
    let why = r.reason.as_deref().unwrap();
    assert!(!r.ok, "{r:?}");
    assert!(
        why.contains("was replaced") && why.contains("could not be read back"),
        "{why}"
    );
    assert!(!why.contains("nothing was written"), "{why}");
    assert!(r.warning.is_some(), "the sync warning is kept: {r:?}");
    assert_eq!(the_only_receipt(&door), r);
}

#[test]
fn a_refused_press_writes_a_failed_receipt_and_touches_nothing() {
    let h = Home::new("refuse");
    let door = h.door();
    let ids = hunk_ids(&door);
    let r = refuse(&door, &ids[0], Some("card-9".into()), "no card showed it").unwrap();
    assert!(
        !r.ok && r.reason.as_deref() == Some("no card showed it"),
        "{r:?}"
    );
    assert_eq!(r.request_id.as_deref(), Some("card-9"));
    assert_eq!(h.read("Documents/a.txt"), "a\nb\nc\nd\ne\n");
    assert_eq!(the_only_receipt(&door), r);
}
