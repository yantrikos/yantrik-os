//! Which file systems may be listed for a path, decided without touching the path (#1661).
//!
//! A key press must never reach a network mount, wake an automounter, or wait on a dead share. So the
//! folder is placed by `/proc/self/mountinfo` (local, never hangs) before any call is made on it: the
//! mount with the longest matching mount point decides, and only a type on [`LOCAL`] is listed, every
//! other type, known or not, is refused. Links in the typed path are followed one at a time by hand,
//! each step checked against the mounts first, so `~/nas -> /mnt/nfs` is refused where it points,
//! not where it sits.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// File system types that are on this machine's own disks or memory. A local type can still sit on a
/// network (ext4 on iSCSI or NBD, or on a loop file that lives on NFS): no type name can see that.
pub const LOCAL: [&str; 20] = [
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "tmpfs", "overlay", "zfs", "vfat", "msdos", "exfat", "ntfs", "ntfs3", "bcachefs", "squashfs", "iso9660", "ramfs", "rootfs", "erofs",
];
/// Links followed in one path at most.
const LINKS_MOST: usize = 8;

#[derive(Debug, Clone, Default)]
pub struct Mounts {
    /// (mount point, type), in the order the kernel lists them (later mounts hide earlier ones).
    list: Vec<(PathBuf, String)>,
}

impl Mounts {
    /// The kernel's own list, read now. Empty (so nothing is listed) when it cannot be read.
    pub fn read() -> Mounts {
        Mounts::parse(&String::from_utf8_lossy(&std::fs::read("/proc/self/mountinfo").unwrap_or_default()))
    }

    /// `36 35 98:0 /root /mnt rw,noatime - ext3 /dev/root rw`: the fifth field and the word after ` - `.
    pub fn parse(text: &str) -> Mounts {
        let list = text
            .lines()
            .filter_map(|line| {
                let (before, after) = line.split_once(" - ")?;
                let point = before.split(' ').nth(4)?;
                let fstype = after.split(' ').next()?;
                Some((PathBuf::from(unescape(point)), fstype.to_string()))
            })
            .collect();
        Mounts { list }
    }

    /// For tests: a table of (mount point, type).
    #[cfg(test)]
    pub fn of(list: &[(&str, &str)]) -> Mounts {
        Mounts { list: list.iter().map(|(p, t)| (PathBuf::from(p), t.to_string())).collect() }
    }

    /// The mount that holds `path`: the longest mount point it is under, the last one listed for a tie.
    pub fn holder(&self, path: &Path) -> Option<&(PathBuf, String)> {
        let mut best: Option<&(PathBuf, String)> = None;
        for mount in self.list.iter().filter(|(point, _)| path.starts_with(point)) {
            if best.is_none_or(|b| mount.0.components().count() >= b.0.components().count()) {
                best = Some(mount);
            }
        }
        best
    }

    /// Whether `path` is on a local type.
    pub fn local(&self, path: &Path) -> bool {
        self.holder(path).is_some_and(|(_, t)| LOCAL.contains(&t.as_str()))
    }
}

/// An octal escape (`\040` for a space), as the kernel writes one in a mount point.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let octal = (b[i] == b'\\' && b.len() >= i + 4)
            .then(|| std::str::from_utf8(&b[i + 1..i + 4]).ok().and_then(|o| u8::from_str_radix(o, 8).ok()))
            .flatten();
        match octal {
            Some(c) => {
                out.push(c);
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `path` (absolute) as a real folder on a local mount, or `None`. Every step is checked against the
/// mounts before a call is made on it, links are followed by hand and counted, and a path that does
/// not exist, or is not a folder, is `None`. The only calls made are `lstat` and `readlink`, and only
/// inside a mount already known to be local.
///
/// `reach` is told the mount point of each place the walk is about to go through a link to (the
/// mount of a link's target, before anything is asked of it); it may refuse by returning `false`.
pub fn resolve_local(path: &Path, mounts: &Mounts, reach: &mut dyn FnMut(&Path) -> bool) -> Option<PathBuf> {
    if !path.is_absolute() || !mounts.local(Path::new("/")) {
        return None;
    }
    let mut resolved = PathBuf::from("/");
    let mut pending: VecDeque<OsString> = path.components().filter_map(part).collect();
    let mut links = 0;
    while let Some(name) = pending.pop_front() {
        match name.to_str() {
            Some("..") => {
                resolved.pop();
                continue;
            }
            Some(".") => continue,
            _ => {}
        }
        let next = resolved.join(&name);
        if !mounts.local(&next) {
            return None;
        }
        let meta = std::fs::symlink_metadata(&next).ok()?;
        if meta.file_type().is_symlink() {
            links += 1;
            if links > LINKS_MOST {
                return None;
            }
            let target = std::fs::read_link(&next).ok()?;
            // The place the link leads to is named before any call is made there.
            let leads_to = if target.is_absolute() { target.clone() } else { resolved.join(&target) };
            if let Some((point, _)) = mounts.holder(&leads_to) {
                if !reach(point) {
                    return None;
                }
            }
            if target.is_absolute() {
                resolved = PathBuf::from("/");
            }
            for c in target.components().rev().filter_map(part) {
                pending.push_front(c);
            }
        } else if meta.is_dir() {
            resolved = next;
        } else {
            return None;
        }
    }
    mounts.local(&resolved).then_some(resolved)
}

fn part(c: Component) -> Option<OsString> {
    match c {
        Component::Normal(n) => Some(n.to_os_string()),
        Component::ParentDir => Some("..".into()),
        _ => None,
    }
}
