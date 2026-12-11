//! What you ran before, kept by the Terminal (#1661): the command, the folder, the time and how it
//! ended. On this machine only, in the app's own data folder, mode 0600, at most [`CAP`] commands,
//! seeded once from `~/.bash_history`. Nothing here is ever sent, or shown to a Mind (`describe`
//! does not read it, and no action returns it).
//!
//! What is not kept ([`kept`]): a command typed with a leading space (bash's own convention for
//! "do not remember this"), a line typed at a password prompt, anything in Private mode, a command
//! that spans lines (its text is the screen's, prompts and all), and one that names a secret by the
//! OS's own rules: a protected file name or place (`home_paths::title_names_a_secret`, which hides
//! window titles from a Mind) or a word shaped like a token (`mind_desk::word_is_secret`, which
//! hides labels from the chrome). No list of secrets is written here.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::shell_marks::Ran;

/// The most commands kept.
pub const CAP: usize = 10_000;
/// The file is rewritten, cut to [`CAP`], only after this many more lines than that.
const SLACK: usize = 1_000;
/// The longest command kept, in characters.
const LONGEST: usize = 1_000;
const FILE: &str = "history.jsonl";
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
        || command.contains('\n')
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

/// An argument right after `-p`, `--password`, `--token`, `--secret` or `--api-key`, attached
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
        ["--password", "--token", "--secret", "--api-key"].iter().any(|flag| {
            w == flag && next.is_some() || w.strip_prefix(flag).is_some_and(|rest| rest.starts_with('=') && rest.len() > 1)
        })
    })
}

impl History {
    /// The kept commands from `dir` (the app's data folder). A first run reads `seed` (bash's own
    /// history file) once, under the same rules.
    pub fn load(dir: &Path, seed: Option<&Path>) -> History {
        let mut h = History { dir: Some(dir.to_path_buf()), ..History::default() };
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
        for line in text.lines() {
            h.lines += 1;
            if let Ok(e) = serde_json::from_str::<Entry>(line) {
                h.entries.push(e);
            }
        }
        if let Some(seed) = seed.filter(|_| !dir.join(SEEDED).exists()) {
            h.seed(seed);
            let _ = std::fs::create_dir_all(dir);
            let _ = write_private(&dir.join(SEEDED), b"");
        }
        h
    }

    /// A history that keeps nothing (no data folder, or a copy drawn for a Mind).
    pub fn none() -> History {
        History::default()
    }

    fn seed(&mut self, file: &Path) {
        let Ok(text) = std::fs::read_to_string(file) else { return };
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
        // The seed is older than what is already kept.
        let tail = seeded.len().saturating_sub(CAP);
        seeded.drain(..tail);
        seeded.append(&mut self.entries);
        self.entries = seeded;
        self.rewrite();
    }

    /// One command that ended, if it may be kept.
    pub fn record(&mut self, ran: &Ran, at: u64, private: bool) -> bool {
        if self.dir.is_none() || !kept(&ran.command, ran.hidden, private) {
            return false;
        }
        let entry = Entry {
            command: ran.command.clone(),
            dir: ran.dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            at,
            status: ran.status,
        };
        self.append(&entry);
        self.entries.push(entry);
        self.lines += 1;
        if self.lines >= CAP + SLACK {
            self.rewrite();
        }
        true
    }

    /// The kept commands, newest last, at most [`CAP`].
    pub fn entries(&self) -> &[Entry] {
        &self.entries[self.entries.len().saturating_sub(CAP)..]
    }

    fn append(&self, entry: &Entry) {
        let Some(dir) = &self.dir else { return };
        let _ = std::fs::create_dir_all(dir);
        let Ok(mut line) = serde_json::to_string(entry) else { return };
        line.push('\n');
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(dir.join(FILE)) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    /// The file as the kept commands: cut to the cap, written aside and renamed over.
    fn rewrite(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let tail = self.entries.len().saturating_sub(CAP);
        self.entries.drain(..tail);
        let mut text = String::new();
        for e in &self.entries {
            if let Ok(line) = serde_json::to_string(e) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let _ = std::fs::create_dir_all(&dir);
        let aside = dir.join(format!("{FILE}.new"));
        if write_private(&aside, text.as_bytes()).is_ok() && std::fs::rename(&aside, dir.join(FILE)).is_ok() {
            self.lines = self.entries.len();
        }
    }
}

/// A file made 0600 from the first byte, not narrowed afterwards.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(bytes)
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
