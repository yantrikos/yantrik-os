//! The few system calls the program makes, each with its failure turned into a value.

use std::os::fd::RawFd;

pub fn pipe() -> Option<(RawFd, RawFd)> {
    let mut fds = [0; 2];
    (unsafe { libc::pipe(fds.as_mut_ptr()) } == 0).then_some((fds[0], fds[1]))
}

pub fn close(fd: RawFd) {
    unsafe { libc::close(fd) };
}

/// Every descriptor from `from` up, whatever is open: `close_range`, or one by one up to the limit.
pub fn close_from(from: RawFd) {
    if unsafe { libc::syscall(libc::SYS_close_range, from as libc::c_uint, libc::c_uint::MAX, 0) } == 0 {
        return;
    }
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    let top = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0 { limit.rlim_cur.min(65_536) } else { 1024 };
    for fd in from..top as RawFd {
        close(fd);
    }
}

/// Descriptors 0, 1 and 2 on /dev/null, and `keep` (a descriptor of ours to hold on to) at 3, nothing above.
pub fn only_null_and_at_3(keep: RawFd) -> bool {
    let null = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDWR) };
    if null < 0 {
        return false;
    }
    // Out of the way of 0..=3 first, so that nothing below overwrites it.
    let held = unsafe { libc::fcntl(keep, libc::F_DUPFD, 10) };
    if held < 0 {
        return false;
    }
    let ok = (0..3).all(|fd| unsafe { libc::dup2(null, fd) } == fd) && unsafe { libc::dup2(held, 3) } == 3;
    close_from(4);
    ok
}

pub fn write_all(fd: RawFd, mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        bytes = &bytes[n as usize..];
    }
    true
}

/// Up to `buf.len()` bytes into `buf`, until the end; how many.
pub fn read_to_end_into(fd: RawFd, buf: &mut [u8]) -> usize {
    let mut have = 0;
    while have < buf.len() {
        let n = unsafe { libc::read(fd, buf[have..].as_mut_ptr().cast(), buf.len() - have) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 {
            break;
        }
        have += n as usize;
    }
    have
}
