//! The one rename that never replaces what is at the destination.
//!
//! The archive, Undo and Files' own move and paste (`yantrik-ui`'s `fileops`) all need "move this
//! there, or fail if something is there already", and a check followed by a rename is two steps
//! with a window between them. This is `renameat2(RENAME_NOREPLACE)`, in one place.

use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// A rename that fails with `AlreadyExists` instead of replacing what is at `to`.
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let (a, b) = (c_path(from)?, c_path(to)?);
    rename_no_replace_at(libc::AT_FDCWD, &a, libc::AT_FDCWD, &b)
}

/// [`rename_no_replace`] with each name taken inside an open folder (`libc::AT_FDCWD` for a path as
/// it stands), so a caller that holds a folder open moves the entry in *that* folder and never
/// walks the path again. The one `renameat2` call; the path form above is this with no folder.
pub fn rename_no_replace_at(from_dir: libc::c_int, from: &CStr, to_dir: libc::c_int, to: &CStr) -> std::io::Result<()> {
    // SAFETY: both are NUL-terminated strings that outlive the call.
    let rc = unsafe { libc::renameat2(from_dir, from.as_ptr(), to_dir, to.as_ptr(), libc::RENAME_NOREPLACE) };
    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        // The file system cannot do an atomic no-replace rename (some network and FUSE ones):
        // check first, and say so, since the check and the move are two steps there.
        Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::EOPNOTSUPP) => {
            tracing::debug!("renameat2 is not supported here; checking before the move");
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: a zeroed stat and a NUL-terminated name that outlives the call.
            if unsafe { libc::fstatat(to_dir, to.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } == 0 {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            // SAFETY: as above.
            if unsafe { libc::renameat(from_dir, from.as_ptr(), to_dir, to.as_ptr()) } == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
        _ => Err(err),
    }
}

fn c_path(p: &Path) -> std::io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput.into())
}

