//! The descriptors a sealed child is given, and only those.
//!
//! # Why every other descriptor is closed (#1124, M3; doors #1444 H1)
//!
//! `--unshare-all` does nothing about a socket that is already open. A descriptor the parent
//! holds without `O_CLOEXEC` (a Wayland or X connection, a D-Bus socket, a network socket, an
//! inotify fd from a C library) passes through `bwrap` (which does not close strays) and is then
//! at `/proc/self/fd/N` inside the sandbox, with the display, the bus or the network on the end
//! of it. So between fork and exec the child is given the descriptors below and every other one
//! is made close-on-exec. The sealed terminal and a door's apps share this one routine.

use std::os::fd::RawFd;

/// The descriptor bubblewrap reads its syscall filter from (`--seccomp 4`).
pub const FILTER_FD: RawFd = 4;
/// The descriptor the sealed terminal's wrapper reports its directory on.
pub const REPORT_FD: RawFd = 3;

const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;

/// Mark every descriptor from `from` up close-on-exec: `close_range(from, ~0U,
/// CLOSE_RANGE_CLOEXEC)`, and where the kernel has none (before 5.11) a walk to the soft limit
/// (at most 65536). Only async-signal-safe calls, nothing allocated: for `pre_exec`.
///
/// # Safety
/// Only between fork and exec.
pub unsafe fn mark_cloexec_from(from: libc::c_uint) {
    if libc::syscall(
        libc::SYS_close_range,
        from,
        libc::c_uint::MAX,
        CLOSE_RANGE_CLOEXEC,
    ) == 0
    {
        return;
    }
    let mut limit: libc::rlimit = std::mem::zeroed();
    let top = if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 {
        limit.rlim_cur.min(65_536) as libc::c_int
    } else {
        4096
    };
    for fd in from as libc::c_int..top {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

/// In the child, between fork and exec: put `pwd` on [`REPORT_FD`] (3) when there is one, `seccomp`
/// on [`FILTER_FD`] (4) when there is one, both open across exec, then call `seal` with the first
/// number nothing of ours uses (5 with a filter, else 4 with a report pipe, else 3). With no
/// report pipe, fd 3 is closed on exec too. `seal` marks
/// everything from there up close-on-exec ([`mark_cloexec_from`]) and may then reopen the few the
/// caller keeps on purpose (the sealed terminal's held places).
///
/// A source that sits on a slot about to be filled is moved above it first.
///
/// # Safety
/// Only from `pre_exec`: it calls only async-signal-safe functions (fcntl, dup2, close_range).
pub unsafe fn hand_over_fds(
    pwd: Option<RawFd>,
    seccomp: Option<RawFd>,
    seal: impl FnOnce(libc::c_uint) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let (mut pwd, mut seccomp) = (pwd, seccomp);
    if let Some(s) = seccomp {
        if s == REPORT_FD || s == FILTER_FD {
            let moved = libc::fcntl(s, libc::F_DUPFD, 5);
            if moved < 0 {
                return Err(std::io::Error::last_os_error());
            }
            seccomp = Some(moved);
        }
    }
    if let Some(p) = pwd {
        if p == FILTER_FD {
            let moved = libc::fcntl(p, libc::F_DUPFD, 5);
            if moved < 0 {
                return Err(std::io::Error::last_os_error());
            }
            pwd = Some(moved);
        }
    }
    if let Some(p) = pwd {
        place(p, REPORT_FD)?;
    }
    if let Some(s) = seccomp {
        place(s, FILTER_FD)?;
    }
    if pwd.is_none() {
        // Nothing of ours goes on fd 3, so whatever the parent left there is a stray too (the
        // range below starts above 4 when there is a filter).
        let flags = libc::fcntl(REPORT_FD, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(REPORT_FD, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
    let first_free = match (pwd.is_some(), seccomp.is_some()) {
        (_, true) => 5,
        (true, false) => 4,
        (false, false) => 3,
    };
    seal(first_free)
}

/// `from` as descriptor `to`, open across exec.
unsafe fn place(from: RawFd, to: RawFd) -> std::io::Result<()> {
    if from == to {
        // Already in place, and perhaps close-on-exec: clear that, or the child would not have it.
        let flags = libc::fcntl(to, libc::F_GETFD);
        if flags < 0 || libc::fcntl(to, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    } else if libc::dup2(from, to) < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Make `command` start with `filter` as fd 4 (where `--seccomp 4` reads it) and every other
/// descriptor it would inherit closed on exec. For a caller with no directory pipe and nothing
/// to keep: a door's app.
pub fn sealing_descriptors(command: &mut std::process::Command, filter: RawFd) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe calls between fork and exec (fcntl, dup2, close_range).
    unsafe {
        command.pre_exec(move || {
            hand_over_fds(None, Some(filter), |from| {
                mark_cloexec_from(from);
                Ok(())
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    /// What a child sees: the numbers in `/proc/self/fd` of a shell, which opens none of its own
    /// but the directory it lists. Filtered to 3 and up.
    fn child_fds(prepare: impl FnOnce(&mut Command)) -> Vec<i32> {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "ls /proc/self/fd"])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        prepare(&mut c);
        let out = c.output().expect("sh runs");
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .filter_map(|n| n.parse::<i32>().ok())
            .filter(|n| *n >= 3)
            .collect()
    }

    /// A pipe whose ends are NOT close-on-exec: what a descriptor leaked by a library looks like.
    ///
    /// Both ends are moved to numbers of 10 and up. `pipe` hands out the lowest free numbers, and
    /// whether 3 and 4 are free depends on what the other test threads hold at that moment (#1451).
    /// On 3 or 4 the pipe is not a stray at all: fd 4 is where the filter is put, and fd 3 is the
    /// one the child's `ls` opens for its own directory listing, so the test's "the stray is gone"
    /// check failed for reasons that had nothing to do with the code under test.
    fn leaky_pipe() -> (RawFd, RawFd) {
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let high = fds.map(|fd| {
            let moved = unsafe { libc::fcntl(fd, libc::F_DUPFD, 10) };
            assert!(moved >= 10);
            unsafe { libc::close(fd) };
            moved
        });
        (high[0], high[1])
    }

    #[test]
    fn a_stray_descriptor_does_not_reach_the_child_and_the_filter_is_fd_4() {
        let (r, w) = leaky_pipe();
        let (filter_r, filter_w) = leaky_pipe();
        // Without the routine the strays are there: the test would prove nothing otherwise.
        let before = child_fds(|_| {});
        assert!(before.contains(&r) && before.contains(&w), "{before:?}");
        let seen = child_fds(|c| sealing_descriptors(c, filter_r));
        assert_eq!(seen.iter().filter(|n| **n != 4).count(), 1, "{seen:?}");
        // `ls` itself holds the one directory descriptor it lists; fd 4 is the filter's.
        assert!(seen.contains(&4), "{seen:?}");
        assert!(!seen.contains(&r) && !seen.contains(&w), "{seen:?}");
        assert!(!seen.contains(&filter_w), "{seen:?}");
        for fd in [r, w, filter_r, filter_w] {
            unsafe { libc::close(fd) };
        }
    }

    #[test]
    fn a_filter_already_on_3_or_4_is_moved_and_still_arrives_as_4() {
        for slot in [3, 4] {
            let (r, w) = leaky_pipe();
            let moved = unsafe { libc::dup2(r, 100 + slot) };
            assert_eq!(moved, 100 + slot);
            unsafe { libc::close(r) };
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "ls /proc/self/fd"])
                .stdin(Stdio::null())
                .stderr(Stdio::null());
            // Put the source on `slot` in the child, as a parent whose pipe landed there would.
            let src = moved;
            unsafe {
                command.pre_exec(move || {
                    if libc::dup2(src, slot) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    hand_over_fds(None, Some(slot), |from| {
                        mark_cloexec_from(from);
                        Ok(())
                    })
                });
            }
            let out = command.output().unwrap();
            let seen: Vec<i32> = String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .filter(|n| *n >= 3)
                .collect();
            assert!(seen.contains(&4), "slot {slot}: {seen:?}");
            assert!(!seen.contains(&(100 + slot)), "slot {slot}: {seen:?}");
            unsafe {
                libc::close(w);
                libc::close(src);
            }
        }
    }
}
