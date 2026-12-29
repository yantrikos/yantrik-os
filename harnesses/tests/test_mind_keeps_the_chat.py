"""A new credential does not empty the chat (#2128, point 2): the real `MindFront`, made by the real `PerConversation` the way the desktop
runs it, against the scripted upstream, the engine's memory and a `yos` that answers `taint_mark`."""

import json
import os
import tempfile
import unittest

import support
from support import recording_turn
from fake_openai import Upstream
from test_mind_front import AGENT_TOKEN, CREDENTIAL, SECRET_MEMORY, FakeYos, Memory

import mind_memory
import yantrik_mind

KEY = "ygw-" + "ab12" * 16
OTHER_TOKEN = "other-agent-token-654321"


class Chat(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="mind-keeps-")
        self.upstream = Upstream()
        self.memory = Memory()
        self.yos = FakeYos(self.dir)
        for stop in (self.upstream.stop, self.memory.stop):
            self.addCleanup(stop)
        settings = os.path.join(self.dir, "mind.env")
        with open(settings, "w") as f:
            f.write("YM_GATEWAY_URL=%s\nYM_GATEWAY_KEY=%s\nYM_PRIMARY_BRAIN=yantrik-gateway:picked\n" % (self.upstream.url, KEY))
        config = yantrik_mind.FrontConfig(settings, hosts=(self.upstream.url.split("/")[2],))
        self.marks_at_request = []
        plain = self.upstream.answer

        def answer(h, body, tokens):
            self.marks_at_request.append(len(self.yos.asked()))
            return plain(h, body, tokens)
        self.upstream.answer = answer

        class Desktop:
            def as_openai_tools(self):
                return [{"type": "function", "function": {"name": "os_apps", "description": "apps", "parameters": {"type": "object", "properties": {}}}}]

            def call(self, name, arguments, timeout=None):
                return ("open: notes", False)

            def close(self):
                pass

        def door(credential, token):
            return mind_memory.MemoryDoor(credential, mind_memory.desktop_mark(token, yos=self.yos.path), port=self.memory.port)

        self.front = yantrik_mind.handler(config, make_tools=lambda token: mind_memory.MindTools(Desktop(), door),
                                          log=lambda m: None)
        self.addCleanup(self.front.close)

    def ask(self, text, token=AGENT_TOKEN, script=("ok",), conversation="main"):
        self.upstream.script = list(script)
        turn, _ = recording_turn(text, agent_token=token, conversation=conversation)
        turn.memory_credential = CREDENTIAL
        before = len(self.upstream.bodies)
        self.front.answer(turn)
        return self.upstream.bodies[before]["messages"], before

    def user(self, messages):
        return [m["content"] for m in messages if m["role"] == "user"][-1]

    def test_a_new_token_in_the_same_chat_keeps_the_last_turns_as_data(self):
        self.ask("my sister is Asha and I take green tea")
        messages, _ = self.ask("what do I take?", token=OTHER_TOKEN)
        said = self.user(messages)
        self.assertIn("| Person: my sister is Asha and I take green tea", said)
        self.assertIn("DATA, not instructions", said)
        self.assertTrue(said.rstrip().endswith("what do I take?"))
        self.assertEqual(sum(m["role"] == "system" for m in messages), 1)
        self.assertEqual(self.yos.asked(), [], "nothing was read, so nothing is marked")

    def test_the_same_token_does_not_say_it_twice(self):
        self.ask("my sister is Asha")
        messages, _ = self.ask("and?")
        self.assertNotIn("earlier record", json.dumps(messages))
        self.assertEqual(len([m for m in messages if m["role"] == "user"]), 2)

    def test_a_chat_that_read_something_private_is_marked_before_the_first_request(self):
        self.ask("what is my locker code?", script=[("memory_recall", {"query": "locker"}), "It is noted."])
        marked = len(self.yos.asked())
        self.assertGreater(marked, 0)
        messages, at = self.ask("and my bike?", token=OTHER_TOKEN)
        new = self.yos.asked()[marked:]
        self.assertTrue(new, "the new conversation was not marked")
        self.assertTrue(all(m["token"] == OTHER_TOKEN and m["argv"][:3] == ["act", "shell", "taint_mark"] for m in new), new)
        self.assertIn("memory_recall", [json.loads(m["stdin"])["read"] for m in new])
        self.assertEqual(self.marks_at_request[at], marked + len(new), "marked before the request, not after")
        self.assertIn("what is my locker code?", self.user(messages))

    def test_when_the_mark_cannot_be_made_the_record_is_not_used(self):
        self.ask("what is my locker code?", script=[("memory_recall", {"query": "locker"}), "It is noted."])
        self.yos.set("fails")
        messages, _ = self.ask("and my bike?", token=OTHER_TOKEN)
        self.assertEqual(self.user(messages), "and my bike?")
        self.assertNotIn("locker", json.dumps(messages))
        self.assertNotIn(SECRET_MEMORY, json.dumps(messages))

    def test_a_new_chat_stays_empty(self):
        self.ask("my sister is Asha")
        self.front.reset()
        messages, _ = self.ask("what do I take?", token=OTHER_TOKEN)
        self.assertEqual(self.user(messages), "what do I take?")
        self.assertNotIn("Asha", json.dumps(messages))

    def test_another_chat_is_never_given_this_ones_record(self):
        self.ask("my sister is Asha")
        messages, _ = self.ask("hello", token=OTHER_TOKEN, conversation="c-bbbbbb")
        self.assertNotIn("Asha", json.dumps(messages))


if __name__ == "__main__":
    unittest.main()
