"""A reply reaches the conversation with its emoji intact and no tool-progress line (#1523).

    python3 -m unittest discover -s harnesses/hermes/tests -p test_clean.py
"""

import importlib.util
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import test_adapter_behaviour as base  # noqa: E402

setUpModule = base.setUpModule
tearDownModule = base.tearDownModule

_spec = importlib.util.spec_from_file_location("hermes_clean_under_test", HERE.parent / "clean.py")
clean_mod = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(clean_mod)

PROGRESS = [
    "📖 Reading skill yantrik-os-apps",
    "⚙️ mcp__yantrik_os__os_describe…",
    '🔍 tool_search: "Searching tools · terminal run shell"',
]


class CleanTests(unittest.TestCase):
    def test_latin1_read_emoji_are_repaired(self):
        for want in ("📖 done", "⚙️ done", "Searching tools · terminal"):
            self.assertEqual(clean_mod.repair(want.encode("utf-8").decode("latin-1")), want)
        # The Windows-1252 reading of the same bytes (what a Latin-1 terminal shows): "âš™ï¸".
        self.assertEqual(clean_mod.repair("\u00e2\u0161\u2122\u00ef\u00b8\u008f done"), "⚙️ done")

    def test_right_text_is_left_alone(self):
        for text in ("Café déjà vu — ✅ fine", "Weather: 14° / 9°, 🌦️", "plain"):
            self.assertEqual(clean_mod.clean(text), text)

    def test_progress_lines_go_and_the_answer_stays(self):
        said = clean_mod.clean("\n".join(PROGRESS) + "\nIt is 14° and dry 🌦️\n")
        self.assertEqual(said, "It is 14° and dry 🌦️\n")

    def test_a_progress_line_is_taken_out_even_garbled(self):
        garbled = "\n".join(p.encode("utf-8").decode("latin-1") for p in PROGRESS[:1])
        self.assertEqual(clean_mod.clean(garbled + "\nDone ✅"), "Done ✅")


class ReplyTests(base.AdapterCase):
    async def test_a_reply_with_an_emoji_and_a_progress_line_streams_clean(self):
        self.open_turn()
        garbled = PROGRESS[0].encode("utf-8").decode("latin-1")
        await self.adapter.send(base.adapter_mod.CHAT_ID, garbled + "\n" + PROGRESS[1] + "\nIt is dry 🌦️ today.")
        said = self.fake.said()
        self.assertIn("It is dry 🌦️ today.", said)
        for word in ("Reading skill", "mcp__", "ð", "âï"):
            self.assertNotIn(word, said)

    async def test_an_edit_is_cleaned_the_same_way(self):
        self.open_turn()
        sent = await self.adapter.send(base.adapter_mod.CHAT_ID, "Working")
        await self.adapter.edit_message(base.adapter_mod.CHAT_ID, sent.message_id, "Working\n" + PROGRESS[2] + "\nDone ✅")
        said = self.fake.said()
        self.assertIn("Done ✅", said)
        self.assertNotIn("tool_search", said)


if __name__ == "__main__":
    unittest.main()
