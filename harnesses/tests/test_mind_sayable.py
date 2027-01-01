"""Which recalled notes the desktop's voice may read out (#2209): the desktop's own word is kept with a note, and a question asked by voice is not
silenced by a line nobody asked for. Offline, standard library only."""

import json
import os
import unittest

import support  # noqa: F401  (puts the harness folders on the path)

import mind_memory
import sayable
from test_mind_front import AGENT_TOKEN, Memory  # noqa: F401
from test_mind_round2 import Rig

NOT_PLAIN = mind_memory.NOT_PLAIN_MARK
HERE = os.path.dirname(os.path.abspath(__file__))


def row(text, source, mind="mind"):
    return {"text": text, "rid": text.split()[0], "created_at": 1.0, "source": source, "written_by": {"via": "mcp", "mind": mind}}


TEA, BOILER = row("Tea, not coffee.", sayable.PLAIN), row("Boiler serviced 12 December.", sayable.SAID)
LETTER, OLD = row("Letter says the rent goes up.", sayable.READ), {"text": "Kept long ago.", "rid": "Kept", "created_at": 1.0}
OTHER = row("Another mind says so.", sayable.SAID, mind="hermes")


class Voice(Rig):
    """A door to the real front, with a desktop that answers `taint_scope` as `control_taint_scope.rs` does."""

    def open(self, rows=(), read=False, **says):
        self.memory.text = json.dumps({"results": list(rows)})
        self.yos.says(dict({"follows": True, "may_be_said": False, "spoken": False}, **says))
        return self.door(read=read, voice=mind_memory.desktop_voice(AGENT_TOKEN, yos=self.yos.path))

    def recall(self, door):
        shown, error = door.call("memory_recall", {"query": "x"})
        self.assertFalse(error)
        return shown, NOT_PLAIN in [json.loads(a["stdin"]).get("read") for a in self.yos.asked()]


class WhatIsKept(Voice):
    def kept(self, **kw):
        self.open(**kw).call("memory_remember", {"text": "x", "source": "said"})
        return self.memory.calls[-1][1]["source"]

    def test_before_any_read_the_desktop_is_not_asked(self):
        self.assertEqual(self.kept(may_be_said=True), sayable.PLAIN)
        self.assertEqual(self.yos.scopes(), 0)

    def test_after_a_read_it_is_the_desktops_word_and_never_the_models(self):
        self.assertEqual(self.kept(read=True, may_be_said=True), sayable.SAID)
        self.assertEqual(self.kept(read=True, may_be_said=False), sayable.READ, "a chat with mail in it, whatever the model wrote")

    def test_only_a_clear_yes_about_this_chat_counts(self):
        for says in ({"may_be_said": None}, {"may_be_said": "true"}, {"may_be_said": 1}, {"may_be_said": True, "follows": False},
                     {"may_be_said": True, "follows": "unclear"}):
            self.assertEqual(self.kept(read=True, **says), sayable.READ, says)
        self.yos.set("fails")
        self.assertEqual(self.kept(read=True, may_be_said=True), sayable.READ, "a desktop that does not answer")
        self.assertEqual(sayable.source(True, sayable.nobody), sayable.READ)
        self.assertEqual(mind_memory.desktop_voice("", yos=self.yos.path)(), {}, "no token")


class WhatIsGiven(Voice):
    def test_notes_that_may_be_said_keep_the_voice(self):
        for rows in ([TEA], [BOILER], [TEA, BOILER], []):
            shown, quiet = self.recall(self.open(rows))
            self.assertFalse(quiet, rows)

    def test_one_that_may_not_keeps_a_typed_question_on_the_screen_with_every_line(self):
        for other in (LETTER, OLD, OTHER):
            self.yos.forget()
            shown, quiet = self.recall(self.open([TEA, other]))
            self.assertTrue(quiet, other)
            self.assertIn(other["text"], shown)
            self.assertIn("Tea", shown)

    def test_a_spoken_question_gets_first_what_may_be_said_and_hears_of_the_rest(self):
        door = self.open([LETTER, BOILER, OTHER, TEA], spoken=True)
        shown, quiet = self.recall(door)
        self.assertFalse(quiet)
        self.assertIn("Boiler", shown)
        self.assertIn("2 more notes fit too", shown)
        for words in ("rent", "Another mind"):
            self.assertNotIn(words, shown, "not one word of a note that is held back")
        shown, quiet = self.recall(door)
        self.assertTrue(quiet, "asked again in this turn: all of it, and the chat stays on the screen")
        self.assertIn("rent", shown)
        self.assertNotIn("more note", shown)

    def test_a_spoken_question_with_nothing_that_may_be_said_gets_it_all_at_once(self):
        shown, quiet = self.recall(self.open([LETTER, OLD], spoken=True))
        self.assertTrue(quiet)
        self.assertIn("rent", shown)

    def test_the_held_back_are_of_the_ten_that_fit_best(self):
        rows = [row("n%d is a note." % i, sayable.SAID) for i in range(10)] + [LETTER]
        shown, quiet = self.recall(self.open(rows, spoken=True))
        self.assertFalse(quiet)
        self.assertNotIn("more note", shown)
        self.assertEqual(len(shown.splitlines()), 10)

    def test_what_is_not_the_servers_shape_is_never_for_the_voice(self):
        door = self.open(spoken=True, may_be_said=True)
        self.memory.text = "a page of words"
        self.assertEqual(self.recall(door), ("a page of words", True))

    def test_the_model_reads_the_same_of_both_and_a_later_note_is_after_reading(self):
        line = mind_memory.recalled(json.dumps({"results": [BOILER]}))
        self.assertIn(mind_memory.READ_TOO, line)
        self.assertFalse(mind_memory.only_plain_notes(line), "for commands and sending it is a note made after reading")
        door = self.open([BOILER])
        self.recall(door)
        self.assertTrue(door.read)


class BothHalves(unittest.TestCase):
    def test_the_desktop_gives_the_two_words_that_are_asked_for(self):
        with open(os.path.join(HERE, "..", "..", "crates", "yantrik-ui", "src", "control_taint_scope.rs"), encoding="utf-8") as f:
            desktop = f.read()
        for word in ("may_be_said", "spoken", "follows"):
            self.assertIn('"%s": ' % word, desktop)

    def test_the_front_the_desktop_runs_asks_it(self):
        with open(os.path.join(HERE, "..", "mind", "yantrik_mind.py"), encoding="utf-8") as f:
            self.assertIn("voice=mind_memory.desktop_voice(token)", f.read())


if __name__ == "__main__":
    unittest.main()
