//! The socket the shell reads gestures from, in the person's runtime directory.
//!
//! * the directory is created `0700` and checked to be ours; the socket is `0600`, so another user
//!   cannot even connect;
//! * a connection is also checked by the kernel's word on who is on the other end
//!   (`SO_PEERCRED`) and dropped unless it is the same user, in case a path is ever shared;
//! * there is **one** control channel, held by the shell. Live capture takes it only as an fd the
//!   shell inherited to the service (`--control-fd`): no path, so no other process of the same user
//!   can switch the camera on or keep it on. A second connection to a bound socket is dropped;
//! * when the channel closes or a write to it fails, gesture mode is off;
//! * the only things written to it are [`Gesture::wire`] and [`Status::wire`] (the camera's
//!   open/failed/closed); the only thing read from it is a `{"mode":"on"|"off"}` line. There is no
//!   function here that takes a frame or a landmark.

use crate::service::{Mode, Sink, Status};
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

/// The one channel the shell controls the service by. It is exclusive: there is at most one, and
/// when it is gone (closed, or a write to it fails) gesture mode is off.
///
/// Two ways to get it:
/// * [`Hub::from_control`]: a socket pair the shell made when it started the service, handed down
///   as an inherited fd (`--control-fd`). There is no path, so no other process can reach it. This
///   is the only way live capture is allowed;
/// * [`Hub::bind`]: a socket in the runtime directory whose first connection becomes the control
///   channel and whose other connections are dropped. Any process of the same user can take it
///   first, so it is for development and for replaying recorded streams, never for the camera.
pub struct Hub {
    listener: Option<UnixListener>,
    path: Option<PathBuf>,
    control: Mutex<Option<Control>>,
    /// The control channel was inherited, so when it is lost the service has nobody and ends.
    inherited: bool,
}

struct Control {
    stream: UnixStream,
    buf: Vec<u8>,
}

/// What the control channel said since the last look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Heard {
    /// The last mode a `{"mode":..}` line asked for.
    pub mode: Option<Mode>,
    /// The channel closed or failed: the person is no longer there to be gesturing for.
    pub lost: bool,
}

impl Hub {
    /// The control channel is `stream`, an fd the shell handed down. Nothing is listening.
    pub fn from_control(stream: UnixStream) -> Hub {
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(50)));
        Hub {
            listener: None,
            path: None,
            control: Mutex::new(Some(Control {
                stream,
                buf: Vec::new(),
            })),
            inherited: true,
        }
    }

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
        // The directory is already 0700 and ours, so nobody else can reach the socket in the
        // instant before it is chmod'ed (no process-wide umask is touched: that races other threads).
        let l = UnixListener::bind(path);
        let listener = l.map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        Ok(Hub {
            listener: Some(listener),
            path: Some(path.to_path_buf()),
            control: Mutex::new(None),
            inherited: false,
        })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Is the control channel inherited (and so, once lost, never replaced)?
    pub fn is_inherited(&self) -> bool {
        self.inherited
    }

    pub fn listener_fd(&self) -> Option<RawFd> {
        self.listener.as_ref().map(|l| l.as_raw_fd())
    }

    pub fn control_fd(&self) -> Option<RawFd> {
        self.control
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| c.stream.as_raw_fd())
    }

    pub fn has_control(&self) -> bool {
        self.control.lock().unwrap().is_some()
    }

    /// Accepts one waiting connection. It becomes the control channel only if it is the same user
    /// and nobody holds the channel; every other connection is closed at once. Returns whether
    /// this one was kept.
    pub fn accept(&self) -> bool {
        let Some(l) = &self.listener else {
            return false;
        };
        match l.accept() {
            Ok((s, _)) => {
                if !peer_uid(&s).is_some_and(|u| peer_allowed(u, euid())) {
                    return false; // dropped: not the person
                }
                let mut c = self.control.lock().unwrap();
                if c.is_some() {
                    return false; // dropped: the channel is taken, and a second client cannot share it
                }
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(50)));
                *c = Some(Control {
                    stream: s,
                    buf: Vec::new(),
                });
                true
            }
            Err(_) => false,
        }
    }

    /// Reads what the control channel sent: mode lines only; anything else is ignored. A channel
    /// that closed, failed or sent too much is dropped and reported as `lost`.
    pub fn read_control(&self) -> Heard {
        let mut heard = Heard::default();
        let mut guard = self.control.lock().unwrap();
        let Some(c) = guard.as_mut() else {
            return heard;
        };
        let mut gone = false;
        loop {
            let mut tmp = [0u8; 256];
            c.stream.set_nonblocking(true).ok();
            let r = c.stream.read(&mut tmp);
            c.stream.set_nonblocking(false).ok();
            match r {
                Ok(0) => {
                    gone = true;
                    break;
                }
                Ok(n) => {
                    c.buf.extend_from_slice(&tmp[..n]);
                    if c.buf.len() > 4096 {
                        gone = true; // not a client of ours
                        break;
                    }
                    while let Some(nl) = c.buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = c.buf.drain(..=nl).collect();
                        if let Some(m) = parse_mode(&line) {
                            heard.mode = Some(m);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    gone = true;
                    break;
                }
            }
        }
        if gone {
            *guard = None;
            heard.lost = true;
            heard.mode = Some(Mode::Off);
        }
        heard
    }

    /// Writes one line to the control channel. A failed write ends the channel (and wakes the
    /// service's poll by shutting the socket down), and says so.
    fn write_line(&self, line: &str) -> bool {
        let mut guard = self.control.lock().unwrap();
        let Some(c) = guard.as_mut() else {
            return false;
        };
        if c.stream.write_all(line.as_bytes()).is_ok() {
            return true;
        }
        let _ = c.stream.shutdown(std::net::Shutdown::Both);
        *guard = None;
        false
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
    fn send(&self, g: &Gesture) -> bool {
        self.write_line(&g.wire())
    }
    fn status(&self, s: Status) {
        let _ = self.write_line(&s.wire());
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
}
