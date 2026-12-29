"""A rig for the Mind's front the way the desktop runs it: the real `PerConversation` and `MindFront`, the scripted upstream, the engine's
memory and a `yos` that answers `taint_mark` (#2128). No test of its own."""

import os
import tempfile
import unittest

from fake_openai import Upstream
from support import recording_turn
from test_mind_front import AGENT_TOKEN, CREDENTIAL, FakeYos, Memory

import mind_memory
import yantrik_mind

KEY = "ygw-" + "ab12" * 16


class ChatRig(unittest.TestCase):
    desktop_tools = ("os_apps",)
    # What the desktop's tools answer (`scripts/capture_loop_requests.py` sets a long one).
    tool_result = "open: notes"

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
        self.log = []
        self.marks_at_request = []
        plain = self.upstream.answer

        def answer(h, body, tokens):
            self.marks_at_request.append(len(self.yos.asked()))
            return plain(h, body, tokens)
        self.upstream.answer = answer

        names, tool_result = self.desktop_tools, self.tool_result

        class Desktop:
            def as_openai_tools(self):
                return [{"type": "function", "function": {"name": n, "description": n, "parameters": {"type": "object", "properties": {}}}}
                        for n in names]

            def call(self, name, arguments, timeout=None):
                return (tool_result, False)

            def close(self):
                pass

        def door(credential, token):
            return mind_memory.MemoryDoor(credential, mind_memory.desktop_mark(token, yos=self.yos.path), port=self.memory.port)

        self.front = yantrik_mind.handler(config, make_tools=lambda token: mind_memory.MindTools(Desktop(), door),
                                          log=self.log.append)
        self.addCleanup(self.front.close)

    def ask(self, text, token=AGENT_TOKEN, script=("ok",), conversation="main", credential=CREDENTIAL,
            context=None, options=None):
        self.upstream.script = list(script)
        turn, self.recorder = recording_turn(text, context=context, agent_token=token, conversation=conversation, options=options)
        turn.memory_credential = credential
        before = len(self.upstream.bodies)
        self.front.answer(turn)
        self.last = turn
        return self.upstream.bodies[before]["messages"], before

    def user(self, messages):
        return [m["content"] for m in messages if m["role"] == "user"][-1]
