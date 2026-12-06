//! One answer to "this child dies when the shell does" (#1540).
//!
//! A child that outlives its parent is reparented to init and nothing ever collects it: the
//! shell left forty-six `network-service` and sixty-four `pactl subscribe` processes behind,
//! one per start, before every spawn site shared this.
//!
//! `PR_SET_PDEATHSIG` asks the kernel to signal the child when its parent *thread* exits (not
//! the process), so call this for a child spawned from a thread that never exits: main, or a
//! dedicated watcher or spawner thread. Not tokio's blocking pool, whose idle threads exit after
//! ten seconds, and not a thread made per call: either takes the child with it when it ends.

use std::process::Command;

/// SIGTERM when the spawning thread ends: the child gets to shut down.
pub fn die_with_parent(command: &mut Command) {
    die_with_parent_signal(command, Signal::Term);
}

/// The signal the kernel sends the child when its parent thread ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Asks the child to end; it may clean up.
    Term,
    /// Ends the child at once; for a child that starts helpers of its own, with a process group.
    Kill,
}

/// [`die_with_parent`] with the signal chosen.
#[cfg(target_os = "linux")]
pub fn die_with_parent_signal(command: &mut Command, signal: Signal) {
    use std::os::unix::process::CommandExt;

    let signal = match signal {
        Signal::Term => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    } as libc::c_ulong;
    // The parent as it is now: the check below needs it from before the fork.
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: the closure runs between fork and exec, where only async-signal-safe calls are
    // allowed. `prctl`, `getppid` and `_exit` are, and nothing here allocates.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, signal, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // The race: if the parent died between the fork and the prctl, the signal was never
            // armed and will not come. Its child is no longer ours, and nobody would stop this
            // one, so it does not start.
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

/// Nothing to arm off Linux; the child is not tied to the parent.
#[cfg(not(target_os = "linux"))]
pub fn die_with_parent_signal(_command: &mut Command, _signal: Signal) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const PID_FILE: &str = "YANTRIK_CHILD_LIFETIME_PID_FILE";

    fn gone(pid: i32) -> bool {
        // A zombie still answers kill(0); /proc says whether it has ended.
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| s.rsplit(')').next().unwrap_or("").trim_start().starts_with(['Z', 'X']))
            .unwrap_or(true)
    }

    #[test]
    fn a_child_ends_with_the_process_that_started_it() {
        let dir = std::env::temp_dir().join(format!("yantrik-child-lifetime-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("child.pid");
        let _ = std::fs::remove_file(&pid_file);
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child_lifetime::tests::parent", "--ignored", "--test-threads=1"])
            .env(PID_FILE, &pid_file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|t| t.trim().parse::<i32>().ok()) {
                break pid;
            }
            assert!(Instant::now() < deadline, "the parent never started its child");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!gone(pid), "the child runs while its parent does");
        parent.kill().unwrap();
        parent.wait().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !gone(pid) {
            assert!(Instant::now() < deadline, "child {pid} outlived the parent that was killed");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The parent the test above kills: starts a child and waits to be killed.
    #[test]
    #[ignore = "run by a_child_ends_with_the_process_that_started_it, as the parent it kills"]
    fn parent() {
        let Some(pid_file) = std::env::var_os(PID_FILE) else { return };
        let mut command = Command::new("sleep");
        command.arg("60");
        die_with_parent(&mut command);
        let mut child = command.spawn().unwrap();
        std::fs::write(pid_file, child.id().to_string()).unwrap();
        std::thread::sleep(Duration::from_secs(60));
        let _ = child.wait();
    }
}
