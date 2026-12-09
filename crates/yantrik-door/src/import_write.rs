//! The atomic write of an import (#1448): a temporary file in the real file's own folder, written,
//! synced, given the real file's mode, and renamed over it.
//!
//! Every step is made by descriptor on the folder [`crate::beneath::Base::open_dir`] opened with no
//! link on the way, never by path again: a folder swapped for a link after the check cannot take
//! the temporary file or the rename anywhere else. Before the rename the name is checked to still
//! be the very file that was read (same device and inode), so a file replaced in the gap is a
//! conflict, not an overwrite. What remains is the instant between that check and the rename,
//! which no unprivileged call can close; the re-read afterwards says what really happened.

use std::ffi::CString;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// How a replace ended, once it did not fail outright.
#[derive(Debug)]
pub enum Replaced {
    /// Renamed over the real file and the folder synced.
    Durable,
    /// Renamed over the real file, but the folder could not be synced afterwards: the new file is
    /// in place and may not survive a power cut. The write happened; it must not be reported as
    /// "nothing was written".
    NotSynced(io::Error),
}

/// Sync the folder, so the rename is durable.
pub fn sync_folder(dir: &OwnedFd) -> io::Result<()> {
    // SAFETY: a valid descriptor.
    if unsafe { libc::fsync(dir.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Replace `name` in the folder `dir` with `bytes`, keeping `mode`. `was` is the file as it was
/// read: the name must still lead to it. `Err` means the real file was not touched, and nothing
/// is left behind; once the rename has landed the answer is `Ok`, with [`Replaced::NotSynced`]
/// if the folder's sync (`sync_dir`) failed.
pub fn replace(
    dir: &OwnedFd,
    name: &str,
    was: &File,
    bytes: &[u8],
    mode: u32,
    sync_dir: &dyn Fn(&OwnedFd) -> io::Result<()>,
) -> io::Result<Replaced> {
    let target = CString::new(name).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let (tmp_name, tmp) = create_temp(dir, name)?;
    let tmp_c = CString::new(tmp_name).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let done = (|| {
        let mut f = tmp;
        f.write_all(bytes)?;
        // The mode is set on the descriptor, whatever the umask made of the creation.
        // SAFETY: a valid descriptor and a plain mode; the result is checked.
        if unsafe { libc::fchmod(f.as_raw_fd(), mode as libc::mode_t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        f.sync_all()?;
        same_file(dir, &target, was)?;
        // SAFETY: both names are NUL-terminated and the folder is open; the result is checked.
        if unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                tmp_c.as_ptr(),
                dir.as_raw_fd(),
                target.as_ptr(),
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    if done.is_err() {
        // SAFETY: a NUL-terminated name in the open folder; a failure to remove is not worse.
        unsafe { libc::unlinkat(dir.as_raw_fd(), tmp_c.as_ptr(), 0) };
        return done.map(|()| Replaced::Durable);
    }
    // The rename is only durable once the folder is: sync it. A failure here is not "nothing was
    // written": the rename has landed.
    Ok(match sync_dir(dir) {
        Ok(()) => Replaced::Durable,
        Err(e) => Replaced::NotSynced(e),
    })
}

/// A new file in `dir`, mode 0600, never an existing one and never through a link.
fn create_temp(dir: &OwnedFd, name: &str) -> io::Result<(String, File)> {
    for n in 0..16u32 {
        let tmp = format!(".{name}.door-import-{}-{n}", std::process::id());
        let c =
            CString::new(tmp.clone()).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        // SAFETY: a NUL-terminated name in the open folder; the result is checked.
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                c.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        if fd >= 0 {
            // SAFETY: just opened, ours alone.
            return Ok((tmp, unsafe { File::from_raw_fd(fd) }));
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// The name in `dir` still leads to the file that was read.
fn same_file(dir: &OwnedFd, name: &CString, was: &File) -> io::Result<()> {
    // SAFETY: zeroed stat is a valid out-parameter; the call's result is checked.
    let mut now: libc::stat = unsafe { std::mem::zeroed() };
    let mut then: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: valid descriptors, a NUL-terminated name and live out-parameters.
    let (a, b) = unsafe {
        (
            libc::fstatat(
                dir.as_raw_fd(),
                name.as_ptr(),
                &mut now,
                libc::AT_SYMLINK_NOFOLLOW,
            ),
            libc::fstat(was.as_raw_fd(), &mut then),
        )
    };
    if a != 0 || b != 0 {
        return Err(io::Error::last_os_error());
    }
    if now.st_dev != then.st_dev || now.st_ino != then.st_ino {
        return Err(io::Error::other(
            "the real file was replaced while the change was being made",
        ));
    }
    Ok(())
}
