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
from bridge_answers import told as bridge
from support import recording_turn, said

import closing
import yantrik_mind
from fake_openai import Upstream
from yantrik_harness import McpTools

KEY = "ygw-" + "ab12" * 16
ASKED = "The person at the machine was asked and allowed this once, just now, for exactly these arguments.\n"
TOMORROW = (date.today() + timedelta(days=1)).isoformat()
WEEKDAY = (date.today() + timedelta(days=1)).strftime("%A %-d %B")

NOTE = bridge("notes", "new_note", {"filename": "note-1.md", "title": "Clouds", "saved": True})
EVENT = bridge("calendar", "add_event", {"added": "Dentist", "on": TOMORROW + " 15:00", "id": "evt-9", "all_day": False})
VOLUME = bridge("shell", "set_volume", {"volume": 65, "muted": False})
ANSWERS = {"notes.new_note": NOTE, "calendar.add_event": EVENT, "shell.set_volume": VOLUME,
           "email.send_mail": "REFUSED — nothing was run. refused: the person at the machine was asked to allow email.send_mail and said no. Nothing was run."}


def words(rec):
    """What was said to the person, the trail's lines (⚙️ …) left out."""
    return "".join(d for d in rec.deltas if "⚙️" not in d).strip()


def act(app, action, args, left=None, inside=False, **more):
    given = {"app": app, "action": action, "args": dict(args)}
    if left is not None:
        (given["args"] if inside else given)["still_to_do"] = left
    given.update(more)
    return ("os_act", given)


def note(left="nothing", **more):
    return act("notes", "new_note", {"title": "Clouds"}, left, **more)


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

    def ask(self, text="make a note called Clouds", script=(), mind=None):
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
    def test_the_act_that_finishes_it_is_one_call_to_the_model(self):
        _, rec = self.ask(script=[note()])
        self.assertEqual(len(self.upstream.bodies), 1, "no call after the act")
        self.assertEqual(words(rec), "The note “Clouds” is saved.")
        self.assertEqual(self.closings(), ["closing: ended (notes.new_note)"])

    def test_the_field_is_in_the_schema_of_os_act_alone_as_a_flag(self):
        self.ask(script=["ok"])
        tools = {t["function"]["name"]: t["function"] for t in self.upstream.bodies[0]["tools"]}
        self.assertIn("still_to_do", tools["os_act"]["parameters"]["properties"])
        field = tools["os_act"]["parameters"]["properties"]["still_to_do"]
        self.assertEqual(field["type"], "string")
        self.assertIn("still to do or to answer after this act", field["description"])
        self.assertNotIn("still_to_do", tools["os_act"]["parameters"].get("required", []), "a provider refuses a call that lacks a required field")
        self.assertTrue(field["description"].startswith("Always say it"))
        for name, tool in tools.items():
            self.assertNotIn("then_say", json.dumps(tool), name)
            if name != "os_act":
                self.assertNotIn("still_to_do", json.dumps(tool), name)

    def test_the_field_reaches_nothing_wherever_the_model_puts_it(self):
        inside_a_text = {"app": "notes", "action": "new_note", "args": json.dumps({"title": "Clouds", "still_to_do": "nothing"})}
        # As a model at home writes it: a real line break inside the text, which yos-mcp reads and a strict reading does not.
        loose = {"app": "notes", "action": "new_note", "args": '{"title": "Clouds", "text": "one\ntwo", "still_to_do": "nothing"}'}
        for script in (note(), note(inside=True), ("os_act", inside_a_text),
                       act("notes", "new_note", {"title": "Clouds", "extra": [{"still_to_do": "nothing"}]}, "nothing"), ("os_act", loose)):
            self.ask(script=[script])
        sent = self.bridge()
        self.assertEqual(len(sent), 5)
        self.assertEqual(json.loads(sent[4]["arguments"]["args"]), {"title": "Clouds", "text": "one\ntwo"})
        for one in sent:
            self.assertNotIn("still_to_do", json.dumps(one))
        self.assertEqual(sent[0]["arguments"], {"app": "notes", "action": "new_note", "args": {"title": "Clouds"}})
        self.assertEqual(sent[2]["arguments"]["args"], json.dumps({"title": "Clouds"}, ensure_ascii=False))
        self.assertNotIn("still_to_do", json.dumps(self.mind.messages))
        self.assertEqual(self.closings(), ["closing: ended (notes.new_note)"] * 5)

    def test_a_text_that_does_not_parse_goes_on_as_it_is(self):
        broken = {"app": "notes", "action": "new_note", "args": '{"title": "Clouds", "still_to_do": "nothing"'}
        self.ask(script=[("os_act", broken), "Done."])
        self.assertEqual(self.bridge()[0]["arguments"]["args"], broken["args"])
        self.assertEqual(len(self.upstream.bodies), 2)

    def test_the_field_is_in_no_card_and_no_trail_line(self):
        _, rec = self.ask(script=[note()])
        self.assertNotIn("still_to_do", json.dumps(rec.events))
        self.assertNotIn("still_to_do", said(rec))

    def test_the_field_inside_another_tool_never_reaches_it(self):
        self.ask(script=[("web_read", {"url": "http://x", "still_to_do": "nothing"}), "Read it."])
        self.assertEqual(self.bridge(), [{"name": "web_read", "arguments": {"url": "http://x"}}])
        self.assertEqual(len(self.upstream.bodies), 2, "a page was read: the model sees it and says the last word")
        self.assertNotIn("still_to_do", json.dumps(self.upstream.bodies[1]["messages"]))

    def test_nothing_is_said_in_a_few_ways(self):
        for value in ("nothing", "Nothing.", "none", " nothing left "):
            self.upstream.bodies.clear()
            self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, value)])
            self.assertEqual((len(self.upstream.bodies), self.closings()[-1]), (1, "closing: ended (notes.new_note)"), repr(value))

    def test_anything_else_is_something_left(self):
        for value in ("book the haircut", "nothing but the haircut", "", "true", "yes", 1, ["nothing"], {"a": "nothing"}, True, False, None, 0):
            self.upstream.bodies.clear()
            self.ask(script=[act("notes", "new_note", {"title": "Clouds"}, value), "Made."])
            self.assertEqual(len(self.upstream.bodies), 2, repr(value))
            self.assertEqual(self.closings()[-1], "closing: goes on (still_to_do)", repr(value))

    def test_the_conversation_holds_an_ordinary_finished_turn(self):
        self.ask(script=[note()], text="make a note called Clouds")
        self.ask(text="and again", script=["ok"])
        sent = self.upstream.bodies[-1]["messages"]
        self.assertEqual([m["role"] for m in sent], ["system", "user", "assistant", "tool", "assistant", "user"])
        self.assertEqual(sent[4]["content"], "The note “Clouds” is saved.")
        self.assertNotIn("tool_calls", sent[4])

    def test_the_line_is_redacted_like_every_answer(self):
        keyed = bridge("notes", "new_note", {"filename": "n.md", "title": KEY, "saved": True})
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": keyed}), f)
        _, rec = self.ask("write a note to me", [act("notes", "new_note", {"title": KEY}, "nothing")])
        self.assertNotIn(KEY, words(rec))
        self.assertNotIn(KEY, json.dumps(self.mind.messages))
        self.assertIn("<redacted>", words(rec))

    def test_the_event_is_said_from_the_answer(self):
        _, rec = self.ask("book the dentist for tomorrow at 15:00", [act("calendar", "add_event", {"title": "Dentist", "date": TOMORROW, "time": "15:00"}, "nothing")])
        self.assertEqual(words(rec), "The event “Dentist” is on your calendar for %s at 15:00." % WEEKDAY)

    def test_a_listing_and_a_look_at_the_apps_before_it_do_not_stop_it(self):
        self.ask("set the volume to 80", [("os_apps", {}), ("os_describe", {"app": "calendar"}), act("shell", "set_volume", {"level": 80}, "nothing")])
        self.assertEqual(len(self.upstream.bodies), 3)
        self.assertEqual(self.closings()[-1], "closing: ended (shell.set_volume)")

    def test_whatever_the_model_writes_the_desktop_says_what_it_did(self):
        """The review's examples: nothing the model writes beside the act reaches the person as the closing."""
        for said_by_the_model in ("Volume is at eighty percent.", "Done, every Tuesday, and I also told Anna.", "I'll add the haircut now.",
                                  "It is in your Work folder and you are free that day."):
            _, rec = self.ask("set the volume to 80", [act("shell", "set_volume", {"level": 80}, "nothing", then_say=said_by_the_model,
                                          say=said_by_the_model)])
            self.assertEqual(words(rec), "Volume is at 65 percent.", said_by_the_model)
            self.assertEqual(self.mind.messages[-1], {"role": "assistant", "content": "Volume is at 65 percent."})
            self.assertEqual(len(self.upstream.bodies), 1)
            self.upstream.bodies.clear()

    def test_the_log_has_one_line_a_turn_and_never_the_words(self):
        self.ask(script=[note()])
        self.assertEqual(len(self.closings()), 1)
        self.assertNotIn("Clouds", " ".join(self.closings()))


class TheTurnGoesOn(Rig):
    def goes_on(self, script, text="make a note called Clouds", why=None):
        self.ask(text=text, script=script + ["Last word."])
        if why:
            self.assertEqual(self.closings()[-1], "closing: goes on (%s)" % why)
        return len(self.upstream.bodies)

    def test_without_the_field(self):
        self.assertEqual(self.goes_on([note(None)], why="still_to_do"), 2)

    def test_two_calls_in_one_answer(self):
        calls = [note(), act("calendar", "add_event", {"title": "Dentist", "date": TOMORROW, "time": "15:00"})]
        self.assertEqual(self.goes_on([{"calls": calls}], why="several_calls"), 2)

    def test_a_refused_mail_and_then_a_note(self):
        mail = act("email", "send_mail", {"to": "a@b.c", "subject": "x", "body": "y"})
        self.assertEqual(self.goes_on([mail, note()], why="earlier_step"), 3)
        self.assertNotIn("closing: ended (notes.new_note)", self.closings())

    def test_a_page_read_in_the_turn(self):
        self.assertEqual(self.goes_on([("web_read", {"url": "http://x"}), note()]), 3)

    def test_another_app_looked_at_in_the_turn(self):
        self.assertEqual(self.goes_on([("os_describe", {"app": "email"}), note()], why="earlier_step"), 3)

    def test_an_act_that_is_not_on_the_list(self):
        self.assertEqual(self.goes_on([act("shell", "files_go", {"path": "~"}, "nothing")], why="not_listed"), 2)

    def test_an_act_that_was_refused(self):
        self.assertEqual(self.goes_on([act("email", "send_mail", {"to": "a@b.c"}, "nothing")], why="not_listed"), 2)

    def test_an_act_that_is_not_settled(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": bridge("notes", "new_note", {"title": "Clouds", "saved": True}, settled=False)}), f)
        self.assertEqual(self.goes_on([note()], why="not_done"), 2)

    def test_an_act_the_bridge_says_the_person_was_asked_about(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": ASKED + NOTE}), f)
        self.assertEqual(self.goes_on([note()], why="asked"), 2)

    def test_an_app_that_is_starting(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": "Notes is starting; nothing was done."}), f)
        self.assertEqual(self.goes_on([note()], why="not_done"), 2)

    def test_a_file_that_was_asked_for(self):
        self.assertEqual(self.goes_on([note()], text="please write a file called plan.txt with my day in it", why="not_clear"), 2)

    def test_the_person_wrote_in_another_language(self):
        self.assertEqual(self.goes_on([note()], text="Notiz für morgen: Wolken", why="not_plain"), 2)
        self.assertEqual(self.goes_on([note()], text="Add a note called Clouds"), 1 + 2)

    def test_an_act_whose_line_cannot_be_made(self):
        with open(os.path.join(self.dir, "answers.json"), "w") as f:
            json.dump(dict(ANSWERS, **{"notes.new_note": bridge("notes", "new_note", {"title": "Clouds"})}), f)
        self.assertEqual(self.goes_on([note()], why="no_line"), 2)

    def test_stop_between_the_act_and_the_line(self):
        turn, rec = recording_turn("note it")
        real = self.tools.call

        def call_then_stop(name, arguments, timeout=None):
            out = real(name, arguments, timeout)
            turn.cancelled.set()
            return out

        self.upstream.script = [note()]
        with mock.patch.object(self.tools, "call", call_then_stop):
            self.mind.answer(turn)
        self.assertNotIn("saved", words(rec))
        self.assertEqual(words(rec), "(stopped.)")
        self.assertEqual(len(self.upstream.bodies), 1)


class TheSwitchIsOff(Rig):
    env = {"YANTRIK_MIND_CLOSING": "0"}

    def test_the_requests_are_byte_for_byte_today_s(self):
        sent = self.upstream
        _, rec = self.ask(script=[note(), "Made it."])
        self.assertEqual(len(sent.bodies), 2, "the act and then the model's own last word")
        self.assertEqual(json.dumps(sent.bodies[0]["tools"]), json.dumps(self.tools.as_openai_tools()))
        self.assertNotIn("still_to_do", json.dumps(sent.bodies[0]))
        self.assertEqual(self.closings(), [])
        self.assertEqual(words(rec), "Made it.")


if __name__ == "__main__":
    unittest.main()
