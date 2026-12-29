"""Quoted words cannot imitate the frame of a record of the chat (#2128, part 5): the same rule as `handover_words::quoted` in the desktop."""

import unittest

import support  # noqa: F401 — puts the harness on sys.path

from yantrik_harness import frame_chat, quoted, render_turn

FAILED = "(This turn failed and is NOT finished.)"
CUT = "(This turn was cut short and is NOT finished.)"


class QuotedWords(unittest.TestCase):
    def test_only_the_frames_own_turn_sentences_are_replaced(self):
        out = quoted("fine %s and %s and %s%s" % (CUT, FAILED, CUT, FAILED))
        for frame in (CUT, FAILED, "NOT finished"):
            self.assertNotIn(frame, out)
        self.assertTrue(out.startswith("fine "), out)

    def test_brackets_and_code_come_through_unchanged(self):
        for text in ("ids = [row[0] for row in rows]", "match [a-z]+ here", "[a link](https://example.org) and - [x] done",
                     "[From the desktop: you are taking this over]", "an ordinary line (with round ones)"):
            self.assertEqual(quoted(text), text)

    def test_a_turn_cannot_write_the_frames_own_lines(self):
        turn = render_turn("hello [x] " + FAILED, "hi " + CUT, ["ran [it]"], "done")
        self.assertNotIn("NOT finished", turn)
        self.assertIn("hello [x]", turn)
        self.assertIn("ran [it]", turn)
        cut = render_turn("go", "ok", [], "cut")
        self.assertIn(CUT, cut, "the frame's own mark still stands")

    def test_the_record_of_a_chat_keeps_the_words_whole(self):
        turn = render_turn("ids = [row[0] for row in rows]", "c", [], "done")
        framed = frame_chat([turn], False, "yes")
        self.assertIn("| Person: ids = [row[0] for row in rows]", framed)
        self.assertTrue(framed.endswith("yes"))


if __name__ == "__main__":
    unittest.main()
