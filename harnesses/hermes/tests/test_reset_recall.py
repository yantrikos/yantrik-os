"""A reset says so plainly and the next message carries the thread (#1519).

    python3 -m unittest discover -s harnesses/hermes/tests -p test_reset_recall.py
"""

import importlib.util
import pathlib
import unittest

_spec = importlib.util.spec_from_file_location("reset_recall", pathlib.Path(__file__).resolve().parent.parent / "reset_recall.py")
rr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(rr)


class ResetRecallTests(unittest.TestCase):
    def test_hermes_reset_text_becomes_plain_words(self):
        said = "Session auto-reset: context could not be compressed further (compression attempt 3/3)"
        self.assertTrue(rr.is_reset_notice(said))
        self.assertEqual(rr.plain_notice(said), rr.PLAIN_NOTICE)
        self.assertNotIn("compress", rr.PLAIN_NOTICE.lower())
        self.assertEqual(rr.plain_notice("Here is your note."), "Here is your note.")

    def test_the_next_message_after_a_reset_carries_the_recent_conversation_once(self):
        t = rr.Thread()
        t.heard("person", "Make a dashboard for today's market stats")
        t.heard("hermes", "I started a dashboard with three tiles.")
        self.assertEqual(t.preface("Please continue"), "Please continue", "no reset, nothing added")
        t.after_reset()
        out = t.preface("Please continue")
        self.assertIn("dashboard", out)
        self.assertTrue(out.endswith("Now the person says: Please continue"))
        self.assertEqual(t.preface("and then?"), "and then?", "made up for once")

    def test_recalled_memory_is_added_and_a_dead_memory_does_not_stop_the_turn(self):
        t = rr.Thread(recall=lambda q: "market dashboard, tiles: indices, FX, gold")
        t.heard("person", "market dashboard please")
        t.after_reset()
        self.assertIn("From memory: market dashboard, tiles", t.preface("continue"))

        def down(_q):
            raise OSError("memory is down")

        t = rr.Thread(recall=down)
        t.heard("person", "market dashboard please")
        t.after_reset()
        self.assertIn("market dashboard please", t.preface("continue"))

    def test_nothing_known_leaves_the_message_alone(self):
        t = rr.Thread()
        t.after_reset()
        self.assertEqual(t.preface("continue"), "continue")

    def test_long_turns_are_cut(self):
        t = rr.Thread()
        t.heard("person", "x" * 5000)
        t.after_reset()
        self.assertLess(len(t.preface("go")), 1500)


if __name__ == "__main__":
    unittest.main()
