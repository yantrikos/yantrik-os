"""Something whole early, nothing called done that was not tried, and a second look (#1956): `lib/diligence.py` and its place in the loop."""

import json
import unittest
from unittest import mock

import test_mind_front as base  # noqa: F401  (puts the harness folders on the path)
from test_mind_front import frame, text_frames
from test_mind_round2 import Config, DONE, OwnThoughts, Refusing, paired, recording_turn

import diligence
import plain_loop
import yantrik_mind
from plain_loop import PlainLoop


def call(name, arguments, call_id):
    return [frame({"tool_calls": [{"index": 0, "id": call_id, "type": "function",
                                   "function": {"name": name, "arguments": json.dumps(arguments)}}]}), DONE]


class Hands:
    """A command tool that answers from a list."""

    def __init__(self, answers=()):
        self.answers, self.commands = list(answers), []

    def as_openai_tools(self):
        return [{"type": "function", "function": {"name": "run_command", "description": "", "parameters": {"type": "object"}}}]

    def call(self, name, arguments, timeout=None):
        self.commands.append(arguments.get("command"))
        return (self.answers.pop(0) if self.answers else "exit code 0 after 0.1 s, in /app.\n", False)

    def close(self):
        pass


class Rules(unittest.TestCase):
    def test_which_files_are_asked_for(self):
        for text, files in (
                ("Convert /app/src/program.cbl to Python and save it as /app/program.py.", ["/app/program.py"]),
                ("Put the best move into /app/move.txt, one per line.", ["/app/move.txt"]),
                ("Write a file called my_warrior.red that beats the others.", ["my_warrior.red"]),
                ("Read data.csv and tell me the sum.", []),
                ("The build fails. Fix it.", []),
                ("Create the page from https://example.org/a/b.html please", []),
                ("Write to me at torch.distributed.P2POp", [])):
            self.assertEqual(diligence.asked_files(text), files, text)

    def test_what_was_there_before_is_not_what_is_asked_for(self):
        listing = "exit code 0\n-rw-r--r-- 1 root root 48 Oct 28 image.ppm\n-rwxr-xr-x 1 root root 21 Oct 28 orig*\n"
        self.assertEqual(diligence.there_before(["/app/image.ppm", "image.c"], '{"command": "ls -la /app"}', listing), ["/app/image.ppm"])
        self.assertEqual(diligence.there_before(["a.py"], '{"command": "cat a.py"}', "cat: a.py: No such file or directory"), [])
        self.assertEqual(diligence.there_before(["a.py"], '{"command": "cat README"}', "write your work to a.py"[:-4] + "a.py and test it"), [])

    def test_which_call_makes_one(self):
        self.assertTrue(diligence.makes('{"command": "cat > /app/run.py <<EOF"}', ["/app/run.py"]))
        self.assertTrue(diligence.makes('{"path": "/app/run.py", "content": "x"}', ["/app/run.py"]))
        self.assertFalse(diligence.makes('{"command": "cat /app/run.py"}', ["/app/run.py"]))
        self.assertFalse(diligence.makes('{"command": "echo hi > /tmp/x"}', ["/app/run.py"]))

    def test_which_call_changes_files(self):
        for command in ("cat > a.c <<EOF", "sed -i s/a/b/ x", "make -j4", "gcc -o prog a.c", "git commit -m x", "cp a b"):
            self.assertTrue(diligence.changes_files("run_command", json.dumps({"command": command})), command)
        for command in ("ls -la", "cat a 2>/dev/null", "grep -r x . 2>&1 | head", "echo x > /tmp/t"):
            self.assertFalse(diligence.changes_files("run_command", json.dumps({"command": command})), command)

    def test_its_own_words_that_it_was_not_run(self):
        for words in ("This machine has no Python, so I verified the logic by inspection.", "I could not run the tests here.",
                      "It is untested on Windows.", "I wasn't able to test it."):
            self.assertTrue(diligence.says_untried(words), words)
        for words in ("All 12 tests pass.", "The meeting could not be moved.", "Done: the note is saved.", "It can run without a network."):
            self.assertFalse(diligence.says_untried(words), words)

    def test_the_verdict_of_the_second_look(self):
        self.assertEqual(diligence.finding("I tried five cases.\nHOLDS"), "")
        self.assertEqual(diligence.finding("no verdict at all"), "")
        self.assertEqual(diligence.finding("**FAILS** `run 3` printed 4, asked for 5"), "FAILS** `run 3` printed 4, asked for 5")
        self.assertEqual(diligence.finding("FAILS at first, then I saw my mistake.\nHOLDS"), "")


class InTheLoop(unittest.TestCase):
    class Mind(PlainLoop):
        diligent = True

        def _system(self):
            return "SYS"

    class Twice(Mind):
        looks_twice = True

    def make(self, script, hands=None, kind=None):
        opener, hands = Refusing(script), hands or Hands()
        return opener, hands, (kind or self.Mind)(Config(), hands, log=lambda m: None, opener=opener)

    def looks(self, n, first=0):
        return [call("run_command", {"command": "grep -r x%d ." % i}, "l%d" % (first + i)) for i in range(n)]

    def said(self, request):
        return [m["content"] for m in request["messages"] if m["role"] == "user"]

    def test_the_mind_is_and_other_loops_are_not(self):
        self.assertTrue(yantrik_mind.MindFront.diligent)
        self.assertFalse(PlainLoop.diligent or PlainLoop.looks_twice)

    def test_nothing_yet_is_said_once_after_eight_steps_and_again_after_ten_more(self):
        opener, _, loop = self.make(self.looks(20) + [call("run_command", {"command": "echo e4 > /app/move.txt"}, "w"), text_frames("done")])
        loop.answer(recording_turn("Put the best move into /app/move.txt")[0])
        told = [sum(s.startswith(diligence.NOTHING_YET) for s in self.said(r)) for r in opener.requests]
        self.assertEqual(told[:9], [0] * 8 + [1])
        self.assertEqual((told[17], told[18], told[-1]), (1, 2, 2))
        self.assertIn("/app/move.txt", [s for s in self.said(opener.requests[8]) if s.startswith(diligence.NOTHING_YET)][0])

    def test_nothing_yet_is_said_after_four_minutes(self):
        opener, _, loop = self.make(self.looks(2) + [text_frames("done")])
        clock = iter([0.0, 10.0, 250.0] + [260.0] * 20)
        with mock.patch.object(plain_loop, "time", mock.Mock(monotonic=lambda: next(clock))):
            loop.answer(recording_turn("Write /app/a.py")[0])
        self.assertEqual([any(s.startswith(diligence.NOTHING_YET) for s in self.said(r)) for r in opener.requests[:3]], [False, False, True])

    def test_nothing_is_said_when_it_stands_or_was_there_or_nothing_was_asked(self):
        ls = "exit code 0\n-rw-r--r-- 1 root root 48 Oct 28 input.tex\n"
        for request, script, answers in (
                ("Write /app/a.py", [call("run_command", {"command": "echo 1 > /app/a.py"}, "w")] + self.looks(14, 1), ()),
                ("Build input.tex without a warning", self.looks(14), [ls]),
                ("Mend the build", self.looks(14), ())):
            opener, _, loop = self.make(script + [text_frames("done")], Hands(answers))
            loop.answer(recording_turn(request)[0])
            self.assertFalse([s for r in opener.requests for s in self.said(r) if s.startswith(diligence.DESK)], request)

    def test_it_does_not_end_while_the_file_was_never_written(self):
        opener, hands, loop = self.make(self.looks(1) + [text_frames("This cannot be done."),
                                                         call("run_command", {"command": "echo {} > /app/re.json"}, "w"), text_frames("It lacks castling.")])
        loop.answer(recording_turn("Write the moves to /app/re.json")[0])
        self.assertTrue(self.said(opener.requests[2])[-1].startswith(diligence.NEVER_MADE))
        self.assertEqual(hands.commands[-1], "echo {} > /app/re.json")
        self.assertEqual(len(opener.requests), 4)
        # Said once: a mind that insists is heard.
        opener, _, loop = self.make(self.looks(1) + [text_frames("This cannot be done.")] * 2)
        loop.answer(recording_turn("Write the moves to /app/re.json")[0])
        self.assertEqual(len(opener.requests), 3)

    def test_a_question_back_is_an_answer(self):
        opener, _, loop = self.make(self.looks(1) + [text_frames("Which colour is to move?")])
        loop.answer(recording_turn("Put the best move into /app/move.txt")[0])
        self.assertEqual(len(opener.requests), 2)

    def test_what_was_not_run_is_tried(self):
        wrote = call("run_command", {"command": "echo 1 > /app/a.py"}, "w")
        opener, _, loop = self.make([wrote, text_frames("This machine has no Python, so I could not run it.")] + self.looks(1) + [text_frames("It runs.")])
        loop.answer(recording_turn("Write /app/a.py")[0])
        self.assertEqual(self.said(opener.requests[2])[-1], diligence.UNTRIED)
        self.assertEqual(len(opener.requests), 4)

    def test_after_a_no_it_is_not_pressed(self):
        opener, _, loop = self.make(self.looks(1) + [text_frames("You said no, so nothing was written; I could not run it.")],
                                    Hands(["REFUSED: the person said no"]))
        loop.answer(recording_turn("Write /app/a.py")[0])
        self.assertEqual(len(opener.requests), 2)

    def test_a_second_look_knows_only_the_request_and_its_finding_is_a_report(self):
        work = [call("run_command", {"command": "echo 1 > /app/a.py"}, "w")] + self.looks(3, 1) + [text_frames("All done, it works.")]
        look = [call("run_command", {"command": "python3 /app/a.py 3 2"}, "t"), text_frames("FAILS `a.py 3 2` hung; asked for an end")]
        mended = [call("run_command", {"command": "echo 2 > /app/a.py"}, "m"), text_frames("Mended.")]
        opener, hands, loop = self.make(work + look + mended + [text_frames("HOLDS")], kind=self.Twice)
        turn, events = recording_turn("Write /app/a.py, two at a time")[:2]
        loop.answer(turn)
        eyes = opener.requests[5]
        self.assertEqual(len(eyes["messages"]), 2, "the system text and one message: nothing of the work")
        self.assertIn("Write /app/a.py, two at a time", eyes["messages"][1]["content"])
        self.assertNotIn("All done", json.dumps(eyes))
        report = opener.requests[7]["messages"][-1]
        self.assertEqual((report["role"], report["name"]), ("tool", "second_look"))
        self.assertIn("hung; asked for an end", report["content"])
        self.assertNotIn("python3 /app/a.py 3 2", json.dumps(opener.requests[7]), "its trials stay its own")
        self.assertEqual(hands.commands[-1], "echo 2 > /app/a.py")
        self.assertTrue(paired(loop.messages))
        self.assertNotIn("HOLDS", json.dumps(loop.messages[-1]))

    def test_a_second_look_ends(self):
        endless = self.looks(40)
        work = [call("run_command", {"command": "echo 1 > /app/a.py"}, "w")] + self.looks(3, 1) + [text_frames("Done.")]
        opener, _, loop = self.make(work + endless, kind=self.Twice)
        loop.answer(recording_turn("Write /app/a.py")[0])
        self.assertLessEqual(len(opener.requests), len(work) + diligence.LOOK_STEPS)
        self.assertNotIn("tools", opener.requests[-1])

    def test_no_second_look_at_small_things_or_after_a_no(self):
        wrote = call("run_command", {"command": "echo 1 > /app/a.py"}, "w")
        for script, answers in (([wrote, text_frames("Done.")], ()),
                                (self.looks(5) + [text_frames("Here is what I found.")], ()),
                                ([wrote] + self.looks(4, 1) + [text_frames("Done.")], ["ok", "REFUSED: the person said no"])):
            opener, _, loop = self.make(script, Hands(answers), self.Twice)
            loop.answer(recording_turn("Do it")[0])
            self.assertEqual(len(opener.requests), len(script))

    def test_a_provider_that_fails_in_the_second_look_does_not_spoil_the_answer(self):
        work = [call("run_command", {"command": "echo 1 > /app/a.py"}, "w")] + self.looks(3, 1) + [text_frames("Done.")]
        opener, _, loop = self.make(work + [(401, b"no")], kind=self.Twice)
        loop.answer(recording_turn("Write /app/a.py")[0])
        self.assertEqual(loop.messages[-1]["content"], "Done.")


if __name__ == "__main__":
    unittest.main()
