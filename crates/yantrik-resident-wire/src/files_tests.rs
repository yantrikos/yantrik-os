use crate::files::{note_text, walk_most, DEPTH, NOTE_BYTES};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-trip-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(path: PathBuf) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"inside").unwrap();
}

#[test]
fn names_three_levels_deep_no_hidden_ones_and_no_links() {
    let root = scratch("walk");
    touch(root.join("a.pdf"));
    touch(root.join("one/b.pdf"));
    touch(root.join("one/two/c.pdf"));
    touch(root.join("one/two/three/d.pdf"));
    touch(root.join("one/two/three/four/e.pdf"));
    touch(root.join(".hidden/f.pdf"));
    touch(root.join(".g.pdf"));
    touch(root.join("one/.h.pdf"));
    std::os::unix::fs::symlink(root.join("one"), root.join("link")).unwrap();
    std::os::unix::fs::symlink(root.join("a.pdf"), root.join("link.pdf")).unwrap();
    let w = walk_most(&[root.clone(), root.join("missing")], 5000);
    let mut names: Vec<&str> = w.files.iter().map(|(_, f)| f.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["a.pdf", "b.pdf", "c.pdf", "d.pdf"], "depth {DEPTH}, nothing hidden, no link");
    assert!(!w.cut);
    assert!(w.files.iter().all(|(p, f)| p.ends_with(&f.name)));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn more_than_the_most_are_said_not_read() {
    let root = scratch("cut");
    for i in 0..30 {
        touch(root.join(format!("f{i}.txt")));
    }
    let w = walk_most(&[root.clone()], 25);
    assert_eq!(w.files.len(), 25);
    assert!(w.cut);
    let w = walk_most(&[root.clone()], 30);
    assert!(!w.cut, "exactly the most is not more");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_note_is_read_only_so_far() {
    let root = scratch("note");
    let path = root.join("n.md");
    std::fs::write(&path, "x".repeat(NOTE_BYTES as usize + 1000)).unwrap();
    assert_eq!(note_text(&path).len() as u64, NOTE_BYTES);
    assert_eq!(note_text(&root.join("none.md")), "");
    let _ = std::fs::remove_dir_all(root);
}
