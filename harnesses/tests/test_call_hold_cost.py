"""Round 4 of #2097: a repeated word is dropped only where a word ends, and odd texts are looked at a limited number of times."""

import time
import unittest

import support  # noqa: F401  (puts lib on the path)
import call_as_text
import test_call_as_text as first
from test_call_as_text import GIVES_UP, NOTE_CALL, block
from test_call_hold import Rig


def run(reply, size, shown_before=""):
    hold = call_as_text.Hold(lambda text: False, shown_before=shown_before)
    out = "".join(hold.feed(reply[i:i + size]) for i in range(0, len(reply), size))
    return out + hold.end(reply)


class ARepeatedWordEndsWhereAWordEnds(Rig):
    def test_okay_after_ok_is_shown_whole(self):
        one, two = "OK\n\n" + block(NOTE_CALL), "OKAY, saved.\n\n" + block(NOTE_CALL)
        _, rec = self.ask(first.TWO, [one, two])
        self.assertIn("OKAY, saved.", self.lines(rec))
        self.assertNotIn("AY, saved.", self.lines(rec).replace("OKAY, saved.", ""))
        self.assertTrue(self.lines(rec).endswith(GIVES_UP))

    def test_at_any_cut(self):
        for size in (1, 3, 100):
            self.assertEqual(run("OKAY, saved.", size, "OK"), "OKAY, saved.", size)
            self.assertEqual(run("Done!", size, "Done"), "!", size)
            self.assertEqual(run("OK", size, "OK"), "", size)
            self.assertEqual(run("OK, saved.", size, "OK"), ", saved.", size)
            self.assertEqual(run("I will do that now. Then more.", size, "I will do that now."), " Then more.", size)

    def test_a_longer_word_that_begins_with_the_same_letters_is_shown(self):
        self.assertEqual(run("Doing it", 2, "Do"), "Doing it")


class Quickly(unittest.TestCase):
    def test_a_brace_and_a_quote_repeated_in_small_pieces(self):
        reply = '{"' * 10_000
        began = time.monotonic()
        self.assertEqual(run(reply, 4), reply)
        self.assertLess(time.monotonic() - began, 0.2)

    def test_many_small_json_lines_in_one_piece(self):
        reply = '{"a": 1}\n' * 2_200
        began = time.monotonic()
        self.assertEqual(run(reply, len(reply)), reply)
        self.assertLess(time.monotonic() - began, 0.2)

    def test_the_same_lines_in_small_pieces(self):
        reply = '{"a": 1}\n' * 2_200
        began = time.monotonic()
        self.assertEqual(run(reply, 7), reply)
        self.assertLess(time.monotonic() - began, 0.2)


if __name__ == "__main__":
    unittest.main()
