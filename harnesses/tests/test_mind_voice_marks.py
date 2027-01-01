"""What the Mind marks for the desktop's voice (#2179, round 2, points 2 and 6): a recalled line that is no plain note has a mark of its own, and a
loop made again marks with the names the bridge writes, never with a raw tool name. Offline, standard library only."""

import json
import os
import unittest

import support  # noqa: F401  (puts the harness folders on the path)

import mind_memory
from mind_rig import ChatRig
from test_mind_front import AGENT_TOKEN, CREDENTIAL, Memory, FakeYos  # noqa: F401
from test_mind_round2 import Rig
from test_mind_handed_names import CONTEXT
from test_mind_keeps_the_chat import OTHER_TOKEN

NOT_PLAIN, UNSURE = "memory_recall_not_plain", "memory_recall_unsure"
PLAIN = json.dumps({"results": [{"text": "Dentist is Dr. Rao.", "rid": "r1", "source": "mind", "written_by": {"via": "mcp", "mind": "mind"}, "created_at": 1.0}]})
AFTER_READING = json.dumps({"results": [{"text": "Their code is 4471.", "rid": "r2", "source": "unsure", "written_by": {"via": "mcp", "mind": "mind"}, "created_at": 1.0}]})
IN_A_CHAT_WITH_MAIL = AFTER_READING.replace('"source": "unsure"', '"source": "unsaid"')
FOREIGN = json.dumps({"results": [{"text": "Priya wrote she is late.", "rid": "r3", "created_at": 1.0}]})


class SecondMark(Rig):
    def marks(self):
        return [json.loads(a["stdin"])["read"] for a in self.yos.asked()]

    def test_a_plain_note_is_marked_once_and_said(self):
        self.memory.text = PLAIN
        self.door().call("memory_recall", {"query": "x"})
        self.assertEqual(self.marks(), ["memory_recall"])

    def test_a_note_made_after_reading_or_by_another_is_marked_a_second_time_for_the_voice(self):
        for text, wanted in ((AFTER_READING, UNSURE), (FOREIGN, UNSURE), (IN_A_CHAT_WITH_MAIL, NOT_PLAIN)):
            with self.subTest(text=text[:30]):
                self.yos.log and open(self.yos.log, "w").close()
                self.memory.text = text
                shown, error = self.door().call("memory_recall", {"query": "x"})
                self.assertFalse(error)
                self.assertEqual(self.marks(), ["memory_recall", wanted])

    def test_the_second_mark_is_the_one_the_voice_knows_by_name(self):
        self.assertEqual(mind_memory.NOT_PLAIN_MARK, NOT_PLAIN)

    def test_the_second_mark_is_looked_for_where_the_desktop_keeps_it(self):
        """In `voice`, where the voice's own account is told: a look in `read` withheld every such recall (31 December)."""
        mark = mind_memory.desktop_mark(AGENT_TOKEN, yos=self.yos.path)
        self.assertIs(mark(NOT_PLAIN), True)
        self.assertIs(mark(UNSURE), True)
        for mode in ("forgot", "another-chat"):
            self.yos.set(mode)
            self.assertIs(mark(NOT_PLAIN), False, mode)
        here = os.path.dirname(os.path.abspath(__file__))
        with open(os.path.join(here, "..", "..", "crates", "yantrik-ui", "src", "control_taint_scope.rs"), encoding="utf-8") as f:
            self.assertIn('"voice": crate::voice_marks::records(scope)', f.read(), "and the desktop's answer has that list")

    def test_two_answers_about_two_chats_do_not_give_the_memory_out(self):
        self.memory.text = AFTER_READING
        self.yos.set("another-chat")
        shown, error = self.door(mark=mind_memory.desktop_mark(AGENT_TOKEN, yos=self.yos.path)).call("memory_recall", {"query": "x"})
        self.assertEqual((shown, error), (mind_memory.WITHHELD, False))

    def test_a_result_whose_second_mark_cannot_be_made_is_not_given(self):
        self.memory.text = AFTER_READING
        marked = []

        def mark(read):
            marked.append(read)
            return read == "memory_recall"
        door = self.door(mark=mark)
        self.assertEqual(door.call("memory_recall", {"query": "x"}), (mind_memory.WITHHELD, False))
        self.assertEqual(marked, ["memory_recall", UNSURE])


class NamesOfTheBridge(unittest.TestCase):
    def test_an_act_is_noted_as_the_bridge_writes_it(self):
        name = mind_memory.bridge_name
        self.assertEqual(name("os_act", {"app": "calendar", "action": "list"}), "calendar.list")
        self.assertEqual(name("os_act", {"app": "app-Weather", "action": "Refresh"}), "weather.refresh")
        self.assertEqual(name("os_act", {"app": "shell", "action": "files_look", "args": {}}), "shell.files_look")

    def test_what_cannot_be_named_keeps_its_own_name_and_stays_unknown_to_every_list(self):
        name = mind_memory.bridge_name
        for args in (None, {}, {"app": "calendar"}, {"action": "list"}, {"app": 4, "action": "x"}, {"app": " ", "action": "x"}, "text"):
            self.assertEqual(name("os_act", args), "os_act", args)
        self.assertEqual(name("os_describe", {"app": "weather"}), "os_describe")
        self.assertEqual(name("run_command", {"command": "ls"}), "a command's output")
        self.assertEqual(name("os_look_3", {}), "os_look_3")


class AMadeAgain(ChatRig):
    desktop_tools = ("os_apps", "os_act")

    def replay_recall(self, text):
        self.memory.text = text
        self.ask("my note?", script=[("memory_recall", {"query": "x"}), "seen"])
        before = len(self.yos.asked())
        self.ask("and then?", token=OTHER_TOKEN)
        return [json.loads(m["stdin"])["read"] for m in self.yos.asked()[before:]]

    def test_private_recall_keeps_its_second_mark_on_replay(self):
        self.assertEqual(self.replay_recall(IN_A_CHAT_WITH_MAIL), ["memory_recall", NOT_PLAIN])

    def test_and_so_does_one_of_unknown_origin(self):
        self.assertEqual(self.replay_recall(AFTER_READING), ["memory_recall", UNSURE])

    def test_plain_recall_keeps_only_the_original_mark_on_replay(self):
        self.assertEqual(self.replay_recall(PLAIN), ["memory_recall"])

    def test_the_marks_of_a_loop_made_again_are_the_names_the_bridge_writes(self):
        self.ask("what is on", script=[("os_act", {"app": "calendar", "action": "list"}), "seen"])
        before = len(self.yos.asked())
        self.ask("and then?", token=OTHER_TOKEN)
        marks = [json.loads(m["stdin"])["read"] for m in self.yos.asked()[before:]]
        self.assertEqual(marks, ["calendar.list"], "not os_act, which no list names")


if __name__ == "__main__":
    unittest.main()
