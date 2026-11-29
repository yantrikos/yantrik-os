//! What changed inside a door: each `work/` file against its `start/` copy, as numbered hunks
//! (#1448). This is the "what changed inside" record of the four: it is read here, never written.
//!
//! # Why the work copy is read by descriptor
//!
//! `work/` is the apps' own folder: whatever runs in the door can leave a link there. A link read
//! by the shell, which is outside the sandbox, would put a file from the person's desk into a
//! card or into a real file. So both copies are opened below the door's folder by
//! [`crate::beneath`], with no link on the way, the same as the person's own files are.
//!
//! # What a hunk is
//!
//! A run of changed lines in line-based unified diff order, with no context lines (so two changes
//! with one unchanged line between them are two hunks, each of which can be taken alone). A line
//! keeps its own line ending, so "last line with a newline" and "last line without" differ.
//! The id names the file, the position and a hash of the hunk's own text: if the work copy changes
//! so the hunk is not the same any more, the old id no longer matches anything and is refused.

use crate::beneath::Base;
use crate::freeze::{Door, MAX_FILE_BYTES};
use serde::Serialize;
use sha2::{Digest, Sha256};
use similar::{capture_diff_slices, Algorithm, DiffOp};
use std::io::Read;
use std::path::Path;

/// The sentence for a file that is not text.
pub const NOT_TEXT: &str = "not a text file, cannot be split into changes";

/// One change: lines of the start copy replaced by lines of the work copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hunk {
    /// `<file>#<index>#<hash>`: see [`hunk_id`].
    pub id: String,
    pub file: String,
    pub index: usize,
    /// Where it starts in the start copy, counting from 0.
    pub old_at: usize,
    /// The lines taken out, each with its line ending.
    pub old_lines: Vec<String>,
    /// The lines put in, each with its line ending.
    pub new_lines: Vec<String>,
}

impl Hunk {
    /// The first and last line it covers in the start copy, counting from 1; `None` for a pure
    /// insertion, which covers none.
    pub fn old_range(&self) -> Option<(usize, usize)> {
        (!self.old_lines.is_empty()).then(|| (self.old_at + 1, self.old_at + self.old_lines.len()))
    }

    /// The sentence the card says about where it lands.
    pub fn where_it_lands(&self) -> String {
        let f = &self.file;
        match self.old_range() {
            Some((a, b)) if self.new_lines.is_empty() => {
                format!("This removes lines {a}-{b} of {f}")
            }
            Some((a, b)) => format!("This replaces lines {a}-{b} of {f}"),
            None => format!("This adds lines after line {} of {f}", self.old_at),
        }
    }
}

/// What one file of the door has to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileChanges {
    pub file: String,
    /// The hunks, or why the file cannot be split into any.
    pub hunks: Result<Vec<Hunk>, String>,
}

/// The stable id of a hunk: its file, its place and a hash of its own text (lengths included, so
/// moving a line from one side to the other changes it).
pub fn hunk_id(file: &str, index: usize, old_at: usize, old: &[String], new: &[String]) -> String {
    let mut h = Sha256::new();
    h.update(file.as_bytes());
    h.update([0]);
    h.update(old_at.to_le_bytes());
    for side in [old, new] {
        h.update(side.len().to_le_bytes());
        for line in side {
            h.update(line.len().to_le_bytes());
            h.update(line.as_bytes());
        }
    }
    let hex: String = h
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{file}#{index}#{hex}")
}

/// Lines with their endings kept.
pub fn lines_of(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(String::from).collect()
}

/// The hunks between two texts.
pub fn hunks_between(file: &str, start: &str, work: &str) -> Vec<Hunk> {
    let (old, new) = (lines_of(start), lines_of(work));
    let (a, b): (Vec<&str>, Vec<&str>) = (
        old.iter().map(String::as_str).collect(),
        new.iter().map(String::as_str).collect(),
    );
    let mut groups: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
    let mut last_was_change = false;
    for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
        if matches!(op, DiffOp::Equal { .. }) {
            last_was_change = false;
            continue;
        }
        let (o, n) = (op.old_range(), op.new_range());
        match groups.last_mut() {
            // A delete followed by an insert is one change.
            Some((go, gn)) if last_was_change => {
                go.end = o.end;
                gn.end = n.end;
            }
            _ => groups.push((o, n)),
        }
        last_was_change = true;
    }
    groups
        .into_iter()
        .enumerate()
        .map(|(index, (o, n))| {
            let (old_lines, new_lines) = (old[o.clone()].to_vec(), new[n].to_vec());
            Hunk {
                id: hunk_id(file, index, o.start, &old_lines, &new_lines),
                file: file.to_string(),
                index,
                old_at: o.start,
                old_lines,
                new_lines,
            }
        })
        .collect()
}

/// Read a file of the door whole, below `dir`, with no link on the way, as text.
pub fn read_text(dir: &Path, name: &str) -> Result<String, String> {
    let bytes = read_bytes(dir, name)?;
    String::from_utf8(bytes).map_err(|_| NOT_TEXT.to_string())
}

/// The bytes of `dir/name`, opened by descriptor with no link, refused over the door's size limit.
pub fn read_bytes(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let base = Base::open(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = base
        .open_file(Path::new(name))
        .map_err(|e| format!("{name}: {e} (a link or a missing file in the door)"))?;
    let meta = file.metadata().map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is not a plain file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name}: {e}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "{name} is over the {MAX_FILE_BYTES} bytes a door takes"
        ));
    }
    Ok(bytes)
}

/// The changes of every file of the door, in the manifest's order. Read only.
pub fn changes(door: &Door) -> Vec<FileChanges> {
    door.manifest
        .files
        .iter()
        .map(|entry| FileChanges {
            file: entry.name.clone(),
            hunks: changes_of_file(door, &entry.name),
        })
        .collect()
}

/// The hunks of one file of the door, or why there are none to give.
pub fn changes_of_file(door: &Door, name: &str) -> Result<Vec<Hunk>, String> {
    let start = read_text(&door.start_dir(), name)?;
    let work = read_text(&door.work_dir(), name)?;
    Ok(hunks_between(name, &start, &work))
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
