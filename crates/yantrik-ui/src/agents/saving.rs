//! Writing the sessions to the disk (#2128): what is written is taken under the disk's lock, it is written durably, and a disk that keeps
//! refusing is asked less and less often.
//!
//! New chat is final only when its fence is on the disk. A copy taken before the disk's lock could be written after a newer one; and a
//! write that was not flushed could bring the old fence back after a power cut. A disk that is full cannot be helped by trying every two
//! seconds for ever, nor by a line in the log each time.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::store::write_durably;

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

/// Take what is to be saved, under the disk's lock, and write it durably. `take` runs with the lock held, so a copy taken later is never
/// written before one taken earlier. `again` is told the files that were to be deleted, with the lock still held, when the write failed:
/// everything is to be written again at the next try.
pub fn take_and_write(disk: &Mutex<()>, dir: &Path, take: impl FnOnce() -> Pending, again: impl FnOnce(&[PathBuf])) -> Saved {
    let _disk = disk.lock().unwrap_or_else(|e| e.into_inner());
    let (writes, deletes) = take();
    if writes.is_empty() && deletes.is_empty() {
        return Saved::Nothing;
    }
    match write_pending(dir, &writes, &deletes) {
        Ok(()) => Saved::Written,
        Err(e) => {
            again(&deletes);
            Saved::Failed(e)
        }
    }
}

fn write_pending(dir: &Path, writes: &[(PathBuf, String)], deletes: &[PathBuf]) -> io::Result<()> {
    for (path, contents) in writes {
        write_durably(dir, path, contents)?;
    }
    for path in deletes {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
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
            std::thread::spawn(move || take_and_write(&disk, &dir, || (vec![(file, format!("version {}", version.load(Ordering::SeqCst)))], vec![]), |_| {}))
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
        assert!(matches!(take_and_write(&disk, &dir, || (vec![], vec![]), |_| panic!("nothing failed")), Saved::Nothing));
        let blocker = dir.join("a-file");
        std::fs::write(&blocker, "not a folder").unwrap();
        let gone = dir.join("old.jsonl");
        let mut told = Vec::new();
        let saved = take_and_write(&disk, &blocker.join("agents"), || (vec![(blocker.join("agents").join("a.jsonl"), "x".into())], vec![gone.clone()]), |deletes| told = deletes.to_vec());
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
}
