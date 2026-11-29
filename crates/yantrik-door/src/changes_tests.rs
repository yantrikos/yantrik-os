use super::*;

fn texts(h: &Hunk) -> (String, String) {
    (h.old_lines.concat(), h.new_lines.concat())
}

#[test]
fn an_added_line_is_one_hunk_that_covers_no_old_line() {
    let h = hunks_between("a.txt", "one\ntwo\n", "one\ntwo\nthree\n");
    assert_eq!(h.len(), 1);
    assert_eq!(texts(&h[0]), (String::new(), "three\n".to_string()));
    assert_eq!(h[0].old_range(), None);
    assert_eq!(
        h[0].where_it_lands(),
        "This adds lines after line 2 of a.txt"
    );
}

#[test]
fn a_removed_line_is_one_hunk_with_its_range() {
    let h = hunks_between("a.txt", "one\ntwo\nthree\n", "one\nthree\n");
    assert_eq!(h.len(), 1);
    assert_eq!(texts(&h[0]), ("two\n".to_string(), String::new()));
    assert_eq!(h[0].old_range(), Some((2, 2)));
    assert_eq!(h[0].where_it_lands(), "This removes lines 2-2 of a.txt");
}

#[test]
fn a_changed_line_is_one_hunk_not_a_delete_and_an_insert() {
    let h = hunks_between("a.txt", "one\ntwo\nthree\n", "one\n2\nthree\n");
    assert_eq!(h.len(), 1, "{h:?}");
    assert_eq!(texts(&h[0]), ("two\n".to_string(), "2\n".to_string()));
    assert_eq!(h[0].where_it_lands(), "This replaces lines 2-2 of a.txt");
}

#[test]
fn several_changes_in_one_file_are_several_hunks_in_order() {
    let h = hunks_between("a.txt", "a\nb\nc\nd\ne\n", "A\nb\nc\nd\nE\nf\n");
    assert_eq!(h.len(), 2, "{h:?}");
    assert_eq!((h[0].index, h[1].index), (0, 1));
    assert_eq!(texts(&h[0]), ("a\n".to_string(), "A\n".to_string()));
    assert_eq!(texts(&h[1]), ("e\n".to_string(), "E\nf\n".to_string()));
    assert_eq!(h[1].old_range(), Some((5, 5)));
    assert!(h[0].id != h[1].id);
}

#[test]
fn no_change_is_no_hunk_and_a_missing_final_newline_is_a_change() {
    assert!(hunks_between("a", "x\n", "x\n").is_empty());
    let h = hunks_between("a", "x\ny", "x\ny\n");
    assert_eq!(h.len(), 1);
    assert_eq!(texts(&h[0]), ("y".to_string(), "y\n".to_string()));
}

#[test]
fn the_id_names_the_file_the_place_and_the_text() {
    let a = hunks_between("a.txt", "x\n", "y\n");
    let b = hunks_between("a.txt", "x\n", "z\n");
    assert!(a[0].id.starts_with("a.txt#0#"));
    assert_ne!(a[0].id, b[0].id, "a different new text is a different id");
    assert_eq!(
        a[0].id,
        hunks_between("a.txt", "x\n", "y\n")[0].id,
        "stable"
    );
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("door-changes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn a_file_that_is_not_utf8_says_it_cannot_be_split() {
    let d = scratch("bin");
    std::fs::write(d.join("b.bin"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(read_text(&d, "b.bin").unwrap_err(), NOT_TEXT);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_link_left_in_the_work_folder_is_not_followed() {
    let d = scratch("link");
    std::fs::write(d.join("secret"), "the person's secret\n").unwrap();
    std::os::unix::fs::symlink(d.join("secret"), d.join("f.txt")).unwrap();
    assert!(read_text(&d, "f.txt").is_err());
    let _ = std::fs::remove_dir_all(&d);
}
