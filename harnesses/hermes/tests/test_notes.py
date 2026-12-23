"""The desktop's notes reach Hermes with the person's message (#1893).

    python3 -m unittest discover -s harnesses/hermes/tests -p test_notes.py
"""

import json
import pathlib
import sys
import unittest

import test_adapter_behaviour as base
from test_adapter_behaviour import AdapterCase, setUpModule, tearDownModule  # noqa: F401

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "lib"))
import yantrik_harness  # noqa: E402

NOW = json.dumps({"machine": {"home": "/h"}, "notes": ["Now: volume 55%.", "two\nlines", " "]})


class NotesReachHermes(AdapterCase):
    def setUp(self):
        super().setUp()
        self.events = []

        async def handle(event):
            self.events.append(event)

        self.adapter.handle_message = handle

    async def take(self, turn_id, text, context=NOW):
        await self.adapter._on_turn({"turn_id": turn_id, "text": text, "conversation": "main", "context": context})

    async def test_a_message_has_the_notes_in_front(self):
        await self.take(1, "Set the volume to 30 percent.")
        said = self.events[0].text
        self.assertTrue(said.startswith("[From the desktop"), said)
        self.assertIn("- Now: volume 55%.", said)
        self.assertTrue(said.endswith("Set the volume to 30 percent."), said)
        # What the desktop shows of the turn is the person's words alone.
        self.assertNotIn("From the desktop", self.adapter._ledger.get("1").text)

    async def test_a_command_goes_as_it_is(self):
        await self.take(1, "/reset")
        self.assertEqual(self.events[0].text, "/reset")

    async def test_a_message_to_a_busy_hermes_carries_none(self):
        seen = []

        async def busy(event, turn, session_key):
            seen.append(event.text)

        self.adapter._while_busy = busy
        await self.take(1, "first")
        self.adapter._active_sessions = {self.adapter._ledger.get("1").session_key}
        await self.take(2, "the second one")
        self.assertEqual(seen, ["the second one"], "it may be the answer to Hermes's question")

    async def test_no_notes_or_a_broken_context_change_nothing(self):
        for turn, context in enumerate((None, "", "{not json", "[]", '{"notes": "x"}', '{"notes": []}'), 1):
            await self.take(turn, "hello", context)
            self.assertEqual(self.events[-1].text, "hello", context)

    def test_the_wording_is_the_one_every_harness_uses(self):
        turn = yantrik_harness.Turn.__new__(yantrik_harness.Turn)
        turn.context = NOW
        notes = sys.modules[base.adapter_mod.__package__ + ".notes"]
        self.assertEqual(notes.notes_before(NOW, "hi"), turn.notes_before("hi"))


if __name__ == "__main__":
    unittest.main()
