//! `boot-key -- <prompt…>`: the prompt asks, we pass what it printed on, and we leave a child behind.
//!
//! The disk always opens, whatever happens here. `askpass` puts a mark down before it calls us and we
//! take it away once the bytes are passed on (or the prompt failed, or nothing was typed). A mark that
//! is still there means that this program did not get that far: `askpass` asks again without it, and
//! never uses it again in this boot.
//!
//! While the person types, nothing limits the prompt. Once it has returned, everything here is bounded
//! by an alarm: before the bytes are passed on it ends us with the mark left; after, with the mark
//! taken and the prompt's own code. The bytes go on first; only then is the child started.

use crate::{child, fault, paths};
use std::ffi::{CString, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::OnceLock;

/// What is held for the key at most; a longer answer is passed on and gets none.
const MAX: usize = 64 * 1024;
/// The code of a program that was stopped before it did its part.
const STOPPED: i32 = 125;

static PASSED: AtomicBool = AtomicBool::new(false);
static PROMPT_CODE: AtomicI32 = AtomicI32::new(0);
static MARK: OnceLock<CString> = OnceLock::new();

extern "C" fn out_of_time(_: libc::c_int) {
    // Async-signal-safe only: unlink and _exit.
    unsafe {
        if PASSED.load(Ordering::Relaxed) {
            if let Some(mark) = MARK.get() {
                libc::unlink(mark.as_ptr());
            }
            libc::_exit(PROMPT_CODE.load(Ordering::Relaxed));
        }
        libc::_exit(STOPPED);
    }
}

/// What the prompt printed, in one place that is wiped when it goes.
struct Typed {
    bytes: Box<[u8; MAX]>,
    len: usize,
    /// More came than fits: it was passed on as it came and gets no key.
    overflowed: bool,
}

impl Drop for Typed {
    fn drop(&mut self) {
        yantrik_boot_key::wipe(&mut self.bytes[..]);
    }
}

fn take_mark_away() {
    let _ = std::fs::remove_file(paths::mark());
}

pub fn run(prompt: &[OsString]) -> i32 {
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let mut out = std::io::stdout().lock();
    let mut child = match Command::new(&prompt[0]).args(&prompt[1..]).stdout(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(e) => {
            take_mark_away();
            return if e.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 };
        }
    };
    let mut typed = Typed { bytes: Box::new([0; MAX]), len: 0, overflowed: false };
    let mut from_prompt = child.stdout.take().expect("piped");
    let mut chunk = Box::new([0u8; 4096]);
    loop {
        let room = MAX - typed.len;
        let n = match from_prompt.read(if typed.overflowed { &mut chunk[..] } else { &mut typed.bytes[typed.len..typed.len + room.min(4096)] }) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if typed.overflowed {
            let _ = out.write_all(&chunk[..n]);
        } else {
            typed.len += n;
            if typed.len == MAX {
                // Perhaps all of it; the next read says. Held back until then.
                let mut probe = [0u8; 1];
                match from_prompt.read(&mut probe) {
                    Ok(1) => {
                        typed.overflowed = true;
                        let _ = out.write_all(&typed.bytes[..typed.len]);
                        let _ = out.write_all(&probe);
                        yantrik_boot_key::wipe(&mut typed.bytes[..]);
                        typed.len = 0;
                    }
                    _ => break,
                }
            }
        }
    }
    yantrik_boot_key::wipe(&mut chunk[..]);
    let code = match child.wait() {
        Ok(status) => {
            use std::os::unix::process::ExitStatusExt;
            status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
        }
        Err(_) => 1,
    };

    // From here on, bounded.
    PROMPT_CODE.store(code, Ordering::Relaxed);
    if let Ok(mark) = CString::new(paths::mark().as_os_str().as_bytes()) {
        let _ = MARK.set(mark);
    }
    unsafe {
        libc::signal(libc::SIGALRM, out_of_time as usize);
        libc::alarm(fault::budget_ms().div_ceil(1000).max(1));
    }
    #[cfg(feature = "fault-injection")]
    if fault::budget_ms() < 1000 {
        let ms = fault::budget_ms();
        let timer = libc::itimerval { it_interval: libc::timeval { tv_sec: 0, tv_usec: 0 }, it_value: libc::timeval { tv_sec: 0, tv_usec: i64::from(ms) * 1000 } };
        unsafe { libc::setitimer(libc::ITIMER_REAL, &timer, std::ptr::null_mut()) };
    }
    fault::at("after-read");

    if !typed.overflowed {
        let _ = out.write_all(&typed.bytes[..typed.len]);
    }
    let _ = out.flush();
    PASSED.store(true, Ordering::Relaxed);
    fault::at("after-pass");
    take_mark_away();

    if code == 0 && !typed.overflowed && typed.len > 0 {
        if let Some(uuid) = std::fs::read_to_string(paths::crypttab()).ok().and_then(|text| yantrik_boot_key::luks_uuid(&text)) {
            child::start(&mut typed.bytes[..typed.len], &uuid);
        }
    }
    code
}
