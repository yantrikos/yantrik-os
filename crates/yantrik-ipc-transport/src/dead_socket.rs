//! Test support: a socket file left behind the way a crashed process leaves it.

use std::path::Path;

/// A socket file nobody listens on, as a crashed process leaves it: `bind(2)` and no
/// `listen(2)`. Not `drop(UnixListener::bind(..))`: the other tests of this crate `fork` children
/// that keep a copy of every descriptor open at that instant until they exit, so a listener
/// dropped here can stay alive in a sibling's child and `connect` would then succeed
/// (`Silent`, not `Nobody`). A socket that never listened refuses `connect` whoever holds it.
pub fn bind_without_listening(path: &Path) {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a fresh descriptor, owned at once; the address is built and bound on this stack.
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        assert!(fd >= 0, "socket: {}", std::io::Error::last_os_error());
        let fd = OwnedFd::from_raw_fd(fd);
        let mut addr: libc::sockaddr_un = std::mem::zeroed();
        addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let name = path.as_os_str().as_bytes();
        assert!(name.len() < addr.sun_path.len(), "socket path too long");
        for (slot, byte) in addr.sun_path.iter_mut().zip(name) {
            *slot = *byte as libc::c_char;
        }
        let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
        let bound = libc::bind(std::os::fd::AsRawFd::as_raw_fd(&fd), (&addr as *const libc::sockaddr_un).cast(), len);
        assert_eq!(bound, 0, "bind: {}", std::io::Error::last_os_error());
    }
}
