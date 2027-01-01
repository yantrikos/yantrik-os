"""A chat that goes on under a new token (#2112): the desktop gives a turn another token when it is asked in another way than the last. The
real `PerConversation`, the real `MindFront` and real bridge processes (the fake `yos-mcp`), each with its token in its environment."""

import json
import sys
import threading
import unittest
from unittest import mock

import support
from mind_rig import ChatRig
from support import FAKE_MCP, recording_turn, wait_for
from test_mind_front import AGENT_TOKEN, CREDENTIAL

import mind_memory
import yantrik_harness
import yantrik_mind
from yantrik_harness import AGENT_TOKEN_ENV, Handler, McpTools, PerConversation

TYPED, HEARD = AGENT_TOKEN, "cd" * 16


def turn_of(text, token, rekeyed=False, conversation="main"):
    turn, recorder = recording_turn(text, agent_token=token, conversation=conversation)
    turn.rekeyed = rekeyed
    return turn, recorder


def token_of(bridge):
    """The token the bridge's process was really started with."""
    with open("/proc/%d/environ" % bridge._proc.pid, "rb") as f:
        pairs = dict(p.split(b"=", 1) for p in f.read().split(b"\0") if b"=" in p)
    return pairs[AGENT_TOKEN_ENV.encode()].decode()


@unittest.skipUnless(sys.platform.startswith("linux"), "reads /proc")
class TheMind(ChatRig):
    scenario = "normal"

    def setUp(self):
        super().setUp()
        self.bridges = []

        def bridge(name, version, env=None):
            made = McpTools(name, version, command=[sys.executable, FAKE_MCP, self.scenario], env=env, log=lambda m: None)
            self.bridges.append(made)
            return made

        def door(credential, token):
            return mind_memory.MemoryDoor(credential, mind_memory.desktop_mark(token, yos=self.yos.path), port=self.memory.port,
                                          voice=mind_memory.desktop_voice(token, yos=self.yos.path))

        patch = mock.patch.object(yantrik_mind, "McpTools", bridge)
        patch.start()
        self.addCleanup(patch.stop)
        config = self.front.make("c-0", "").config      # the rig's own, upstream and all
        self.front.close()
        self.front = yantrik_mind.handler(config, door=door, log=self.log.append)
        self.addCleanup(self.front.close)

    def say(self, text, token, rekeyed=False, script=("ok",), conversation="main"):
        self.upstream.script = list(script)
        turn, _ = turn_of(text, token, rekeyed, conversation)
        turn.memory_credential = CREDENTIAL
        before = len(self.upstream.bodies)
        self.front.answer(turn)
        return self.upstream.bodies[before]["messages"]

    def test_typed_turns_only_keep_the_history_and_the_one_bridge(self):
        for n in range(20):
            sent = self.say("message %d" % n, TYPED)
        mind = self.front.mind("main")
        self.assertEqual(len(self.bridges), 1)
        self.assertEqual(len([m for m in sent if m["role"] == "user"]), 20)
        self.assertIs(mind.tools.desktop, self.bridges[0])

    def test_a_new_token_is_a_new_bridge_and_the_same_chat(self):
        self.say("remember the red door", TYPED, script=(("os_apps", {}), "a red door"))
        mind, first = self.front.mind("main"), self.bridges[0]
        process = first._proc
        sent = self.say("and what did I say", HEARD, rekeyed=True, script=(("os_apps", {}), "a red door"))
        self.assertIs(self.front.mind("main"), mind, "not made again")
        self.assertIn("remember the red door", json.dumps(sent))
        self.assertEqual(len(self.bridges), 2)
        self.assertEqual(token_of(self.bridges[1]), HEARD)
        self.assertEqual(self.front.tokens(), {"main": HEARD}, "what it shows the desktop when it attaches again")
        self.assertTrue(wait_for(lambda: process.poll() is not None), "the old bridge has nothing left to answer")
        self.assertNotIn(HEARD, json.dumps(sent) + "".join(self.log))
        # And back: a third token, never the first again.
        self.say("typed", "ef" * 16, rekeyed=True)
        self.assertEqual(token_of(self.bridges[2]), "ef" * 16)
        self.assertIs(self.front.mind("main"), mind)

    def test_what_the_chat_has_read_is_told_to_the_desktop_before_the_new_bridge_is_used(self):
        self.say("look", TYPED, script=(("os_act", {"app": "notes", "action": "list_notes"}), "two notes"))
        # The desktop holds it: nothing is told twice.
        self.yos.says({"follows": True, "read": ["notes.list_notes"]})
        self.say("go on", HEARD, rekeyed=True)
        self.assertEqual(self.yos.asked(), [])
        # It was lost on the way: told under the new token.
        self.yos.says({"follows": True, "read": []})
        self.say("go on", TYPED, rekeyed=True)
        self.assertEqual([(json.loads(a["stdin"])["read"], a["token"]) for a in self.yos.asked()], [("notes.list_notes", TYPED)])

    def test_a_read_that_cannot_be_told_starts_the_loop_over(self):
        self.say("look", TYPED, script=(("os_act", {"app": "notes", "action": "list_notes"}), "two notes"))
        mind = self.front.mind("main")
        self.yos.set("fails")
        sent = self.say("go on", HEARD, rekeyed=True)
        self.assertIsNot(self.front.mind("main"), mind, "made again, as it always was")
        self.assertNotIn("two notes", json.dumps(sent), "and without what it read")
        self.assertEqual(token_of(self.bridges[-1]), HEARD)

    def test_another_agent_of_the_same_name_gets_nothing_of_this_one(self):
        self.say("remember the red door", TYPED)
        mind = self.front.mind("main")
        self.front._forget("main")
        sent = self.say("hello", HEARD)     # the desktop does not say that it is the same conversation
        self.assertIsNot(self.front.mind("main"), mind)
        self.assertNotIn("red door", json.dumps(sent))

    def test_a_turn_that_still_runs_keeps_its_bridge_to_itself(self):
        self.say("one", TYPED)
        mind = self.front.mind("main")
        mind._answering += 1
        self.say("two", HEARD, rekeyed=True)
        self.assertIsNot(self.front.mind("main"), mind)
        self.assertEqual(token_of(self.bridges[-1]), HEARD)


class TheOldBridge(unittest.TestCase):
    def tools(self, scenario):
        made = McpTools("Test", "1", command=[sys.executable, FAKE_MCP, scenario], log=lambda m: None)
        self.addCleanup(made.close)
        return made

    def test_it_ends_only_when_the_calls_it_has_are_answered(self):
        old = self.tools("slow")
        old.list()
        process, said = old._proc, []
        call = threading.Thread(target=lambda: said.append(old.call("os_perception", {})))
        call.start()
        self.assertTrue(wait_for(lambda: bool(old._owed)))
        old.retire()
        self.assertIsNone(process.poll(), "still at the call")
        self.assertIn("replaced", old.call("os_apps", {})[0])
        call.join(20)
        self.assertEqual(said, [("nothing much", False)], "the late answer is given")
        self.assertTrue(wait_for(lambda: process.poll() is not None))

    def test_a_call_this_side_gave_up_on_is_finished_too(self):
        old = self.tools("slow")
        old.list()
        process = old._proc
        self.assertTrue(old.call("os_perception", {}, timeout=0.2)[1])
        old.retire()
        self.assertFalse(wait_for(lambda: process.poll() is not None, timeout=1.0))
        self.assertTrue(wait_for(lambda: process.poll() is not None, timeout=10.0))

    def test_one_that_never_started_or_has_died_is_simply_gone(self):
        never = self.tools("normal")
        never.retire()
        self.assertTrue(never.call("os_apps", {})[1])
        dead = self.tools("normal")
        dead.list()
        dead._owed[99] = dead._proc
        dead._proc.kill()
        dead.retire()
        self.assertTrue(wait_for(lambda: dead._proc is None))


class AnyHandler(unittest.TestCase):
    """What `PerConversation` does with a new token, for a mind that can take one and for one that cannot."""

    def conversations(self, can, fails=False):
        made, closed = [], []

        class Plain(Handler):
            def __init__(self, token):
                self.token, self.heard = token, []
                made.append(self)

            def answer(self, turn):
                self.heard.append((turn.text, self.token))
                turn.emit("ok")

            def close(self):
                closed.append(self)

        class Taking(Plain):
            def take_token(self, token):
                if fails:
                    raise RuntimeError("no")
                self.token = token

        handler = PerConversation(lambda conversation, token: (Taking if can else Plain)(token), log=lambda m: None)
        return handler, made, closed

    def test_it_is_taken_when_it_is_the_same_conversation_and_made_again_otherwise(self):
        for can, rekeyed, fails, again in ((True, True, False, False), (True, False, False, True), (False, True, False, True), (True, True, True, True)):
            with self.subTest(can=can, rekeyed=rekeyed, fails=fails):
                handler, made, closed = self.conversations(can, fails)
                handler.answer(turn_of("one", TYPED)[0])
                two, _ = turn_of("two", HEARD, rekeyed)
                handler.answer(two)
                self.assertEqual(len(made), 2 if again else 1)
                self.assertEqual(made[-1].heard[-1], ("two", HEARD), "never under the old one")
                self.assertTrue(wait_for(lambda: len(closed) == (1 if again else 0)))
                self.assertEqual(handler.tokens(), {"main": HEARD})
                self.assertIn("one", "".join(two.chat[0]), "the record of the chat is there either way")
                handler.answer(turn_of("three", HEARD)[0])
                self.assertEqual(len(made), 2 if again else 1)

    @unittest.skipUnless(support.HAS_UNIX_SOCKETS, "the harness socket is a unix socket")
    def test_the_desktops_word_reaches_the_turn(self):
        desktop = support.FakeDesktop()
        self.addCleanup(desktop.stop)
        handler, made, _ = self.conversations(True)
        harness = yantrik_harness.Harness("test", "Test", handler, address=desktop.path, log=lambda m: None, poll_interval=0.02)
        thread = threading.Thread(target=harness.run, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 3)
        self.addCleanup(harness.stop)
        desktop.wait_closed(desktop.ask("one", agent_token=TYPED))
        desktop.wait_closed(desktop.ask("two", agent_token=HEARD, rekeyed=True))
        self.assertEqual([m.heard for m in made], [[("one", TYPED), ("two", HEARD)]])


if __name__ == "__main__":
    unittest.main()
