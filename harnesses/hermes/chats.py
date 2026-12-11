"""One Hermes chat per desktop conversation (#1684).

The desktop issues a conversation id for each agent it starts (`c-7f3a91`); the person's own
conversation in the Lens is `main`. Hermes's gateway keys its sessions by chat id, so each
conversation gets a chat of its own and nothing said in one is ever routed into another: the Lens
keeps `desktop`, an agent gets `agent-<id>`.

What is shared between chats and cannot be split here: Hermes's own profile memory (its memory and
user-profile files) belongs to the Hermes profile, not to a chat, so whatever the Lens conversation
wrote there reaches every agent chat's system prompt. Chats are separate in what the adapter
routes (turns, answers, questions, stops, the recent-turns thread, recall after a reset), not in
what Hermes itself remembers. This relies on the gateway keying its sessions by the source's chat
id (`build_session_key(source, ...)`); Hermes is not vendored here, so that is not checked.
"""

from __future__ import annotations

import re
import threading
from typing import Callable, Dict

from .reset_recall import Thread

LENS_CHAT = "desktop"
AGENT_PREFIX = "agent-"
MOST_ID = 48
_UNSAFE = re.compile(r"[^A-Za-z0-9_-]")


def chat_id_for(conversation) -> str:
    """The chat a desktop conversation lives in. Plain ASCII, bounded; the same id always gives the
    same chat, and two different ids never give the same one for ids the desktop issues."""
    named = str(conversation or "").strip()
    if named in ("", "main"):
        return LENS_CHAT
    safe = _UNSAFE.sub("_", named)[:MOST_ID] or "x"
    return AGENT_PREFIX + safe


def is_agent_chat(chat_id: str) -> bool:
    return chat_id.startswith(AGENT_PREFIX)


class Threads:
    """The recent-conversation memory (reset_recall.Thread), one per chat, so the Lens's turns are
    never quoted into an agent's chat and an agent's never into the Lens's."""

    def __init__(self, make: Callable[[str], Thread]) -> None:
        self._make = make
        self._lock = threading.Lock()
        self._by_chat: Dict[str, Thread] = {}

    def of(self, chat_id: str) -> Thread:
        with self._lock:
            if chat_id not in self._by_chat:
                self._by_chat[chat_id] = self._make(chat_id)
            return self._by_chat[chat_id]

    def forget(self, chat_id: str) -> None:
        """The desktop ended that conversation: its history is let go."""
        if chat_id != LENS_CHAT:
            with self._lock:
                self._by_chat.pop(chat_id, None)
