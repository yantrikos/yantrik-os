//! What you ran before, kept by the Terminal (#1661): the command, the folder, the time and how it
//! ended. On this machine only, in the app's own data folder, mode 0600, at most [`CAP`] commands.
//! Nothing here is ever sent, or shown to a Mind (`describe` does not read it, and no action
//! returns it). It is not seeded from `~/.bash_history`: those lines have no status, are never
//! offered, and would be a second copy of the person's history for nothing.
//!
//! What is not kept ([`kept`], and [`History::record`]): a command that did not end with status 0
//! (failed, not found, or not known to have ended: a mistyped password lives there), a command typed
//! with a leading space (bash's own convention for "do not remember this"), a line typed at a
//! password prompt, anything in Private mode, a command with a control character in it (several
//! lines, an escape), and one that names a secret (`secrets.rs`).
//!
//! The file: `history.jsonl` in the data folder, opened without following a link, made 0600 whenever
//! it is opened. **The update thread never touches it**: `record` keeps the line in memory and hands
//! it to a writer thread, which appends and rewrites under an `flock` (two windows are two
//! processes) that it asks for without waiting (`LOCK_NB`, a few short retries, and the line is
//! dropped if it is not had). A rewrite re-reads what the other window wrote, writes a unique
//! `O_EXCL` file, `fsync`s it and renames; after a failed one the next attempt waits another
//! [`SLACK`] lines. A line is only appended after a newline. At most the last 16 MB is read, and the
//! oldest commands go first.

use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};

use serde::{Deserialize, Serialize};

use crate::shell_marks::Ran;

/// The most commands kept.
pub const CAP: usize = 10_000;
/// The file is rewritten, cut to [`CAP`], only after this many more lines than that.
const SLACK: usize = 1_000;
/// The longest command kept, in characters.
const LONGEST: usize = 1_000;
/// The most of the file that is read at load: its end.
const READ_AT_MOST: u64 = 16 * 1024 * 1024;
const FILE: &str = "history.jsonl";
const LOCK: &str = "history.lock";
/// Writes queued for the writer thread; past it a line is kept in memory only.
const QUEUED_MOST: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub command: String,
    /// Where it ran.
    #[serde(default)]
    pub dir: String,
    /// Unix seconds; 0 when not known.
    #[serde(default)]
    pub at: u64,
    /// How it ended; `None` when not known.
    #[serde(default)]
    pub status: Option<i32>,
}

enum Job {
    Append(Entry),
    /// Reply when everything before it is written (a test only: closing the Terminal does not wait,
    /// so the last line or two still queued then are lost).
    Flush(std::sync::mpsc::Sender<()>),
}

#[derive(Default)]
pub struct History {
    /// Oldest first.
    entries: Vec<Entry>,
    writer: Option<SyncSender<Job>>,
}

/// Whether a command may be kept at all.
pub fn kept(command: &str, hidden: bool, private: bool) -> bool {
    !(private
        || hidden
        || command.trim().is_empty()
        || command.starts_with(' ')
        || command.chars().any(char::is_control)
        || command.chars().count() > LONGEST
        || crate::secrets::names_a_secret(command))
}

impl History {
    /// The kept commands from `dir` (the app's data folder), and the writer thread that appends to
    /// its file.
    pub fn load(dir: &Path) -> History {
        let entries = read_entries(&dir.join(FILE));
        let (send, receive) = sync_channel::<Job>(QUEUED_MOST);
        let disk = Disk { dir: dir.to_path_buf() };
        let mut file_lines = entries.len();
        let spawned = std::thread::Builder::new().name("terminal-history".into()).spawn(move || {
            let mut backoff = Backoff::default();
            while let Ok(job) = receive.recv() {
                match job {
                    Job::Append(entry) => {
                        if disk.append(&entry) {
                            file_lines += 1;
                        }
                        if backoff.due(file_lines) {
                            match disk.rewrite() {
                                Some(n) => file_lines = n,
                                None => backoff.failed(file_lines),
                            }
                        }
                    }
                    Job::Flush(reply) => {
                        let _ = reply.send(());
                    }
                }
            }
        });
        History { entries, writer: spawned.is_ok().then_some(send) }
    }

    /// A history that keeps nothing (a copy drawn for a Mind).
    pub fn none() -> History {
        History::default()
    }

    /// One command that ended, if it may be kept. Never waits for the disk.
    pub fn record(&mut self, ran: &Ran, at: u64, private: bool) -> bool {
        // Only a command that worked is kept: what failed, or did not say how it ended, is where a
        // mistyped password lives (a `sudo` that timed out, a word typed at the wrong prompt: 127 and
        // 126 included).
        let Some(writer) = &self.writer else { return false };
        if ran.status != Some(0) || !kept(&ran.command, ran.hidden, private) {
            return false;
        }
        let entry = Entry {
            command: ran.command.clone(),
            dir: ran.dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            at,
            status: ran.status,
        };
        if entry.dir.chars().any(char::is_control) {
            return false;
        }
        // A full queue costs the file this line, not the memory.
        let _ = writer.try_send(Job::Append(entry.clone()));
        self.entries.push(entry);
        if self.entries.len() >= CAP + SLACK {
            self.entries.drain(..self.entries.len() - CAP);
        }
        true
    }

    /// The kept commands, newest last, at most [`CAP`].
    pub fn entries(&self) -> &[Entry] {
        &self.entries[self.entries.len().saturating_sub(CAP)..]
    }

    /// Wait until what was recorded is on disk. For a test.
    #[cfg(test)]
    pub fn flush(&self) {
        let Some(writer) = &self.writer else { return };
        let (reply, done) = std::sync::mpsc::channel();
        if writer.send(Job::Flush(reply)).is_ok() {
            let _ = done.recv();
        }
    }
}

/// When a rewrite is due, and when to try again after one failed.
#[derive(Default)]
pub(crate) struct Backoff {
    not_before: usize,
}

impl Backoff {
    pub(crate) fn due(&self, file_lines: usize) -> bool {
        file_lines >= CAP + SLACK && file_lines >= self.not_before
    }

    /// A rewrite failed: the next try is [`SLACK`] lines on.
    pub(crate) fn failed(&mut self, file_lines: usize) {
        self.not_before = file_lines + SLACK;
    }
}

/// The file's side: used by the writer thread only (and by tests).
pub(crate) struct Disk {
    pub(crate) dir: PathBuf,
}

impl Disk {
    /// Append one line under the lock. The file is opened without following a link, and made 0600
    /// whatever it was; a line goes after a newline.
    pub(crate) fn append(&self, entry: &Entry) -> bool {
        let _ = std::fs::create_dir_all(&self.dir);
        let Ok(mut line) = serde_json::to_string(entry) else { return false };
        line.push('\n');
        let Some(_lock) = Lock::take(&self.dir) else { return false };
        let Some(mut f) = open_private(&self.dir.join(FILE), true) else { return false };
        // A line cut short by a full disk must not swallow the next one.
        let len = f.metadata().map_or(0, |m| m.len());
        let mut last = [b'\n'];
        if len > 0 && f.read_at(&mut last, len - 1).is_ok() && last[0] != b'\n' {
            line.insert(0, '\n');
        }
        f.write_all(line.as_bytes()).is_ok()
    }

    /// The file as what it holds now, cut to the cap: under the lock, read again first so a second
    /// window's lines are not lost, written to a unique file opened `O_EXCL` beside it, synced and
    /// renamed over. The lines it now has, or `None` if it did not happen.
    pub(crate) fn rewrite(&self) -> Option<usize> {
        let _ = std::fs::create_dir_all(&self.dir);
        let _lock = Lock::take(&self.dir)?;
        let mut all = read_entries(&self.dir.join(FILE));
        let tail = all.len().saturating_sub(CAP);
        all.drain(..tail);
        let mut text = String::new();
        for e in &all {
            if let Ok(line) = serde_json::to_string(e) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let aside = self.dir.join(format!("{FILE}.{}.{}.new", std::process::id(), nanos()));
        let written = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&aside)
            .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()));
        if written.is_ok() && std::fs::rename(&aside, self.dir.join(FILE)).is_ok() {
            Some(all.len())
        } else {
            let _ = std::fs::remove_file(&aside);
            None
        }
    }
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// The entries of the file's last [`READ_AT_MOST`] bytes. A line that is not an entry, or holds a
/// control character, is dropped; a file that is a link is not read.
pub(crate) fn read_entries(path: &Path) -> Vec<Entry> {
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path) else { return Vec::new() };
    let len = f.metadata().map_or(0, |m| m.len());
    let cut = len > READ_AT_MOST;
    if cut && f.seek(SeekFrom::Start(len - READ_AT_MOST)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if f.take(READ_AT_MOST).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    // Reading from the middle: the first line is a piece.
    text.lines()
        .skip(usize::from(cut))
        .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
        .filter(|e| !e.command.chars().any(char::is_control) && !e.dir.chars().any(char::is_control))
        .collect()
}

/// A file opened for appending (or truncated and written) without following a link, and made 0600
/// whatever its mode was.
fn open_private(path: &Path, append: bool) -> Option<std::fs::File> {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(append)
        .write(!append)
        .truncate(!append)
        .read(append)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600)).ok()?;
    Some(f)
}

/// `flock` on the folder's lock file, held while it is in scope: two Terminal windows are two
/// processes writing one file. Asked for without waiting, a few times; not had, the caller gives up.
struct Lock(std::fs::File);

impl Lock {
    fn take(dir: &Path) -> Option<Lock> {
        use std::os::fd::AsRawFd;
        let f = open_private(&dir.join(LOCK), true)?;
        for _ in 0..5 {
            // SAFETY: the descriptor is open for as long as `f`.
            if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Some(Lock(f));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: as above; closing the file would release it too.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
