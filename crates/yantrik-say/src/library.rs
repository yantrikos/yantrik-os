//! The two lists the shell reads for the direct lane, as pure as they can be: the Notes library from
//! its own files, and the calendar from the rows the service gives.
//!
//! Each is **whole or `None`**: a library with one unreadable note, or a calendar with one row that
//! cannot be placed, is not the library or the calendar (#1931).

use std::path::{Path, PathBuf};

use crate::{Event, NaiveDate, NaiveDateTime, NaiveTime};

/// More than this and the list is not read in an instant: not whole.
pub const MAX_NOTES: usize = 2000;
const MAX_DEPTH: usize = 3;
const MAX_BYTES: u64 = 512 * 1024;

/// One note of the library.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteFile {
    pub title: String,
    pub path: PathBuf,
}

impl NoteFile {
    pub fn text(&self) -> Option<String> {
        std::fs::read_to_string(&self.path).ok()
    }
}

/// What Notes lists a note by: its first `# ` heading, else "Untitled" (`apps/notes` `NoteText::title`).
pub fn title_of(text: &str) -> String {
    text.lines()
        .find_map(|l| l.strip_prefix("# "))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Untitled")
        .trim()
        .chars()
        .take(160)
        .collect()
}

/// Every note under `dir`, from the library's own files, Trash left out (it is a dot folder, as are
/// recovery files). Links are not followed. `None` if anything could not be read.
pub fn library(dir: &Path) -> Option<Vec<NoteFile>> {
    let mut out = Vec::new();
    walk(dir, 0, &mut out)?;
    Some(out)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<NoteFile>) -> Option<()> {
    // A folder that is not there is an empty list (a new account has no notes yet, and a folder that went while it was being read
    // is gone); any other trouble is not knowing.
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type().ok()?;
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, depth + 1, out)?;
            }
        } else if kind.is_file() && name.ends_with(".md") {
            if out.len() >= MAX_NOTES || entry.metadata().ok()?.len() > MAX_BYTES {
                return None;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            out.push(NoteFile { title: title_of(&text), path });
        }
    }
    Some(())
}

/// One event as the calendar service gives it.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub recurrence: Option<String>,
    pub attendees: usize,
    /// It came from, or is kept on, a remote calendar.
    pub remote: bool,
}

/// The rows as events. `to_local` places a time that carries an offset in the machine's zone, or
/// says it cannot. One row that cannot be placed, has no id, or shares an id: `None`.
pub fn events_from(rows: &[Row], to_local: &dyn Fn(&str) -> Option<NaiveDateTime>) -> Option<Vec<Event>> {
    let mut out: Vec<Event> = Vec::with_capacity(rows.len());
    for r in rows {
        if r.id.is_empty() || out.iter().any(|e| e.id == r.id) {
            return None;
        }
        let at = place(&r.start, to_local)?;
        // How long it lasts is read as well as when it starts: an end that cannot be read, or lies before the start, is
        // not guessed (the calendar is not whole then).
        let to = place(&r.end, to_local).filter(|to| *to >= at)?;
        let (until, end) = if r.all_day {
            // The last day is the end's own, as Calendar draws it and the sync stores it.
            (to.date(), None)
        } else {
            // Ending at midnight is ending the day before: it is not on the next day.
            let until = if to > at && to.time() == NaiveTime::MIN { to.date().pred_opt()? } else { to.date() };
            (until, Some(to))
        };
        out.push(Event {
            id: r.id.clone(),
            title: r.title.clone(),
            date: at.date(),
            time: (!r.all_day).then(|| at.time()),
            until,
            end,
            shared_or_repeats: r.recurrence.is_some() || r.attendees > 0 || r.remote,
        });
    }
    Some(out)
}

fn place(s: &str, to_local: &dyn Fn(&str) -> Option<NaiveDateTime>) -> Option<NaiveDateTime> {
    if let Ok(n) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Some(n);
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_time(NaiveTime::MIN));
    }
    to_local(s)
}

#[cfg(test)]
mod tests {
    include!("library_tests.rs");
}

/// The folders at the top of `home`: real folders (not links), not hidden. Whole or `None`. A home that is not there has none.
pub fn folders_in(home: &Path) -> Option<Vec<String>> {
    let entries = match std::fs::read_dir(home) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.starts_with('.') && entry.file_type().ok()?.is_dir() {
            names.push(name);
        }
    }
    names.sort();
    Some(names)
}
