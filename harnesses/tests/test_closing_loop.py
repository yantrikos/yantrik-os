"""The closing sentence in the Mind's loop (#2066): the real `MindFront` against `fake_openai.py`'s scripted upstream and
`fake_mcp_server.py` as the bridge, which records every call's arguments."""

import json
import os
import tempfile
import threading
import unittest
from datetime import date, timedelta
from unittest import mock

import support
from support import recording_turn, said

import closing
import yantrik_mind
from fake_openai import Upstream
from yantrik_harness import McpTools

KEY = "ygw-" + "ab12" * 16
ACCEPTED = "accepted: True, settled: True"
ASKED = "The person at the machine was asked and allowed this once, just now, for exactly these arguments.\n"
TOMORROW = (date.today() + timedelta(days=1)).isoformat()


def words(rec):
    """What was said to the person, the trail's lines (⚙️ …) left out."""
    return "".join(d for d in rec.deltas if "⚙️" not in d).strip()


def answer(summary, body=None, shown=None):
    return "\n".join([summary, ACCEPTED, "revision: 3f"] + (["shown: " + shown] if shown else [])
                     + ([json.dumps(body, indent=2)] if body is not None else []) + ["state: {}"])


NOTE = answer("Note made", {"filename": "note-1.md", "title": "Clouds", "saved": True})
EVENT = answer("Added: Dentist", {"added": "Dentist", "on": TOMORROW + " 15:00", "id": "evt-9", "all_day": False})
ANSWERS = {"notes.new_note": NOTE, "calendar.add_event": EVENT,
           "email.send_mail": "REFUSED — nothing was run. refused: the person at the machine was asked to allow email.send_mail and said no. Nothing was run.",
           "shell.set_volume": answer("Volume set", {"volume": 65, "muted": False})}
NOTE_CALL = ("os_act", {"app": "notes", "action": "new_note", "args": {"title": "Clouds"}})


def act(app, action, args, then_say=None, inside=False):
    given = {"app": app, "action": action, "args": dict(args)}
    if then_say is not None:
        (given["args"] if inside else given)["then_say"] = then_say
    return ("os_act", given)


class Rig(unittest.TestCase):
    env = {}

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="closing-")
        self.upstream = Upstream()
        self.addCleanup(self.upstream.stop)
        self.calls = os.path.join(self.dir, "calls.jsonl")
        answers = os.path.join(self.dir, "answers.json")
        with open(answers, "w") as f:
            json.dump(ANSWERS, f)
        settings = os.path.join(self.dir, "mind.env")
        with open(settings, "w") as f:
            f.write("YM_GATEWAY_URL=%s\nYM_GATEWAY_KEY=%s\nYM_PRIMARY_BRAIN=yantrik-gateway:picked\n" % (self.upstream.url, KEY))
        self.tools = McpTools("Test", "1", command=["python3", support.FAKE_MCP, "normal"], timeout=20,
                              env={"FAKE_MCP_CALLS": self.calls, "FAKE_MCP_ANSWERS": answers})
        self.addCleanup(self.tools.close)
        self.log = []
        self.config = yantrik_mind.FrontConfig(settings, hosts=(self.upstream.url.split("/")[2],))
        patch = mock.patch.dict(os.environ, self.env)
        patch.start()
        self.addCleanup(patch.stop)
        self.mind = yantrik_mind.MindFront(self.config, self.tools, log=self.log.append)

    def ask(self, text="note it", script=(), mind=None):
        self.upstream.script = list(script)
        turn, recorder = recording_turn(text)
        (mind or self.mind).answer(turn)
        return turn, recorder

    def bridge(self):
        if not os.path.exists(self.calls):
            return []
        with open(self.calls) as f:
            return [json.loads(line) for line in f if line.strip()]

    def closings(self):
        return [m for m in self.log if m.startswith("closing:")]


class TheTurnEndsWithTheAct(Rig):
    def test_the_act_and_its_sentence_are_one_call_to_the_model(self):
        _, rec = self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made.")])
        self.assertEqual(len(self.upstream.bodies), 1, "no call after the act")
        self.assertEqual(words(rec), "The note “Clouds” is made.")
        self.assertEqual(self.closings(), ["closing: sentence"])

    def test_the_field_is_in_the_schema_of_os_act_alone(self):
        self.ask(script=["ok"])
        tools = {t["function"]["name"]: t["function"] for t in self.upstream.bodies[0]["tools"]}
        self.assertIn("then_say", tools["os_act"]["parameters"]["properties"])
        for name, tool in tools.items():
            if name != "os_act":
                self.assertNotIn("then_say", json.dumps(tool), name)

    def test_the_field_reaches_nothing(self):
        for inside in (False, True):
            self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made.", inside=inside)])
        self.assertEqual(len(self.bridge()), 2)
        for sent in self.bridge():
            self.assertEqual(sent["arguments"], {"app": "notes", "action": "new_note", "args": {"title": "Clouds"}})
        self.assertNotIn("then_say", json.dumps(self.mind.messages))

    def test_the_field_is_in_no_card_and_no_trail_line(self):
        _, rec = self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made.")])
        self.assertNotIn("then_say", json.dumps(rec.events))
        self.assertNotIn("then_say", said(rec))

    def test_the_field_inside_another_tool_never_reaches_it(self):
        self.ask(script=[("web_read", {"url": "http://x", "then_say": "Done."}), "Read it."])
        self.assertEqual(self.bridge(), [{"name": "web_read", "arguments": {"url": "http://x"}}])
        self.assertEqual(len(self.upstream.bodies), 2, "a page was read: the model sees it and says the last word")
        self.assertNotIn("then_say", json.dumps(self.upstream.bodies[1]["messages"]))

    def test_a_field_that_is_a_number_or_a_list_ends_nothing(self):
        for value in (5, ["The note is made."]):
            self.upstream.bodies.clear()
            self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say=value), "Made."])
            self.assertEqual(len(self.upstream.bodies), 2, value)

    def test_the_conversation_holds_an_ordinary_finished_turn(self):
        self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made."), "Yes."], text="note it")
        self.ask(text="and again", script=["ok"])
        sent = self.upstream.bodies[-1]["messages"]
        roles = [m["role"] for m in sent]
        self.assertEqual(roles, ["system", "user", "assistant", "tool", "assistant", "user"])
        self.assertEqual(sent[4]["content"], "The note “Clouds” is made.")
        self.assertNotIn("tool_calls", sent[4])

    def test_the_sentence_is_redacted_like_every_answer(self):
        keyed = answer("Note made", {"filename": "n.md", "title": KEY})
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": keyed}), f)
        _, rec = self.ask(script=[act("notes", "new_note", {"title": KEY}, then_say="The note “%s” is made." % KEY)])
        self.assertNotIn(KEY, words(rec))
        self.assertNotIn(KEY, json.dumps(self.mind.messages))
        self.assertIn("<redacted>", words(rec))

    def test_a_sentence_that_says_too_much_is_dropped_for_the_desktops_line(self):
        _, rec = self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="Done, and I also told Anna.")])
        self.assertEqual(len(self.upstream.bodies), 1)
        self.assertEqual(words(rec), "The note “Clouds” is there.")
        self.assertEqual(self.closings(), ["closing: line (second_deed)"])

    def test_without_the_models_sentence_it_goes_on_as_today(self):
        _, rec = self.ask(script=[act("notes", "new_note", {"title": "Clouds"}), "Made it."])
        self.assertEqual(len(self.upstream.bodies), 2)
        self.assertEqual(words(rec), "Made it.")
        self.assertEqual(self.closings(), ["closing: dropped (no_sentence)"])

    def test_the_log_has_one_line_a_turn_and_never_the_words(self):
        self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="Secret words here.")])
        self.assertEqual(len(self.closings()), 1)
        self.assertNotIn("Secret", " ".join(self.log))


class TheTurnGoesOn(Rig):
    def goes_on(self, script, text="note it"):
        self.ask(text=text, script=script + ["Last word."])
        return len(self.upstream.bodies)

    def test_two_calls_in_one_answer(self):
        calls = [act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made."),
                 act("calendar", "add_event", {"title": "Dentist", "date": TOMORROW, "time": "15:00"})]
        self.assertEqual(self.goes_on([{"calls": calls}]), 2)

    def test_a_refused_mail_and_then_a_note_with_all_done(self):
        mail = act("email", "send_mail", {"to": "a@b.c", "subject": "x", "body": "y"})
        self.assertEqual(self.goes_on([mail, act("notes", "new_note", {"title": "Clouds"}, then_say="All done.")]), 3)
        self.assertNotIn("closing: sentence", self.closings())

    def test_a_page_read_in_the_turn(self):
        self.assertEqual(self.goes_on([("web_read", {"url": "http://x"}), act("notes", "new_note", {"title": "Clouds"}, then_say="The note is made.")]), 3)

    def test_an_act_that_is_not_on_the_list(self):
        self.assertEqual(self.goes_on([act("shell", "files_go", {"path": "~"}, then_say="You are in your folder.")]), 2)

    def test_an_act_that_was_refused(self):
        self.assertEqual(self.goes_on([act("email", "send_mail", {"to": "a@b.c"}, then_say="Sent.")]), 2)

    def test_an_act_the_bridge_says_the_person_was_asked_about(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": ASKED + NOTE}), f)
        self.assertEqual(self.goes_on([act("notes", "new_note", {"title": "Clouds"}, then_say="The note is made.")]), 2)

    def test_a_file_that_was_asked_for(self):
        self.assertEqual(self.goes_on([act("notes", "new_note", {"title": "Clouds"}, then_say="The note is made.")],
                                      text="please write a file called plan.txt with my day in it"), 2)

    def test_stop_between_the_act_and_the_sentence(self):
        turn, rec = recording_turn("note it")
        real = self.tools.call

        def call_then_stop(name, arguments, timeout=None):
            out = real(name, arguments, timeout)
            turn.cancelled.set()
            return out

        self.upstream.script = [act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made.")]
        with mock.patch.object(self.tools, "call", call_then_stop):
            self.mind.answer(turn)
        self.assertNotIn("is made", words(rec))
        self.assertEqual(words(rec), "(stopped.)")
        self.assertEqual(len(self.upstream.bodies), 1)


class TheSwitchIsOff(Rig):
    env = {"YANTRIK_MIND_CLOSING": "0"}

    def test_the_requests_are_byte_for_byte_today_s(self):
        sent = self.upstream
        _, rec = self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, then_say="The note “Clouds” is made."), "Made it."])
        self.assertEqual(len(sent.bodies), 2, "the act and then the model's own last word")
        self.assertEqual(json.dumps(sent.bodies[0]["tools"]), json.dumps(self.tools.as_openai_tools()))
        self.assertNotIn("then_say", json.dumps(sent.bodies[0]))
        self.assertEqual(self.closings(), [])
        self.assertEqual(words(rec), "Made it.")


if __name__ == "__main__":
    unittest.main()
