//! Path rows: the entries of a folder that begin with the cursor's word.
//!
//! A folder may be on a dead network mount, and typing must never wait for one or send anything out
//! of the machine. So the listing runs on a thread of its own with a deadline, and rows that come
//! late are dropped; a folder on a network or FUSE file system (`statfs`) is not listed at all, and
//! `statfs` is asked on that thread too; at most [`LOOK_AT_MOST`] entries are read; the kind of an
//! entry is `DirEntry::file_type` (the directory's own record), not a `stat`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::{Kind, Row, Specs, ROWS};

/// The most entries of a folder looked at.
const LOOK_AT_MOST: usize = 500;
/// Listings still running (a hung one never ends): past this, no more are started.
#[cfg(not(test))]
const IN_FLIGHT_MOST: usize = 2;
#[cfg(test)]
const IN_FLIGHT_MOST: usize = 64;
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Whether the word is one a path may complete: it looks like a path, or it is an argument of a
/// command that is not offering its own subcommands or flags there.
pub fn wants_a_path(words: &[&str], word: &str, specs: &Specs) -> bool {
    if words.is_empty() || word.starts_with('-') {
        return false;
    }
    let pathy = word.contains('/') || word.starts_with('~') || word.starts_with('.');
    pathy || !specs.knows_subcommands(words, word)
}

/// Rows for `word`, each the whole line with the word completed. Directories end in `/`. None when
/// the listing is not back in `deadline`, or the folder is on a network file system.
pub fn rows(before: &str, word: &str, dir: &Path, home: Option<&Path>, folders_only: bool, deadline: Duration) -> Vec<Row> {
    let plain = word.replace("\\ ", " ");
    let (folder_part, name_part) = match plain.rfind('/') {
        Some(at) => (plain[..=at].to_string(), plain[at + 1..].to_string()),
        None => (String::new(), plain.clone()),
    };
    let base: PathBuf = match folder_part.as_str() {
        "" => dir.to_path_buf(),
        p if p.starts_with("~/") => match home {
            Some(h) => h.join(&p[2..]),
            None => return Vec::new(),
        },
        p if p.starts_with('/') => PathBuf::from(p),
        p => dir.join(p),
    };
    let before = before.to_string();
    let found = within(deadline, move || list(&base, &name_part, folders_only, &|p| f_type(p)));
    found
        .into_iter()
        .map(|(is_dir, name)| {
            let shown = format!("{name}{}", if is_dir { "/" } else { "" });
            let escaped = format!("{folder_part}{shown}").replace(' ', "\\ ");
            Row { label: shown, line: format!("{before}{escaped}"), kind: Kind::File, note: if is_dir { "folder".into() } else { "file".into() } }
        })
        .collect()
}

/// `work` on a thread of its own, its answer if it comes back in `deadline`, nothing if not.
pub(super) fn within<T: Send + Default + 'static>(deadline: Duration, work: impl FnOnce() -> T + Send + 'static) -> T {
    if IN_FLIGHT.fetch_add(1, Ordering::AcqRel) >= IN_FLIGHT_MOST {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        return T::default();
    }
    let (send, receive) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("terminal-paths".into()).spawn(move || {
        let _ = send.send(work());
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    });
    if spawned.is_err() {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        return T::default();
    }
    receive.recv_timeout(deadline).unwrap_or_default()
}

/// The entries of `base` that begin with `name_part`, directories first, at most [`ROWS`]. `kind` is
/// the file system's type number for a path.
pub(super) fn list(base: &Path, name_part: &str, folders_only: bool, kind: &dyn Fn(&Path) -> Option<i64>) -> Vec<(bool, String)> {
    // Unknown is as bad as a network: not listed.
    if kind(base).is_none_or(is_network_type) {
        return Vec::new();
    }
    let dots = name_part.starts_with('.');
    let Ok(read) = std::fs::read_dir(base) else { return Vec::new() };
    let mut found: Vec<(bool, String)> = read
        .filter_map(Result::ok)
        .take(LOOK_AT_MOST)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with(name_part) && (dots || !name.starts_with('.'))) || name.chars().any(char::is_control) {
                return None;
            }
            let t = e.file_type().ok()?;
            // A link is followed only when it is on a file system that may be asked.
            let is_dir = t.is_dir() || (t.is_symlink() && std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()));
            ((is_dir || name != name_part) && (is_dir || !folders_only)).then_some((is_dir, name))
        })
        .collect();
    found.sort_by(|(ad, an), (bd, bn)| bd.cmp(ad).then(an.to_lowercase().cmp(&bn.to_lowercase())));
    found.truncate(ROWS);
    found
}

/// The type number `statfs` gives for the file system `path` is on.
pub(super) fn f_type(path: &Path) -> Option<i64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a NUL-ended path and `s` a live `statfs`.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        (libc::statfs(c.as_ptr(), &mut s) == 0).then_some(s.f_type as i64)
    }
}

/// Whether a file system type is one that is reached over a network or by a program (FUSE, which is
/// sshfs and its kin), or mounts on demand (autofs): nfs, smb, cifs, ceph, afs, coda, 9p, fuse, autofs.
pub(super) fn is_network_type(f_type: i64) -> bool {
    const TYPES: [i64; 12] = [
        0x6969,      // nfs
        0x517B,      // smb
        0xFF534D42,  // cifs
        0xFE534D42,  // smb2
        0x65735546,  // fuse
        0x65735543,  // fuseblk's fuse control
        0x0187,      // autofs
        0x01021997,  // 9p
        0x00C36400,  // ceph
        0x5346414F,  // afs
        0x73757245,  // coda
        0x7461636F,  // ocfs2 (a shared disk)
    ];
    TYPES.contains(&f_type)
}
