//! The mail sense's own state, in a file of its own (#1863).
//!
//! It holds three things and nothing else: the switch (`off`, `turning_on`, `on`, `turning_off`), the cleanup
//! (`pending`, `done`) and a **generation**, a number that goes up with every Off. One writer
//! (`control_mail_sense`'s change lock), no live copy that runs ahead of the disk: a change is read from the
//! file, written whole to a temporary file, flushed, renamed over it and the directory flushed, and only then
//! acted on. A write that fails changes nothing.
//!
//! **Reading never writes.** No file means off, nothing owed, generation 0 (there is nobody to carry over: the
//! switch has only been reachable since #1849 and no person has turned it on). Reading is strict: no file, a
//! file this code understands, or unreadable (cannot be opened, not this format, an unknown word, a missing or
//! null field, a field it does not know). The general settings never write this file.
//!
//! **A write reports the truth.** The directory is opened before anything is staged; if it cannot be, nothing
//! was written. If the flush of the directory fails after the rename the new state is on disk but not certain:
//! the file then reads as *unsure* (nothing is read from mail, nothing is removed) until a later flush succeeds.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::{Cleanup, Loaded, Store, Switch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub switch: Switch,
    pub cleanup: Cleanup,
    /// Goes up with every Off: a cleanup belongs to the Off that began it.
    pub generation: u64,
}

impl State {
    /// No file: off, nothing owed.
    pub const FRESH: State = State { switch: Switch::Off, cleanup: Cleanup::Done, generation: 0 };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    Absent,
    Valid(State),
    Unreadable,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    switch: String,
    cleanup: String,
    generation: u64,
}

fn word_of(c: Cleanup) -> &'static str {
    match c {
        Cleanup::Pending => "pending",
        Cleanup::Done => "done",
    }
}

fn cleanup_of(word: &str) -> Option<Cleanup> {
    match word {
        "pending" => Some(Cleanup::Pending),
        "done" => Some(Cleanup::Done),
        _ => None,
    }
}

fn switch_of(word: &str) -> Option<Switch> {
    match word {
        "off" => Some(Switch::Off),
        "turning_on" => Some(Switch::TurningOn),
        "on" => Some(Switch::On),
        "turning_off" => Some(Switch::TurningOff),
        _ => None,
    }
}

/// Read the state file. Absent only when there is no such file; anything else that is not whole is unreadable.
/// A pure read: nothing is written.
pub fn read(path: &Path) -> Read {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Absent,
        Err(_) => return Read::Unreadable,
    };
    let Ok(disk) = serde_json::from_slice::<Disk>(&bytes) else {
        return Read::Unreadable;
    };
    match (switch_of(&disk.switch), cleanup_of(&disk.cleanup)) {
        (Some(switch), Some(cleanup)) => Read::Valid(State { switch, cleanup, generation: disk.generation }),
        _ => Read::Unreadable,
    }
}

/// Why a write failed.
#[derive(Debug)]
pub enum WriteError {
    /// Nothing was written: the old file is whole.
    NotSaved(std::io::Error),
    /// The new state is on disk (renamed) but its directory could not be flushed: not certain.
    Uncertain(std::io::Error),
}

/// How the directory is opened and flushed: the real ones, or a test's that fail.
pub struct DirOps {
    pub open: Box<dyn Fn(&Path) -> std::io::Result<std::fs::File> + Send + Sync>,
    pub sync: Box<dyn Fn(&std::fs::File) -> std::io::Result<()> + Send + Sync>,
}

impl Default for DirOps {
    fn default() -> DirOps {
        DirOps { open: Box::new(|d| std::fs::File::open(d)), sync: Box::new(|f| f.sync_all()) }
    }
}

/// Write the state: the directory opened first; a temporary file in it, flushed; renamed over the file; the
/// directory flushed. `NotSaved` leaves the old file whole (the temporary one is removed); `Uncertain` means the
/// new file is in place and only its durability is in doubt.
pub fn write(path: &Path, state: &State, ops: &DirOps) -> Result<(), WriteError> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(WriteError::NotSaved)?;
    // Before anything is staged: a directory that cannot be opened means nothing is written.
    let dirf = (ops.open)(dir).map_err(WriteError::NotSaved)?;
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_vec(&Disk { switch: state.switch.word().into(), cleanup: word_of(state.cleanup).into(), generation: state.generation })
        .map_err(|e| WriteError::NotSaved(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    let staged = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&tmp);
        return Err(WriteError::NotSaved(e));
    }
    // The rename is only as durable as its directory.
    (ops.sync)(&dirf).map_err(WriteError::Uncertain)
}

/// The state file with its own memory of one thing: that a write is in place but its flush has not succeeded.
pub struct File {
    path: PathBuf,
    ops: DirOps,
    unsure: AtomicBool,
}

impl File {
    pub fn new(path: PathBuf) -> File {
        File::with_ops(path, DirOps::default())
    }

    pub fn with_ops(path: PathBuf, ops: DirOps) -> File {
        File { path, ops, unsure: AtomicBool::new(false) }
    }
}

impl Store for File {
    /// A pure read. While a write is unsure, a flush of the directory is tried first: until it succeeds the
    /// state is `Unsure` (nothing read, nothing removed).
    fn load(&self) -> Loaded {
        if self.unsure.load(Ordering::SeqCst) {
            let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
            let flushed = (self.ops.open)(dir).and_then(|f| (self.ops.sync)(&f));
            if flushed.is_err() {
                return Loaded::Unsure;
            }
            self.unsure.store(false, Ordering::SeqCst);
        }
        match read(&self.path) {
            Read::Valid(s) => Loaded::Valid(s),
            Read::Absent => Loaded::Valid(State::FRESH),
            Read::Unreadable => Loaded::Unreadable,
        }
    }

    fn save(&self, s: &State) -> Result<(), String> {
        match write(&self.path, s, &self.ops) {
            Ok(()) => {
                // Written and flushed: whatever was in doubt before is replaced by this.
                self.unsure.store(false, Ordering::SeqCst);
                Ok(())
            }
            Err(WriteError::NotSaved(_)) => Err("not saved".into()),
            Err(WriteError::Uncertain(_)) => {
                self.unsure.store(true, Ordering::SeqCst);
                Err("saved but not certain".into())
            }
        }
    }
}
