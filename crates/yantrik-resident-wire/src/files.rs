//! The person's files as the trip looks at them: names only, never what is inside. Documents, Downloads, Desktop and
//! Pictures, three levels deep, no hidden ones, no links followed, at most [`MOST_FILES`]. This is the only reading of the
//! person's files for a trip; the shell calls it on the thread that answers, never the one that draws.

use std::path::{Path, PathBuf};
use yantrik_trip::File;

pub const MOST_FILES: usize = 5000;
/// The walk over the folders stops after this long, and says so.
pub const WALK_SECONDS: u64 = 2;
pub const DEPTH: usize = 3;
/// A note's text is read only this far: a trip looks no further than its first characters.
pub const NOTE_BYTES: u64 = 80 * 1024;

pub struct Walked {
    /// Each file's path (kept by the shell to open it, never sent) and what the trip is told of it.
    pub files: Vec<(PathBuf, File)>,
    /// There were more than [`MOST_FILES`]: the rest were not looked at.
    pub cut: bool,
    /// The walk took [`WALK_SECONDS`] and was stopped: the rest were not looked at.
    pub slow: bool,
}

pub fn walk(roots: &[PathBuf]) -> Walked {
    walk_within(roots, MOST_FILES, std::time::Duration::from_secs(WALK_SECONDS))
}

pub fn walk_most(roots: &[PathBuf], most: usize) -> Walked {
    walk_within(roots, most, std::time::Duration::from_secs(WALK_SECONDS))
}

/// The walk, for at most `most` files and at most `budget`: it is looked at before each folder is opened.
pub fn walk_within(roots: &[PathBuf], most: usize, budget: std::time::Duration) -> Walked {
    let began = std::time::Instant::now();
    let mut out = Walked { files: Vec::new(), cut: false, slow: false };
    for root in roots {
        // A root that is itself a link is not followed: where it leads is not the person's folder.
        if !std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_dir()) {
            continue;
        }
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if began.elapsed() >= budget {
                out.slow = true;
                return out;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                // A folder of a hundred thousand names is no reason to keep the person waiting.
                if began.elapsed() >= budget {
                    out.slow = true;
                    return out;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    if depth < DEPTH {
                        stack.push((entry.path(), depth + 1));
                    }
                } else if kind.is_file() {
                    if out.files.len() >= most {
                        out.cut = true;
                        return out;
                    }
                    let changed = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                    out.files.push((entry.path(), File { name, changed }));
                }
            }
        }
    }
    out
}

/// The first [`NOTE_BYTES`] of a note, as text (what is not text is lost, not guessed).
pub fn note_text(path: &Path) -> String {
    use std::io::Read;
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    let mut bytes = Vec::new();
    let _ = f.take(NOTE_BYTES).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}
