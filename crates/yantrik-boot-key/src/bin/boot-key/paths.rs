//! Where things are: `askpass`, `local-bottom` and `consume` name the same files.

use std::path::PathBuf;

fn var(name: &str, default: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| default.into()))
}

/// root's 0700 directory on the initramfs's tmpfs.
pub fn run_dir() -> PathBuf {
    var("YANTRIK_UNLOCK_RUN", "/run/yantrik-unlock")
}

/// `askpass` writes it before it calls us, we take it away when our part is done.
pub fn mark() -> PathBuf {
    run_dir().join("boot-key.try")
}

pub fn key_new() -> PathBuf {
    run_dir().join("key.new")
}

pub fn child_pid() -> PathBuf {
    run_dir().join("child.pid")
}

/// The initramfs's own crypttab, which `local-bottom` reads too.
pub fn crypttab() -> PathBuf {
    let root = std::env::var_os("YANTRIK_UNLOCK_INITRD").unwrap_or_default();
    PathBuf::from(root).join("cryptroot/crypttab")
}
