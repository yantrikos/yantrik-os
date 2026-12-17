//! The socket the shell reads gestures from, in the person's runtime directory.
//!
//! * the directory is created `0700` and checked to be ours; the socket is `0600`, so another user
//!   cannot even connect;
//! * a connection is also checked by the kernel's word on who is on the other end
//!   (`SO_PEERCRED`) and dropped unless it is the same user, in case a path is ever shared;
//! * the only thing written to a client is [`Gesture::wire`]; the only thing read from one is a
//!   `{"mode":"on"|"off"}` line. There is no function here that takes a frame or a landmark.

use crate::service::{Mode, Sink};
use crate::types::Gesture;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// Under the runtime directory (tmpfs, per login), not under a config/data/state/cache root, so
// it is not an entry of frameworks/yantrik-app's paths table.
const RUNTIME_SUBDIR: &str = "yantrik";
const SOCKET_NAME: &str = "gesture.sock";

/// `$XDG_RUNTIME_DIR/yantrik/gesture.sock`
pub fn default_path() -> Result<PathBuf, String> {
    let rt = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or("no XDG_RUNTIME_DIR: there is no private place for the socket")?;
    Ok(Path::new(&rt).join(RUNTIME_SUBDIR).join(SOCKET_NAME))
}

/// May a peer with this user id talk to a service run by `me`?
pub fn peer_allowed(peer_uid: u32, me: u32) -> bool {
    peer_uid == me
}

fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for the call and sized for SO_PEERCRED.
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (r == 0).then_some(cred.uid)
}

fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

struct Client {
    stream: UnixStream,
    buf: Vec<u8>,
}

pub struct Hub {
    listener: UnixListener,
    path: PathBuf,
    clients: Mutex<Vec<Client>>,
}

impl Hub {
    pub fn bind(path: &Path) -> Result<Hub, String> {
        let dir = path.parent().ok_or("a socket path has a directory")?;
        if !dir.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let md = std::fs::metadata(dir).map_err(|e| e.to_string())?;
        if md.uid() != euid() {
            return Err(format!(
                "{} is not ours: refusing to put the socket there",
                dir.display()
            ));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(path);
        // A file made under a private umask, so there is no instant at which it is open to others.
        // SAFETY: umask only changes this process's mask.
        let old = unsafe { libc::umask(0o177) };
        let l = UnixListener::bind(path);
        // SAFETY: restoring the previous mask.
        unsafe { libc::umask(old) };
        let listener = l.map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        Ok(Hub {
            listener,
            path: path.to_path_buf(),
            clients: Mutex::new(Vec::new()),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn listener_fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    pub fn client_fds(&self) -> Vec<RawFd> {
        self.clients
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.stream.as_raw_fd())
            .collect()
    }

    pub fn client_count(&self) -> usize {
        self.clients.lock().unwrap().len()
    }

    /// Accepts one waiting connection, if it is ours. Returns whether one was kept.
    pub fn accept(&self) -> bool {
        match self.listener.accept() {
            Ok((s, _)) => {
                if !peer_uid(&s).is_some_and(|u| peer_allowed(u, euid())) {
                    return false; // dropped: not the person
                }
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(50)));
                self.clients.lock().unwrap().push(Client {
                    stream: s,
                    buf: Vec::new(),
                });
                true
            }
            Err(_) => false,
        }
    }

    /// Reads what waiting clients sent: mode lines only. Anything else is ignored. Clients that
    /// closed are dropped. Returns the last mode asked for, if any.
    pub fn read_clients(&self) -> Option<Mode> {
        let mut asked = None;
        let mut gone = Vec::new();
        let mut cs = self.clients.lock().unwrap();
        for (i, c) in cs.iter_mut().enumerate() {
            let mut tmp = [0u8; 256];
            c.stream.set_nonblocking(true).ok();
            match c.stream.read(&mut tmp) {
                Ok(0) => gone.push(i),
                Ok(n) => {
                    c.buf.extend_from_slice(&tmp[..n]);
                    if c.buf.len() > 4096 {
                        gone.push(i); // not a client of ours
                        continue;
                    }
                    while let Some(nl) = c.buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = c.buf.drain(..=nl).collect();
                        if let Some(m) = parse_mode(&line) {
                            asked = Some(m);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => gone.push(i),
            }
            c.stream.set_nonblocking(false).ok();
        }
        for i in gone.into_iter().rev() {
            cs.remove(i);
        }
        if cs.is_empty() && asked.is_none() {
            // Nobody left to be gesturing for: off.
            return Some(Mode::Off);
        }
        asked
    }
}

fn parse_mode(line: &[u8]) -> Option<Mode> {
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    match v.get("mode")?.as_str()? {
        "on" => Some(Mode::On),
        "off" => Some(Mode::Off),
        _ => None,
    }
}

impl Sink for Hub {
    fn send(&self, g: &Gesture) {
        let line = g.wire();
        let mut cs = self.clients.lock().unwrap();
        cs.retain_mut(|c| c.stream.write_all(line.as_bytes()).is_ok());
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
