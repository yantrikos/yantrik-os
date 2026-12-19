//! A line to the shell handed down at spawn, for an app that runs in a pid namespace of its own.
//!
//! An app a Mind opens runs under bwrap's `--unshare-pid` (deliberately: it keeps `/proc/<pid>/root`
//! of a host process from showing the hidden workshops). Inside it the kernel names the shell, a
//! host process, as pid 0 in `SO_PEERCRED`, so [`crate::owner::must_be_the_shell`] refuses it and
//! no reach, grant, `made` or `unasked` call could be made. The shell therefore makes a connected
//! socket pair at spawn, keeps one end and serves it like `app-shell`, and hands the other to the
//! app as an inherited fd named in `YANTRIK_SHELL_FD`. Only the parent could have set that, so the
//! fd is the shell by construction; nothing about the peer is loosened.
//!
//! The app takes the fd over once, early ([`adopt`], called from the framework's `run`): it is
//! checked to be a stream socket, copied close-on-exec above the range a child could guess, and the
//! inherited number is closed, so nothing the app spawns (the Terminal's `bash -i` in its own
//! bwrap) holds a line to the shell. The variable is removed too. An fd that is named but is not a
//! socket, or is closed, leaves the channel *broken*: every call refuses with a sentence and never
//! falls back to dialling `app-shell` unchecked. With no variable nothing changes: the person's
//! own apps dial `app-shell` and check the peer.

use std::sync::{Mutex, OnceLock};

/// The variable the shell names the fd in.
pub const ENV: &str = "YANTRIK_SHELL_FD";

/// The lowest descriptor number the shell's copy of the child's end gets: high, so nothing std or
/// the Browser's pipe (3 and 4) holds at spawn is on it. The child inherits it under this very
/// number, which the variable names; there is no `dup2` onto a fixed slot to clobber anything.
const HIGH: i32 = 100;

/// Make a connected pair for an app about to be spawned: the child's end is inherited by `command`
/// under the number named in [`ENV`], and the shell's end is returned with the parent's copy of the
/// child's end, which must stay alive until the spawn is over and then be dropped (the shell must
/// not hold both ends). Both ends are close-on-exec in this process; only the child's, in the
/// child, is not.
pub fn hand_down(command: &mut std::process::Command) -> std::io::Result<(std::os::unix::net::UnixStream, std::os::fd::OwnedFd)> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    let (mine, original) = std::os::unix::net::UnixStream::pair()?;
    // SAFETY: plain fcntl on an fd we own.
    let high = unsafe { libc::fcntl(original.as_raw_fd(), libc::F_DUPFD_CLOEXEC, HIGH) };
    if high < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `high` is a new fd and ours.
    let theirs = unsafe { OwnedFd::from_raw_fd(high) };
    drop(original);
    command.env(ENV, high.to_string());
    // SAFETY: only fcntl (async-signal-safe) between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let flags = libc::fcntl(high, libc::F_GETFD);
            if flags < 0 || libc::fcntl(high, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok((mine, theirs))
}

/// What this process was handed.
pub enum Handed {
    /// No channel: dial `app-shell` and check the peer.
    Nothing,
    /// The channel. One socket pair is one connection, so calls take turns.
    Channel(Mutex<Option<std::os::unix::net::UnixStream>>),
    /// A channel was named and cannot be used; the sentence says why.
    Broken(String),
}

static HANDED: OnceLock<Handed> = OnceLock::new();

/// Take the handed-down fd over, once. Safe to call again; the first call decides.
pub fn adopt() {
    HANDED.get_or_init(|| {
        let value = std::env::var(ENV).ok();
        if value.is_some() {
            // So nothing this process starts is told there is a channel.
            std::env::remove_var(ENV);
        }
        take(value.as_deref())
    });
}

/// What this process holds (adopting first if nobody has).
pub fn handed() -> &'static Handed {
    adopt();
    HANDED.get().expect("adopted")
}

/// Whether a channel was handed down (usable or not).
pub fn is_handed() -> bool {
    !matches!(handed(), Handed::Nothing)
}

/// [`adopt`]'s decision for a value of the variable: pure but for the fd it names.
pub fn take(value: Option<&str>) -> Handed {
    let Some(value) = value else { return Handed::Nothing };
    let Ok(fd) = value.trim().parse::<i32>() else {
        return Handed::Broken(format!("the shell's channel is named `{value}`, which is not a descriptor, so nothing was sent to the shell"));
    };
    if fd < 3 {
        return Handed::Broken(format!("the shell's channel is named as descriptor {fd}, which is not one the shell hands down, so nothing was sent to the shell"));
    }
    // SAFETY: fstat and fcntl on a number we were told; a closed one fails, never misbehaves.
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &mut st) != 0 {
            return Handed::Broken(format!("the shell's channel (descriptor {fd}) is closed, so nothing was sent to the shell"));
        }
        if st.st_mode & libc::S_IFMT != libc::S_IFSOCK {
            // Not ours to close: it is whatever the number is.
            return Handed::Broken(format!("the shell's channel (descriptor {fd}) is not a socket, so nothing was sent to the shell"));
        }
        let mut ty: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, &mut ty as *mut _ as *mut _, &mut len) != 0 || ty != libc::SOCK_STREAM {
            return Handed::Broken(format!("the shell's channel (descriptor {fd}) is not a stream socket, so nothing was sent to the shell"));
        }
        let high = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 100);
        if high < 0 {
            return Handed::Broken(format!("the shell's channel (descriptor {fd}) could not be kept ({}), so nothing was sent to the shell", std::io::Error::last_os_error()));
        }
        // The inherited number goes: a child forked without exec finds nothing at it.
        libc::close(fd);
        use std::os::fd::FromRawFd;
        Handed::Channel(Mutex::new(Some(std::os::unix::net::UnixStream::from_raw_fd(high))))
    }
}

/// Write `line` and read one answer line over the channel, with both bounded by `timeout`.
/// Calls take turns. Any failure ends the channel: a late answer would otherwise be read as the next
/// call's.
pub fn exchange(handed: &Handed, line: &str, timeout: std::time::Duration) -> Result<String, String> {
    use std::io::{BufRead, Write};
    let channel = match handed {
        Handed::Channel(channel) => channel,
        Handed::Broken(why) => return Err(why.clone()),
        Handed::Nothing => return Err("no channel to the shell was handed down".into()),
    };
    let mut held = channel.lock().unwrap_or_else(|e| e.into_inner());
    let Some(stream) = held.as_ref() else {
        return Err("the channel to the shell has ended, so nothing was sent to the shell".into());
    };
    let result = (|| {
        stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        let mut writer = stream;
        writer.write_all(line.as_bytes()).map_err(|e| format!("write: {e}"))?;
        let mut answer = String::new();
        std::io::BufReader::new(stream).read_line(&mut answer).map_err(|e| format!("read: {e}"))?;
        if answer.is_empty() {
            return Err("the shell closed the channel before it answered".to_string());
        }
        Ok(answer)
    })();
    if result.is_err() {
        *held = None;
    }
    result.map_err(|e| format!("the channel to the shell failed ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Write};
    use std::os::fd::{AsRawFd, IntoRawFd};
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_socket_fd_is_taken_over_close_on_exec_and_the_inherited_number_is_closed() {
        let (mine, theirs) = UnixStream::pair().unwrap();
        mine.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        let peer = std::thread::spawn(move || {
            let mut line = String::new();
            let mut r = std::io::BufReader::new(&mine);
            r.read_line(&mut line).unwrap();
            let asked: serde_json::Value = serde_json::from_str(&line).unwrap();
            let out = serde_json::json!({"jsonrpc":"2.0","id":asked["id"],"result":{"said":"hi"}});
            (&mine).write_all(format!("{out}\n").as_bytes()).unwrap();
            // A sibling can reuse the inherited number immediately. EOF after dropping
            // the kept copy proves that no original endpoint was left open.
            assert_eq!(r.read_line(&mut line).unwrap(), 0, "expected EOF after channel drop");
        });
        let raw = theirs.into_raw_fd();
        let handed = take(Some(&raw.to_string()));
        assert!(matches!(handed, Handed::Channel(_)));
        let Handed::Channel(c) = &handed else { unreachable!() };
        let kept = c.lock().unwrap().as_ref().unwrap().as_raw_fd();
        assert!(kept >= HIGH && kept != raw, "the channel must move to a fresh high descriptor");
        // SAFETY: handed still owns the stream.
        let flags = unsafe { libc::fcntl(kept, libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0, "nothing the app starts inherits it");
        let line = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"m\",\"params\":{}}\n";
        let said = exchange(&handed, line, std::time::Duration::from_secs(2)).unwrap();
        assert!(said.contains("\"hi\""), "{said}");
        drop(handed);
        peer.join().unwrap();
    }

    #[test]
    fn nothing_named_is_nothing_handed() {
        assert!(matches!(take(None), Handed::Nothing));
    }

    #[test]
    fn an_fd_that_is_not_a_socket_or_is_closed_refuses_with_a_sentence() {
        let file = std::fs::File::open("/dev/null").unwrap();
        let broken = take(Some(&file.as_raw_fd().to_string()));
        let Handed::Broken(why) = &broken else { panic!("a file is not a channel") };
        assert!(why.contains("not a socket"), "{why}");
        assert!(file.metadata().is_ok(), "a rejected file stays with its owner");
        // Never hand take() a recently closed number: it might already name another
        // test's stream. The maximum signed int is outside the allocatable fd range.
        let closed = take(Some(&i32::MAX.to_string()));
        assert!(matches!(&closed, Handed::Broken(why) if why.contains("closed")));
        assert!(matches!(take(Some("abc")), Handed::Broken(_)));
        assert!(matches!(take(Some("1")), Handed::Broken(_)));
        // Broken stays broken: the answer to a call is the sentence, nothing is dialled.
        let err = exchange(&closed, "x\n", std::time::Duration::from_secs(1)).unwrap_err();
        assert!(err.contains("closed"), "{err}");
    }

    #[test]
    fn a_failed_call_ends_the_channel_so_a_late_answer_is_never_the_next_ones() {
        let (mine, theirs) = UnixStream::pair().unwrap();
        let handed = take(Some(&theirs.into_raw_fd().to_string()));
        let err = exchange(&handed, "x\n", std::time::Duration::from_millis(50)).unwrap_err();
        assert!(err.contains("failed"), "{err}");
        drop(mine);
        assert!(exchange(&handed, "x\n", std::time::Duration::from_millis(50)).unwrap_err().contains("ended"));
    }
}

#[cfg(test)]
mod spawn_tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    /// The child is handed the line, under the number the variable names, and it reaches the shell's end.
    #[test]
    fn the_child_holds_the_line_and_answers_over_it() {
        let script = r#"
            fd=$YANTRIK_SHELL_FD
            [ -n "$fd" ] || exit 3
            read -r line <&$fd || exit 4
            echo "heard:$line" >&$fd
        "#;
        let mut command = std::process::Command::new("bash");
        command.args(["-c", script]);
        let (mine, theirs) = hand_down(&mut command).unwrap();
        let mut child = command.spawn().unwrap();
        drop(theirs);
        use std::io::{BufRead, Write};
        (&mine).write_all(b"ping\n").unwrap();
        let mut said = String::new();
        std::io::BufReader::new(&mine).read_line(&mut said).unwrap();
        assert_eq!(said.trim(), "heard:ping");
        assert!(child.wait().unwrap().success());
        let _: &UnixStream = &mine;
    }

    /// After the app adopts the line, a program it starts (the Terminal's `bash -i`) holds no socket
    /// of it: the inherited number is closed and the kept copy is close-on-exec.
    #[test]
    fn a_program_the_app_starts_holds_no_line_to_the_shell() {
        use std::os::fd::IntoRawFd;
        let (mine, theirs) = UnixStream::pair().unwrap();
        let raw = theirs.into_raw_fd();
        let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(format!("/proc/self/fd/{raw}")).unwrap());
        let handed = take(Some(&raw.to_string()));
        assert!(matches!(handed, Handed::Channel(_)));
        let listing = std::process::Command::new("sh").args(["-c", "for f in /proc/self/fd/*; do readlink \"$f\"; done"]).output().unwrap();
        let held = String::from_utf8_lossy(&listing.stdout);
        assert!(!held.contains(&format!("socket:[{inode}]")), "the child holds the shell's channel: {held}");
        drop(mine);
    }

    /// The shell keeps neither end open across an exec of anything else it starts.
    #[test]
    fn the_shell_holds_both_ends_close_on_exec() {
        let mut command = std::process::Command::new("true");
        let (mine, theirs) = hand_down(&mut command).unwrap();
        use std::os::fd::AsRawFd;
        for fd in [mine.as_raw_fd(), theirs.as_raw_fd()] {
            assert!(unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC != 0);
        }
    }
}

/// A client in a pid namespace of its own, where `SO_PEERCRED` cannot name the shell, gets the
/// reach answer over the handed-down channel.
#[cfg(test)]
mod pid_namespace {
    use super::*;
    use crate::server::{PeerCred, ServiceHandler};
    use std::sync::Arc;

    const PROBE: &str = "YANTRIK_SHELL_CHANNEL_PROBE";

    struct Shell;
    impl ServiceHandler for Shell {
        fn service_id(&self) -> &str {
            "app-shell"
        }
        fn handle(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, yantrik_ipc_contracts::email::ServiceError> {
            unreachable!("served with the peer")
        }
        fn handle_from(&self, method: &str, params: serde_json::Value, peer: Option<PeerCred>) -> Result<serde_json::Value, yantrik_ipc_contracts::email::ServiceError> {
            assert_eq!(method, "app.act");
            assert_eq!(params["action"], "reach_of");
            assert!(peer.is_some_and(|p| p.pid == 4242), "the shell names the child it spawned: {peer:?}");
            Ok(serde_json::json!({"result": {"reach": null, "agent": "pi"}}))
        }
    }

    /// The probe's side: only runs when the parent test started it in the namespace.
    #[test]
    fn probe_asks_the_shell_for_a_reach() {
        if std::env::var_os(PROBE).is_none() {
            return;
        }
        assert!(is_handed(), "the channel was handed down");
        let held = crate::reach::held_of(Some("a-token")).expect("the shell answered over the channel");
        assert!(held.tokened && held.agent.as_deref() == Some("pi"), "{held:?}");
    }

    #[test]
    fn a_client_in_a_fresh_pid_namespace_gets_the_reach_answer_over_the_channel() {
        if std::env::var_os(PROBE).is_some() {
            return;
        }
        let unshare = ["/usr/bin/unshare", "/bin/unshare"].into_iter().find(|p| std::path::Path::new(p).exists());
        let Some(unshare) = unshare else { return eprintln!("skipped: no unshare on this machine") };
        let me = std::env::current_exe().unwrap();
        let mut command = std::process::Command::new(unshare);
        command
            .args(["--user", "--map-root-user", "--pid", "--fork", "--kill-child"])
            .arg(&me)
            .args(["--exact", "shell_channel::pid_namespace::probe_asks_the_shell_for_a_reach", "--nocapture", "--test-threads=1"])
            .env(PROBE, "1");
        let (mine, theirs) = hand_down(&mut command).unwrap();
        command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) => return eprintln!("skipped: unshare could not start ({e})"),
        };
        drop(theirs);
        crate::server::serve_stream(mine, Arc::new(Shell), PeerCred { pid: 4242, uid: 0, gid: 0, the_mind: false }).unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        if !said.contains("probe_asks_the_shell_for_a_reach") {
            // `unshare` refused (this machine allows no user or pid namespaces): the probe never ran.
            return eprintln!("skipped: the probe did not start in a pid namespace here: {}", String::from_utf8_lossy(&out.stderr));
        }
        assert!(out.status.success(), "the probe in the pid namespace failed:\n{said}");
    }
}
