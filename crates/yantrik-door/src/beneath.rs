//! Open a file strictly inside a folder, with no symlink anywhere on the way (#1444, M1).
//!
//! `fs::canonicalize` then `open(O_NOFOLLOW)` checks one path and opens another: a folder that
//! becomes a link between the two calls takes the open somewhere else, and `O_NOFOLLOW` only
//! looks at the last component. So the check and the open are one step here, made by the kernel
//! on descriptors:
//!
//! 1. the base (the person's home) is opened once as `O_PATH|O_DIRECTORY`;
//! 2. the path below it is opened with `openat2` and `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS |
//!    RESOLVE_NO_MAGICLINKS`: a link in *any* component, a `..` that climbs out, or an absolute
//!    path is refused by the kernel, whatever it was a moment ago;
//! 3. where the kernel has no `openat2` (before Linux 5.6, `ENOSYS`) the path is walked one
//!    component at a time, each one `openat(O_NOFOLLOW|O_DIRECTORY|O_PATH)` from the one before,
//!    and the last `O_NOFOLLOW`. A component that is a link fails the same way.
//!
//! What this guarantees: the file opened is the one the names below the base lead to *at that
//! moment* with no link on the way, and it is inside the base. What it does not: that the base
//! itself is not moved (a mount or rename of the folder above it), and nothing is said about
//! what the file's content does after it was opened (it is copied from the descriptor).

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Component, Path, PathBuf};

const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
const RESOLVE_NO_SYMLINKS: u64 = 0x04;
const RESOLVE_BENEATH: u64 = 0x08;

#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

/// A base folder held open by descriptor.
pub struct Base(OwnedFd);

impl Base {
    pub fn open(dir: &Path) -> io::Result<Base> {
        let c = cstring(dir.as_os_str())?;
        // SAFETY: a NUL-terminated path; the result is checked.
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: just opened, ours alone.
        Ok(Base(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// `rel` (plain names only, no `.`, `..` or root) opened for reading below the base.
    pub fn open_file(&self, rel: &Path) -> io::Result<File> {
        self.open_file_with(rel, true)
    }

    /// [`Base::open_file`], choosing whether `openat2` is tried first, so a test walks the
    /// fallback on a kernel that has the call.
    pub fn open_file_with(&self, rel: &Path, try_openat2: bool) -> io::Result<File> {
        let names = plain_names(rel)?;
        if try_openat2 {
            match self.openat2(rel) {
                Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {}
                other => return other,
            }
        }
        self.walk(&names)
    }

    fn openat2(&self, rel: &Path) -> io::Result<File> {
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
        self.openat2_flags(rel, flags).map(File::from)
    }

    /// A folder below the base, opened for reading with no link on the way (#1448: the import
    /// writes its temporary file and renames it by this descriptor, so the folder it works in is
    /// the one that was checked). `rel` may be empty: the base itself. `try_openat2` is as for
    /// [`Base::open_file_with`].
    pub fn open_dir(&self, rel: &Path, try_openat2: bool) -> io::Result<OwnedFd> {
        let dir = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        if rel.as_os_str().is_empty() {
            return openat(self.0.as_raw_fd(), &cstring(".".as_ref())?, dir)
                // SAFETY: just opened, ours alone.
                .map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        }
        let names = plain_names(rel)?;
        if try_openat2 {
            match self.openat2_flags(rel, dir) {
                Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {}
                other => return other,
            }
        }
        let mut here: Option<OwnedFd> = None;
        for name in &names {
            let at = here.as_ref().map_or(self.0.as_raw_fd(), |f| f.as_raw_fd());
            let fd = openat(at, name, dir)?;
            // SAFETY: just opened, ours alone.
            here = Some(unsafe { OwnedFd::from_raw_fd(fd) });
        }
        here.ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))
    }

    fn openat2_flags(&self, rel: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
        let c = cstring(rel.as_os_str())?;
        let how = OpenHow {
            flags: flags as u64,
            mode: 0,
            resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS,
        };
        // SAFETY: a valid path and a struct of the size given; the result is checked.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_openat2,
                self.0.as_raw_fd(),
                c.as_ptr(),
                &how as *const OpenHow,
                std::mem::size_of::<OpenHow>(),
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: just opened, ours alone.
        Ok(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
    }

    fn walk(&self, names: &[std::ffi::CString]) -> io::Result<File> {
        let Some((last, dirs)) = names.split_last() else {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        };
        let mut here: Option<OwnedFd> = None;
        for name in dirs {
            let at = here.as_ref().map_or(self.0.as_raw_fd(), |f| f.as_raw_fd());
            let fd = openat(
                at,
                name,
                libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )?;
            // SAFETY: just opened, ours alone.
            here = Some(unsafe { OwnedFd::from_raw_fd(fd) });
        }
        let at = here.as_ref().map_or(self.0.as_raw_fd(), |f| f.as_raw_fd());
        let fd = openat(
            at,
            last,
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )?;
        // SAFETY: just opened, ours alone.
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn openat(dir: RawFd, name: &std::ffi::CString, flags: libc::c_int) -> io::Result<RawFd> {
    // SAFETY: a NUL-terminated name; the result is checked.
    let fd = unsafe { libc::openat(dir, name.as_ptr(), flags) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(fd)
    }
}

fn cstring(s: &std::ffi::OsStr) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(s.as_bytes()).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))
}

/// The names of `rel`, refusing anything but plain ones: no root, no `.`, no `..`.
fn plain_names(rel: &Path) -> io::Result<Vec<std::ffi::CString>> {
    let mut names = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(n) => names.push(cstring(n)?),
            _ => return Err(io::Error::from_raw_os_error(libc::EINVAL)),
        }
    }
    if names.is_empty() {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    Ok(names)
}

/// Where the open file really is, from the kernel's own record of the descriptor.
pub fn real_path_of(file: &File) -> io::Result<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tree() -> tempdir::T {
        let t = tempdir::T::new();
        std::fs::create_dir_all(t.0.join("home/a/b")).unwrap();
        std::fs::write(t.0.join("home/a/b/f.txt"), "in").unwrap();
        std::fs::write(t.0.join("outside.txt"), "out").unwrap();
        t
    }

    /// A scratch folder that removes itself (no dev-dependency for it).
    mod tempdir {
        pub struct T(pub std::path::PathBuf);
        impl T {
            pub fn new() -> T {
                let p = std::env::temp_dir().join(format!(
                    "beneath-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ));
                std::fs::create_dir_all(&p).unwrap();
                T(p)
            }
        }
        impl Drop for T {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn each_way(f: impl Fn(bool)) {
        f(true);
        f(false);
    }

    #[test]
    fn a_plain_path_below_the_base_opens_by_both_routes() {
        let t = tree();
        let base = Base::open(&t.0.join("home")).unwrap();
        each_way(|openat2| {
            let f = base
                .open_file_with(Path::new("a/b/f.txt"), openat2)
                .unwrap();
            let real = real_path_of(&f).unwrap();
            assert!(real.ends_with("home/a/b/f.txt"), "{real:?}");
        });
    }

    #[test]
    fn a_linked_folder_anywhere_on_the_way_is_refused_by_both_routes() {
        let t = tree();
        // `a/link` leads to `a/b`, and `top` leads outside the base.
        symlink(t.0.join("home/a/b"), t.0.join("home/a/link")).unwrap();
        symlink(&t.0, t.0.join("home/top")).unwrap();
        let base = Base::open(&t.0.join("home")).unwrap();
        each_way(|openat2| {
            for rel in ["a/link/f.txt", "top/outside.txt"] {
                let e = base.open_file_with(Path::new(rel), openat2).unwrap_err();
                assert!(
                    matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)),
                    "{rel} (openat2 {openat2}): {e}"
                );
            }
        });
    }

    #[test]
    fn a_linked_last_name_and_a_climb_out_are_refused_by_both_routes() {
        let t = tree();
        symlink(t.0.join("outside.txt"), t.0.join("home/a/last")).unwrap();
        let base = Base::open(&t.0.join("home")).unwrap();
        each_way(|openat2| {
            assert!(base.open_file_with(Path::new("a/last"), openat2).is_err());
            for rel in [
                "../outside.txt",
                "a/../../outside.txt",
                "/etc/passwd",
                "./a",
            ] {
                assert!(
                    base.open_file_with(Path::new(rel), openat2).is_err(),
                    "{rel} (openat2 {openat2})"
                );
            }
        });
    }
}
