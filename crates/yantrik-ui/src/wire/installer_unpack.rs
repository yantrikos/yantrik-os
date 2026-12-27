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

/// What the unpacking left on the disk. Whatever it is, the copy after it does the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpacked {
    /// Nothing: there is no image, or `unsquashfs` did not start.
    Nothing,
    /// It ended with an error: some files are there, whole ones among them.
    Some,
    All,
}

impl Unpacked {
    /// Whether files of the image are on the disk, so that the copy must also take away what the live
    /// session removed. As true after a broken unpacking as after a whole one: a file the live session
    /// had deleted, written before the error, stayed on the disk (Codex's review of #1996).
    pub fn any(self) -> bool {
        self != Unpacked::Nothing
    }
}

/// Unpack the image onto the disk, saying how far it is (0 to 100).
pub fn unpack_image(mount_dir: &str, percent: &dyn Fn(i32)) -> Unpacked {
    if !Path::new(IMAGE).is_file() {
        tracing::warn!("Installer: {IMAGE} is not there; copying the running system file by file");
        return Unpacked::Nothing;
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
            return Unpacked::Nothing;
        }
    };
    if let Some(out) = child.stdout.take() {
        each_new_percent(out, percent);
    }
    match child.wait() {
        Ok(status) if status.success() => Unpacked::All,
        other => {
            tracing::warn!(?other, "Installer: unsquashfs did not finish; the copy after it does the rest");
            Unpacked::Some
        }
    }
}

/// Reads `-percentage`'s output to its end and says each number once, only ever forwards. `unsquashfs` prints it for every block,
/// thousands of times the same: each one went to the log and to the UI thread, which was busy with it for half a core.
fn each_new_percent(mut out: impl Read, percent: &dyn Fn(i32)) {
    let (mut buf, mut word, mut last) = ([0u8; 1024], String::new(), -1);
    while let Ok(n @ 1..) = out.read(&mut buf) {
        for &byte in &buf[..n] {
            if !byte.is_ascii_whitespace() {
                word.push(byte as char);
                continue;
            }
            if let Some(p) = percent_word(&word).filter(|p| *p > last) {
                last = p;
                percent(p);
            }
            word.clear();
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
/// the arguments). When anything was unpacked it also takes away what the live session removed. Two things
/// that are not in the image stay: ext4's own lost+found, and /boot/efi, which is the mounted EFI partition
/// (removing its folder failed the whole install, 25 Dec 2026).
pub fn rsync(unpacked: Unpacked) -> Vec<String> {
    let mut args: Vec<String> =
        ["rsync", "-aAXH", "--info=progress2", "--no-inc-recursive"].iter().map(|s| s.to_string()).collect();
    args.extend(NOT_COPIED.iter().map(|d| format!("--exclude=/{d}/*")));
    if unpacked.any() {
        args.extend(["--delete", "--exclude=lost+found", "--exclude=/boot/efi"].map(String::from));
    }
    args
}

/// Where a person's or a program's settings are. The copy tells files apart by size and time; a setting
/// changed in the live session to the same length, with its old time put back, would stay the image's.
/// These are small, so they are compared by content once more, after the copy.
const SETTINGS: [&str; 3] = ["etc", "root", "home"];

/// `rsync`'s arguments for that: one list for each folder, each from the running system to the disk. Nothing
/// is taken away here: the copy before did that.
pub fn settings_by_content(mount_dir: &str) -> Vec<Vec<String>> {
    SETTINGS.iter().map(|d| vec!["-aAXH".into(), "--checksum".into(), format!("/{d}/"), format!("{mount_dir}/{d}/")]).collect()
}

/// One word of `-percentage`: a number from 0 to 100, and nothing else.
fn percent_word(word: &str) -> Option<i32> {
    word.parse::<i32>().ok().filter(|p| (0..=100).contains(p))
}

/// The start-up image is not made again while this is held: `update-initramfs`'s own switch, in the
/// installed system.
pub struct Held(Option<(String, String)>);

/// `Err`: the switch could neither be set nor put back, and nothing may go on as if it were on: an
/// unencrypted install has no other check of its start-up image.
pub fn hold_initramfs(mount_dir: &str) -> Result<Held, String> {
    let path = format!("{mount_dir}/etc/initramfs-tools/update-initramfs.conf");
    let Ok(was) = std::fs::read_to_string(&path) else { return Ok(Held(None)) };
    let read = |path: &str| std::fs::read_to_string(path).ok();
    hold(path, was, &|path, text| sudo_write(path, text), &read)
}

/// [`hold_initramfs`] with the writing and reading handed in, so that a test can let them fail.
fn hold(
    path: String,
    was: String,
    write: &dyn Fn(&str, &str) -> Result<(), String>,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Held, String> {
    if write(&path, "update_initramfs=no\nbackup_initramfs=no\n").is_ok() {
        return Ok(Held(Some((path, was))));
    }
    // Half written or not written at all: put back what was there, see that it is there, and go on
    // without the hold.
    let _ = write(&path, &was);
    if read(&path).as_deref() == Some(was.as_str()) {
        return Ok(Held(None));
    }
    Err(format!("{path} could not be put back"))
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
        let rsync = rsync(Unpacked::All);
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
        assert_eq!(rsync(Unpacked::Nothing), old);
        // After a broken unpacking as after a whole one: a file the live session deleted may be on the disk.
        for unpacked in [Unpacked::All, Unpacked::Some] {
            let after = rsync(unpacked);
            assert_eq!(&after[..old.len()], old);
            assert_eq!(&after[old.len()..], ["--delete", "--exclude=lost+found", "--exclude=/boot/efi"], "{unpacked:?}");
        }
    }

    #[test]
    fn settings_are_compared_by_content_and_nothing_is_taken_away_there() {
        let passes = settings_by_content("/mnt/x");
        assert_eq!(passes[0], ["-aAXH", "--checksum", "/etc/", "/mnt/x/etc/"]);
        assert_eq!(passes.len(), 3);
        assert!(passes.iter().flatten().all(|a| !a.starts_with("--delete")));
        let copy = include_str!("installer.rs").split_once("fn copy_system(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(copy.contains("installer_unpack::settings_by_content(mount_dir)"), "the installer runs them");
    }

    /// The switch that keeps the start-up image from being made: never left off without a word.
    #[test]
    fn a_hold_that_cannot_be_undone_stops_the_install() {
        use std::cell::RefCell;
        let run = |set_works: bool, set_leaves: &str, back_works: bool| {
            let file = RefCell::new("update_initramfs=yes\n".to_string());
            let first = RefCell::new(true);
            let write = |_: &str, text: &str| {
                let is_first = first.replace(false);
                if is_first {
                    *file.borrow_mut() = if set_works { text.to_string() } else { set_leaves.to_string() };
                    return if set_works { Ok(()) } else { Err("tee".into()) };
                }
                if back_works {
                    *file.borrow_mut() = text.to_string();
                    return Ok(());
                }
                Err("tee".into())
            };
            hold("conf".into(), "update_initramfs=yes\n".into(), &write, &|_| Some(file.borrow().clone())).map(|h| h.0.is_some())
        };
        assert_eq!(run(true, "", true), Ok(true), "held");
        assert_eq!(run(false, "update_initramfs=no\n", true), Ok(false), "written, failed, put back: no hold");
        assert_eq!(run(false, "update_initramfs=yes\n", false), Ok(false), "never written: nothing to put back");
        assert!(run(false, "update_initramfs=no\n", false).is_err(), "switched off and not put back: the install stops");
        assert!(run(false, "", false).is_err());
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
    fn each_percentage_is_said_once_and_only_forwards() {
        let said = std::cell::RefCell::new(Vec::new());
        let out = format!("{}{}{}100\n", "0\n".repeat(3000), "7\n".repeat(900), "6\n8\n8\n61651 inodes\n");
        each_new_percent(out.as_bytes(), &|p| said.borrow_mut().push(p));
        assert_eq!(*said.borrow(), [0, 7, 8, 100]);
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
