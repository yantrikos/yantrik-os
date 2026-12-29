"""What the person sees of a reply that holds a call, however slowly or oddly it arrives (#2097, round 3). The real `MindFront` against the
scripted upstream, with replies cut in pieces of 1, 4 and 7 signs and with a clock that runs slowly (no real waiting)."""

import json
import random
import time
import unittest
from unittest import mock

import test_call_as_text as first
import call_as_text
from support import recording_turn
from test_call_as_text import GIVES_UP, NOTE_CALL, block

CODE = ("new_note", "```", '"app"', '"action"', "{", "[", "`", "<tool_call>")


class Slow:
    """A clock that moves only when the upstream sends a piece."""

    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now


class Rig(first.Rig):
    def ask_slowly(self, reply, size, per_second, text=first.TWO):
        clock = Slow()

        def tick(_):
            clock.now += 1.0 / per_second

        said = {"pieces": [reply[i:i + size] for i in range(0, len(reply), size)], "before": tick}

        class Held(call_as_text.Hold):
            def __init__(self, looks, _clock=None, *rest, **kw):
                super().__init__(looks, clock, *rest, **kw)

        with mock.patch.object(call_as_text, "Hold", Held):
            return self.ask(text, [said, said])

    def never_shown(self, rec, why):
        lines = self.lines(rec)
        for sign in CODE:
            self.assertNotIn(sign, lines, why)
        self.assertTrue(lines.endswith(GIVES_UP), (why, lines))
        self.assertEqual(self.bridge(), [])


def dump(call, order):
    return json.dumps({key: call[key] for key in order})


class ASlowModelBeatsNoHalfSecond(Rig):
    def test_a_call_that_begins_with_action_or_app_at_five_pieces_a_second(self):
        for order in (("action", "app", "args"), ("app", "action", "args")):
            self.ask_slow(order, 2)

    def test_a_call_that_begins_with_name_and_arguments_at_fifteen(self):
        reply = json.dumps({"name": "os_act", "arguments": {"app": "notes", "action": "new_note", "args": {"title": "Shopping"}}})
        for size in (4, 1):
            _, rec = self.ask_slowly(reply, size, 15 if size == 4 else 60)
            self.never_shown(rec, "name/arguments, pieces of %d" % size)

    def test_a_call_that_begins_with_args_at_thirty(self):
        long = NOTE_CALL | {"args": {"title": "Shopping", "text": "milk, bread, eggs, butter, cheese, apples, " * 2}}
        _, rec = self.ask_slowly(dump(long, ("args", "action", "app")), 4, 30)
        self.never_shown(rec, "args first")

    def test_a_fenced_call_and_one_after_a_sentence_too(self):
        for reply in (block(NOTE_CALL), "I will do that now.\n\n" + dump(NOTE_CALL, ("args", "app", "action"))):
            _, rec = self.ask_slowly(reply, 4, 5)
            self.never_shown(rec, reply[:20])

    def ask_slow(self, order, rate):
        _, rec = self.ask_slowly(dump(NOTE_CALL, order), 4, rate)
        self.never_shown(rec, str(order))

    def test_a_block_that_is_no_call_is_shown_when_it_is_whole_however_slow(self):
        reply = json.dumps({"note": "milk and bread, " * 30, "done": True})
        _, rec = self.ask_slowly(reply, 4, 5, "tell me about it")
        self.assertEqual(self.lines(rec), reply)

    def test_what_is_held_is_let_go_at_a_much_higher_limit(self):
        reply = '{"note": "' + "milk " * 1200 + '" '        # never closed
        turn_text = "tell me about it"
        _, rec = self.ask_slowly(reply, 7, 100, turn_text)
        self.assertIn("milk milk", self.lines(rec))


class CodeOnTheSameLineAsWords(Rig):
    def pieces(self, reply):
        for size in (1, 4, 7, len(reply)):
            yield {"pieces": [reply[i:i + size] for i in range(0, len(reply), size)]}

    def test_it_is_never_shown_and_nothing_stands_alone_on_the_screen(self):
        call = json.dumps(NOTE_CALL)
        for reply in ("I will run " + call, "- " + call, "[" + call + "]", "<tool_call>" + call + "</tool_call>", "`" + call + "`",
                      "Doing it: `" + call + "`", "I will run\n" + call + "\nnow", 'I will run {\n  "action": "new_note", "app": "notes"}'):
            for said in self.pieces(reply):
                _, rec = self.ask(first.TWO, [said, said])
                self.never_shown(rec, reply[:24])

    def test_braces_that_are_no_json_pass_at_once(self):
        reply = "Set {name} to {x} and {\n not json}, [a] `b` <tool> go."
        for said in self.pieces(reply):
            _, rec = self.ask("tell me about it", [said])
            self.assertEqual(self.lines(rec), reply)

    def test_a_brace_at_the_end_of_a_piece_is_kept_back_and_then_let_go(self):
        turn, rec = recording_turn("tell me about it")
        seen = []
        pieces = ["Set ", "{", "name} to x, ", "and then more words follow here", " and ", "{", "\n", "  ", "plain}"]

        def before(i):
            time.sleep(0.15)                # what the loop made of the piece before
            seen.append("".join(rec.deltas))

        self.upstream.script = [{"pieces": pieces, "before": before}]
        self.mind.answer(turn)
        self.assertEqual(seen[1], "Set ", "the brace may open a call")
        self.assertEqual(seen[2], "Set ", "still: a brace may be followed by a quote")
        self.assertEqual(seen[3], "Set {name} to x, ", "it was no call, and it is shown")
        self.assertEqual("".join(rec.deltas), "".join(pieces))


class AfterAHarmlessBlock(Rig):
    def test_a_call_that_follows_a_long_example_is_not_shown(self):
        example = "```python\n" + "x = 1\n" * 40 + "```\n"
        for reply in ("Look:\n" + example + "And now:\n" + block(NOTE_CALL), example + dump(NOTE_CALL, ("action", "app"))):
            for size in (1, 7, len(reply)):
                said = {"pieces": [reply[i:i + size] for i in range(0, len(reply), size)]}
                _, rec = self.ask(first.TWO, [said, said])
                self.assertIn("x = 1\n" * 40, self.lines(rec), "the example is shown")
                self.never_shown_after_example(rec)

    def never_shown_after_example(self, rec):
        lines = self.lines(rec)
        for sign in ("new_note", '"app"', "{"):
            self.assertNotIn(sign, lines)
        self.assertTrue(lines.endswith(GIVES_UP), lines)


class NothingIsLostOrDoubled(unittest.TestCase):
    def test_a_reply_without_a_call_comes_out_whole_at_any_cut(self):
        rng = random.Random(2097)
        parts = ["{", "}", '"', '"a"', ":", " ", "  ", "\n", "\n\n", "```", "``", "`", "[", "]", "<tool_call>", "<tool", "word", "x = 1",
                 "{\n", '{"', "{ ", "1", ","]
        for _ in range(400):
            reply = "".join(rng.choice(parts) for _ in range(rng.randint(1, 60)))
            if call_as_text.find(reply, {"os_act"}):
                continue
            for _ in range(5):
                hold, out, i = call_as_text.Hold(lambda text: call_as_text.find(text, {"os_act"}), lambda: 0.0), [], 0
                while i < len(reply):
                    step = rng.randint(1, 9)
                    out.append(hold.feed(reply[i:i + step]))
                    i += step
                out.append(hold.end(reply))
                self.assertEqual("".join(out), reply)


class Quickly(unittest.TestCase):
    def test_a_long_line_of_nothing_but_spaces_does_not_take_minutes(self):
        hold, began = call_as_text.Hold(lambda text: False), time.monotonic()
        shown = "".join(hold.feed(" ") for _ in range(200_000)) + hold.end(" " * 200_000)
        self.assertEqual(shown, " " * 200_000)
        self.assertLess(time.monotonic() - began, 5)

    def test_nor_do_a_brace_and_spaces(self):
        hold, began = call_as_text.Hold(lambda text: False), time.monotonic()
        reply = "{" + " " * 100_000
        shown = "".join(hold.feed(c) for c in reply) + hold.end(reply)
        self.assertEqual(shown, reply)
        self.assertLess(time.monotonic() - began, 5)


class TheSameSentenceTwice(Rig):
    def test_it_is_read_once(self):
        said = "I will do that now.\n\n" + block(NOTE_CALL)
        for size in (1, 7, len(said)):
            reply = {"pieces": [said[i:i + size] for i in range(0, len(said), size)]}
            _, rec = self.ask(first.TWO, [reply, reply])
            self.assertEqual(self.lines(rec).count("I will do that now."), 1, self.lines(rec))
            self.assertTrue(self.lines(rec).endswith(GIVES_UP))

    def test_another_sentence_is_shown(self):
        one = "I will do that now.\n\n" + block(NOTE_CALL)
        two = "Let me try again.\n\n" + block(NOTE_CALL)
        _, rec = self.ask(first.TWO, [one, two])
        self.assertIn("I will do that now.", self.lines(rec))
        self.assertIn("Let me try again.", self.lines(rec))


if __name__ == "__main__":
    unittest.main()
