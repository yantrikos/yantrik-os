//! Bring one change home (#1448): the one trusted way out of a door.
//!
//! One hunk of one file of a door becomes real only through this function, and only after the
//! person pressed a card (the shell asks; this module does not know about cards, only the id of
//! the one that was pressed). It works with no network, no Mind and no app running: it reads the
//! door's files and the real one, and writes the real one.
//!
//! # The checks, in the order they are made (each is easy to find by its `// CHECK` comment)
//!
//! 1. the id names a file of this door and still matches a hunk of the door's work copy now (a
//!    stale id is refused);
//! 2. the door's start copy still hashes to the manifest (it is the baseline everything below
//!    stands on);
//! 3. the real path is under `$HOME` and is opened the way `freeze.rs` opens files, by descriptor,
//!    with no link in any component ([`crate::beneath`]); the folder is opened that way too, and
//!    the write goes by that folder descriptor;
//! 4. the real file's sha256 still equals the manifest's: the person has not changed it since the
//!    door was opened, otherwise a conflict and nothing is written;
//! 5. the result is the start bytes with exactly this hunk applied; it is written atomically
//!    ([`crate::import_write`]) keeping the mode;
//! 6. the real file is opened again and its sha256 must equal the result's. Only then is the
//!    receipt written ([`crate::receipt`]), `ok: true` with the hash read back. A refusal at any
//!    step writes a receipt with `ok: false` and the reason.
//!
//! Not done: no rollback if step 6 disagrees. Putting the old bytes back would overwrite whatever
//! changed the file in that moment, which is worse than saying so; the receipt records both hashes.

use crate::beneath::Base;
use crate::changes::{changes_of_file, lines_of, read_bytes, Hunk};
use crate::freeze::{Door, MAX_FILE_BYTES};
use crate::receipt::{self, Receipt};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// What is known about an import as it goes: enough to write a receipt wherever it stops.
#[derive(Default)]
struct Trace {
    file: String,
    real_path: String,
    hunk: Option<Hunk>,
    before: String,
    after: String,
}

pub fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `home` is the person's home; `request_id` the id of the card they pressed.
///
/// Returns the receipt, which says whether it worked (`ok`). `Err` only when the receipt itself
/// could not be written: the import's outcome is then in the message, not on disk.
pub fn import_one(
    door: &Door,
    home: &Path,
    hunk_id: &str,
    request_id: Option<String>,
) -> Result<Receipt, String> {
    import_with(door, home, hunk_id, request_id, &|| {})
}

/// [`import_one`] with a function run between the write and the re-read, so a test can change
/// the file at that moment and see the receipt say so.
pub fn import_with(
    door: &Door,
    home: &Path,
    hunk_id: &str,
    request_id: Option<String>,
    after_write: &dyn Fn(),
) -> Result<Receipt, String> {
    let mut trace = Trace::default();
    let outcome = attempt(door, home, hunk_id, &mut trace, after_write);
    // The receipt is made last, from what the re-read found, never before it.
    let receipt = Receipt {
        door: door.id.clone(),
        file: trace.file,
        real_path: trace.real_path,
        hunk: hunk_id.to_string(),
        old_lines: trace
            .hunk
            .as_ref()
            .map(|h| h.old_lines.clone())
            .unwrap_or_default(),
        new_lines: trace
            .hunk
            .as_ref()
            .map(|h| h.new_lines.clone())
            .unwrap_or_default(),
        sha256_before: trace.before,
        sha256_after: trace.after,
        time: receipt::now(),
        request_id,
        ok: outcome.is_ok(),
        reason: outcome.err(),
    };
    receipt::append(&door.dir, &receipt)?;
    Ok(receipt)
}

fn attempt(
    door: &Door,
    home: &Path,
    hunk_id: &str,
    t: &mut Trace,
    after_write: &dyn Fn(),
) -> Result<(), String> {
    // CHECK 1: the id is a file of this door and a hunk the work copy has now.
    // The file name may hold a `#`, so the id is cut from the right: hash, index, then the name.
    let name = hunk_id
        .rsplitn(3, '#')
        .nth(2)
        .ok_or("that is not a change id")?;
    t.file = name.to_string();
    let entry = door
        .manifest
        .files
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| format!("{name} is not a file of this door"))?;
    t.real_path = entry.real_path.display().to_string();
    let hunk = changes_of_file(door, name)?
        .into_iter()
        .find(|h| h.id == hunk_id)
        .ok_or("stale change: the door's copy has changed since this change was shown; ask for the changes again")?;
    t.hunk = Some(hunk.clone());

    // CHECK 2: the start copy is what the manifest says.
    let start = read_bytes(&door.start_dir(), name)?;
    if sha_hex(&start) != entry.sha256 {
        return Err(
            "the door's start copy no longer matches its manifest; nothing was written".into(),
        );
    }

    // CHECK 3: the real file and its folder, opened below the home with no link anywhere.
    let home = std::fs::canonicalize(home).map_err(|e| format!("{}: {e}", home.display()))?;
    let rel: PathBuf = entry
        .real_path
        .strip_prefix(&home)
        .map_err(|_| {
            format!(
                "{} is not under your home folder",
                entry.real_path.display()
            )
        })?
        .to_path_buf();
    let base = Base::open(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let shown = entry.real_path.display();
    let linked = |e: std::io::Error| match e.raw_os_error() {
        Some(libc::ELOOP | libc::ENOTDIR | libc::EXDEV) => {
            format!(
                "{shown} has a link in its path, or is not below your home; nothing was written"
            )
        }
        _ => format!("{shown}: {e}"),
    };
    let dir = base
        .open_dir(rel.parent().unwrap_or(Path::new("")), true)
        .map_err(linked)?;
    let real = base.open_file(&rel).map_err(linked)?;
    let meta = real.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a plain file"));
    }
    let mut now = Vec::new();
    (&real)
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut now)
        .map_err(|e| format!("{shown}: {e}"))?;
    t.before = sha_hex(&now);

    // CHECK 4: the person has not changed the real file since the door opened.
    if t.before != entry.sha256 {
        return Err(format!(
            "conflict: {shown} has changed since the door was opened; nothing was written"
        ));
    }

    // CHECK 5: start with exactly this hunk applied, written atomically with the real mode.
    let mut lines =
        lines_of(&String::from_utf8(start).map_err(|_| crate::changes::NOT_TEXT.to_string())?);
    let end = hunk.old_at + hunk.old_lines.len();
    if lines.get(hunk.old_at..end) != Some(&hunk.old_lines[..]) {
        return Err("the change does not fit the start copy; nothing was written".into());
    }
    lines.splice(hunk.old_at..end, hunk.new_lines.iter().cloned());
    let result = lines.concat().into_bytes();
    let expected = sha_hex(&result);
    let file_name = rel
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the real path has no file name")?;
    crate::import_write::replace(&dir, file_name, &real, &result, meta.mode() & 0o7777)
        .map_err(|e| format!("{shown}: {e}; nothing was written"))?;
    after_write();

    // CHECK 6: read the real file again, by the same safe route, and compare.
    let again = base.open_file(&rel).map_err(linked)?;
    let mut back = Vec::new();
    again
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut back)
        .map_err(|e| format!("{shown}: {e}"))?;
    t.after = sha_hex(&back);
    if t.after != expected {
        return Err(format!(
            "not confirmed: {shown} reads back as {} but {expected} was expected",
            t.after
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
