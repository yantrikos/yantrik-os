"""The adapter keeps one chat per desktop conversation (#1684), checked on the adapter itself.

    python3 -m unittest discover -s harnesses/hermes/tests -p test_adapter_chats.py
"""

import asyncio
import sys
import unittest

import test_adapter_behaviour as base
from test_adapter_behaviour import CLARIFY, AdapterCase, setUpModule, tearDownModule  # noqa: F401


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

    async def test_an_ended_conversation_is_let_go(self):
        await self.take(2, "c-a", "task a")
        thread = self.adapter._threads.of("agent-c-a")
        self.adapter._threads.forget(base.sys.modules["yantrik_fake_gateway_plugin.chats"].chat_id_for("c-a"))
        self.assertIsNot(self.adapter._threads.of("agent-c-a"), thread)
        self.assertIs(self.adapter._threads.of("desktop"), self.adapter._threads.of("desktop"))

    async def test_an_agents_chat_has_no_recall_of_the_persons_memory(self):
        self.assertIsNone(self.adapter._threads.of("agent-c-a")._recall)
        self.assertIsNotNone(self.adapter._threads.of("desktop")._recall)


if __name__ == "__main__":
    unittest.main()
