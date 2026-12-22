//! The mail sense's own state, in a file of its own (#1863, round 3).
//!
//! It holds three things and nothing else: the switch (`off`, `turning_on`, `on`, `turning_off`), the cleanup
//! (`pending`, `done`) and a **generation**, a number that goes up with every Off. One writer
//! (`control_mail_sense`'s change lock), no live copy that runs ahead of the disk: a change is read from the
//! file, written whole to a temporary file, flushed, renamed over it and the directory flushed, and only then
//! acted on. A write that fails changes nothing.
//!
//! Reading is strict: no file, a file this code understands, or unreadable (cannot be opened, not this format,
//! an unknown word, a missing or null field, a field it does not know). The general settings never write this
//! file, so an unrelated save cannot clear it.
//!
//! Migration, once, when there is no file: the two legacy keys of the settings (`mail_sense`,
//! `mail_sense_cleanup`) are read only if the settings could be read and each key is absent or a word this code
//! knows (an explicit `null` is not "absent"). After the file exists they are never read again and are left in
//! the settings untouched.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Cleanup, Loaded, Switch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub switch: Switch,
    pub cleanup: Cleanup,
    /// Goes up with every Off: a cleanup belongs to the Off that began it.
    pub generation: u64,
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

/// Write the state: a temporary file in the same directory, flushed; renamed over the file; the directory
/// flushed. Err leaves the old file whole (the temporary one is removed).
pub fn write(path: &Path, state: &State) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_vec(&Disk { switch: state.switch.word().into(), cleanup: word_of(state.cleanup).into(), generation: state.generation })
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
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
        return Err(e);
    }
    // The rename is only as durable as its directory.
    std::fs::File::open(dir)?.sync_all()
}

/// What the legacy keys of the settings say, as a first state. `text`: the settings file's text (`Ok(None)`: no
/// file; `Err`: it is there and could not be read). `Err` here: the state cannot be made, so nothing is written
/// and nothing is deleted.
pub fn migrate(text: Result<Option<String>, ()>) -> Result<State, ()> {
    let text = text?;
    let (mut switch, mut cleanup) = (None, None);
    if let Some(text) = text {
        let doc: serde_yaml::Value = serde_yaml::from_str(&text).map_err(|_| ())?;
        let map = match &doc {
            serde_yaml::Value::Mapping(m) => Some(m),
            // An empty file has no keys.
            serde_yaml::Value::Null => None,
            _ => return Err(()),
        };
        if let Some(map) = map {
            // A key that is there must be a string this code knows: an explicit `null` is not "absent".
            if let Some(v) = map.get("mail_sense") {
                let w = v.as_str().ok_or(())?;
                switch = Some(if w.is_empty() { Switch::Off } else { switch_of(w).ok_or(())? });
            }
            if let Some(v) = map.get("mail_sense_cleanup") {
                cleanup = Some(cleanup_of(v.as_str().ok_or(())?).ok_or(())?);
            }
        }
    }
    let switch = switch.unwrap_or(Switch::Off);
    Ok(match (switch, cleanup) {
        // The sweep a machine from before this change owes, once.
        (_, Some(Cleanup::Pending)) | (Switch::Off, None) => State { switch, cleanup: Cleanup::Pending, generation: 1 },
        (_, Some(Cleanup::Done)) | (_, None) => State { switch, cleanup: Cleanup::Done, generation: 0 },
    })
}

/// The state: the file if there is one; if there is none, made once from the legacy settings (`settings`: its
/// text, read only now) and written. A file that cannot be read is never replaced by a migration, and a
/// migration that cannot be written leaves nothing known: `Unreadable`, and nothing is deleted.
pub fn load(path: &Path, settings: impl FnOnce() -> Result<Option<String>, ()>) -> Loaded {
    match read(path) {
        Read::Valid(s) => Loaded::Valid(s),
        Read::Unreadable => Loaded::Unreadable,
        Read::Absent => match migrate(settings()) {
            Ok(s) if write(path, &s).is_ok() => Loaded::Valid(s),
            _ => Loaded::Unreadable,
        },
    }
}
