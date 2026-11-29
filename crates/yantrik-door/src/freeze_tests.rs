//! The frozen start: the manifest, and every refusal.

use super::*;
use std::os::unix::fs::symlink;

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("door-freeze-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("Documents")).unwrap();
        Home(fs::canonicalize(&p).unwrap())
    }
    fn file(&self, rel: &str, body: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
        p
    }
    fn open(&self, files: &[PathBuf]) -> Result<Door, Refusal> {
        Door::open_in(&Door::root_for(&self.0), &self.0, files)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // The start folder is read-only; give it back before removing.
        if let Ok(rd) = fs::read_dir(Door::root_for(&self.0)) {
            for e in rd.flatten() {
                let _ =
                    fs::set_permissions(e.path().join("start"), fs::Permissions::from_mode(0o700));
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_manifest_records_real_path_sha256_and_size() {
    let h = Home::new("manifest");
    let a = h.file("Documents/a.txt", b"hello");
    let door = h.open(std::slice::from_ref(&a)).unwrap();
    let e = &door.manifest.files[0];
    assert_eq!(e.name, "a.txt");
    assert_eq!(e.real_path, a);
    assert_eq!(e.size, 5);
    // sha256("hello")
    assert_eq!(
        e.sha256,
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    assert_eq!(Manifest::read(&door.dir).unwrap(), door.manifest);
}

#[test]
fn start_is_read_only_work_is_writable_and_run_is_private() {
    let h = Home::new("modes");
    let door = h.open(&[h.file("Documents/a.txt", b"x")]).unwrap();
    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(door.run_dir()), 0o700);
    assert_eq!(mode(door.start_dir().join("a.txt")), 0o400);
    assert_eq!(mode(door.start_dir()), 0o500);
    assert_eq!(mode(door.work_dir().join("a.txt")), 0o600);
    assert_eq!(fs::read(door.work_dir().join("a.txt")).unwrap(), b"x");
    assert_eq!(fs::read(door.start_dir().join("a.txt")).unwrap(), b"x");
    // Root is not held by file modes, so the write is only tried as an ordinary user.
    // SAFETY: geteuid cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        assert!(fs::write(door.start_dir().join("a.txt"), b"y").is_err());
    }
}

#[test]
fn a_symlink_is_refused() {
    let h = Home::new("link");
    let real = h.file("Documents/a.txt", b"x");
    let link = h.0.join("Documents/link.txt");
    symlink(&real, &link).unwrap();
    let why = h.open(&[link]).unwrap_err().0;
    assert!(why.contains("link"), "{why}");
}

#[test]
fn a_file_reached_through_a_linked_folder_to_outside_home_is_refused() {
    let h = Home::new("outside-link");
    let outside = Home::new("elsewhere");
    let secret = outside.file("secret.txt", b"s");
    symlink(&outside.0, h.0.join("Documents/out")).unwrap();
    let why = h
        .open(&[h.0.join("Documents/out/secret.txt")])
        .unwrap_err()
        .0;
    assert!(why.contains("link in its path"), "{why}");
    assert!(secret.exists());
}

#[test]
fn a_linked_parent_folder_is_refused_even_when_it_leads_inside_home() {
    // M1 (#1444): the folder is a link to another folder of the person's own. The old check
    // resolved it and accepted; a folder swapped for a link at the wrong moment is the same
    // thing, so a link in any component is refused, and nothing is made.
    let h = Home::new("inside-link");
    h.file("Documents/real/a.txt", b"x");
    symlink(h.0.join("Documents/real"), h.0.join("Documents/alias")).unwrap();
    let why = h.open(&[h.0.join("Documents/alias/a.txt")]).unwrap_err().0;
    assert!(why.contains("link in its path"), "{why}");
    assert!(
        !Door::root_for(&h.0).join("spent-ids").exists(),
        "a door was started"
    );
}

#[test]
fn a_home_reached_through_a_link_is_still_accepted_as_named() {
    // `$HOME` itself may be a link (a home on another disk): that is the person's, and the
    // folders below it are still held to the rule.
    let h = Home::new("home-link");
    let f = h.file("Documents/a.txt", b"x");
    let alias = h.0.with_file_name(format!(
        "{}-alias",
        h.0.file_name().unwrap().to_str().unwrap()
    ));
    symlink(&h.0, &alias).unwrap();
    let named = alias.join("Documents/a.txt");
    let door = Door::open_in(&Door::root_for(&h.0), &alias, &[named]).unwrap();
    assert_eq!(door.manifest.files[0].real_path, f);
    let _ = fs::remove_file(&alias);
}

#[test]
fn a_directory_and_a_file_outside_home_are_refused() {
    let h = Home::new("dir");
    let why = h.open(&[h.0.join("Documents")]).unwrap_err().0;
    assert!(why.contains("folder"), "{why}");
    let other = Home::new("other-home");
    let f = other.file("a.txt", b"x");
    assert!(h.open(&[f]).unwrap_err().0.contains("not under your home"));
    assert!(h
        .open(&[PathBuf::from("/etc/passwd")])
        .unwrap_err()
        .0
        .contains("not under your home"));
}

#[test]
fn the_size_and_the_count_are_bounded() {
    let h = Home::new("bounds");
    let big = h.0.join("Documents/big.bin");
    let f = fs::File::create(&big).unwrap();
    f.set_len(MAX_FILE_BYTES + 1).unwrap();
    assert!(h.open(&[big]).unwrap_err().0.contains("over the"));
    let many: Vec<PathBuf> = (0..=MAX_FILES)
        .map(|i| h.file(&format!("Documents/f{i}.txt"), b"x"))
        .collect();
    assert!(h.open(&many).unwrap_err().0.contains("at most"));
    assert!(h.open(&[]).unwrap_err().0.contains("at least one"));
}

#[test]
fn a_refused_door_leaves_nothing_and_two_of_one_name_are_refused() {
    let h = Home::new("clean");
    let a = h.file("Documents/a.txt", b"x");
    let b = h.file("Documents/sub/a.txt", b"y");
    assert!(h.open(&[a, b]).unwrap_err().0.contains("both named"));
    let left = fs::read_dir(Door::root_for(&h.0))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "a refusal made a folder");
}

#[test]
fn ids_are_random_and_never_reused() {
    let h = Home::new("ids");
    let f = h.file("Documents/a.txt", b"x");
    let a = h.open(std::slice::from_ref(&f)).unwrap();
    let b = h.open(&[f]).unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(a.id.len(), 32);
    let log = fs::read_to_string(Door::root_for(&h.0).join("spent-ids")).unwrap();
    assert!(log.contains(&a.id) && log.contains(&b.id));
}
