//! Writing the sessions to the disk (#2128): what is written is taken under the disk's lock, a New chat is flushed, a disk that keeps
//! refusing is asked less and less often, and no more than one save waits for it.
//!
//! New chat is final only when its fence is on the disk. A copy taken before the disk's lock could be written after a newer one; and a
//! write that was not flushed could bring the old fence back after a power cut. But a flush costs a stall, so an ordinary save is a write
//! and a rename, as it was; only New chat and the last save at the end of the shell flush, and only the files that are handed over to a
//! mind (`:main`) are flushed. A disk that is full cannot be helped by trying every two seconds for ever, nor by a line in the log each time.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::model::AgentId;
use super::store::write_beside;

/// What a save holds: the files to write, as `(file, contents)`, and the files to delete.
pub type Pending = (Vec<(PathBuf, String)>, Vec<PathBuf>);

/// How a save came out.
#[derive(Debug)]
pub enum Saved {
    /// There was nothing to write.
    Nothing,
    Written,
    Failed(io::Error),
}

/// Take what is to be saved, under the disk's lock, and write it: flushed when `durable`. `take` runs with the lock held, so a copy taken
/// later is never written before one taken earlier. `again` is told the files that were to be deleted, with the lock still held, when the
/// write failed: everything is to be written again at the next try.
pub fn take_and_write(disk: &Mutex<()>, dir: &Path, durable: bool, take: impl FnOnce() -> Pending, again: impl FnOnce(&[PathBuf])) -> Saved {
    let _disk = disk.lock().unwrap_or_else(|e| e.into_inner());
    let (writes, deletes) = take();
    if writes.is_empty() && deletes.is_empty() {
        // A flush was asked for, and an ordinary save has written the change already: what stands there is flushed.
        return match durable.then(|| flush_written(dir)) {
            Some(Err(e)) => Saved::Failed(e),
            _ => Saved::Nothing,
        };
    }
    match write_pending(dir, &writes, &deletes, durable) {
        Ok(()) => Saved::Written,
        Err(e) => {
            again(&deletes);
            Saved::Failed(e)
        }
    }
}

/// Whether `path` is the file of a mind's own chat, the only ones that are handed over.
fn is_main(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(&format!(":{}.jsonl", AgentId::MAIN)))
}

/// Flush the `:main` files as they stand, and the folder.
fn flush_written(dir: &Path) -> io::Result<()> {
    let files = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    for path in files.filter_map(|f| Some(f.ok()?.path())).filter(|p| is_main(p)) {
        std::fs::File::open(path)?.sync_all()?;
    }
    std::fs::File::open(dir)?.sync_all()
}

/// How the files of a save are written, in this order: the file, and whether it is flushed before the rename. Without `durable` none is.
/// With it the `:main` files come first and are flushed (only they are handed over to a mind), the others are written as ever, and the
/// folder is flushed once at the end, for them all.
pub fn plan(writes: &[(PathBuf, String)], durable: bool) -> Vec<(&Path, &str, bool)> {
    let (main, rest): (Vec<_>, Vec<_>) = writes.iter().partition(|(path, _)| is_main(path));
    let flushed = main.into_iter().map(|(path, text)| (path.as_path(), text.as_str(), durable));
    flushed.chain(rest.into_iter().map(|(path, text)| (path.as_path(), text.as_str(), false))).collect()
}

pub(super) fn write_pending(dir: &Path, writes: &[(PathBuf, String)], deletes: &[PathBuf], durable: bool) -> io::Result<()> {
    if !writes.is_empty() {
        std::fs::create_dir_all(dir)?;
    }
    for (path, contents, flush) in plan(writes, durable) {
        write_beside(path, contents, flush)?;
    }
    if durable && !writes.is_empty() {
        std::fs::File::open(dir)?.sync_all()?;
    }
    for path in deletes {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// The one save that may wait for the disk. A save is asked for from the timer, from New chat and from the end of the shell; while one
/// waits for a stuck disk, no further thread is started: the one that waits takes up what was asked when it has the disk, and a New chat
/// that came meanwhile is flushed by it.
#[derive(Default)]
pub struct Lane {
    running: AtomicBool,
    durable: AtomicBool,
    /// A flushed save failed: the next save, whoever asks for it, is flushed.
    retry: AtomicBool,
}

impl Lane {
    /// A save is asked for. True when the caller is to start the thread that saves: none is running.
    pub fn ask(&self, durable: bool) -> bool {
        if durable {
            self.durable.store(true, Ordering::SeqCst);
        }
        !self.running.swap(true, Ordering::SeqCst)
    }

    /// The thread is about to write: whether a flush was asked for since the last one.
    pub fn take_durable(&self) -> bool {
        self.retry.swap(false, Ordering::SeqCst) | self.durable.swap(false, Ordering::SeqCst)
    }

    /// The flushed save failed. Not tried again at once (`go_on`): the timer does it, at the pace of `Backoff`.
    pub fn still_wanted(&self) {
        self.retry.store(true, Ordering::SeqCst);
    }

    /// The thread has written. True when it is to write again: a flush was asked for while it did.
    pub fn go_on(&self) -> bool {
        self.running.store(false, Ordering::SeqCst);
        self.durable.load(Ordering::SeqCst) && !self.running.swap(true, Ordering::SeqCst)
    }
}

/// `work` on a thread of its own, and its result if it is there within `wait`: the last save at the end of the shell must not keep the
/// person waiting for a disk that does not answer.
pub fn within<T: Send + 'static>(wait: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("agents-last-save".into()).spawn(move || drop(tx.send(work()))).ok()?;
    rx.recv_timeout(wait).ok()
}

/// The wait after the first failed save; it doubles with each one.
const FIRST_WAIT: Duration = Duration::from_secs(2);
/// The longest wait.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// How long to wait before trying again after `failures` failed saves in a row.
pub fn wait_after(failures: u32) -> Duration {
    FIRST_WAIT.saturating_mul(1u32.checked_shl(failures.saturating_sub(1)).unwrap_or(u32::MAX)).min(LONGEST_WAIT)
}

/// How a disk that refuses is asked. A New chat tries at once whatever this says (it does not ask), and so does a change made since the
/// last failure (`revision` is not the one it failed at).
#[derive(Default)]
pub struct Backoff {
    failures: u32,
    retry_at: Option<Instant>,
    failed_at_revision: u64,
}

impl Backoff {
    /// Whether the timer's save may go now.
    pub fn due(&self, now: Instant, revision: u64) -> bool {
        self.retry_at.is_none_or(|at| now >= at || revision != self.failed_at_revision)
    }

    /// A save failed. True when it is the first of a run of failures: the one that is logged.
    pub fn failed(&mut self, now: Instant, revision: u64) -> bool {
        let first = self.failures == 0;
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Some(now + wait_after(self.failures));
        self.failed_at_revision = revision;
        first
    }

    /// A save worked. True when the ones before it had failed: the one that is logged.
    pub fn worked(&mut self) -> bool {
        let was_failing = self.failures > 0;
        *self = Backoff::default();
        was_failing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_that_failed_is_wanted_by_the_next_save_and_not_tried_at_once() {
        let lane = Lane::default();
        assert!(lane.ask(true) && lane.take_durable());
        lane.still_wanted();
        assert!(!lane.go_on(), "not again at once on a disk that refuses");
        assert!(lane.ask(false) && lane.take_durable(), "the timer's save is the flushed one now");
        assert!(!lane.go_on());
        assert!(lane.ask(false) && !lane.take_durable(), "once");
    }

    #[test]
    fn a_flush_with_nothing_left_to_write_flushes_what_stands_there() {
        let dir = scratch("flush");
        std::fs::write(dir.join("mind:main.jsonl"), "x").unwrap();
        assert!(matches!(take_and_write(&Mutex::new(()), &dir, true, Default::default, |_| ()), Saved::Nothing));
        assert!(matches!(take_and_write(&Mutex::new(()), &dir.join("not-there"), true, Default::default, |_| ()), Saved::Nothing), "no folder yet: nothing to flush");
        let _ = std::fs::remove_dir_all(&dir);
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-saving-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Two saves meet at the disk: the one that waits for it takes its copy when it has it, so it is the newer one that stays.
    #[test]
    fn what_waits_for_the_disk_writes_the_newest_copy() {
        let dir = scratch("order");
        let file = dir.join("a.jsonl");
        let disk = Arc::new(Mutex::new(()));
        let version = Arc::new(AtomicU64::new(1));
        let busy = disk.lock().unwrap(); // another save is on the disk
        let waiting = {
            let (disk, version, dir, file) = (disk.clone(), version.clone(), dir.clone(), file.clone());
            std::thread::spawn(move || take_and_write(&disk, &dir, false, || (vec![(file, format!("version {}", version.load(Ordering::SeqCst)))], vec![]), |_| {}))
        };
        std::thread::sleep(Duration::from_millis(150));
        version.store(2, Ordering::SeqCst); // a newer change is made while it waits
        drop(busy);
        assert!(matches!(waiting.join().unwrap(), Saved::Written));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "version 2", "an older copy is never written after a newer one");
        assert!(!dir.join("a.jsonl.partial").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_to_save_writes_nothing_and_a_failure_says_what_to_write_again() {
        let dir = scratch("failure");
        let disk = Mutex::new(());
        assert!(matches!(take_and_write(&disk, &dir, false, || (vec![], vec![]), |_| panic!("nothing failed")), Saved::Nothing));
        let blocker = dir.join("a-file");
        std::fs::write(&blocker, "not a folder").unwrap();
        let gone = dir.join("old.jsonl");
        let mut told = Vec::new();
        let saved = take_and_write(&disk, &blocker.join("agents"), true, || (vec![(blocker.join("agents").join("a.jsonl"), "x".into())], vec![gone.clone()]), |deletes| told = deletes.to_vec());
        assert!(matches!(saved, Saved::Failed(_)));
        assert_eq!(told, [gone], "the files to delete are kept for the next try");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wait_doubles_from_two_seconds_to_a_minute() {
        let waits: Vec<u64> = (1..=8).map(|n| wait_after(n).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(wait_after(u32::MAX).as_secs(), 60, "and no number of failures overflows it");
    }

    #[test]
    fn a_disk_that_keeps_failing_is_asked_less_often_and_logged_once() {
        let start = Instant::now();
        let mut backoff = Backoff::default();
        assert!(backoff.due(start, 5), "nothing has failed");
        assert!(backoff.failed(start, 5), "the first failure is the one that is logged");
        assert!(!backoff.due(start + Duration::from_secs(1), 5));
        assert!(backoff.due(start + Duration::from_secs(2), 5));
        assert!(!backoff.failed(start + Duration::from_secs(2), 5), "the second is not logged");
        assert!(!backoff.due(start + Duration::from_secs(5), 5), "four seconds now");
        assert!(backoff.due(start + Duration::from_secs(6), 5));
        for n in 0..10 {
            assert!(!backoff.failed(start + Duration::from_secs(10 * n), 5));
        }
        assert!(!backoff.due(start + Duration::from_secs(90 + 59), 5), "a minute at most");
        assert!(backoff.due(start + Duration::from_secs(90 + 60), 5));
    }

    #[test]
    fn a_new_change_is_tried_at_once_and_a_save_that_works_is_logged_once() {
        let start = Instant::now();
        let mut backoff = Backoff::default();
        assert!(!backoff.worked(), "nothing had failed");
        backoff.failed(start, 5);
        assert!(!backoff.due(start, 5));
        assert!(backoff.due(start, 6), "the person changed something since");
        assert!(backoff.worked(), "it works again: said once");
        assert!(!backoff.worked());
        assert!(backoff.due(start, 5));
        assert!(backoff.failed(start, 7), "a new run of failures is logged again");
    }

    fn files(names: &[&str]) -> Vec<(PathBuf, String)> {
        names.iter().map(|n| (PathBuf::from(format!("/agents/{n}.jsonl")), "x".to_string())).collect()
    }

    #[test]
    fn an_ordinary_save_flushes_nothing_and_a_new_chat_flushes_the_main_files_first() {
        let writes = files(&["pi:c-1", "mind:main", "hermes:c-2", "hermes:main"]);
        let ordinary = plan(&writes, false);
        assert_eq!(ordinary.len(), 4);
        assert!(ordinary.iter().all(|(_, _, flush)| !flush), "an ordinary save is a write and a rename");
        let new_chat: Vec<(String, bool)> = plan(&writes, true).iter().map(|(p, _, f)| (p.file_stem().unwrap().to_string_lossy().into_owned(), *f)).collect();
        assert_eq!(
            new_chat,
            [("mind:main".to_string(), true), ("hermes:main".to_string(), true), ("pi:c-1".to_string(), false), ("hermes:c-2".to_string(), false)],
            "only what is handed over is flushed, and it comes first"
        );
    }

    #[test]
    fn a_flushed_save_writes_every_file_and_deletes_what_is_to_go() {
        let dir = scratch("flushed");
        let gone = dir.join("old.jsonl");
        std::fs::write(&gone, "old").unwrap();
        let writes = vec![(dir.join("pi:c-1.jsonl"), "one".to_string()), (dir.join("mind:main.jsonl"), "two".to_string())];
        write_pending(&dir, &writes, &[gone.clone()], true).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("mind:main.jsonl")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(dir.join("pi:c-1.jsonl")).unwrap(), "one");
        assert!(!gone.exists() && !dir.join("mind:main.jsonl.partial").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_save_waits_at_most_and_a_new_chat_that_comes_meanwhile_is_flushed_by_it() {
        let lane = Lane::default();
        assert!(lane.ask(false), "none is running: the caller starts the thread");
        assert!(!lane.ask(false), "one waits for the disk: no further thread");
        assert!(!lane.ask(false));
        assert!(!lane.take_durable());
        assert!(!lane.go_on(), "nothing was asked that needs another round");
        assert!(lane.ask(false), "it has ended: the next one may start");
        assert!(!lane.ask(true), "New chat while one waits: no new thread");
        assert!(lane.go_on(), "the one that waited writes again, flushed");
        assert!(lane.take_durable());
        assert!(!lane.go_on());
        assert!(lane.ask(false));
    }

    #[test]
    fn the_last_save_is_waited_for_three_seconds_at_most() {
        assert_eq!(within(Duration::from_secs(3), || 7), Some(7));
        let started = Instant::now();
        assert_eq!(within(Duration::from_millis(200), || std::thread::sleep(Duration::from_secs(5))), None, "a disk that does not answer");
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
