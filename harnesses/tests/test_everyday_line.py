"""The few things people ask most, said once and carried by every desktop prompt and the bridge (#1882).

The shell's own test (yantrik-ui, `the_everyday_names_are_the_shells_actions`) holds each name to an
action the shell publishes; this holds the prompts to the one text, and the text to a dozen lines."""

import importlib.util
import re
import sys
import unittest
from pathlib import Path

import support  # noqa: F401  (puts the harness library on the path)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "openclaw"))

import yantrik_deepseek  # noqa: E402
import yantrik_harness  # noqa: E402
import yantrik_openclaw  # noqa: E402
import yantrik_pi  # noqa: E402

BRIDGE = Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os" / "yos-mcp"
STEERING = Path(__file__).resolve().parents[1] / "hermes" / "steering.py"
NAMES = ("open_app", "set_volume", "set_brightness", "new_note", "add_event", "files_new_folder", "files_new_file",
         "files_find", "time_in")


class EverydayLineTests(unittest.TestCase):
    def test_every_desktop_prompt_carries_the_one_text(self):
        for name, prompt in (("pi", yantrik_pi.DESKTOP_PROMPT), ("deepseek", yantrik_deepseek.SYSTEM_PROMPT),
                             ("openclaw", yantrik_openclaw.DESKTOP_PROMPT)):
            self.assertEqual(prompt.count(yantrik_harness.EVERYDAY_LINE), 1, name)

    def test_hermes_is_told_the_same_sentence_every_turn(self):
        spec = importlib.util.spec_from_file_location("hermes_steering", STEERING)
        steering = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(steering)
        self.assertEqual(steering.PLATFORM_HINT.count(yantrik_harness.EVERYDAY_LINE), 1)

    def test_it_names_the_acts_and_the_stale_value_rule(self):
        for name in NAMES:
            self.assertIn(name, yantrik_harness.EVERYDAY_LINE)
        self.assertIn("read a value again", yantrik_harness.EVERYDAY_LINE)
        self.assertLessEqual(len(yantrik_harness.EVERYDAY_LINE.split(". ")), 12)

    def test_a_text_file_is_found_then_opened_by_the_editors_own_open(self):
        # A mind is refused `files_open` for every kind of file (agent_verdict, #942 #953 #978), so
        # the line must not send it there; the editor's own `open {path}` is the act that works.
        line = yantrik_harness.EVERYDAY_LINE
        self.assertIn("files_find words, then `editor`: open path", line)
        self.assertNotIn("files_open", line)
        for text in (yantrik_pi.DESKTOP_PROMPT, yantrik_deepseek.SYSTEM_PROMPT, yantrik_openclaw.DESKTOP_PROMPT):
            self.assertNotIn("files_open path", text)
        self.assertNotIn("files_open", STEERING.read_text().split("PLATFORM_HINT")[1].split(")\n")[0])
        self.assertNotIn("files_open", BRIDGE.read_text().split("EVERYDAY_DOOR = (")[1].split(")\n")[0])

    def test_add_event_is_given_the_arguments_the_calendar_declares(self):
        # The Calendar app's own `add_event` (surface `calendar`) takes title, date, time; it has no
        # `start` or `end` and refuses them, which cost every mind a call (seen on 541).
        source = (Path(__file__).resolve().parents[2] / "apps" / "calendar" / "src" / "intents" / "writing.rs").read_text()
        declared = source[source.index('Action::new("add_event"'):]
        declared = declared[:declared.index("|a| Ok(Command::Add")]
        chunks = declared.split(".arg(")[1:]
        params = [(re.match(r'Param::\w+\("(\w+)"\)', c).group(1), ".optional()" in c) for c in chunks]
        names = {name for name, _ in params}
        required = {name for name, optional in params if not optional}
        self.assertEqual(required, {"title", "date"})  # `time` is optional: all_day has none
        line = yantrik_harness.EVERYDAY_LINE
        said = re.search(r"`calendar`: add_event ([^.]*?)\.", line).group(1)
        said_args = re.findall(r"\b[a-z_]+\b", said.split("(")[0])
        for arg in said_args:
            self.assertIn(arg, names, f"`add_event {arg}` is not an argument the calendar declares")
        for arg in ("start", "end"):
            self.assertNotIn(arg, said_args)
        for arg in required | {"time"}:
            self.assertIn(arg, said_args)
        # `reminder_minutes` 0 is "at that time"; the line says so, naming the declared argument.
        self.assertIn("reminder_minutes", names)
        self.assertRegex(said, r"reminder_minutes 0:")
        # The same text in every copy the other tests hold to this one.
        self.assertNotIn("add_event title, start, end", STEERING.read_text())
        self.assertNotIn("add_event title, start, end", BRIDGE.read_text())

    def test_the_bridge_says_the_same_sentence(self):
        source = BRIDGE.read_text()
        said = re.search(r'EVERYDAY_DOOR = \((.*?)\)\n', source, re.S).group(1)
        said = "".join(re.findall(r'"([^"]*)"', said))
        self.assertEqual(said, yantrik_harness.EVERYDAY_LINE)

    def test_the_bridge_tells_every_mind_in_os_act(self):
        self.assertIn("EVERYDAY_DOOR", BRIDGE.read_text().split('"set_mind_mode. "')[1][:60])


if __name__ == "__main__":
    unittest.main()
