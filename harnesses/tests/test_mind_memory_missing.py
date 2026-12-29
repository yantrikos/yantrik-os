"""Memory missing for a turn is not silent (#2128, point 4): one quick second try of the credential check, and when memory stays away the model
knows it, and so the person when they asked for something from it. The real `MindFront` against the scripted upstream and the engine's memory."""

import threading
import time

import unittest

from mind_rig import ChatRig
from test_mind_front import CREDENTIAL

GONE = "[from the desktop, not the person] Memory is not available right now"


class MemoryMissing(ChatRig):
    def tools(self, messages_at):
        return [t["function"]["name"] for t in self.upstream.bodies[messages_at].get("tools") or []]

    def test_a_desktop_that_was_busy_for_a_moment_is_asked_once_more(self):
        self.memory.expect = "mem-not-yet"
        threading.Timer(0.12, lambda: setattr(self.memory, "expect", CREDENTIAL)).start()
        messages, at = self.ask("what is my locker code?")
        self.assertIn("memory_recall", self.tools(at))
        self.assertNotIn(GONE, self.user(messages))
        self.assertEqual(len(self.memory.bearers), 4, "the first try, then initialize, initialized and the list of the second")
        self.assertTrue(any(m.startswith("turn: ") and "memory=there" in m for m in self.log), self.log)

    def test_when_it_stays_away_the_model_is_told_and_what_to_say(self):
        self.memory.expect = "mem-never"
        messages, at = self.ask("remember that my locker code is 4471")
        said = self.user(messages)
        self.assertNotIn("memory_remember", self.tools(at))
        self.assertIn(GONE, said)
        self.assertIn("one sentence", said)
        self.assertLess(said.index(GONE), said.index("remember that my locker code"))
        self.assertTrue(any("memory=none(credential_refused)" in m for m in self.log), self.log)
        self.assertEqual(len(self.memory.bearers), 2, "a second try, and only one")

    def test_the_line_is_for_that_turn_and_not_kept(self):
        self.memory.expect = "mem-never"
        self.ask("remember that my locker code is 4471")
        self.memory.expect = CREDENTIAL
        messages, at = self.ask("and what was it?")
        self.assertNotIn("Memory is not available", str(messages))
        self.assertIn("memory_recall", self.tools(at))

    def test_with_memory_there_nothing_is_said_of_it(self):
        messages, _ = self.ask("hello")
        self.assertNotIn("Memory is not available", str(messages))
        self.assertEqual(len(self.memory.bearers), 3)

    def test_a_turn_with_no_credential_is_told_too_and_asks_nothing_of_memory(self):
        messages, at = self.ask("what is my locker code?", credential="")
        self.assertIn(GONE, self.user(messages))
        self.assertEqual(self.memory.bearers, [])
        self.assertTrue(any("memory=none(no_credential)" in m for m in self.log), self.log)

    def test_the_second_try_is_quick_when_memory_is_slow(self):
        self.memory.delay = 5.0
        began = time.monotonic()
        messages, _ = self.ask("hello")
        self.assertLess(time.monotonic() - began, 5.0)
        self.assertIn(GONE, self.user(messages))

    def test_the_credential_is_never_in_what_was_said_or_logged(self):
        self.memory.expect = "mem-never"
        messages, _ = self.ask("hello")
        self.assertNotIn(CREDENTIAL, str(messages) + " ".join(self.log))


if __name__ == "__main__":
    unittest.main()
