"""One line a turn in the journal (#2128, point 3): what fired in the loop, as names and numbers. The real `MindFront` against the scripted
upstream and the fake bridge; never a word of what was said, of a file name or of a tool's arguments."""

import re
import unittest
from unittest import mock

import support  # noqa: F401
import circles
import plain_loop
import test_closing_loop as base
from mind_rig import ChatRig
from test_call_as_text import TWO_BLOCKS
from test_closing_loop import act, note

SECRET_TITLE = "Quokka-quarterly-secret"


def fields(line):
    return dict(part.split("=", 1) for part in line[len("turn: "):].split())


class Line(base.Rig):
    def turn_line(self, text="make a note called Clouds", script=(), **kw):
        self.log.clear()
        self.ask(text, script, **kw)
        lines = [m for m in self.log if m.startswith("turn: ")]
        self.assertEqual(len(lines), 1, self.log)
        return fields(lines[0]), lines[0]

    def test_a_plain_answer_is_one_step_and_nothing_else(self):
        f, line = self.turn_line(script=["Hello."])
        self.assertEqual(f["steps"], "1")
        for key in ("retries", "trims", "gists", "free_looks", "call_as_text"):
            self.assertEqual(f[key], "0", key)
        for key in ("pushes", "circles", "groups"):
            self.assertEqual(f[key], "-", key)
        self.assertEqual(f["end"], "done")
        self.assertRegex(line, r"thinking_s=\d+\.\d writing_s=\d+\.\d")

    def test_the_closing_is_named_when_it_ended_the_turn(self):
        f, _ = self.turn_line(script=[note()])
        self.assertEqual(f["steps"], "1")
        self.assertEqual(f["closing"], "ended(notes.new_note)")

    def test_and_why_not_when_it_did_not(self):
        f, _ = self.turn_line(script=[act("notes", "new_note", {"title": "Clouds"}), "Done."])
        self.assertEqual(f["steps"], "2")
        self.assertEqual(f["closing"], "no(still_to_do)")

    def test_a_push_is_named(self):
        f, _ = self.turn_line(script=[act("notes", "new_note", {"title": "Clouds"}), "Now I'll write the C file.", "Done."])
        self.assertEqual(f["pushes"], "said_not_done")

    def test_a_call_written_as_text_is_counted(self):
        f, _ = self.turn_line(text="make a note called Shopping with milk and bread, and book a haircut for thursday at 10",
                              script=[TWO_BLOCKS, "Done."])
        self.assertEqual(f["call_as_text"], "1")

    def test_going_round_in_circles_is_named(self):
        same = [("web_read", {"url": "http://x/%d" % 1}) for _ in range(circles.SAY_AT + 1)]
        f, _ = self.turn_line(text="read it", script=same + ["Done."])
        self.assertEqual(f["circles"], "say")

    def test_a_second_try_after_a_busy_provider_is_counted(self):
        with mock.patch.object(plain_loop, "WAITS", (0.01, 0.01)):
            f, _ = self.turn_line(script=[{"status": 503}, "Hello."])
        self.assertEqual(f["retries"], "1")
        self.assertEqual(f["steps"], "1")

    def test_old_results_cut_to_make_room_are_counted(self):
        self.mind.budget = 3000
        with mock.patch.dict(base.ANSWERS, {"web_read": "page " * 1000}):
            self.setUp()
            self.mind.budget = 3000
            f, _ = self.turn_line(text="read them", script=[("web_read", {"url": "http://x/%d" % n}) for n in range(4)] + ["Done."])
        self.assertGreater(int(f["trims"]) + int(f["gists"]), 0)
        self.assertGreater(int(f["gists"]), 0)

    def test_nothing_that_was_said_or_asked_is_in_it(self):
        text = "make a note called %s with my bank number" % SECRET_TITLE
        f, line = self.turn_line(text=text, script=[act("notes", "new_note", {"title": SECRET_TITLE, "text": "bank 12345"}), "Done."])
        for word in (SECRET_TITLE, "bank", "12345", "Quokka", "note called"):
            self.assertNotIn(word, line)
        self.assertRegex(line, r"^turn: [a-z_]+=[^ ]+( [a-z_]+=[^ ]+)*$")

    def test_a_turn_that_fails_still_has_its_line(self):
        self.log.clear()
        with mock.patch.object(plain_loop, "WAITS", ()):
            with self.assertRaises(plain_loop.ProviderError):
                self.ask("hi", [{"status": 503}])
        self.assertEqual(len([m for m in self.log if m.startswith("turn: ")]), 1)


class Memory(ChatRig):
    def line(self, **kw):
        self.log.clear()
        self.ask("what is my locker code?", script=["Hello."], **kw)
        lines = [m for m in self.log if m.startswith("turn: ")]
        self.assertEqual(len(lines), 1, self.log)
        return fields(lines[0])

    def test_memory_is_there(self):
        self.assertEqual(self.line()["memory"], "there")

    def test_memory_is_not_there_and_why(self):
        self.assertEqual(self.line(credential="")["memory"], "none(no_credential)")


if __name__ == "__main__":
    unittest.main()
