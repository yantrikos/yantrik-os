"""`lib/circles.py` and what the loop does with it: a mind that goes round in circles is told, and then ended (#1956)."""

import pathlib
import unittest

from support import recording_turn, said

import test_mind_front  # noqa: F401  (puts the harness folders on the path)
import test_mind_round2 as round2
from test_mind_front import call_frames, text_frames

import circles
import yantrik_mind
from circles import Circles


def rows(steps, seconds=0.1):
    c = Circles()
    return [c.step(s, seconds) for s in steps]


LS = ("run_command", '{"command": "ls"}', "exit code 0 after 0.1 s, in /app.\n\na.py")
RUN = ("run_command", '{"command": "python3 a.py"}', "exit code 1 after 0.4 s, in /app.\n\nKeyError: 'x'")


class Rule(unittest.TestCase):
    def test_the_same_again_counts_and_anything_new_begins_anew(self):
        self.assertEqual(rows([[LS], [LS], [LS]]), [0, 1, 2])
        changed = (RUN[0], RUN[1], RUN[2].replace("'x'", "'y'"))
        self.assertEqual(rows([[RUN], [RUN], [changed], [changed]]), [0, 1, 0, 1], "the same command with another answer is news")

    def test_going_from_one_to_the_other_is_a_circle_too(self):
        self.assertEqual(rows([[LS], [RUN], [LS], [RUN], [LS]]), [0, 0, 1, 2, 3])

    def test_a_step_with_one_new_call_in_it_is_new(self):
        self.assertEqual(rows([[LS], [LS, RUN], [LS, RUN]]), [0, 0, 1])

    def test_how_long_it_took_is_no_news(self):
        slower = (LS[0], LS[1], LS[2].replace("0.1 s", "0.3 s"))
        self.assertEqual(rows([[LS], [slower]]), [0, 1])
        in_the_answer = [("run_command", "{}", "exit code 0 after 0.1 s\n\nbest time %d ms" % t) for t in (30, 20)]
        self.assertEqual(rows([[x] for x in in_the_answer]), [0, 0], "a time in what the command says is news")

    def test_waiting_is_no_circle(self):
        waits = ("command_status", '{"job": "a1"}', "still running after 9m 10s (job a1).\n\n")
        self.assertEqual(rows([[waits]] * 30), [0] * 30)
        runs_on = ("run_command", "{}", "still running after 10 s (job a1).")
        self.assertEqual(rows([[runs_on]] * 5), [0] * 5)
        self.assertEqual(rows([[LS]] * 5, seconds=20), [0] * 5, "a step that took its time may be waiting for something")

    def test_waiting_in_between_does_not_hide_a_circle(self):
        waits = ("command_status", '{"job": "a1"}', "still running after 9m (job a1).")
        self.assertEqual(rows([[LS], [LS], [waits], [LS]]), [0, 1, 1, 2])

    def test_a_file_that_speaks_of_running_is_no_wait(self):
        reads = ("read_text", "{}", "notes\nthe job was still running")
        self.assertEqual(rows([[reads], [reads]]), [0, 1])

    def test_no_call_is_no_step(self):
        self.assertEqual(rows([[LS], [LS], []]), [0, 1, 1])


class Loop(unittest.TestCase):
    """The same in the loop itself."""

    Keeps, make = round2.OwnThoughts.Keeps, round2.OwnThoughts.make

    def go(self, script, text="tidy my notes"):
        opener, loop = self.make(script)
        turn, recorder = recording_turn(text)
        loop.answer(turn)
        return opener, loop, said(recorder)

    def test_it_is_told_once_and_may_go_another_way(self):
        same = [call_frames("read_page", {"p": 1}, "c%d" % i) for i in range(5)]
        opener, loop, words = self.go(same + [call_frames("read_page", {"p": 2}, "d"), text_frames("done")])
        told = [m["content"] for m in opener.requests[-1]["messages"] if str(m.get("content")).startswith(circles.TOLD)]
        self.assertEqual(told, [circles.GOES_ROUND % circles.SAY_AT])
        self.assertIn("done", words)

    def test_it_ends_when_it_goes_on(self):
        opener, loop, words = self.go([call_frames("read_page", {"p": 1}, "c%d" % i) for i in range(40)])
        self.assertEqual(len(loop.tools.calls), circles.END_AT + 1)
        self.assertIn(circles.ENDS % circles.END_AT, words)
        self.assertTrue(round2.paired(loop.messages))

    def test_many_steps_that_bring_something_are_let_go_on(self):
        opener, loop = self.make([call_frames("read_page", {"p": i}, "c%d" % i) for i in range(150)] + [text_frames("done")])
        loop.config.max_steps = 500
        turn, recorder = recording_turn("read them all")
        loop.answer(turn)
        self.assertEqual(len(loop.tools.calls), 150)
        self.assertIn("done", said(recorder))

    def test_the_word_is_not_left_for_the_next_request(self):
        script = [call_frames("read_page", {"p": 1}, "c%d" % i) for i in range(5)] + [(401, b"gone")]
        opener, loop = self.make(script)
        with self.assertRaises(Exception):
            loop.answer(recording_turn("tidy")[0])
        self.assertFalse(loop.messages and str(loop.messages[-1].get("content")).startswith(circles.TOLD))

    def test_the_minds_limit(self):
        self.assertEqual(yantrik_mind.MAX_STEPS, 500)


class Shipped(unittest.TestCase):
    def test_the_module_is_put_on_the_machine(self):
        root = pathlib.Path(circles.__file__).resolve().parents[2]
        self.assertIn("lib/circles.py", (root / "deploy/yantrik-os/stage-harnesses.sh").read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
