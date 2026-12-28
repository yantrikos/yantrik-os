//! `boot-key --peer <pid>`: the connection `consume` was started with is standard input. Is the process
//! at its other end `<pid>`, and still alive? 0 yes; 1 another process, or gone; 2 it cannot be told.

use std::ffi::OsStr;

const SO_PEERPIDFD: libc::c_int = 77;

pub fn run(pid: &OsStr) -> i32 {
    let Some(want) = pid.to_str().and_then(|p| p.parse::<i32>().ok()).filter(|p| *p > 0) else { return 2 };
    let mut fd: libc::c_int = -1;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    let got = unsafe { libc::getsockopt(0, libc::SOL_SOCKET, SO_PEERPIDFD, (&mut fd as *mut libc::c_int).cast(), &mut len) };
    if got != 0 {
        // The process has no task any more: gone. The kernel we ship (6.12) says that with EINVAL, others with ESRCH, the newest hand
        // out a pidfd without a pid; the length above is right, so EINVAL has no other meaning here. A connection with no process
        // behind it is ENODATA, an older kernel ENOPROTOOPT, no socket ENOTSOCK: not told.
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) | Some(libc::EINVAL) => 1,
            _ => 2,
        };
    }
    let Some(peer) = pid_of(fd) else { return 2 };
    if peer != want {
        return 1;
    }
    // A pidfd is readable once its process has ended.
    let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    match unsafe { libc::poll(&mut poll, 1, 0) } {
        0 => 0,
        n if n > 0 => 1,
        _ => 2,
    }
}

/// The process a pidfd names, as /proc shows it; -1 there is a process that is gone.
fn pid_of(fd: libc::c_int) -> Option<i32> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok()?;
    let pid: i32 = info.lines().find_map(|l| l.strip_prefix("Pid:"))?.trim().parse().ok()?;
    Some(pid)
}
