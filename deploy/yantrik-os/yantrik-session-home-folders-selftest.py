#!/usr/bin/env python3
"""Selftest for the person's standard folders at the first login (#1569): runs the real
`home-folders` section of yantrik-session against a scratch home, once with a stand-in
xdg-user-dirs-update on PATH and once with none. Run:
python3 deploy/yantrik-os/yantrik-session-home-folders-selftest.py"""
import os
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SESSION = os.path.join(HERE, "yantrik-session")

FAKE_UPDATE = """#!/bin/sh
# What the real one leaves: the file, and the folders it names.
echo run >> "$HOME/.update-ran"
mkdir -p "$HOME/.config" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/Desktop" "$HOME/Documents"
echo 'XDG_DOWNLOAD_DIR="$HOME/Downloads"' > "$HOME/.config/user-dirs.dirs"
"""


def section():
    with open(SESSION, encoding="utf-8") as f:
        text = f.read()
    m = re.search(r"# home-folders begin[^\n]*\n(.*?)# home-folders end", text, re.S)
    assert m, "the home-folders section is missing from yantrik-session"
    return m.group(1)


class HomeFolders(unittest.TestCase):
    def run_section(self, home, bin_dir=None):
        # With no bin_dir, a PATH holding only the commands the section needs, so a real
        # xdg-user-dirs-update installed on this machine is not found.
        if bin_dir is None:
            bin_dir = tempfile.mkdtemp()
            self.addCleanup(shutil.rmtree, bin_dir, True)
            for tool in ("sh", "mkdir"):
                os.symlink(shutil.which(tool), os.path.join(bin_dir, tool))
            path = bin_dir
        else:
            path = bin_dir + ":/usr/bin:/bin"
        env = {"HOME": home, "PATH": path}
        run = subprocess.run(["sh", "-eu", "-c", section()], env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run

    def fake_bin(self, tmp):
        bin_dir = os.path.join(tmp, "bin")
        os.makedirs(bin_dir)
        exe = os.path.join(bin_dir, "xdg-user-dirs-update")
        with open(exe, "w", encoding="utf-8") as f:
            f.write(FAKE_UPDATE)
        os.chmod(exe, 0o755)
        return bin_dir

    def test_a_first_login_runs_xdg_user_dirs_update(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = os.path.join(tmp, "home")
            os.makedirs(home)
            self.run_section(home, self.fake_bin(tmp))
            for d in ("Downloads", "Pictures", "Music", "Videos"):
                self.assertTrue(os.path.isdir(os.path.join(home, d)), d)
            self.assertTrue(os.path.isfile(os.path.join(home, ".config", "user-dirs.dirs")))

    def test_a_later_login_leaves_the_persons_choices_alone(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = os.path.join(tmp, "home")
            os.makedirs(os.path.join(home, ".config"))
            with open(os.path.join(home, ".config", "user-dirs.dirs"), "w", encoding="utf-8") as f:
                f.write('XDG_DOWNLOAD_DIR="$HOME/Herunterladen"\n')
            self.run_section(home, self.fake_bin(tmp))
            self.assertFalse(os.path.exists(os.path.join(home, ".update-ran")), "not run again")
            self.assertFalse(os.path.exists(os.path.join(home, "Downloads")), "a folder the person does not have is not made")

    def test_without_the_tool_the_standard_folders_are_made_directly(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = os.path.join(tmp, "home")
            os.makedirs(os.path.join(home, "Documents"))
            run = self.run_section(home)
            for d in ("Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"):
                self.assertTrue(os.path.isdir(os.path.join(home, d)), d)
            self.assertIn("making the standard folders directly", run.stderr)

    def test_a_tool_that_fails_falls_back_to_the_folders(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = os.path.join(tmp, "home")
            os.makedirs(home)
            bin_dir = os.path.join(tmp, "bin")
            os.makedirs(bin_dir)
            exe = os.path.join(bin_dir, "xdg-user-dirs-update")
            with open(exe, "w", encoding="utf-8") as f:
                f.write("#!/bin/sh\nexit 1\n")
            os.chmod(exe, 0o755)
            self.run_section(home, bin_dir)
            self.assertTrue(os.path.isdir(os.path.join(home, "Downloads")))

    def test_the_session_runs_the_section_before_the_desktop_starts(self):
        with open(SESSION, encoding="utf-8") as f:
            text = f.read()
        self.assertLess(text.index("home_folders ||"), text.index("labwc $CONF"))
        with open(os.path.join(HERE, "packages.list"), encoding="utf-8") as f:
            self.assertRegex(f.read(), r"(?m)^xdg-user-dirs$")


if __name__ == "__main__":
    unittest.main(verbosity=2)
