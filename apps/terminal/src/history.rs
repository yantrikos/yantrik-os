//! What you ran before, kept by the Terminal (#1661): the command, the folder, the time and how it
//! ended. On this machine only, in the app's own data folder, mode 0600, at most [`CAP`] commands,
//! seeded once from `~/.bash_history`. Nothing here is ever sent, or shown to a Mind (`describe`
//! does not read it, and no action returns it).
//!
//! What is not kept ([`kept`], and [`History::record`]): a command that did not end with status 0
//! (failed, not found, or not known to have ended: a mistyped password lives there), a command typed
//! with a leading space (bash's own convention for "do not remember this"), a line typed at a
//! password prompt, anything in Private mode, a command with a control character in it (several
//! lines, an escape), and one that names a secret. Secrets are judged by the OS's own rules, a
//! protected file name or place (`home_paths::title_names_a_secret`, which hides window titles from
//! a Mind) and a word shaped like a token (`mind_desk::word_is_secret`), and by structure that needs
//! no list of names: credentials in a URL or `-u x:y`, a header that names a credential, a password
//! on standard input, a word naming a secret with a value after it, a key's first line, a variable
//! named like a secret, and a value given to `-p` (other than a port) or `--password` and the like.
//!
//! The file: `history.jsonl` in the data folder, opened without following a link, made 0600 whenever
//! it is opened, appended and rewritten under an `flock` (two windows are two processes), the
//! rewrite re-reading what the other wrote, written to a unique `O_EXCL` file and renamed; at most the
//! last 16 MB of it is read, and the oldest commands go first.

use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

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
const SEEDED: &str = "history.seeded";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub command: String,
    /// Where it ran; empty for a command seeded from bash's own file.
    #[serde(default)]
    pub dir: String,
    /// Unix seconds; 0 when not known.
    #[serde(default)]
    pub at: u64,
    /// How it ended; `None` when not known.
    #[serde(default)]
    pub status: Option<i32>,
}

#[derive(Default)]
pub struct History {
    dir: Option<PathBuf>,
    /// Oldest first.
    entries: Vec<Entry>,
    /// Lines in the file, to know when it is due a rewrite.
    lines: usize,
}

/// Whether a command may be kept at all.
pub fn kept(command: &str, hidden: bool, private: bool) -> bool {
    !(private
        || hidden
        || command.trim().is_empty()
        || command.starts_with(' ')
        || command.chars().any(char::is_control)
        || command.chars().count() > LONGEST
        || names_a_secret(command))
}

/// Whether a command line names a secret: by the OS's own judgements, and by two rules about the
/// short secrets those cannot see: a variable named like one is assigned, or a password-like flag
/// is given a value.
pub fn names_a_secret(command: &str) -> bool {
    let bare = |w: &str| w.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | ',' | ';')).to_string();
    let words: Vec<String> = command.split_whitespace().map(bare).collect();
    yantrik_ipc_contracts::home_paths::title_names_a_secret(command)
        || words.iter().any(|w| {
            yantrik_ipc_contracts::mind_desk::word_is_secret(w)
                || w.split_once('=').is_some_and(|(_, v)| yantrik_ipc_contracts::mind_desk::word_is_secret(&bare(v)))
        })
        || assigns_a_secret_variable(&words)
        || gives_a_secret_flag_a_value(&words)
        || carries_a_secret_by_shape(command, &words)
}

/// Shapes a secret takes that no name list sees, each cheap and safe to over-read (a command lost
/// from the history costs a suggestion; a secret kept costs far more):
/// - credentials in a URL or as `-u user:pass` (`scheme://user:pass@host`, `user:pass@host`);
/// - a secret prefix or a long run inside any piece of a word split on `@ : / = ,`
///   (`https://ghp_…@github.com`);
/// - a header whose name holds `auth`, `token`, `key`, `secret`, `cookie` or `pass`;
/// - a password on standard input: `sudo -S` after a pipe, or a here-string `<<<`;
/// - a word holding `secret`, `password`, `passwd` or `token` with a value after it
///   (`aws configure set aws_secret_access_key abc`);
/// - the start of a private key.
fn carries_a_secret_by_shape(command: &str, words: &[String]) -> bool {
    let lower = command.to_ascii_lowercase();
    if command.contains("-----BEGIN") || command.contains("<<<") {
        return true;
    }
    if words.iter().any(|w| w == "sudo") && words.iter().any(|w| w == "-S") && command.contains('|') {
        return true;
    }
    let header = words.iter().any(|w| w == "-H" || w.starts_with("--header") || (w.starts_with("-H") && w.len() > 2 && !w.starts_with("--")));
    if header && ["auth", "token", "key", "secret", "cookie", "pass"].iter().any(|n| lower.contains(n)) {
        return true;
    }
    let pieces = |w: &str| w.split(['@', ':', '/', '=', ',']).map(str::to_string).collect::<Vec<_>>();
    for (i, w) in words.iter().enumerate() {
        if let Some((userinfo, _)) = w.rsplit_once('@') {
            let userinfo = userinfo.rsplit("://").next().unwrap_or(userinfo);
            if userinfo.contains(':') && !userinfo.contains('/') {
                return true;
            }
        }
        if (w == "-u" || w == "--user") && words.get(i + 1).is_some_and(|v| v.contains(':')) {
            return true;
        }
        if (w.starts_with("--user=") || w.starts_with("-u")) && w.len() > 2 && w.contains(':') && !w.contains("://") {
            return true;
        }
        if pieces(w).iter().any(|p| yantrik_ipc_contracts::mind_desk::word_is_secret(p)) {
            return true;
        }
        let wl = w.to_ascii_lowercase();
        if ["secret", "password", "passwd", "token"].iter().any(|n| wl.contains(n)) && i + 1 < words.len() {
            return true;
        }
    }
    false
}

/// `NAME=value` where the name holds `PASS`, `PW`, `SECRET`, `TOKEN` or `KEY`, in any case
/// (`export PW=abc`, `DB_PASSWORD=x make`). `PATH=` is not one.
fn assigns_a_secret_variable(words: &[String]) -> bool {
    words.iter().any(|w| {
        let Some((name, _)) = w.split_once('=') else { return false };
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let upper = name.to_ascii_uppercase();
        plain && ["PASS", "PW", "SECRET", "TOKEN", "KEY"].iter().any(|n| upper.contains(n))
    })
}

/// An argument right after `-p`, `--password` (and `--passwd`, `--pass`, `--passphrase`), `--token`,
/// `--secret` or `--api-key`, or `redis-cli -a` and `unzip -P`, attached
/// (`-phunter2`, `--token=x`) or separate (`-p hunter2`). A `-p` followed by a number of five
/// digits or fewer is a port (`ssh -p 2222 host`).
fn gives_a_secret_flag_a_value(words: &[String]) -> bool {
    let port = |v: &str| !v.is_empty() && v.len() <= 5 && v.chars().all(|c| c.is_ascii_digit());
    words.iter().enumerate().any(|(i, w)| {
        let next = words.get(i + 1).map(String::as_str);
        if w == "-p" {
            return next.is_some_and(|v| !port(v));
        }
        if let Some(v) = w.strip_prefix("-p").filter(|v| !v.is_empty() && !w.starts_with("--")) {
            return !port(v);
        }
        let first = words.first().map(String::as_str).unwrap_or("");
        // Tools that take their password as a bare flag.
        if (first == "redis-cli" && w == "-a") || (matches!(first, "unzip" | "zip" | "7z") && w == "-P") {
            return next.is_some();
        }
        ["--password", "--passwd", "--pass", "--passphrase", "--token", "--secret", "--api-key", "--apikey"].iter().any(|flag| {
            w == flag && next.is_some() || w.strip_prefix(flag).is_some_and(|rest| rest.starts_with('=') && rest.len() > 1)
        })
    })
}

impl History {
    /// The kept commands from `dir` (the app's data folder). A first run reads `seed` (bash's own
    /// history file) once, under the same rules.
    pub fn load(dir: &Path, seed: Option<&Path>) -> History {
        let mut h = History { dir: Some(dir.to_path_buf()), ..History::default() };
        h.entries = read_entries(&dir.join(FILE));
        h.lines = h.entries.len();
        if let Some(seed) = seed.filter(|_| !dir.join(SEEDED).exists()) {
            let older = seeded_from(seed);
            let _ = std::fs::create_dir_all(dir);
            h.rewrite(older);
            let _ = write_private(&dir.join(SEEDED), b"");
        }
        h
    }

    /// A history that keeps nothing (no data folder, or a copy drawn for a Mind).
    pub fn none() -> History {
        History::default()
    }

    /// One command that ended, if it may be kept.
    pub fn record(&mut self, ran: &Ran, at: u64, private: bool) -> bool {
        // Only a command that worked is kept: what failed, or did not say how it ended, is where a
        // mistyped password lives (a `sudo` that timed out, a word typed at the wrong prompt: 127 and
        // 126 included).
        if self.dir.is_none() || ran.status != Some(0) || !kept(&ran.command, ran.hidden, private) {
            return false;
        }
        let entry = Entry {
            command: ran.command.clone(),
            dir: ran.dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            at,
            status: ran.status,
        };
        if entry.dir.chars().any(char::is_control) || !self.append(&entry) {
            return false;
        }
        self.entries.push(entry);
        self.lines += 1;
        if self.lines >= CAP + SLACK {
            self.rewrite(Vec::new());
        }
        true
    }

    /// The kept commands, newest last, at most [`CAP`].
    pub fn entries(&self) -> &[Entry] {
        &self.entries[self.entries.len().saturating_sub(CAP)..]
    }

    /// Append one line under the lock. The file is opened without following a link, and made 0600
    /// whatever it was.
    fn append(&self, entry: &Entry) -> bool {
        let Some(dir) = &self.dir else { return false };
        let _ = std::fs::create_dir_all(dir);
        let Ok(mut line) = serde_json::to_string(entry) else { return false };
        line.push('\n');
        let Some(_lock) = Lock::take(dir) else { return false };
        let Some(mut f) = open_private(&dir.join(FILE), true) else { return false };
        f.write_all(line.as_bytes()).is_ok()
    }

    /// The file as `older` followed by what it holds now, cut to the cap. Under the lock, and read
    /// again first, so a second Terminal's lines are not lost; written to a unique file opened
    /// `O_EXCL` beside it and renamed over.
    pub(crate) fn rewrite(&mut self, older: Vec<Entry>) {
        let Some(dir) = self.dir.clone() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let Some(_lock) = Lock::take(&dir) else { return };
        let mut all = older;
        all.extend(read_entries(&dir.join(FILE)));
        let tail = all.len().saturating_sub(CAP);
        all.drain(..tail);
        let mut text = String::new();
        for e in &all {
            if let Ok(line) = serde_json::to_string(e) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let aside = dir.join(format!("{FILE}.{}.{}.new", std::process::id(), nanos()));
        let written = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&aside)
            .and_then(|mut f| f.write_all(text.as_bytes()));
        if written.is_ok() && std::fs::rename(&aside, dir.join(FILE)).is_ok() {
            self.lines = all.len();
            self.entries = all;
        } else {
            let _ = std::fs::remove_file(&aside);
        }
    }
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// The commands of bash's own file under the same rules, oldest first, at most [`CAP`].
fn seeded_from(file: &Path) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    let mut at = 0;
    let mut seeded = Vec::new();
    for line in text.lines() {
        // `HISTTIMEFORMAT` writes `#<unix time>` before each command.
        if let Some(t) = line.strip_prefix('#').and_then(|t| t.parse::<u64>().ok()) {
            at = t;
        } else if kept(line, false, false) {
            seeded.push(Entry { command: line.to_string(), dir: String::new(), at, status: None });
        }
    }
    let tail = seeded.len().saturating_sub(CAP);
    seeded.drain(..tail);
    seeded
}

/// The entries of the file's last [`READ_AT_MOST`] bytes. A line that is not an entry, or holds a
/// control character, is dropped; a file that is a link is not read.
fn read_entries(path: &Path) -> Vec<Entry> {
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
    let lines = text.lines().skip(usize::from(cut));
    lines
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
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600)).ok()?;
    Some(f)
}

/// A file made 0600 from the first byte, not narrowed afterwards.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    open_private(path, false).ok_or_else(|| std::io::Error::other("not opened"))?.write_all(bytes)
}

/// `flock` on the folder's lock file, held while it is in scope: two Terminal windows are two
/// processes writing one file.
struct Lock(std::fs::File);

impl Lock {
    fn take(dir: &Path) -> Option<Lock> {
        use std::os::fd::AsRawFd;
        let f = open_private(&dir.join(LOCK), true)?;
        // SAFETY: the descriptor is open for as long as `f`.
        (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } == 0).then_some(Lock(f))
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
