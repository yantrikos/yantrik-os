//! The state file and the machine over it, on real files (#1863).

use super::*;

use state::{DirOps, Read, WriteError};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-mail-state-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn st(switch: Switch, cleanup: Cleanup, generation: u64) -> State {
    State { switch, cleanup, generation }
}

fn put(path: &std::path::Path, s: &State) {
    state::write(path, s, &DirOps::default()).unwrap();
}

/// A machine over a store, a fake service and clock, and a cleaner that counts its requests and commits as the
/// worker does.
fn over(store: Box<dyn Store>, w: &World, asked: &Arc<Mutex<Vec<u64>>>) -> Machine {
    struct Commit(Arc<Mutex<Vec<u64>>>);
    impl Cleaner for Commit {
        fn run(&self, g: u64, m: &Machine) -> Result<usize, ()> {
            self.0.lock().unwrap().push(g);
            m.serve_cleanup(g, &|| Ok(2))
        }
    }
    Machine::new(
        store,
        Box::new(Svc {
            enabled: w.enabled.clone(),
            log: w.log.clone(),
            describes: w.describes.clone(),
            takes_then_loses: w.takes_then_loses.clone(),
            refuses: w.refuses.clone(),
            describe_down: w.describe_down.clone(),
            order: w.order.clone(),
            answers_off: w.answers_off.clone(),
        }),
        Box::new(Clk { running: w.running.clone(), log: w.log.clone() }),
        Box::new(FakeMode(w.bypass.clone())),
        Box::new(Commit(asked.clone())),
    )
}

/// A store whose directory cannot be opened, or whose flush fails (as a directory in the way or a full disk would).
/// `skip`: how many flushes succeed before `sync_fails` takes effect.
fn failing(path: std::path::PathBuf, open_fails: bool, sync_fails: Arc<AtomicBool>, skip: usize) -> Box<dyn Store> {
    let flushes = Arc::new(AtomicUsize::new(0));
    Box::new(state::File::with_ops(
        path,
        DirOps {
            open: Box::new(move |d| if open_fails { Err(std::io::Error::other("cannot open the directory")) } else { std::fs::File::open(d) }),
            sync: Box::new(move |f| {
                if sync_fails.load(Ordering::SeqCst) && flushes.fetch_add(1, Ordering::SeqCst) >= skip {
                    Err(std::io::Error::other("flush failed"))
                } else {
                    f.sync_all()
                }
            }),
        },
    ))
}

/// 1. The state file cannot be read at start; it becomes readable; an unrelated save of the settings happens: the
/// state file is byte for byte what it was, `pending` included. The settings never write this file.
#[test]
fn a_recovered_state_file_is_never_overwritten_by_anything_but_this_machine() {
    let d = dir("recovered");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::Off, Cleanup::Pending, 3));
    let before = std::fs::read(&path).unwrap();
    // It cannot be read: a directory stands where the file is.
    let held = d.join("held");
    std::fs::rename(&path, &held).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(state::read(&path), Read::Unreadable);
    let file = state::File::new(path.clone());
    assert_eq!(file.load(), Loaded::Unreadable, "unreadable is not absent: no default is made up over it");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&held, &path).unwrap();
    // The person saves an unrelated preference: the settings code writes the settings file, never this one.
    let settings = include_str!("../../wire/settings.rs").split("#[cfg(test)]").next().unwrap();
    assert_eq!(settings.matches("mail_sense_state_path").count(), 1, "the path is defined there and used nowhere in the settings code");
    assert!(!settings.contains("pub mail_sense") && !settings.contains("raw_text"), "no legacy key, no migration");
    std::fs::write(d.join("settings.yaml"), "dark_mode: true\n").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before, "byte for byte what it was");
    assert_eq!(file.load(), Loaded::Valid(st(Switch::Off, Cleanup::Pending, 3)));
}

/// 1 (round 4). No file is off, nothing owed, generation 0, and reading never writes: not `load`, not `mirror()`,
/// not `status`'s state, not the count, not the pump's gate. A fresh install owes nothing.
#[test]
fn reading_never_writes_and_a_fresh_install_owes_nothing() {
    let d = dir("pure-read");
    let path = d.join("mail_sense_state.json");
    let file = state::File::new(path.clone());
    for _ in 0..3 {
        assert_eq!(file.load(), Loaded::Valid(State::FRESH));
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing was made");
    let w = World::new(Switch::Off, false);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    assert_eq!((m.mirror(), m.readable(), m.pending(), m.cleanup_due()), (Switch::Off, true, false, false));
    m.settle_at_start();
    assert!(asked.lock().unwrap().is_empty(), "a fresh install is not swept");
    assert!(w.log().is_empty() && !path.exists(), "and nothing is written until something changes");
    assert_eq!(removed_of(m.stop_counted()), Some(0));
    assert!(!path.exists());
    // The legacy key and its machinery are gone.
    let src = include_str!("../state.rs");
    assert!(!src.contains("migrate") && !src.contains("serde_yaml"));
}

/// 1 (round 4, the barrier). A reader paused after it read cannot change what a stop wrote: reads write nothing,
/// so the state a stop saved is the state that is there when the reader resumes.
#[test]
fn a_paused_reader_cannot_change_what_a_stop_wrote() {
    let d = dir("paused-reader");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    struct Paused {
        inner: state::File,
        entered: Arc<AtomicBool>,
        go: Arc<AtomicBool>,
        first: AtomicBool,
    }
    impl Store for Paused {
        fn load(&self) -> Loaded {
            let seen = self.inner.load();
            // Only the reader's first read pauses (after it has read, before it returns).
            if self.first.swap(false, Ordering::SeqCst) {
                self.entered.store(true, Ordering::SeqCst);
                while !self.go.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            seen
        }
        fn save(&self, s: &State) -> Result<(), String> {
            self.inner.save(s)
        }
    }
    let (entered, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = Arc::new(over(Box::new(Paused { inner: state::File::new(path.clone()), entered: entered.clone(), go: go.clone(), first: AtomicBool::new(true) }), &w, &asked));
    let reader = {
        let m = m.clone();
        std::thread::spawn(move || m.mirror())
    };
    while !entered.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(removed_of(m.stop_counted()), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
    go.store(true, Ordering::SeqCst);
    assert_eq!(reader.join().unwrap(), Switch::On, "the reader saw what it read");
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)), "and changed nothing");
    assert_eq!(*asked.lock().unwrap(), [1]);
}

/// 2. The write of `off` + `pending` fails: the file is unchanged, the worker gets no request, admission stays as
/// it was, the action says so.
#[test]
fn a_write_that_fails_changes_nothing_on_disk_and_asks_nothing() {
    let d = dir("write-fails");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let before = std::fs::read(&path).unwrap();
    std::fs::create_dir(path.with_extension("tmp")).unwrap(); // the temporary file cannot be made
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    assert!(m.stop().is_err(), "the action says so");
    assert_eq!(std::fs::read(&path).unwrap(), before, "the file is unchanged");
    assert!(asked.lock().unwrap().is_empty(), "the worker got no request");
    assert_eq!(m.mirror(), Switch::On, "admission is as it was: still on, nothing owed");
}

/// 3. The directory cannot be opened: it is opened before anything is staged, so nothing is written, nothing is
/// asked, and the worker's next tick removes nothing.
#[test]
fn a_directory_that_cannot_be_opened_writes_nothing_and_the_next_tick_removes_nothing() {
    let d = dir("dir-open");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let before = std::fs::read(&path).unwrap();
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(failing(path.clone(), true, Arc::new(AtomicBool::new(false)), 0), &w, &asked);
    assert!(m.stop().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing was staged or renamed");
    assert!(!path.with_extension("tmp").exists());
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(m.serve_pending(|| panic!("nothing is owed: the next tick removes nothing")), None);
    assert_eq!(m.mirror(), Switch::On, "admission is as it was");
}

/// 3. The flush fails after the rename: the new state is on disk but not certain. The action says so, no cleanup
/// is asked, no clock runs, the worker's next tick removes nothing; and when a later flush succeeds the state is
/// certain and the removal is admitted.
#[test]
fn a_flush_that_fails_after_the_rename_is_not_certain_until_a_later_flush_succeeds() {
    let d = dir("flush-fails");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let flush_fails = Arc::new(AtomicBool::new(true));
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(failing(path.clone(), false, flush_fails.clone(), 1), &w, &asked);
    m.settle_at_start();
    w.running.store(true, Ordering::SeqCst);
    // The first save is `turning_off` (ignored if it fails): the stop's own write of `off` + `pending` is the one
    // that matters; it fails after the rename.
    assert!(m.stop().is_err(), "the action says so");
    assert!(asked.lock().unwrap().is_empty(), "no cleanup is asked");
    assert!(!w.running.load(Ordering::SeqCst), "no clock");
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Pending, 1)), "it is in place");
    assert_eq!(m.mirror(), Switch::Off);
    assert!(!m.readable() && m.unusable_word() == "unsure", "but nothing is certain");
    assert_eq!(m.allow(), Err(UNSURE.to_string()));
    assert_eq!(m.serve_pending(|| panic!("not certain: nothing is removed")), None, "the worker's next tick");
    assert_eq!(m.serve_cleanup(1, &|| panic!("not certain: nothing is removed")), Err(()));
    assert!(asked.lock().unwrap().is_empty());
    // A later flush succeeds: certain, and the removal is admitted.
    flush_fails.store(false, Ordering::SeqCst);
    assert_eq!(m.serve_pending(|| Ok(2)), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
}

/// The reading is strict: an unknown word, a missing or null field, a field it does not know, or not this format
/// at all is unreadable, never "absent".
#[test]
fn the_state_file_is_read_strictly() {
    let d = dir("strict");
    let path = d.join("mail_sense_state.json");
    assert_eq!(state::read(&path), Read::Absent);
    for (name, body) in [
        ("unknown switch", r#"{"switch":"maybe","cleanup":"done","generation":0}"#),
        ("empty switch", r#"{"switch":"","cleanup":"done","generation":0}"#),
        ("unknown cleanup", r#"{"switch":"off","cleanup":"","generation":0}"#),
        ("missing generation", r#"{"switch":"off","cleanup":"done"}"#),
        ("null cleanup", r#"{"switch":"off","cleanup":null,"generation":0}"#),
        ("a field it does not know", r#"{"switch":"off","cleanup":"done","generation":0,"x":1}"#),
        ("not this format", "switch: off"),
        ("empty", ""),
    ] {
        std::fs::write(&path, body).unwrap();
        assert_eq!(state::read(&path), Read::Unreadable, "{name}");
    }
    put(&path, &st(Switch::TurningOff, Cleanup::Pending, u64::MAX));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::TurningOff, Cleanup::Pending, u64::MAX)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

/// 6. A crash between the temporary file and the rename leaves the old file whole; the next write replaces it.
#[test]
fn a_crash_between_the_temporary_file_and_the_rename_leaves_the_old_file_whole() {
    let d = dir("crash");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::Off, Cleanup::Pending, 2));
    std::fs::write(path.with_extension("tmp"), r#"{"switch":"on","cleanup":"do"#).unwrap(); // half-written, never renamed
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Pending, 2)));
    put(&path, &st(Switch::Off, Cleanup::Done, 2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 2)));
    assert!(!path.with_extension("tmp").exists());
}

/// 7. The whole flow against the real file: a stop saves `off` + `pending` + the next generation in one write and
/// the worker's commit alone writes `done`; a pending marker left by a crash is retried at start, locally.
#[test]
fn the_machine_over_the_real_file_follows_the_same_flow() {
    let d = dir("flow");
    let path = d.join("mail_sense_state.json");
    let w = World::new(Switch::Off, false);
    let asked = Arc::new(Mutex::new(Vec::<u64>::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    m.settle_at_start();
    assert!(asked.lock().unwrap().is_empty() && !path.exists());
    assert_eq!(m.allow(), Ok(Switch::On));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::On, Cleanup::Done, 0)));
    assert_eq!(removed_of(m.stop_counted()), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
    assert_eq!(*asked.lock().unwrap(), [1]);
    // A crash left it pending: the next start retries, locally.
    put(&path, &st(Switch::Off, Cleanup::Pending, 5));
    let calls = w.describes.load(Ordering::SeqCst);
    over(Box::new(state::File::new(path.clone())), &w, &asked).settle_at_start();
    assert_eq!(*asked.lock().unwrap(), [1, 5]);
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 5)));
    assert_eq!(w.describes.load(Ordering::SeqCst), calls, "the service was not called");
}
