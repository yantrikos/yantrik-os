"""How a turn ends when the model wrote its call as text (#2097, round 2): what is said, what is kept, what is shown on the way. The real
`MindFront` against the scripted upstream (which can send a reply in pieces) and the fake bridge."""

import json
import os
import threading
import time
import unittest

import test_call_as_text as first
from bridge_answers import told as bridge
from support import FAKE_MCP, recording_turn
from test_closing_loop import act, note

import yantrik_mind
from yantrik_harness import McpTools

CHECK = "Check what was done before you ask again."
CUT = '{"app": "notes", "action": "new_note", "args": {"title": "Shop'


class Rig(first.Rig):
    def with_commands(self):
        self.tools.close()
        self.tools = McpTools("Test", "1", command=["python3", FAKE_MCP, "commands"], timeout=20,
                              env={"FAKE_MCP_CALLS": self.calls, "FAKE_MCP_ANSWERS": os.path.join(self.dir, "answers.json")})
        self.addCleanup(self.tools.close)
        self.mind = yantrik_mind.MindFront(self.config, self.tools, log=self.log.append)


class NothingWasDoneOnlyWhenItIsTrue(Rig):
    def test_after_a_command_it_is_not_said(self):
        self.with_commands()
        _, rec = self.ask(first.TWO, [("run_command", {"command": "mkdir shopping"}), first.TWO_BLOCKS, first.TWO_BLOCKS])
        self.assertEqual(len(self.bridge()), 1)
        self.assertNotIn("Nothing was done", self.lines(rec))
        self.assertTrue(self.lines(rec).endswith(CHECK), self.lines(rec))

    def test_after_an_act_whose_answer_did_not_come_in_time_it_is_not_said(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump({"notes.new_note": bridge("notes", "new_note", {"title": "Clouds"}, settled=False)}, f)
        _, rec = self.ask(first.TWO, [act("notes", "new_note", {"title": "Clouds"}), first.TWO_BLOCKS, first.TWO_BLOCKS])
        self.assertNotIn("Nothing was done", self.lines(rec))
        self.assertTrue(self.lines(rec).endswith(CHECK), self.lines(rec))

    def test_after_a_look_at_the_apps_it_is_not_said_either(self):
        _, rec = self.ask(first.TWO, [("os_apps", {}), first.TWO_BLOCKS, first.TWO_BLOCKS])
        self.assertNotIn("Nothing was done", self.lines(rec))
        self.assertTrue(self.lines(rec).endswith(CHECK), self.lines(rec))

    def test_what_is_known_to_be_done_is_named_and_the_rest_is_not(self):
        self.with_commands()
        _, rec = self.ask(first.TWO, [("run_command", {"command": "mkdir shopping"}), note("book the haircut"),
                                      first.block(first.EVENT_CALL), first.block(first.EVENT_CALL)])
        self.assertIn("The note “Clouds” is saved. The rest was not done.", self.lines(rec))
        self.assertNotIn("Nothing was done", self.lines(rec))

    def test_with_no_call_at_all_it_is_said(self):
        _, rec = self.ask(first.TWO, [first.TWO_BLOCKS, first.TWO_BLOCKS])
        self.assertIn("Nothing was done.", self.lines(rec))


class ACallCutOffHalfway(Rig):
    def test_is_not_shown_as_code(self):
        for reply in (CUT, "```json\n" + CUT):
            _, rec = self.ask(first.TWO, [reply, reply])
            for code in ("new_note", "```", '"app"', "{", "Shop"):
                self.assertNotIn(code, self.lines(rec), reply[:30])
            self.assertIn("Nothing was done.", self.lines(rec), reply[:30])
            self.assertEqual(self.bridge(), [])


class JsonThatWasAskedForIsNotHeld(Rig):
    def test_it_is_shown_as_it_comes(self):
        long = json.dumps(first.NOTE_CALL | {"args": {"title": "Shopping", "text": "milk, bread, eggs, " * 12}}, indent=2)
        pieces = [long[i:i + 40] for i in range(0, len(long), 40)]
        turn, rec = recording_turn("give me the JSON for a new note called Shopping")
        seen = []

        def before(i):
            if i == len(pieces) - 1:
                # Until enough of it is there, not until the first of it is: a slow runner had 80 of the 100 (31 December).
                for _ in range(100):
                    if len("".join(rec.deltas)) > 100:
                        break
                    time.sleep(0.05)
                seen.append("".join(rec.deltas))

        self.upstream.script = [{"pieces": pieces, "before": before}]
        self.mind.answer(turn)
        self.assertGreater(len(seen[0]), 100, "shown before the last piece was sent, not at the end")
        self.assertEqual("".join(rec.deltas).strip(), long.strip())


class AfterGivingUp(Rig):
    def test_the_history_holds_the_sentence_and_not_the_code(self):
        self.ask(first.TWO, [first.TWO_BLOCKS, first.TWO_BLOCKS])
        kept = json.dumps(self.mind.messages)
        for code in ("new_note", "add_event", "```", first.ASKED):
            self.assertNotIn(code, kept)
        self.assertEqual(self.mind.messages[-1], {"role": "assistant", "content": first.GIVES_UP})
        self.upstream.bodies.clear()
        self.ask("and now?", ["Tell me what to do."])
        self.assertNotIn("new_note", json.dumps(self.upstream.bodies[0]["messages"][1:]), "past the desktop's own rules")

    def test_what_was_done_before_stays_in_it(self):
        self.ask(first.TWO, [note("book the haircut"), first.block(first.EVENT_CALL), first.block(first.EVENT_CALL)])
        kept = json.dumps(self.mind.messages)
        self.assertIn("tool_call_id", kept)
        self.assertNotIn("add_event", kept)
        self.assertIn("The rest was not done.", self.mind.messages[-1]["content"])


class AfterAStop(Rig):
    def test_it_says_stopped_and_not_the_sentence(self):
        turn, rec = recording_turn(first.TWO)

        def before(i):
            if i == 1:
                time.sleep(0.4)
                turn.cancelled.set()

        self.upstream.script = [{"pieces": [first.TWO_BLOCKS, " "], "before": before}]
        self.mind.answer(turn)
        self.assertEqual(len(self.upstream.bodies), 1)
        self.assertEqual("".join(rec.deltas).strip(), "(stopped.)")
        self.assertEqual(self.bridge(), [])


if __name__ == "__main__":
    unittest.main()
