"""Recalled notes: which of two is the newer, and a label that says no more than is known (#2128, part 3). Offline, standard library only."""

import json
import time
import unittest

import support  # noqa: F401  (puts the harness folders on the path)

import mind_memory

from test_mind_front import MIND


class OneMinute(unittest.TestCase):
    """Two notes of the same minute: the seconds say which is the newer; else the minute is enough."""

    NOW = time.mktime((2026, 12, 29, 3, 50, 0, 0, 0, -1))

    def shown(self, *rows):
        return mind_memory.recalled(json.dumps({"results": [
            {"text": t, "rid": "r%d" % i, "source": "mind", "written_by": MIND, "created_at": at} for i, (t, at) in enumerate(rows)]}), self.NOW)

    def test_seconds_only_where_they_are_needed(self):
        lines = self.shown(("Rao, 100%", self.NOW - 299), ("Mehta", self.NOW - 290), ("tea", self.NOW - 900)).splitlines()
        self.assertEqual([line[2:line.index(" [")] for line in lines], ["Mehta", "Rao, 100%", "tea"])
        self.assertIn("03:45:10 (today)", lines[0])
        self.assertIn("03:45:01 (today)", lines[1])
        self.assertIn("03:35 (today)", lines[2])

    def test_the_label_does_not_say_that_the_fact_itself_was_read(self):
        row = {"text": "Their dentist is Dr. Rao.", "rid": "r1", "source": "read", "written_by": MIND, "created_at": self.NOW - 9}
        line = mind_memory.recalled(json.dumps({"results": [row]}), self.NOW)
        self.assertIn("[you noted it, in a chat where something had been read too, ", line)
        self.assertFalse(mind_memory.only_plain_notes(line), "and it is still not a plain note")


if __name__ == "__main__":
    unittest.main()
