//! A browser's DevTools stream, made for a command about to be spawned: the one hand-over path of
//! every browser that runs on a pipe (#1200). The shell's two browsers (the person's and Mind
//! View's) and the Arcade's headless one all start through `attach`; nothing copies it.
//!
//! Chromium started with `--remote-debugging-pipe` reads CDP on its fd 3 and writes it on its fd 4,
//! and listens on no port. The stream is a connected socket pair, not two pipes: a pipe can be
//! opened again through `/proc/<pid>/fd` by any process of the same account, a socket cannot.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::Command;

/// `close_range`'s flag that marks the range close-on-exec instead of closing it.
const CLOSE_RANGE_CLOEXEC: u32 = 4;

/// Makes `command`'s fds 3 and 4 the browser's end of a new stream. Returns this end, and the
/// browser's own, which must stay open until the command has been spawned and then be dropped, so
/// the stream ends when the browser does. Nothing else of this process's descriptors reaches the
/// child: both ends are close-on-exec, and an fd this process inherited without that flag (a
/// parent's jobserver pipe, a session's redirections) is made close-on-exec in the child.
pub fn attach(command: &mut Command) -> std::io::Result<(UnixStream, OwnedFd)> {
    use std::os::unix::process::CommandExt as _;
    // std's pair is close-on-exec on both ends.
    let (mine, original) = UnixStream::pair()?;
    // Above 4, so dup2 onto 3 and 4 cannot land on itself; the copy is close-on-exec too.
    // SAFETY: plain fcntl on an fd we own.
    let high = unsafe { libc::fcntl(original.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
    if high < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `high` is a new fd and ours.
    let theirs = unsafe { OwnedFd::from_raw_fd(high) };
    let raw = theirs.as_raw_fd();
    // Closed before the hold, so a slot it had at 3 or 4 is held too, not left free for `spawn`.
    drop(original);
    let held = hold_fds_3_and_4()?;
    // SAFETY: only async-signal-safe calls (dup2, close_range, fcntl) between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // Keeps `held` alive in the closure, which the command owns until it is dropped. Only
            // reads a length: no allocation, no lock.
            let _ = held.len();
            if libc::dup2(raw, 3) < 0 || libc::dup2(raw, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            cloexec_from_5();
            Ok(())
        });
    }
    Ok((mine, theirs))
}

/// Occupies fds 3 and 4 of this process, so that std's exec-error channel, which `spawn` opens at
/// the lowest free descriptors, can never be on them: `pre_exec`'s `dup2` onto 3 and 4 would
/// overwrite its child end, the exec error would be written into the browser's stream or nowhere,
/// and `spawn` would report a started browser that is already gone (#1494).
///
/// Why it holds with other threads opening and closing descriptors: each claim is one
/// `fcntl(F_DUPFD_CLOEXEC, 3)`, which the kernel answers with the lowest free fd of 3 or above in a
/// single step, so a free 3 or 4 is taken by us or by another thread, never by both; the loop ends
/// when the answer is above 4, that is, when both are occupied by someone. What we took stays ours
/// (and close-on-exec, so it never reaches a child, and a placeholder for /dev/null, never a copy
/// of the stream, so it cannot keep the stream open) until the command is dropped, and the
/// descriptors above 4 that the loop took on the way are closed at once. One thing this cannot
/// cover: a descriptor another thread owns at 3 or 4 and closes during `spawn`.
fn hold_fds_3_and_4() -> std::io::Result<Vec<OwnedFd>> {
    let null = std::fs::File::open("/dev/null")?;
    let source = null.as_raw_fd();
    let mut held: Vec<OwnedFd> = Vec::new();
    let mut spare: Vec<OwnedFd> = Vec::new();
    let mut place = |fd: OwnedFd| {
        if matches!(fd.as_raw_fd(), 3 | 4) {
            held.push(fd)
        } else {
            spare.push(fd)
        }
    };
    loop {
        // SAFETY: plain fcntl on an fd we own; the result is a new fd and ours.
        let fd = unsafe { libc::fcntl(source, libc::F_DUPFD_CLOEXEC, 3) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` is new and ours.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let raw = fd.as_raw_fd();
        place(fd);
        if raw > 4 {
            break;
        }
    }
    place(null.into());
    drop(spare);
    Ok(held)
}

/// Marks every fd from 5 up close-on-exec, so the browser holds fds 0 to 4 and nothing else. They
/// are marked, not closed: std's own close-on-exec pipe that reports a failed `exec` stays open
/// until the exec, so a failed one is still an error from `spawn`. Runs between fork and exec, so
/// it makes raw syscalls only: no allocation, no directory listing.
fn cloexec_from_5() {
    // SAFETY: close_range and fcntl on fds the child owns; both are async-signal-safe.
    unsafe {
        if libc::syscall(libc::SYS_close_range, 5u32, u32::MAX, CLOSE_RANGE_CLOEXEC) == 0 {
            return;
        }
        // An older kernel: mark one by one up to the soft limit, bounded in case it is huge.
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        let top = if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 {
            limit.rlim_cur.min(65536) as i32
        } else {
            1024
        };
        for fd in 5..top {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::IntoRawFd;

    /// A child reads fd 3 and writes fd 4 on the one stream, and sees no other descriptor of ours
    /// even though one was inherited without close-on-exec.
    #[test]
    fn a_child_reads_fd_3_and_writes_fd_4_and_holds_nothing_else() {
        // An fd of ours with no close-on-exec, as a session's redirection would be.
        // Moved above 10 whatever number the runner's own descriptors leave free (a low one would
        // be 3, 4 or 5, which `attach` makes or keeps), and inheritable.
        let opened = std::fs::File::open("/dev/null").unwrap().into_raw_fd();
        let leaked = unsafe { libc::fcntl(opened, libc::F_DUPFD, 10) };
        unsafe { libc::close(opened) };
        assert!(
            leaked > 5,
            "the fd under test must be one the child could keep"
        );
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("read -r line <&3; echo \"got:$line\" >&4; ls /proc/self/fd | tr '\\n' ' ' >&4");
        let (mut mine, theirs) = attach(&mut command).unwrap();
        let mut child = command.spawn().unwrap();
        drop(theirs);
        mine.write_all(b"hello\n").unwrap();
        let mut out = String::new();
        mine.read_to_string(&mut out).unwrap();
        child.wait().unwrap();
        unsafe { libc::close(leaked) };
        assert!(out.starts_with("got:hello\n"), "fd 3 to fd 4: {out:?}");
        let fds = out.trim_start_matches("got:hello\n");
        for fd in fds.split_whitespace().map(|f| f.parse::<u32>().unwrap()) {
            assert!(fd <= 5, "an fd of ours leaked to the browser: {out:?}");
        }
    }

    /// The environment flag that makes the scenario tests below do their work: each runs in a
    /// child process of this test binary, one test on one thread, so nothing else opens or closes
    /// a descriptor while it is in `spawn`.
    const SCENARIO: &str = "YANTRIK_STREAM_SCENARIO";

    /// Spawns a command that cannot be executed through `attach`, and prints what `spawn` said
    /// for the test that started this child to read.
    fn report_exec_failure() {
        let mut command = Command::new("/nonexistent/browser");
        let (_mine, _theirs) = attach(&mut command).unwrap();
        match command.spawn() {
            Ok(mut child) => {
                let _ = child.wait();
                println!("SCENARIO: spawn returned Ok, the exec error was lost");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("SCENARIO: not found"),
            Err(e) => println!("SCENARIO: other error {e}"),
        }
    }

    /// Runs the named scenario test alone in a child of this test binary and hands back what it
    /// printed.
    fn in_a_child(scenario: &str) -> String {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("stream::tests::{scenario}"),
                "--nocapture",
                "--test-threads=1",
            ])
            .env(SCENARIO, "1")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Runs only inside the child the next test starts: fds 3 and 4 are free in this process just
    /// before `spawn`, and the command cannot be executed.
    #[test]
    fn scenario_exec_failure_with_fds_3_and_4_free() {
        if std::env::var_os(SCENARIO).is_none() {
            return;
        }
        // fds 0, 3 and 4 are free: the pair's own ends take 0 and 3 (the lowest free), and once
        // `attach` has copied the browser's end above 10 and dropped the original, the hole it
        // leaves at 3 and the free 4 are what std's exec-error channel takes in `spawn`.
        // SAFETY: closing descriptors this single-threaded child does not use (a closed one is fine).
        unsafe {
            libc::close(0);
            libc::close(3);
            libc::close(4);
        }
        report_exec_failure();
    }

    /// #1494: with fds 3 and 4 free in the parent, std's exec-error pipe used to land on them and
    /// the hand-over's `dup2` overwrote it, so a command that cannot be executed looked spawned.
    /// The test binary is multi-threaded, so the scenario runs in a child of it, where the
    /// descriptor table is known.
    #[test]
    fn a_failed_exec_is_an_error_from_spawn_when_fds_3_and_4_are_free() {
        if std::env::var_os(SCENARIO).is_some() {
            return;
        }
        let text = in_a_child("scenario_exec_failure_with_fds_3_and_4_free");
        assert!(
            text.contains("SCENARIO: not found"),
            "the exec error was lost: {text}"
        );
    }

    /// Runs only inside the child the next test starts: the descriptors are as the process was
    /// given them, and the command cannot be executed.
    #[test]
    fn scenario_exec_failure_as_the_process_stands() {
        if std::env::var_os(SCENARIO).is_none() {
            return;
        }
        report_exec_failure();
    }

    /// std's own exec-error pipe survives the pass, so a command that cannot be executed is an
    /// error from `spawn` and not a child that exits at once.
    ///
    /// In a child too (#1858): beside the other tests of this binary, one of them could close a
    /// descriptor it had at 3 or 4 while this one was in `spawn`, the one case
    /// `hold_fds_3_and_4` says it cannot cover, and the test failed on a change that never
    /// touched this crate.
    #[test]
    fn a_command_that_cannot_be_executed_is_an_error_from_spawn() {
        if std::env::var_os(SCENARIO).is_some() {
            return;
        }
        let text = in_a_child("scenario_exec_failure_as_the_process_stands");
        assert!(
            text.contains("SCENARIO: not found"),
            "the exec error was lost: {text}"
        );
    }
}
