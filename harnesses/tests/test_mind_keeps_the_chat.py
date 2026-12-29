"""A new credential does not empty the chat (#2128, point 2): the real `MindFront`, made by the real `PerConversation` the way the desktop
runs it, against the scripted upstream, the engine's memory and a `yos` that answers `taint_mark`."""

import json
import unittest

from mind_rig import AGENT_TOKEN, ChatRig
from test_mind_front import SECRET_MEMORY

OTHER_TOKEN = "other-agent-token-654321"


class Chat(ChatRig):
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
        self.assertTrue(self.user(messages).endswith("\n\nand my bike?"))
        self.assertIn("earlier part of this chat is not in front of you", self.user(messages), "and the model is told, as in a side chat")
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
