"""The kept chat keeps what it read (#2128, round 2, points 4, 6, 7, 8): the real `MindFront` by the real `PerConversation`, the scripted upstream,
the engine's memory and a `yos` that answers `taint_mark`."""

import json
import time
import unittest

from mind_rig import ChatRig
from test_mind_handed_names import CONTEXT, given
from test_mind_keeps_the_chat import OTHER_TOKEN

NAMES = tuple("os_look_%d" % i for i in range(13))
NOT_IN_FRONT = "earlier part of this chat is not in front of you"


class Remembered(ChatRig):
    def source(self):
        return self.memory.calls[-1][1]["source"]

    def remember(self, **more):
        return self.ask("remember that my locker code is 4471", context=CONTEXT, script=[("memory_remember", {"text": "locker 4471"}), "saved"], **more)

    def test_the_plain_note_of_a_plain_message_stays_plain(self):
        self.remember()
        self.assertEqual(self.source(), "mind")

    def test_a_turn_that_is_given_the_record_counts_as_one_that_has_read_something(self):
        self.ask("my sister is Asha", context=CONTEXT)
        messages, _ = self.remember(token=OTHER_TOKEN)
        self.assertIn("earlier record", self.user(messages))
        self.assertEqual(self.source(), "said", "after a read, in their own words: to the model it is a note made after reading")

    def test_a_turn_with_files_handed_over_is_not_theirs_alone(self):
        self.remember(options={"attachments": [given("/home/a/quote.pdf")]})
        self.assertEqual(self.source(), "said", "after a read, in their own words: to the model it is a note made after reading")


class Waiting(ChatRig):
    def test_with_memory_down_the_first_word_waits_two_seconds_in_all(self):
        self.memory.delay = 5.0
        began = time.monotonic()
        self.ask("hello")
        self.assertLess(time.monotonic() - began, 2.6, "was 3.25 s before the first request")


class ManyReads(ChatRig):
    desktop_tools = ("os_apps",) + NAMES

    def test_a_read_that_would_be_dropped_makes_the_record_count_as_private(self):
        self.ask("look at all of it", script=[{"calls": [(n, {}) for n in NAMES[:7]]}, "seen"])
        self.ask("and the rest", script=[{"calls": [(n, {}) for n in NAMES[7:]]}, "seen"])
        before = len(self.yos.asked())
        messages, _ = self.ask("what did you see?", token=OTHER_TOKEN)
        marks = [json.loads(m["stdin"])["read"] for m in self.yos.asked()[before:]]
        self.assertIn("look at all of it", self.user(messages))
        self.assertEqual(len(marks), 13, "the twelve kept, and one more for those that were not")
        self.assertEqual(len(set(marks)), 13)


class SideChat(ChatRig):
    desktop_tools = ("os_apps", NAMES[0])

    def test_a_record_with_private_reads_is_not_used_and_the_model_is_told_so(self):
        self.ask("look", conversation="c-bbbbbb", script=[(NAMES[0], {}), "seen"])
        self.yos.set("other-conversation")
        messages, _ = self.ask("what did you see?", token=OTHER_TOKEN, conversation="c-bbbbbb")
        said = self.user(messages)
        self.assertNotIn("look", json.dumps([m for m in messages if m["role"] != "system"]))
        self.assertIn(NOT_IN_FRONT, said)
        self.assertIn("[from the desktop, not the person]", said)
        self.assertTrue(said.endswith("what did you see?"))
        self.assertEqual(said.count("\n"), 2, "one line, then the message")

    def test_a_chat_without_such_a_record_is_told_nothing(self):
        self.ask("hello", conversation="c-bbbbbb")
        messages, _ = self.ask("and?", token=OTHER_TOKEN, conversation="c-bbbbbb")
        self.assertNotIn(NOT_IN_FRONT, json.dumps(messages))


if __name__ == "__main__":
    unittest.main()
