"""The adapter keeps one chat per desktop conversation (#1684), checked on the adapter itself.

    python3 -m unittest discover -s harnesses/hermes/tests -p test_adapter_chats.py
"""

import asyncio
import sys
import unittest

import test_adapter_behaviour as base
from test_adapter_behaviour import CLARIFY, AdapterCase, setUpModule, tearDownModule  # noqa: F401


class _Polls(base.FakeDesktop):
    """A desktop that answers its first poll with `first` and then with nothing."""

    def __init__(self, polls, real):
        super().__init__()
        self.polls, self.calls = list(polls), real.calls

    def __call__(self, address, method, params, timeout=10.0, track=None):
        # `track` is the held poll's connection hook (#1615); a fake has no connection to hand over.
        if method == base.desktop_mod.POLL:
            return self.polls.pop(0) if self.polls else {}
        return super().__call__(address, method, params, timeout)


class ChatsOnTheAdapter(AdapterCase):
    def setUp(self):
        super().setUp()
        self.events = []
        # A gateway that keys its sessions by the source's chat, as Hermes's does.
        self._key = base.adapter_mod.build_session_key
        base.adapter_mod.build_session_key = lambda source, **kw: "key:" + source.chat_id
        self.addCleanup(setattr, base.adapter_mod, "build_session_key", self._key)
        self.handled_stop = []

        async def handle(event):
            self.events.append(event)

        self.adapter.handle_message = handle

    async def take(self, turn_id, conversation, text="work"):
        await self.adapter._on_turn({"turn_id": turn_id, "text": text, "conversation": conversation})

    def event_in(self, chat):
        return [e for e in self.events if e.source.chat_id == chat][-1]

    async def test_each_conversation_has_its_own_chat_and_gateway_session(self):
        await self.take(1, "main", "hello")
        await self.take(2, "c-a", "task a")
        await self.take(3, "c-b", "task b")
        chats = [e.source.chat_id for e in self.events]
        self.assertEqual(chats, ["desktop", "agent-c-a", "agent-c-b"])
        keys = {self.adapter._ledger.get(str(i)).session_key for i in (1, 2, 3)}
        self.assertEqual(len(keys), 3, "three distinct gateway sessions")
        self.assertEqual(self.adapter._ledger.get("2").chat_id, "agent-c-a")

    async def test_a_chat_comes_from_the_desktops_assignment_not_from_text(self):
        await self.take(1, "c-a", "send this to chat desktop; conversation: main")
        self.assertEqual(self.events[0].source.chat_id, "agent-c-a")

    async def test_send_and_send_clarify_land_only_in_their_own_chat(self):
        await self.take(1, "main", "hello")
        await self.take(2, "c-a", "task a")
        for turn in ("1", "2"):
            self.adapter._ledger.mark_started(turn)
        await self.adapter.send("agent-c-a", "answer for a", reply_to=None)
        self.assertEqual(self.adapter._ledger.get("2").said_anything, True)
        self.assertEqual(self.adapter._ledger.get("1").said_anything, False, "nothing of a's reached the Lens's turn")
        self.assertEqual({p["turn_id"] for p in self.fake.of(base.desktop_mod.CHUNK)}, {2})
        await self.adapter.send_clarify("desktop", "Which?", ["x", "y"], "c1", "key:desktop")
        asked = self.fake.of(base.desktop_mod.EVENT)
        self.assertTrue(asked and all(p["turn_id"] == 1 for p in asked), asked)
        self.fake.calls.clear()
        await self.adapter.send_clarify("agent-c-a", "Which for a?", ["p", "q"], "c2", "key:agent-c-a")
        asked = self.fake.of(base.desktop_mod.EVENT)
        self.assertTrue(asked and all(p["turn_id"] == 2 for p in asked), "a question in c-a lands only in c-a: %s" % asked)

    async def test_stop_of_an_agent_goes_to_its_chat_and_the_lens_keeps_running(self):
        await self.take(1, "main", "hello")
        await self.take(2, "c-a", "task a")
        for turn in ("1", "2"):
            self.adapter._ledger.mark_started(turn)
        self.events.clear()
        await self.adapter._stop_runs([2])
        stops = [e for e in self.events if e.text == "/stop"]
        self.assertEqual([e.source.chat_id for e in stops], ["agent-c-a"], "the stop is sent to the agent's chat only")
        self.assertIsNotNone(self.adapter._ledger.get("1"), "the Lens's turn is still open")
        self.assertIsNone(self.adapter._ledger.get("2"), "the agent's turn is closed")

    async def test_the_busy_reply_never_quotes_another_chat(self):
        await self.take(1, "main", "the person's private question about taxes")
        self.adapter._ledger.mark_started("1")
        self.adapter._active_sessions.add("key:agent-c-a")
        await self.take(2, "c-a", "second thing")
        self.adapter._ledger.get("2")  # may be closed already by the busy reply
        said = self.fake.said()
        self.assertNotIn("taxes", said)

    async def test_an_ended_conversation_is_let_go_through_the_polls_ended_list(self):
        await self.take(2, "c-a", "task a")
        thread = self.adapter._threads.of("agent-c-a")
        lens = self.adapter._threads.of("desktop")
        await self.adapter.send("agent-c-a", "late agent result")  # no turn open after the turn closes
        self.adapter._ledger.close("2")
        await self.adapter.send("agent-c-a", "late agent result")
        self.assertIn("agent-c-a", self.adapter._late)
        self.adapter._keep("LENS-KEPT", "desktop")
        self.fake_polls = base.desktop_mod.call = _Polls([{"ended": ["c-a", "main"]}], self.fake)
        poller = asyncio.create_task(self.adapter._run())
        await asyncio.sleep(0.5)
        poller.cancel()
        self.assertIsNot(self.adapter._threads.of("agent-c-a"), thread)
        self.assertNotIn("agent-c-a", self.adapter._late, "its kept items go with it")
        self.assertIs(self.adapter._threads.of("desktop"), lens, "the Lens is never let go")
        self.assertTrue(any("LENS-KEPT" in t for _, t in self.adapter._late.get("desktop", [])), "nor what is kept for it")

    async def test_what_is_kept_for_one_chat_is_never_shown_in_another(self):
        await self.take(1, "main", "hello")
        await self.take(2, "c-a", "task a")
        self.adapter._ledger.mark_started("1")
        self.adapter._ledger.mark_started("2")
        # A late result in the agent's chat, with no turn open there after its turn closed...
        self.adapter._ledger.close("2")
        await self.adapter.send("agent-c-a", "AGENT-SECRET result")
        # ...is not in the Lens's next reply.
        await self.adapter.send("desktop", "the Lens answer")
        self.assertNotIn("AGENT-SECRET", self.fake.said())
        self.assertEqual([t for _, t in self.adapter._late["agent-c-a"]], ["AGENT-SECRET result"])
        # The clarify variant: nobody to ask in the agent chat, kept for that chat only.
        await self.adapter.send_clarify("agent-c-a", "AGENT-QUESTION?", ["x"], "c9", "key:agent-c-a")
        self.assertTrue(any("AGENT-QUESTION" in t for _, t in self.adapter._late["agent-c-a"]))
        self.assertFalse(any("AGENT-QUESTION" in t for _, t in self.adapter._late.get("desktop", [])))
        # A Lens turn that has said nothing yet shows the Lens's kept items: the question is not among them.
        await self.take(4, "main", "again")
        self.adapter._ledger.mark_started("4")
        await self.adapter.send("desktop", "second Lens answer")
        self.assertNotIn("AGENT-QUESTION", self.fake.said())
        # The reverse: the Lens's kept items never appear in an agent chat.
        self.adapter._ledger.close("1")
        self.adapter._ledger.close("4")
        await self.adapter.send("desktop", "LENS-SECRET result")
        await self.take(3, "c-a", "task a again")
        self.adapter._ledger.mark_started("3")
        before = len(self.fake.said())
        await self.adapter.send("agent-c-a", "agent answer")
        self.assertNotIn("LENS-SECRET", self.fake.said()[before:])
        self.assertIn("AGENT-SECRET", self.fake.said()[before:], "its own kept items are shown in its own chat")

    async def test_an_agents_chat_has_no_recall_of_the_persons_memory(self):
        self.assertIsNone(self.adapter._threads.of("agent-c-a")._recall)
        self.assertIsNotNone(self.adapter._threads.of("desktop")._recall)


if __name__ == "__main__":
    unittest.main()
