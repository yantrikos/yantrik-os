"""A turn asked from the person's phone (#2211), with the real `PerConversation` and `MindFront`: what the model is given, what it may
not do, and what the desktop is told was read."""

import json
import re
import unittest
from pathlib import Path

from mind_rig import ChatRig
from support import recording_turn
from test_mind_front import AGENT_TOKEN, CREDENTIAL

import away
import mind_memory
from plain_loop import ProviderError as BrokeOff

BRIDGE = (Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os" / "yos-mcp").read_text(encoding="utf-8")
PHONE = {"channel": "telegram", "remote": True, "person": "Ada", "carries": ["text"], "trust": "provider-readable"}
RECALLED = json.dumps({"results": [{"text": "The dentist is on Oak Street", "created_at": 1798000000, "kind": "memory", "rid": "r1",
                                    "score": 0.9, "source": "mind", "written_by": {"mind": "mind", "via": "mcp"}}]})
TURNED_AWAY = "REFUSED — nothing was run. refused: PHONE: email.open_message was asked from the person's phone, where a mind may only read."


class FromAPhone(ChatRig):
    desktop_tools = ("os_apps", "os_describe", "os_act", "os_screen", "run_command", "web_search", "web_fetch", "new_agent", "a_tool_of_tomorrow")

    def setUp(self):
        super().setUp()
        self.answers, self.called = {}, []
        rig = self

        class Desktop:
            def as_openai_tools(self):
                return [{"type": "function", "function": {"name": n, "description": n, "parameters": {"type": "object", "properties": {}}}}
                        for n in rig.desktop_tools]

            def call(self, name, arguments, timeout=None):
                rig.called.append((name, arguments))
                return rig.answers.get(name, "{}"), False

            def close(self):
                pass

        def door(credential, token):
            return mind_memory.MemoryDoor(credential, mind_memory.desktop_mark(token, yos=self.yos.path), port=self.memory.port)

        self.front.make = self.remade(lambda: mind_memory.MindTools(Desktop(), door))

    def remade(self, tools):
        made = self.front.make

        def make(conversation, token):
            mind = made(conversation, token)
            mind.tools = tools()
            return mind
        return make

    def say(self, text, script=("ok",), origin=PHONE, conversation="c-phone"):
        self.upstream.script = list(script)
        turn, recorder = recording_turn(text, agent_token=AGENT_TOKEN, conversation=conversation)
        turn.origin, turn.memory_credential = origin, CREDENTIAL
        before = len(self.upstream.bodies)
        self.front.answer(turn)
        self.recorder = recorder
        return self.upstream.bodies[before:]

    def told(self):
        return [e["reads"] for e in self.recorder.events if e["kind"] == "reads"]

    def tools_of(self, body):
        return [t["function"]["name"] for t in body.get("tools") or []]

    def results(self, body):
        return [m["content"] for m in body["messages"] if m["role"] == "tool"]

    def test_it_has_the_tools_that_look_and_is_told_where_it_is_asked_from(self):
        body = self.say("what is on today?")[0]
        self.assertEqual(self.tools_of(body), ["os_describe", "os_act", "memory_recall"])
        sent = body["messages"][-1]["content"]
        self.assertTrue(sent.startswith(away.FIRST) and sent.endswith("what is on today?"), sent[:200])
        again = self.say("and tomorrow?")[0]["messages"][-1]["content"]
        self.assertTrue(again.startswith(away.AGAIN), again[:200])
        self.assertEqual(self.told(), [[]], "nothing was read, and that is told too")

    def test_every_look_it_is_told_of_is_one_the_apps_declare_a_read_with_those_arguments(self):
        root = Path(__file__).resolve().parents[2]
        for source, acts in (("apps/calendar/src/intents/reading.rs", {"events_between": ("from", "to")}), ("apps/notes/src/intents/library.rs", {"read_notes": ("query",)}),
                             ("crates/yantrik-ui/src/control_files.rs", {"files_find": ("words",), "files_list": ("path",), "files_look": ("path",)}),
                             ("crates/yantrik-ui/src/control_world_time.rs", {"time_in": ("city",)})):
            code = (root / source).read_text(encoding="utf-8")
            for act, arguments in acts.items():
                with self.subTest(act=act):
                    self.assertIn("%s %s" % (act, ", ".join(arguments)), away.FIRST)
                    declared = code[code.index('"%s",' % act):].split("Action::new(")[0]
                    self.assertIn(".kind(ActionKind::Read)", declared)
                    for argument in arguments:
                        self.assertRegex(declared, r'(Param::text|arg)\(\s*"%s"' % argument)

    def test_what_the_lock_shuts_is_told_with_its_sentence_and_not_tried(self):
        say = "Your computer is locked, and your notes are not open to the phone then. You can change that in Settings, Phone."
        locked = dict(PHONE, shut={"notes": say})
        bodies = self.say("what do my notes say?", origin=locked, script=(("os_act", {"app": "App-Notes", "action": "read_notes"}), say))
        sent = bodies[0]["messages"][-1]["content"]
        self.assertTrue(sent.startswith(away.FIRST) and away.LOCKED in sent and "`notes`: " + say in sent, sent)
        self.assertNotIn("`calendar`: ", sent)
        self.assertEqual(self.results(bodies[1]), [away.SHUT % say])
        self.assertEqual((self.called, self.told()), ([], [[]]), "it was not tried, and is no read")
        self.say("the weather?", origin=locked, script=(("os_describe", {"app": "weather"}), "Sunny."))
        self.assertEqual(self.told(), [[{"name": "os_describe", "app": "weather"}]], "what is open is looked at")
        again = self.say("and now?")[0]["messages"][-1]["content"]
        self.assertTrue(again.startswith(away.AGAIN) and away.LOCKED not in again, "the screen is open again")
        for shut in (None, "notes", ["notes"], {"notes": 1}):
            self.assertEqual(away.shut_of({"shut": shut}), {})

    def test_an_answer_that_broke_off_or_was_stopped_is_none(self):
        def breaks(piece):
            if piece:
                raise ConnectionResetError()
        for script in ({"pieces": ["The dentist is at ", "nine."], "before": breaks},):
            with self.assertRaises(BrokeOff):
                self.say("when is the dentist?", script=(script,))
            self.assertEqual(self.told(), [])
        self.upstream.script = ["The dentist is at nine."]
        turn, self.recorder = recording_turn("when is the dentist?", agent_token=AGENT_TOKEN, conversation="c-phone")
        turn.origin, turn.memory_credential = PHONE, CREDENTIAL
        turn.cancelled.set()
        with self.assertRaises(BrokeOff):
            self.front.answer(turn)
        self.assertEqual(self.told(), [])
        self.say("and at the desk?", script=({"pieces": ["At nine ", "sharp."], "before": breaks},), origin={}, conversation="main")

    def test_a_turn_at_the_desk_is_not_touched(self):
        for origin in ({}, {"channel": "lens", "remote": False}):
            body = self.say("what is on today?", origin=origin, conversation="main")[0]
            self.assertIn("run_command", self.tools_of(body))
            self.assertIn("memory_remember", self.tools_of(body))
            self.assertNotIn("phone", body["messages"][-1]["content"])
            self.assertEqual(self.told(), [])
            self.front._forget("main")

    def test_an_origin_that_cannot_be_read_counts_as_a_phone(self):
        turn, _ = recording_turn("hello")
        for remote, is_away in ((True, True), (False, False), ("no", True), (None, True)):
            turn.origin = {"remote": remote}
            self.assertEqual(turn.from_phone, is_away, repr(remote))

    def test_what_writes_runs_or_sends_is_not_run_though_the_model_calls_it(self):
        for name, arguments in (("memory_remember", {"text": "x"}), ("memory_forget", {"kind": "memory", "target": "r1"}), ("run_command", {"command": "ls"}),
                                ("new_agent", {"mind": "pi", "task": "t"}), ("web_search", {"query": "x"}), ("os_screen", {}), ("more_tools", {"group": "web"}),
                                ("a_tool_of_tomorrow", {}), ("os_describe", {"app": "email"}), ("os_describe", {"app": "App-Email"}), ("os_describe", {"app": "shell"}), ("os_describe", {})):
            with self.subTest(name=name, arguments=arguments):
                bodies = self.say("do it", script=((name, arguments), "It has to wait."))
                self.assertIn("REFUSED — nothing was run.", self.results(bodies[1])[-1])
                self.assertEqual(self.told(), [[]], "and nothing was read")
        self.assertEqual((self.called, self.memory.calls), ([], []))

    def test_every_read_is_told_with_the_app_that_was_described(self):
        self.say("weather and plans?", script=(("os_describe", {"app": "weather"}), ("os_act", {"app": "app-calendar", "action": "events_between", "args": {}}),
                                               ("os_act", {"app": "calendar", "action": "events_between", "args": {}}), "Sunny, and nothing planned."))
        self.assertEqual(self.told(), [[{"name": "os_describe", "app": "weather"}, {"name": "calendar.events_between"}]])
        self.say("and now?", script=("Still sunny.",))
        self.assertEqual(self.told(), [[]], "each turn tells its own; the desktop keeps them all")

    def test_what_was_turned_away_is_no_read_and_an_apps_own_no_is_one(self):
        self.answers["os_act"] = TURNED_AWAY
        self.say("read my mail", script=(("os_act", {"app": "email", "action": "open_message"}), "Mail waits until you are at the computer."))
        self.assertEqual(self.told(), [[]])
        self.answers["os_act"] = "REFUSED — the app answered with an error. It may have begun: no event called x; that day has: Oncology"
        self.say("when is x", script=(("os_act", {"app": "calendar", "action": "events_between"}), "I do not know."))
        self.assertEqual(self.told(), [[{"name": "calendar.events_between"}]])

    def test_a_memory_is_recalled_when_the_desktop_keeps_the_mark_of_this_chat(self):
        self.memory.text = RECALLED
        self.yos.set("own")
        bodies = self.say("where is the dentist?", script=(("memory_recall", {"query": "dentist"}), "On Oak Street."))
        self.assertIn("Oak Street", self.results(bodies[1])[0])
        self.assertEqual(self.told(), [[{"name": "memory_recall"}]])
        for mode in ("follows", "other-conversation", "forgot", "fails"):
            with self.subTest(mode=mode):
                self.yos.set(mode)
                bodies = self.say("where is the dentist?", script=(("memory_recall", {"query": "dentist"}), "I could not look."))
                self.assertEqual(self.results(bodies[1])[-1], mind_memory.WITHHELD)

    def test_a_note_that_is_not_for_everybody_is_told_as_one(self):
        self.memory.text = RECALLED.replace('"source": "mind"', '"source": "unsaid"')
        self.yos.set("own")
        self.say("where is the dentist?", script=(("memory_recall", {"query": "dentist"}), "On Oak Street."))
        self.assertEqual(self.told(), [[{"name": "memory_recall"}, {"name": "memory_recall_not_plain"}]])

    def test_a_turn_that_fails_tells_nothing(self):
        self.upstream.stop()
        turn, recorder = recording_turn("hello", agent_token=AGENT_TOKEN, conversation="c-phone")
        turn.origin = PHONE
        with self.assertRaises(Exception):
            self.front.answer(turn)
        self.assertEqual([e for e in recorder.events if e["kind"] == "reads"], [])

    def test_more_reads_than_can_be_told_are_told_as_unknown(self):
        reads = away.Reads()
        for n in range(away.MOST + 5):
            reads.note("notes.read_%d" % n)
        told = reads.told()
        self.assertEqual(told[-1], {"name": away.UNTOLD})
        self.assertLessEqual(len(told), 64)

    def test_the_bridge_still_begins_its_own_no_the_way_it_is_read_here(self):
        for beginning in away._NOTHING_READ:
            self.assertIn('"' + beginning, BRIDGE)
        gate = (Path(__file__).resolve().parents[2] / "crates/yantrik-ipc-transport/src/gate.rs").read_text(encoding="utf-8")
        sentence = re.search(r'format!\("(PHONE: [^"]+)"\)', gate).group(1).replace("{what}", "email.open_message")
        pattern = re.search(r'TURNED_AWAY = re\.compile\(r"(.*)"\n\s+r"(.*)"\)', BRIDGE)
        turned_away = re.compile(pattern.group(1) + pattern.group(2))
        self.assertTrue(turned_away.match(sentence), sentence)
        self.assertFalse(turned_away.match(sentence + " That day has: Oncology"), "an app's words behind it make it the app's")


if __name__ == "__main__":
    unittest.main()
