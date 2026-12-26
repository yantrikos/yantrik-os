"""Unprivileged fake machine, real files, GRUB syntax and compressed cpio."""
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import quiet_keys_update as q

HERE = Path(__file__).resolve().parent
QUIET = (HERE / "boot-unlock/quiet-keys").read_bytes()
MENU = """set default="0"
menuentry 'Yantrik OS' --class linux {
    search --fs-uuid --set=root abc
    linux /vmlinuz-k root=/dev/mapper/yantrik-root ro splash
    initrd /intel-ucode.img /initrd.img-k
}
submenu 'More' {
    menuentry 'Recovery' {
        echo hello
    }
}
"""
MEMBERS = ("etc/plymouth/plymouthd.conf", "usr/lib/yantrik/boot-unlock/askpass", "usr/sbin/cryptsetup", "usr/lib/cryptsetup/askpass",
           "usr/bin/loadkeys", "usr/bin/plymouth", "usr/sbin/plymouthd", "usr/lib/x/plymouth/script.so",
           "usr/lib/x/plymouth/label-pango.so", "etc/console-setup/cached_de.kmap", "cryptroot/crypttab",
           "scripts/local-bottom/yantrik-unlock", "usr/share/plymouth/themes/yantrik/yantrik.script",
           "usr/share/plymouth/themes/yantrik/field.png", *q.SCRIPTS)
STEPS = ("backup", "menu", "build", "verify", "journal", "init-top", "panic", "publish-menu", "publish-image")
REAL = q.run


class Cut(BaseException):
    """Like loss of power, bypass Update's ordinary exception cleanup."""


def put(path, data=b"stock\n"):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


class Starts(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.db = self.root / "var/lib/dpkg"
        for name in ("lock", "lock-frontend", "triggers/Unincorp"):
            put(self.db / name, b"")
        for name in ("sys/firmware/efi", "var/tmp", "etc/initramfs-tools/scripts/panic",
                     "etc/initramfs-tools/scripts/init-top"):
            (self.root / name).mkdir(parents=True)
        put(self.root / "proc/sys/kernel/random/boot_id", b"one")
        put(self.root / "etc/default/grub", b"GRUB_DEFAULT=0\n")
        put(self.root / "etc/crypttab", b"yantrik-root UUID=abc none luks,initramfs,keyscript=/usr/lib/yantrik/boot-unlock/askpass\n")
        put(self.root / "usr/share/initramfs-tools/modules", b"### comment\nstock\n")
        self.u = q.Update(self.root, "k", os.getuid())
        self.u.encrypted_root = lambda: True
        put(self.u.menu, MENU.encode())
        put(self.u.boot / "vmlinuz-k")
        for name in ("modules", "initramfs.conf", "update-initramfs.conf"):
            put(self.u.conf / name)
        for name, src in zip(q.STOCK, ("initramfs-hook", "local-bottom")):
            put(self.u.conf / name, (HERE / "boot-unlock" / src).read_bytes())
            (self.u.conf / name).chmod(0o755)
        self.files = self.root / "archive"
        for member in MEMBERS:
            put(self.files / member, b"yantrik-root")
        put(self.files / "etc/plymouth/plymouthd.conf", b"[Daemon]\nTheme=yantrik\n")
        put(self.files / "cryptroot/crypttab", (self.root / "etc/crypttab").read_bytes())
        self.absent = None
        self.status = "installed\n" * 3
        self.builds = 0
        for name in q.SCRIPTS:
            (self.files / name).write_bytes(QUIET)
            (self.files / name).chmod(0o755)
        self.before = b"O" * len(self.archive())
        put(self.u.image, self.before)
        self.enterContext(patch.object(q, "run", self.command))

    def archive(self):
        names = "\n".join(sorted(str(p.relative_to(self.files)) for p in self.files.rglob("*")
                                  if str(p.relative_to(self.files)) != self.absent))
        return gzip.compress(subprocess.check_output(["cpio", "--quiet", "-o", "-H", "newc"],
                                                   cwd=self.files, input=(names + "\n").encode()))

    def command(self, name, *args):
        if name == "dpkg-query":
            if "Conffiles" not in args[-1]:
                return self.status
            h = hashlib.md5(b"stock\n", usedforsecurity=False).hexdigest()
            return "".join(" /etc/initramfs-tools/%s %s\n" % (n, h) for n in ("initramfs.conf", "update-initramfs.conf"))
        if name == "findmnt":
            return "ext4"
        if name == "systemctl":
            return ""
        if name == "mkinitramfs":
            self.builds += 1
            for path in q.SCRIPTS:
                shutil.copy2(args[1] / path, self.files / path)
            args[3].write_bytes(self.archive())
            return ""
        self.assertIn(name, ("unmkinitramfs", "grub-script-check"))
        return REAL(name, *args)

    def original(self):
        self.assertEqual(self.u.image.read_bytes(), self.before)
        self.assertEqual(self.u.menu.read_text(), MENU)
        self.assertFalse(self.u.work.exists())
        self.assertFalse(self.u.stage.exists())
        for n in q.SCRIPTS:
            self.assertFalse((self.u.conf / n).exists())

    def test_failed_operations_undo_the_update(self):
        for name in STEPS:
            with self.subTest(name=name), patch.dict(os.environ, YANTRIK_QUIET_KEYS_FAIL_AT=name):
                with self.assertRaisesRegex(OSError, name):
                    self.u.apply(QUIET)
                self.original()

    def test_power_cut(self):
        for checkpoint in STEPS:
            def cut(name):
                if name == checkpoint:
                    raise Cut()
            with self.subTest(step=checkpoint):
                with patch.object(q, "step", cut), self.assertRaises(Cut):
                    self.u.apply(QUIET)
                trial = checkpoint in ("publish-menu", "publish-image")
                self.assertEqual(self.u.menu.read_text() != MENU, trial)
                if trial:
                    self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
                    self.assertIn("initrd /intel-ucode.img /.yantrik-quiet/previous", self.u.menu.read_text())
                self.assertEqual(self.u.image.read_bytes() != self.before, checkpoint == "publish-image")
                if self.u.work.exists():
                    self.u.boot_id += "x"
                    put(self.root / "proc/cmdline", b"root=/dev/mapper/yantrik-root")
                    self.u.apply(QUIET)
                else:
                    with patch.dict(os.environ, YANTRIK_QUIET_KEYS_FAIL_AT="backup"), self.assertRaises(OSError):
                        self.u.apply(QUIET)
                self.original()

    def test_only_a_confirmed_start_retires_the_previous_entry(self):
        self.u.apply(QUIET)
        for name in q.SCRIPTS:
            p = self.u.conf / name
            self.assertEqual(p.read_bytes(), QUIET)
            self.assertEqual(p.stat().st_mode & 0o777, 0o755)
        menu = self.u.menu.read_text()
        self.assertEqual(menu.count("linux /vmlinuz-k root=/dev/mapper/yantrik-root ro splash"), 2)
        self.assertLess(menu.index("previous start"), menu.index("submenu"))
        self.u.apply(QUIET)
        self.assertTrue(self.u.work.exists())
        self.u.boot_id = "two"
        put(self.root / "proc/cmdline", next(l for l in menu.splitlines() if "quiet_trial=" in l).encode())
        with patch.object(q, "run", side_effect=lambda name, *a: self.command(name, *a) if name != "systemctl"
                          else self.fail_start()), self.assertRaises(OSError):
            self.u.apply(QUIET)
        self.assertTrue(self.u.work.exists())
        self.u.apply(QUIET)
        self.assertFalse(self.u.work.exists())
        self.assertNotEqual(self.u.image.read_bytes(), self.before)
        self.assertEqual(self.u.menu.read_text(), MENU)
        self.u.apply(QUIET)
        self.assertEqual(self.builds, 1)

    def fail_start(self):
        raise OSError()

    def test_each_required_member(self):
        for self.absent in MEMBERS:
            with self.subTest(path=self.absent), self.assertRaises((OSError, q.Skip)):
                self.u.apply(QUIET)
            self.original()

    def test_bad_image_and_wrong_size(self):
        for data in (b"", b"x" * len(self.before), b"x" * (2 * len(self.before))):
            with patch.object(self, "archive", return_value=data), self.assertRaises((q.Skip, subprocess.CalledProcessError)):
                self.u.apply(QUIET)
            self.original()

    def test_skip(self):
        for path, value in (("etc/crypttab", b""), ("sys/class/dmi/id/sys_vendor", b"Apple Inc."),
                            ("etc/initramfs-tools/modules", b"manual"), ("etc/initramfs-tools/hooks/extra", b"edit"),
                            ("etc/initramfs-tools/initramfs.conf", b"manual"), ("boot/grub/grub.cfg", b"no menu")):
            p = self.root / path
            was = p.read_bytes() if p.exists() else None
            put(p, value)
            with self.subTest(path=path), self.assertRaises(q.Skip):
                self.u.apply(QUIET)
            self.assertEqual(p.read_bytes(), value)
            if was is None:
                p.unlink()
            else:
                p.write_bytes(was)
        with patch.object(shutil, "disk_usage") as usage, self.assertRaises(q.Skip):
            usage.return_value.free = 100
            self.u.apply(QUIET)
        (self.root / "sys/firmware/efi").rmdir()
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.original()
        self.assertEqual(self.builds, 0)

    def test_session_cleanup_never_starts_an_update(self):
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 0)
        self.original()

    def test_staging_collision_and_changed_menu_are_preserved(self):
        self.u.stage.mkdir(mode=0o700)
        put(self.u.stage / "someone-elses")
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertTrue((self.u.stage / "someone-elses").is_file())
        (self.u.stage / "someone-elses").unlink()
        self.u.apply(QUIET)
        self.u.menu.write_text("# changed by the administrator\n" + self.u.menu.read_text())
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertTrue(self.u.menu.read_text().startswith("# changed"))
        self.assertTrue((self.u.work / "previous").is_file())

    def test_symlink_or_changed_hook_is_left_alone(self):
        hook = self.u.conf / "hooks/yantrik-unlock"
        hook.write_bytes(b"custom")
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertEqual(hook.read_bytes(), b"custom")
        hook.unlink()
        hook.symlink_to(HERE / "boot-unlock/initramfs-hook")
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertTrue(hook.is_symlink())
        self.original()

    def test_lock_contention(self):
        for name in ("lock", "lock-frontend"):
            child = subprocess.Popen(["python3", "-c",
                "import fcntl,sys; f=open(sys.argv[1],'r+'); fcntl.lockf(f,fcntl.LOCK_EX); "
                "print('ready',flush=True); input()", self.db / name], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            with child:
                self.assertEqual(child.stdout.readline(), b"ready\n")
                try:
                    with self.assertRaisesRegex(q.Skip, q.BUSY), q.package_locks(self.db):
                        self.fail()
                finally:
                    child.communicate(input=b"\n")

    def test_pending_and_busy(self):
        with q.package_locks(self.db):
            for name in ("lock", "lock-frontend"):
                r = subprocess.run(["python3", "-c", "import fcntl,sys; f=open(sys.argv[1],'r+'); "
                                    "fcntl.lockf(f,fcntl.LOCK_EX|fcntl.LOCK_NB)", self.db / name],
                                   stderr=subprocess.PIPE)
                self.assertIn(b"BlockingIOError", r.stderr)
        self.status = "installed\ntriggers-pending update-initramfs\ninstalled\n"
        with self.assertRaisesRegex(q.Skip, q.BUSY), q.package_locks(self.db):
            self.fail()
        self.status = "installed\n" * 3
        put(self.db / "triggers/Unincorp")
        with self.assertRaisesRegex(q.Skip, q.BUSY), q.package_locks(self.db):
            self.fail()


if __name__ == "__main__":
    unittest.main()
