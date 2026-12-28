//! The child that derives. It is started once the bytes are on their way to cryptsetup, and holds no end
//! of the pipe cryptsetup reads: its own session, standard streams on /dev/null, every descriptor above 2
//! closed but the pipe the bytes come over, and the first to die when memory is short.

use crate::{fault, paths, sys};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;

/// The longest answer that was held for it (`relay::MAX`).
const MAX: usize = 64 * 1024;

/// Fork the child and hand it `typed` over a pipe of its own; wipes `typed` (here, and in the child's copy).
pub fn start(typed: &mut [u8], uuid: &str) {
    let Some((read, write)) = sys::pipe() else { return };
    match unsafe { libc::fork() } {
        -1 => {
            sys::close(read);
            sys::close(write);
        }
        0 => {
            sys::close(write);
            // What the fork copied is wiped in the child at once; the bytes come over the pipe.
            yantrik_boot_key::wipe(typed);
            work(read, uuid)
        }
        _ => {
            sys::close(read);
            sys::write_all(write, typed);
            sys::close(write);
            yantrik_boot_key::wipe(typed);
        }
    }
}

/// Never returns.
fn work(read: i32, uuid: &str) -> ! {
    unsafe {
        libc::setsid();
        libc::chdir(c"/".as_ptr());
        libc::umask(0o077);
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        libc::alarm(0);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/proc/self/oom_score_adj") {
        use std::io::Write;
        let _ = f.write_all(b"1000");
    }
    // First of all, before anything can stall: no end of cryptsetup's pipe is held.
    if !sys::only_null_and_at_3(read) {
        exit(1);
    }
    // Found by its pid, to be ended by the next try or by `local-bottom`.
    let _ = std::fs::write(paths::child_pid(), format!("{}\n", std::process::id()));
    fault::at("child-start");

    let mut typed = Box::new([0u8; MAX]);
    let len = sys::read_to_end_into(3, &mut typed[..]);
    sys::close(3);
    fault::at("child-derive");
    let key = yantrik_boot_key::derive(&typed[..len], uuid);
    yantrik_boot_key::wipe(&mut typed[..]);
    fault::at("child-write");

    // 64 digits and a line end, in one write; made new, never through a link.
    let hex = key.to_hex();
    let mut line = Box::new([b'\n'; 65]);
    line[..64].copy_from_slice(hex.as_bytes());
    drop((hex, key));
    if let Ok(path) = CString::new(paths::key_new().as_os_str().as_bytes()) {
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
        if fd >= 0 {
            sys::write_all(fd, &line[..]);
            sys::close(fd);
        }
    }
    yantrik_boot_key::wipe(&mut line[..]);
    exit(0)
}

fn exit(code: i32) -> ! {
    unsafe { libc::_exit(code) }
}
