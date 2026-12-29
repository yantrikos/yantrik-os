//! What the shell still does when it is told to end by SIGTERM, as an update does (`yantrik-update` gives it three seconds): the last save.
//! Without it an answer that finished in the last two seconds stood in its file as cut short (#2128).
//!
//! A handler may do next to nothing, so it only writes a byte into a pipe; a thread that waits on the pipe does the work and then ends the
//! process by the same signal, so that whoever watches it sees what it would have seen. The handler is this process's alone: a program the
//! shell starts begins with the signal as it is by default.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, Ordering};

static WAKE: AtomicI32 = AtomicI32::new(-1);
/// The process that set the handler: a child has it too, with the same pipe, from its fork to its exec.
static OURS: AtomicI32 = AtomicI32::new(0);

extern "C" fn told(_: libc::c_int) {
    let byte = 1u8;
    // SAFETY: only what may be called in a signal handler, and `errno` is put back for the code it came in the middle of. The pipe stays open
    // for the life of the process.
    unsafe {
        if libc::getpid() != OURS.load(Ordering::SeqCst) {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::raise(libc::SIGTERM);
            return;
        }
        let errno = *libc::__errno_location();
        libc::write(WAKE.load(Ordering::SeqCst), std::ptr::addr_of!(byte).cast(), 1);
        *libc::__errno_location() = errno;
    }
}

/// Do `work` once when SIGTERM comes, then end by it. Called once, at the start; it says in the log when it could not be set up.
pub fn on_term(work: impl FnOnce() + Send + 'static) {
    let mut ends = [0i32; 2];
    // SAFETY: `ends` holds two descriptors when `pipe2` returns 0.
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return tracing::warn!("No last save when the shell is ended by a signal: no pipe");
    }
    // SAFETY: the reading end was just made and nobody else has it.
    let read = unsafe { OwnedFd::from_raw_fd(ends[0]) };
    WAKE.store(ends[1], Ordering::SeqCst);
    // SAFETY: always succeeds.
    OURS.store(unsafe { libc::getpid() }, Ordering::SeqCst);
    let waits = std::thread::Builder::new().name("last-words".into()).spawn(move || {
        let mut byte = 0u8;
        // SAFETY: one byte is read into `byte`.
        while unsafe { libc::read(read.as_raw_fd(), std::ptr::addr_of_mut!(byte).cast(), 1) } != 1 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return;
            }
        }
        tracing::info!("Told to end; saving first");
        work();
        // SAFETY: back to what the signal does by default, and sent to this process again.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::kill(libc::getpid(), libc::SIGTERM);
        }
    });
    if waits.is_ok() {
        // SAFETY: `told` only writes to a pipe.
        unsafe { libc::signal(libc::SIGTERM, told as *const () as libc::sighandler_t) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn told_to_end_it_does_its_last_work_and_ends_by_the_signal() {
        use std::os::unix::process::ExitStatusExt;
        const ROLE: &str = "YANTRIK_LAST_WORDS_TEST";
        if let Some(file) = std::env::var_os(ROLE) {
            super::on_term(move || std::fs::write(file, "saved").unwrap());
            // SAFETY: this process's own id.
            unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
            std::thread::sleep(std::time::Duration::from_secs(20));
            std::process::exit(3);
        }
        let file = std::env::temp_dir().join(format!("last-words-{}", std::process::id()));
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "last_words::tests::told_to_end_it_does_its_last_work_and_ends_by_the_signal"])
            .env(ROLE, &file)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(ended.signal(), Some(libc::SIGTERM), "{ended:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "saved");
        let _ = std::fs::remove_file(&file);
    }
}
