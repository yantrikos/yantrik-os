"""Unprivileged fake machine, real files, GRUB syntax and compressed cpio."""
import errno
import fcntl
import gzip
import hashlib
import json
import os
import random
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import quiet_keys_update as q

HERE = Path(__file__).resolve().parent
QUIET = (HERE / "boot-unlock/quiet-keys").read_bytes()
MENU = """if [ "$next_entry" ]; then
    set default="${next_entry}"
    set next_entry=
    save_env next_entry
    set boot_once=true
else
    set default="0"
fi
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
source $prefix/custom.cfg
"""
MEMBERS = ("etc/plymouth/plymouthd.conf", "usr/lib/yantrik/boot-unlock/askpass", "usr/sbin/cryptsetup", "usr/lib/cryptsetup/askpass",
           "usr/bin/loadkeys", "usr/bin/plymouth", "usr/sbin/plymouthd", "usr/lib/x/plymouth/script.so",
           "usr/lib/x/plymouth/label-pango.so", "etc/console-setup/cached_de.kmap", "cryptroot/crypttab",
           "scripts/local-bottom/yantrik-unlock", "usr/share/plymouth/themes/yantrik/yantrik.script",
           "usr/share/plymouth/themes/yantrik/field.png", *q.SCRIPTS)
STEPS = ("backup", "menu", "build", "verify", "journal", "init-top", "panic", "publish-menu", "publish-image", "arm")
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
        self.checkpoints = []
        self.u.checkpoint = lambda: self.checkpoints.append("synced")
        put(self.root / "proc/cmdline", b"root=/dev/mapper/yantrik-root")
        put(self.u.menu, MENU.encode())
        REAL("grub-editenv", self.u.env, "create")
        put(self.u.boot / "vmlinuz-k")
        for name in ("modules", "initramfs.conf", "update-initramfs.conf"):
            put(self.u.conf / name)
        for name, src in zip(q.STOCK, ("initramfs-hook", "local-bottom")):
            put(self.u.conf / name, (HERE / "boot-unlock" / src).read_bytes())
            (self.u.conf / name).chmod(0o755)
        self.files = self.root / "archive"
        # Real images dwarf the two scripts. Keep the same 20% guard on these small archives.
        put(self.files / "usr/lib/modules/payload", random.Random(42).randbytes(16384))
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
            if args[0] == "-o":
                for path in q.SCRIPTS:
                    self.assertFalse((self.u.conf / path).exists())
                    (self.files / path).unlink(missing_ok=True)
                args[1].write_bytes(self.archive())
            else:
                for path in q.SCRIPTS:
                    shutil.copy2(args[1] / path, self.files / path)
                args[3].write_bytes(self.archive())
            return ""
        self.assertIn(name, ("unmkinitramfs", "grub-script-check", "grub-editenv"))
        return REAL(name, *args)

    def original(self):
        self.assertEqual(self.u.image.read_bytes(), self.before)
        self.assertEqual(self.u.menu.read_text(), MENU)
        self.assertFalse(self.u.work.exists())
        self.assertFalse(self.u.stage.exists())
        self.assertEqual(self.u.selection(), "")
        self.assertFalse(self.u.custom.exists())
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
                trial = checkpoint in ("publish-menu", "publish-image", "arm")
                self.assertEqual(self.u.menu.read_text(), MENU)
                self.assertEqual(self.u.custom.exists(), trial)
                if trial:
                    self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
                    self.assertIn("initrd /intel-ucode.img /.yantrik-quiet/previous", self.u.custom.read_text())
                self.assertEqual(self.u.image.read_bytes() != self.before, checkpoint in ("publish-image", "arm"))
                if self.u.work.exists():
                    self.u.boot_id += "x"
                    if checkpoint in ("publish-image", "arm"):
                        self.choose_previous()
                    self.u.apply(QUIET)
                else:
                    with patch.dict(os.environ, YANTRIK_QUIET_KEYS_FAIL_AT="backup"), self.assertRaises(OSError):
                        self.u.apply(QUIET)
                self.original()
                self.marker().unlink(missing_ok=True)

    def marker(self):
        return self.u.failed("k", hashlib.sha256(QUIET).hexdigest())

    def test_only_a_confirmed_start_retires_the_previous_entry(self):
        self.u.apply(QUIET)
        for name in q.SCRIPTS:
            p = self.u.conf / name
            self.assertEqual(p.read_bytes(), QUIET)
            self.assertEqual(p.stat().st_mode & 0o777, 0o755)
        self.assertEqual(self.u.menu.read_text(), MENU)
        custom = self.u.custom.read_text()
        self.assertIn("linux /.yantrik-quiet/kernel root=/dev/mapper/yantrik-root ro splash yantrik.previous=", custom)
        self.assertIn("set fallback=2", custom)
        self.assertIn("set timeout=2", custom)
        self.assertEqual(len(self.checkpoints), 5)
        self.assertEqual(self.u.apply(QUIET), "")
        self.assertTrue(self.u.work.exists())
        self.u.boot_id = "two"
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

    def test_a_replacement_image_needs_its_own_later_start(self):
        self.u.apply(QUIET)
        self.assertEqual(self.boot_choice(), "0")
        self.u.boot_id = "two"
        # The machine started, but before a busy login could confirm it,
        # a package replaced the image under the same kernel name.
        put(self.u.image, b"replacement")
        self.assertEqual(self.u.apply(QUIET, finish_only=True), "")
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
        self.assertEqual(self.u.apply(QUIET, finish_only=True), "")
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.u.boot_id = "three"
        self.assertIn("successfully", self.u.apply(QUIET, finish_only=True))
        self.assertFalse(self.u.work.exists())

    def test_only_a_finished_install_skips_the_package_locks(self):
        self.assertFalse(self.u.already_installed(QUIET))
        self.u.apply(QUIET)
        self.assertFalse(self.u.already_installed(QUIET))
        self.u.boot_id = "two"
        self.u.apply(QUIET, finish_only=True)
        self.assertTrue(self.u.already_installed(QUIET))
        self.assertFalse(self.u.already_installed(b"different"))

    def test_a_legacy_trial_keeps_the_previous_entry_if_the_new_image_fails(self):
        self.u.apply(QUIET)
        self.assertEqual(self.boot_choice(), "0")
        state_file = self.u.work / "state"
        state = json.loads(state_file.read_text())
        del state["image"]
        state_file.write_text(json.dumps(state))
        self.u.boot_id = "two"
        self.assertEqual(self.u.apply(QUIET, finish_only=True), "")
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.choose_previous()
        self.u.apply(QUIET, finish_only=True)
        self.original()

    def test_busy_kernel_update_waits_for_the_new_default(self):
        self.u.menu.write_text(MENU.replace("-k ", "-v2 ").replace("img-k\n", "img-v2\n"))
        with self.assertRaisesRegex(q.Skip, q.BUSY):
            self.u.apply(QUIET)
        self.assertEqual(self.builds, 0)
        self.assertFalse(self.marker().exists())
        put(self.u.boot / "vmlinuz-v2")
        put(self.u.boot / "initrd.img-v2", self.before)
        new = q.Update(self.root, "v2", os.getuid())
        new.checkpoint = self.u.checkpoint
        self.assertIn("Early typing", new.apply(QUIET))

    def test_scratch_space_is_checked_before_either_build(self):
        usage = shutil.disk_usage(self.u.boot)

        def space(path):
            return usage._replace(free=512 * 1024**2) if path == self.root / "var/tmp" else usage

        with patch.object(q.shutil, "disk_usage", space), self.assertRaisesRegex(q.Skip, q.BUSY):
            self.u.apply(QUIET)
        self.assertFalse(self.marker().exists())
        self.assertEqual(self.builds, 0)
        self.original()
        self.second_kernel()
        with patch.object(q.shutil, "disk_usage", space), self.assertRaisesRegex(q.Skip, q.BUSY):
            self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 1)
        self.assertFalse((self.u.work / "rejected").exists())
        self.assertTrue(self.u.custom.is_file())
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 2)

    def test_rollback_during_the_worker_build_cannot_open_a_trial(self):
        pending = self.root / "opt/yantrik/update-state/quiet-start-pending"
        for replace in (False, True):
            put(pending, b"current\n")

            def rollback(step):
                if step == "verify":
                    pending.unlink()
                    if replace:
                        put(pending, b"current\n")

            with pending.open() as request, patch.object(q, "step", rollback), self.assertRaises(q.Skip):
                self.u.apply(QUIET, request_fd=request.fileno())
            self.original()
            self.assertFalse(self.marker().exists())
            self.assertEqual(pending.exists(), replace)

    def test_request_removed_during_the_journal_rename_is_also_cancelled(self):
        pending = self.root / "opt/yantrik/update-state/quiet-start-pending"
        put(pending, b"current\n")
        publish = self.u.publish_boot

        def rollback(src, dest):
            if dest == self.u.work:
                pending.unlink()
            publish(src, dest)

        with pending.open() as request, patch.object(self.u, "publish_boot", rollback), self.assertRaises(q.Skip):
            self.u.apply(QUIET, request_fd=request.fileno())
        self.original()
        self.assertFalse(self.marker().exists())

    def test_each_required_member(self):
        for self.absent in MEMBERS:
            with self.subTest(path=self.absent), self.assertRaises((OSError, q.Skip)):
                self.u.apply(QUIET)
            self.original()
            self.assertEqual(self.u.apply(QUIET), "")
            self.marker().unlink()

    def test_bad_image_and_wrong_size(self):
        for data in (b"", b"x" * len(self.before), b"x" * (2 * len(self.before))):
            with patch.object(self, "archive", return_value=data), self.assertRaises((q.Skip, subprocess.CalledProcessError)):
                self.u.apply(QUIET)
            self.original()
            self.marker().unlink()

    def test_skip(self):
        for path, value in (("etc/crypttab", b""), ("sys/class/dmi/id/sys_vendor", b"Apple Inc."),
                            ("etc/initramfs-tools/modules", b"manual"), ("etc/initramfs-tools/hooks/extra", b"edit"),
                            ("etc/initramfs-tools/initramfs.conf", b"manual"), ("boot/grub/grub.cfg", b"no menu")):
            p = self.root / path
            was = p.read_bytes() if p.exists() else None
            put(p, value)
            with self.subTest(path=path), self.assertRaises(q.Skip):
                if path.startswith(("sys/", "etc/crypttab")):
                    self.u.encrypted()
                else:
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
            self.u.encrypted()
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
        changed = self.u.custom.read_text() + "# changed by the administrator\n"
        self.u.custom.unlink()
        self.u.custom.write_text(changed)
        self.u.boot_id = "later"
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.u.custom.read_text(), changed)
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
        self.assertTrue((self.u.work / "kernel").is_file())

    def choose_previous(self):
        self.u.boot_id += "next"
        line = next(l for l in self.u.custom.read_text().splitlines() if "yantrik.previous=" in l)
        put(self.root / "proc/cmdline", line.encode())

    def test_firmware_position_and_grub_rebuild(self):
        menu = MENU.replace("source", "if fwsetup --is-supported; then\n"
                            "    menuentry 'Firmware' --id 'uefi-firmware' { fwsetup; }\nfi\nsource")
        self.u.menu.write_text(menu)
        self.u.apply(QUIET)
        custom = self.u.custom.read_text()
        self.assertIn("set fallback=2", custom)
        self.assertIn("if fwsetup --is-supported; then set fallback=3; fi", custom)
        self.u.menu.write_text("# regenerated\n" + menu)
        self.choose_previous()
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.u.menu.read_text(), "# regenerated\n" + menu)
        self.assertEqual(self.u.image.read_bytes(), self.before)

    def test_custom_menu_created_during_build(self):
        def race(name):
            if name == "verify":
                put(self.u.custom, b"somebody else's entry")
        with patch.object(q, "step", race), self.assertRaises(FileExistsError):
            self.u.apply(QUIET)
        self.assertEqual(self.u.custom.read_bytes(), b"somebody else's entry")
        self.u.custom.unlink()
        self.original()

    def test_unowned_custom_menu_and_missing_source(self):
        put(self.u.custom, b"mine")
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertEqual(self.u.custom.read_bytes(), b"mine")
        self.u.custom.unlink()
        self.u.menu.write_text(MENU.replace("source", "# source"))
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertEqual(self.builds, 0)

    def test_updated_grub_kernel_payload_and_configuration_during_trial(self):
        self.u.apply(QUIET)
        updated = MENU.replace("-k ", "-other ").replace("img-k\n", "img-other\n")
        self.u.menu.write_text(updated)
        self.u.image.write_bytes(b"rebuilt")
        put(self.u.conf / "conf.d/addition")
        put(self.u.boot / "initrd.img-other")
        put(self.u.boot / "vmlinuz-other")
        self.u.kernel = "other"
        self.u.boot_id = "new"
        self.assertEqual(self.u.apply(b"a later build", finish_only=True), "")
        self.assertTrue(self.u.custom.exists())
        self.u.boot_id = "confirmed"
        self.u.apply(b"a later build", finish_only=True)
        self.assertEqual(self.u.menu.read_text(), updated)
        self.assertFalse(self.u.work.exists() or self.u.custom.exists())
        self.assertEqual(self.u.image.read_bytes(), b"rebuilt")

    def test_previous_after_rebuild_and_new_package_records_failure(self):
        self.u.apply(QUIET)
        self.u.image.write_bytes(b"broken default")
        self.choose_previous()
        extra = self.u.conf / "conf.d/extra"
        put(extra)
        self.u.apply(b"a different build", finish_only=True)
        self.original()
        self.assertTrue(extra.is_file())
        extra.unlink()
        self.assertEqual(self.u.apply(QUIET), "")
        self.assertEqual(self.builds, 1)
        self.original()

    def test_rollback_during_same_boot(self):
        self.u.apply(QUIET)
        self.u.apply(QUIET, undo=True)
        self.original()
        self.assertFalse(self.u.failed("k", hashlib.sha256(QUIET).hexdigest()).exists())

    def test_new_default_is_rebuilt_without_the_scripts(self):
        self.u.apply(QUIET)
        self.assertEqual(self.boot_choice(), "0")
        self.choose_previous()
        put(self.u.boot / "vmlinuz-v2")
        self.u.menu.write_text(MENU.replace("-k ", "-v2 ").replace("img-k\n", "img-v2\n"))
        other = self.u.boot / "initrd.img-v2"
        put(other, b"truncated")
        self.u.apply(QUIET, finish_only=True)
        self.assertTrue(self.u.custom.exists())
        self.assertEqual(self.u.image.read_bytes(), self.before)
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
        self.assertNotEqual(other.read_bytes(), self.before)
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.choose_previous()
        self.u.apply(QUIET, finish_only=True)
        self.assertTrue(self.u.work.exists())
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.u.kernel = "v2"
        self.u.boot_id = "later"
        put(self.root / "proc/cmdline")
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 2)
        self.assertFalse(self.u.work.exists() or self.u.custom.exists())

    def boot_choice(self, writable=True, readable=True):
        # Exercise the generated conditionals in sh, substituting the GRUB
        # commands with a real temporary environment block or a failed I/O.
        header = MENU.split("menuentry")[0]
        custom = self.u.custom.read_text().split("menuentry")[0]
        program = """
grub_set() { export "$1"; }
save_env() { [ "$writable" = yes ] && grub-editenv "$block" unset next_entry; }
load_env() {
    [ "$readable" = yes ] || return 1
    next_entry="$(grub-editenv "$block" list | sed -n 's/^next_entry=//p')"
}
""" + (header + custom).replace("set ", "grub_set ") + 'echo "$default"'
        return subprocess.check_output(["sh", "-c", program], text=True,
            env=dict(PATH=os.environ["PATH"], next_entry=self.u.selection(), block=str(self.u.env),
                     writable="yes" if writable else "no", readable="yes" if readable else "no")).strip()

    def test_one_shot_and_unwritable_block(self):
        REAL("grub-editenv", self.u.env, "set", "saved_entry=mine")
        self.u.apply(QUIET)
        self.assertTrue(self.u.selection().startswith("yantrik-try-"))
        for _ in range(2):
            self.assertEqual(self.boot_choice(writable=False), "yantrik-previous")
        self.u.image.unlink()
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.choose_previous()
        self.u.apply(QUIET, finish_only=True)
        self.original()
        self.assertIn("saved_entry=mine", REAL("grub-editenv", self.u.env, "list"))

    def test_readback_failure(self):
        self.u.apply(QUIET)
        self.assertEqual(self.boot_choice(readable=False), "yantrik-previous")

    def test_foreign_one_shot(self):
        REAL("grub-editenv", self.u.env, "set", "next_entry=mine")
        with self.assertRaises(q.Skip):
            self.u.apply(QUIET)
        self.assertEqual(self.builds, 0)
        self.assertEqual(self.u.selection(), "mine")
        REAL("grub-editenv", self.u.env, "unset", "next_entry")
        self.u.apply(QUIET)
        REAL("grub-editenv", self.u.env, "set", "next_entry=mine")
        self.assertEqual(self.boot_choice(writable=False), "mine")
        self.u.apply(QUIET, undo=True)
        self.assertEqual(self.u.selection(), "mine")

    def test_advanced_options_cannot_confirm(self):
        self.u.apply(QUIET)
        self.u.boot_id = "older"
        self.u.kernel = "older"
        self.u.apply(QUIET, finish_only=True)
        self.assertTrue(self.u.custom.is_file())
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)

    def test_freeze_failure_is_remembered(self):
        with patch.object(self.u, "checkpoint", side_effect=OSError), self.assertRaises(OSError):
            self.u.apply(QUIET)
        self.u.apply(QUIET)
        self.original()
        self.assertEqual(self.builds, 0)
        self.assertTrue(self.marker().exists())

    def test_recovery_with_damaged_grubenv(self):
        for damage in ("missing", "empty", "bad", "link"):
            with self.subTest(damage=damage):
                self.u.apply(QUIET)
                self.choose_previous()
                self.u.env.unlink()
                target = self.root / "other"
                put(target, b"do not change")
                if damage == "link":
                    self.u.env.symlink_to(target)
                elif damage != "missing":
                    put(self.u.env, b"" if damage == "empty" else b"damaged")
                self.u.apply(QUIET, finish_only=True)
                self.assertEqual(target.read_bytes(), b"do not change")
                self.assertEqual(self.u.env.is_symlink(), damage == "link")
                self.assertEqual(self.u.env.exists(), damage != "missing")
                self.u.env.unlink(missing_ok=True)
                REAL("grub-editenv", self.u.env, "create")
                self.original()
                self.marker().unlink()

    def test_failed_builder_is_remembered(self):
        with patch.object(self, "archive", side_effect=subprocess.CalledProcessError(1, "mkinitramfs")), \
                self.assertRaises(subprocess.CalledProcessError):
            self.u.apply(QUIET)
        self.u.apply(QUIET)
        self.assertEqual(self.builds, 1)
        self.original()

    def test_starting_system_is_retryable(self):
        self.u.apply(QUIET)
        self.u.boot_id = "later"
        def starting(name, *args):
            if name == "systemctl":
                raise subprocess.CalledProcessError(3, name)
            return self.command(name, *args)
        with patch.object(q, "run", starting), self.assertRaisesRegex(q.Skip, q.BUSY):
            self.u.apply(QUIET, finish_only=True)
        self.assertTrue(self.u.custom.exists())
        self.u.apply(QUIET, finish_only=True)
        self.assertFalse(self.u.work.exists())

    def test_notice_only_once_after_a_week(self):
        session = (HERE / "yantrik-session").read_text()
        start = session.index("quiet_start_notice()")
        function = session[start:session.index("\n}", start) + 2]
        self.u.work.mkdir()
        program = function + """
yos() { echo "$2"; }
stat() { echo 100; }
date() { echo "$now"; }
now=604899
quiet_start_notice "$1"
echo week
now=604900
quiet_start_notice "$1"
quiet_start_notice "$1"
"""
        result = subprocess.check_output(["sh", "-c", program, "test", self.u.work], text=True,
                                         env=dict(PATH=os.environ["PATH"], XDG_STATE_HOME=str(self.root)))
        self.assertEqual(len(result.splitlines()), 2)
        self.assertTrue(result.startswith("week\nThis computer still starts with its older kernel."))

    def test_rejected_rebuild_leaves_no_partial_image(self):
        self.u.apply(QUIET)
        self.boot_choice()
        self.choose_previous()
        put(self.u.boot / "vmlinuz-v2")
        self.u.menu.write_text(MENU.replace("-k ", "-v2 ").replace("img-k\n", "img-v2\n"))
        dest = self.u.boot / "initrd.img-v2"
        put(dest, b"short")
        with patch.object(self, "archive", return_value=b"too small"), self.assertRaises(q.Skip):
            self.u.apply(QUIET, finish_only=True)
        self.assertFalse((self.u.work / "restore").exists())
        self.assertEqual(dest.read_bytes(), b"short")
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        dest.unlink()
        self.u.apply(QUIET, finish_only=True)
        self.assertTrue(dest.is_file())
        self.assertTrue(self.u.custom.is_file())
        self.assertEqual(self.boot_choice(), "0")

    def second_kernel(self):
        self.u.apply(QUIET)
        self.assertEqual(self.boot_choice(), "0")
        self.choose_previous()
        put(self.u.boot / "vmlinuz-v2")
        self.u.menu.write_text(MENU.replace("-k ", "-v2 ").replace("img-k\n", "img-v2\n"))
        return self.u.boot / "initrd.img-v2"

    def test_full_var_does_not_block_recovery_or_forget_the_failure(self):
        self.u.apply(QUIET)
        self.boot_choice()
        self.choose_previous()
        install = q.install

        def full(path, *args):
            if path == self.marker():
                raise OSError(errno.ENOSPC, "full")
            install(path, *args)

        with patch.object(q, "install", full):
            self.u.apply(QUIET, finish_only=True)
            self.assertEqual(self.u.image.read_bytes(), self.before)
            self.assertFalse(self.u.custom.exists())
            self.assertFalse(self.marker().exists())
        self.u.boot_id = "later"
        put(self.root / "proc/cmdline")
        self.u.apply(QUIET)
        self.assertTrue(self.marker().exists())
        self.assertEqual(self.builds, 1)
        self.original()

    def test_larger_valid_installed_image_is_a_second_size_reference(self):
        dest = self.second_kernel()
        put(self.files / "firmware", random.Random(1).randbytes(7000))
        put(dest, self.archive())
        self.assertGreater(dest.stat().st_size, 1.2 * len(self.before))
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 2)
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)

    def test_invalid_size_reference_does_not_cause_a_rebuild_every_login(self):
        dest = self.second_kernel()
        put(self.files / "firmware", random.Random(1).randbytes(7000))
        self.absent = "usr/sbin/cryptsetup"
        bad = self.archive()
        put(dest, bad)
        self.absent = None
        for _ in range(2):
            with self.assertRaises(q.Skip):
                self.u.apply(QUIET, finish_only=True)
            self.assertEqual(dest.read_bytes(), bad)
            self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.assertEqual(self.builds, 2)
        put(dest, self.archive())
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.boot_choice(), "0")

    def test_second_kernel_with_a_broken_environment(self):
        dest = self.second_kernel()
        put(dest, b"broken image")
        put(self.u.env, b"invalid".ljust(1024, b"#"))
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.u.env.stat().st_size, 1024)
        self.assertEqual(self.boot_choice(), "0")
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.choose_previous()
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.assertEqual(self.builds, 2)

    def test_a_full_boot_during_build_can_retry_after_space_returns(self):
        dest = self.second_kernel()
        put(dest, b"short")
        usage = shutil.disk_usage(self.u.boot)
        full = False

        def build():
            nonlocal full
            full = True
            raise subprocess.CalledProcessError(1, "mkinitramfs")

        with patch.object(self, "archive", build), patch.object(q.shutil, "disk_usage",
                lambda p: usage._replace(free=0) if full else usage), self.assertRaises(subprocess.CalledProcessError):
            self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.boot_choice(), "yantrik-previous")
        self.assertFalse((self.u.work / "restore").exists())
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.boot_choice(), "0")

    def test_package_change_can_retry_a_rejected_rebuild(self):
        self.second_kernel()
        self.absent = "etc/plymouth/plymouthd.conf"
        for _ in range(2):
            with self.assertRaises(q.Skip):
                self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 2)
        self.absent = None
        put(self.db / "status", b"packages updated")
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.builds, 3)
        self.assertEqual(self.boot_choice(), "0")

    def test_repair_never_follows_links_or_takes_another_boot_choice(self):
        dest = self.second_kernel()
        put(dest, b"broken")
        target = self.root / "unrelated"
        put(target, b"leave alone")
        for link in (os.symlink, os.link):
            self.u.env.unlink()
            link(target, self.u.env)
            with self.assertRaises(q.Skip):
                self.u.apply(QUIET, finish_only=True)
            self.assertTrue(self.u.env.samefile(target))
            self.assertEqual(target.read_bytes(), b"leave alone")
            self.assertEqual(self.builds, 1)
        self.u.env.unlink()
        REAL("grub-editenv", self.u.env, "create")
        REAL("grub-editenv", self.u.env, "set", "next_entry=mine")
        block = self.u.env.read_bytes()
        self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.u.env.read_bytes(), block)
        self.assertEqual((self.u.work / "previous").read_bytes(), self.before)

    def test_environment_changed_before_rename_is_left_alone(self):
        self.second_kernel()
        put(self.u.env, b"damaged")

        def replace(name, *args):
            result = self.command(name, *args)
            if name == "grub-editenv" and args[-1] == "create":
                REAL("grub-editenv", self.u.env, "create")
                REAL("grub-editenv", self.u.env, "set", "next_entry=mine")
            return result

        with patch.object(q, "run", replace), self.assertRaisesRegex(q.Skip, q.BUSY):
            self.u.apply(QUIET, finish_only=True)
        self.assertEqual(self.u.selection(), "mine")
        self.assertFalse(list(self.u.env.parent.glob(".yantrik-grubenv-*")))

    def test_a_second_login_can_launch_a_verifier_while_the_first_is_retrying(self):
        script = (HERE / "yantrik-update").read_text()
        start = script.index("cmd_verify_pending()")
        function = script[start:script.index("\n}", start) + 2]
        program = function + """
elevate() { :; }
restart_old_mind() { :; }
installed_git() { echo "$build"; }
restart_is_waiting() { return 0; }
can_sysrun() { return 0; }
sysrun() {
    [[ " $* " == *" --no-block "* && " $* " == *" --collect "* ]] || exit 2
    local name
    for name in "$@"; do
        if [[ $name == --unit=* ]]; then mkdir -- "$name" || exit 3; fi
    done
    echo "$build"
}
for build in first second; do cmd_verify_pending; done
"""
        output = subprocess.check_output(["bash", "-c", program], cwd=self.root,
                                         env=dict(PATH=os.environ["PATH"], SELF_PATH="fake"), text=True)
        self.assertEqual(output.splitlines(), ["first", "second"])

    def login(self, action, *, stop=False, result=0, build="current"):
        script = (HERE / "yantrik-update").read_text()
        parts = []
        for name in ("restart_verify_here", "cmd_verify_pending", "finish_quiet_keys", "restore_backup",
                     "start_quiet_keys", "retry_quiet_start", "reconcile_quiet_keys"):
            pos = script.find("\n" + name + "()")
            if pos >= 0:
                end = "\n)" if script[pos:].splitlines()[1].endswith("(") else "\n}"
                parts.append(script[pos:script.index(end, pos) + 2])
        fake = """
set -u
UPDATE_STATE_DIR=$PWD
SELF_PATH=fake
YANTRIK_VERIFY_DETACHED=1
elevate() { :; }
restart_and_verify() { :; }
refresh_session_chrome() { :; }
end_stale_switcher() { :; }
restart_old_mind() { :; }
clear_restart_waiting() { :; }
restart_is_waiting() { return 1; }
installed_git() { echo "$BUILD"; }
quiet_trial_open() { return 1; }
info() { echo "$*"; }
can_sysrun() { return 0; }
sysrun() {
    [[ " $* " == *" --no-block "* && "$*" == *"verify-pending" ]] || exit 3
    echo queued
}
sleep() {
    echo "wait $1"
    if [ "$STOP" = yes ]; then exit 0; fi
}
run_quiet_keys() {
    if [ -n "${1:-}" ]; then
        [ "$1" = --retry ] && [ quiet-start-pending -ef /proc/self/fd/7 ] || exit 4
    fi
    echo attempt
    python3 -I -B -c '
import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import quiet_keys_update as q
q.run = lambda *args: "installed\\n" * 3
try:
    with q.package_locks(Path("var/lib/dpkg")):
        sys.exit(int(sys.argv[2]))
except q.Skip as error:
    sys.exit(75 if str(error) == q.BUSY else 1)' "$HERE" "$RESULT"
}
""" + action
        return subprocess.check_output(["bash", "-c", "\n".join(parts) + fake], cwd=self.root,
            env=dict(PATH=os.environ["PATH"], BUILD=build, HERE=str(HERE), RESULT=str(result), STOP="yes" if stop else "no"),
            text=True).splitlines()

    def test_login_dispatches_a_pending_build_outside_the_session(self):
        put(self.root / "quiet-start-pending", b"current\n")
        self.assertEqual(self.login("YANTRIK_VERIFY_DETACHED=0 cmd_verify_pending"), ["queued"])
        self.assertEqual(self.login("cmd_verify_pending"), ["wait 15", "attempt"])
        self.assertEqual(self.login("YANTRIK_VERIFY_DETACHED=0 cmd_verify_pending"), [])

    def test_rollback_during_the_direct_first_build_cancels_the_trial(self):
        # Exercise the real shell-to-helper handoff, including the inherited
        # descriptor. Rollback cancels the request during the simulated build.
        result = self.login("""
UPDATE_STATE_DIR="$PWD/opt/yantrik/update-state"
run_quiet_keys() {
    python3 -I -B - "$HERE" "$@" <<'PY'
import runpy, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
t = runpy.run_path(sys.argv[1] + "/quiet-keys-selftest.py")
q = t["q"]
m = t["Starts"]()
try:
    m.setUp()
    (m.root / "opt").symlink_to(Path.cwd() / "opt")
    pending = m.root / "opt/yantrik/update-state/quiet-start-pending"
    def rollback(step):
        if step == "build":
            print("rollback")
            pending.unlink(missing_ok=True)
    q.step = rollback
    try:
        m.u.apply(t["QUIET"], request_fd=7 if "--retry" in sys.argv else None)
    except q.Skip:
        m.original()
        print("cancelled")
        sys.exit(1)
    print("trial opened")
finally:
    m.doCleanups()
PY
}
restart_verify_here backup
""")
        self.assertEqual(result, ["rollback", "cancelled"])
        self.assertFalse((self.root / "opt/yantrik/update-state/quiet-start-pending").exists())

    def test_direct_attempt_leaves_a_replacement_request_alone(self):
        result = self.login("""
run_quiet_keys() {
    [ "${1:-}" = --retry ] && [ quiet-start-pending -ef /proc/self/fd/7 ] || exit 4
    if flock -n quiet-start-pending true; then exit 5; fi
    echo "locked"
    rm -f quiet-start-pending
    echo replacement > quiet-start-pending
    return 75
}
restart_verify_here backup
""")
        self.assertEqual(result, ["locked"])
        self.assertEqual((self.root / "quiet-start-pending").read_text(), "replacement\n")

    def test_direct_request_created_while_rollback_restores_the_binaries(self):
        self.login("""
PREFIX=$PWD
UPDATE_STATE_DIR="$PREFIX/update-state"
BUILD_FILE="$PREFIX/BUILD"
mkdir -p backup/bin "$UPDATE_STATE_DIR"
echo current > "$BUILD_FILE"
echo old > backup/BUILD
stop_mind_view_browsers() { :; }
tree_is_roots() { return 1; }
installed_git() { cat "$BUILD_FILE"; }
clear_bin_bytecode() {
    # The desktop check completes after the first cancellation, while
    # the current build is still installed. Leave its first attempt busy.
    start_quiet_keys
    cat "$UPDATE_STATE_DIR/quiet-start-pending" > during
}
run_quiet_keys() { return 75; }
installed_version() { echo old; }
stamp_version_file() { :; }
mark_mind_front() { :; }
restore_backup backup
""")
        self.assertEqual((self.root / "during").read_text(), "current\n")
        self.assertEqual((self.root / "BUILD").read_text(), "old\n")
        self.assertFalse((self.root / "update-state/quiet-start-pending").exists())

    def test_direct_success_retires_its_request_and_busy_releases_the_lock(self):
        pending = self.root / "quiet-start-pending"
        self.assertEqual(self.login("restart_verify_here backup"), ["attempt"])
        self.assertFalse(pending.exists())
        put(pending, b"older\n")
        result = self.login("""
sysrun() {
    flock -n quiet-start-pending true && echo released
}
restart_verify_here backup
""", result=75)
        self.assertEqual(result[-1], "released")
        self.assertEqual(pending.read_text(), "current\n")

    def test_busy_first_try_and_power_off_while_waiting(self):
        pending = self.root / "quiet-start-pending"
        with (self.db / "lock").open("r+") as lock:
            fcntl.lockf(lock, fcntl.LOCK_EX)
            first = self.login("restart_verify_here backup")
            self.assertEqual(first.count("attempt"), 1)
            self.assertIn("queued", first)
            self.assertEqual(len(first), 3)  # one line to the update log, no wait
            self.assertTrue(pending.is_file())
            self.assertEqual(self.login("YANTRIK_QUIET_RETRY=1 cmd_verify_pending", stop=True), ["wait 15"])
        self.assertTrue(pending.is_file())
        self.assertIn("/opt/yantrik/update-state/quiet-start-pending", (HERE / "yantrik-session").read_text())
        self.assertEqual(self.login("cmd_verify_pending"), ["wait 15", "attempt"])
        self.assertFalse(pending.exists())
        self.assertEqual(self.login("cmd_verify_pending"), [])

    def test_retry_is_bounded_and_only_for_busy_on_the_same_build(self):
        pending = self.root / "quiet-start-pending"
        self.assertEqual(self.login("restart_verify_here backup", result=1), ["attempt"])
        self.assertFalse(pending.exists())
        self.login("restart_verify_here backup", result=75)
        self.assertEqual(self.login("YANTRIK_QUIET_RETRY=1 cmd_verify_pending", result=75),
                         ["wait 15", "attempt"] * 20)
        self.assertTrue(pending.is_file())
        self.assertEqual(self.login("cmd_verify_pending", result=1), ["wait 15", "attempt"])
        self.assertFalse(pending.exists())
        self.login("restart_verify_here backup", result=75)
        self.assertEqual(self.login("cmd_verify_pending", build="changed"), [])
        self.assertFalse(pending.exists())

    def test_one_retry_worker_and_no_start_during_undo(self):
        pending = self.root / "quiet-start-pending"
        self.login("restart_verify_here backup", result=75)
        with pending.open() as worker:
            fcntl.flock(worker, fcntl.LOCK_EX)
            self.assertEqual(self.login("cmd_verify_pending"), [])
        self.assertTrue(pending.exists())
        put(self.root / "quiet-undo-pending")
        self.assertEqual(self.login("YANTRIK_QUIET_RETRY=1 cmd_verify_pending"), ["wait 15"])
        self.assertFalse(pending.exists())
        self.assertTrue((self.root / "quiet-undo-pending").exists())

    def test_cut_while_rebuilding_for_another_kernel(self):
        for checkpoint in ("restore-image", "record-rebuild", "arm-rebuild"):
            def cut(name):
                if name == checkpoint:
                    raise Cut()
            with self.subTest(step=checkpoint):
                self.u.apply(QUIET)
                self.assertEqual(self.boot_choice(), "0")
                self.choose_previous()
                put(self.u.boot / "vmlinuz-v2")
                put(self.u.boot / "initrd.img-v2", self.before)
                self.u.menu.write_text(MENU.replace("-k ", "-v2 ").replace("img-k\n", "img-v2\n"))
                with patch.object(q, "step", cut), self.assertRaises(Cut):
                    self.u.apply(QUIET, finish_only=True)
                self.assertTrue(self.u.custom.is_file())
                self.assertEqual((self.u.work / "previous").read_bytes(), self.before)
                self.assertEqual(self.boot_choice(), "0" if checkpoint == "arm-rebuild" else "yantrik-previous")
                self.choose_previous()
                self.u.apply(QUIET, finish_only=True)
                self.assertTrue(self.u.work.exists())
                self.u.kernel = "v2"
                self.u.boot_id += "ok"
                put(self.root / "proc/cmdline")
                self.u.apply(QUIET, finish_only=True)
                self.u.kernel = "k"
                self.u.menu.write_text(MENU)
                self.marker().unlink()
                self.original()

    def test_cut_while_going_back(self):
        for checkpoint in ("restore-image", "retire-entry", "retire-backup"):
            def cut(name):
                if name == checkpoint:
                    raise Cut()
            with self.subTest(step=checkpoint):
                self.u.apply(QUIET)
                with patch.object(q, "step", cut), self.assertRaises(Cut):
                    self.u.apply(QUIET, undo=True)
                self.assertEqual(self.u.image.read_bytes(), self.before)
                self.u.apply(QUIET, finish_only=True)
                self.original()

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


class RecoverySequences(unittest.TestCase):
    def test_random_recovery(self):
        # A fixed, repeatable smoke sample in CI. Increase the count for a longer walk.
        for seed in range(int(os.environ.get("YANTRIK_QUIET_TEST_MACHINES", "8"))):
            with self.subTest(seed=seed):
                machine = Starts()
                try:
                    machine.setUp()
                    self.walk(machine, random.Random(seed))
                finally:
                    machine.doCleanups()

    def walk(self, machine, rng):
        u = machine.u
        dest = machine.second_kernel()
        if rng.choice((True, False)):
            put(machine.files / "firmware", rng.randbytes(7000))
            put(dest, machine.archive())
        elif rng.choice((True, False)):
            put(dest, b"truncated")
        damage = rng.choice((None, b"", b"bad", rng.randbytes(1024)))
        u.env.unlink()
        if damage is not None:
            put(u.env, damage)
        if rng.choice((True, False)):
            with patch.object(q.shutil, "disk_usage", return_value=shutil.disk_usage(u.boot)._replace(free=0)), \
                    self.assertRaises(q.Skip):
                u.apply(QUIET, finish_only=True)
            self.assertEqual(machine.builds, 1)
            self.assertTrue(u.custom.is_file())
        checkpoint = rng.choice(("repair-env", "restore-image", "record-rebuild", "arm-rebuild"))
        install = q.install

        def full(path, *args):
            if path == machine.marker():
                raise OSError(errno.ENOSPC, "full")
            install(path, *args)

        def cut(name):
            if name == checkpoint and (name != "restore-image" or machine.builds > 1):
                raise Cut()

        with patch.object(q, "install", full), patch.object(q, "step", cut), self.assertRaises(Cut):
            u.apply(QUIET, finish_only=True)
        self.assertEqual((u.work / "previous").read_bytes(), machine.before)
        self.assertEqual((u.work / "kernel").read_bytes(), b"stock\n")
        self.assertEqual(u.env.stat().st_size, 1024)
        choice = machine.boot_choice()
        self.assertEqual(choice, "0" if checkpoint == "arm-rebuild" else "yantrik-previous")
        # Even a failed trial (including one that hangs) returns to the saved pair.
        if choice == "0":
            self.assertEqual(machine.boot_choice(), "yantrik-previous")
        machine.choose_previous()
        u.apply(QUIET, finish_only=True)
        self.assertEqual(machine.boot_choice(), "0" if checkpoint in ("repair-env", "restore-image") else "yantrik-previous")
        self.assertEqual(machine.boot_choice(), "yantrik-previous")
        self.assertEqual((u.work / "previous").read_bytes(), machine.before)
        self.assertTrue(machine.marker().exists())
        # A later successful start of the rebuilt default permits retirement.
        put(machine.root / "proc/cmdline")
        u.kernel, u.boot_id = "v2", "confirmed"
        u.apply(QUIET, finish_only=True)
        self.assertFalse(u.work.exists() or u.custom.exists())
        self.assertTrue(dest.is_file())


if __name__ == "__main__":
    unittest.main()
