"""One sentence about files and folders, said once and carried by every desktop prompt (#1877).

The shell's own test (yantrik-ui, `the_names_a_mind_is_told_are_the_shells_files_actions`) holds
each name to an action the shell publishes; this holds the prompts to the one text."""

import re
import unittest
from pathlib import Path

import sys

import support  # noqa: F401  (puts the harness library on the path)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "openclaw"))

import yantrik_deepseek  # noqa: E402
import yantrik_harness  # noqa: E402
import yantrik_openclaw  # noqa: E402
import yantrik_pi  # noqa: E402

BRIDGE = Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os" / "yos-mcp"
NAMES = ("files_new_folder", "files_new_file", "files_rename", "files_look", "files_list", "files_go")


class FilesLineTests(unittest.TestCase):
    def test_every_desktop_prompt_carries_the_one_text(self):
        for name, prompt in (("pi", yantrik_pi.DESKTOP_PROMPT), ("deepseek", yantrik_deepseek.SYSTEM_PROMPT),
                             ("openclaw", yantrik_openclaw.DESKTOP_PROMPT)):
            self.assertEqual(prompt.count(yantrik_harness.FILES_LINE), 1, name)

    def test_it_names_the_actions(self):
        for name in NAMES:
            self.assertIn(name, yantrik_harness.FILES_LINE)
        self.assertIn("`text`", yantrik_harness.FILES_LINE)

    def test_the_bridge_says_the_same_sentence(self):
        source = BRIDGE.read_text()
        said = re.search(r'FILES_DOOR = \((.*?)\)\n', source, re.S).group(1)
        said = "".join(re.findall(r'"([^"]*)"', said))
        self.assertEqual(said, yantrik_harness.FILES_LINE)


if __name__ == "__main__":
    unittest.main()
