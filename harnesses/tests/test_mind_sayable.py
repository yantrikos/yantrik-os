"""Which recalled notes the desktop's voice may read out (#2209): what is kept with a note when it is made, and the mark that goes with a recall.
Offline, standard library only."""

import json
import os
import unittest

import support  # noqa: F401  (puts the harness folders on the path)

import mind_memory
import sayable
import yantrik_mind
from support import recording_turn
from test_mind_front import AGENT_TOKEN
from test_mind_round2 import Rig

HERE = os.path.dirname(os.path.abspath(__file__))


def row(text, source, mind="mind"):
    return {"text": text, "rid": text.split()[0], "created_at": 1.0, "source": source, "written_by": {"via": "mcp", "mind": mind}}


TEA, BOILER = row("Tea, not coffee.", sayable.PLAIN), row("Boiler serviced 12 December.", sayable.SAID)
LETTER, OLD = row("Letter says the rent goes up.", sayable.UNSAID), row("Noted some day.", sayable.UNSURE)
KEPT, OTHER = {"text": "Kept long ago.", "rid": "Kept", "created_at": 1.0}, row("Another mind says so.", sayable.SAID, mind="hermes")


class Voice(Rig):
    """A door to the real front, with a desktop that answers `taint_scope` as `control_taint_scope.rs` does."""

    def open(self, rows=(), read=False, words="", **says):
        self.memory.text = json.dumps({"results": list(rows)})
        self.yos.says(dict({"follows": True, "voice_now": "whole_chat"}, **says))
        door = self.door(read=read, voice=mind_memory.desktop_voice(AGENT_TOKEN, yos=self.yos.path))
        door.chat.begin(words)
        return door


class WhatIsKept(Voice):
    def kept(self, text="The rent goes up in May.", **kw):
        self.open(**kw).call("memory_remember", {"text": text, "source": "said"})
        return self.memory.calls[-1][1]["source"]

    def test_before_any_read_the_desktop_is_not_asked(self):
        self.assertEqual(self.kept(voice_now="whole_chat"), sayable.PLAIN)
        self.assertEqual(self.yos.scopes(), 0)

    def test_after_a_read_it_is_the_desktops_word_and_never_the_models(self):
        for now, wanted in (("said", sayable.SAID), ("this_answer", sayable.UNSURE), ("whole_chat", sayable.UNSAID)):
            self.assertEqual(self.kept(read=True, voice_now=now), wanted)

    def test_only_a_clear_word_about_this_chat_counts(self):
        for says in ({"voice_now": None}, {"voice_now": True}, {"voice_now": ["said"]}, {"voice_now": "Said"},
                     {"voice_now": "said", "follows": False}, {"voice_now": "said", "follows": "unclear"}):
            self.assertEqual(self.kept(read=True, **says), sayable.UNSAID, says)
        self.yos.set("fails")
        self.assertEqual(self.kept(read=True, voice_now="said"), sayable.UNSAID, "a desktop that does not answer")
        self.assertEqual(mind_memory.desktop_voice("", yos=self.yos.path)(), {}, "no token")
        self.assertEqual(sayable.source(True, "x", sayable.Chat(), sayable.nobody), sayable.UNSAID)

    def test_their_own_words_may_be_said_even_in_a_chat_with_mail(self):
        words = "Remember that my sister Ana's birthday is on 4 March"
        self.assertEqual(self.kept("Ana's birthday is on 4 March.", read=True, words=words), sayable.SAID)
        self.assertEqual(self.kept("The person's sister is Ana; her birthday is on 4 March", read=True, words=words), sayable.SAID)
        for note in ("Ana's birthday is on 4 March and she moves to Rome.", "Ana's birthday is on 5 March.", "Dr. Rao is Ana's sister.",
                     "It is so.", "", None, 7):
            self.assertEqual(self.kept(note, read=True, words=words), sayable.UNSAID, note)
        self.assertEqual(self.kept("Ana's birthday is on 4 March.", read=True, words=""), sayable.UNSAID, "words that are not known to be theirs")


    def test_a_question_holds_the_words_of_the_answer_and_is_no_statement(self):
        for words, note in (("Does the mail say the test result is positive or negative?", "The test result is positive."),
                            ("does the letter say I was fired", "User was fired."), ("Is the surgery on 4 May or 5 May?", "The surgery is on 5 May."),
                            ("I was not fired, whatever the letter says", "User was fired."), ("Ana never liked Tom", "Ana liked Tom.")):
            self.assertEqual(self.kept(note, read=True, words=words), sayable.UNSAID, words)
        self.assertEqual(self.kept("Ana never liked Tom.", read=True, words="Ana never liked Tom"), sayable.SAID)
        self.assertEqual(self.kept("Rent.", read=True, words="Rent goes up. " * 30), sayable.UNSAID, "long enough to be pasted")

    def test_a_statement_after_a_look_in_the_same_turn_is_not_taken_for_theirs_alone(self):
        door = self.open(read=True, words="Remember that the rent goes up in May")
        door.chat.read("email.read")
        door.call("memory_remember", {"text": "The rent goes up in May."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.UNSAID)

    def test_the_signs_of_a_letter_stay_with_it(self):
        chat = sayable.Chat()
        chat.begin("\u0930\u093e\u092e \u0915\u0940 \u0926\u0935\u093e")
        self.assertTrue(sayable.in_their_words("\u0930\u093e\u092e \u0915\u0940 \u0926\u0935\u093e", chat))
        self.assertFalse(sayable.in_their_words("\u0930\u093e\u092e \u0915\u093e \u0926\u0935\u093e", chat))

    def test_what_is_kept_again_of_a_note_of_unknown_origin_stays_of_unknown_origin(self):
        door = self.open([OLD], voice_now="said")
        door.call("memory_recall", {"query": "x"})
        door.chat.begin("save that again")          # turns later, when the desktop would speak again
        door.call("memory_remember", {"text": "Noted some day."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.UNSURE)
        door.chat.begin("The dentist is on Monday")
        door.call("memory_remember", {"text": "The dentist is on Monday."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.SAID, "their own statement is theirs all the same")

    def test_a_read_of_mail_counts_though_its_mark_was_lost(self):
        for name in ("email.search", "mail", "vault.get", "browser.go", "web_go", "web_read", sayable.WHOLE_CHAT):
            door = self.open(read=True, voice_now="said")
            door.chat.read(name)
            door.chat.begin("and?")
            door.call("memory_remember", {"text": "The rent goes up in May."})
            self.assertEqual(self.memory.calls[-1][1]["source"], sayable.UNSAID, name)
        for name in ("web_search", "web_fetch", "calendar.list", "notes.read_notes"):
            door = self.open(read=True, voice_now="said")
            door.chat.read(name)
            door.call("memory_remember", {"text": "The rent goes up in May."})
            self.assertEqual(self.memory.calls[-1][1]["source"], sayable.SAID, name)


class WhatIsGiven(Voice):
    def recall(self, rows):
        open(self.yos.log, "w").close()
        shown, error = self.open(rows).call("memory_recall", {"query": "x"})
        self.assertFalse(error)
        for r in rows:
            self.assertIn(r["text"], shown, "every line that fits is given: an answer on the screen is better than a wrong one aloud")
        return [json.loads(a["stdin"])["read"] for a in self.yos.asked()][1:]

    def test_what_may_be_said_keeps_the_voice(self):
        for rows in ([TEA], [BOILER], [TEA, BOILER], []):
            self.assertEqual(self.recall(rows), [], rows)

    def test_one_of_unknown_origin_is_for_this_answer(self):
        for other in (OLD, KEPT, OTHER):
            self.assertEqual(self.recall([TEA, other]), [sayable.THIS_ANSWER], other)

    def test_a_line_that_came_along_does_not_silence_the_one_that_answers(self):
        def scored(r, score, kind="memory"):
            return dict(r, score=score, kind=kind)
        for rows, wanted in (
                ([scored(BOILER, 0.44), scored(OLD, 0.18), scored(KEPT, 0.3, "belief")], []),
                ([scored(BOILER, 0.44), scored(OLD, 0.27)], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.9), scored(OLD, 0.41)], [sayable.THIS_ANSWER]),         # it fits clearly too: half of a question may be about it
                ([scored(BOILER, 0.9), scored(KEPT, 0.69, "belief")], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.9), scored(OLD, float("nan"))], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.9), scored(OLD, 10 ** 400)], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.44), scored(KEPT, 0.5, "belief")], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.39), scored(OLD, 0.01)], [sayable.THIS_ANSWER]),        # nothing fits clearly: any line may be the one
                ([scored(BOILER, 0.9), scored(OLD, None)], [sayable.THIS_ANSWER]),
                ([scored(BOILER, 0.9), scored(LETTER, 0.01)], [sayable.WHOLE_CHAT])):
            self.assertEqual(self.recall(rows), wanted, rows)

    def test_the_minds_own_musings_take_no_line_and_silence_nothing(self):
        musing = {"kind": "belief", "statement": "(Hypothesis) The interview entry is the only one that is atomic.", "id": "h", "score": 0.7}
        facts = [row("n%d is a note." % i, sayable.SAID) for i in range(10)]
        shown, _ = self.open([r for f in facts for r in (musing, f)]).call("memory_recall", {"query": "x"})
        self.assertEqual(len(shown.splitlines()), 10)
        self.assertNotIn("ypothesis", shown)
        self.assertEqual(self.open([musing]).call("memory_recall", {"query": "x"}), (mind_memory.NOTHING, False))
        theirs = row("(hypothesis) The cat hides in the shed.", sayable.PLAIN)
        self.assertIn("cat", self.open([theirs]).call("memory_recall", {"query": "x"})[0], "a note of the person's that begins so is a note")

    def test_beliefs_are_for_this_answer_and_what_is_kept_after_them_is_of_unknown_origin(self):
        for tool in ("memory_beliefs", "memory_explain"):
            door = self.open(voice_now="said")
            door.call(tool, {"query": "x"})
            self.assertEqual(door.voice_marks, [sayable.THIS_ANSWER], tool)
            door.chat.begin("keep that")
            door.call("memory_remember", {"text": "The rent goes up in May."})
            self.assertEqual(self.memory.calls[-1][1]["source"], sayable.UNSURE)

    def test_an_older_note_is_read_out_and_what_is_kept_of_it_too(self):
        older = row("My neighbor is called Nora.", sayable.OLDER)
        self.assertEqual(self.recall([older, BOILER]), [])
        self.assertEqual(self.recall([older, OLD]), [sayable.THIS_ANSWER], "one of unknown origin made now is not one of these")
        self.assertEqual(self.recall([older, LETTER]), [sayable.WHOLE_CHAT])
        self.assertEqual(self.recall([dict(older, written_by={"mind": "hermes", "via": "mcp"})]), [sayable.THIS_ANSWER], "only the Mind's own")
        door = self.open([older], voice_now="said")
        door.call("memory_recall", {"query": "x"})
        door.call("memory_remember", {"text": "Noted some day."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.SAID)

    def test_one_from_a_chat_with_mail_is_for_the_whole_chat_whatever_stands_beside_it(self):
        self.assertEqual(self.recall([TEA, OLD, LETTER, BOILER]), [sayable.WHOLE_CHAT])

    def test_only_what_is_shown_counts(self):
        ten = [row("n%d is a note." % i, sayable.SAID) for i in range(10)]
        self.memory.text = json.dumps({"results": ten + [LETTER]})
        door = self.open(ten + [LETTER])
        shown, _ = door.call("memory_recall", {"query": "x"})
        self.assertNotIn("rent", shown)
        self.assertEqual(door.voice_marks, [])

    def test_what_is_not_the_servers_shape_and_a_failed_recall_are_for_the_whole_chat(self):
        door = self.open()
        self.memory.text = "a page of words"
        self.assertEqual(door.call("memory_recall", {"query": "x"}), ("a page of words", False))
        self.assertEqual(door.voice_marks, [sayable.WHOLE_CHAT])

    def test_the_model_reads_the_same_of_all_three_and_a_later_note_is_after_reading(self):
        for note in (BOILER, LETTER, OLD):
            line = mind_memory.recalled(json.dumps({"results": [note]}))
            self.assertIn(mind_memory.READ_TOO, line)
            self.assertFalse(mind_memory.only_plain_notes(line), "for commands and sending it is a note made after reading")
        door = self.open([BOILER])
        door.call("memory_recall", {"query": "x"})
        self.assertTrue(door.read)


class AcrossTurns(Voice):
    def test_the_chat_is_remembered_by_the_tools_until_a_new_one(self):
        doors = []

        class Desktop:
            def as_openai_tools(self):
                return []

            def call(self, name, arguments, timeout=None):
                return "a mail", False

        def make(credential, token):
            doors.append(self.open(voice_now="said"))
            return doors[-1]
        tools = mind_memory.MindTools(Desktop(), make)

        def turn(words):
            tools.begin_turn("c", "t")
            tools.heard(words, True)
            tools.as_openai_tools()

        turn("what did Priya write")
        tools.call("os_act", {"app": "email", "action": "search"})
        tools.end_turn()
        turn("save that")
        tools.call("memory_remember", {"text": "Priya is late."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.UNSAID)
        tools.end_turn()
        tools.new_chat()
        turn("save that")
        tools.call("memory_remember", {"text": "Priya is late."})
        self.assertEqual(self.memory.calls[-1][1]["source"], sayable.PLAIN)


class WhoseWords(unittest.TestCase):
    NOW = "Now, read as this message was sent: Friday 1 January 2027, 10:00."

    def turn(self, text, notes, **kw):
        return recording_turn(text, context=json.dumps({"notes": notes}), **kw)[0]

    def test_the_message_is_theirs_beside_a_note_of_the_desktop_and_not_without_the_line_of_a_typed_one(self):
        self.assertTrue(yantrik_mind.by_them(self.turn("Remember the milk", [self.NOW])))
        self.assertTrue(yantrik_mind.by_them(self.turn("Remember the milk", [self.NOW, "Today: lunch with Asha"])))
        self.assertFalse(yantrik_mind.by_them(self.turn("Remember the milk", [])), "a schedule, or another mind")
        self.assertFalse(yantrik_mind.by_them(self.turn("Remember:\nthe milk", [self.NOW])), "it may be pasted")


class BothHalves(unittest.TestCase):
    def test_the_desktop_gives_the_word_that_is_asked_for_and_the_front_it_runs_asks(self):
        src = os.path.join(HERE, "..", "..", "crates", "yantrik-ui", "src")
        with open(os.path.join(src, "control_taint_scope.rs"), encoding="utf-8") as f:
            self.assertIn('"voice_now": crate::voice_marks::voice_now(harness, scope)', f.read())
        with open(os.path.join(src, "voice_marks.rs"), encoding="utf-8") as f:
            desktop = f.read()
        for word in ("said", "this_answer", "whole_chat"):
            self.assertIn('=> "%s",' % word, desktop)
        with open(os.path.join(HERE, "..", "mind", "yantrik_mind.py"), encoding="utf-8") as f:
            self.assertIn("voice=mind_memory.desktop_voice(token)", f.read())


if __name__ == "__main__":
    unittest.main()
