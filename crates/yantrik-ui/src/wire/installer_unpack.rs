//! The long part of an install, done by every core at once.
//!
//! Copying the live system was one `rsync` reading the compressed image through the kernel: one core
//! at 100%, three waiting, 4 min 20 s of a 6 min install on four cores (25 Dec 2026, a fresh install
//! of 4761). `unsquashfs` unpacks the same image with every core. The `rsync` that did the whole job
//! still runs after it, with the same arguments, and makes the disk equal to the running system: what
//! the live session changed, added or removed arrives as before, and a disk that was unpacked badly
//! or not at all is filled as before. So the result is the old one; only the waiting is shorter.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use super::installer::sudo_write;

const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The image the live system runs from.
const IMAGE: &str = "/run/live/medium/live/filesystem.squashfs";

/// In the installed /boot: how the installer's own disc knows a Yantrik OS is on this computer, and
/// starts that instead of installing again (build-debian-iso.sh reads the same name).
pub const ON_THIS_DISK: &str = "yantrik-on-this-disk";

/// What belongs to the running machine and never to the disk. The EFI partition is mounted at
/// /boot/efi, and installed into a partition it is shared with macOS or Windows: only
/// installer_boot.rs writes to it (GRUB and the \EFI\BOOT set).
const NOT_COPIED: [&str; 9] = ["proc", "sys", "dev", "run", "tmp", "mnt", "live", "cdrom", "boot/efi"];

/// Unpack the image onto the disk, saying how far it is (0 to 100). Whether it all arrived: when not
/// (no image, no unsquashfs, an error on the way) the copy after it does the whole job.
pub fn unpack_image(mount_dir: &str, percent: &dyn Fn(i32)) -> bool {
    if !Path::new(IMAGE).is_file() {
        tracing::warn!("Installer: {IMAGE} is not there; copying the running system file by file");
        return false;
    }
    let child = Command::new("sudo")
        .arg("unsquashfs")
        .args(unsquash_args(mount_dir))
        .env("PATH", PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            tracing::warn!(error = %e, "Installer: unsquashfs did not start; copying file by file");
            return false;
        }
    };
    if let Some(mut out) = child.stdout.take() {
        let (mut buf, mut word) = ([0u8; 1024], String::new());
        while let Ok(n @ 1..) = out.read(&mut buf) {
            for &byte in &buf[..n] {
                if byte.is_ascii_whitespace() {
                    if let Some(p) = percent_word(&word) {
                        percent(p);
                    }
                    word.clear();
                } else {
                    word.push(byte as char);
                }
            }
        }
    }
    match child.wait() {
        Ok(status) if status.success() => true,
        other => {
            tracing::warn!(?other, "Installer: unsquashfs did not finish; the copy after it does the rest");
            false
        }
    }
}

/// `unsquashfs`'s arguments: over the mounted disk, without what belongs to the running machine, and
/// with small queues, because the live system runs from memory too (256 MB each by default).
fn unsquash_args(mount_dir: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-f", "-quiet", "-percentage", "-data-queue", "64", "-frag-queue", "64", "-excludes", "-d"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.push(mount_dir.to_string());
    args.push(IMAGE.to_string());
    args.extend(NOT_COPIED.iter().map(|d| format!("{d}/*")));
    args
}

/// `rsync` and its arguments, all but from and to (the program too: it was once left out, and `sudo` got
/// the arguments). After an unpacked image it also takes away what the live
/// session removed. Two things that are not in the image stay: ext4's own lost+found, and /boot/efi, which is
/// the mounted EFI partition (removing its folder failed the whole install, 25 Dec 2026).
pub fn rsync(unpacked: bool) -> Vec<String> {
    let mut args: Vec<String> =
        ["rsync", "-aAXH", "--info=progress2", "--no-inc-recursive"].iter().map(|s| s.to_string()).collect();
    args.extend(NOT_COPIED.iter().map(|d| format!("--exclude=/{d}/*")));
    if unpacked {
        args.extend(["--delete", "--exclude=lost+found", "--exclude=/boot/efi"].map(String::from));
    }
    args
}

/// One word of `-percentage`: a number from 0 to 100, and nothing else.
fn percent_word(word: &str) -> Option<i32> {
    word.parse::<i32>().ok().filter(|p| (0..=100).contains(p))
}

/// The start-up image is not made again while this is held: `update-initramfs`'s own switch, in the
/// installed system.
pub struct Held(Option<(String, String)>);

pub fn hold_initramfs(mount_dir: &str) -> Held {
    let path = format!("{mount_dir}/etc/initramfs-tools/update-initramfs.conf");
    let Ok(was) = std::fs::read_to_string(&path) else { return Held(None) };
    let held = "update_initramfs=no\nbackup_initramfs=no\n";
    // Half written or not written at all: put back what was there, and go on without the hold.
    if sudo_write(&path, held).is_err() {
        let _ = sudo_write(&path, &was);
        return Held(None);
    }
    Held(Some((path, was)))
}

impl Held {
    /// Give the switch back, and see that it is back: with it still off the last step would make
    /// nothing, and the machine would start from an image made for the live system.
    pub fn release(self) -> Result<(), String> {
        let Some((path, was)) = self.0 else { return Ok(()) };
        sudo_write(&path, &was)?;
        match std::fs::read_to_string(&path) {
            Ok(now) if now == was => Ok(()),
            _ => Err(format!("{path} could not be put back")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_leave_the_running_machines_folders_and_the_shared_efi_partition_alone() {
        let unsquash = unsquash_args("/mnt/x");
        let rsync = rsync(true);
        for d in ["proc", "sys", "dev", "run", "tmp", "mnt", "live", "cdrom", "boot/efi"] {
            assert!(unsquash.contains(&format!("{d}/*")), "{d}: {unsquash:?}");
            assert!(rsync.contains(&format!("--exclude=/{d}/*")), "{d}: {rsync:?}");
        }
    }

    #[test]
    fn the_copy_is_the_old_one_and_takes_away_only_after_an_unpacked_image() {
        let old = [
            "rsync", "-aAXH", "--info=progress2", "--no-inc-recursive", "--exclude=/proc/*", "--exclude=/sys/*", "--exclude=/dev/*",
            "--exclude=/run/*", "--exclude=/tmp/*", "--exclude=/mnt/*", "--exclude=/live/*", "--exclude=/cdrom/*",
            "--exclude=/boot/efi/*",
        ];
        assert_eq!(rsync(false), old);
        let after = rsync(true);
        assert_eq!(&after[..old.len()], old);
        assert_eq!(&after[old.len()..], ["--delete", "--exclude=lost+found", "--exclude=/boot/efi"]);
    }

    #[test]
    fn the_image_goes_onto_the_mounted_disk_and_nowhere_else() {
        let args = unsquash_args("/mnt/yantrik-install");
        let d = args.iter().position(|a| a == "-d").unwrap();
        assert_eq!(args[d + 1], "/mnt/yantrik-install");
        assert_eq!(args[d + 2], IMAGE, "what follows the image is what is left out");
        assert!(args[..d].iter().any(|a| a == "-excludes"), "without it the list would be all that is unpacked");
    }

    #[test]
    fn only_a_percentage_moves_the_bar() {
        for (word, want) in [("0", Some(0)), ("42", Some(42)), ("100", Some(100)), ("101", None), ("-1", None), ("", None), ("61651", None), ("inodes", None)] {
            assert_eq!(percent_word(word), want, "{word}");
        }
    }

    /// The disc's menu and the installer must agree on the name, or the disc installs again.
    #[test]
    fn the_discs_menu_looks_for_the_name_the_installer_writes() {
        let build = include_str!("../../../../deploy/yantrik-os/build-debian-iso.sh");
        assert!(build.contains(&format!("/{ON_THIS_DISK}")));
    }
}
