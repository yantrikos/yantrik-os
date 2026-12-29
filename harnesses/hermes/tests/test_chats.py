"""A conversation per agent: each lives in a chat of its own (#1684).

    python3 -m unittest discover -s harnesses/hermes/tests -p test_chats.py
"""

import importlib.util
import pathlib
import sys
import unittest

PLUGIN = pathlib.Path(__file__).resolve().parents[1]
_spec = importlib.util.spec_from_file_location("hermes_chats_plugin", PLUGIN / "__init__.py", submodule_search_locations=[str(PLUGIN)])
_pkg = importlib.util.module_from_spec(_spec)
sys.modules[_spec.name] = _pkg
try:
    _spec.loader.exec_module(_pkg)
except Exception:  # the package init may want Hermes; the modules under test do not
    pass
import importlib

chats = importlib.import_module("hermes_chats_plugin.chats")
desktop = importlib.import_module("hermes_chats_plugin.desktop")
rr = importlib.import_module("hermes_chats_plugin.reset_recall")


class ChatsTests(unittest.TestCase):
    def test_the_lens_keeps_desktop_and_each_agent_gets_its_own_chat(self):
        self.assertEqual(chats.chat_id_for("main"), "desktop")
        self.assertEqual(chats.chat_id_for(""), "desktop")
        self.assertEqual(chats.chat_id_for(None), "desktop", "an older desktop names no conversation")
        a, b = chats.chat_id_for("c-7f3a91"), chats.chat_id_for("c-0b12cd")
        self.assertEqual(a, "agent-c-7f3a91")
        self.assertEqual(len({a, b, "desktop"}), 3)
        self.assertEqual(chats.chat_id_for("c-7f3a91"), a, "the same conversation, the same chat")

    def test_a_chat_id_is_plain_ascii_and_bounded(self):
        odd = chats.chat_id_for("c-é/..\\ \n" + "x" * 500)
        self.assertTrue(odd.isascii() and odd.startswith("agent-") and len(odd) <= 6 + chats.MOST_ID, odd)
        self.assertNotIn("/", odd)
        self.assertNotEqual(chats.chat_id_for("main!"), "desktop", "only `main` is the Lens's")

    def test_two_agents_and_the_lens_answer_each_in_their_own_conversation(self):
        ledger = desktop.Ledger()
        lens, a, b = (chats.chat_id_for(c) for c in ("main", "c-aaaa11", "c-bbbb22"))
        ledger.open("t-lens", lens, "hello")
        ledger.open("t-a", a, "task a")
        ledger.open("t-b", b, "task b")
        # All three at once: a message sent to a chat answers that chat's turn, never another's.
        self.assertEqual(ledger.route(lens, None).turn_id, "t-lens")
        self.assertEqual(ledger.route(a, None).turn_id, "t-a")
        self.assertEqual(ledger.route(b, None).turn_id, "t-b")
        ledger.close("t-a")
        self.assertIsNone(ledger.route(a, None), "no open turn in a's chat: it is not sent into another")
        self.assertEqual(ledger.route(lens, None).turn_id, "t-lens")

    def test_a_question_asked_in_one_chat_is_answered_in_that_one(self):
        ledger = desktop.Ledger()
        a, b = chats.chat_id_for("c-aaaa11"), chats.chat_id_for("c-bbbb22")
        ledger.open("t-a", a, "task a")
        ledger.open("t-b", b, "task b")
        # The question is sent to chat b; the turn it lands on is b's, whatever a is doing.
        self.assertEqual(ledger.route(b, None).turn_id, "t-b")
        self.assertEqual(ledger.route(a, None).turn_id, "t-a")

    def test_the_lens_history_is_never_in_an_agents_chat(self):
        threads = chats.Threads(lambda chat: rr.Thread())
        lens, agent = chats.chat_id_for("main"), chats.chat_id_for("c-aaaa11")
        threads.of(lens).heard("person", "Hii, what is the date?")
        threads.of(lens).heard("hermes", "It is the 11th.")
        threads.of(lens).after_reset()
        threads.of(agent).after_reset()
        carried = threads.of(agent).preface("do the long task")
        self.assertEqual(carried, "do the long task", "nothing of the Lens is quoted into the agent")
        self.assertIn("Hii", threads.of(lens).preface("and now?"))
        threads.of(agent).heard("person", "secret brief")
        threads.of(lens).after_reset()
        self.assertNotIn("secret brief", threads.of(lens).preface("hi"))

    def test_an_ended_conversation_is_let_go_but_the_lens_never_is(self):
        threads = chats.Threads(lambda chat: rr.Thread())
        agent = chats.chat_id_for("c-aaaa11")
        first = threads.of(agent)
        threads.forget(agent)
        self.assertIsNot(threads.of(agent), first)
        lens = threads.of("desktop")
        threads.forget("desktop")
        self.assertIs(threads.of("desktop"), lens)

    def test_the_adapter_attaches_as_holding_conversations(self):
        src = (PLUGIN / "adapter.py").read_text()
        self.assertIn('"conversations": True', src)
        self.assertIn("chat_id_for(assignment.get(\"conversation\"))", src)
        self.assertNotIn("self._thread.", src, "one thread per chat, never the shared one")

    def test_the_adapter_says_it_keeps_the_chat_itself(self):
        """Hermes has its own session store, so after a restart the desktop does not tell it what was said again (#2128)."""
        src = (PLUGIN / "adapter.py").read_text()
        self.assertIn('"keeps_chat": True', src)


if __name__ == "__main__":
    unittest.main()
